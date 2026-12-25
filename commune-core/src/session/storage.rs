//! How much room the session takes on this device, and giving some back:
//! `doc/storage.md`.

use std::path::{Path, PathBuf};

use matrix_sdk::MediaType;
use tracing::{info, warn};

use super::Session;
use crate::{RUNTIME, spawn_tokio};

/// How many media messages of one kind the device knows of, and how much
/// of them it holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaKindUsage {
    /// The messages of this kind among the messages kept on the device.
    pub count: u64,
    /// The bytes of them held in the media cache, thumbnails included.
    pub bytes: u64,
}

/// What the session takes on this device.
///
/// The sizes of the stores are files on disk. The media numbers are a
/// different measure and do not add up to the media store: they cover the
/// messages the device has kept, and a file counts once however many
/// messages carry it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StorageUsage {
    /// Everything under the session's data and cache folders.
    pub total_bytes: u64,
    /// The media cache: pictures, videos and files fetched so far.
    pub media_store_bytes: Option<u64>,
    /// The messages kept for the timelines and for search.
    pub event_cache_bytes: Option<u64>,
    /// The search index.
    pub search_index_bytes: Option<u64>,
    /// Rooms, members and account data.
    pub state_store_bytes: Option<u64>,
    /// The encryption keys.
    pub crypto_store_bytes: Option<u64>,
    /// Pictures among the kept messages.
    pub images: MediaKindUsage,
    /// Videos among the kept messages.
    pub videos: MediaKindUsage,
    /// Audio among the kept messages.
    pub audio: MediaKindUsage,
    /// Other files among the kept messages.
    pub files: MediaKindUsage,
}

/// Why space could not be given back.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The SDK failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// A store failed.
    #[error("{0}")]
    Store(String),
}

impl Session {
    /// Measure what the session takes on this device. Reads every kept
    /// message once for the media numbers, so it is not for calling on
    /// every frame: a second or two on a large account.
    pub async fn storage_usage(&self) -> StorageUsage {
        let info = self.info();
        measure_storage(self.client(), info.data_path(), info.cache_path()).await
    }

    /// Empty the media cache and give its room back to the device.
    ///
    /// Nothing is lost: every file is on the homeserver and is fetched
    /// again when it is next looked at. What is waiting to be sent is
    /// kept. The cache's own policy is put back afterwards.
    pub async fn clear_media_cache(&self) -> Result<(), StorageError> {
        empty_media_cache(self.client()).await
    }

    /// Rewrite the databases without the holes that deleting leaves, so
    /// that their files shrink to what they hold.
    ///
    /// Each store writes a compacted copy beside itself and swaps it in,
    /// which needs free room about the size of the store and holds the
    /// store while it runs: nothing loads or sends until it is done.
    pub async fn compact_stores(&self) -> Result<(), StorageError> {
        compact_stores(self.client()).await
    }
}

/// What [`Session::storage_usage()`] does, for a client without a session
/// around it.
pub async fn measure_storage(
    client: matrix_sdk::Client,
    data_path: PathBuf,
    cache_path: PathBuf,
) -> StorageUsage {
    spawn_tokio!(async move {
        let mut usage = StorageUsage::default();

        match client.get_store_sizes().await {
            Ok(sizes) => {
                let bytes = |size: Option<usize>| size.and_then(|size| u64::try_from(size).ok());
                usage.media_store_bytes = bytes(sizes.media_store);
                usage.event_cache_bytes = bytes(sizes.event_cache_store);
                usage.search_index_bytes = bytes(sizes.search_index);
                usage.state_store_bytes = bytes(sizes.state_store);
                usage.crypto_store_bytes = bytes(sizes.crypto_store);
            }
            Err(error) => warn!("Could not measure the stores: {error}"),
        }

        match client.media_metrics().await {
            Ok(metrics) => {
                let kind = |media_type| {
                    metrics
                        .by_type
                        .get(&media_type)
                        .map(|usage| MediaKindUsage {
                            count: usage.count,
                            bytes: usage.size,
                        })
                        .unwrap_or_default()
                };
                usage.images = kind(MediaType::Image);
                usage.videos = kind(MediaType::Video);
                usage.audio = kind(MediaType::Audio);
                usage.files = kind(MediaType::File);
            }
            Err(error) => warn!("Could not measure the media: {error}"),
        }

        usage.total_bytes = tokio::task::spawn_blocking(move || {
            let mut total = folder_size(&data_path);
            if cache_path != data_path {
                total += folder_size(&cache_path);
            }
            total
        })
        .await
        .unwrap_or_default();

        usage
    })
    .await
    .expect("task was not aborted")
}

/// What [`Session::clear_media_cache()`] does.
pub async fn empty_media_cache(client: matrix_sdk::Client) -> Result<(), StorageError> {
    RUNTIME
        .spawn(async move {
            let media = client.media();
            let policy = media.media_retention_policy().await?;

            // A cache that may hold nothing: the cleanup then removes
            // everything it is allowed to.
            media
                .set_media_retention_policy(policy.with_max_cache_size(Some(0)))
                .await?;
            let cleaned = media.clean().await;
            // Put back first, whatever the cleanup said: left at zero the
            // cache would empty itself at every cleanup.
            media.set_media_retention_policy(policy).await?;
            cleaned?;

            // The rows are gone but the file keeps its size until it is
            // compacted.
            client
                .media_store()
                .lock()
                .await
                .map_err(|error| StorageError::Store(error.to_string()))?
                .optimize()
                .await
                .map_err(|error| StorageError::Store(error.to_string()))?;

            info!("The media cache was emptied");
            Ok(())
        })
        .await
        .expect("task was not aborted")
}

/// What [`Session::compact_stores()`] does.
pub async fn compact_stores(client: matrix_sdk::Client) -> Result<(), StorageError> {
    RUNTIME
        .spawn(async move {
            client.optimize_stores().await?;
            info!("The stores were compacted");
            Ok(())
        })
        .await
        .expect("task was not aborted")
}

/// The bytes of every file under the given folder. What cannot be read
/// counts for nothing.
fn folder_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .map(|entry| match entry.file_type() {
            Ok(file_type) if file_type.is_dir() => folder_size(&entry.path()),
            Ok(file_type) if file_type.is_file() => {
                entry.metadata().map(|metadata| metadata.len()).unwrap_or(0)
            }
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_size_counts_nested_files() {
        let dir = std::env::temp_dir().join(format!("commune-storage-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("sub").join("b"), [0u8; 32]).unwrap();

        assert_eq!(folder_size(&dir), 42);
        assert_eq!(folder_size(&dir.join("missing")), 0);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
