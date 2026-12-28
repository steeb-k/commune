//! The `UniFFI` facade — what the Kotlin side sees.
//!
//! **This is facade v1 and provisional.** It exists to prove the reactive
//! bridge end to end (core observables → foreign listener) and to give the
//! walking skeleton a real sidebar; the real API pass comes with its own
//! chunk. Two shortcuts are deliberate: listeners receive full snapshots
//! rather than diffs, and only the first ready session is exposed.
//!
//! Every future handed across the FFI is a `JoinHandle` onto the core's
//! own runtime, so uniffi's executor never has to be a tokio one.

use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::{
    RUNTIME, config,
    session::{
        GlobalAccountData, MediaMeasure, Room, RoomCategory, RoomDisplayName, RoomHighlight,
        Session,
    },
    session_list::SessionList,
};

/// What the embedder measured about a picture or a video it is about to
/// send: the GTK message toolbar's `load_image_info` and `load_video_info`
/// results, as far as the embedder's media stack produces them. Every
/// field is optional; a missing one is simply absent from the event.
#[derive(uniffi::Record)]
pub struct FfiMediaInfo {
    /// The width of the picture or the video, in pixels.
    pub width: Option<u32>,
    /// The height of the picture or the video, in pixels.
    pub height: Option<u32>,
    /// The duration of the video, in milliseconds.
    pub duration_ms: Option<u64>,
    /// The Blurhash of the picture, or of the video's first frame.
    pub blurhash: Option<String>,
    /// The thumbnail to upload alongside: a downscaled copy of the picture,
    /// or the video's first frame.
    pub thumbnail: Option<FfiThumbnail>,
}

/// A thumbnail the embedder generated, on disk until it is sent.
#[derive(uniffi::Record)]
pub struct FfiThumbnail {
    /// The path of the encoded thumbnail. The file is read and removed
    /// when the attachment is sent.
    pub path: String,
    /// The MIME type of the encoded thumbnail.
    pub mime_type: String,
    /// The width of the thumbnail, in pixels.
    pub width: u32,
    /// The height of the thumbnail, in pixels.
    pub height: u32,
}

impl FfiMediaInfo {
    /// The measurements the timeline sends with an attachment, reading the
    /// thumbnail's bytes in. A thumbnail that cannot be read is dropped:
    /// the attachment still goes, without a still.
    fn into_measure(self) -> MediaMeasure {
        let thumbnail = self.thumbnail.and_then(|thumbnail| {
            let bytes = std::fs::read(&thumbnail.path);
            if let Err(remove_error) = std::fs::remove_file(&thumbnail.path) {
                tracing::warn!("Could not remove the thumbnail file: {remove_error}");
            }
            let data = bytes
                .inspect_err(|read_error| {
                    tracing::warn!("Could not read the thumbnail: {read_error}");
                })
                .ok()?;
            let content_type = thumbnail.mime_type.parse::<mime::Mime>().ok()?;
            let size = ruma::UInt::new(u64::try_from(data.len()).ok()?)?;
            Some(matrix_sdk::attachment::Thumbnail {
                data,
                content_type,
                width: thumbnail.width.into(),
                height: thumbnail.height.into(),
                size,
            })
        });
        MediaMeasure {
            width: self.width,
            height: self.height,
            duration: self.duration_ms.map(std::time::Duration::from_millis),
            blurhash: self.blurhash,
            thumbnail,
        }
    }
}

/// What the embedder tells the core about itself, over the FFI.
#[derive(uniffi::Record)]
pub struct FfiCoreConfig {
    /// The application id.
    pub app_id: String,
    /// The build profile name.
    pub profile: String,
    /// The number of commits behind this build — `versionCode`, which
    /// `android-kotlin/app/build.gradle.kts` derives from the same
    /// `git rev-list --count HEAD` the other platforms use. It is what
    /// [`crate::updates`] orders two builds of one version by.
    pub build_number: u64,
    /// The directory persistent data lives under.
    pub data_dir: String,
    /// The directory cached data lives under.
    pub cache_dir: String,
    /// The KLIPY API key for the GIF search, from the embedder's build
    /// configuration. `None` or empty makes the feature inert, which is what
    /// a build without a key of its own gets — see
    /// [`crate::klipy::is_available()`]. It is a credential and is never
    /// stored in this repository.
    pub klipy_api_key: Option<String>,
}

/// Provide the core with the embedder's configuration.
///
/// Must be called once, before anything else. Settings go to the JSON-file
/// store under the data directory.
#[uniffi::export]
pub fn init_core(ffi_config: FfiCoreConfig) {
    // Rust logs would otherwise vanish: an Android process has no stdout.
    // The same subscriber and panic hook the application installs, so
    // `adb logcat -s Commune` reads the core too.
    #[cfg(target_os = "android")]
    {
        use tracing_subscriber::prelude::*;

        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            let env_filter = tracing_subscriber::EnvFilter::new("commune_core=debug,warn");
            tracing_subscriber::registry()
                .with(paranoid_android::layer("Commune").with_filter(env_filter))
                .init();

            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                tracing::error!("PANIC: {info}");
                previous(info);
            }));
        });
    }

    config::init(config::CoreConfig {
        app_id: ffi_config.app_id,
        app_name: APP_NAME.to_owned(),
        // Shown in other clients' session lists when the account audits
        // what pushes to it; this embedder is the Android one.
        device_display_name: Some(format!("{APP_NAME} on Android")),
        oauth_client: config::OAuthClientConfig {
            client_uri: url::Url::parse(ANDROID_OAUTH_CLIENT_URI).expect("client URI is valid"),
            redirect_uris: vec![android_redirect_uri()],
        },
        profile: ffi_config.profile,
        build_number: ffi_config.build_number,
        data_dir: ffi_config.data_dir.into(),
        cache_dir: ffi_config.cache_dir.into(),
        settings_store: None,
        // The Kotlin application has no translations yet, so it takes the
        // core's English. When it grows them, this is where its own string
        // resource arrives.
        credential_label: None,
        klipy_api_key: ffi_config.klipy_api_key,
        // The core's English, until the Kotlin application has
        // translations; the room keeps whichever name it was created with.
        packs_room_name: None,
        packs_room_topic: None,
    });
}

/// Whether the GIF search is available in this build.
///
/// The desktop application hides the sticker picker's GIF tab entirely when
/// no API key was configured. The Kotlin picker should do the same rather
/// than presenting a search that can only fail.
#[uniffi::export]
#[must_use]
pub fn gif_search_available() -> bool {
    crate::klipy::is_available()
}

/// What a Matrix link points at, or `None` if the string is not one.
///
/// Both forms the application accepts are taken: a `matrix:` URI and a
/// `https://matrix.to/#/…` permalink, each with its `via` servers. The
/// embedder hands every link it is asked to open through here, the way
/// the application's `process_uri` does.
#[uniffi::export]
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the FFI hands over an owned string"
)]
pub fn parse_matrix_link(uri: String) -> Option<FfiMatrixLink> {
    use crate::matrix::MatrixIdUri;

    let link = match MatrixIdUri::parse(uri.trim()).ok()? {
        MatrixIdUri::Room(room_uri) => FfiMatrixLink::Room {
            room_id_or_alias: room_uri.id.to_string(),
            via: room_uri.via.iter().map(ToString::to_string).collect(),
            event_id: None,
        },
        MatrixIdUri::Event(event_uri) => FfiMatrixLink::Room {
            room_id_or_alias: event_uri.room_uri.id.to_string(),
            via: event_uri
                .room_uri
                .via
                .iter()
                .map(ToString::to_string)
                .collect(),
            event_id: Some(event_uri.event_id.to_string()),
        },
        MatrixIdUri::User(user_id) => FfiMatrixLink::User {
            user_id: user_id.to_string(),
        },
    };

    Some(link)
}

/// What a Matrix link points at.
#[derive(uniffi::Enum)]
pub enum FfiMatrixLink {
    /// A room, and possibly an event in it.
    Room {
        /// The ID or alias of the room.
        room_id_or_alias: String,
        /// The servers that can route to it, from the link.
        via: Vec<String>,
        /// The event the link points at inside the room, if it names one.
        event_id: Option<String>,
    },
    /// A user.
    User {
        /// The ID of the user.
        user_id: String,
    },
}

/// An error handed across the FFI.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    /// The operation failed; the message is displayable.
    #[error("{msg}")]
    Failed {
        /// The displayable message.
        msg: String,
    },
}

impl From<String> for CoreError {
    fn from(msg: String) -> Self {
        Self::Failed { msg }
    }
}

/// The core's error enums render themselves for the FFI.
///
/// This is where the English lives for the Kotlin side, and the reason a
/// core module returns a value rather than a sentence: the GTK application
/// implements `UserFacingError` over the same enum with `gettext`, and the
/// two renderings never have to agree.
impl From<crate::session::IgnoredUsersError> for CoreError {
    fn from(error: crate::session::IgnoredUsersError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::DeviceError> for CoreError {
    fn from(error: crate::session::DeviceError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::AccountManagementError> for CoreError {
    fn from(error: crate::session::AccountManagementError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::PushError> for CoreError {
    fn from(error: crate::session::PushError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::AccountError> for CoreError {
    fn from(error: crate::session::AccountError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::SearchError> for CoreError {
    fn from(error: crate::session::SearchError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::MediaHistoryError> for CoreError {
    fn from(error: crate::session::MediaHistoryError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::JoinError> for CoreError {
    fn from(error: crate::session::JoinError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::DirectChatError> for CoreError {
    fn from(error: crate::session::DirectChatError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RemoteRoomError> for CoreError {
    fn from(error: crate::session::RemoteRoomError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::SpaceChildrenError> for CoreError {
    fn from(error: crate::session::SpaceChildrenError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::DirectoryError> for CoreError {
    fn from(error: crate::session::DirectoryError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::CreateRoomError> for CoreError {
    fn from(error: crate::session::CreateRoomError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::login::LoginError> for CoreError {
    fn from(error: crate::login::LoginError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::login::RegisterError> for CoreError {
    fn from(error: crate::login::RegisterError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::login::ResetPasswordError> for CoreError {
    fn from(error: crate::login::ResetPasswordError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::ImagePacksError> for CoreError {
    fn from(error: crate::session::ImagePacksError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::VerificationError> for CoreError {
    fn from(error: crate::session::VerificationError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::BootstrapError> for CoreError {
    fn from(error: crate::session::BootstrapError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RecoveryError> for CoreError {
    fn from(error: crate::session::RecoveryError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RoomKeysError> for CoreError {
    fn from(error: crate::session::RoomKeysError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::TimelineError> for CoreError {
    fn from(error: crate::session::TimelineError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::PollError> for CoreError {
    fn from(error: crate::session::PollError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RoomDetailsError> for CoreError {
    fn from(error: crate::session::RoomDetailsError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RoomSettingsError> for CoreError {
    fn from(error: crate::session::RoomSettingsError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::AliasError> for CoreError {
    fn from(error: crate::session::AliasError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::ServerAclError> for CoreError {
    fn from(error: crate::session::ServerAclError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::PermissionsError> for CoreError {
    fn from(error: crate::session::PermissionsError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::LogoutError> for CoreError {
    fn from(error: crate::session::LogoutError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::CallError> for CoreError {
    fn from(error: crate::session::CallError) -> Self {
        Self::Failed {
            msg: crate::UserFacingError::to_user_facing(&error),
        }
    }
}

impl From<crate::session::RecoveryState> for FfiRecoveryState {
    fn from(state: crate::session::RecoveryState) -> Self {
        use crate::session::RecoveryState;

        match state {
            RecoveryState::Unknown => Self::Unknown,
            RecoveryState::Enabled => Self::Enabled,
            RecoveryState::Disabled => Self::Disabled,
            RecoveryState::Incomplete => Self::Incomplete,
        }
    }
}

impl From<crate::session::CryptoIdentityState> for FfiCryptoIdentityState {
    fn from(state: crate::session::CryptoIdentityState) -> Self {
        use crate::session::CryptoIdentityState;

        match state {
            CryptoIdentityState::Unknown => Self::Unknown,
            CryptoIdentityState::Missing => Self::Missing,
            CryptoIdentityState::LastManStanding => Self::LastManStanding,
            CryptoIdentityState::OtherSessions => Self::OtherSessions,
        }
    }
}

impl From<crate::session::SessionVerificationState> for FfiVerificationState {
    fn from(state: crate::session::SessionVerificationState) -> Self {
        use crate::session::SessionVerificationState;

        match state {
            SessionVerificationState::Unknown => Self::Unknown,
            SessionVerificationState::Verified => Self::Verified,
            SessionVerificationState::Unverified => Self::Unverified,
        }
    }
}

/// A room's display name, semantically: the Empty variants are the UI's
/// sentences to make.
#[derive(uniffi::Enum)]
pub enum FfiRoomDisplayName {
    /// The room has a computed name.
    Named {
        /// The name.
        name: String,
    },
    /// The room is empty but had another user before.
    EmptyWas {
        /// The user that was in the room.
        user: String,
    },
    /// The room is empty and never had another user.
    Empty,
    /// The name is not known yet.
    Unknown,
}

impl From<RoomDisplayName> for FfiRoomDisplayName {
    fn from(value: RoomDisplayName) -> Self {
        match value {
            RoomDisplayName::Named(name) => Self::Named { name },
            RoomDisplayName::EmptyWas(user) => Self::EmptyWas { user },
            RoomDisplayName::Empty => Self::Empty,
            RoomDisplayName::Unknown => Self::Unknown,
        }
    }
}

/// The category of a room.
#[derive(uniffi::Enum)]
pub enum FfiRoomCategory {
    Knocked,
    Invited,
    ServerNotice,
    Favorite,
    Normal,
    LowPriority,
    Left,
    Outdated,
    Space,
    Ignored,
}

impl From<RoomCategory> for FfiRoomCategory {
    fn from(value: RoomCategory) -> Self {
        match value {
            RoomCategory::Knocked => Self::Knocked,
            RoomCategory::Invited => Self::Invited,
            RoomCategory::ServerNotice => Self::ServerNotice,
            RoomCategory::Favorite => Self::Favorite,
            RoomCategory::Normal => Self::Normal,
            RoomCategory::LowPriority => Self::LowPriority,
            RoomCategory::Left => Self::Left,
            RoomCategory::Outdated => Self::Outdated,
            RoomCategory::Space => Self::Space,
            RoomCategory::Ignored => Self::Ignored,
        }
    }
}

/// The highlight state of a room in the sidebar.
#[derive(uniffi::Enum)]
pub enum FfiRoomHighlight {
    None,
    Bold,
    Highlight,
}

impl From<RoomHighlight> for FfiRoomHighlight {
    fn from(value: RoomHighlight) -> Self {
        match value {
            RoomHighlight::None => Self::None,
            RoomHighlight::Bold => Self::Bold,
            RoomHighlight::Highlight => Self::Highlight,
        }
    }
}

/// A room, as the sidebar needs it.
#[derive(uniffi::Record)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per fact the sidebar and the room screen read side by side"
)]
pub struct FfiRoom {
    /// The ID of the room.
    pub room_id: String,
    /// The display name of the room.
    pub display_name: FfiRoomDisplayName,
    /// The category of the room.
    pub category: FfiRoomCategory,
    /// The highlight state of the room.
    pub highlight: FfiRoomHighlight,
    /// The number of unread notifications, those of the room's threads
    /// among them.
    ///
    /// Reading the room's own timeline does not read its threads: what is
    /// left after that is theirs, and stays until each was opened or the
    /// room was marked as read as a whole.
    pub notification_count: u64,
    /// The number of unread notifications as the homeserver last counted
    /// them, whatever this device has worked out since.
    ///
    /// The same figure as `notification_count` since that one counts
    /// threads too. The embedder's notifier goes by this one: only at zero
    /// is the room read on every device.
    pub server_notification_count: u64,
    /// Whether the room is a direct chat.
    pub is_direct: bool,
    /// Whether all messages are read, in the room's own timeline and in its
    /// threads.
    pub is_read: bool,
    /// The timestamp of the latest activity, in milliseconds since the
    /// Unix epoch.
    pub latest_activity: u64,
    /// The avatar of the room, as an `mxc:` URI.
    pub avatar_url: Option<String>,
    /// The number of joined members.
    pub joined_members_count: u64,
    /// The topic of the room, if any.
    pub topic: Option<String>,
    /// Who sent the latest message, when one is known and readable.
    pub latest_event_sender: Option<String>,
    /// The body of the latest message, when one is known and readable.
    pub latest_event_body: Option<String>,
    /// Whether the latest message was sent by our own user.
    ///
    /// The server's notification count never counts our own messages, so a
    /// notification a room raises is always for someone else; but the
    /// latest event can still be ours — a reply sent from here that the
    /// room list carried before the message that raised the count settled.
    /// The embedder uses this to keep our own message out of the preview.
    pub latest_event_is_own: bool,
    /// The event ID of the latest message, when one is known and readable.
    ///
    /// The body alone cannot say which message it is: two people can send
    /// the same "ok", and a body seen twice is either the same message seen
    /// on two syncs or a new one. The embedder announces messages by this ID
    /// so that a message it has already shown — from a push or from an
    /// earlier sync — is never raised a second time.
    pub latest_event_id: Option<String>,
    /// When the server received the latest message, in milliseconds since
    /// the Unix epoch, or 0 when there is no readable latest message.
    ///
    /// This is the message's own `origin_server_ts`, not the room's
    /// `latest_activity`, which also moves for state changes and our own
    /// sends. The embedder uses it to drop a preview older than the newest
    /// message it has already announced for the room.
    pub latest_event_timestamp: u64,
    /// The root of the thread the latest message is a reply in, when it is
    /// one. A notification made from this row has to open that thread and
    /// mark it read.
    pub latest_event_thread_root: Option<String>,
    /// Whether the room is encrypted.
    pub is_encrypted: bool,
    /// The other user, when the room is a direct chat with one other user.
    pub direct_member_id: Option<String>,
}

impl From<&Room> for FfiRoom {
    fn from(room: &Room) -> Self {
        let latest = room.latest_message();
        // The homeserver's count: the room's own timeline and its threads
        // together.
        let is_left = matches!(room.category(), crate::session::RoomCategory::Left);
        let server_counts = if is_left {
            matrix_sdk::sync::UnreadNotificationsCount::default()
        } else {
            room.matrix_room().unread_notification_counts()
        };
        // The core's own answer goes by the room's timeline alone once that
        // was looked at, and by this count until then: a room with unread
        // threads lost its badge when it was opened and had it back after
        // the next start. Here the count has the last word both times.
        let is_read = room.is_read() && server_counts.notification_count == 0;
        let highlight = if room.is_read() && !is_read {
            if server_counts.highlight_count > 0 {
                FfiRoomHighlight::Highlight
            } else {
                FfiRoomHighlight::Bold
            }
        } else {
            room.highlight().into()
        };

        Self {
            room_id: room.room_id().to_string(),
            display_name: room.display_name().into(),
            category: room.category().into(),
            highlight,
            notification_count: if is_read {
                0
            } else {
                server_counts.notification_count
            },
            server_notification_count: server_counts.notification_count,
            is_direct: room.is_direct(),
            is_read,
            latest_activity: room.latest_activity(),
            avatar_url: room.avatar_url().map(|uri| uri.to_string()),
            joined_members_count: room.joined_members_count(),
            topic: room.topic(),
            latest_event_sender: latest.as_ref().map(|latest| latest.sender.to_string()),
            latest_event_body: latest.as_ref().map(|latest| latest.body.clone()),
            latest_event_is_own: latest
                .as_ref()
                .is_some_and(|latest| latest.sender == room.matrix_room().own_user_id()),
            latest_event_id: latest.as_ref().map(|latest| latest.event_id.to_string()),
            latest_event_timestamp: latest.as_ref().map_or(0, |latest| latest.timestamp),
            latest_event_thread_root: latest
                .and_then(|latest| latest.thread_root)
                .map(|root| root.to_string()),
            is_encrypted: room.is_encrypted(),
            direct_member_id: room
                .direct_member_user_id()
                .map(|user_id| user_id.to_string()),
        }
    }
}

/// Something on the foreign side that wants to know when the room list
/// changes.
#[uniffi::export(with_foreign)]
pub trait RoomListListener: Send + Sync {
    /// The room list changed; here is all of it.
    fn on_update(&self, rooms: Vec<FfiRoom>);
}

/// Something on the foreign side that wants the room list of every
/// account signed in on this device, not only the one on screen.
///
/// The application gives each session a notifications object of its own,
/// so every account notifies whichever one the window shows. The embedder's
/// notifier is fed through this for the same reason: [`RoomListListener`]
/// follows the active session alone, and a notifier fed by it is silent for
/// every other account.
#[uniffi::export(with_foreign)]
pub trait AccountRoomsListener: Send + Sync {
    /// The room list of one account changed; here is all of it.
    ///
    /// `notifications_enabled` is the session's own setting, read when
    /// the snapshot was taken.
    fn on_update(
        &self,
        session_id: String,
        user_id: String,
        notifications_enabled: bool,
        rooms: Vec<FfiRoom>,
    );

    /// The account's session is gone from this device: logged out,
    /// deactivated, removed, or refused by its homeserver.
    fn on_gone(&self, session_id: String, user_id: String);

    /// An event the account's push rules say to notify for arrived with
    /// a sync: a message, wherever in the room it is — a reply inside a
    /// thread too — or an invitation.
    ///
    /// The room lists above carry a count and the latest event of the
    /// room's own timeline, and that is not enough to announce by: a reply
    /// in a thread raises the count and changes no latest event, and an
    /// invitation has no count at all. This is the event itself, the one
    /// the application's own notifications are made from.
    fn on_notification(&self, notification: FfiSyncNotification);
}

/// An event that arrived with a sync and that the push rules say to
/// notify for.
#[derive(uniffi::Record)]
pub struct FfiSyncNotification {
    /// The account the event arrived for.
    pub user_id: String,
    /// The room the event is in.
    pub room_id: String,
    /// The ID of the event; `None` for an invitation, which arrives as
    /// stripped state and has none.
    pub event_id: Option<String>,
    /// The root of the thread the event is a reply in, when it is one.
    pub thread_root: Option<String>,
    /// The name of the room.
    pub room_name: String,
    /// The name of the sender, disambiguated with the user ID when another
    /// member shares it, or the localpart when there is none.
    pub sender_name: String,
    /// The ID of the sender.
    pub sender_id: String,
    /// Whether the room is a direct chat.
    pub is_direct: bool,
    /// What the notification says; the embedder words it.
    pub body: FfiNotificationBody,
    /// When the event was sent, in milliseconds since the Unix epoch;
    /// zero for an invitation.
    pub timestamp: u64,
    /// The room's unread notifications as the homeserver counted them in
    /// the same sync.
    pub unread_count: u64,
    /// Whether the event came with the first sync of a session that had
    /// never synced: what a new login finds waiting, as against what
    /// arrives once it is there. An invitation has no time to tell the
    /// two apart by, so this is the only thing that does.
    pub backlog: bool,
}

/// Who hears about each session's notifying events, by session ID.
///
/// A handler registered on a client cannot be taken off it again, so each
/// session gets one for good, and the handler looks here for whoever is
/// listening now.
type NotificationSink = Arc<Mutex<Option<Arc<dyn AccountRoomsListener>>>>;

/// The sinks of the sessions that have a handler.
static NOTIFICATION_SINKS: std::sync::LazyLock<
    Mutex<std::collections::HashMap<String, NotificationSink>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// Hand the session's notifying events to the listener from now on.
async fn watch_sync_notifications(session: &Session, listener: Arc<dyn AccountRoomsListener>) {
    let (sink, is_new) = {
        let mut sinks = NOTIFICATION_SINKS.lock().expect("mutex is not poisoned");
        let is_new = !sinks.contains_key(session.session_id());
        let sink = sinks
            .entry(session.session_id().to_owned())
            .or_default()
            .clone();
        (sink, is_new)
    };
    *sink.lock().expect("mutex is not poisoned") = Some(listener);

    if !is_new {
        return;
    }

    let own_user_id = session.user_id().to_owned();
    // A session that has never synced gets its backlog with its first
    // sync, and is `Ready` once that sync has been handled — which is
    // after this handler has been called for everything in it. A session
    // restored with a token has no backlog: what its first sync of this
    // run brings arrived while the application was away, and is news.
    let never_synced = matches!(
        session
            .client()
            .state_store()
            .get_kv_data(matrix_sdk_base::StateStoreDataKey::SyncToken)
            .await,
        Ok(None)
    );
    let weak = session.downgrade();
    session
        .client()
        .register_notification_handler(move |notification, room, _| {
            let sink = sink.clone();
            let own_user_id = own_user_id.clone();
            let backlog = never_synced
                && weak
                    .upgrade()
                    .is_some_and(|session| session.state() < crate::session::SessionState::Ready);
            async move {
                let Some(listener) = sink.lock().expect("mutex is not poisoned").clone() else {
                    return;
                };
                if let Some(mut notification) =
                    sync_notification(&notification, &room, &own_user_id).await
                {
                    notification.backlog = backlog;
                    listener.on_notification(notification);
                }
            }
        })
        .await;
}

/// What the embedder is told about a notifying event, or `None` when a
/// notification has nothing to say about it: our own event, a call
/// invite — the calls module rings for those — or a kind no notification
/// words.
async fn sync_notification(
    notification: &matrix_sdk::sync::Notification,
    room: &matrix_sdk::Room,
    own_user_id: &ruma::UserId,
) -> Option<FfiSyncNotification> {
    use crate::matrix::AnySyncOrStrippedTimelineEvent;

    if !notification
        .actions
        .iter()
        .any(ruma::push::Action::should_notify)
    {
        return None;
    }

    let event = AnySyncOrStrippedTimelineEvent::from_raw(&notification.event).ok()?;
    if event.sender() == own_user_id || crate::session::NotificationBody::is_call_invite(&event) {
        return None;
    }
    let body = crate::session::NotificationBody::of(&event, own_user_id)?;

    let (timestamp, thread_root) = match &notification.event {
        matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent::Sync(raw) => {
            let value = raw.deserialize_as::<serde_json::Value>().ok();
            let thread_root = value.as_ref().and_then(|value| {
                let relation = value.get("content")?.get("m.relates_to")?;
                (relation.get("rel_type")?.as_str()? == "m.thread")
                    .then(|| relation.get("event_id")?.as_str().map(ToOwned::to_owned))
                    .flatten()
            });
            let timestamp = value
                .as_ref()
                .and_then(|value| value.get("origin_server_ts")?.as_u64())
                .unwrap_or_default();
            (timestamp, thread_root)
        }
        matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent::Stripped(_) => {
            (0, None)
        }
    };

    let sender_id = event.sender();
    let sender_name = match room.get_member_no_sync(sender_id).await {
        Ok(Some(member)) if member.name_ambiguous() => {
            format!("{} ({sender_id})", member.name())
        }
        Ok(Some(member)) => member.name().to_owned(),
        _ => sender_id.localpart().to_owned(),
    };
    let room_name = match room.cached_display_name() {
        Some(name) => name.to_string(),
        None => room
            .display_name()
            .await
            .map(|name| name.to_string())
            .unwrap_or_default(),
    };

    Some(FfiSyncNotification {
        user_id: own_user_id.to_string(),
        room_id: room.room_id().to_string(),
        event_id: event.event_id().map(ToString::to_string),
        thread_root,
        room_name,
        sender_name,
        sender_id: sender_id.to_string(),
        is_direct: room.is_direct().await.unwrap_or_default(),
        body: body.into(),
        timestamp,
        unread_count: room.unread_notification_counts().notification_count,
        backlog: false,
    })
}

/// The [`RoomListListener`] of one session, handing what it hears to an
/// [`AccountRoomsListener`] with the session's name on it.
struct AccountRooms {
    /// The session the rooms belong to.
    session: Session,
    /// Who hears about them.
    listener: Arc<dyn AccountRoomsListener>,
}

impl RoomListListener for AccountRooms {
    fn on_update(&self, rooms: Vec<FfiRoom>) {
        self.listener.on_update(
            self.session.session_id().to_owned(),
            self.session.user_id().to_string(),
            self.session.settings().notifications_enabled(),
            rooms,
        );
    }
}

/// Feed the listener the room list of every ready session, for as long as
/// each is in the list, and tell it when one leaves.
async fn push_account_rooms(list: SessionList, listener: Arc<dyn AccountRoomsListener>) {
    /// Ends the pumps with the task that owns them.
    struct Pumps(std::collections::HashMap<String, (String, tokio::task::AbortHandle)>);

    impl Drop for Pumps {
        fn drop(&mut self) {
            for (_, (_, handle)) in self.0.drain() {
                handle.abort();
            }
        }
    }

    let (_, mut stream) = list.subscribe_entries();
    let mut pumps = Pumps(std::collections::HashMap::new());

    loop {
        let ready = list.ready_sessions();

        pumps.0.retain(|session_id, (user_id, handle)| {
            let stays = ready
                .iter()
                .any(|session| session.session_id() == session_id);
            if !stays {
                handle.abort();
                listener.on_gone(session_id.clone(), user_id.clone());
            }
            stays
        });

        for session in ready {
            if pumps.0.contains_key(session.session_id()) {
                continue;
            }
            let rooms: Arc<dyn RoomListListener> = Arc::new(AccountRooms {
                session: session.clone(),
                listener: listener.clone(),
            });
            watch_sync_notifications(&session, listener.clone()).await;
            let pumped = session.clone();
            let handle = RUNTIME
                .spawn(async move { push_room_updates(&pumped, rooms).await })
                .abort_handle();
            pumps.0.insert(
                session.session_id().to_owned(),
                (session.user_id().to_string(), handle),
            );
        }

        if stream.next().await.is_none() {
            break;
        }
    }
}

/// The membership state of a room member.
#[derive(uniffi::Enum)]
pub enum FfiMembership {
    /// The user left the room, or was never in the room.
    Leave,
    /// The user is currently in the room.
    Join,
    /// The user was invited to the room.
    Invite,
    /// The user was banned from the room.
    Ban,
    /// The user knocked on the room.
    Knock,
    /// The user is in an unsupported membership state.
    Unsupported,
}

impl From<crate::session::Membership> for FfiMembership {
    fn from(value: crate::session::Membership) -> Self {
        use crate::session::Membership;
        match value {
            Membership::Leave => Self::Leave,
            Membership::Join => Self::Join,
            Membership::Invite => Self::Invite,
            Membership::Ban => Self::Ban,
            Membership::Knock => Self::Knock,
            Membership::Unsupported => Self::Unsupported,
        }
    }
}

/// The role of a room member, derived from their power level.
#[derive(uniffi::Enum)]
pub enum FfiMemberRole {
    /// A room creator, with infinite power level.
    Creator,
    /// An administrator.
    Administrator,
    /// A moderator.
    Moderator,
    /// A member with the room's default power level.
    Default,
    /// A member without enough power to send messages.
    Muted,
    /// A member with a power level that matches no other role.
    Custom,
}

impl From<crate::session::MemberRole> for FfiMemberRole {
    fn from(value: crate::session::MemberRole) -> Self {
        use crate::session::MemberRole;
        match value {
            MemberRole::Creator => Self::Creator,
            MemberRole::Administrator => Self::Administrator,
            MemberRole::Moderator => Self::Moderator,
            MemberRole::Default => Self::Default,
            MemberRole::Muted => Self::Muted,
            MemberRole::Custom => Self::Custom,
        }
    }
}

/// A member of a room.
#[derive(uniffi::Record)]
pub struct FfiMember {
    /// The Matrix ID of the member.
    pub user_id: String,
    /// The name the member displays as.
    pub display_name: String,
    /// Whether the display name is shared with another member.
    pub is_name_ambiguous: bool,
    /// The avatar of the member, if any.
    pub avatar_url: Option<String>,
    /// The power level of the member; `i64::MAX` stands for infinite.
    pub power_level: i64,
    /// The role of the member.
    pub role: FfiMemberRole,
    /// The membership state of the member.
    pub membership: FfiMembership,
}

impl From<&crate::session::Member> for FfiMember {
    fn from(member: &crate::session::Member) -> Self {
        use ruma::events::room::power_levels::UserPowerLevel;

        Self {
            user_id: member.user_id.to_string(),
            display_name: member.display_name_or_localpart(),
            is_name_ambiguous: member.is_name_ambiguous,
            avatar_url: member.avatar_url.as_ref().map(ToString::to_string),
            power_level: if let UserPowerLevel::Int(level) = member.power_level {
                level.into()
            } else {
                i64::MAX
            },
            role: member.role.into(),
            membership: member.membership.into(),
        }
    }
}

/// Something on the foreign side that wants to know when a room's member
/// list changes.
#[uniffi::export(with_foreign)]
pub trait MemberListListener: Send + Sync {
    /// The member list changed; here is all of it.
    fn on_update(&self, members: Vec<FfiMember>);
}

/// Where a room can be moved: the sidebar's category actions.
#[derive(uniffi::Enum)]
pub enum FfiTargetRoomCategory {
    /// Join or move the room into the favorite category.
    Favorite,
    /// Join or move the room into the normal category.
    Normal,
    /// Join or move the room into the low priority category.
    LowPriority,
    /// Leave the room.
    Left,
}

impl From<FfiTargetRoomCategory> for crate::session::TargetRoomCategory {
    fn from(value: FfiTargetRoomCategory) -> Self {
        match value {
            FfiTargetRoomCategory::Favorite => Self::Favorite,
            FfiTargetRoomCategory::Normal => Self::Normal,
            FfiTargetRoomCategory::LowPriority => Self::LowPriority,
            FfiTargetRoomCategory::Left => Self::Left,
        }
    }
}

/// The reply context of an event: what it replies to.
#[derive(uniffi::Record)]
pub struct FfiInReplyTo {
    /// The ID of the replied-to event.
    pub event_id: String,
    /// The sender of the replied-to event, when its details are loaded.
    pub sender: Option<String>,
    /// The display name of that sender, when it is known.
    pub sender_display_name: Option<String>,
    /// The body of the replied-to event, when its details are loaded.
    pub body: Option<String>,
}

/// One block of the document a text message presents.
///
/// The tree of quotes and lists is flattened, the way
/// [`crate::matrix::rich_text::Block`] describes: each block knows how deep
/// it sits, and the first block of a list item carries the item's marker.
#[derive(uniffi::Record)]
pub struct FfiRichBlock {
    /// What the block is.
    pub kind: FfiRichBlockKind,
    /// How many quotes the block sits in.
    pub quote_depth: u8,
    /// How many lists and disclosures the block sits in.
    pub indent: u8,
    /// The list marker, on the first block of a list item.
    pub marker: Option<String>,
    /// The runs of the block; empty for a rule or a code block.
    pub inlines: Vec<FfiRichInline>,
    /// Whether the block holds nothing but custom emoticons, which are then
    /// presented large, like a sticker.
    pub is_emoticons_only: bool,
}

/// What a block of a message is.
#[derive(uniffi::Enum)]
pub enum FfiRichBlockKind {
    /// A line of runs.
    Paragraph,
    /// A heading.
    Heading {
        /// The level, 1 to 6.
        level: u8,
    },
    /// Preformatted text, as a code block.
    Code {
        /// The language, if the message named one.
        language: Option<String>,
        /// The text, whitespace untouched.
        text: String,
    },
    /// A horizontal rule.
    Rule,
    /// The summary of a details disclosure; the blocks that follow at one
    /// more level of indentation are its content.
    Summary,
    /// A table. Its rows need not have the same number of cells.
    Table {
        /// The caption, shown above the table; empty when there is none.
        caption: Vec<FfiRichInline>,
        /// The rows, top to bottom.
        rows: Vec<FfiRichTableRow>,
    },
}

/// One row of a table in a message.
#[derive(uniffi::Record)]
pub struct FfiRichTableRow {
    /// Whether this is a header row.
    pub is_header: bool,
    /// The cells, in reading order.
    pub cells: Vec<FfiRichTableCell>,
}

/// One cell of a table in a message.
#[derive(uniffi::Record)]
pub struct FfiRichTableCell {
    /// Whether this is a header cell.
    pub is_header: bool,
    /// The runs of the cell; blocks inside it arrive as lines separated by
    /// newlines.
    pub inlines: Vec<FfiRichInline>,
}

/// One run of a line of a message.
#[derive(uniffi::Enum)]
pub enum FfiRichInline {
    /// Text with one appearance, possibly a link.
    Text {
        /// The text.
        text: String,
        /// Bold, from `b` and `strong`.
        bold: bool,
        /// Italic, from `i` and `em`.
        italic: bool,
        /// Underlined, from `u`.
        underline: bool,
        /// Struck through, from `s` and `del`.
        strikethrough: bool,
        /// Monospace, from `code`.
        code: bool,
        /// Superscript, from `sup`.
        superscript: bool,
        /// Subscript, from `sub`.
        subscript: bool,
        /// The foreground color of a `span`, as the message wrote it.
        color: Option<String>,
        /// The background color of a `span`, as the message wrote it.
        bg_color: Option<String>,
        /// The URI the run links to, if it is a link.
        link: Option<String>,
    },
    /// A mention, presented as a pill.
    Mention {
        /// What is mentioned.
        kind: FfiRichMention,
        /// The name to show on the pill.
        name: String,
    },
    /// A custom emoticon, presented as an image among the words.
    Emoticon {
        /// The `mxc:` URI of the image.
        uri: String,
        /// Its textual description.
        body: String,
    },
}

/// The authenticity shield of a message in an encrypted room.
///
/// A warning is the application's red shield — an unverified or mismatched
/// sender, a message sent in the clear — and a caveat its grey one. Most
/// messages carry neither, which is what keeps the two readable.
#[derive(uniffi::Record)]
pub struct FfiShield {
    /// Whether this is a warning rather than a caveat.
    pub is_warning: bool,
    /// Why the shield is shown.
    pub code: FfiShieldCode,
}

/// Why a message carries an authenticity shield.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiShieldCode {
    /// The authenticity of this message cannot be guaranteed on this
    /// device.
    AuthenticityNotGuaranteed,
    /// The device that sent this message is not known.
    UnknownDevice,
    /// The device that sent this message has not been verified by its
    /// owner.
    UnsignedDevice,
    /// The sender of this message has not been verified.
    UnverifiedIdentity,
    /// The sender of this message was verified once, and has changed
    /// identity since.
    VerificationViolation,
    /// The sender of this message does not match the device that encrypted
    /// it.
    MismatchedSender,
    /// This message was not encrypted, in a room that is.
    SentInClear,
}

/// Map the SDK's shield state to the FFI's.
fn ffi_shield(state: matrix_sdk_ui::timeline::TimelineEventShieldState) -> Option<FfiShield> {
    use matrix_sdk_ui::timeline::{TimelineEventShieldState, TimelineEventShieldStateCode as Code};

    let (is_warning, code) = match state {
        TimelineEventShieldState::Red { code } => (true, code),
        TimelineEventShieldState::Grey { code } => (false, code),
        TimelineEventShieldState::None => return None,
    };

    let code = match code {
        Code::AuthenticityNotGuaranteed => FfiShieldCode::AuthenticityNotGuaranteed,
        Code::UnknownDevice => FfiShieldCode::UnknownDevice,
        Code::UnsignedDevice => FfiShieldCode::UnsignedDevice,
        Code::UnverifiedIdentity => FfiShieldCode::UnverifiedIdentity,
        Code::VerificationViolation => FfiShieldCode::VerificationViolation,
        Code::MismatchedSender => FfiShieldCode::MismatchedSender,
        Code::SentInClear => FfiShieldCode::SentInClear,
    };

    Some(FfiShield { is_warning, code })
}

/// Who or what a mention in a message points at.
#[derive(uniffi::Enum)]
pub enum FfiRichMention {
    /// A user.
    User {
        /// The ID of the user.
        user_id: String,
    },
    /// A room, by ID or alias.
    Room {
        /// The ID or alias of the room.
        room_id_or_alias: String,
        /// The servers that can route to it, from the link.
        via: Vec<String>,
    },
    /// Everyone in the room.
    AtRoom,
}

impl From<crate::matrix::rich_text::Inline> for FfiRichInline {
    fn from(inline: crate::matrix::rich_text::Inline) -> Self {
        use crate::matrix::rich_text::{Inline, Mention};

        match inline {
            Inline::Text { text, style, link } => Self::Text {
                text,
                bold: style.bold,
                italic: style.italic,
                underline: style.underline,
                strikethrough: style.strikethrough,
                code: style.code,
                superscript: style.superscript,
                subscript: style.subscript,
                color: style.color,
                bg_color: style.bg_color,
                link,
            },
            Inline::Mention { mention, name } => Self::Mention {
                kind: match mention {
                    Mention::User { user_id } => FfiRichMention::User {
                        user_id: user_id.to_string(),
                    },
                    Mention::Room { uri } => FfiRichMention::Room {
                        room_id_or_alias: uri.id.to_string(),
                        via: uri.via.iter().map(ToString::to_string).collect(),
                    },
                    Mention::AtRoom => FfiRichMention::AtRoom,
                },
                name,
            },
            Inline::Emoticon { uri, body } => Self::Emoticon {
                uri: uri.to_string(),
                body,
            },
        }
    }
}

impl From<crate::matrix::rich_text::Block> for FfiRichBlock {
    fn from(block: crate::matrix::rich_text::Block) -> Self {
        use crate::matrix::rich_text::BlockKind;

        let is_emoticons_only = block.is_emoticons_only();
        let kind = match block.kind {
            BlockKind::Paragraph => FfiRichBlockKind::Paragraph,
            BlockKind::Heading { level } => FfiRichBlockKind::Heading { level },
            BlockKind::Code { language, text } => FfiRichBlockKind::Code { language, text },
            BlockKind::Rule => FfiRichBlockKind::Rule,
            BlockKind::Summary => FfiRichBlockKind::Summary,
            BlockKind::Table { caption, rows } => FfiRichBlockKind::Table {
                caption: caption.into_iter().map(Into::into).collect(),
                rows: rows
                    .into_iter()
                    .map(|row| FfiRichTableRow {
                        is_header: row.is_header,
                        cells: row
                            .cells
                            .into_iter()
                            .map(|cell| FfiRichTableCell {
                                is_header: cell.is_header,
                                inlines: cell.inlines.into_iter().map(Into::into).collect(),
                            })
                            .collect(),
                    })
                    .collect(),
            },
        };

        Self {
            kind,
            quote_depth: block.quote_depth,
            indent: block.indent,
            marker: block.marker,
            inlines: block.inlines.into_iter().map(Into::into).collect(),
            is_emoticons_only,
        }
    }
}

/// What a state event changed — the ones the timeline words, with the
/// strings the sentence needs.
#[derive(uniffi::Enum)]
pub enum FfiStateChange {
    /// The room name changed.
    Name {
        /// The new name; unset when it was removed.
        name: Option<String>,
    },
    /// The room topic changed.
    Topic {
        /// The new topic; unset when it was removed.
        topic: Option<String>,
    },
    /// The room avatar changed.
    Avatar,
    /// The room was created.
    Create,
    /// Encryption was enabled.
    Encryption,
    /// The join rules changed.
    JoinRules,
    /// The history visibility changed.
    HistoryVisibility,
    /// The canonical alias changed.
    CanonicalAlias,
    /// The pinned events changed.
    PinnedEvents,
    /// Something the timeline has no words for yet.
    Other,
}

/// One message found by an in-room search.
#[derive(uniffi::Record)]
pub struct FfiSearchResult {
    /// The ID of the found event.
    pub event_id: String,
    /// The user that sent it.
    pub sender: String,
    /// The body of the message.
    pub body: String,
    /// The timestamp, in milliseconds since the Unix epoch.
    pub timestamp: u64,
}

/// One room inside a space, as its hierarchy reports it.
#[derive(uniffi::Record)]
pub struct FfiSpaceChild {
    /// The ID of the room.
    pub room_id: String,
    /// The name of the room, if it has one.
    pub name: Option<String>,
    /// The topic of the room, if it has one.
    pub topic: Option<String>,
    /// How many members have joined it.
    pub num_joined_members: u64,
    /// Whether our own user has joined it.
    pub is_joined: bool,
    /// Whether this child is itself a space.
    pub is_space: bool,
    /// The avatar of the room, as an `mxc:` URI, when it has one.
    pub avatar_url: Option<String>,
    /// Whether the room can be read without joining it: world-readable
    /// and not encrypted (doc/peeking.md).
    pub can_peek: bool,
    /// How deep the room sits under the space that was asked for: 0 for
    /// its own children, 1 for the children of a subspace, and so on.
    pub depth: u32,
}

/// One emoji of the short auth string.
#[derive(uniffi::Record)]
pub struct FfiSasEmoji {
    /// The emoji symbol.
    pub symbol: String,
    /// The word naming it.
    pub description: String,
}

/// Something on the foreign side that wants to follow device
/// verifications.
#[uniffi::export(with_foreign)]
pub trait VerificationListener: Send + Sync {
    /// Another session asked to verify with this one.
    fn on_request(&self, flow_id: String, user_id: String);
    /// The short auth string is ready to compare.
    fn on_emojis(&self, flow_id: String, emojis: Vec<FfiSasEmoji>);
    /// The verification finished on both sides.
    fn on_done(&self, flow_id: String);
    /// The verification was cancelled.
    fn on_cancelled(&self, flow_id: String, reason: String);
}

/// Where account recovery stands.
#[derive(uniffi::Enum)]
pub enum FfiRecoveryState {
    /// The state is not known yet.
    Unknown,
    /// Recovery is set up and every secret is here.
    Enabled,
    /// Recovery is not set up.
    Disabled,
    /// Recovery is set up elsewhere and this session misses secrets —
    /// entering the recovery key completes it.
    Incomplete,
}

/// What a media event carries.
#[derive(uniffi::Enum)]
pub enum FfiMediaKind {
    /// An image.
    Image,
    /// A video.
    Video,
    /// An audio message, voice or otherwise.
    Audio,
    /// Any other file.
    File,
}

/// One reaction key on an event, aggregated over its senders.
#[derive(uniffi::Record)]
pub struct FfiReaction {
    /// The reaction key — usually an emoji.
    pub key: String,
    /// How many users sent this reaction.
    pub count: u64,
    /// Whether our own user is among them.
    pub is_own: bool,
}

/// One answer of a poll, counted — the core's `PollAnswer`.
#[derive(uniffi::Record, Clone)]
pub struct FfiPollAnswer {
    /// The ID a vote names the answer by.
    pub id: String,
    /// The words of the answer.
    pub text: String,
    /// How many users voted for it; zero while the results may not be
    /// shown.
    pub votes: u64,
    /// Whether our own user's vote counts for it.
    pub is_own_vote: bool,
    /// Whether the poll has ended and no answer has more votes.
    pub is_winner: bool,
}

/// A poll as it stands — the core's `Poll`.
#[derive(uniffi::Record, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "five separate facts about a poll, each read on its own"
)]
pub struct FfiPoll {
    /// What is asked.
    pub question: String,
    /// Whether the votes are visible while the poll runs, rather than
    /// only once it has ended.
    pub is_disclosed: bool,
    /// How many answers one user may choose.
    pub max_selections: u64,
    /// The answers, in the order they were written.
    pub answers: Vec<FfiPollAnswer>,
    /// How many users have a vote that counts.
    pub total_voters: u64,
    /// Whether the poll has ended.
    pub is_ended: bool,
    /// When it ended, in milliseconds since the Unix epoch.
    pub end_time: Option<u64>,
    /// Whether the counts may be shown. While this is false every answer's
    /// `votes` is zero and none is a winner.
    pub results_visible: bool,
    /// Whether the poll was edited after it was sent.
    pub is_edited: bool,
    /// Whether the poll is made of the stable `m.poll.*` events rather than
    /// the unstable `org.matrix.msc3381.poll.*` ones.
    pub is_stable: bool,
}

impl From<crate::session::Poll> for FfiPoll {
    fn from(poll: crate::session::Poll) -> Self {
        Self {
            question: poll.question,
            is_disclosed: poll.kind == crate::session::PollKind::Disclosed,
            max_selections: poll.max_selections,
            answers: poll
                .answers
                .into_iter()
                .map(|answer| FfiPollAnswer {
                    id: answer.id,
                    text: answer.text,
                    votes: answer.votes,
                    is_own_vote: answer.is_own_vote,
                    is_winner: answer.is_winner,
                })
                .collect(),
            total_voters: poll.total_voters,
            is_ended: poll.is_ended,
            end_time: poll.end_time,
            results_visible: poll.results_visible,
            is_edited: poll.is_edited,
            is_stable: poll.form == crate::session::PollForm::Stable,
        }
    }
}

/// Who voted for one answer of a poll — `poll_voters()`.
#[derive(uniffi::Record, Clone)]
pub struct FfiPollAnswerVoters {
    /// The ID of the answer, an `FfiPollAnswer::id`.
    pub answer_id: String,
    /// The user IDs of those whose vote counts for it, each once: in the
    /// order they voted for a stable poll, and by user ID for an unstable
    /// one. Empty while the results may not be shown.
    pub user_ids: Vec<String>,
}

/// What our own user's selections in the given poll become when the given
/// answer is pressed, or `None` when the press changes nothing: the poll
/// has ended, or it takes no more answers than are chosen.
///
/// `current` is what is chosen now as the screen shows it, which is ahead
/// of the poll while a vote is on its way; the core's `Poll::toggled()`
/// rule on it. Pressing a chosen answer takes it back; pressing another
/// replaces the choice of a single-choice poll and adds to the choices of
/// a multiple-choice one.
#[uniffi::export]
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands arguments over by value"
)]
pub fn poll_selections_after_press(
    poll: FfiPoll,
    current: Vec<String>,
    answer_id: String,
) -> Option<Vec<String>> {
    crate::session::toggle_poll_selection(
        &current,
        &answer_id,
        poll.max_selections,
        poll.is_ended,
        poll.answers.iter().map(|answer| answer.id.as_str()),
    )
}

/// A timeline item, as the message list needs it.
///
/// The event variant is big and the virtual variants are tiny; uniffi
/// lowers enums by value either way, so boxing would only move the cost.
#[allow(clippy::large_enum_variant)]
#[derive(uniffi::Enum)]
pub enum FfiTimelineItem {
    /// A message-like event.
    Event {
        /// The unique ID of the item within its timeline.
        unique_id: String,
        /// The globally unique event ID, once the server assigned one.
        event_id: Option<String>,
        /// The number of replies in the thread rooted here, if any.
        thread_replies: u64,
        /// The reactions on the event.
        reactions: Vec<FfiReaction>,
        /// The reply context of the event, if it is a reply.
        in_reply_to: Option<FfiInReplyTo>,
        /// Whether the event was edited.
        is_edited: bool,
        /// The users whose read receipts sit on this event, ourselves
        /// excluded by the SDK's own accounting.
        receipts: Vec<String>,
        /// The user that sent the event.
        sender: String,
        /// The display name of the sender, if it is known.
        sender_display_name: Option<String>,
        /// The timestamp of the event, in milliseconds since the Unix
        /// epoch.
        timestamp: u64,
        /// Whether our own user sent the event.
        is_own: bool,
        /// What kind of event this is.
        kind: FfiEventKind,
        /// The text of the event, as far as it has one.
        body: String,
        /// The document a text message presents — its formatted body when
        /// that is usable HTML, its plain body otherwise, with links and
        /// mentions detected either way. For a media message, the same of
        /// its caption. Empty for anything else.
        rich: Vec<FfiRichBlock>,
        /// The authenticity shield, in an encrypted room, when the message
        /// deserves one.
        shield: Option<FfiShield>,
        /// Whether the event is pinned in its room.
        is_pinned: bool,
        /// The first link of a text message that a preview card belongs
        /// under, when the room is not encrypted and previews are on.
        preview_url: Option<String>,
        /// How far a locally sent event got, `None` for remote echoes.
        send_state: Option<FfiSendState>,
        /// Why the event was not sent, when it was refused for good.
        send_failure: Option<FfiSendFailure>,
        /// How much of a local echo's media has been uploaded, between 0
        /// and 1, while the send queue reports it.
        upload_progress: Option<f32>,
    },
    /// A divider between two days.
    DateDivider {
        /// The timestamp of the day, in milliseconds since the Unix epoch.
        timestamp: u64,
    },
    /// The position of our own user's read marker.
    ReadMarker,
    /// The start of the timeline.
    TimelineStart,
}

/// Decode a blurhash into raw RGBA bytes at the given size.
///
/// Rendering at a couple dozen pixels a side and letting the UI scale it
/// up is the intended use — a blurhash holds no more detail than that.
#[uniffi::export]
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands arguments over by value"
)]
pub fn decode_blurhash(blurhash: String, width: u32, height: u32) -> Option<Vec<u8>> {
    blurhash::decode(&blurhash, width, height, 1.0).ok()
}

/// How far a locally sent event has got.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiSendState {
    /// Waiting in the send queue.
    Sending,
    /// The send failed, and re-enabling the queue can retry it.
    RecoverableError,
    /// The send failed for good (for example, too large).
    PermanentError,
    /// The server acknowledged the event.
    Sent,
}

/// Why a message was not sent.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiSendFailure {
    /// Our own user may not send this in the room.
    NotAllowed,
    /// The message or the file is too large.
    TooLarge,
    /// The encryption settings do not allow sending to somebody in the
    /// room.
    Untrusted,
    /// The file is gone from this device.
    MissingFile,
    /// None of the above.
    Other,
}

impl From<crate::session::SendFailureReason> for FfiSendFailure {
    fn from(value: crate::session::SendFailureReason) -> Self {
        use crate::session::SendFailureReason as Core;

        match value {
            Core::NotAllowed => Self::NotAllowed,
            Core::TooLarge => Self::TooLarge,
            Core::Untrusted => Self::Untrusted,
            Core::MissingFile => Self::MissingFile,
            Core::Other => Self::Other,
        }
    }
}

/// What a refused request was trying to do.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiRefusedAction {
    /// Add a reaction.
    Reaction,
    /// Edit a message.
    Edit,
    /// Remove a message.
    Removal,
    /// Answer or end a poll.
    Poll,
    /// Something else that has no row in the timeline.
    Other,
}

/// A request that was refused for good and undone, which nothing in the
/// timeline tells.
#[derive(uniffi::Record)]
pub struct FfiRefusedSend {
    /// The room it was for.
    pub room_id: String,
    /// What it was trying to do.
    pub action: FfiRefusedAction,
    /// Why it was refused.
    pub reason: FfiSendFailure,
    /// The text of a refused edit, so that it is not lost with it.
    pub text: Option<String>,
}

/// Something on the foreign side that wants to know what was refused.
#[uniffi::export(with_foreign)]
pub trait RefusedSendListener: Send + Sync {
    /// The given request was refused and undone.
    fn on_refused(&self, refused: FfiRefusedSend);
}

/// Something on the foreign side that wants to know whether messages can
/// be sent in a room.
#[uniffi::export(with_foreign)]
pub trait RoomSendListener: Send + Sync {
    /// Whether our own member may send messages, and whether a message that
    /// failed holds back the ones after it.
    fn on_update(&self, can_send_message: bool, is_blocked: bool);
}

/// The tasks feeding the two listeners above. Process-wide, as the
/// connection listener's is.
static REFUSED_SEND_LISTENER_HANDLE: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);
static ROOM_SEND_LISTENER_HANDLE: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

/// Put the given task in the given slot, ending the one it replaces.
fn replace_listener_task(
    slot: &Mutex<Option<tokio::task::AbortHandle>>,
    handle: Option<tokio::task::AbortHandle>,
) {
    let previous = std::mem::replace(&mut *slot.lock().expect("mutex is not poisoned"), handle);
    if let Some(previous) = previous {
        previous.abort();
    }
}

/// What is said about sending, and the sends that failed.
#[uniffi::export]
impl CoreApp {
    /// Tell the listener about the requests of the active session that are
    /// refused from now on. Replaces any previous listener; like the
    /// connection listener, it is set again when the account changes.
    pub fn set_refused_send_listener(&self, listener: Arc<dyn RefusedSendListener>) {
        use tokio::sync::broadcast::error::RecvError;

        let list = self.session_list.clone();
        let handle = RUNTIME
            .spawn(async move {
                let session = wait_for_ready_session(&list).await;
                let mut receiver = session.subscribe_refused_sends();
                // The channel lives as long as the session, which must not
                // be kept alive for it.
                drop(session);

                loop {
                    let refused = match receiver.recv().await {
                        Ok(refused) => refused,
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => break,
                    };

                    use crate::session::RefusedAction;
                    listener.on_refused(FfiRefusedSend {
                        room_id: refused.room_id.to_string(),
                        action: match refused.action {
                            RefusedAction::Reaction => FfiRefusedAction::Reaction,
                            RefusedAction::Edit => FfiRefusedAction::Edit,
                            RefusedAction::Removal => FfiRefusedAction::Removal,
                            RefusedAction::Poll => FfiRefusedAction::Poll,
                            RefusedAction::Other => FfiRefusedAction::Other,
                        },
                        reason: refused.reason.into(),
                        text: refused.text,
                    });
                }
            })
            .abort_handle();

        replace_listener_task(&REFUSED_SEND_LISTENER_HANDLE, Some(handle));
    }

    /// Tell the listener whether messages can be sent in the given room,
    /// now and on every change. Replaces any previous listener.
    pub fn set_room_send_listener(
        &self,
        room_id: String,
        listener: Arc<dyn RoomSendListener>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        let handle = RUNTIME
            .spawn(async move {
                let permissions = room.permissions();
                permissions.ensure_loaded().await;
                let mut states = permissions.subscribe();
                let mut blocked = room.subscribe_is_send_queue_blocked();
                let mut last = None;

                loop {
                    let next = (
                        permissions.state().can_send_message,
                        room.is_send_queue_blocked(),
                    );
                    if last != Some(next) {
                        last = Some(next);
                        listener.on_update(next.0, next.1);
                    }

                    tokio::select! {
                        next = states.next() => if next.is_none() { break },
                        next = blocked.next() => if next.is_none() { break },
                    }
                }
            })
            .abort_handle();

        replace_listener_task(&ROOM_SEND_LISTENER_HANDLE, Some(handle));
        Ok(())
    }

    /// Stop feeding the room's send listener.
    pub fn clear_room_send_listener(&self) {
        replace_listener_task(&ROOM_SEND_LISTENER_HANDLE, None);
    }
}

/// What kind of event a timeline item is.
#[derive(uniffi::Enum)]
pub enum FfiEventKind {
    /// A text-like message (`m.text`, `m.notice`, `m.emote`).
    Text,
    /// A call, as the timeline remembers it afterwards.
    Call {
        /// Whether the call carried video.
        has_video: bool,
        /// What became of it, when this session saw the answer.
        outcome: Option<FfiCallOutcome>,
    },
    /// A media message; the body is the caption or filename.
    Media {
        /// Whether the media is an image the timeline can show inline
        /// (fetch it with `get_timeline_media`).
        kind: FfiMediaKind,
        /// The blurhash of the media, to present until it arrives
        /// (decode it with `decode_blurhash`).
        blurhash: Option<String>,
        /// The width in pixels the sender declared, for a frame of the
        /// right shape before anything has been fetched.
        width: Option<u32>,
        /// The height in pixels the sender declared.
        height: Option<u32>,
        /// The size of the file in bytes, when the sender declared one.
        size: Option<u64>,
        /// How long a video or an audio runs, in milliseconds, when the
        /// sender declared it.
        duration_ms: Option<u64>,
        /// The MIME type, when the sender declared one.
        mime_type: Option<String>,
        /// The name of the file, as the specification computes it: the
        /// `filename` field when the event has one, its body otherwise.
        /// `None` for a sticker, which has no file name.
        filename: Option<String>,
        /// The caption, when the event really has one: a `filename` field
        /// that differs from the body, which is then the caption. `None`
        /// when the body is only the name of the file.
        caption: Option<String>,
        /// Whether an audio message is a voice message.
        is_voice: bool,
        /// Whether the picture is a sticker rather than an image message.
        is_sticker: bool,
        /// The waveform an audio message carries, each sample between 0
        /// and 1; empty when it carries none.
        waveform: Vec<f32>,
    },
    /// A shared location; the body describes it.
    Location {
        /// The `geo:` URI of the spot.
        geo_uri: String,
    },
    /// A poll; the body is its question.
    Poll {
        /// The poll as it stands: the answers counted, and whether it has
        /// ended.
        poll: FfiPoll,
    },
    /// A message that could not be decrypted.
    UnableToDecrypt {
        /// Why not; the UI words the sentence.
        cause: FfiUtdCause,
    },
    /// A redacted message.
    Redacted {
        /// The reason given with the removal, when there was one: a single
        /// line of plain text, already cut to a length that can be shown.
        reason: Option<String>,
    },
    /// A membership change; the UI words the sentence.
    Membership {
        /// The user whose membership changed.
        user: String,
        /// The display name of that user, when it is known.
        user_display_name: Option<String>,
        /// What happened.
        change: FfiMembershipChange,
    },
    /// A member changed their profile.
    ProfileChange {
        /// The user whose profile changed.
        user: String,
        /// The display name of that user, when it is known.
        user_display_name: Option<String>,
    },
    /// Another state event.
    OtherState {
        /// What changed.
        change: FfiStateChange,
    },
    /// Something not handled yet.
    Unsupported,
}

/// What happened to a user's membership — semantic, the UI's sentence to
/// make.
#[derive(uniffi::Enum)]
pub enum FfiMembershipChange {
    Joined,
    Left,
    Banned,
    Unbanned,
    Kicked,
    Invited,
    KickedAndBanned,
    InvitationAccepted,
    InvitationRejected,
    InvitationRevoked,
    Knocked,
    KnockAccepted,
    KnockRetracted,
    KnockDenied,
    /// The change could not be computed (first event, redaction, or a kind
    /// this version does not know).
    Unknown,
}

impl From<Option<matrix_sdk_ui::timeline::MembershipChange>> for FfiMembershipChange {
    fn from(value: Option<matrix_sdk_ui::timeline::MembershipChange>) -> Self {
        use matrix_sdk_ui::timeline::MembershipChange;

        match value {
            Some(MembershipChange::Joined) => Self::Joined,
            Some(MembershipChange::Left) => Self::Left,
            Some(MembershipChange::Banned) => Self::Banned,
            Some(MembershipChange::Unbanned) => Self::Unbanned,
            Some(MembershipChange::Kicked) => Self::Kicked,
            Some(MembershipChange::Invited) => Self::Invited,
            Some(MembershipChange::KickedAndBanned) => Self::KickedAndBanned,
            Some(MembershipChange::InvitationAccepted) => Self::InvitationAccepted,
            Some(MembershipChange::InvitationRejected) => Self::InvitationRejected,
            Some(MembershipChange::InvitationRevoked) => Self::InvitationRevoked,
            Some(MembershipChange::Knocked) => Self::Knocked,
            Some(MembershipChange::KnockAccepted) => Self::KnockAccepted,
            Some(MembershipChange::KnockRetracted) => Self::KnockRetracted,
            Some(MembershipChange::KnockDenied) => Self::KnockDenied,
            _ => Self::Unknown,
        }
    }
}

/// What a request for older history came to.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiPagination {
    /// A batch was loaded, or one is being loaded already, and there is
    /// more before it. A batch can hold nothing the timeline shows — the
    /// replies of a thread are hidden from the room's timeline — so this
    /// says nothing about whether any item was added.
    More,
    /// The start of the history is loaded; there is nothing before it.
    ReachedStart,
    /// The request failed, or there is no such timeline.
    Failed,
}

/// The thread the foreign side has open.
struct OpenThread {
    /// The room of the thread.
    room_id: String,
    /// The root event of the thread.
    root_event_id: String,
    /// The timeline the thread is displayed in.
    timeline: crate::session::Timeline,
}

/// The pinned events the foreign side has open.
struct OpenPinned {
    /// The room whose pinned events these are.
    room_id: String,
    /// The timeline they are displayed in.
    timeline: crate::session::Timeline,
}

/// The timeline focused on an event the foreign side has open.
struct OpenFocus {
    /// The room of the event.
    room_id: String,
    /// The event the timeline is centered on.
    event_id: String,
    /// The timeline itself.
    timeline: crate::session::Timeline,
}

/// The samples of a voice message's waveform as the wire takes them:
/// between 0 and 1, with anything that is not a number as silence.
fn clamped_waveform(waveform: Vec<f32>) -> Vec<f32> {
    waveform
        .into_iter()
        .map(|sample| {
            if sample.is_finite() {
                sample.clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// What the timeline sends for a GIF picked on the foreign side.
fn gif_selection(gif: FfiGif) -> crate::klipy::SelectedGif {
    crate::klipy::SelectedGif {
        url: gif.send_url,
        width: gif.send_width,
        height: gif.send_height,
        size: gif.send_size,
        slug: gif.slug,
        title: gif.title,
    }
}

/// The event content of a sticker from a pack.
fn sticker_content(sticker: FfiSticker) -> ruma::events::sticker::StickerEventContent {
    use ruma::events::{room::ImageInfo, sticker::StickerEventContent};

    let url = ruma::OwnedMxcUri::from(sticker.url);
    // The event carries the pack image's declared `info`
    // whole, as the application's `sticker_content` does.
    let info = sticker
        .info_json
        .as_deref()
        .and_then(|json| serde_json::from_str::<ImageInfo>(json).ok())
        .unwrap_or_default();

    StickerEventContent::new(sticker.body, info, url)
}

/// The body of a location message.
///
/// The embedder's sentence: the application's is translated and stamps
/// local time. UTC keeps this side off the platform's timezone database.
fn location_body(geo_uri: &str) -> String {
    let timestamp = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Iso8601::DEFAULT)
        .unwrap_or_default();

    format!("User Location {geo_uri} at {timestamp}")
}

/// The first of the given timelines that holds the given event among its
/// loaded items, and the room's own when none does — which is also where
/// an event nobody has loaded is best asked after.
async fn timeline_holding(
    room: &Room,
    shown: Vec<crate::session::Timeline>,
    event_id: &ruma::EventId,
) -> crate::session::Timeline {
    let live = room.live_timeline();
    if live.holds_event(event_id).await {
        return live;
    }
    for timeline in shown {
        if timeline.holds_event(event_id).await {
            return timeline;
        }
    }
    live
}

/// Load one batch of newer events into the given timeline, and say where
/// that leaves it. Only a timeline focused on an event has anything newer
/// to load; any other is at its end already.
async fn paginate_one_batch_forwards(timeline: crate::session::Timeline) -> FfiPagination {
    RUNTIME
        .spawn(async move {
            if timeline.matrix_timeline().await.is_none() {
                return FfiPagination::Failed;
            }

            // The request's own outcome: the timeline's state is shared
            // with the other direction, whose failure it would report here.
            let succeeded = timeline.paginate_forwards().await;

            if timeline.has_reached_end() {
                FfiPagination::ReachedStart
            } else if !succeeded {
                FfiPagination::Failed
            } else {
                FfiPagination::More
            }
        })
        .await
        .expect("task was not aborted")
}

/// Load one batch of older events into the given timeline, and say where
/// that leaves it.
async fn paginate_one_batch(timeline: crate::session::Timeline) -> FfiPagination {
    // The timeline may still have to be built, which spawns onto the
    // runtime and so has to run on it.
    RUNTIME
        .spawn(async move {
            // A timeline that was never built refuses to paginate, and the
            // request that follows opening a room or a thread can get here
            // before the listener's task has built it.
            if timeline.matrix_timeline().await.is_none() {
                return FfiPagination::Failed;
            }

            let succeeded = timeline.paginate_backwards().await;

            if timeline.has_reached_start() {
                FfiPagination::ReachedStart
            } else if !succeeded {
                FfiPagination::Failed
            } else {
                FfiPagination::More
            }
        })
        .await
        .expect("task was not aborted")
}

/// Something on the foreign side that wants to know when a room's timeline
/// changes.
#[uniffi::export(with_foreign)]
pub trait TimelineListener: Send + Sync {
    /// The timeline changed; here is all of it.
    fn on_update(&self, items: Vec<FfiTimelineItem>);
}

/// Something on the foreign side that wants to know who is typing in a
/// room.
#[uniffi::export(with_foreign)]
pub trait TypingListener: Send + Sync {
    /// The set of typing users changed; our own user is never included.
    fn on_update(&self, user_ids: Vec<String>);
}

/// The toggleable per-session settings, as the settings screen needs
/// them.
#[derive(uniffi::Record)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one switch per setting, as the settings screen lists them"
)]
pub struct FfiSessionSettings {
    /// Whether notifications are enabled for this session.
    pub notifications_enabled: bool,
    /// Whether read receipts are public.
    pub public_read_receipts_enabled: bool,
    /// Whether typing notifications are sent.
    pub typing_enabled: bool,
    /// Whether URL previews are shown under messages in unencrypted rooms.
    pub url_previews_enabled: bool,
    /// Whether a removed message leaves a row in the timeline.
    pub show_removed_messages: bool,
    /// Whether our own presence is shared with the homeserver.
    pub share_presence: bool,
}

/// The core, as one object the foreign side holds.
#[derive(uniffi::Object)]
pub struct CoreApp {
    /// The list of logged-in sessions.
    session_list: SessionList,
    /// The task pushing room updates to the foreign listener.
    listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The task pushing every account's room updates to the foreign
    /// listener.
    account_rooms_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The task pushing timeline updates to the foreign listener.
    timeline_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The task pushing typing updates to the foreign listener.
    typing_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The task pushing thread-timeline updates to the foreign listener.
    thread_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The thread the thread listener follows, with its timeline.
    open_thread: Mutex<Option<OpenThread>>,
    /// The task feeding the pinned-events listener.
    pinned_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The pinned events the pinned listener follows, with their timeline.
    open_pinned: Mutex<Option<OpenPinned>>,
    /// The task feeding the focused-timeline listener.
    focus_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The timeline focused on an event the focus listener follows.
    open_focus: Mutex<Option<OpenFocus>>,
    /// The verification listener and the flows in progress.
    verification: Arc<VerificationBridge>,
    /// The task feeding the member-list listener.
    member_list_listener_handle: Mutex<Option<tokio::task::AbortHandle>>,
    /// The login the discovery step started, kept for the flow's next
    /// step (password, SSO, OAuth, registration, password reset).
    pending_login: Mutex<Option<crate::login::LoginFlow>>,
    /// The calls in flight and the listener following them.
    calls: Arc<CallBridge>,
}

#[uniffi::export]
impl CoreApp {
    /// Create the core. [`init_core()`] must have been called.
    #[uniffi::constructor]
    #[must_use]
    pub fn new() -> Arc<Self> {
        // This embedder draws polls, so its timelines hold them.
        crate::session::set_polls_in_timelines(true);

        Arc::new(Self {
            session_list: SessionList::new(),
            listener_handle: Mutex::new(None),
            account_rooms_handle: Mutex::new(None),
            timeline_listener_handle: Mutex::new(None),
            typing_listener_handle: Mutex::new(None),
            thread_listener_handle: Mutex::new(None),
            open_thread: Mutex::new(None),
            pinned_listener_handle: Mutex::new(None),
            open_pinned: Mutex::new(None),
            focus_listener_handle: Mutex::new(None),
            open_focus: Mutex::new(None),
            verification: Arc::new(VerificationBridge::default()),
            member_list_listener_handle: Mutex::new(None),
            pending_login: Mutex::new(None),
            calls: Arc::new(CallBridge::default()),
        })
    }

    /// Restore the sessions stored on this device.
    pub async fn restore_sessions(&self) {
        let list = self.session_list.clone();
        RUNTIME
            .spawn(async move { list.restore_sessions().await })
            .await
            .expect("task was not aborted");
    }

    /// Whether a session is logged in and running.
    ///
    /// Restoration is asynchronous: after [`Self::restore_sessions()`] this
    /// turns true once the stored session has finished coming up.
    #[must_use]
    pub fn has_ready_session(&self) -> bool {
        self.first_ready_session().is_some()
    }

    /// Whether there are sessions on this device, in any state.
    #[must_use]
    pub fn has_sessions(&self) -> bool {
        !self.session_list.is_empty()
    }

    /// The Matrix user ID of the first ready session, if any.
    #[must_use]
    pub fn session_user_id(&self) -> Option<String> {
        self.first_ready_session()
            .map(|session| session.user_id().to_string())
    }

    /// The display name of the first ready session's user, if it is known.
    #[must_use]
    pub fn session_display_name(&self) -> Option<String> {
        self.first_ready_session()
            .and_then(|session| session.profile().display_name)
    }

    /// Log in with a password on the given homeserver.
    pub async fn login_with_password(
        &self,
        homeserver: String,
        username: String,
        password: String,
    ) -> Result<(), CoreError> {
        // The application logs in with the client its discovery built; the
        // Kotlin flow discovers before it shows the password page, so the
        // pending login is that client. Without one — a caller that skipped
        // discovery — the homeserver is discovered here first.
        let flow = match self.pending_login_flow() {
            Ok(flow) => flow,
            Err(_) => crate::login::LoginFlow::discover(&homeserver, true)
                .await
                .map_err(CoreError::from)?,
        };

        flow.login_with_password(&username, &password)
            .await
            .map_err(CoreError::from)?;

        self.adopt_login(flow).await
    }

    /// What the given homeserver offers for logging in, per the
    /// application's discovery: the OAuth 2.0 API when its metadata
    /// resolves, the Matrix native flows otherwise. The client built
    /// here is kept for the flow's next step.
    pub async fn discover_login(&self, homeserver: String) -> Result<FfiLoginMethods, CoreError> {
        use crate::login::LoginApi;

        // Always with autodiscovery: the application's advanced dialog can
        // turn it off for a typed URL, and the Kotlin flow has no such
        // dialog.
        let flow = crate::login::LoginFlow::discover(&homeserver, true)
            .await
            .map_err(CoreError::from)?;

        let (supports_password, supports_sso, supports_oauth) = match flow.api() {
            LoginApi::OAuth => (false, false, true),
            LoginApi::Matrix {
                supports_password,
                supports_sso,
            } => (supports_password, supports_sso, false),
        };
        let methods = FfiLoginMethods {
            homeserver_url: flow.homeserver().to_string(),
            supports_password,
            supports_sso,
            supports_oauth,
        };

        *self.pending_login.lock().expect("mutex is not poisoned") = Some(flow);
        Ok(methods)
    }

    /// The Matrix SSO URL to open in the browser; the redirect carries
    /// the login token back on the application's fixed Android scheme.
    pub async fn sso_login_url(&self) -> Result<String, CoreError> {
        let flow = self.pending_login_flow()?;

        flow.sso_url(&android_redirect_uri())
            .await
            .map(|url| url.to_string())
            .map_err(CoreError::from)
    }

    /// Finish a Matrix SSO login with the token the redirect carried.
    pub async fn finish_sso_login(&self, login_token: String) -> Result<(), CoreError> {
        let flow = self.pending_login_flow()?;

        flow.finish_sso_login(crate::login::SsoCallback::Token(login_token))
            .await
            .map_err(CoreError::from)?;

        self.adopt_login(flow).await
    }

    /// The OAuth 2.0 authorization URL to open in the browser, with the
    /// application's exact client registration.
    pub async fn oauth_login_url(&self) -> Result<String, CoreError> {
        let flow = self.pending_login_flow()?;

        // Never to create an account: the Kotlin flow creates one through
        // the Matrix native register endpoint only.
        flow.oauth_authorization(android_redirect_uri(), false)
            .await
            .map(|data| data.url.to_string())
            .map_err(CoreError::from)
    }

    /// Finish an OAuth 2.0 login with the query string the redirect
    /// carried.
    pub async fn finish_oauth_login(&self, redirect_query: String) -> Result<(), CoreError> {
        use matrix_sdk::utils::UrlOrQuery;

        let flow = self.pending_login_flow()?;

        flow.finish_oauth_login(UrlOrQuery::Query(redirect_query))
            .await
            .map_err(CoreError::from)?;

        self.adopt_login(flow).await
    }

    /// Create an account on the discovered homeserver, walking the
    /// stages a headless client can answer (dummy, and terms — creating
    /// the account is accepting them). Anything more wants a browser.
    pub async fn register_user(&self, username: String, password: String) -> Result<(), CoreError> {
        use crate::login::{AuthStage, RegisterError};

        let flow = self.pending_login_flow()?;

        // The application's `AuthDialog` loop, without the dialog: the
        // stages it would have shown a page for are the ones this cannot
        // answer.
        let mut auth = None;
        for _attempt in 0..4 {
            match flow.register(&username, &password, auth.take()).await {
                Ok(()) => return self.adopt_login(flow).await,
                Err(RegisterError::Uiaa(uiaa_info)) => {
                    let stage = AuthStage::next(&uiaa_info, AuthStage::WITHOUT_INPUT);
                    auth = stage
                        .and_then(|stage| stage.auth_data_without_input())
                        .ok_or_else(|| CoreError::Failed {
                            msg: "This homeserver asks for steps this app cannot answer yet"
                                .to_owned(),
                        })
                        .map(Some)?;
                }
                Err(register_error) => return Err(register_error.into()),
            }
        }

        Err(CoreError::Failed {
            msg: "Could not create account".to_owned(),
        })
    }

    /// Ask the homeserver to email a password-reset link.
    pub async fn request_password_reset(&self, email: String) -> Result<FfiResetHandle, CoreError> {
        let flow = self.pending_login_flow()?;

        // Always a first send: the handle carries no address or attempt
        // count, so a resend from this side is a new session rather than
        // the application's bumped attempt on the same one.
        let session = flow
            .request_password_reset_email(&email, None)
            .await
            .map_err(CoreError::from)?;

        Ok(FfiResetHandle {
            sid: session.sid.to_string(),
            client_secret: session.client_secret.to_string(),
        })
    }

    /// Set the new password once the emailed link was opened, signing
    /// every other session out, as the application does.
    pub async fn reset_password(
        &self,
        new_password: String,
        handle: FfiResetHandle,
    ) -> Result<(), CoreError> {
        let flow = self.pending_login_flow()?;

        let sid = ruma::SessionId::parse(handle.sid).map_err(|_| CoreError::Failed {
            msg: "Invalid reset session".to_owned(),
        })?;
        let client_secret =
            ruma::ClientSecret::parse(handle.client_secret).map_err(|_| CoreError::Failed {
                msg: "Invalid reset secret".to_owned(),
            })?;
        // The address and the attempt count only matter for a resend,
        // which the handle cannot ask for.
        let session = crate::login::EmailSession {
            address: String::new(),
            sid,
            client_secret,
            send_attempt: 1,
        };

        flow.reset_password(&session, &new_password)
            .await
            .map_err(CoreError::from)
    }

    /// Follow 1:1 calls with the given listener: the core speaks
    /// `m.call.*` and hands the embedder the session descriptions and
    /// candidates that WebRTC needs, as the parity plan's split says.
    ///
    /// Replaces any previous listener; registering starts watching.
    pub fn set_call_listener(&self, listener: Arc<dyn CallListener>) {
        let bridge = self.calls.clone();
        *bridge.listener.lock().expect("mutex is not poisoned") = Some(listener);

        // The core's `Calls` installs the handlers when the session is
        // prepared and keeps the one active call; this follows that call
        // and turns what the core hears into the listener's five calls.
        let list = self.session_list.clone();
        let followers = bridge.clone();
        let handle = RUNTIME
            .spawn(async move {
                let session = wait_for_ready_session(&list).await;
                let calls = session.calls().clone();
                let mut active = calls.subscribe_active_call();
                let mut followed: Option<String> = None;

                loop {
                    if let Some(call) = calls.active_call() {
                        let call_id = call.call_id().to_string();
                        if followed.as_ref() != Some(&call_id) {
                            followed = Some(call_id);
                            followers.clone().follow(call);
                        }
                    }

                    if active.next().await.is_none() {
                        break;
                    }
                }
            })
            .abort_handle();

        if let Some(previous) = bridge
            .watch_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Place a call: send `m.call.invite` with the offer the embedder's
    /// WebRTC produced, and return the call ID everything else uses.
    pub async fn place_call(
        &self,
        room_id: String,
        invitee: String,
        sdp: String,
    ) -> Result<String, CoreError> {
        let session = self.session()?;
        let room = self.room(&room_id)?;

        // The invitee is the room's one other member, as the application
        // addresses it; the one handed over is only checked against it.
        // The member list may have to load, which spawns onto the runtime.
        let call = RUNTIME
            .spawn(async move { session.calls().place(&room, sdp).await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)?;

        if let Some(remote) = call.remote_user_id()
            && remote.as_str() != invitee.trim()
        {
            tracing::warn!("The call was placed to {remote}, not to the {invitee} asked for");
        }

        Ok(call.call_id().to_string())
    }

    /// Answer a call with the embedder's answer description.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn answer_call(&self, call_id: String, sdp: String) -> Result<(), CoreError> {
        let session = self.session()?;

        session
            .calls()
            .accept(&call_id, sdp)
            .map_err(CoreError::from)
    }

    /// Send gathered ICE candidates. Both `sdp_mid` and the media-line
    /// index ride along: the specification asks for one, and clients in
    /// the wild want the other.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn send_call_candidates(
        &self,
        call_id: String,
        candidates: Vec<FfiIceCandidate>,
        end_of_candidates: bool,
    ) -> Result<(), CoreError> {
        use ruma::{UInt, events::call::candidates::Candidate};

        let call = self.call(&call_id)?;

        // Queued rather than sent: the application batches its candidates
        // after the invite or the answer, and the end of gathering sends
        // whatever is left with the empty candidate that says so.
        let list: Vec<Candidate> = candidates
            .into_iter()
            .map(|candidate| {
                let mut queued = Candidate::new(candidate.candidate);
                queued.sdp_mid = candidate.sdp_mid;
                queued.sdp_m_line_index = Some(UInt::from(candidate.sdp_m_line_index));
                queued
            })
            .collect();
        call.add_local_candidates(list);

        if end_of_candidates {
            call.local_gathering_done();
        }

        Ok(())
    }

    /// Offer or accept a new session description mid-call — what the
    /// application sends when the camera comes on partway through.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn send_call_negotiate(
        &self,
        call_id: String,
        sdp: String,
        session_type: String,
    ) -> Result<(), CoreError> {
        let call = self.call(&call_id)?;

        call.send_negotiate(sdp, session_type == "answer");

        Ok(())
    }

    /// Tell the other end what this end has muted, as the application's
    /// `send_stream_metadata` does.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn send_call_stream_metadata(
        &self,
        call_id: String,
        stream_id: String,
        audio_muted: bool,
        video_muted: bool,
    ) -> Result<(), CoreError> {
        let call = self.call(&call_id)?;

        // The stream is the one our own description named; the embedder's
        // name for it is the fallback when the description named none.
        call.set_local_stream_id_if_missing(stream_id);
        call.set_muted(audio_muted, video_muted);

        Ok(())
    }

    /// Hang up a call that was placed or answered.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn hangup_call(&self, call_id: String) -> Result<(), CoreError> {
        let call = self.call(&call_id)?;

        call.hangup();

        Ok(())
    }

    /// Decline an incoming call.
    #[allow(
        clippy::unused_async,
        reason = "the signature is the bindings'; the core answers without waiting"
    )]
    pub async fn reject_call(&self, call_id: String) -> Result<(), CoreError> {
        let call = self.call(&call_id)?;

        // Only a ringing call is declined; the application's `reject` does
        // nothing for any other state.
        call.reject();

        Ok(())
    }

    /// The ICE servers the homeserver hands out, with the credentials
    /// that go with them and how long they last.
    pub async fn turn_servers(&self) -> FfiTurnServers {
        let Ok(session) = self.session() else {
            return FfiTurnServers::default();
        };

        // Kept until they go stale, as the application keeps them; the
        // URIs come sorted so that a relay over UDP is the one a call
        // gets. No TURN is not no call: a local network often carries one
        // on host candidates alone.
        RUNTIME
            .spawn(async move { session.calls().turn_credentials_raw().await })
            .await
            .expect("task was not aborted")
            .map_or_else(FfiTurnServers::default, |raw| FfiTurnServers {
                uris: raw.uris,
                username: raw.username,
                password: raw.password,
                ttl_seconds: raw.ttl.as_secs(),
            })
    }

    /// The rooms of the first ready session, as of now.
    #[must_use]
    pub fn rooms(&self) -> Vec<FfiRoom> {
        self.first_ready_session().map_or_else(Vec::new, |session| {
            session
                .room_list()
                .snapshot()
                .iter()
                .map(FfiRoom::from)
                .collect()
        })
    }

    /// Give the room list of the first ready session to the given listener,
    /// now and on every change.
    ///
    /// Replaces any previous listener.
    pub fn set_room_list_listener(&self, listener: Arc<dyn RoomListListener>) {
        let list = self.session_list.clone();

        let handle = RUNTIME
            .spawn(async move {
                let session = wait_for_ready_session(&list).await;
                push_room_updates(&session, listener).await;
            })
            .abort_handle();

        if let Some(previous) = self
            .listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Give the room list of every account on this device to the given
    /// listener, now and on every change, whichever account is the active
    /// one. An account that signs in later joins by itself, and one that
    /// leaves is announced through `on_gone`.
    ///
    /// Replaces any previous listener of this kind; unlike
    /// [`Self::set_room_list_listener()`] it never needs arming again.
    pub fn set_account_rooms_listener(&self, listener: Arc<dyn AccountRoomsListener>) {
        let handle = RUNTIME
            .spawn(push_account_rooms(self.session_list.clone(), listener))
            .abort_handle();

        if let Some(previous) = self
            .account_rooms_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Give the room's pinned events to the given listener, now and on
    /// every change.
    ///
    /// Replaces any previous pinned listener.
    pub fn set_pinned_listener(&self, room_id: String, listener: Arc<dyn TimelineListener>) {
        self.clear_pinned_listener();

        let Some(session) = self.first_ready_session() else {
            return;
        };
        let Ok(room) = self.room(&room_id) else {
            return;
        };

        // Kept for as long as the listener is, as the thread's is: what
        // the list shows is looked up in this timeline by its unique ID —
        // a picture to fetch, say — and one made for the lookup would not
        // hold the same items under the same IDs.
        let timeline = room.pinned_timeline();
        *self.open_pinned.lock().expect("mutex is not poisoned") = Some(OpenPinned {
            room_id,
            timeline: timeline.clone(),
        });

        let handle = RUNTIME
            .spawn(push_pinned_items(timeline, session, room, listener))
            .abort_handle();

        if let Some(previous) = self
            .pinned_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Stop feeding the pinned-events listener.
    pub fn clear_pinned_listener(&self) {
        self.open_pinned
            .lock()
            .expect("mutex is not poisoned")
            .take();

        if let Some(previous) = self
            .pinned_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            previous.abort();
        }
    }

    /// Give the member list of the given room to the given listener, now
    /// and on every change.
    ///
    /// Replaces any previous member-list listener; v1 watches one room at
    /// a time, which is what one screen shows.
    pub fn set_member_list_listener(&self, room_id: String, listener: Arc<dyn MemberListListener>) {
        let session = self.first_ready_session();

        let handle = RUNTIME
            .spawn(async move {
                let Some(session) = session else { return };
                let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
                    return;
                };
                let Some(room) = session.room_list().get(&room_id) else {
                    return;
                };

                let member_list = room.member_list();
                let (members, stream) = member_list.subscribe();

                listener.on_update(members.iter().map(FfiMember::from).collect());

                let mut members = members;
                let mut stream = std::pin::pin!(stream);
                while let Some(diffs) = stream.next().await {
                    for diff in diffs {
                        diff.apply(&mut members);
                    }
                    listener.on_update(members.iter().map(FfiMember::from).collect());
                }
            })
            .abort_handle();

        if let Some(previous) = self
            .member_list_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Stop feeding the member-list listener.
    pub fn clear_member_list_listener(&self) {
        if let Some(previous) = self
            .member_list_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            previous.abort();
        }
    }

    /// Fetch the avatar at the given MXC URI into a file, returning its
    /// path.
    pub async fn get_avatar(&self, mxc_uri: String, size: u32) -> Option<String> {
        let session = self.first_ready_session()?;

        Self::avatar_file(session, mxc_uri, size).await
    }

    /// [`Self::get_avatar()`] through the given account's session rather
    /// than the active one: the picture beside a notification belongs to
    /// the account the notification is for, whose homeserver is the one
    /// that can be asked for it.
    pub async fn get_avatar_as(
        &self,
        user_id: String,
        mxc_uri: String,
        size: u32,
    ) -> Option<String> {
        let session = self.session_of(&user_id).ok()?;

        Self::avatar_file(session, mxc_uri, size).await
    }
}

impl CoreApp {
    /// The avatar behind the given URI as a file, fetched through the
    /// given session.
    async fn avatar_file(session: Session, mxc_uri: String, size: u32) -> Option<String> {
        RUNTIME
            .spawn(async move {
                let avatar_url: ruma::OwnedMxcUri = mxc_uri.into();

                crate::matrix::media::get_avatar_file(&session.client(), &avatar_url, size)
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }
}

#[uniffi::export]
impl CoreApp {
    /// Give the timeline of the given room to the given listener, now and
    /// on every change.
    ///
    /// Replaces any previous timeline listener; v1 watches one room at a
    /// time, which is what one screen shows.
    pub fn set_timeline_listener(&self, room_id: String, listener: Arc<dyn TimelineListener>) {
        let session = self.first_ready_session();

        let handle = RUNTIME
            .spawn(async move {
                let Some(session) = session else { return };
                let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
                    return;
                };
                let Some(room) = session.room_list().get(&room_id) else {
                    return;
                };

                push_timeline_items(room.live_timeline(), session, room, listener).await;
            })
            .abort_handle();

        if let Some(previous) = self
            .timeline_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Stop feeding the timeline listener: the room was closed, or its
    /// account is no longer the one on screen. Until this existed the task
    /// went on converting the whole item list on every update of the room
    /// last opened, and kept its session and room alive.
    pub fn clear_timeline_listener(&self) {
        if let Some(previous) = self
            .timeline_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            previous.abort();
        }
    }

    /// The current session's settings.
    #[must_use]
    pub fn session_settings(&self) -> Option<FfiSessionSettings> {
        let session = self.first_ready_session()?;
        let settings = session.settings();

        Some(FfiSessionSettings {
            notifications_enabled: settings.notifications_enabled(),
            public_read_receipts_enabled: settings.public_read_receipts_enabled(),
            typing_enabled: settings.typing_enabled(),
            url_previews_enabled: settings.url_previews_enabled(),
            show_removed_messages: settings.show_removed_messages(),
            share_presence: settings.share_presence(),
        })
    }

    /// Drop any stale offline claim and find out fresh.
    ///
    /// For the moment the application comes back to the foreground: what
    /// the session last learned about its connection predates a background
    /// freeze, and a backoff measured against a network that no longer
    /// exists is not worth sleeping out.
    pub fn recheck_connectivity(&self) {
        if let Some(session) = self.first_ready_session() {
            session.recheck_connectivity();
        }
    }

    /// While the active session is offline, ask its homeserver one small
    /// question, and start syncing again at once if it answers. Returns
    /// whether the session is, or now ought to be, connected.
    ///
    /// A sync that keeps failing is retried on a backoff that reaches
    /// thirty seconds, and nothing told the session when the homeserver
    /// came back before the wait was over: the embedder's bar went on
    /// saying it could not be reached for half a minute after it could.
    /// The session's own probe is a TCP dial, which a proxy or a tunnel in
    /// front of a dead homeserver answers, so it cannot be what decides
    /// here; an authenticated request can. The embedder calls this every
    /// few seconds for as long as it is showing the bar.
    pub async fn retry_connection(&self) -> bool {
        let Some(session) = self.first_ready_session() else {
            return false;
        };
        if !session.is_offline() {
            return true;
        }

        let client = session.client();
        let answered = RUNTIME
            .spawn(async move {
                tokio::time::timeout(std::time::Duration::from_secs(5), client.whoami())
                    .await
                    .is_ok_and(|response| response.is_ok())
            })
            .await
            .expect("task was not aborted");

        if answered {
            session.recheck_connectivity();
        }
        answered
    }

    /// Set whether notifications are enabled for this session.
    pub fn set_notifications_enabled(&self, enabled: bool) {
        if let Some(session) = self.first_ready_session() {
            session.settings().set_notifications_enabled(enabled);
        }
    }

    /// Set whether read receipts are public for this session.
    pub fn set_public_read_receipts_enabled(&self, enabled: bool) {
        if let Some(session) = self.first_ready_session() {
            session.settings().set_public_read_receipts_enabled(enabled);
        }
    }

    /// Set whether typing notifications are sent for this session.
    pub fn set_typing_enabled(&self, enabled: bool) {
        if let Some(session) = self.first_ready_session() {
            session.settings().set_typing_enabled(enabled);
        }
    }

    /// Set whether URL previews are shown under messages.
    pub fn set_url_previews_enabled(&self, enabled: bool) {
        if let Some(session) = self.first_ready_session() {
            session.settings().set_url_previews_enabled(enabled);
        }
    }

    /// Set whether a removed message leaves a row in the timeline. The
    /// timelines that are open follow at once.
    pub fn set_show_removed_messages(&self, show: bool) {
        if let Some(session) = self.first_ready_session() {
            session.settings().set_show_removed_messages(show);
        }
    }

    /// Set whether our own presence is shared with the homeserver, and
    /// tell the homeserver so.
    pub async fn set_share_presence(&self, share: bool) -> Result<(), CoreError> {
        let session = self.session()?;
        session.settings().set_share_presence(share);

        RUNTIME
            .spawn(async move { session.presence_list().share_own_presence(share).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not change presence sharing: {error}"),
            })
    }

    /// The presence of the given user, as far as sync has told us.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the FFI hands over an owned string"
    )]
    pub fn user_presence(&self, user_id: String) -> FfiUserPresence {
        use crate::session::Presence;

        let Some(session) = self.first_ready_session() else {
            return FfiUserPresence::default();
        };
        let Ok(user_id) = ruma::UserId::parse(&user_id) else {
            return FfiUserPresence::default();
        };

        let presence = session.presence_list().get(&user_id);
        FfiUserPresence {
            presence: match presence.presence {
                Presence::Unknown => FfiPresence::Unknown,
                Presence::Online => FfiPresence::Online,
                Presence::Unavailable => FfiPresence::Unavailable,
                Presence::Offline => FfiPresence::Offline,
            },
            status_message: presence.status_message,
            last_active_ago: presence.last_active_ago,
            currently_active: presence.currently_active,
        }
    }

    /// Save the composer's draft for the given room, so it is there when
    /// the room is opened again — the application saves it the same way.
    pub async fn save_draft(&self, room_id: String, text: String) -> Result<(), CoreError> {
        use matrix_sdk::{ComposerDraft, ComposerDraftType};

        let room = self.room(&room_id)?;
        let matrix_room = room.matrix_room().clone();

        RUNTIME
            .spawn(async move {
                if text.trim().is_empty() {
                    matrix_room.clear_composer_draft(None).await
                } else {
                    matrix_room
                        .save_composer_draft(
                            ComposerDraft {
                                plain_text: text,
                                html_text: None,
                                draft_type: ComposerDraftType::NewMessage,
                                attachments: Vec::new(),
                            },
                            None,
                        )
                        .await
                }
            })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not save the draft: {error}"),
            })
    }

    /// The composer's saved draft for the given room, if any.
    pub async fn load_draft(&self, room_id: String) -> Option<String> {
        let room = self.room(&room_id).ok()?;
        let matrix_room = room.matrix_room().clone();

        RUNTIME
            .spawn(async move { matrix_room.load_composer_draft(None).await })
            .await
            .expect("task was not aborted")
            .ok()
            .flatten()
            .map(|draft| draft.plain_text)
            .filter(|text| !text.is_empty())
    }

    /// Forget a session that could not be restored: its stored secret and
    /// data go, and it leaves the list. A ready session logs out instead.
    pub async fn remove_session(&self, session_id: String) -> Result<(), CoreError> {
        let Some(entry) = self.session_list.get(&session_id) else {
            return Err(CoreError::Failed {
                msg: "No such session".to_owned(),
            });
        };
        if entry.session().is_some() {
            return Err(CoreError::Failed {
                msg: "The session is running; log out instead".to_owned(),
            });
        }

        let stored = entry.info().clone();
        RUNTIME
            .spawn(async move { stored.delete().await })
            .await
            .expect("task was not aborted");
        self.session_list.remove(&session_id);
        Ok(())
    }

    /// Give the typing users of the given room to the given listener, now
    /// and on every change. Replaces any previous typing listener.
    pub fn set_typing_listener(&self, room_id: String, listener: Arc<dyn TypingListener>) {
        let session = self.first_ready_session();

        let handle = RUNTIME
            .spawn(async move {
                let Some(session) = session else { return };
                let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
                    return;
                };
                let Some(room) = session.room_list().get(&room_id) else {
                    return;
                };

                let mut subscriber = room.subscribe_typing();
                listener.on_update(
                    room.typing_users()
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                );

                while let Some(typing) = subscriber.next().await {
                    listener.on_update(typing.iter().map(ToString::to_string).collect());
                }
            })
            .abort_handle();

        if let Some(previous) = self
            .typing_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Stop feeding the typing listener, as
    /// [`Self::clear_timeline_listener()`] does the timeline's.
    pub fn clear_typing_listener(&self) {
        if let Some(previous) = self
            .typing_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            previous.abort();
        }
    }

    /// Send a typing notification for the given room.
    ///
    /// Owned `String` because the FFI hands one over.
    #[allow(clippy::needless_pass_by_value)]
    pub fn send_typing(&self, room_id: String, is_typing: bool) {
        let Some(session) = self.first_ready_session() else {
            return;
        };
        let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
            return;
        };
        let Some(room) = session.room_list().get(&room_id) else {
            return;
        };

        room.send_typing_notification(is_typing);
    }

    /// Fetch the image of the given timeline item into a file, returning
    /// its path.
    ///
    /// The item is looked up in the room's timeline so that encrypted
    /// sources come with their keys; only image messages are handled for
    /// now.
    pub async fn get_timeline_media(&self, room_id: String, unique_id: String) -> Option<String> {
        // The doc comment above is part of the generated bindings and their
        // checksum, so it is kept verbatim; what is actually handled is
        // every `MediaMessage` variant — images, videos, audio, files and
        // stickers.
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);

        // The timeline may still have to be built, which spawns onto the
        // runtime and so has to run on it.
        RUNTIME
            .spawn(async move {
                timeline
                    .media_message(&unique_id)
                    .await?
                    .into_file(&session.client())
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// Fetch the picture attached to the given timeline item into a file,
    /// scaled to fit `size`, returning its path.
    ///
    /// This is the still a video event carries, as the application's
    /// history draws it — never a frame of the video. An item without
    /// one yields `None`.
    pub async fn get_timeline_media_thumbnail(
        &self,
        room_id: String,
        unique_id: String,
        size: u32,
    ) -> Option<String> {
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);

        RUNTIME
            .spawn(async move {
                timeline
                    .media_message(&unique_id)
                    .await?
                    .into_thumbnail_file(&session.client(), size)
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// Fetch a picture of the given timeline item that is cheap to show
    /// inline into a file, scaled to fit `size` when the media repo can do
    /// that, returning its path.
    ///
    /// What a bubble draws for an image, in place of the image itself: the
    /// picture the sender attached, else a copy scaled by the media repo,
    /// else — for an encrypted image that came without a thumbnail, where
    /// there is nothing smaller — the image. A video without an attached
    /// picture yields `None`.
    pub async fn get_timeline_media_preview(
        &self,
        room_id: String,
        unique_id: String,
        size: u32,
    ) -> Option<String> {
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);

        RUNTIME
            .spawn(async move {
                timeline
                    .media_message(&unique_id)
                    .await?
                    .into_preview_file(&session.client(), size)
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// Fetch the media of the given timeline item into a file, saying why
    /// when it cannot be.
    ///
    /// What a full-screen viewer calls instead of `get_timeline_media`:
    /// the answer tells a file that is gone from a homeserver that could
    /// not be reached, and cancelling the call stops the fetch rather than
    /// leaving it running with nobody waiting. `temporary` is never set:
    /// the file is the cached one.
    pub async fn fetch_timeline_media(&self, room_id: String, unique_id: String) -> FfiMediaFetch {
        let gone = |reason: &str| FfiMediaFetch::Gone {
            reason: reason.to_owned(),
        };

        let Some(session) = self.first_ready_session() else {
            return gone("No session");
        };
        let Ok(room) = self.room(&room_id) else {
            return gone("The room is not known");
        };

        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);
        let task = AbortOnDrop(RUNTIME.spawn(async move {
            let Some(media) = timeline.media_message(&unique_id).await else {
                return Err(crate::matrix::media::MediaExportError::Gone(
                    "The message carries no file".to_owned(),
                ));
            };
            media.into_checked_file(&session.client()).await
        }));

        ffi_media_fetch(task.join().await)
    }

    /// Fetch the avatar of the given room into a file, returning its path.
    pub async fn get_room_avatar(&self, room_id: String, size: u32) -> Option<String> {
        let session = self.first_ready_session()?;

        RUNTIME
            .spawn(async move {
                let room_id = ruma::RoomId::parse(&room_id).ok()?;
                let room = session.room_list().get(&room_id)?;
                let avatar_url = room.avatar_url()?;

                crate::matrix::media::get_avatar_file(&session.client(), &avatar_url, size)
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// Mark the given room as read, sending a read receipt and moving the
    /// fully-read marker to the end of its timeline, as the application's
    /// room history does when the newest message is looked at.
    pub async fn mark_room_read(&self, room_id: String) {
        let Ok(room) = self.room(&room_id) else {
            return;
        };

        Self::mark_read(room).await;
    }

    /// Mark the given room as read together with its threads: the room
    /// list's Mark as Read, which is about everything the room's badge
    /// counts. Opening a room is not this; see [`Self::mark_room_read()`].
    pub async fn mark_room_and_threads_read(&self, room_id: String) {
        let Ok(room) = self.room(&room_id) else {
            return;
        };

        Self::mark_read(room.clone()).await;
        RUNTIME
            .spawn(async move { room.send_receipt_for_all_threads().await })
            .await
            .expect("task was not aborted");
    }

    /// [`Self::mark_room_read()`] as the given account, whichever one is
    /// active: the Mark as Read button of a notification acts for the
    /// account the notification is for, without the window changing
    /// account under whoever is reading it.
    pub async fn mark_room_read_as(&self, user_id: String, room_id: String) {
        let Ok(room) = self.room_of(&user_id, &room_id) else {
            return;
        };

        Self::mark_read(room).await;
    }

    /// [`Self::send_message()`] as the given account, whichever one is
    /// active — the Reply button of a notification. Plain Markdown, no
    /// mentions: a notification has no completion to pick one from.
    pub async fn send_message_as(
        &self,
        user_id: String,
        room_id: String,
        body: String,
    ) -> Result<(), CoreError> {
        let room = self.room_of(&user_id, &room_id)?;

        let timeline = room.live_timeline();

        Self::send_composed(room, timeline, body, Vec::new(), Vec::new()).await
    }

    /// [`Self::room_member()`] in the given account's session, whichever
    /// one is active.
    pub async fn room_member_as(
        &self,
        user_id: String,
        room_id: String,
        member_id: String,
    ) -> Option<FfiMember> {
        let room = self.room_of(&user_id, &room_id).ok()?;
        let member_id = parse_user_id(&member_id).ok()?;

        RUNTIME
            .spawn(async move { room.member(&member_id).await })
            .await
            .expect("task was not aborted")
            .as_ref()
            .map(FfiMember::from)
    }
}

impl CoreApp {
    /// Send the read receipt and move the fully-read marker to the end of
    /// the room's timeline.
    async fn mark_read(room: crate::session::Room) {
        use ruma::api::client::receipt::create_receipt::v3::ReceiptType;

        // The read receipt through the displayed timeline and the
        // fully-read marker through the room, as the room history sends
        // them when the newest message is looked at; the timeline this
        // side displays is the live one. The timeline may still have to
        // be built, which spawns onto the runtime and so has to run on it.
        RUNTIME
            .spawn(async move {
                room.send_receipt(ReceiptType::Read, crate::session::ReceiptPosition::End)
                    .await;
                room.send_receipt(ReceiptType::FullyRead, crate::session::ReceiptPosition::End)
                    .await;
            })
            .await
            .expect("task was not aborted");
    }
}

#[uniffi::export]
impl CoreApp {
    /// Give the thread rooted at the given event to the given listener,
    /// now and on every change. Replaces any previous thread listener.
    ///
    /// The thread's timeline is kept for as long as the listener is, as the
    /// application keeps the one its history displays: a thread timeline
    /// starts with whatever the event cache holds of the thread, which is
    /// often nothing, and is filled by `paginate_thread_backwards()`; what
    /// is sent into the thread goes through the same timeline, which is
    /// how the SDK knows the thread's latest event.
    pub fn set_thread_listener(
        &self,
        room_id: String,
        root_event_id: String,
        listener: Arc<dyn TimelineListener>,
    ) {
        self.clear_thread_listener();

        let Some(session) = self.first_ready_session() else {
            return;
        };
        let Ok(room) = self.room(&room_id) else {
            return;
        };
        let Ok(thread_root) = ruma::EventId::parse(&root_event_id) else {
            return;
        };

        let timeline = room.thread_timeline(thread_root);
        *self.open_thread.lock().expect("mutex is not poisoned") = Some(OpenThread {
            room_id,
            root_event_id,
            timeline: timeline.clone(),
        });

        let handle = RUNTIME
            .spawn(push_timeline_items(timeline, session, room, listener))
            .abort_handle();

        *self
            .thread_listener_handle
            .lock()
            .expect("mutex is not poisoned") = Some(handle);
    }

    /// Stop pushing thread updates.
    pub fn clear_thread_listener(&self) {
        self.open_thread
            .lock()
            .expect("mutex is not poisoned")
            .take();

        if let Some(handle) = self
            .thread_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }
    }

    /// Mark the thread given to `set_thread_listener()` as read: a read
    /// receipt on its newest event, scoped to the thread.
    ///
    /// The room's own receipt, sent through its live timeline, is for the
    /// main timeline alone — the homeserver keeps a count per thread, and
    /// only a receipt naming the thread clears that thread's. Without this
    /// a thread read to its end stayed unread on the server, and its
    /// replies came back as a badge and a notification with every start
    /// of the application. Sent through the thread's timeline, as the
    /// application's history sends receipts through the timeline it
    /// displays, so the SDK stamps it with the thread and skips a receipt
    /// that would not move the one already there. Public or private by
    /// the session's setting, as the room's is. Nothing happens when that
    /// thread is not the open one.
    pub async fn mark_thread_read(&self, room_id: String, root_event_id: String) {
        use ruma::api::client::receipt::create_receipt::v3::ReceiptType;

        let Some(timeline) = self.open_thread_timeline(&room_id, &root_event_id) else {
            tracing::debug!("Not marking a thread read that is not the open one");
            return;
        };
        tracing::debug!(root_event_id, "Marking the open thread read");
        let public = self
            .session()
            .is_ok_and(|session| session.settings().public_read_receipts_enabled());
        let receipt_type = if public {
            ReceiptType::Read
        } else {
            ReceiptType::ReadPrivate
        };

        RUNTIME
            .spawn(async move {
                timeline
                    .send_receipt_resolved(receipt_type, crate::session::ReceiptPosition::End)
                    .await;
            })
            .await
            .expect("task was not aborted");
    }

    /// Mark the thread rooted at the given event as read up to the given
    /// event, as the given account, whichever one is active and whether
    /// or not the thread is open: the Mark as Read button of a
    /// notification that announced a reply in a thread. The room's own
    /// receipt does not reach a thread's count.
    pub async fn mark_thread_read_as(
        &self,
        user_id: String,
        room_id: String,
        root_event_id: String,
        event_id: String,
    ) -> Result<(), CoreError> {
        let room = self.room_of(&user_id, &room_id)?;
        let root = parse_event_id(&root_event_id)?;
        let event_id = parse_event_id(&event_id)?;

        RUNTIME
            .spawn(async move { room.send_thread_receipt(root, event_id).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: error.to_string(),
            })
    }

    /// Send a message into the thread rooted at the given event — Markdown,
    /// as the composer writes it — mentioning the given users, as
    /// `send_message()` sends one to the room.
    pub async fn send_thread_message(
        &self,
        room_id: String,
        root_event_id: String,
        body: String,
        mentions: Vec<FfiMention>,
        emoticons: Vec<FfiSticker>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;

        Self::send_composed(room, timeline, body, mentions, emoticons).await
    }

    /// Paginate the given room's timeline backwards.
    pub async fn paginate_backwards(&self, room_id: String) -> FfiPagination {
        let Ok(room) = self.room(&room_id) else {
            return FfiPagination::Failed;
        };

        // One batch, as one request for older history is; the timeline
        // refuses when it is loading already or at the start of the
        // room's history.
        paginate_one_batch(room.live_timeline()).await
    }

    /// Paginate the thread given to `set_thread_listener()` backwards: one
    /// batch of its replies, oldest last, and its root once the start is
    /// reached.
    ///
    /// The first call is what puts anything in a thread that was never
    /// opened before. `Failed` when that thread is not the open one.
    pub async fn paginate_thread_backwards(
        &self,
        room_id: String,
        root_event_id: String,
    ) -> FfiPagination {
        let Some(timeline) = self.open_thread_timeline(&room_id, &root_event_id) else {
            return FfiPagination::Failed;
        };

        paginate_one_batch(timeline).await
    }

    /// One member of the given room, read from the store without loading
    /// the list — how a notification names a message's sender and finds
    /// their picture, as the application's notifications do with
    /// `get_member_no_sync`. `None` when the store does not know them.
    pub async fn room_member(&self, room_id: String, user_id: String) -> Option<FfiMember> {
        let room = self.room(&room_id).ok()?;
        let user_id = parse_user_id(&user_id).ok()?;

        RUNTIME
            .spawn(async move { room.member(&user_id).await })
            .await
            .expect("task was not aborted")
            .as_ref()
            .map(FfiMember::from)
    }

    /// A snapshot of the given room's members, loading the list on first
    /// use — the composer's mention completion reads this.
    pub async fn room_members(&self, room_id: String) -> Vec<FfiMember> {
        let Ok(room) = self.room(&room_id) else {
            return Vec::new();
        };

        // The first call starts the load; the list says when it is done.
        let member_list = room.member_list();
        member_list.loaded().await;

        member_list.snapshot().iter().map(FfiMember::from).collect()
    }

    /// Send a message to the given room — Markdown, as the composer
    /// writes it — mentioning the given users.
    pub async fn send_message(
        &self,
        room_id: String,
        body: String,
        mentions: Vec<FfiMention>,
        emoticons: Vec<FfiSticker>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = room.live_timeline();

        Self::send_composed(room, timeline, body, mentions, emoticons).await
    }
}

impl CoreApp {
    /// The timeline a send into the given thread goes through.
    ///
    /// The one the thread is displayed in, as the application's composer
    /// sends through the displayed timeline: the SDK points the reply
    /// fallback for clients without threads at the latest event of the
    /// timeline it sends through, and a timeline made for the send alone
    /// holds none, so the fallback would name the root every time. That
    /// is still what a send gets once the thread has been closed — a
    /// voice message stopped late, say — since it has to go somewhere and
    /// the thread is where it was meant for.
    fn thread_send_timeline(
        &self,
        room: &Room,
        room_id: &str,
        root_event_id: &str,
    ) -> Result<crate::session::Timeline, CoreError> {
        let thread_root = parse_event_id(root_event_id)?;

        Ok(self
            .open_thread_timeline(room_id, root_event_id)
            .unwrap_or_else(|| room.thread_timeline(thread_root)))
    }

    /// Compose the composer's text and send it through the given timeline
    /// of the room.
    async fn send_composed(
        room: crate::session::Room,
        timeline: crate::session::Timeline,
        body: String,
        mentions: Vec<FfiMention>,
        emoticons: Vec<FfiSticker>,
    ) -> Result<(), CoreError> {
        // The application's completion offers `@room` only where our own
        // member may notify the room and the room is not a direct chat.
        let permissions = room.permissions();
        permissions.ensure_loaded().await;
        let allow_at_room = !room.is_direct() && permissions.state().can_notify_room;

        // The composer's chunks — text, mentions, emoticons — become the
        // application's exact content in the core; finding the chunks in
        // the plain text is this side's shortcut. An empty message is not
        // sent, as the composer does not send one.
        let Some(content) = crate::session::compose_message(
            &composer_chunks(&body, &mentions, &emoticons, allow_at_room),
            MARKDOWN_ENABLED,
        ) else {
            return Ok(());
        };

        RUNTIME
            .spawn(async move {
                timeline
                    .send_message(content)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the message"))
            })
            .await
            .expect("task was not aborted")
    }
}

#[uniffi::export]
impl CoreApp {
    /// Toggle the given reaction on the given event in the given room.
    pub async fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;
        let shown = self.shown_timelines(&room_id);

        RUNTIME
            .spawn(async move {
                // The SDK reacts through a timeline that holds the event,
                // and the one on screen may be focused on an event the
                // room's own timeline has not loaded.
                timeline_holding(&room, shown, &event_id)
                    .await
                    .toggle_reaction(event_id, &key)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not toggle the reaction"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Send a plain-text reply to the given event in the given room.
    pub async fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let in_reply_to = parse_event_id(&in_reply_to)?;

        // Through the composer, as the toolbar's reply is: the body is
        // Markdown, whatever the doc comment above — part of the bindings'
        // checksum — still calls it.
        let Some(content) = crate::session::compose_message(
            &composer_chunks(&body, &[], &[], false),
            MARKDOWN_ENABLED,
        ) else {
            return Ok(());
        };

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .send_reply(content, in_reply_to)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the reply"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Replace the given event's content with the given plain text.
    ///
    /// The mentions and emoticons are the ones the new text holds, found
    /// in it as `send_message()` finds them: an edit that keeps a mention
    /// keeps its link and its place in `m.mentions`.
    pub async fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        new_body: String,
        mentions: Vec<FfiMention>,
        emoticons: Vec<FfiSticker>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        // As `send_message()` gates `@room`.
        let permissions = room.permissions();
        permissions.ensure_loaded().await;
        let allow_at_room = !room.is_direct() && permissions.state().can_notify_room;

        // Through the composer, as the toolbar's edit is; see `send_reply`
        // about the doc comment.
        let Some(content) = crate::session::compose_message(
            &composer_chunks(&new_body, &mentions, &emoticons, allow_at_room),
            MARKDOWN_ENABLED,
        ) else {
            return Ok(());
        };

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .edit(event_id, content)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not edit the message"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Every version of the given message, oldest first: what was sent
    /// and then each edit, with its time. Empty when the message cannot
    /// be found.
    pub async fn edit_history(
        &self,
        room_id: String,
        event_id: String,
    ) -> Result<Vec<FfiEditRevision>, CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .edit_revisions(event_id)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not load the edits"))
            })
            .await
            .expect("task was not aborted")
            .map(|revisions| {
                revisions
                    .into_iter()
                    .map(|revision| {
                        use crate::session::EditRevisionContent;

                        let (kind, body) = match revision.content {
                            EditRevisionContent::Text(body) => (FfiEditRevisionKind::Text, body),
                            EditRevisionContent::UnableToDecrypt => {
                                (FfiEditRevisionKind::UnableToDecrypt, String::new())
                            }
                            EditRevisionContent::Removed => {
                                (FfiEditRevisionKind::Removed, String::new())
                            }
                            EditRevisionContent::Other => {
                                (FfiEditRevisionKind::Other, String::new())
                            }
                        };
                        FfiEditRevision {
                            timestamp_ms: revision.timestamp_ms,
                            kind,
                            body,
                        }
                    })
                    .collect()
            })
    }

    /// Redact the given event in the given room.
    pub async fn redact_event(&self, room_id: String, event_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        // Through the room, as the application's remove action is: the
        // event does not have to be among the timeline's loaded items.
        room.redact(&[event_id], None)
            .await
            .map_err(|_failed| CoreError::Failed {
                msg: "Could not remove the message".to_owned(),
            })
    }

    /// Move the given room to the given category: accepting an invite is a
    /// move to Normal, declining it (or leaving) a move to Left.
    pub async fn change_room_category(
        &self,
        room_id: String,
        category: FfiTargetRoomCategory,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        room.change_category(category.into())
            .await
            .map_err(|change_error| CoreError::Failed {
                msg: format!("Could not move the room: {change_error}"),
            })
    }

    /// Open a direct chat with the given user: the existing one when
    /// there is one, a newly created encrypted DM otherwise. Returns the
    /// room ID.
    pub async fn create_direct_chat(&self, user_id: String) -> Result<String, CoreError> {
        let session = self.session()?;
        let user_id = parse_user_id(&user_id)?;

        // The wait for the new room to reach the list is a timer-less
        // `get_wait`, but the room list's stream is driven by the sync
        // task, so this runs on the runtime with it.
        RUNTIME
            .spawn(async move {
                session
                    .room_list()
                    .get_or_create_direct_chat(&user_id)
                    .await
                    .map(|room| room.room_id().to_string())
                    .map_err(CoreError::from)
            })
            .await
            .expect("task was not aborted")
    }

    /// Join the room with the given ID or alias. Returns the room ID.
    pub async fn join_room(&self, room_id_or_alias: String) -> Result<String, CoreError> {
        let session = self.session()?;

        // A matrix.to link or a matrix: URI is taken too, with its `via`
        // servers, as the application's join dialog takes them.
        let uri =
            crate::matrix::MatrixRoomIdUri::parse(room_id_or_alias.trim()).ok_or_else(|| {
                CoreError::Failed {
                    msg: "Not a room ID or alias".to_owned(),
                }
            })?;

        // The application previews the room first and then knocks or
        // joins by what the preview said the join rule is; without a
        // preview to show, this does the same two steps back to back.
        let remote_room = session.remote_room(uri).await.map_err(CoreError::from)?;

        session
            .room_list()
            .knock_or_join(&remote_room)
            .await
            .map(|room_id| room_id.to_string())
            .map_err(CoreError::from)
    }

    /// Follow device verifications with the given listener, accepting
    /// the flows the listener's side approves.
    ///
    /// Replaces any previous listener; registering starts watching for
    /// incoming requests.
    pub fn set_verification_listener(&self, listener: Arc<dyn VerificationListener>) {
        let bridge = self.verification.clone();

        *bridge.listener.lock().expect("mutex is not poisoned") = Some(listener);

        // As with calls: the list belongs to one session, and an account
        // switch hands us a different one. Following once per ready session
        // and no more is what the bound id records.
        let active_id = self
            .first_ready_session()
            .map(|session| session.session_id().to_owned());
        if active_id.is_some() {
            let mut bound = bridge.bound_session.lock().expect("mutex is not poisoned");
            if *bound == active_id {
                return;
            }
            bound.clone_from(&active_id);
        }

        let list = self.session_list.clone();
        let watcher = bridge.clone();
        let handle = RUNTIME
            .spawn(async move {
                use ruma::events::key::verification::VerificationMethod;

                let session = wait_for_ready_session(&list).await;
                let verifications = session.verification_list().clone();

                // This side can scan a QR code and compare emojis, but has
                // nowhere to show a QR code of its own.
                verifications.set_supported_methods(vec![
                    VerificationMethod::SasV1,
                    VerificationMethod::QrCodeScanV1,
                    VerificationMethod::ReciprocateV1,
                ]);

                // Follow every verification the list holds, now and as they
                // arrive; the core's list is what the application's
                // notifications and views bind to.
                let mut changed = verifications.subscribe_changed();
                loop {
                    for verification in verifications.snapshot() {
                        let flow_id = verification.flow_id().to_owned();
                        let is_new = watcher
                            .followed
                            .lock()
                            .expect("mutex is not poisoned")
                            .insert(flow_id);
                        if is_new {
                            watcher.clone().follow(verification);
                        }
                    }
                    if changed.next().await.is_none() {
                        break;
                    }
                }
            })
            .abort_handle();

        if let Some(previous) = bridge
            .watch_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }

    /// Search the given room's messages on the server — the application's
    /// search criteria: message bodies, most recent first. Encrypted
    /// rooms cannot be searched by the server.
    pub async fn search_room(
        &self,
        room_id: String,
        search_term: String,
    ) -> Result<Vec<FfiSearchResult>, CoreError> {
        // The doc comment above is part of the generated bindings and their
        // checksum, so it is kept verbatim. It is now incomplete rather than
        // wrong: the server still cannot search an encrypted room, and
        // `RoomSearch` searches the local index for one instead, as the
        // application does.
        //
        // One page only. The search object pages, but nothing on this side
        // of the FFI asks for a second page, so the page is a wider one than
        // the application's — thirty results rather than twenty — and that
        // is the only respect in which this differs from the application's
        // search.
        const SINGLE_PAGE_SIZE: usize = 30;

        let room = self.room(&room_id)?;
        let search = crate::session::RoomSearch::with_page_size(&room, SINGLE_PAGE_SIZE);
        search.set_search_term(&search_term);

        let results = search.load_more().await.map_err(CoreError::from)?;

        Ok(results.iter().map(FfiSearchResult::from).collect())
    }

    /// Set the given room's name and topic.
    pub async fn set_room_details(
        &self,
        room_id: String,
        name: String,
        topic: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        // Whitespace is trimmed and an emptied field removes the value, as
        // the details page does; only what changed is sent, as it sends
        // only what was edited.
        let name = Some(name.trim())
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned);
        if name != room.name() {
            room.set_name(name.as_deref())
                .await
                .map_err(CoreError::from)?;
        }

        let topic = Some(topic.trim())
            .filter(|topic| !topic.is_empty())
            .map(ToOwned::to_owned);
        if topic != room.topic() {
            room.set_topic(topic.as_deref())
                .await
                .map_err(CoreError::from)?;
        }

        Ok(())
    }

    /// The rooms inside the given space, from the server's hierarchy.
    pub async fn space_children(&self, space_id: String) -> Result<Vec<FfiSpaceChild>, CoreError> {
        let session = self.session()?;
        let space_id = parse_room_id(&space_id)?;

        let hierarchy = crate::session::SpaceChildren::load(&session, space_id)
            .await
            .map_err(CoreError::from)?;

        // The application presents the hierarchy as a tree that opens a
        // subspace on demand; the FFI's list is flat, so the tree is walked
        // depth-first here — every row the tree could show, in the order
        // it would show them, with the same guard against a space that
        // contains itself.
        let mut rows = Vec::new();
        let mut pending = hierarchy
            .children()
            .into_iter()
            .rev()
            .map(|child| (child, 0_u32))
            .collect::<Vec<_>>();
        while let Some((child, depth)) = pending.pop() {
            if let Some(children) = child.children(&hierarchy) {
                pending.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
            }
            rows.push((child, depth));
        }

        Ok(rows
            .iter()
            .map(|(child, depth)| {
                let room = &child.room;
                FfiSpaceChild {
                    room_id: room.room_id.to_string(),
                    name: room.name.clone(),
                    topic: room.topic.clone(),
                    num_joined_members: u64::from(room.joined_members_count),
                    is_joined: room.local_room(session.room_list()).is_some(),
                    is_space: room.is_space,
                    avatar_url: room.avatar_url.as_ref().map(ToString::to_string),
                    can_peek: room.is_world_readable && !room.is_encrypted,
                    depth: *depth,
                }
            })
            .collect())
    }

    /// Feed a scanned QR code into the verification with the given flow
    /// ID. The outcome arrives through the listener: done, or cancelled.
    pub async fn scan_qr(&self, flow_id: String, data: Vec<u8>) -> Result<(), CoreError> {
        use matrix_sdk::encryption::verification::QrVerificationData;

        let verification = self.verification(&flow_id)?;

        let data = QrVerificationData::from_bytes(&data).map_err(|_| CoreError::Failed {
            msg: "Not a verification QR code".to_owned(),
        })?;

        verification
            .qr_code_scanned(data)
            .await
            .map_err(CoreError::from)
    }

    /// Ask the account's verified sessions to verify this one. The flow
    /// then arrives through the listener like an incoming one: emojis,
    /// then done.
    pub async fn request_verification(&self) -> Result<String, CoreError> {
        let session = self.session()?;

        // The flow then arrives through the listener like any other: the
        // list's watcher picks a new verification up as it is added.
        session
            .verification_list()
            .create(None)
            .await
            .map(|verification| verification.flow_id().to_owned())
            .map_err(CoreError::from)
    }

    /// Ask another user to verify: the request goes into the direct
    /// chat as a message, and the flow then runs like any other SAS.
    pub async fn request_user_verification(&self, user_id: String) -> Result<String, CoreError> {
        let session = self.session()?;
        let user_id = parse_user_id(&user_id)?;

        session
            .verification_list()
            .create(Some(&user_id))
            .await
            .map(|verification| verification.flow_id().to_owned())
            .map_err(CoreError::from)
    }

    /// Accept the verification with the given flow ID; the emojis arrive
    /// through the listener when both sides are ready.
    pub async fn accept_verification(&self, flow_id: String) {
        // The listener's follower starts SAS once the request is ready:
        // this side has no page to choose a method on.
        if let Ok(verification) = self.verification(&flow_id)
            && let Err(accept_error) = verification.accept().await
        {
            tracing::error!("Could not accept verification {flow_id}: {accept_error}");
        }
    }

    /// Start the emoji comparison of the verification with the given flow
    /// ID, once the request was accepted. The emojis arrive through the
    /// listener.
    pub async fn start_sas_verification(&self, flow_id: String) -> Result<(), CoreError> {
        let verification = self.verification(&flow_id)?;

        if verification.state() != crate::session::VerificationState::Ready {
            return Err(CoreError::Failed {
                msg: "The other session has not accepted the request yet".to_owned(),
            });
        }

        verification.start_sas().await.map_err(CoreError::from)
    }

    /// Confirm that the emojis matched.
    pub async fn confirm_verification(&self, flow_id: String) {
        if let Ok(verification) = self.verification(&flow_id)
            && let Err(confirm_error) = verification.sas_match().await
        {
            tracing::error!("Could not confirm verification {flow_id}: {confirm_error}");
        }
    }

    /// Cancel the verification — the emojis did not match, or the user
    /// declined.
    pub async fn cancel_verification(&self, flow_id: String) {
        if let Ok(verification) = self.verification(&flow_id)
            && let Err(cancel_error) = verification.cancel().await
        {
            tracing::error!("Could not cancel verification {flow_id}: {cancel_error}");
        }
    }

    /// Where account recovery stands for the first ready session.
    pub async fn recovery_state(&self) -> FfiRecoveryState {
        let Ok(session) = self.session() else {
            return FfiRecoveryState::Unknown;
        };

        let security = session.security().clone();
        security.ensure_loaded().await;
        security.recovery_state().into()
    }

    /// Set up recovery, returning the recovery key to write down.
    pub async fn enable_recovery(&self) -> Result<String, CoreError> {
        let session = self.session()?;

        // Without a passphrase: the Kotlin flow shows the key and has no
        // field for one.
        session
            .security()
            .enable_recovery(None)
            .await
            .map_err(CoreError::from)
    }

    /// Where this session stands on encryption: whether the account has
    /// a crypto identity and other verified sessions, whether this
    /// session is verified, and whether recovery is set up. The
    /// application's `session/security.rs` computes the same three.
    pub async fn security_state(&self) -> FfiSecurityState {
        let Ok(session) = self.session() else {
            return FfiSecurityState {
                identity: FfiCryptoIdentityState::Unknown,
                verification: FfiVerificationState::Unknown,
                recovery: FfiRecoveryState::Unknown,
            };
        };

        let security = session.security().clone();
        security.ensure_loaded().await;

        FfiSecurityState {
            identity: security.crypto_identity_state().into(),
            verification: security.verification_state().into(),
            recovery: security.recovery_state().into(),
        }
    }

    /// Create the account's crypto identity — cross-signing — for an
    /// account that has none, answering the password stage the
    /// homeserver asks for.
    pub async fn bootstrap_cross_signing(&self, password: String) -> Result<(), CoreError> {
        use ruma::api::client::uiaa::AuthType;

        use crate::{login::AuthStage, session::BootstrapError};

        let session = self.session()?;
        let security = session.security().clone();

        // The application's `AuthDialog` loop, without the dialog: the
        // password is the one stage this side can answer.
        let Err(BootstrapError::Uiaa(uiaa_info)) = security.bootstrap_cross_signing(None).await
        else {
            return security
                .bootstrap_cross_signing(None)
                .await
                .map_err(CoreError::from);
        };

        let stage = AuthStage::next(&uiaa_info, &[AuthType::Password])
            .filter(|stage| stage.stage == AuthType::Password)
            .ok_or_else(|| CoreError::Failed {
                msg: "This homeserver asks for steps this app cannot answer yet".to_owned(),
            })?;
        let auth = stage.password_data(session.user_id(), &password);

        security
            .bootstrap_cross_signing(Some(auth))
            .await
            .map_err(CoreError::from)
    }

    /// Recover the account's secrets with the given recovery key.
    pub async fn recover(&self, recovery_key: String) -> Result<(), CoreError> {
        let session = self.session()?;

        // An incomplete recovery is not a failure: the secrets that came in
        // are kept, and the recovery state says what is still missing.
        session
            .security()
            .recover(recovery_key.trim())
            .await
            .map(|_outcome| ())
            .map_err(CoreError::from)
    }

    /// Send the file at the given path as an attachment to the given room.
    ///
    /// `info` is what the embedder measured about a picture or a video —
    /// what the GTK message toolbar measures with the desktop's media
    /// stack before it sends; without it the event carries the file size
    /// alone. The thumbnail file it names is read and removed here.
    pub async fn send_attachment(
        &self,
        room_id: String,
        file_path: String,
        mime_type: String,
        info: Option<FfiMediaInfo>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let measure = info.map(FfiMediaInfo::into_measure).unwrap_or_default();

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .send_attachment(file_path.into(), mime, measure)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the attachment"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Search the GIF service.
    ///
    /// Pages are 1-indexed. GIFs without both a preview and a sendable
    /// variant are dropped, so every entry of the result can be presented
    /// and sent.
    pub async fn search_gifs(&self, query: String, page: u32) -> Result<FfiGifPage, CoreError> {
        RUNTIME
            .spawn(async move {
                let result = crate::klipy::search(&query, page)
                    .await
                    .map_err(|search_error| CoreError::Failed {
                        msg: format!("{search_error}"),
                    })?;

                let gifs = result
                    .gifs
                    .iter()
                    .filter_map(|gif| {
                        let preview = gif.preview()?;
                        let selection = gif.to_selection()?;
                        Some(FfiGif {
                            id: gif.id,
                            slug: selection.slug,
                            title: selection.title,
                            preview_url: preview.url.clone(),
                            preview_width: preview.width,
                            preview_height: preview.height,
                            send_url: selection.url,
                            send_width: selection.width,
                            send_height: selection.height,
                            send_size: selection.size,
                        })
                    })
                    .collect();

                Ok(FfiGifPage {
                    gifs,
                    has_next: result.has_next,
                })
            })
            .await
            .expect("task was not aborted")
    }

    /// Download the preview of a GIF, so the picker can present it.
    ///
    /// Downloading through the core keeps one HTTP stack, one TLS
    /// configuration and one size guard for everything the app fetches.
    pub async fn fetch_gif_preview(&self, url: String) -> Result<Vec<u8>, CoreError> {
        RUNTIME
            .spawn(async move {
                // A preview is tens of kilobytes; 2 MB is only a guard.
                crate::http::fetch(&url, 2 * 1024 * 1024)
                    .await
                    .map_err(|fetch_error| CoreError::Failed {
                        msg: format!("{fetch_error}"),
                    })
            })
            .await
            .expect("task was not aborted")
    }

    /// Download the given GIF and send it to the given room, then report the
    /// share to the GIF service.
    pub async fn send_gif(&self, room_id: String, gif: FfiGif) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        let selection = gif_selection(gif);
        let is_encrypted = room.is_encrypted();

        // Through the timeline, as the application sends it. No upload-size
        // check first: the application bounds the download instead, and
        // leaves the homeserver to refuse what is too large.
        RUNTIME
            .spawn(async move { room.live_timeline().send_gif(selection, is_encrypted).await })
            .await
            .expect("task was not aborted")
            .map_err(|send_error| CoreError::Failed {
                msg: crate::UserFacingError::to_user_facing(&send_error),
            })
    }

    /// One page of the room's media history, walking backward from
    /// `from`, or from the end of the room when it is `None`.
    ///
    /// This is the application's history viewer pagination: `/messages`
    /// filtered to message events — with a URL filter where the server can
    /// see the content, without one in encrypted rooms — then classified
    /// by message type on our side.
    pub async fn room_media_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> Result<FfiHistoryPage, CoreError> {
        let room = self.room(&room_id)?;

        let page = room
            .media_history_page(from.as_deref())
            .await
            .map_err(CoreError::from)?;

        Ok(FfiHistoryPage {
            events: page.events.iter().map(FfiHistoryEvent::from).collect(),
            next_token: page.end,
        })
    }

    /// The room's media sent at or after `since`, in milliseconds since
    /// the Unix epoch, newest first.
    ///
    /// What saving new media automatically asks: the embedder keeps the
    /// time it last looked and gets what came after, in as few requests
    /// as the room's activity since then allows. Not something the GTK
    /// history viewers do.
    pub async fn room_media_since(
        &self,
        room_id: String,
        since: u64,
    ) -> Result<Vec<FfiHistoryEvent>, CoreError> {
        let room = self.room(&room_id)?;
        let since = ruma::UInt::try_from(since)
            .map(ruma::MilliSecondsSinceUnixEpoch)
            .map_err(|_| CoreError::Failed {
                msg: "The time is out of range".to_owned(),
            })?;

        let events = room
            .media_history_since(since)
            .await
            .map_err(CoreError::from)?;

        Ok(events.iter().map(FfiHistoryEvent::from).collect())
    }

    /// One page of the room's media history as `room_media_history` gives
    /// it, asking the homeserver for `limit` events at a time.
    ///
    /// For listing everything a room holds before saving it: the viewer's
    /// page is sized for a screen, and walking a long room at that size
    /// takes five times the requests. Not something the GTK history
    /// viewers do.
    pub async fn room_media_index(
        &self,
        room_id: String,
        from: Option<String>,
        limit: u32,
    ) -> Result<FfiHistoryPage, CoreError> {
        let room = self.room(&room_id)?;

        let page = room
            .media_history_page_sized(from.as_deref(), limit.clamp(1, 1000))
            .await
            .map_err(CoreError::from)?;

        Ok(FfiHistoryPage {
            events: page.events.iter().map(FfiHistoryEvent::from).collect(),
            next_token: page.end,
        })
    }

    /// Fetch the media of a history event into a file for saving
    /// elsewhere, saying why when it cannot be.
    ///
    /// What a save of a whole room calls instead of `get_history_media`:
    /// it tells a file that is gone from a homeserver that is unreachable,
    /// so the caller knows whether to wait and try again, and it does not
    /// fill the media caches with every file it passes through.
    pub async fn fetch_history_media_for_save(
        &self,
        room_id: String,
        event_id: String,
    ) -> FfiMediaFetch {
        let gone = |reason: &str| FfiMediaFetch::Gone {
            reason: reason.to_owned(),
        };

        let Ok(room) = self.room(&room_id) else {
            return gone("The room is not known");
        };
        let Ok(event_id) = ruma::EventId::parse(&event_id) else {
            return gone("The event ID is not valid");
        };

        match crate::session::media_history::fetch_for_export(room.matrix_room(), &event_id).await {
            Ok((path, temporary)) => FfiMediaFetch::Fetched {
                path: path.to_string_lossy().into_owned(),
                temporary,
            },
            Err(export_error) => export_error.into(),
        }
    }

    /// Log the session out and remove it from the app.
    ///
    /// The pusher, if one was set, must be removed before this: logging
    /// out invalidates the access token that could remove it.
    pub async fn logout(&self) -> Result<(), CoreError> {
        let Some(session) = self.first_ready_session() else {
            return Err(CoreError::Failed {
                msg: "No session".to_owned(),
            });
        };

        let session_id = session.session_id().to_owned();
        RUNTIME
            .spawn(async move { session.log_out().await.map_err(CoreError::from) })
            .await
            .expect("task was not aborted")?;

        self.session_list.remove(&session_id);
        // Whoever is next resolves as active from here.
        self.session_list.set_active(None);
        Ok(())
    }

    /// Every session on this device, ready or not, in the stored order.
    pub fn sessions(&self) -> Vec<FfiSessionInfo> {
        let active = self
            .first_ready_session()
            .map(|s| s.session_id().to_owned());
        self.session_list
            .subscribe_entries()
            .0
            .iter()
            .map(|entry| {
                let ready = entry.session().is_some();
                let display_name = entry
                    .session()
                    .and_then(|session| session.profile().display_name);
                let avatar_url = entry
                    .session()
                    .and_then(|session| session.profile().avatar_url)
                    .map(|url| url.to_string());
                let (user_id, homeserver) = match entry.session() {
                    Some(session) => (
                        session.user_id().to_string(),
                        session.info().homeserver.to_string(),
                    ),
                    None => (
                        entry.info().user_id.to_string(),
                        entry.info().homeserver.to_string(),
                    ),
                };
                let error = match entry {
                    crate::session_list::SessionEntry::Failed { error, .. } => {
                        Some(crate::UserFacingError::to_user_facing(error.as_ref()))
                    }
                    _ => None,
                };
                FfiSessionInfo {
                    session_id: entry.session_id().to_owned(),
                    user_id,
                    display_name,
                    avatar_url,
                    homeserver,
                    ready,
                    active: active.as_deref() == Some(entry.session_id()),
                    error,
                }
            })
            .collect()
    }

    /// Make the given session the one everything resolves to. The
    /// embedder re-arms its listeners after this, the way it does after
    /// a login.
    pub fn set_active_session(&self, session_id: String) {
        self.session_list.set_active(Some(session_id));
    }

    /// The account's current profile.
    pub async fn account_profile(&self) -> Option<FfiProfile> {
        let session = self.first_ready_session()?;

        // The session keeps the profile as an observable, refreshed from
        // the homeserver and cached on disk. Fetching separately here left
        // two answers to one question inside the same core.
        let refresh = session.clone();
        RUNTIME
            .spawn(async move { refresh.refresh_profile().await })
            .await
            .expect("task was not aborted");

        let profile = session.profile();
        Some(FfiProfile {
            display_name: profile.display_name,
            avatar_url: profile.avatar_url.map(|url| url.to_string()),
        })
    }

    /// Fetch, and where needed decrypt, the one event a push names, and
    /// say what a notification for it would say — the application's
    /// Android push path. Waits, bounded, for the sessions of a process
    /// the push itself started.
    ///
    /// `None` means nothing should be shown: no session knows the room,
    /// the push rules filtered the event out, it was redacted or is gone,
    /// or it is a call invite, which the calls module rings for.
    ///
    /// An error means the event could not be looked at — the sessions
    /// were not restored in time, the request failed or it timed out — and
    /// the caller falls back on the push payload. It used to be `None`
    /// too, which made a phone without network swallow the push.
    ///
    /// `user_id` is the account the push is for, when the push says —
    /// the pusher [`Self::set_push_gateway()`] registers has the homeserver
    /// name it in every payload. Without it the first session that knows
    /// the room answers, which is wrong for a room two accounts on this
    /// device share.
    pub async fn fetch_pushed_notification(
        &self,
        room_id: String,
        event_id: String,
        user_id: Option<String>,
    ) -> Result<Option<FfiPushedNotification>, CoreError> {
        // A push that names nothing parseable is nothing to show.
        let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
            return Ok(None);
        };
        let Ok(event_id) = ruma::EventId::parse(&event_id) else {
            return Ok(None);
        };
        // An account that does not parse is no account this device has.
        let user_id = match user_id.map(ruma::UserId::parse) {
            Some(Ok(user_id)) => Some(user_id),
            Some(Err(_)) => return Ok(None),
            None => None,
        };
        let session_list = self.session_list.clone();

        let pushed = RUNTIME
            .spawn(async move {
                crate::session::fetch_pushed_event(&session_list, room_id, event_id, user_id).await
            })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: error.to_string(),
            })?;

        Ok(pushed.map(|pushed| FfiPushedNotification {
            user_id: pushed.user_id,
            room_name: pushed.room_name,
            sender_name: pushed.sender_name,
            sender_id: pushed.sender_id,
            is_own: pushed.is_own,
            is_direct: pushed.is_direct,
            body: pushed.body.into(),
            timestamp: pushed.timestamp,
            thread_root: pushed.thread_root,
        }))
    }

    /// What became of an event the given account was notified of, for the
    /// embedder to keep a notification that is still showing it honest.
    /// Read from the device; asks the homeserver nothing.
    pub async fn notified_event_state(
        &self,
        user_id: String,
        room_id: String,
        event_id: String,
    ) -> FfiNotifiedEvent {
        let Ok(room) = self.room_of(&user_id, &room_id) else {
            return FfiNotifiedEvent::Unchanged;
        };
        let Ok(event_id) = parse_event_id(&event_id) else {
            return FfiNotifiedEvent::Unchanged;
        };
        let matrix_room = room.matrix_room().clone();

        RUNTIME
            .spawn(async move { crate::session::notified_event(&matrix_room, &event_id).await })
            .await
            .expect("task was not aborted")
            .into()
    }

    /// Change the account's password. `current_password` answers the
    /// homeserver's password stage, which it asks for as a rule.
    pub async fn change_password(
        &self,
        new_password: String,
        current_password: Option<String>,
    ) -> Result<(), CoreError> {
        let session = self.session()?;

        RUNTIME
            .spawn(async move {
                session
                    .change_password(&new_password, current_password.as_deref())
                    .await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Deactivate the account, keeping its messages, then clean the
    /// session off this device: the homeserver has already forgotten it.
    pub async fn deactivate_account(
        &self,
        current_password: Option<String>,
    ) -> Result<(), CoreError> {
        let session = self.session()?;
        let session_id = session.session_id().to_owned();

        RUNTIME
            .spawn(async move {
                session
                    .deactivate_account(current_password.as_deref())
                    .await
                    .map_err(CoreError::from)?;
                session.clean_up().await;
                Ok::<(), CoreError>(())
            })
            .await
            .expect("task was not aborted")?;

        self.session_list.remove(&session_id);
        self.session_list.set_active(None);
        Ok(())
    }

    /// The third-party identifiers on the account.
    pub async fn third_party_ids(&self) -> Result<FfiThirdPartyIds, CoreError> {
        let session = self.session()?;

        let ids = RUNTIME
            .spawn(async move { session.third_party_ids().await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)?;

        Ok(FfiThirdPartyIds {
            ids: ids
                .ids
                .into_iter()
                .map(|id| FfiThirdPartyId {
                    address: id.address,
                    is_email: id.medium == crate::session::ThirdPartyMedium::Email,
                })
                .collect(),
            can_change: ids.can_change,
        })
    }

    /// Remove the given third-party identifier from the account.
    pub async fn delete_third_party_id(
        &self,
        address: String,
        is_email: bool,
    ) -> Result<(), CoreError> {
        let session = self.session()?;
        let medium = if is_email {
            crate::session::ThirdPartyMedium::Email
        } else {
            crate::session::ThirdPartyMedium::Phone
        };

        RUNTIME
            .spawn(async move { session.delete_third_party_id(&address, medium).await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Ask the homeserver to send a validation link to the given email
    /// address. Passing the previous answer for the same address resends.
    pub async fn request_email_validation(
        &self,
        address: String,
        previous: Option<FfiPendingEmail>,
    ) -> Result<FfiPendingEmail, CoreError> {
        let session = self.session()?;
        let previous = previous.map(TryInto::try_into).transpose()?;

        RUNTIME
            .spawn(async move {
                session
                    .request_email_validation(&address, previous.as_ref())
                    .await
            })
            .await
            .expect("task was not aborted")
            .map(Into::into)
            .map_err(CoreError::from)
    }

    /// Add the pending email address to the account, once its validation
    /// link was opened. `current_password` answers the password stage.
    pub async fn add_pending_email(
        &self,
        pending: FfiPendingEmail,
        current_password: Option<String>,
    ) -> Result<(), CoreError> {
        let session = self.session()?;
        let pending: crate::session::PendingEmail = pending.try_into()?;

        RUNTIME
            .spawn(async move {
                session
                    .add_pending_email(&pending, current_password.as_deref())
                    .await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Add the messages the room has loaded to its local search index, so
    /// a search in an encrypted room finds what arrived before the index
    /// existed. Loading more of the history and doing it again covers more.
    pub async fn reindex_room_search(&self, room_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        RUNTIME
            .spawn(async move {
                let search = crate::session::RoomSearch::with_page_size(&room, 1);
                search.reindex().await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// What the session takes on this device: the size of each store and
    /// the media among the kept messages. Reads every kept message, so it
    /// is for a page that asks, not for one that polls.
    pub async fn storage_usage(&self) -> Result<FfiStorageUsage, CoreError> {
        let session = self.session()?;
        let usage = session.storage_usage().await;
        let kind = |usage: crate::session::MediaKindUsage| FfiMediaKindUsage {
            count: usage.count,
            bytes: usage.bytes,
        };

        Ok(FfiStorageUsage {
            total_bytes: usage.total_bytes,
            media_store_bytes: usage.media_store_bytes,
            event_cache_bytes: usage.event_cache_bytes,
            search_index_bytes: usage.search_index_bytes,
            state_store_bytes: usage.state_store_bytes,
            crypto_store_bytes: usage.crypto_store_bytes,
            images: kind(usage.images),
            videos: kind(usage.videos),
            audio: kind(usage.audio),
            files: kind(usage.files),
        })
    }

    /// Empty the media cache. Nothing is lost: each
    /// file is fetched from the homeserver again when it is looked at.
    pub async fn clear_media_cache(&self) -> Result<(), CoreError> {
        let session = self.session()?;
        session.clear_media_cache().await.map_err(|error| {
            tracing::error!("Could not clear the media cache: {error}");
            CoreError::from("Could not clear the cached media".to_owned())
        })
    }

    /// Whether the homeserver keeps a message and sends it at a chosen
    /// time (MSC4140). The embedder offers scheduling only when it does.
    pub async fn scheduling_supported(&self) -> bool {
        let Ok(session) = self.session() else {
            return false;
        };
        crate::session::scheduling_supported(&session.client()).await
    }

    /// Hand a message to the homeserver to send at the given time, in
    /// milliseconds since the epoch and at most
    /// [`MAX_SCHEDULE_DAYS`](crate::session::MAX_SCHEDULE_DAYS) ahead. The
    /// message is composed as [`CoreApp::send_message()`] composes one;
    /// in an encrypted room it is encrypted now.
    pub async fn schedule_message(
        &self,
        room_id: String,
        body: String,
        mentions: Vec<FfiMention>,
        emoticons: Vec<FfiSticker>,
        send_at_ms: u64,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let permissions = room.permissions();
        permissions.ensure_loaded().await;
        let allow_at_room = !room.is_direct() && permissions.state().can_notify_room;

        let Some(content) = crate::session::compose_message(
            &composer_chunks(&body, &mentions, &emoticons, allow_at_room),
            MARKDOWN_ENABLED,
        ) else {
            return Err(CoreError::from(
                "There is no message to schedule".to_owned(),
            ));
        };

        crate::session::schedule_message(room.matrix_room(), content.into(), send_at_ms)
            .await
            .map(|_| ())
            .map_err(schedule_failure)
    }

    /// The messages the homeserver is holding for the account, in every
    /// room, soonest first.
    pub async fn scheduled_messages(&self) -> Result<Vec<FfiScheduledMessage>, CoreError> {
        let session = self.session()?;
        let messages = crate::session::scheduled_messages(&session.client())
            .await
            .map_err(schedule_failure)?;
        let rooms = session.room_list();

        Ok(messages
            .into_iter()
            .map(|message| FfiScheduledMessage {
                room_name: rooms
                    .get(&message.room_id)
                    .and_then(|room| match room.display_name() {
                        RoomDisplayName::Named(name) | RoomDisplayName::EmptyWas(name) => {
                            Some(name)
                        }
                        RoomDisplayName::Empty | RoomDisplayName::Unknown => None,
                    })
                    .unwrap_or_else(|| message.room_id.to_string()),
                delay_id: message.delay_id,
                room_id: message.room_id.to_string(),
                send_at_ms: message.send_at_ms,
                body: message.body,
            })
            .collect())
    }

    /// Have the homeserver drop the given scheduled message unsent.
    pub async fn cancel_scheduled_message(&self, delay_id: String) -> Result<(), CoreError> {
        let session = self.session()?;
        crate::session::cancel_scheduled(&session.client(), delay_id)
            .await
            .map_err(schedule_failure)
    }

    /// Have the homeserver send the given scheduled message now.
    pub async fn send_scheduled_message_now(&self, delay_id: String) -> Result<(), CoreError> {
        let session = self.session()?;
        crate::session::send_scheduled_now(&session.client(), delay_id)
            .await
            .map_err(schedule_failure)
    }

    /// Whether the search index is filled in the background: three months
    /// of every encrypted room, paged back so that a search finds what
    /// this device never loaded. On unless it was switched off.
    pub fn search_backfill_enabled(&self) -> bool {
        self.first_ready_session()
            .is_some_and(|session| session.search_backfill().is_enabled())
    }

    /// Set whether the search index is filled in the background.
    /// Switching it off stops the filling where it is and keeps what it
    /// has reached.
    pub fn set_search_backfill_enabled(&self, enabled: bool) {
        if let Some(session) = self.first_ready_session() {
            session.search_backfill().set_enabled(enabled);
        }
    }

    /// How far back the search index is filled, in weeks: one of 4, 13,
    /// 26 and 52, or 0 for the whole of every room. Whatever it is, a room
    /// is covered for its newest 12,000 events at most.
    pub fn set_search_backfill_weeks(&self, weeks: u32) {
        if let Some(session) = self.first_ready_session() {
            session.search_backfill().set_depth_weeks(u64::from(weeks));
        }
    }

    /// Say whether the connection there is now may be used to fill the
    /// search index, which the application says no to on a metered one.
    /// The first call is also what starts the filling, so it is made once
    /// the session is ready and again whenever the connection changes.
    pub fn set_search_backfill_network_allowed(&self, allowed: bool) {
        if let Some(session) = self.first_ready_session() {
            session.search_backfill().set_network_allowed(allowed);
        }
    }

    /// How far back the given room can be searched on this device, when
    /// the filling of the index has reached it. Nothing for a room it has
    /// not reached, and for one that is not encrypted, which the
    /// homeserver searches.
    pub fn search_coverage(&self, room_id: String) -> Option<FfiSearchCoverage> {
        let session = self.first_ready_session()?;
        let room_id = ruma::RoomId::parse(&room_id).ok()?;
        let coverage = session.search_backfill().coverage(&room_id)?;

        Some(FfiSearchCoverage {
            reached_ms: coverage.reached_ms,
            reached_start: coverage.reached_start,
            is_complete: coverage.is_complete,
            has_key_backup: session.search_backfill().has_key_backup(),
        })
    }

    /// Pin the given event in the given room.
    pub async fn pin_event(&self, room_id: String, event_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = ruma::EventId::parse(&event_id).map_err(|_| CoreError::Failed {
            msg: "Invalid event ID".to_owned(),
        })?;

        RUNTIME
            .spawn(async move { room.pin_event(event_id).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not pin: {error}"),
            })
    }

    /// Unpin the given event in the given room.
    pub async fn unpin_event(&self, room_id: String, event_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = ruma::EventId::parse(&event_id).map_err(|_| CoreError::Failed {
            msg: "Invalid event ID".to_owned(),
        })?;

        RUNTIME
            .spawn(async move { room.unpin_event(event_id).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not unpin: {error}"),
            })
    }

    /// Enable encryption in the given room. It cannot be disabled later.
    pub async fn enable_room_encryption(&self, room_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        RUNTIME
            .spawn(async move { room.enable_encryption().await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not enable encryption: {error}"),
            })
    }

    /// Lift the given user's ban from the given room.
    pub async fn unban_user(
        &self,
        room_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.with_room_user(room_id, user_id, move |room, user| async move {
            room.unban_user(&user, reason.as_deref())
                .await
                .map_err(|unban_error| CoreError::Failed {
                    msg: format!("Could not unban: {unban_error}"),
                })
        })
        .await
    }

    /// Put the given room inside the given space.
    pub async fn add_room_to_space(
        &self,
        room_id: String,
        space_id: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let space = self.room(&space_id)?;

        RUNTIME
            .spawn(async move { crate::session::add_room_to_space(&room, &space).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not add the room to the space: {error}"),
            })
    }

    /// Take the given room back out of the given space.
    pub async fn remove_room_from_space(
        &self,
        room_id: String,
        space_id: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let space = self.room(&space_id)?;

        RUNTIME
            .spawn(async move { crate::session::remove_room_from_space(&room, &space).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: format!("Could not remove the room from the space: {error}"),
            })
    }

    /// The joined spaces that hold the given room.
    pub async fn parent_spaces(&self, room_id: String) -> Result<Vec<FfiRoom>, CoreError> {
        let session = self.session()?;
        let room = self.room(&room_id)?;

        let spaces = RUNTIME
            .spawn(async move { crate::session::parent_spaces(&room, session.room_list()).await })
            .await
            .expect("task was not aborted");

        Ok(spaces.iter().map(FfiRoom::from).collect())
    }

    /// Reset the crypto identity — new cross-signing keys — answering the
    /// homeserver's password stage with the given password.
    pub async fn reset_cross_signing(&self, password: String) -> Result<(), CoreError> {
        use ruma::api::client::uiaa::AuthType;

        use crate::{login::AuthStage, session::BootstrapError};

        let session = self.session()?;
        let security = session.security().clone();

        let Err(BootstrapError::Uiaa(uiaa_info)) = security.reset_cross_signing(None).await else {
            return security
                .reset_cross_signing(None)
                .await
                .map_err(CoreError::from);
        };

        let stage = AuthStage::next(&uiaa_info, &[AuthType::Password])
            .filter(|stage| stage.stage == AuthType::Password)
            .ok_or_else(|| CoreError::Failed {
                msg: "This homeserver asks for steps this app cannot answer yet".to_owned(),
            })?;
        let auth = stage.password_data(session.user_id(), &password);

        security
            .reset_cross_signing(Some(auth))
            .await
            .map_err(CoreError::from)
    }

    /// The QR code to show for the verification with the given flow ID,
    /// as the bytes a QR renderer encodes, once the flow offers one.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the FFI hands over an owned string"
    )]
    pub fn verification_qr_code(&self, flow_id: String) -> Option<Vec<u8>> {
        self.verification(&flow_id).ok()?.qr_code_bytes()
    }

    /// What the homeserver says about the given link, for the card under
    /// a message. `None` when it says nothing, or cannot preview at all.
    pub async fn url_preview(&self, url: String) -> Option<FfiUrlPreview> {
        use crate::utils::LoadingState;

        let session = self.first_ready_session()?;
        let url = url::Url::parse(&url).ok()?;

        let entry = session.remote_cache().url_preview(url);
        let mut updates = entry.subscribe();

        // The cache asked when the entry was made; wait for its answer.
        let state = RUNTIME
            .spawn(async move {
                loop {
                    let state = entry.state();
                    match state.loading_state {
                        LoadingState::Ready | LoadingState::Error => return state,
                        _ => {}
                    }
                    if updates.next().await.is_none() {
                        return entry.state();
                    }
                }
            })
            .await
            .expect("task was not aborted");

        let preview = state.preview?;

        Some(FfiUrlPreview {
            url: preview.url.to_string(),
            title: preview.title,
            description: preview.description,
            site_name: preview.site_name,
            image_url: preview.image.map(|image| image.uri.to_string()),
        })
    }

    /// Search the user directory for the given term, as the application's
    /// invite page and direct chat dialog do.
    ///
    /// The homeserver decides what matches; `limit` caps how many it says.
    pub async fn search_users(
        &self,
        search_term: String,
        limit: u64,
    ) -> Result<Vec<FfiUserSearchResult>, CoreError> {
        let session = self.session()?;
        let client = session.client();

        let response = RUNTIME
            .spawn(async move { client.search_users(&search_term, limit).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: error.to_string(),
            })?;

        Ok(response
            .results
            .into_iter()
            .map(|user| FfiUserSearchResult {
                user_id: user.user_id.to_string(),
                display_name: user.display_name,
                avatar_url: user.avatar_url.map(|url| url.to_string()),
            })
            .collect())
    }

    /// Change the account's display name.
    pub async fn set_display_name(&self, name: String) -> Result<(), CoreError> {
        let session = self.session()?;

        RUNTIME
            .spawn(async move { session.set_display_name(name.trim()).await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Upload the file at the given path as the account's avatar.
    pub async fn set_account_avatar(
        &self,
        file_path: String,
        mime_type: String,
    ) -> Result<(), CoreError> {
        let session = self.session()?;

        RUNTIME
            .spawn(async move {
                let data = std::fs::read(&file_path)
                    .map_err(|_| crate::session::AccountError::UnreadableImage)?;
                let mime = mime_type.parse::<mime::Mime>().unwrap_or(mime::IMAGE_JPEG);
                session.set_avatar(&mime, data).await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Invite the given user to the given room.
    pub async fn invite_user(&self, room_id: String, user_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let user_id = parse_user_id(&user_id)?;

        room.invite(&[user_id])
            .await
            .map_err(|_failed| CoreError::Failed {
                msg: "Could not invite the user".to_owned(),
            })
    }

    /// Create a room, as the application's create dialog does: private
    /// rooms can be encrypted from birth, public rooms get an alias.
    ///
    /// Returns the new room's ID.
    pub async fn create_room(
        &self,
        name: String,
        topic: Option<String>,
        public: bool,
        encrypted: bool,
        alias: Option<String>,
        is_space: bool,
    ) -> Result<String, CoreError> {
        use crate::session::{CreateRoomOptions, CreateRoomVisibility};

        let session = self.session()?;

        // The application's dialog refuses a public room without an
        // address; this side has no form to refuse in, so an absent one is
        // sent as empty and the homeserver answers. A leading `#` is
        // stripped because the Kotlin form has no suffix showing the
        // server name, so people type the whole alias.
        let visibility = if public {
            CreateRoomVisibility::Public {
                address: alias
                    .map(|a| a.trim().trim_start_matches('#').to_owned())
                    .unwrap_or_default(),
            }
        } else {
            CreateRoomVisibility::Private { encrypted }
        };

        session
            .create_room(CreateRoomOptions {
                name: Some(name),
                topic,
                is_space,
                visibility,
            })
            .await
            .map(|room_id| room_id.to_string())
            .map_err(CoreError::from)
    }

    /// The account's sessions, ours first.
    pub async fn list_devices(&self) -> Result<Vec<FfiDevice>, CoreError> {
        let session = self.session()?;

        let sessions = session.user_sessions().clone();
        RUNTIME
            .spawn(async move { sessions.ensure_loaded().await })
            .await
            .expect("task was not aborted");

        let sessions = session.user_sessions();
        // Only when neither source answered: the application shows what it
        // has when one of the two fails, and so does the core.
        if sessions.state() == crate::utils::LoadingState::Error {
            return Err(crate::session::DeviceError::NotLoaded.into());
        }

        Ok(sessions
            .snapshot()
            .into_iter()
            .map(FfiDevice::from)
            .collect())
    }

    /// Rename one of the account's sessions.
    pub async fn rename_device(&self, device_id: String, name: String) -> Result<(), CoreError> {
        let session = self.session()?;
        let device_id: ruma::OwnedDeviceId = device_id.into();

        RUNTIME
            .spawn(async move {
                session
                    .user_sessions()
                    .rename(&device_id, name.trim())
                    .await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Sign another of the account's sessions out. The server demands the
    /// password again for this.
    pub async fn sign_out_device(
        &self,
        device_id: String,
        password: String,
    ) -> Result<(), CoreError> {
        let session = self.session()?;
        let device_id: ruma::OwnedDeviceId = device_id.into();

        RUNTIME
            .spawn(async move {
                session
                    .user_sessions()
                    .sign_out(&device_id, Some(&password))
                    .await
            })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// How the given room notifies, as far as the user has said.
    pub async fn room_notification_mode(&self, room_id: String) -> FfiRoomNotificationMode {
        use matrix_sdk::notification_settings::RoomNotificationMode;

        let Some(session) = self.first_ready_session() else {
            return FfiRoomNotificationMode::Default;
        };

        RUNTIME
            .spawn(async move {
                let Ok(room_id) = ruma::RoomId::parse(&room_id) else {
                    return FfiRoomNotificationMode::Default;
                };
                let settings = session.client().notification_settings().await;
                match settings
                    .get_user_defined_room_notification_mode(&room_id)
                    .await
                {
                    Some(RoomNotificationMode::AllMessages) => FfiRoomNotificationMode::All,
                    Some(RoomNotificationMode::MentionsAndKeywordsOnly) => {
                        FfiRoomNotificationMode::MentionsOnly
                    }
                    Some(RoomNotificationMode::Mute) => FfiRoomNotificationMode::Mute,
                    None => FfiRoomNotificationMode::Default,
                }
            })
            .await
            .expect("task was not aborted")
    }

    /// Set how the given room notifies, or hand it back to the defaults.
    pub async fn set_room_notification_mode(
        &self,
        room_id: String,
        mode: FfiRoomNotificationMode,
    ) -> Result<(), CoreError> {
        use matrix_sdk::notification_settings::RoomNotificationMode;

        let Some(session) = self.first_ready_session() else {
            return Err(CoreError::Failed {
                msg: "No session".to_owned(),
            });
        };

        RUNTIME
            .spawn(async move {
                let room_id = ruma::RoomId::parse(&room_id).map_err(|_| CoreError::Failed {
                    msg: "Invalid room ID".to_owned(),
                })?;
                let settings = session.client().notification_settings().await;
                let result = match mode {
                    FfiRoomNotificationMode::Default => {
                        settings.delete_user_defined_room_rules(&room_id).await
                    }
                    FfiRoomNotificationMode::All => {
                        settings
                            .set_room_notification_mode(&room_id, RoomNotificationMode::AllMessages)
                            .await
                    }
                    FfiRoomNotificationMode::MentionsOnly => {
                        settings
                            .set_room_notification_mode(
                                &room_id,
                                RoomNotificationMode::MentionsAndKeywordsOnly,
                            )
                            .await
                    }
                    FfiRoomNotificationMode::Mute => {
                        settings
                            .set_room_notification_mode(&room_id, RoomNotificationMode::Mute)
                            .await
                    }
                };
                result.map_err(|mode_error| CoreError::Failed {
                    msg: format!("Could not change the notification mode: {mode_error}"),
                })
            })
            .await
            .expect("task was not aborted")
    }

    /// The emoji to offer as quick reactions, most used first and filled
    /// out with the defaults — the application's reaction chooser order.
    pub async fn quick_reactions(&self) -> Vec<String> {
        let Ok(session) = self.session() else {
            return GlobalAccountData::default_quick_reactions();
        };

        // Reading the cache alone would answer with the defaults for a
        // session that is active but has not finished preparing.
        let ensure = session.clone();
        RUNTIME
            .spawn(async move { ensure.global_account_data().ensure_loaded().await })
            .await
            .expect("task was not aborted");

        session.global_account_data().quick_reactions()
    }

    /// Whether the homeserver can refuse every invitation for the
    /// account, and whether it is asked to. Where it cannot, the setting
    /// is not offered: the wish would be stored and nothing would act on
    /// it.
    pub async fn invite_blocking(&self) -> FfiInviteBlocking {
        let Ok(session) = self.session() else {
            return FfiInviteBlocking {
                supported: false,
                blocked: false,
            };
        };

        let ensure = session.clone();
        RUNTIME
            .spawn(async move { ensure.global_account_data().ensure_loaded().await })
            .await
            .expect("task was not aborted");

        let account_data = session.global_account_data();
        FfiInviteBlocking {
            supported: account_data.invite_blocking_supported(),
            blocked: account_data.invites_blocked(),
        }
    }

    /// Ask the homeserver to refuse every invitation for the account, or
    /// to stop refusing them.
    pub async fn set_invites_blocked(&self, blocked: bool) -> Result<(), CoreError> {
        let session = self.session()?;

        RUNTIME
            .spawn(async move {
                session
                    .global_account_data()
                    .set_invites_blocked(blocked)
                    .await
            })
            .await
            .expect("task was not aborted")
            .map_err(|error| CoreError::Failed {
                msg: crate::UserFacingError::to_user_facing(&error),
            })
    }

    /// The users the account ignores, as `m.ignored_user_list` lists
    /// them — the application's safety page order.
    pub async fn ignored_users(&self) -> Vec<String> {
        let Ok(session) = self.session() else {
            return Vec::new();
        };

        // Reading the cache alone would answer "nobody" for a session that
        // is active but has not finished preparing.
        let ensure = session.clone();
        RUNTIME
            .spawn(async move { ensure.ignored_users().ensure_loaded().await })
            .await
            .expect("task was not aborted");

        session
            .ignored_users()
            .snapshot()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Ignore the given user: their messages disappear everywhere.
    pub async fn ignore_user(&self, user_id: String) -> Result<(), CoreError> {
        let session = self.session()?;
        let user_id = parse_user_id(&user_id)?;

        RUNTIME
            .spawn(async move { session.ignored_users().add(&user_id).await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// Stop ignoring the given user.
    pub async fn unignore_user(&self, user_id: String) -> Result<(), CoreError> {
        let session = self.session()?;
        let user_id = parse_user_id(&user_id)?;

        RUNTIME
            .spawn(async move { session.ignored_users().remove(&user_id).await })
            .await
            .expect("task was not aborted")
            .map_err(CoreError::from)
    }

    /// The keywords that trigger notifications, from the account's
    /// enabled keyword push rules.
    pub async fn notification_keywords(&self) -> Vec<String> {
        let Some(session) = self.first_ready_session() else {
            return Vec::new();
        };

        RUNTIME
            .spawn(async move {
                let settings = session.client().notification_settings().await;
                settings.enabled_keywords().await.into_iter().collect()
            })
            .await
            .expect("task was not aborted")
    }

    /// Add a keyword that triggers notifications, returning the updated
    /// list.
    ///
    /// The updated list comes from the same settings instance that made
    /// the change: a fresh read would race the sync echo of the rules.
    pub async fn add_notification_keyword(
        &self,
        keyword: String,
    ) -> Result<Vec<String>, CoreError> {
        let Some(session) = self.first_ready_session() else {
            return Err(CoreError::Failed {
                msg: "No session".to_owned(),
            });
        };

        RUNTIME
            .spawn(async move {
                let settings = session.client().notification_settings().await;
                settings
                    .add_keyword(keyword)
                    .await
                    .map_err(|keyword_error| CoreError::Failed {
                        msg: format!("Could not add the keyword: {keyword_error}"),
                    })?;
                Ok(settings.enabled_keywords().await.into_iter().collect())
            })
            .await
            .expect("task was not aborted")
    }

    /// Remove a keyword from the notification triggers, returning the
    /// updated list.
    pub async fn remove_notification_keyword(
        &self,
        keyword: String,
    ) -> Result<Vec<String>, CoreError> {
        let Some(session) = self.first_ready_session() else {
            return Err(CoreError::Failed {
                msg: "No session".to_owned(),
            });
        };

        RUNTIME
            .spawn(async move {
                let settings = session.client().notification_settings().await;
                settings
                    .remove_keyword(&keyword)
                    .await
                    .map_err(|keyword_error| CoreError::Failed {
                        msg: format!("Could not remove the keyword: {keyword_error}"),
                    })?;
                Ok(settings.enabled_keywords().await.into_iter().collect())
            })
            .await
            .expect("task was not aborted")
    }

    /// Change the room's avatar: upload the file, then point
    /// `m.room.avatar` at it, as the application's edit-details page
    /// does. Width and height come from the embedder, which decoded the
    /// picture to show it.
    pub async fn set_room_avatar(
        &self,
        room_id: String,
        file_path: String,
        mime_type: String,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<(), CoreError> {
        let session = self.session()?;
        let room = self.room(&room_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);

        let data = std::fs::read(&file_path).map_err(|read_error| CoreError::Failed {
            msg: format!("Could not read the file: {read_error}"),
        })?;

        // The application uploads without asking the limit first; this
        // side asks, as it does for every upload, so an oversized picture
        // is refused before it is sent.
        let size = u64::try_from(data.len()).ok();
        crate::session::check_upload_size(&session.client(), size).await?;

        room.set_avatar(&mime, data, width.map(Into::into), height.map(Into::into))
            .await
            .map_err(CoreError::from)
    }

    /// Remove the room's avatar.
    pub async fn remove_room_avatar(&self, room_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        room.remove_avatar().await.map_err(CoreError::from)
    }

    /// The room's join rule, with what this room's version supports and
    /// whether we may change it.
    pub async fn room_join_rule(&self, room_id: String) -> Result<FfiJoinRuleInfo, CoreError> {
        use ruma::events::room::join_rules::JoinRule;

        use crate::session::JoinRuleValue;

        let room = self.room(&room_id)?;
        let state = room.join_rule().state();

        // The application's value and knock flag, as the FFI's one enum.
        let value = match (state.value, state.can_knock) {
            (JoinRuleValue::Public, _) => FfiJoinRuleValue::Public,
            (JoinRuleValue::Invite, false) => FfiJoinRuleValue::Invite,
            (JoinRuleValue::Invite, true) => FfiJoinRuleValue::Knock,
            (JoinRuleValue::RoomMembership, false) => FfiJoinRuleValue::Restricted,
            (JoinRuleValue::RoomMembership, true) => FfiJoinRuleValue::KnockRestricted,
            (JoinRuleValue::Unsupported, _) => FfiJoinRuleValue::Unsupported,
        };
        let allow = match &state.matrix_join_rule {
            Some(JoinRule::Restricted(restricted) | JoinRule::KnockRestricted(restricted)) => {
                allow_room_ids(restricted)
            }
            _ => Vec::new(),
        };

        let authorization = room.rules().authorization;

        // As the application's page decides it: a rule it cannot edit is
        // not changed whatever the power level.
        let can_change = state.value.can_be_edited()
            && can_send_state(&room, ruma::events::StateEventType::RoomJoinRules).await;

        Ok(FfiJoinRuleInfo {
            value,
            allow_room_ids: allow,
            supports_knock: authorization.knocking,
            supports_restricted: authorization.restricted_join_rule,
            supports_knock_restricted: authorization.knock_restricted_join_rule,
            can_change,
        })
    }

    /// Change the room's join rule, computed as the application does: a
    /// restricted rule takes the given space, or keeps the saved allow
    /// list when none is given — never an empty one.
    pub async fn set_room_join_rule(
        &self,
        room_id: String,
        value: FfiJoinRuleValue,
        allow_space_id: Option<String>,
    ) -> Result<(), CoreError> {
        use ruma::events::room::join_rules::{AllowRule, JoinRule, Restricted};

        use crate::session::{JoinRuleValue, compute_join_rule};

        let room = self.room(&room_id)?;

        // The FFI's one enum is the application's value and knock switch.
        let (value, can_knock) = match value {
            FfiJoinRuleValue::Public => (JoinRuleValue::Public, false),
            FfiJoinRuleValue::Invite => (JoinRuleValue::Invite, false),
            FfiJoinRuleValue::Knock => (JoinRuleValue::Invite, true),
            FfiJoinRuleValue::Restricted => (JoinRuleValue::RoomMembership, false),
            FfiJoinRuleValue::KnockRestricted => (JoinRuleValue::RoomMembership, true),
            FfiJoinRuleValue::Unsupported => {
                return Err(CoreError::Failed {
                    msg: "Cannot set an unsupported rule".to_owned(),
                });
            }
        };

        // The page hides what the room's version cannot take; this side
        // refuses it, since there is no picker to hide it from.
        let authorization = room.rules().authorization;
        let version_supports = match (value, can_knock) {
            (JoinRuleValue::RoomMembership, true) => authorization.knock_restricted_join_rule,
            (JoinRuleValue::RoomMembership, false) => authorization.restricted_join_rule,
            (JoinRuleValue::Invite, true) => authorization.knocking,
            _ => true,
        };
        if !version_supports {
            return Err(CoreError::Failed {
                msg: "The version of this room does not support this rule".to_owned(),
            });
        }

        let current = room.join_rule().matrix_join_rule();

        // A space picked here replaces the whole allow list. A list left
        // alone is carried over verbatim, however many rooms are in it, so
        // that changing whether people may knock never changes who may join.
        let restricted = match allow_space_id {
            Some(space_id) => Some(Restricted::new(vec![AllowRule::room_membership(
                parse_room_id(&space_id)?,
            )])),
            None => match &current {
                Some(JoinRule::Restricted(restricted) | JoinRule::KnockRestricted(restricted)) => {
                    Some(restricted.clone())
                }
                _ => None,
            },
        };

        // The membership rule with nothing to allow is a half-finished
        // choice, not a rule: the page will not send it, and neither will
        // this.
        let Some(rule) = compute_join_rule(value, can_knock, restricted) else {
            return Err(CoreError::Failed {
                msg: "A membership rule needs a space".to_owned(),
            });
        };

        // The page saves only a change.
        if current.unwrap_or(JoinRule::Invite) == rule {
            return Ok(());
        }

        room.join_rule()
            .set_matrix_join_rule(rule)
            .await
            .map_err(CoreError::from)
    }

    /// The room's history visibility, and whether we may change it.
    pub async fn room_history_visibility(
        &self,
        room_id: String,
    ) -> Result<FfiHistoryVisibilityInfo, CoreError> {
        use crate::session::HistoryVisibilityValue;

        let room = self.room(&room_id)?;
        let visibility = room.history_visibility();

        // The FFI's enum has no unsupported variant, so an unsupported
        // value shows as the most restrictive one and cannot be changed —
        // the page shows the real value and refuses the change.
        let value = match visibility {
            HistoryVisibilityValue::WorldReadable => FfiHistoryVisibility::WorldReadable,
            HistoryVisibilityValue::Shared => FfiHistoryVisibility::Shared,
            HistoryVisibilityValue::Invited => FfiHistoryVisibility::Invited,
            HistoryVisibilityValue::Joined | HistoryVisibilityValue::Unsupported => {
                FfiHistoryVisibility::Joined
            }
        };
        let can_change = visibility != HistoryVisibilityValue::Unsupported
            && can_send_state(&room, ruma::events::StateEventType::RoomHistoryVisibility).await;

        Ok(FfiHistoryVisibilityInfo { value, can_change })
    }

    /// Change the room's history visibility.
    pub async fn set_room_history_visibility(
        &self,
        room_id: String,
        value: FfiHistoryVisibility,
    ) -> Result<(), CoreError> {
        use crate::session::HistoryVisibilityValue;

        let room = self.room(&room_id)?;

        let value = match value {
            FfiHistoryVisibility::WorldReadable => HistoryVisibilityValue::WorldReadable,
            FfiHistoryVisibility::Shared => HistoryVisibilityValue::Shared,
            FfiHistoryVisibility::Invited => HistoryVisibilityValue::Invited,
            FfiHistoryVisibility::Joined => HistoryVisibilityValue::Joined,
        };

        // The page saves only a change.
        if room.history_visibility() == value {
            return Ok(());
        }

        room.set_history_visibility(value)
            .await
            .map_err(CoreError::from)
    }

    /// The room's addresses: canonical and alternative public aliases,
    /// the aliases registered on this homeserver, and whether the room
    /// is published in the server's directory.
    pub async fn room_addresses(&self, room_id: String) -> Result<FfiRoomAddresses, CoreError> {
        let room = self.room(&room_id)?;
        let aliases = room.aliases();
        let state = aliases.state();

        // The application's page shows nothing for a list it could not
        // fetch, and an unpublished switch for a visibility it could not
        // read; this record has no room for "unknown".
        let local = aliases
            .local_aliases()
            .await
            .unwrap_or_default()
            .iter()
            .map(ToString::to_string)
            .collect();
        let published = room.is_published().await.unwrap_or(false);

        // There is no clear definition of who is allowed to publish a room
        // to the directory in the Matrix spec; the application assumes it
        // does not make sense unless the user can change the public
        // addresses.
        let can_change =
            can_send_state(&room, ruma::events::StateEventType::RoomCanonicalAlias).await;

        Ok(FfiRoomAddresses {
            canonical: state.canonical_alias.map(|alias| alias.to_string()),
            alt: state.alt_aliases.iter().map(ToString::to_string).collect(),
            local,
            published,
            can_change,
        })
    }

    /// Change one aspect of the room's addresses. The canonical-alias
    /// event is read, mutated exactly as the application's aliases model
    /// does, and sent back whole; registering and unregistering local
    /// aliases go through the directory endpoints; publishing flips the
    /// room's directory visibility.
    pub async fn set_room_address(
        &self,
        room_id: String,
        action: FfiAddressAction,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let aliases = room.aliases();

        let parse_alias = |alias: &str| {
            ruma::RoomAliasId::parse(alias).map_err(|_| CoreError::Failed {
                msg: "Invalid address".to_owned(),
            })
        };

        // Each edit is the application's, refusals included: it refuses to
        // send an event that changes nothing, and names the two reasons an
        // address cannot be added and the one it cannot be registered.
        match action {
            FfiAddressAction::Publish { published } => {
                room.set_published(published).await.map_err(CoreError::from)
            }
            FfiAddressAction::RegisterLocal { alias } => aliases
                .register_local_alias(parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not register local address")),
            FfiAddressAction::UnregisterLocal { alias } => aliases
                .unregister_local_alias(parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not unregister local address")),
            FfiAddressAction::SetCanonical { alias } => aliases
                .set_canonical_alias(parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not set main public address")),
            FfiAddressAction::RemoveCanonical { alias } => aliases
                .remove_canonical_alias(&parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not remove public address")),
            FfiAddressAction::AddAlt { alias } => aliases
                .add_alt_alias(parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not add public address")),
            FfiAddressAction::RemoveAlt { alias } => aliases
                .remove_alt_alias(&parse_alias(&alias)?)
                .await
                .map_err(|error| alias_failure(error, "Could not remove public address")),
        }
    }

    /// The room's server ACL. An absent event reads as the open default:
    /// every server allowed, IP literals too.
    pub async fn room_server_acl(&self, room_id: String) -> Result<FfiServerAcl, CoreError> {
        let room = self.room(&room_id)?;

        // A room with no ACL at all starts from the unrestricted one, as
        // the page does, so blocking a single server is one action rather
        // than two.
        let content = room
            .server_acl()
            .await
            .map_err(CoreError::from)?
            .unwrap_or_else(crate::session::unrestricted_acl);

        Ok(FfiServerAcl {
            allow: content.allow,
            deny: content.deny,
            allow_ip_literals: content.allow_ip_literals,
            can_change: can_send_state(&room, ruma::events::StateEventType::RoomServerAcl).await,
        })
    }

    /// Replace the room's server ACL.
    pub async fn set_room_server_acl(
        &self,
        room_id: String,
        allow: Vec<String>,
        deny: Vec<String>,
        allow_ip_literals: bool,
    ) -> Result<(), CoreError> {
        use ruma::events::room::server_acl::RoomServerAclEventContent;

        use crate::session::AclProblem;

        let session = self.session()?;
        let room = self.room(&room_id)?;

        let acl = RoomServerAclEventContent::new(allow_ip_literals, allow, deny);

        // The page's two checks, from the worst down. An ACL that allows
        // no server is refused: it shuts every homeserver out of the room
        // and nothing can send the repair. One that shuts our own server
        // out is confirmed by the page; this side has no dialog to ask
        // with, so it is refused too, and says why.
        match crate::session::check_acl(&acl, session.user_id().server_name()) {
            Some(AclProblem::NoServerAllowed) => {
                return Err(CoreError::Failed {
                    msg: "At least one allowed server is required. An empty list shuts every \
                          homeserver out of the room, which cannot be undone from here."
                        .to_owned(),
                });
            }
            Some(AclProblem::OwnServerExcluded) => {
                return Err(CoreError::Failed {
                    msg: "This list would shut your own homeserver out of the room".to_owned(),
                });
            }
            None => {}
        }

        // The page saves only a change.
        let remote = room
            .server_acl()
            .await
            .map_err(CoreError::from)?
            .unwrap_or_else(crate::session::unrestricted_acl);
        if crate::session::acls_are_equal(&acl, &remote) {
            return Ok(());
        }

        room.set_server_acl(acl).await.map_err(CoreError::from)
    }

    /// The room's permission thresholds — the application's permissions
    /// page, flattened: role defaults, action levels, and the per-event
    /// overrides it exposes.
    pub async fn room_permissions_matrix(
        &self,
        room_id: String,
    ) -> Result<FfiPowerLevelsMatrix, CoreError> {
        use ruma::events::{StateEventType, room::power_levels::PowerLevelAction};

        let room = self.room(&room_id)?;
        let permissions = room.permissions();
        permissions.ensure_loaded().await;

        let matrix =
            crate::session::PowerLevelsMatrix::from_power_levels(&permissions.power_levels());

        Ok(FfiPowerLevelsMatrix {
            users_default: matrix.users_default,
            events_default: matrix.events_default,
            state_default: matrix.state_default,
            invite: matrix.invite,
            kick: matrix.kick,
            ban: matrix.ban,
            redact_others: matrix.redact_others,
            redact_own: matrix.redact_own,
            notify_room: matrix.notify_room,
            name: matrix.name,
            topic: matrix.topic,
            avatar: matrix.avatar,
            aliases: matrix.aliases,
            history_visibility: matrix.history_visibility,
            encryption: matrix.encryption,
            power_levels: matrix.power_levels,
            server_acl: matrix.server_acl,
            upgrade: matrix.upgrade,
            can_change: permissions
                .is_allowed_to(PowerLevelAction::SendState(StateEventType::RoomPowerLevels)),
        })
    }

    /// Replace the room's permission thresholds, collected exactly as
    /// the application's permissions page collects them: overrides that
    /// match their default are elided, redacting one's own messages can
    /// never need more power than redacting others', and the per-user
    /// levels are carried over untouched.
    pub async fn set_room_permissions_matrix(
        &self,
        room_id: String,
        matrix: FfiPowerLevelsMatrix,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let permissions = room.permissions();
        permissions.ensure_loaded().await;

        let rows = crate::session::PowerLevelsMatrix {
            users_default: matrix.users_default,
            events_default: matrix.events_default,
            state_default: matrix.state_default,
            invite: matrix.invite,
            kick: matrix.kick,
            ban: matrix.ban,
            redact_others: matrix.redact_others,
            redact_own: matrix.redact_own,
            notify_room: matrix.notify_room,
            name: matrix.name,
            topic: matrix.topic,
            avatar: matrix.avatar,
            aliases: matrix.aliases,
            history_visibility: matrix.history_visibility,
            encryption: matrix.encryption,
            power_levels: matrix.power_levels,
            server_acl: matrix.server_acl,
            upgrade: matrix.upgrade,
        };

        // The page saves only a change; the rows are compared as the page
        // reads them, after the same clamping.
        let mut power_levels = permissions.power_levels();
        if crate::session::PowerLevelsMatrix::from_power_levels(&power_levels) == rows {
            return Ok(());
        }
        rows.apply_to(&mut power_levels);

        permissions
            .set_power_levels(power_levels)
            .await
            .map_err(CoreError::from)
    }

    /// The room versions an upgrade could go to, per the application's
    /// rules: stable versions at or above both the current and the
    /// server's default, the current and default versions listed as
    /// unstable when they are, sorted, with the suggested pick marked.
    pub async fn room_upgrade_info(&self, room_id: String) -> Result<FfiUpgradeInfo, CoreError> {
        let session = self.session()?;
        let room = self.room(&room_id)?;

        // The general page fetches the server's room versions once, when it
        // opens; the answer is the SDK's to cache.
        let capability = session
            .client()
            .homeserver_capabilities()
            .room_versions()
            .await
            .map_err(|capability_error| CoreError::Failed {
                msg: format!("Could not ask the server: {capability_error}"),
            })?;

        let info = room
            .upgrade_info(&capability)
            .ok_or_else(|| CoreError::Failed {
                msg: "The room has no create event".to_owned(),
            })?;

        room.permissions().ensure_loaded().await;
        let can_upgrade = room.can_upgrade();

        Ok(FfiUpgradeInfo {
            current_version: info.current_room_version.to_string(),
            stable: info
                .stable_room_versions
                .iter()
                .map(ToString::to_string)
                .collect(),
            unstable: info
                .unstable_room_versions
                .iter()
                .map(ToString::to_string)
                .collect(),
            selected_index: u32::try_from(info.selected).unwrap_or(0),
            can_upgrade,
        })
    }

    /// Upgrade the room to the given version.
    pub async fn upgrade_room(
        &self,
        room_id: String,
        new_version: String,
    ) -> Result<(), CoreError> {
        use ruma::api::client::room::upgrade_room;

        let session = self.session()?;
        let room_id = parse_room_id(&room_id)?;
        let new_version =
            ruma::RoomVersionId::try_from(new_version.as_str()).map_err(|_| CoreError::Failed {
                msg: "Invalid room version".to_owned(),
            })?;

        // The one request the general page makes once the dialog answers;
        // a passthrough on both sides, by the standing ruling.
        session
            .client()
            .send(upgrade_room::v3::Request::new(room_id, new_version))
            .await
            .map(|_response| ())
            .map_err(|upgrade_error| CoreError::Failed {
                msg: format!("Could not upgrade the room: {upgrade_error}"),
            })
    }

    /// Kick the given user from the given room.
    pub async fn kick_user(
        &self,
        room_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.with_room_user(room_id, user_id, move |room, user| async move {
            room.kick_user(&user, reason.as_deref())
                .await
                .map_err(|kick_error| CoreError::Failed {
                    msg: format!("Could not kick: {kick_error}"),
                })
        })
        .await
    }

    /// Ban the given user from the given room.
    pub async fn ban_user(
        &self,
        room_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.with_room_user(room_id, user_id, move |room, user| async move {
            room.ban_user(&user, reason.as_deref())
                .await
                .map_err(|ban_error| CoreError::Failed {
                    msg: format!("Could not ban: {ban_error}"),
                })
        })
        .await
    }

    /// Change the given user's power level in the given room.
    pub async fn set_member_power_level(
        &self,
        room_id: String,
        user_id: String,
        level: i64,
    ) -> Result<(), CoreError> {
        self.with_room_user(room_id, user_id, move |room, user| async move {
            let level = ruma::Int::try_from(level).unwrap_or_default();
            room.update_power_levels(vec![(&user, level)])
                .await
                .map(|_| ())
                .map_err(|power_error| CoreError::Failed {
                    msg: format!("Could not change the role: {power_error}"),
                })
        })
        .await
    }

    /// Export the room keys to an encrypted file at the given path.
    pub async fn export_room_keys(
        &self,
        path: String,
        passphrase: String,
    ) -> Result<(), CoreError> {
        let session = self.session()?;

        session
            .security()
            .export_room_keys(path.into(), &passphrase)
            .await
            .map_err(CoreError::from)
    }

    /// Import room keys from an encrypted export at the given path.
    ///
    /// Returns how many keys came in.
    pub async fn import_room_keys(
        &self,
        path: String,
        passphrase: String,
    ) -> Result<u64, CoreError> {
        let session = self.session()?;

        session
            .security()
            .import_room_keys(path.into(), &passphrase)
            .await
            .map(|count| count as u64)
            .map_err(CoreError::from)
    }

    /// Send a recorded voice message.
    pub async fn send_voice_message(
        &self,
        room_id: String,
        file_path: String,
        mime_type: String,
        duration_ms: u64,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .send_voice(
                        file_path.into(),
                        mime,
                        duration_ms,
                        VOICE_MESSAGE_FILENAME.to_owned(),
                        None,
                    )
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the voice message"))
            })
            .await
            .expect("task was not aborted")
    }

    /// The sticker packs on the account, as the application resolves
    /// them: the packs of Commune's own packs room first, then every
    /// room pack enabled globally. Stable event names are preferred,
    /// the unstable `im.ponies` names read as fallback, and personal
    /// `im.ponies.user_emotes` packs from other clients come along too.
    pub async fn sticker_packs(&self) -> Vec<FfiStickerPack> {
        // The doc comment above is part of the generated bindings and their
        // checksum, so it is kept verbatim. What is listed is what the
        // application lists — the packs enabled everywhere, then a room's
        // own — with the packs room standing in for the open room, which
        // this side of the FFI has no way to name. Personal `im.ponies`
        // packs are not read: the specification dropped them, and neither
        // does the application.
        self.image_packs_for_usage(crate::events::image_packs::PackUsage::Sticker)
            .await
    }

    /// The emoticon images of the same packs, for the composer's
    /// `:shortcode:` completion.
    pub async fn emoticon_packs(&self) -> Vec<FfiStickerPack> {
        self.image_packs_for_usage(crate::events::image_packs::PackUsage::Emoticon)
            .await
    }

    /// Send the user's location to the room, as the application's
    /// message toolbar does.
    pub async fn send_location(&self, room_id: String, geo_uri: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;

        let body = location_body(&geo_uri);

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .send_location(geo_uri, body)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the location"))
            })
            .await
            .expect("task was not aborted")
    }

    /// The image packs this account owns — the ones in Commune's own
    /// packs room, which are the ones it may edit.
    pub async fn my_image_packs(&self) -> Vec<FfiOwnedPack> {
        let Ok(image_packs) = self.image_packs() else {
            return Vec::new();
        };

        RUNTIME
            .spawn(async move {
                let Some(room) = image_packs.stored_packs_room().await else {
                    return Vec::new();
                };

                // Including the empty ones: the Kotlin flow creates a pack
                // and adds its images afterwards, so a named pack with no
                // images yet is one being made, not one that was deleted —
                // which is what a pack with neither name nor images is.
                crate::session::room_state_packs_including_empty(&room)
                    .await
                    .into_iter()
                    .filter(|(_, (_, content))| {
                        !content.images.is_empty() || content.pack.display_name.is_some()
                    })
                    .map(|(state_key, (_, content))| FfiOwnedPack {
                        name: content
                            .pack
                            .display_name
                            .clone()
                            .unwrap_or_else(|| state_key.clone()),
                        images: content
                            .images
                            .iter()
                            .map(|(shortcode, image)| FfiSticker::from_pack_image(shortcode, image))
                            .collect(),
                        state_key,
                    })
                    .collect()
            })
            .await
            .expect("task was not aborted")
    }

    /// Create an image pack, making Commune's packs room first when
    /// there is none — as the application's `packs_room` does, down to
    /// the room's name, topic, privacy and low-priority tag.
    pub async fn create_image_pack(&self, name: String) -> Result<String, CoreError> {
        use crate::{
            events::image_packs::{PackContent, PackMeta},
            session::{ImagePackSource, ImagePacks, RoomPackKind},
        };

        let image_packs = self.image_packs()?;

        // `packs_room` waits for the created room to reach the list, which
        // the sync task drives, so this runs on the runtime.
        RUNTIME
            .spawn(async move {
                let room = image_packs.packs_room().await.map_err(CoreError::from)?;
                let state_key = ImagePacks::unused_state_key(&room).await;
                let source = ImagePackSource {
                    room: room.clone(),
                    state_key: state_key.clone(),
                    // A pack that we create uses the event type that we send.
                    kind: RoomPackKind::Stable,
                };

                // Without an image yet: the application's editor refuses to
                // save a pack without one, but the Kotlin flow names the pack
                // first and adds images to it, and `my_image_packs` keeps a
                // named empty pack visible for that.
                let mut pack = PackMeta::default();
                pack.display_name = Some(name);
                let content = PackContent {
                    images: std::collections::BTreeMap::new(),
                    pack,
                };
                image_packs
                    .save_pack(&source, content)
                    .await
                    .map_err(CoreError::from)?;

                // A pack is only usable in the room it lives in, and a pack
                // that was just created lives in a room that exists for that,
                // so it would be usable nowhere the user meant — the
                // application enables a new pack everywhere on its first save.
                let _ = image_packs
                    .set_pack_enabled(room.room_id(), &state_key, true)
                    .await;

                Ok(state_key)
            })
            .await
            .expect("task was not aborted")
    }

    /// Add an image to one of this account's packs: upload the file,
    /// then write it into the pack's state event.
    pub async fn add_pack_image(
        &self,
        state_key: String,
        shortcode: String,
        body: String,
        file_path: String,
        mime_type: String,
    ) -> Result<(), CoreError> {
        use ruma::{assign, events::room::ImageInfo};

        use crate::events::image_packs::PackImage;

        let session = self.session()?;
        let image_packs = self.image_packs()?;
        let (source, mut content) = self.owned_pack(&state_key).await?;

        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let data = std::fs::read(&file_path).map_err(|read_error| CoreError::Failed {
            msg: format!("Could not read the file: {read_error}"),
        })?;
        let size = u64::try_from(data.len()).ok();
        let client = session.client();
        crate::session::check_upload_size(&client, size).await?;

        let upload_mime = mime.clone();
        let response = RUNTIME
            .spawn(async move { client.media().upload(&upload_mime, data, None).await })
            .await
            .expect("task was not aborted")
            .map_err(|upload_error| CoreError::Failed {
                msg: format!("Could not upload the image: {upload_error}"),
            })?;

        // The application's editor also records the width and height it
        // decoded; this side has no decoder, so the info carries what is
        // known without one.
        let mut image = PackImage::new(response.content_uri);
        image.body = Some(body);
        image.info = Some(Box::new(assign!(ImageInfo::new(), {
            size: size.and_then(|size| size.try_into().ok()),
            mimetype: Some(mime.to_string()),
        })));
        content.images.insert(shortcode, image);

        image_packs
            .save_pack(&source, content)
            .await
            .map_err(CoreError::from)
    }

    /// Remove one image from a pack.
    pub async fn remove_pack_image(
        &self,
        state_key: String,
        shortcode: String,
    ) -> Result<(), CoreError> {
        let image_packs = self.image_packs()?;
        let (source, mut content) = self.owned_pack(&state_key).await?;

        content.images.remove(&shortcode);

        image_packs
            .save_pack(&source, content)
            .await
            .map_err(CoreError::from)
    }

    /// Rename a pack.
    pub async fn rename_image_pack(
        &self,
        state_key: String,
        name: String,
    ) -> Result<(), CoreError> {
        let image_packs = self.image_packs()?;
        let (source, mut content) = self.owned_pack(&state_key).await?;

        content.pack.display_name = Some(name);

        image_packs
            .save_pack(&source, content)
            .await
            .map_err(CoreError::from)
    }

    /// Delete a pack. A state event cannot be removed, so a deleted
    /// pack is one with no images — what a redacted pack looks like
    /// too — and it stops being enabled everywhere.
    pub async fn delete_image_pack(&self, state_key: String) -> Result<(), CoreError> {
        let image_packs = self.image_packs()?;
        let (source, _) = self.owned_pack(&state_key).await?;

        image_packs
            .delete_pack(&source)
            .await
            .map_err(CoreError::from)
    }

    /// Enable or disable a room's pack everywhere, through the stable
    /// `m.image_pack.rooms` account data.
    pub async fn set_pack_enabled(
        &self,
        room_id: String,
        state_key: String,
        enabled: bool,
    ) -> Result<(), CoreError> {
        let image_packs = self.image_packs()?;
        let room_id = parse_room_id(&room_id)?;

        image_packs.ensure_loaded().await;
        image_packs
            .set_pack_enabled(&room_id, &state_key, enabled)
            .await
            .map_err(CoreError::from)
    }

    /// Send a sticker from a pack.
    pub async fn send_sticker(
        &self,
        room_id: String,
        sticker: FfiSticker,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let content = sticker_content(sticker);

        // Through the timeline, as the application sends it: a local echo
        // and the send queue, rather than a bare request.
        RUNTIME
            .spawn(async move { room.live_timeline().send_sticker(content).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| timeline_failure(error, "Could not send the sticker"))
    }

    /// Fetch the media behind a plain `mxc:` URI into a file, returning
    /// its path — sticker previews, mostly.
    pub async fn get_mxc_media(&self, mxc: String) -> Option<String> {
        let session = self.first_ready_session()?;

        RUNTIME
            .spawn(async move {
                let request = matrix_sdk::media::MediaRequestParameters {
                    source: ruma::events::room::MediaSource::Plain(ruma::OwnedMxcUri::from(mxc)),
                    format: matrix_sdk::media::MediaFormat::File,
                };
                crate::matrix::media::get_media_file(&session.client(), request)
                    .await
                    .map(|path| path.to_string_lossy().into_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// A matrix.to link to the given event, with the routing the SDK
    /// computes — what the application's Copy Message Link puts on the
    /// clipboard.
    pub async fn event_permalink(
        &self,
        room_id: String,
        event_id: String,
    ) -> Result<String, CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        // Never fails past this point: without routing, the link is the
        // room ID's own, as the application falls back to.
        Ok(room.matrix_to_event_uri(event_id).await.to_string())
    }

    /// The raw JSON of the given event, pretty-printed — the properties
    /// dialog's source view.
    pub async fn event_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> Result<String, CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        // Read from the loaded timeline item, as the properties dialog
        // reads it — in whichever timeline holds it: a reply in a thread
        // is hidden from the room's own, and a pinned message or one gone
        // to from a search may be older than anything the room's has
        // loaded. An event none of them holds is asked for by its ID, from
        // the event cache or else the homeserver.
        let shown = self.shown_timelines(&room_id);
        RUNTIME
            .spawn(async move {
                let timeline = timeline_holding(&room, shown, &event_id).await;
                if let Some(source) = timeline.event_source(&event_id).await {
                    return Ok(source);
                }

                let unavailable = || CoreError::Failed {
                    msg: "The source of the event is not available".to_owned(),
                };
                let event = room
                    .matrix_room()
                    .event(&event_id, None)
                    .await
                    .map_err(|_fetch_error| unavailable())?;
                let json = serde_json::to_value(event.raw()).map_err(|_error| unavailable())?;
                serde_json::to_string_pretty(&json).map_err(|_error| unavailable())
            })
            .await
            .expect("task was not aborted")
    }

    /// The root of the thread the given event is a reply in, or `None` for
    /// an event that is in no thread, and for one that cannot be read.
    ///
    /// Going to a message asks this first: a reply in a thread is hidden
    /// from the room's own timeline, and the place to show it is the
    /// thread. The event comes from the event cache when it is there and
    /// from the homeserver otherwise, and only its relation is read, which
    /// is in the clear in an encrypted room too.
    pub async fn event_thread_root(&self, room_id: String, event_id: String) -> Option<String> {
        let room = self.room(&room_id).ok()?;
        let event_id = parse_event_id(&event_id).ok()?;

        RUNTIME
            .spawn(async move {
                let event = room.matrix_room().event(&event_id, None).await.ok()?;
                let content = event
                    .raw()
                    .get_field::<serde_json::Value>("content")
                    .ok()
                    .flatten()?;
                let relation = content.get("m.relates_to")?;
                if relation.get("rel_type")?.as_str()? != "m.thread" {
                    return None;
                }
                Some(relation.get("event_id")?.as_str()?.to_owned())
            })
            .await
            .expect("task was not aborted")
    }

    /// Report the given event to the homeserver administrator, as the
    /// application's report action does.
    pub async fn report_event(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;

        room.report_events(&[(event_id, reason)])
            .await
            .map_err(|_failed| CoreError::Failed {
                msg: "Could not report the event".to_owned(),
            })
    }

    /// Send the given event's content to another room, verbatim.
    ///
    /// NOTE: the application's Forward menu item is a stub (its action
    /// is never registered), so there is no wire precedent to mirror —
    /// re-sending the original content as a fresh event of the same
    /// type is the design here.
    pub async fn forward_event(
        &self,
        room_id: String,
        event_id: String,
        target_room_id: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let target = self.room(&target_room_id)?;
        let event_id = parse_event_id(&event_id)?;

        // With no precedent to mirror there is no core method either: this
        // stays the FFI's own design, and stays here, until the
        // application registers its Forward action.
        RUNTIME
            .spawn(async move {
                let event =
                    room.matrix_room()
                        .event(&event_id, None)
                        .await
                        .map_err(|event_error| CoreError::Failed {
                            msg: format!("Could not fetch the event: {event_error}"),
                        })?;
                let value =
                    event
                        .raw()
                        .deserialize_as::<serde_json::Value>()
                        .map_err(|json_error| CoreError::Failed {
                            msg: format!("Could not read the event: {json_error}"),
                        })?;
                let event_type = value
                    .get("type")
                    .and_then(|event_type| event_type.as_str())
                    .ok_or_else(|| CoreError::Failed {
                        msg: "The event has no type".to_owned(),
                    })?
                    .to_owned();
                let content = value
                    .get("content")
                    .cloned()
                    .ok_or_else(|| CoreError::Failed {
                        msg: "The event has no content".to_owned(),
                    })?;
                let raw_content = serde_json::from_value::<
                    ruma::serde::Raw<ruma::events::AnyMessageLikeEventContent>,
                >(content)
                .map_err(|json_error| CoreError::Failed {
                    msg: format!("Could not carry the content over: {json_error}"),
                })?;

                target
                    .matrix_room()
                    .send_raw(&event_type, raw_content)
                    .await
                    .map(|_| ())
                    .map_err(|send_error| CoreError::Failed {
                        msg: format!("Could not forward the message: {send_error}"),
                    })
            })
            .await
            .expect("task was not aborted")
    }

    /// Discard a message that never sent: redact its local echo, as the
    /// application's cancel-send does.
    pub async fn discard_local_echo(
        &self,
        room_id: String,
        unique_id: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);

        RUNTIME
            .spawn(async move {
                timeline
                    .discard_local_echo(&unique_id)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not discard the message"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Retry the messages that failed to send, by waking the send queue
    /// back up.
    ///
    /// The queue disables itself on a recoverable error; re-enabling it
    /// respawns the sending tasks for everything still unsent. A request
    /// that failed for good is parked instead, and since matrix-sdk 0.19
    /// it holds back everything queued after it in its room, so that
    /// nothing is sent out of order: those are put back in the queue here
    /// too, or a retry would leave the room stuck behind the one message
    /// it was pressed for.
    pub async fn retry_sends(&self) {
        use matrix_sdk::send_queue::LocalEchoContent;

        let Some(session) = self.first_ready_session() else {
            return;
        };

        RUNTIME
            .spawn(async move {
                let client = session.client();
                client.send_queue().set_enabled(true).await;

                match client.send_queue().local_echoes().await {
                    Ok(echoes) => {
                        for echo in echoes.into_values().flatten() {
                            let (LocalEchoContent::Event {
                                send_handle,
                                send_error: Some(_),
                                ..
                            }
                            | LocalEchoContent::Redaction {
                                send_handle,
                                send_error: Some(_),
                                ..
                            }) = echo.content
                            else {
                                continue;
                            };

                            if let Err(error) = send_handle.unwedge().await {
                                tracing::warn!("Could not retry a parked request: {error}");
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!("Could not list the unsent requests to retry: {error}");
                    }
                }

                client
                    .send_queue()
                    .respawn_tasks_for_rooms_with_unsent_requests()
                    .await;
            })
            .await
            .expect("task was not aborted");
    }

    /// Point the homeserver's push at the given gateway.
    ///
    /// `gateway_url` is the Matrix push gateway (`.../_matrix/push/v1/notify`)
    /// and `pushkey` the `UnifiedPush` endpoint that identifies this device.
    pub async fn set_push_gateway(
        &self,
        gateway_url: String,
        pushkey: String,
    ) -> Result<(), CoreError> {
        let session = self.session()?;

        session
            .set_push_gateway(&gateway_url, &pushkey)
            .await
            .map_err(CoreError::from)
    }

    /// Remove the pusher with the given pushkey, so the homeserver stops
    /// pushing to it.
    pub async fn remove_push_gateway(&self, pushkey: String) -> Result<(), CoreError> {
        let session = self.session()?;

        session
            .remove_push_gateway(&pushkey)
            .await
            .map_err(CoreError::from)
    }

    /// [`Self::set_push_gateway()`] for the given account, whichever one
    /// is active. The device has one endpoint and every account signed in
    /// on it needs a pusher of its own pointing there, or only the account
    /// that happened to be on screen at registration is ever pushed for.
    pub async fn set_push_gateway_as(
        &self,
        user_id: String,
        gateway_url: String,
        pushkey: String,
    ) -> Result<(), CoreError> {
        let session = self.session_of(&user_id)?;

        session
            .set_push_gateway(&gateway_url, &pushkey)
            .await
            .map_err(CoreError::from)
    }

    /// [`Self::remove_push_gateway()`] for the given account, whichever
    /// one is active.
    pub async fn remove_push_gateway_as(
        &self,
        user_id: String,
        pushkey: String,
    ) -> Result<(), CoreError> {
        let session = self.session_of(&user_id)?;

        session
            .remove_push_gateway(&pushkey)
            .await
            .map_err(CoreError::from)
    }

    /// One page of the public room directory, optionally filtered by a
    /// search term, continuing from `since` when given.
    pub async fn explore_rooms(
        &self,
        search: Option<String>,
        since: Option<String>,
    ) -> Result<FfiPublicRoomPage, CoreError> {
        let session = self.session()?;

        // Our own homeserver on the Matrix network: the application's
        // server chooser and third-party networks are not on this side of
        // the FFI yet.
        let query = crate::session::PublicRoomsQuery {
            search_term: search.filter(|term| !term.is_empty()),
            server: None,
            third_party_network: None,
        };

        let page = session
            .public_rooms(&query, since)
            .await
            .map_err(CoreError::from)?;

        let rooms = page
            .rooms
            .iter()
            .map(|room| FfiPublicRoom {
                room_id: room.room_id.to_string(),
                name: room.name.clone(),
                topic: room.topic.clone(),
                alias: room.canonical_alias.as_ref().map(ToString::to_string),
                joined_members: u64::from(room.joined_members_count),
                is_joined: room.local_room(session.room_list()).is_some(),
                avatar_url: room.avatar_url.as_ref().map(ToString::to_string),
                can_peek: room.is_world_readable && !room.is_encrypted,
            })
            .collect();

        Ok(FfiPublicRoomPage {
            rooms,
            next_batch: page.next_batch,
        })
    }

    /// Fetch the media of a history event into a file, returning its path.
    pub async fn get_history_media(&self, room_id: String, event_id: String) -> Option<String> {
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let event_id = ruma::EventId::parse(&event_id).ok()?;

        // The application's history viewer keeps the event it listed; the
        // FFI hands an ID across, so the event is fetched again — from the
        // store when it is there.
        let matrix_room = room.matrix_room().clone();
        let event = RUNTIME
            .spawn(async move { matrix_room.event(&event_id, None).await })
            .await
            .expect("task was not aborted")
            .ok()?;
        let message = crate::matrix::original_message_event_from_raw(event.raw())?;

        crate::matrix::media::MediaMessage::from_message(&message.content.msgtype)?
            .into_file(&session.client())
            .await
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// Fetch the picture attached to the given media-history event into
    /// a file, scaled to fit `size`, returning its path.
    ///
    /// This is the still a video event carries, as the application's
    /// media history draws it — never a frame of the video. An event
    /// without one yields `None`.
    pub async fn get_history_media_thumbnail(
        &self,
        room_id: String,
        event_id: String,
        size: u32,
    ) -> Option<String> {
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let event_id = ruma::EventId::parse(&event_id).ok()?;

        let matrix_room = room.matrix_room().clone();
        let event = RUNTIME
            .spawn(async move { matrix_room.event(&event_id, None).await })
            .await
            .expect("task was not aborted")
            .ok()?;
        let message = crate::matrix::original_message_event_from_raw(event.raw())?;

        crate::matrix::media::MediaMessage::from_message(&message.content.msgtype)?
            .into_thumbnail_file(&session.client(), size)
            .await
            .map(|path| path.to_string_lossy().into_owned())
    }
    /// Fetch a picture of the given media-history event that is cheap to
    /// show in a grid into a file, scaled to fit `size` when the media
    /// repo can do that, returning its path; see
    /// `get_timeline_media_preview`.
    pub async fn get_history_media_preview(
        &self,
        room_id: String,
        event_id: String,
        size: u32,
    ) -> Option<String> {
        let session = self.first_ready_session()?;
        let room = self.room(&room_id).ok()?;
        let event_id = ruma::EventId::parse(&event_id).ok()?;

        let matrix_room = room.matrix_room().clone();
        let event = RUNTIME
            .spawn(async move { matrix_room.event(&event_id, None).await })
            .await
            .expect("task was not aborted")
            .ok()?;
        let message = crate::matrix::original_message_event_from_raw(event.raw())?;

        crate::matrix::media::MediaMessage::from_message(&message.content.msgtype)?
            .into_preview_file(&session.client(), size)
            .await
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// Fetch the media of a history event into a file, saying why when it
    /// cannot be; what `fetch_timeline_media` is to the timeline, with the
    /// same cancellation.
    pub async fn fetch_history_media(&self, room_id: String, event_id: String) -> FfiMediaFetch {
        use crate::matrix::media::{MediaExportError, MediaMessage};

        let gone = |reason: &str| FfiMediaFetch::Gone {
            reason: reason.to_owned(),
        };

        let Some(session) = self.first_ready_session() else {
            return gone("No session");
        };
        let Ok(room) = self.room(&room_id) else {
            return gone("The room is not known");
        };
        let Ok(event_id) = ruma::EventId::parse(&event_id) else {
            return gone("The event ID is not valid");
        };

        let matrix_room = room.matrix_room().clone();
        let task = AbortOnDrop(RUNTIME.spawn(async move {
            let event = matrix_room
                .event(&event_id, None)
                .await
                .map_err(|fetch_error| MediaExportError::from_sdk(&fetch_error))?;
            let Some(message) = crate::matrix::original_message_event_from_raw(event.raw()) else {
                return Err(MediaExportError::Gone(
                    "The message could not be read".to_owned(),
                ));
            };
            let Some(media) = MediaMessage::from_message(&message.content.msgtype) else {
                return Err(MediaExportError::Gone(
                    "The message carries no file".to_owned(),
                ));
            };
            media.into_checked_file(&session.client()).await
        }));

        ffi_media_fetch(task.join().await)
    }
}

/// Something on the foreign side that wants to know how far the fetch of
/// a media has got.
#[uniffi::export(with_foreign)]
pub trait MediaProgressListener: Send + Sync {
    /// `received` bytes have arrived, out of `total` when the homeserver
    /// said how many there would be. The first call says where the fetch
    /// begins — zero, or what an earlier fetch that stopped short had
    /// already brought in when this one resumes it — and the last says the
    /// whole. Called on a thread of the core, about a hundred times for a
    /// file of any size.
    fn on_progress(&self, received: u64, total: Option<u64>);
}

/// Adapts the FFI listener to what `crate::matrix::media` calls.
struct FfiMediaProgress(Arc<dyn MediaProgressListener>);

impl crate::matrix::media::MediaProgress for FfiMediaProgress {
    fn progress(&self, received: u64, total: Option<u64>) {
        self.0.on_progress(received, total);
    }
}

/// Where the active session stands with its homeserver.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiConnectionState {
    /// The session has not finished its first sync, and has not failed at
    /// it either.
    Connecting,
    /// The session is synchronized with the homeserver.
    Online,
    /// The homeserver cannot be reached, or syncs keep failing; the session
    /// is retrying on its own. Whether the device has a network at all is
    /// not something the core knows: the foreign side does.
    Offline,
}

impl FfiConnectionState {
    /// The state of the given session.
    fn of(session: &Session) -> Self {
        Self::from_parts(session.is_offline(), session.state())
    }

    /// The state that goes with the session's two answers. Offline wins:
    /// a session that never got as far as its first sync is not connecting
    /// once it has given up on the homeserver for now.
    fn from_parts(is_offline: bool, state: crate::session::SessionState) -> Self {
        if is_offline {
            Self::Offline
        } else if state == crate::session::SessionState::Ready {
            Self::Online
        } else {
            Self::Connecting
        }
    }
}

/// Something on the foreign side that wants to know when the active
/// session's connection to its homeserver changes.
#[uniffi::export(with_foreign)]
pub trait ConnectionListener: Send + Sync {
    /// The connection is in this state now.
    fn on_connection_state(&self, state: FfiConnectionState);
}

/// The task feeding the connection listener. Process-wide rather than a
/// field of [`CoreApp`], of which there is one.
static CONNECTION_LISTENER_HANDLE: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

/// Tell the listener the session's connection state, now and on every
/// change, for as long as the session lives.
async fn push_connection_state(session: &Session, listener: Arc<dyn ConnectionListener>) {
    let mut offline = session.subscribe_is_offline();
    let mut states = session.subscribe_state();
    let mut last = FfiConnectionState::of(session);
    listener.on_connection_state(last);

    loop {
        tokio::select! {
            next = offline.next() => if next.is_none() { break },
            next = states.next() => if next.is_none() { break },
        }

        let state = FfiConnectionState::of(session);
        if state != last {
            last = state;
            listener.on_connection_state(state);
        }
    }
}

/// Streamed media fetches and the connection state.
#[uniffi::export]
impl CoreApp {
    /// What `fetch_timeline_media` does, without holding the media in
    /// memory and telling `listener` how far it has got.
    ///
    /// The file is read from the homeserver a piece at a time and only
    /// takes its place in the cache once it is whole and, when it is
    /// encrypted, decrypted and checked. Canceling the call stops the
    /// fetch. What had arrived by then, or by the time a fetch failed, is
    /// kept for a day where the homeserver serves ranges, and the next call
    /// for the same media asks for the rest only.
    pub async fn fetch_timeline_media_streamed(
        &self,
        room_id: String,
        unique_id: String,
        listener: Option<Arc<dyn MediaProgressListener>>,
    ) -> FfiMediaFetch {
        let gone = |reason: &str| FfiMediaFetch::Gone {
            reason: reason.to_owned(),
        };

        let Some(session) = self.first_ready_session() else {
            return gone("No session");
        };
        let Ok(room) = self.room(&room_id) else {
            return gone("The room is not known");
        };

        let timeline = self.timeline_of_item(&room, &room_id, &unique_id);
        let task = AbortOnDrop(RUNTIME.spawn(async move {
            let Some(media) = timeline.media_message(&unique_id).await else {
                return Err(crate::matrix::media::MediaExportError::Gone(
                    "The message carries no file".to_owned(),
                ));
            };
            let progress = listener.map(FfiMediaProgress);
            media
                .into_streamed_file(
                    &session.client(),
                    progress
                        .as_ref()
                        .map(|progress| progress as &dyn crate::matrix::media::MediaProgress),
                )
                .await
        }));

        ffi_media_fetch(task.join().await)
    }

    /// What `fetch_history_media` does, without holding the media in
    /// memory and telling `listener` how far it has got; see
    /// `fetch_timeline_media_streamed`.
    pub async fn fetch_history_media_streamed(
        &self,
        room_id: String,
        event_id: String,
        listener: Option<Arc<dyn MediaProgressListener>>,
    ) -> FfiMediaFetch {
        use crate::matrix::media::{MediaExportError, MediaMessage, MediaProgress};

        let gone = |reason: &str| FfiMediaFetch::Gone {
            reason: reason.to_owned(),
        };

        let Some(session) = self.first_ready_session() else {
            return gone("No session");
        };
        let Ok(room) = self.room(&room_id) else {
            return gone("The room is not known");
        };
        let Ok(event_id) = ruma::EventId::parse(&event_id) else {
            return gone("The event ID is not valid");
        };

        let matrix_room = room.matrix_room().clone();
        let task = AbortOnDrop(RUNTIME.spawn(async move {
            let event = matrix_room
                .event(&event_id, None)
                .await
                .map_err(|fetch_error| MediaExportError::from_sdk(&fetch_error))?;
            let Some(message) = crate::matrix::original_message_event_from_raw(event.raw()) else {
                return Err(MediaExportError::Gone(
                    "The message could not be read".to_owned(),
                ));
            };
            let Some(media) = MediaMessage::from_message(&message.content.msgtype) else {
                return Err(MediaExportError::Gone(
                    "The message carries no file".to_owned(),
                ));
            };
            let progress = listener.map(FfiMediaProgress);
            media
                .into_streamed_file(
                    &session.client(),
                    progress
                        .as_ref()
                        .map(|progress| progress as &dyn MediaProgress),
                )
                .await
        }));

        ffi_media_fetch(task.join().await)
    }

    /// Where the active session stands with its homeserver. `Connecting`
    /// when there is no session.
    #[must_use]
    pub fn connection_state(&self) -> FfiConnectionState {
        self.first_ready_session()
            .map_or(FfiConnectionState::Connecting, |session| {
                FfiConnectionState::of(&session)
            })
    }

    /// Tell the given listener where the active session stands with its
    /// homeserver, now and on every change.
    ///
    /// Replaces any previous listener. Like the room-list listener it
    /// follows the session that is active when it is set — waiting for one
    /// if there is none yet — so it is set again when the account changes.
    pub fn set_connection_listener(&self, listener: Arc<dyn ConnectionListener>) {
        let list = self.session_list.clone();

        let handle = RUNTIME
            .spawn(async move {
                let session = wait_for_ready_session(&list).await;
                push_connection_state(&session, listener).await;
            })
            .abort_handle();

        if let Some(previous) = CONNECTION_LISTENER_HANDLE
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }
    }
}

#[cfg(test)]
mod connection_state_tests {
    use super::FfiConnectionState;
    use crate::session::SessionState;

    #[test]
    fn offline_wins_over_the_session_state() {
        for state in [
            SessionState::Init,
            SessionState::InitialSync,
            SessionState::Ready,
        ] {
            assert_eq!(
                FfiConnectionState::from_parts(true, state),
                FfiConnectionState::Offline
            );
        }
    }

    #[test]
    fn only_a_ready_session_is_online() {
        assert_eq!(
            FfiConnectionState::from_parts(false, SessionState::Ready),
            FfiConnectionState::Online
        );
        assert_eq!(
            FfiConnectionState::from_parts(false, SessionState::Init),
            FfiConnectionState::Connecting
        );
        assert_eq!(
            FfiConnectionState::from_parts(false, SessionState::InitialSync),
            FfiConnectionState::Connecting
        );
    }
}

impl From<crate::session::MediaHistoryKind> for FfiHistoryKind {
    fn from(kind: crate::session::MediaHistoryKind) -> Self {
        use crate::session::MediaHistoryKind;

        match kind {
            MediaHistoryKind::Media => Self::Media,
            MediaHistoryKind::File => Self::File,
            MediaHistoryKind::Audio => Self::Audio,
        }
    }
}

/// The FFI view of one media-history event.
impl From<&crate::session::MediaHistoryEvent> for FfiHistoryEvent {
    fn from(event: &crate::session::MediaHistoryEvent) -> Self {
        use ruma::events::room::message::MessageType;

        let message = event.event();

        let (body, mime_type, size) = match &message.content.msgtype {
            MessageType::Image(image) => (
                image.filename().to_owned(),
                image.info.as_ref().and_then(|info| info.mimetype.clone()),
                image.info.as_ref().and_then(|info| info.size),
            ),
            MessageType::Video(video) => (
                video.filename().to_owned(),
                video.info.as_ref().and_then(|info| info.mimetype.clone()),
                video.info.as_ref().and_then(|info| info.size),
            ),
            MessageType::Audio(audio) => (
                audio.filename().to_owned(),
                audio.info.as_ref().and_then(|info| info.mimetype.clone()),
                audio.info.as_ref().and_then(|info| info.size),
            ),
            MessageType::File(file) => (
                file.filename().to_owned(),
                file.info.as_ref().and_then(|info| info.mimetype.clone()),
                file.info.as_ref().and_then(|info| info.size),
            ),
            // The core only builds a history event for the four kinds above.
            _ => (message.content.body().to_owned(), None, None),
        };

        Self {
            event_id: message.event_id.to_string(),
            sender: message.sender.to_string(),
            timestamp: message.origin_server_ts.0.into(),
            kind: event.kind().into(),
            body,
            mime_type,
            size: size.map(u64::from),
            is_video: matches!(&message.content.msgtype, MessageType::Video(_)),
        }
    }
}

impl From<&crate::session::SearchResult> for FfiSearchResult {
    fn from(result: &crate::session::SearchResult) -> Self {
        Self {
            event_id: result.event_id().to_string(),
            sender: result.sender_id().to_string(),
            body: result.body(),
            timestamp: result.timestamp().get().into(),
        }
    }
}

/// A task that is aborted when this is dropped, so a call cancelled
/// across the FFI stops the work it started instead of leaving it running
/// with nobody waiting.
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> AbortOnDrop<T> {
    /// Wait for the task. `None` if it was aborted or panicked.
    async fn join(mut self) -> Option<T> {
        (&mut self.0).await.ok()
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        // Aborting a task that has finished does nothing.
        self.0.abort();
    }
}

/// The FFI view of a checked fetch into the viewers' cache.
fn ffi_media_fetch(
    result: Option<Result<std::path::PathBuf, crate::matrix::media::MediaExportError>>,
) -> FfiMediaFetch {
    match result {
        Some(Ok(path)) => FfiMediaFetch::Fetched {
            path: path.to_string_lossy().into_owned(),
            temporary: false,
        },
        Some(Err(export_error)) => export_error.into(),
        None => FfiMediaFetch::Unreachable {
            reason: "The fetch was stopped".to_owned(),
        },
    }
}

#[cfg(test)]
mod media_fetch_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;

    /// Sets its flag when it is dropped: how a test sees that a task's
    /// future is gone.
    struct Flag(Arc<AtomicBool>);

    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// Dropping the guard — what happens when the foreign side cancels the
    /// call — ends a task that would otherwise never end.
    #[test]
    fn dropping_the_guard_stops_the_task() {
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Flag(dropped.clone());
        let (started_sender, started) = tokio::sync::oneshot::channel();

        let guard = AbortOnDrop(RUNTIME.spawn(async move {
            let _flag = flag;
            let _ = started_sender.send(());
            std::future::pending::<()>().await;
        }));
        RUNTIME.block_on(started).expect("the task started");
        assert!(!dropped.load(Ordering::SeqCst));

        drop(guard);

        RUNTIME.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while !dropped.load(Ordering::SeqCst) {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the task was dropped");
        });
    }

    /// A task left to finish hands its value back.
    #[test]
    fn joining_the_guard_returns_the_value() {
        let guard = AbortOnDrop(RUNTIME.spawn(async { 7 }));

        assert_eq!(futures_executor::block_on(guard.join()), Some(7));
    }

    /// A fetch that was stopped reads as worth another try, and one that
    /// ended reads as what it ended with.
    #[test]
    fn a_checked_fetch_maps_onto_the_ffi_type() {
        use crate::matrix::media::MediaExportError;

        assert!(matches!(
            ffi_media_fetch(None),
            FfiMediaFetch::Unreachable { .. }
        ));
        assert!(matches!(
            ffi_media_fetch(Some(Err(MediaExportError::Gone("no".to_owned())))),
            FfiMediaFetch::Gone { .. }
        ));
        match ffi_media_fetch(Some(Ok(std::path::PathBuf::from("/cache/media/a")))) {
            FfiMediaFetch::Fetched { path, temporary } => {
                assert_eq!(path, "/cache/media/a");
                assert!(!temporary);
            }
            _ => panic!("expected the file"),
        }
    }

    /// A declared size of nothing, or one no screen has, is no size.
    #[test]
    fn declared_dimensions_are_checked() {
        assert_eq!(ffi_dimension(ruma::UInt::from(0u32)), None);
        assert_eq!(ffi_dimension(ruma::UInt::from(1920u32)), Some(1920));
        assert_eq!(
            ffi_dimension(ruma::UInt::try_from(u64::from(u32::MAX) + 1).expect("fits a UInt")),
            None
        );
        assert_eq!(ffi_millis(std::time::Duration::from_secs(83)), 83_000);
    }
}

/// What came of fetching one media for saving.
#[derive(uniffi::Enum)]
pub enum FfiMediaFetch {
    /// The file is at `path`. When `temporary`, it was fetched for this
    /// call alone and the caller deletes it once it has been copied.
    Fetched { path: String, temporary: bool },
    /// The media is not there to fetch and will not be.
    Gone { reason: String },
    /// The homeserver could not be reached; worth trying again later.
    Unreachable { reason: String },
}

impl From<crate::matrix::media::MediaExportError> for FfiMediaFetch {
    fn from(error: crate::matrix::media::MediaExportError) -> Self {
        use crate::matrix::media::MediaExportError;

        match error {
            MediaExportError::Gone(reason) => Self::Gone { reason },
            MediaExportError::Unreachable(reason) => Self::Unreachable { reason },
        }
    }
}

/// What kind of history page an event belongs on.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiHistoryKind {
    /// An image or a video, for the media grid.
    Media,
    /// A generic file.
    File,
    /// An audio file.
    Audio,
}

/// One event of the media history.
#[derive(uniffi::Record)]
pub struct FfiHistoryEvent {
    /// The ID of the event.
    pub event_id: String,
    /// The user that sent it.
    pub sender: String,
    /// When it was sent, in milliseconds since the epoch.
    pub timestamp: u64,
    /// The page it belongs on.
    pub kind: FfiHistoryKind,
    /// The filename, or the body when no filename travelled.
    pub body: String,
    /// The MIME type, when the sender declared one.
    pub mime_type: Option<String>,
    /// The size in bytes, when the sender declared one.
    pub size: Option<u64>,
    /// Whether a Media event is a video rather than an image.
    pub is_video: bool,
}

/// One of the account's sessions.
#[derive(uniffi::Record)]
pub struct FfiDevice {
    /// The ID of the device.
    pub device_id: String,
    /// Its display name, when one is set.
    pub display_name: Option<String>,
    /// Whether it is this session.
    pub is_current: bool,
    /// Whether cross-signing vouches for it.
    pub is_verified: bool,
    /// When it was last seen, in milliseconds since the epoch.
    pub last_seen_ts: Option<u64>,
    /// The IP it was last seen from.
    pub last_seen_ip: Option<String>,
}

impl From<crate::session::Device> for FfiDevice {
    fn from(device: crate::session::Device) -> Self {
        Self {
            device_id: device.device_id.to_string(),
            display_name: device.display_name,
            is_current: device.is_current,
            is_verified: device.is_verified,
            last_seen_ts: device.last_seen_ts,
            last_seen_ip: device.last_seen_ip,
        }
    }
}

/// How a room notifies.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiRoomNotificationMode {
    /// Whatever the account's defaults say.
    Default,
    /// Every message.
    All,
    /// Mentions and keywords only.
    MentionsOnly,
    /// Nothing.
    Mute,
}

/// A user the composer mentions, by the display name that stands for
/// them in the text.
#[derive(uniffi::Record)]
pub struct FfiMention {
    /// The user ID of the mention.
    pub user_id: String,
    /// The display name as it appears in the body, after an `@`.
    pub display_name: String,
}

/// One of this account's own image packs, with the state key that
/// identifies it for editing.
#[derive(uniffi::Record)]
pub struct FfiOwnedPack {
    /// The state key the pack lives at in the packs room.
    pub state_key: String,
    /// The pack's display name.
    pub name: String,
    /// The images in the pack.
    pub images: Vec<FfiSticker>,
}

/// A sticker pack from the account's image packs.
#[derive(uniffi::Record)]
pub struct FfiStickerPack {
    /// The display name of the pack.
    pub name: String,
    /// The stickers of the pack.
    pub stickers: Vec<FfiSticker>,
}

/// One sticker of a pack.
#[derive(uniffi::Record, Clone)]
pub struct FfiSticker {
    /// The shortcode that identifies the image in its pack.
    pub shortcode: String,
    /// The description, sent as the event body.
    pub body: String,
    /// The `mxc:` URI of the image.
    pub url: String,
    /// The width in pixels, when the pack declares one.
    pub width: Option<u32>,
    /// The height in pixels, when the pack declares one.
    pub height: Option<u32>,
    /// The MIME type, when the pack declares one.
    pub mime_type: Option<String>,
    /// The pack image's raw `info` JSON, sent whole with the sticker —
    /// the application sends everything the pack declared.
    pub info_json: Option<String>,
}

impl FfiSticker {
    /// The FFI view of one image of a pack.
    fn from_pack_image(shortcode: &str, image: &crate::events::image_packs::PackImage) -> Self {
        let info = image.info.as_deref();

        Self {
            shortcode: shortcode.to_owned(),
            body: image.body.clone().unwrap_or_else(|| shortcode.to_owned()),
            url: image.url.to_string(),
            width: info
                .and_then(|info| info.width)
                .and_then(|width| u32::try_from(width).ok()),
            height: info
                .and_then(|info| info.height)
                .and_then(|height| u32::try_from(height).ok()),
            mime_type: info.and_then(|info| info.mimetype.clone()),
            // The pack image's raw `info`, sent whole with the sticker.
            info_json: info.and_then(|info| serde_json::to_string(info).ok()),
        }
    }
}

impl From<&crate::session::ImagePack> for FfiStickerPack {
    fn from(pack: &crate::session::ImagePack) -> Self {
        Self {
            // The application falls back to the name of the room; when that
            // is one of the interface's own sentences, the state key names
            // the pack, as it did before this group moved.
            name: pack
                .display_name()
                .unwrap_or_else(|| pack.source.state_key.clone()),
            stickers: pack
                .content
                .images
                .iter()
                .map(|(shortcode, image)| FfiSticker::from_pack_image(shortcode, image))
                .collect(),
        }
    }
}

/// The image packs, and the pack this account owns.
impl CoreApp {
    /// The image packs of the active session.
    fn image_packs(&self) -> Result<crate::session::ImagePacks, CoreError> {
        Ok(self.session()?.image_packs().clone())
    }

    /// The packs whose images can be used for the given usage: the ones
    /// enabled everywhere, then the packs room's own.
    ///
    /// The application lists the packs enabled everywhere and then the
    /// open room's own. This side of the FFI has no room to name, so the
    /// packs room — the one room the Kotlin application writes packs into,
    /// and where a pack it created before this group enabled new packs
    /// lives — stands in for it.
    async fn image_packs_for_usage(
        &self,
        usage: crate::events::image_packs::PackUsage,
    ) -> Vec<FfiStickerPack> {
        use crate::session::ImagePacks;

        let Ok(image_packs) = self.image_packs() else {
            return Vec::new();
        };

        RUNTIME
            .spawn(async move {
                image_packs.ensure_loaded().await;

                let mut packs = image_packs.enabled_everywhere(Some(&usage)).await;

                if let Some(room) = image_packs.stored_packs_room().await {
                    let seen = packs
                        .iter()
                        .map(|pack| {
                            (
                                pack.source.room.room_id().to_owned(),
                                pack.source.state_key.clone(),
                            )
                        })
                        .collect::<Vec<_>>();

                    for pack in ImagePacks::room_packs(&room).await {
                        let key = (
                            pack.source.room.room_id().to_owned(),
                            pack.source.state_key.clone(),
                        );
                        if !seen.contains(&key) && !pack.is_empty() && pack.has_usage(&usage) {
                            packs.push(pack);
                        }
                    }
                }

                packs.iter().map(FfiStickerPack::from).collect()
            })
            .await
            .expect("task was not aborted")
    }

    /// One of this account's own packs, with the source to write it back
    /// under, ready to edit.
    async fn owned_pack(
        &self,
        state_key: &str,
    ) -> Result<
        (
            crate::session::ImagePackSource,
            crate::events::image_packs::PackContent,
        ),
        CoreError,
    > {
        use crate::session::{ImagePackSource, ImagePacksError};

        let image_packs = self.image_packs()?;
        let room = image_packs
            .stored_packs_room()
            .await
            .ok_or(ImagePacksError::NoPacksRoom)?;

        // Including the empty ones: a pack that was just created has no
        // images yet, and this is how it gets its first.
        let (kind, content) = crate::session::room_state_packs_including_empty(&room)
            .await
            .shift_remove(state_key)
            .ok_or(ImagePacksError::UnknownPack)?;

        Ok((
            ImagePackSource {
                room,
                state_key: state_key.to_owned(),
                kind,
            },
            content,
        ))
    }
}

/// Parse a room ID handed over the FFI.
fn parse_room_id(room_id: &str) -> Result<ruma::OwnedRoomId, CoreError> {
    ruma::RoomId::parse(room_id).map_err(|_| CoreError::Failed {
        msg: "Invalid room ID".to_owned(),
    })
}

/// Parse a user ID handed over the FFI, trimmed as the application trims
/// what somebody typed.
fn parse_user_id(user_id: &str) -> Result<ruma::OwnedUserId, CoreError> {
    ruma::UserId::parse(user_id.trim()).map_err(|_| CoreError::Failed {
        msg: "That is not a valid user ID".to_owned(),
    })
}

/// Parse an event ID handed over the FFI.
fn parse_event_id(event_id: &str) -> Result<ruma::OwnedEventId, CoreError> {
    ruma::EventId::parse(event_id).map_err(|_| CoreError::Failed {
        msg: "Invalid event ID".to_owned(),
    })
}

/// Whether messages are sent as Markdown.
///
/// The application's setting, on by default; the Kotlin application has
/// no such setting.
const MARKDOWN_ENABLED: bool = true;

/// The file name of a voice message, which is what other clients show as
/// its body.
///
/// The application's is translated; this is the Kotlin side's English.
const VOICE_MESSAGE_FILENAME: &str = "Voice message.ogg";

/// The FFI's sentence for a failed timeline action.
///
/// The application's toasts name the action, so the sentence is the
/// caller's. The upload limit is the one refusal the core has a value
/// for, and that one is rendered with it.
fn timeline_failure(error: crate::session::TimelineError, sentence: &str) -> CoreError {
    use crate::session::TimelineError;

    match error {
        TimelineError::UploadTooLarge { .. } => CoreError::from(error),
        TimelineError::NoTimeline
        | TimelineError::UnknownEvent
        | TimelineError::Read(_)
        | TimelineError::Send(_) => CoreError::Failed {
            msg: sentence.to_owned(),
        },
    }
}

/// The FFI's sentence for a failed address edit.
///
/// The application's toasts name the action, so the sentence is the
/// caller's; the three refusals the application names — not registered,
/// another room's, already registered — are rendered from the value.
fn alias_failure(error: crate::session::AliasError, sentence: &str) -> CoreError {
    use crate::session::AliasError;

    match error {
        AliasError::NotRegistered | AliasError::OtherRoom | AliasError::AlreadyInUse => {
            CoreError::from(error)
        }
        AliasError::NothingToDo | AliasError::Read(_) | AliasError::Server(_) => {
            CoreError::Failed {
                msg: sentence.to_owned(),
            }
        }
    }
}

/// The chunks of a message typed in the Kotlin composer.
///
/// The application's composer holds mentions and emoticons as pills, so
/// its parser knows one when it meets one. The Kotlin composer is plain
/// text: this is where `@Name`, `:shortcode:` and `@room` are found in
/// it, the FFI's shortcut rather than the core's behaviour. `@room` is
/// found as the push rules find it, and only where the application's
/// completion would offer the pill: `allow_at_room` is that gate.
fn composer_chunks(
    body: &str,
    mentions: &[FfiMention],
    emoticons: &[FfiSticker],
    allow_at_room: bool,
) -> Vec<crate::session::ComposerChunk> {
    use crate::{
        matrix::{AT_ROOM, find_at_room},
        session::ComposerChunk,
    };

    // Every place a pill would stand: where it starts, where it ends, and
    // what it is.
    let mut pills = Vec::new();

    for mention in mentions {
        let Ok(user_id) = ruma::UserId::parse(&mention.user_id) else {
            continue;
        };
        if mention.display_name.is_empty() {
            continue;
        }
        let at_name = format!("@{}", mention.display_name);
        // The name the completion wrote, and the user's whole ID for
        // somebody who typed that instead: `@carol:example.org` written
        // out by hand named nobody and was not even a link.
        let written = if at_name == user_id.as_str() {
            vec![at_name]
        } else {
            vec![at_name, user_id.to_string()]
        };
        for written in &written {
            for (start, _) in body.match_indices(written.as_str()) {
                if !is_whole_mention(body, start, start + written.len()) {
                    continue;
                }
                pills.push((
                    start,
                    start + written.len(),
                    ComposerChunk::user_mention(&user_id, Some(&mention.display_name)),
                ));
            }
        }
    }

    for emoticon in emoticons {
        let plain = crate::session::emoticon_plain(&emoticon.shortcode);
        for (start, _) in body.match_indices(&plain) {
            pills.push((
                start,
                start + plain.len(),
                ComposerChunk::Emoticon {
                    shortcode: emoticon.shortcode.clone(),
                    uri: emoticon.url.clone(),
                    body: emoticon.body.clone(),
                },
            ));
        }
    }

    let mut from = 0;
    while allow_at_room && let Some(offset) = find_at_room(&body[from..]) {
        let start = from + offset;
        let end = start + AT_ROOM.len();
        pills.push((start, end, ComposerChunk::AtRoom));
        from = end;
    }

    // Earliest first; where two overlap, the longer wins.
    pills.sort_by(|(a_start, a_end, _), (b_start, b_end, _)| {
        a_start.cmp(b_start).then(b_end.cmp(a_end))
    });

    let mut chunks = Vec::new();
    let mut pos = 0;
    for (start, end, chunk) in pills {
        if start < pos {
            continue;
        }
        if start > pos {
            chunks.push(ComposerChunk::Text(body[pos..start].to_owned()));
        }
        chunks.push(chunk);
        pos = end;
    }
    if pos < body.len() {
        chunks.push(ComposerChunk::Text(body[pos..].to_owned()));
    }

    chunks
}

/// Whether the `@Name` found at the given range of the text stands there
/// as a whole word, and so is a mention rather than part of something
/// else.
///
/// The name is found by searching the text for it, and a search alone took
/// `@Alex` for a mention of somebody called Al, and the `@Al` of
/// `bob@Al.example` for one too — each a pill, an `m.mentions` entry and a
/// ping for a person nobody named. So the name must end where the word
/// does, and the `@` must not continue a word or the local part of an
/// address.
fn is_whole_mention(body: &str, start: usize, end: usize) -> bool {
    let before = body[..start].chars().next_back();
    let after = body[end..].chars().next();

    !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
        && !after.is_some_and(char::is_alphanumeric)
}

/// Whether our own user may send the given state event in the room.
///
/// The application's `Permissions::is_allowed_to`, after the permissions
/// are loaded — the pages ask it on every change.
async fn can_send_state(
    room: &crate::session::Room,
    event_type: ruma::events::StateEventType,
) -> bool {
    use ruma::events::room::power_levels::PowerLevelAction;

    let permissions = room.permissions();
    permissions.ensure_loaded().await;
    permissions.is_allowed_to(PowerLevelAction::SendState(event_type))
}

/// The room IDs a restricted join rule allows the members of.
fn allow_room_ids(restricted: &ruma::events::room::join_rules::Restricted) -> Vec<String> {
    restricted
        .allow
        .iter()
        .filter_map(|rule| match rule {
            ruma::events::room::join_rules::AllowRule::RoomMembership(membership) => {
                Some(membership.room_id.to_string())
            }
            _ => None,
        })
        .collect()
}

/// The join rule of a room, as the choice the details page offers.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiJoinRuleValue {
    /// Anyone can join.
    Public,
    /// Only invited users can join.
    Invite,
    /// Users can knock to request an invite.
    Knock,
    /// Members of an allowed room can join.
    Restricted,
    /// Members of an allowed room can join, others can knock.
    KnockRestricted,
    /// A rule this page cannot edit.
    Unsupported,
}

/// A room's join rule with what the room's version supports.
#[derive(uniffi::Record)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the page's three version flags and one permission, as the bindings carry them"
)]
pub struct FfiJoinRuleInfo {
    /// The current rule.
    pub value: FfiJoinRuleValue,
    /// The rooms whose members a restricted rule allows.
    pub allow_room_ids: Vec<String>,
    /// Whether the room's version supports knocking.
    pub supports_knock: bool,
    /// Whether the room's version supports the restricted rule.
    pub supports_restricted: bool,
    /// Whether the room's version supports knock-restricted.
    pub supports_knock_restricted: bool,
    /// Whether we may change the rule.
    pub can_change: bool,
}

/// Who can read a room's history.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiHistoryVisibility {
    /// Anyone, member or not.
    WorldReadable,
    /// Members, for everything sent since they could have known of the
    /// room.
    Shared,
    /// Members, since their invitation.
    Invited,
    /// Members, since they joined.
    Joined,
}

/// A room's history visibility, and whether we may change it.
#[derive(uniffi::Record)]
pub struct FfiHistoryVisibilityInfo {
    /// The current visibility.
    pub value: FfiHistoryVisibility,
    /// Whether we may change it.
    pub can_change: bool,
}

/// A room's addresses, as the details page shows them.
#[derive(uniffi::Record)]
pub struct FfiRoomAddresses {
    /// The canonical (main public) address.
    pub canonical: Option<String>,
    /// The other public addresses.
    pub alt: Vec<String>,
    /// The addresses registered on this homeserver.
    pub local: Vec<String>,
    /// Whether the room is published in the server's directory.
    pub published: bool,
    /// Whether we may change the public addresses.
    pub can_change: bool,
}

/// One edit to a room's addresses.
#[derive(uniffi::Enum)]
pub enum FfiAddressAction {
    /// Publish the room in (or withdraw it from) the directory.
    Publish {
        /// Whether the room should be listed.
        published: bool,
    },
    /// Register an address on this homeserver.
    RegisterLocal {
        /// The address.
        alias: String,
    },
    /// Unregister an address from this homeserver.
    UnregisterLocal {
        /// The address.
        alias: String,
    },
    /// Make an address the canonical one.
    SetCanonical {
        /// The address.
        alias: String,
    },
    /// Remove the canonical address.
    RemoveCanonical {
        /// The address.
        alias: String,
    },
    /// Add a public alternative address.
    AddAlt {
        /// The address.
        alias: String,
    },
    /// Remove a public alternative address.
    RemoveAlt {
        /// The address.
        alias: String,
    },
}

/// A room's server ACL.
#[derive(uniffi::Record)]
pub struct FfiServerAcl {
    /// The allowed server patterns.
    pub allow: Vec<String>,
    /// The denied server patterns.
    pub deny: Vec<String>,
    /// Whether servers named by IP literals are allowed.
    pub allow_ip_literals: bool,
    /// Whether we may change the ACL.
    pub can_change: bool,
}

/// A room's permission thresholds, flattened the way the application's
/// permissions page lays them out.
#[derive(uniffi::Record, Clone)]
pub struct FfiPowerLevelsMatrix {
    /// The default level of a member.
    pub users_default: i64,
    /// The level needed to send messages.
    pub events_default: i64,
    /// The default level needed to change state.
    pub state_default: i64,
    /// The level needed to invite.
    pub invite: i64,
    /// The level needed to kick.
    pub kick: i64,
    /// The level needed to ban.
    pub ban: i64,
    /// The level needed to remove others' messages.
    pub redact_others: i64,
    /// The level needed to remove one's own messages.
    pub redact_own: i64,
    /// The level needed to notify the whole room.
    pub notify_room: i64,
    /// The level needed to change the room name.
    pub name: i64,
    /// The level needed to change the topic.
    pub topic: i64,
    /// The level needed to change the avatar.
    pub avatar: i64,
    /// The level needed to change the addresses.
    pub aliases: i64,
    /// The level needed to change the history visibility.
    pub history_visibility: i64,
    /// The level needed to enable encryption.
    pub encryption: i64,
    /// The level needed to change these permissions.
    pub power_levels: i64,
    /// The level needed to change the server ACL.
    pub server_acl: i64,
    /// The level needed to upgrade the room.
    pub upgrade: i64,
    /// Whether we may change any of this.
    pub can_change: bool,
}

/// The room versions an upgrade could go to.
#[derive(uniffi::Record)]
pub struct FfiUpgradeInfo {
    /// The room's current version.
    pub current_version: String,
    /// The stable versions on offer, sorted.
    pub stable: Vec<String>,
    /// The unstable versions on offer, sorted.
    pub unstable: Vec<String>,
    /// The index of the suggested pick, stable and unstable
    /// concatenated.
    pub selected_index: u32,
    /// Whether we may upgrade this room at all.
    pub can_upgrade: bool,
}

/// The name this embedder presents itself to homeservers under.
const APP_NAME: &str = "Commune";

/// The fixed Android redirect URI login flows come back on — the
/// application's own, from its `login/local_server.rs`: a custom scheme
/// rather than the loopback address other platforms use, because no
/// browser on Android will follow a redirect to another application's
/// loopback listener. `MainActivity` receives it as an `Intent`.
const ANDROID_REDIRECT_URI: &str = "io.github.steeb-k.commune:/oauth2redirect";

/// The client URI the Android registration is made under.
///
/// matrix.org's authorization server requires the client URI of a native
/// client whose redirect scheme is not `https` to match that scheme read as
/// reverse DNS: `steeb-k.github.io` reversed is `io.github.steeb-k`, which
/// is the domain the scheme above is derived from.
const ANDROID_OAUTH_CLIENT_URI: &str = "https://steeb-k.github.io/";

/// The Android redirect URI, parsed.
fn android_redirect_uri() -> url::Url {
    url::Url::parse(ANDROID_REDIRECT_URI).expect("redirect URI is valid")
}

/// Whether the account has a crypto identity, and whether this session
/// can verify against another of its own.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiCryptoIdentityState {
    /// Not known yet.
    Unknown,
    /// Cross-signing was never set up for this account.
    Missing,
    /// There are no other verified sessions to verify against.
    LastManStanding,
    /// There are other verified sessions.
    OtherSessions,
}

/// Whether this session itself is verified.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiVerificationState {
    /// Not known yet.
    Unknown,
    /// This session is verified.
    Verified,
    /// This session is not verified.
    Unverified,
}

/// Where a session stands on encryption, as the setup view reads it.
#[derive(uniffi::Record)]
pub struct FfiSecurityState {
    /// The account's crypto identity.
    pub identity: FfiCryptoIdentityState,
    /// Whether this session is verified.
    pub verification: FfiVerificationState,
    /// Whether account recovery is set up.
    pub recovery: FfiRecoveryState,
}

/// One session on this device.
#[derive(uniffi::Record)]
pub struct FfiSessionInfo {
    /// The local identifier of the session.
    pub session_id: String,
    /// Why the session could not be restored, when it could not; the
    /// application's account switcher shows it on the row.
    pub error: Option<String>,
    /// The user the session belongs to (empty until it is ready).
    pub user_id: String,
    /// The user's display name, when the session is ready and knows one.
    /// With several accounts signed in, it is what a notification says
    /// the account is — the application passes the same name.
    pub display_name: Option<String>,
    /// The user's avatar, as an `mxc:` URI, when the session is ready and
    /// the user has one: the account switcher draws it beside the name.
    pub avatar_url: Option<String>,
    /// The homeserver the session lives on (empty until it is ready).
    pub homeserver: String,
    /// Whether the session is restored and running.
    pub ready: bool,
    /// Whether this is the session everything resolves to right now.
    pub active: bool,
}

/// What a homeserver offers for logging in.
#[derive(uniffi::Record)]
pub struct FfiLoginMethods {
    /// The resolved homeserver URL after discovery.
    pub homeserver_url: String,
    /// Whether password login is offered.
    pub supports_password: bool,
    /// Whether Matrix SSO is offered.
    pub supports_sso: bool,
    /// Whether the homeserver speaks the OAuth 2.0 API (which then
    /// replaces the Matrix flows).
    pub supports_oauth: bool,
}

/// The server-side session of a password reset, carried between the
/// email ask and the new password.
#[derive(uniffi::Record, Clone)]
pub struct FfiResetHandle {
    /// The session ID the homeserver opened.
    pub sid: String,
    /// The client secret that pairs with it.
    pub client_secret: String,
}

/// The account's profile, as far as the server tells it.
#[derive(uniffi::Record)]
pub struct FfiProfile {
    /// The display name, when one is set.
    pub display_name: Option<String>,
    /// The avatar, as an `mxc:` URI, when one is set.
    pub avatar_url: Option<String>,
}

/// What a pushed event says, fetched and decrypted on the device.
#[derive(uniffi::Record)]
pub struct FfiPushedNotification {
    /// The account on this device the event was fetched as, and so the
    /// one the notification is for.
    pub user_id: String,
    /// The name of the room, as the SDK computes it.
    pub room_name: String,
    /// The name of the sender, disambiguated with the user ID when another
    /// member shares it, or the localpart when there is none.
    pub sender_name: String,
    /// The ID of the sender.
    pub sender_id: String,
    /// Whether our own user sent the event.
    pub is_own: bool,
    /// Whether the room is a direct chat.
    pub is_direct: bool,
    /// What the notification says; the embedder words it.
    pub body: FfiNotificationBody,
    /// When the event was sent, in milliseconds since the Unix epoch;
    /// zero for an invite.
    pub timestamp: u64,
    /// The root of the thread the event is a reply in, if it is.
    pub thread_root: Option<String>,
}

/// What became of an event that was announced.
#[derive(uniffi::Enum)]
pub enum FfiNotifiedEvent {
    /// It says what it said, or nothing here knows better.
    Unchanged,
    /// It was edited.
    Edited {
        /// What it says now.
        body: FfiNotificationBody,
    },
    /// It was removed.
    Removed,
}

impl From<crate::session::NotifiedEvent> for FfiNotifiedEvent {
    fn from(event: crate::session::NotifiedEvent) -> Self {
        use crate::session::NotifiedEvent;

        match event {
            NotifiedEvent::Unchanged => Self::Unchanged,
            NotifiedEvent::Edited(body) => Self::Edited { body: body.into() },
            NotifiedEvent::Removed => Self::Removed,
        }
    }
}

/// What a notification says — the application's `NotificationBody`.
#[derive(uniffi::Enum)]
pub enum FfiNotificationBody {
    /// A text, notice or server notice, with its body.
    Text {
        /// The body, the reply fallback removed.
        body: String,
    },
    /// An emote, with its body; it reads as the sender followed by the
    /// body.
    Emote {
        /// The body.
        body: String,
    },
    /// An audio file.
    Audio,
    /// A file.
    File,
    /// An image.
    Image,
    /// A location.
    Location,
    /// A video.
    Video,
    /// A sticker.
    Sticker,
    /// An invite to our own user.
    Invite,
    /// An incoming call announced by an RTC notification, which another
    /// client has to answer.
    IncomingCall {
        /// Whether the call has video.
        video: bool,
    },
}

impl From<crate::session::NotificationBody> for FfiNotificationBody {
    fn from(body: crate::session::NotificationBody) -> Self {
        use crate::session::NotificationBody as Body;

        match body {
            Body::Text(body) => Self::Text { body },
            Body::Emote(body) => Self::Emote { body },
            Body::Audio => Self::Audio,
            Body::File => Self::File,
            Body::Image => Self::Image,
            Body::Location => Self::Location,
            Body::Video => Self::Video,
            Body::Sticker => Self::Sticker,
            Body::Invite => Self::Invite,
            Body::IncomingCall { video } => Self::IncomingCall { video },
        }
    }
}

/// How present a user is, as the application's avatar badge shows it.
#[derive(uniffi::Enum, Clone, Copy, Default)]
pub enum FfiPresence {
    /// Nothing is known.
    #[default]
    Unknown,
    /// Online.
    Online,
    /// Online but away.
    Unavailable,
    /// Offline.
    Offline,
}

/// The presence of a user, as sync told us.
#[derive(uniffi::Record, Default)]
pub struct FfiUserPresence {
    /// How present the user is.
    pub presence: FfiPresence,
    /// The status message the user set, if any.
    pub status_message: Option<String>,
    /// How long ago the user was last active, in milliseconds, if known.
    pub last_active_ago: Option<u64>,
    /// Whether the user is active right now.
    pub currently_active: bool,
}

/// What the homeserver says about a link, for the card under a message.
#[derive(uniffi::Record)]
pub struct FfiUrlPreview {
    /// The URL the preview describes.
    pub url: String,
    /// The page's title, when it has one.
    pub title: Option<String>,
    /// The page's description, when it has one.
    pub description: Option<String>,
    /// The site's name, or the host until the homeserver names it.
    pub site_name: String,
    /// The page's image, as an `mxc:` URI, when it has one.
    pub image_url: Option<String>,
}

/// A third-party identifier linked to the account.
#[derive(uniffi::Record)]
pub struct FfiThirdPartyId {
    /// The address.
    pub address: String,
    /// Whether it is an email address; otherwise a phone number.
    pub is_email: bool,
}

/// The third-party identifiers on the account, and whether the homeserver
/// lets them change.
#[derive(uniffi::Record)]
pub struct FfiThirdPartyIds {
    /// The identifiers.
    pub ids: Vec<FfiThirdPartyId>,
    /// Whether adding and removing them is allowed.
    pub can_change: bool,
}

/// An email address whose validation link was sent, waiting to be added.
#[derive(uniffi::Record)]
pub struct FfiPendingEmail {
    /// The address.
    pub address: String,
    /// The secret this validation session was opened with.
    pub client_secret: String,
    /// The validation session on the homeserver.
    pub sid: String,
    /// How many times the email was requested for this address.
    pub send_attempt: u32,
}

impl From<crate::session::PendingEmail> for FfiPendingEmail {
    fn from(pending: crate::session::PendingEmail) -> Self {
        Self {
            address: pending.address,
            client_secret: pending.client_secret.to_string(),
            sid: pending.sid.to_string(),
            send_attempt: pending.send_attempt,
        }
    }
}

impl TryFrom<FfiPendingEmail> for crate::session::PendingEmail {
    type Error = CoreError;

    fn try_from(pending: FfiPendingEmail) -> Result<Self, CoreError> {
        let invalid = |what: &str| CoreError::Failed {
            msg: format!("Not a valid {what}"),
        };
        Ok(Self {
            address: pending.address,
            client_secret: ruma::ClientSecret::parse(pending.client_secret)
                .map_err(|_| invalid("client secret"))?,
            sid: ruma::SessionId::parse(pending.sid).map_err(|_| invalid("session ID"))?,
            send_attempt: pending.send_attempt,
        })
    }
}

// The room list, invites, member profiles, the directory and the share
// picker of the Android variant: one block, added in the second fix round
// of 22 December 2026 (doc/android-settings.md has the round).

/// Who invited us to a room.
#[derive(uniffi::Record)]
pub struct FfiInvite {
    /// The ID of the inviter, when the invite names one.
    pub inviter_id: Option<String>,
    /// The display name of the inviter, when they have one.
    pub inviter_name: Option<String>,
    /// The avatar of the inviter, as an `mxc:` URI, when they have one.
    pub inviter_avatar_url: Option<String>,
}

/// One message read from a room that was not joined.
#[derive(uniffi::Record)]
pub struct FfiPeekedMessage {
    /// The ID of the sender.
    pub sender: String,
    /// The name to show the sender under: their display name when it is
    /// known and unambiguous, their ID otherwise.
    pub sender_name: String,
    /// The plain-text body.
    pub body: String,
    /// When it was sent, in milliseconds since the Unix epoch.
    pub timestamp: u64,
}

/// What our own user may do in a room, and to one of its members.
#[derive(uniffi::Record)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per action the member profile offers or hides"
)]
pub struct FfiMemberActions {
    /// Whether we may invite somebody to the room.
    pub can_invite: bool,
    /// Whether we may kick this member.
    pub can_kick: bool,
    /// Whether we may ban this member.
    pub can_ban: bool,
    /// Whether we may lift a ban on this member.
    pub can_unban: bool,
    /// Whether we may change this member's power level.
    pub can_change_power_level: bool,
    /// Our own power level, which is the highest we can hand out;
    /// `i64::MAX` stands for infinite.
    pub own_power_level: i64,
}

#[uniffi::export]
impl CoreApp {
    /// Who invited us to the given room. `None` when the room is not a
    /// pending invite or the invite could not be read.
    pub async fn room_invite(&self, room_id: String) -> Option<FfiInvite> {
        let room = self.room(&room_id).ok()?;
        let matrix_room = room.matrix_room().clone();

        let invite = RUNTIME
            .spawn(async move { matrix_room.invite_details().await })
            .await
            .expect("task was not aborted")
            .ok()?;

        Some(match invite.inviter {
            Some(inviter) => FfiInvite {
                inviter_id: Some(inviter.user_id().to_string()),
                inviter_name: inviter.display_name().map(ToOwned::to_owned),
                inviter_avatar_url: inviter.avatar_url().map(ToString::to_string),
            },
            None => FfiInvite {
                inviter_id: room.inviter_user_id().map(|user_id| user_id.to_string()),
                inviter_name: None,
                inviter_avatar_url: None,
            },
        })
    }

    /// A matrix.to link to the given room, with the routing the SDK
    /// computes — what the application's Copy Room Link puts on the
    /// clipboard. Without routing, the link is the room ID's own.
    pub async fn room_permalink(&self, room_id: String) -> Result<String, CoreError> {
        let room = self.room(&room_id)?;
        let matrix_room = room.matrix_room().clone();

        let permalink = RUNTIME
            .spawn(async move { matrix_room.matrix_to_permalink().await })
            .await
            .expect("task was not aborted");

        Ok(permalink.map_or_else(
            |_| room.room_id().matrix_to_uri().to_string(),
            |uri| uri.to_string(),
        ))
    }

    /// Mark the given room as unread, as the application's sidebar menu
    /// does. Reading the room, or `mark_room_read()`, takes the mark off.
    pub async fn mark_room_unread(&self, room_id: String) {
        let Ok(room) = self.room(&room_id) else {
            return;
        };

        room.mark_as_unread().await;
    }

    /// Report the given room to the administrator of our homeserver. The
    /// reason may be empty. We do not have to be joined: reporting a room
    /// we were invited to and do not want is the main case
    /// (doc/reporting.md).
    pub async fn report_room(&self, room_id: String, reason: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let matrix_room = room.matrix_room().clone();

        RUNTIME
            .spawn(async move { matrix_room.report_room(reason).await })
            .await
            .expect("task was not aborted")
            .map(|_| ())
            .map_err(|report_error| {
                tracing::error!("Could not report room {room_id}: {report_error}");
                CoreError::Failed {
                    msg: "Could not report the room".to_owned(),
                }
            })
    }

    /// Report the given user to the administrator of our homeserver. The
    /// reason may be empty, and is the only thing that says what the user
    /// did (doc/reporting.md).
    pub async fn report_user(&self, user_id: String, reason: String) -> Result<(), CoreError> {
        use ruma::api::client::reporting::report_user;

        let session = self.session()?;
        let user_id = parse_user_id(&user_id)?;
        let client = session.client();

        let request = report_user::v3::Request::new(user_id.clone(), reason);
        RUNTIME
            .spawn(async move { client.send(request).await })
            .await
            .expect("task was not aborted")
            .map(|_| ())
            .map_err(|report_error| {
                tracing::error!("Could not report user {user_id}: {report_error}");
                CoreError::Failed {
                    msg: "Could not report the user".to_owned(),
                }
            })
    }

    /// The IDs of the rooms shared with the given user, restricted to the
    /// rooms this session knows. `None` when the homeserver does not answer
    /// the endpoint, which is not an error: the section is simply not
    /// drawn (doc/mutual-rooms.md).
    pub async fn mutual_rooms(&self, user_id: String) -> Option<Vec<String>> {
        let session = self.first_ready_session()?;
        let user_id = parse_user_id(&user_id).ok()?;
        let client = session.client();

        let rooms = RUNTIME
            .spawn(async move { crate::matrix::fetch_mutual_rooms(&client, user_id).await })
            .await
            .expect("task was not aborted")?;

        Some(
            rooms
                .into_iter()
                .filter(|room_id| session.room_list().get(room_id).is_some())
                .map(|room_id| room_id.to_string())
                .collect(),
        )
    }

    /// The last messages of a room that is not joined, oldest first. Fails
    /// for a room that is not world-readable and for one this homeserver
    /// does not have, which is most remote rooms (doc/peeking.md).
    pub async fn peek_room(&self, room_id: String) -> Result<Vec<FfiPeekedMessage>, CoreError> {
        let session = self.session()?;
        let room_id = parse_room_id(&room_id)?;

        let messages = session
            .peek_room(&room_id)
            .await
            .map_err(|_refused| CoreError::Failed {
                msg: "This room cannot be previewed from your homeserver".to_owned(),
            })?;

        Ok(messages
            .iter()
            .map(|message| FfiPeekedMessage {
                sender: message.event().sender.to_string(),
                sender_name: message.sender_name(),
                body: message.body().to_owned(),
                timestamp: message.timestamp().0.into(),
            })
            .collect())
    }

    /// What our own user may do in the given room and to the given member
    /// of it, by the room's power levels. Everything is refused for a room
    /// this session does not know.
    pub async fn member_actions(&self, room_id: String, user_id: String) -> FfiMemberActions {
        use ruma::events::room::power_levels::{
            PowerLevelAction, PowerLevelUserAction, UserPowerLevel,
        };

        let refused = FfiMemberActions {
            can_invite: false,
            can_kick: false,
            can_ban: false,
            can_unban: false,
            can_change_power_level: false,
            own_power_level: 0,
        };
        let Ok(room) = self.room(&room_id) else {
            return refused;
        };
        let Ok(user_id) = parse_user_id(&user_id) else {
            return refused;
        };

        let permissions = room.permissions();
        permissions.ensure_loaded().await;

        FfiMemberActions {
            can_invite: permissions.is_allowed_to(PowerLevelAction::Invite),
            can_kick: permissions.can_do_to_user(&user_id, PowerLevelUserAction::Kick),
            can_ban: permissions.can_do_to_user(&user_id, PowerLevelUserAction::Ban),
            can_unban: permissions.can_do_to_user(&user_id, PowerLevelUserAction::Unban),
            can_change_power_level: permissions
                .can_do_to_user(&user_id, PowerLevelUserAction::ChangePowerLevel),
            own_power_level: if let UserPowerLevel::Int(level) = permissions.own_power_level() {
                level.into()
            } else {
                i64::MAX
            },
        }
    }

    /// The IDs of the joined rooms our own user may not send a message to,
    /// by their power levels — what a room picker leaves out. A room whose
    /// power levels are not in the store counts as one that takes messages.
    pub async fn rooms_refusing_messages(&self) -> Vec<String> {
        use ruma::events::{MessageLikeEventType, room::power_levels::PowerLevelAction};

        let Some(session) = self.first_ready_session() else {
            return Vec::new();
        };

        let mut refusing = Vec::new();
        for room in session.room_list().snapshot() {
            if !room.is_joined() {
                continue;
            }

            let permissions = room.permissions();
            permissions.ensure_loaded().await;
            if !permissions.is_allowed_to(PowerLevelAction::SendMessage(
                MessageLikeEventType::RoomMessage,
            )) {
                refusing.push(room.room_id().to_string());
            }
        }

        refusing
    }
}

/// One user the directory found for a search term.
#[derive(uniffi::Record)]
pub struct FfiUserSearchResult {
    /// The ID of the user.
    pub user_id: String,
    /// The display name, when one is set.
    pub display_name: Option<String>,
    /// The avatar, as an `mxc:` URI, when one is set.
    pub avatar_url: Option<String>,
}

/// One room of the public directory.
#[derive(uniffi::Record)]
pub struct FfiPublicRoom {
    /// The ID of the room.
    pub room_id: String,
    /// The public name of the room, when it has one.
    pub name: Option<String>,
    /// The topic of the room, when it has one.
    pub topic: Option<String>,
    /// The canonical alias of the room, when it has one.
    pub alias: Option<String>,
    /// How many members the room has.
    pub joined_members: u64,
    /// Whether this session is already in the room.
    pub is_joined: bool,
    /// The avatar of the room, as an `mxc:` URI, when it has one.
    pub avatar_url: Option<String>,
    /// Whether the room can be read without joining it: world-readable
    /// and not encrypted (doc/peeking.md).
    pub can_peek: bool,
}

/// One page of the public directory.
#[derive(uniffi::Record)]
pub struct FfiPublicRoomPage {
    /// The rooms of this page.
    pub rooms: Vec<FfiPublicRoom>,
    /// The token to request the next page with, absent at the end.
    pub next_batch: Option<String>,
}

/// One page of the media history.
#[derive(uniffi::Record)]
pub struct FfiHistoryPage {
    /// The media events of this page, newest first.
    pub events: Vec<FfiHistoryEvent>,
    /// The token to request the next page with, absent at the start of
    /// the room.
    pub next_token: Option<String>,
}

/// A GIF the picker can present and send.
#[derive(uniffi::Record)]
pub struct FfiGif {
    /// The identifier of the GIF, stable across requests.
    pub id: i64,
    /// The identifier used to report the GIF as shared, valid only for the
    /// response it came in.
    pub slug: String,
    /// A description of the GIF, never empty.
    pub title: String,
    /// The variant to present in the picker: the smallest one, WebP over GIF.
    pub preview_url: String,
    /// The width of the preview, in pixels.
    pub preview_width: u32,
    /// The height of the preview, in pixels.
    pub preview_height: u32,
    /// The variant to send: the largest GIF within the send-size limit.
    pub send_url: String,
    /// The width of the sent variant, in pixels.
    pub send_width: u32,
    /// The height of the sent variant, in pixels.
    pub send_height: u32,
    /// The size of the sent variant, in bytes.
    pub send_size: u64,
}

/// One page of GIF search results.
#[derive(uniffi::Record)]
pub struct FfiGifPage {
    /// The GIFs of this page.
    pub gifs: Vec<FfiGif>,
    /// Whether another page can be requested.
    pub has_next: bool,
}

impl CoreApp {
    /// Run the given action with the matrix room and parsed user ID, off
    /// the runtime.
    async fn with_room_user<F, Fut>(
        &self,
        room_id: String,
        user_id: String,
        action: F,
    ) -> Result<(), CoreError>
    where
        F: FnOnce(matrix_sdk::room::Room, ruma::OwnedUserId) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), CoreError>> + Send,
    {
        let Some(session) = self.first_ready_session() else {
            return Err(CoreError::Failed {
                msg: "No session".to_owned(),
            });
        };

        RUNTIME
            .spawn(async move {
                let room_id = ruma::RoomId::parse(&room_id).map_err(|_| CoreError::Failed {
                    msg: "Invalid room ID".to_owned(),
                })?;
                let user_id =
                    ruma::UserId::parse(user_id.trim()).map_err(|_| CoreError::Failed {
                        msg: "That is not a valid user ID".to_owned(),
                    })?;
                let room = session
                    .room_list()
                    .get(&room_id)
                    .ok_or_else(|| CoreError::Failed {
                        msg: "Unknown room".to_owned(),
                    })?;

                action(room.matrix_room().clone(), user_id).await
            })
            .await
            .expect("task was not aborted")
    }

    /// The active session — or, when none was chosen or the chosen one
    /// is gone, the first session that is ready.
    fn first_ready_session(&self) -> Option<Session> {
        self.session_list.active_session()
    }

    /// The call with the given ID, if it is the one that is happening.
    fn call(&self, call_id: &str) -> Result<crate::session::Call, CoreError> {
        let session = self.session()?;

        session
            .calls()
            .call_with_id(call_id)
            .ok_or_else(|| CoreError::from(crate::session::CallError::NoSuchCall))
    }

    /// The active session, or the error the FFI reports when there is
    /// none.
    ///
    /// The same four lines were written out 66 times before Phase 3; every
    /// method that resolves one is expected to come through here.
    fn session(&self) -> Result<Session, CoreError> {
        self.first_ready_session().ok_or_else(|| CoreError::Failed {
            msg: "No session".to_owned(),
        })
    }

    /// The timelines the foreign side has open over the given room besides
    /// the room's own: the thread, the pinned events and the one focused on
    /// an event, whichever exist.
    fn shown_timelines(&self, room_id: &str) -> Vec<crate::session::Timeline> {
        let thread = self
            .open_thread
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
            .filter(|open| open.room_id == room_id)
            .map(|open| open.timeline.clone());
        let pinned = self
            .open_pinned
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
            .filter(|open| open.room_id == room_id)
            .map(|open| open.timeline.clone());
        let focus = self
            .open_focus
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
            .filter(|open| open.room_id == room_id)
            .map(|open| open.timeline.clone());

        thread.into_iter().chain(focus).chain(pinned).collect()
    }

    /// The timeline that drew the item with the given unique ID.
    ///
    /// A unique ID is unique to its timeline and no further, and the
    /// foreign side hands back nothing else for a message it shows: the
    /// third item of a thread, looked up in the room's own timeline, was
    /// the third message of the room, or nothing. The core's timelines
    /// mark their IDs (`Timeline::owns_item()`), so the ID says which of
    /// the open ones it came from; one that none of them claims is the
    /// room's.
    fn timeline_of_item(
        &self,
        room: &Room,
        room_id: &str,
        unique_id: &str,
    ) -> crate::session::Timeline {
        self.shown_timelines(room_id)
            .into_iter()
            .find(|timeline| timeline.owns_item(unique_id))
            .unwrap_or_else(|| room.live_timeline())
    }

    /// The timeline focused on the given event, when it is the one the
    /// focus listener follows.
    fn open_focus_timeline(
        &self,
        room_id: &str,
        event_id: &str,
    ) -> Option<crate::session::Timeline> {
        self.open_focus
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
            .filter(|open| open.room_id == room_id && open.event_id == event_id)
            .map(|open| open.timeline.clone())
    }

    /// The timeline of the given thread, when it is the one the thread
    /// listener follows.
    fn open_thread_timeline(
        &self,
        room_id: &str,
        root_event_id: &str,
    ) -> Option<crate::session::Timeline> {
        self.open_thread
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
            .filter(|open| open.room_id == room_id && open.root_event_id == root_event_id)
            .map(|open| open.timeline.clone())
    }

    /// The ready session of the given account, whichever one is active,
    /// or the error the FFI reports when this device has none.
    fn session_of(&self, user_id: &str) -> Result<Session, CoreError> {
        self.session_list
            .ready_sessions()
            .into_iter()
            .find(|session| session.user_id().as_str() == user_id)
            .ok_or_else(|| CoreError::Failed {
                msg: "No session".to_owned(),
            })
    }

    /// The room with the given ID in the given account's session.
    fn room_of(&self, user_id: &str, room_id: &str) -> Result<crate::session::Room, CoreError> {
        let session = self.session_of(user_id)?;
        let room_id = parse_room_id(room_id)?;

        session
            .room_list()
            .get(&room_id)
            .ok_or_else(|| CoreError::Failed {
                msg: "Unknown room".to_owned(),
            })
    }

    /// The room with the given ID in the active session, or the error the
    /// FFI reports when the ID does not parse or the room is not known.
    ///
    /// The other half of the preamble Phase 3 collapses: "Invalid room ID"
    /// was written out 39 times and "Unknown room" 34.
    fn room(&self, room_id: &str) -> Result<crate::session::Room, CoreError> {
        let session = self.session()?;
        let room_id = parse_room_id(room_id)?;

        session
            .room_list()
            .get(&room_id)
            .ok_or_else(|| CoreError::Failed {
                msg: "Unknown room".to_owned(),
            })
    }
}

impl Drop for CoreApp {
    fn drop(&mut self) {
        if let Ok(Some(handle)) = self.listener_handle.get_mut().map(Option::take) {
            handle.abort();
        }
        if let Ok(Some(handle)) = self.account_rooms_handle.get_mut().map(Option::take) {
            handle.abort();
        }
    }
}

/// Wait until the session list has a ready session, and return it.
/// The verification flows in progress and their listener.
impl CoreApp {
    /// The login the discovery step started, for the flow's next step.
    fn pending_login_flow(&self) -> Result<crate::login::LoginFlow, CoreError> {
        self.pending_login
            .lock()
            .expect("mutex is not poisoned")
            .clone()
            .ok_or_else(|| CoreError::Failed {
                msg: "No login in progress".to_owned(),
            })
    }

    /// The ongoing verification with the given flow ID.
    fn verification(
        &self,
        flow_id: &str,
    ) -> Result<crate::session::IdentityVerification, CoreError> {
        self.session()?
            .verification_list()
            .snapshot()
            .into_iter()
            .find(|verification| verification.flow_id() == flow_id)
            .ok_or_else(|| CoreError::Failed {
                msg: "No verification in progress".to_owned(),
            })
    }

    /// Make the logged-in client of the given flow a stored session and
    /// the active one — the tail of every login.
    async fn adopt_login(&self, flow: crate::login::LoginFlow) -> Result<(), CoreError> {
        let list = self.session_list.clone();

        // `Session::create` opens the sqlite store and `prepare` starts the
        // sync, so this runs on the runtime.
        let session_id = RUNTIME
            .spawn(async move {
                list.adopt_logged_in_client(flow.into_client())
                    .await
                    .map(|session| session.session_id().to_owned())
            })
            .await
            .expect("task was not aborted")
            .map_err(|adopt_error| CoreError::Failed {
                msg: crate::UserFacingError::to_user_facing(&adopt_error),
            })?;

        self.set_active_session(session_id);
        Ok(())
    }
}

/// What the session takes on this device, in bytes. The media kinds are
/// a different measure from the stores and do not add up to them.
#[derive(uniffi::Record, Clone, Copy)]
pub struct FfiStorageUsage {
    /// Everything under the session's folders.
    pub total_bytes: u64,
    /// The media cache.
    pub media_store_bytes: Option<u64>,
    /// The kept messages.
    pub event_cache_bytes: Option<u64>,
    /// The search index.
    pub search_index_bytes: Option<u64>,
    /// Rooms, members and account data.
    pub state_store_bytes: Option<u64>,
    /// The encryption keys.
    pub crypto_store_bytes: Option<u64>,
    /// Pictures among the kept messages.
    pub images: FfiMediaKindUsage,
    /// Videos among the kept messages.
    pub videos: FfiMediaKindUsage,
    /// Audio among the kept messages.
    pub audio: FfiMediaKindUsage,
    /// Other files among the kept messages.
    pub files: FfiMediaKindUsage,
}

/// A message the homeserver is holding to send later.
#[derive(uniffi::Record, Clone)]
pub struct FfiScheduledMessage {
    /// The homeserver's name for it, for cancelling or sending now.
    pub delay_id: String,
    /// The room it goes to.
    pub room_id: String,
    /// The name of that room, or its ID when the room is not known here.
    pub room_name: String,
    /// When it is sent, in milliseconds since the epoch.
    pub send_at_ms: u64,
    /// What it says. `None` for an encrypted message that was scheduled
    /// from another device.
    pub body: Option<String>,
}

/// The sentence for a failure of scheduling.
fn schedule_failure(error: crate::session::ScheduleError) -> CoreError {
    use crate::session::ScheduleError;

    tracing::error!("Scheduled messages: {error}");
    CoreError::from(match error {
        ScheduleError::InPast => "That time has already passed".to_owned(),
        ScheduleError::TooFarAhead => format!(
            "A message can be scheduled up to {} days ahead",
            crate::session::MAX_SCHEDULE_DAYS
        ),
        ScheduleError::Unsupported => "Your homeserver does not keep messages for later".to_owned(),
        _ => "Could not reach the scheduled messages".to_owned(),
    })
}

/// How many media messages of one kind are kept, and how many bytes of
/// them are cached.
#[derive(uniffi::Record, Clone, Copy)]
pub struct FfiMediaKindUsage {
    /// The messages of this kind.
    pub count: u64,
    /// The bytes of them in the media cache.
    pub bytes: u64,
}

/// One version of a message.
#[derive(uniffi::Record, Clone)]
pub struct FfiEditRevision {
    /// When this version was sent, in milliseconds since the epoch.
    pub timestamp_ms: Option<u64>,
    /// What kind of thing this version is.
    pub kind: FfiEditRevisionKind,
    /// Its text, for [`FfiEditRevisionKind::Text`]; empty otherwise.
    pub body: String,
}

/// What one version of a message is.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiEditRevisionKind {
    /// Text: a message's body, or a file's caption or name.
    Text,
    /// It could not be decrypted.
    UnableToDecrypt,
    /// It was removed.
    Removed,
    /// Something with no text to show.
    Other,
}

/// The refusing of every invitation by the homeserver.
#[derive(uniffi::Record, Clone, Copy)]
pub struct FfiInviteBlocking {
    /// Whether the homeserver does it when asked.
    pub supported: bool,
    /// Whether it is asked to.
    pub blocked: bool,
}

/// How far back a room can be searched on this device.
#[derive(uniffi::Record, Clone, Copy)]
pub struct FfiSearchCoverage {
    /// The time of the oldest message reached, in milliseconds since the
    /// epoch, when any was.
    pub reached_ms: Option<u64>,
    /// Whether that is the first message of the room.
    pub reached_start: bool,
    /// Whether the room is covered as far back as the filling goes: to its
    /// start, or to about three months ago.
    pub is_complete: bool,
    /// Whether this device has a key backup to ask. Without one, a
    /// message it has no keys for was fetched and cannot be found.
    pub has_key_backup: bool,
}

/// Why a message could not be decrypted. Each cause reads differently,
/// because "waiting for the keys" and "the sender refused this device" call
/// for different reactions; only [`FfiUtdCause::Unknown`] promises a retry.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiUtdCause {
    /// No cause is known; decryption is retried when the keys arrive.
    Unknown,
    /// It was sent before this user joined the room.
    SentBeforeWeJoined,
    /// The sender was verified once and has changed identity since.
    VerificationViolation,
    /// The device that sent it has not been verified by its owner.
    UnsignedDevice,
    /// The device that sent it could not be securely found.
    UnknownDevice,
    /// It predates this session, and key backup is off.
    HistoricalMessageAndBackupIsDisabled,
    /// It predates this session, which is not verified.
    HistoricalMessageAndDeviceIsUnverified,
    /// The sender withheld the key because this device is not verified.
    WithheldForUnverifiedOrInsecureDevice,
    /// The sender withheld the key.
    WithheldBySender,
    /// What was sent is not a valid encrypted message.
    Malformed,
    /// It uses an algorithm this application does not know.
    UnsupportedAlgorithm,
}

impl From<&matrix_sdk_ui::timeline::EncryptedMessage> for FfiUtdCause {
    fn from(encrypted_message: &matrix_sdk_ui::timeline::EncryptedMessage) -> Self {
        use matrix_sdk_base::crypto::types::events::UtdCause;
        use matrix_sdk_ui::timeline::EncryptedMessage;

        let EncryptedMessage::MegolmV1AesSha2 { cause, .. } = encrypted_message else {
            return Self::UnsupportedAlgorithm;
        };

        match cause {
            UtdCause::Unknown => Self::Unknown,
            UtdCause::SentBeforeWeJoined => Self::SentBeforeWeJoined,
            UtdCause::VerificationViolation => Self::VerificationViolation,
            UtdCause::UnsignedDevice => Self::UnsignedDevice,
            UtdCause::UnknownDevice => Self::UnknownDevice,
            UtdCause::HistoricalMessageAndBackupIsDisabled => {
                Self::HistoricalMessageAndBackupIsDisabled
            }
            UtdCause::HistoricalMessageAndDeviceIsUnverified => {
                Self::HistoricalMessageAndDeviceIsUnverified
            }
            UtdCause::WithheldForUnverifiedOrInsecureDevice => {
                Self::WithheldForUnverifiedOrInsecureDevice
            }
            UtdCause::WithheldBySender => Self::WithheldBySender,
            UtdCause::Malformed => Self::Malformed,
        }
    }
}

/// What became of a call, as far as the room can tell.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum FfiCallOutcome {
    /// An invite was seen and nothing has happened to it yet.
    Ringing,
    /// Somebody answered it.
    Answered,
    /// Somebody said no to it.
    Declined,
    /// It stopped ringing without being answered.
    Missed,
}

/// One ICE candidate, in both spellings the wild asks for.
#[derive(uniffi::Record, Clone)]
pub struct FfiIceCandidate {
    /// The candidate line.
    pub candidate: String,
    /// The media stream it belongs to.
    pub sdp_mid: Option<String>,
    /// The index of the media line it belongs to.
    pub sdp_m_line_index: u32,
}

/// Why a call ended, as far as the other end said.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum FfiCallEnd {
    /// Somebody hung up.
    HungUp,
    /// The other party declined.
    Declined,
    /// Another of our own sessions took it.
    AnsweredElsewhere,
}

/// The ICE servers a homeserver hands out.
#[derive(uniffi::Record, Default)]
pub struct FfiTurnServers {
    /// The server URIs, `stun:` and `turn:` as the server gave them.
    pub uris: Vec<String>,
    /// The username for the TURN servers.
    pub username: String,
    /// The password for the TURN servers.
    pub password: String,
    /// How long the credentials last.
    pub ttl_seconds: u64,
}

/// What the embedder is told about calls. The core speaks `m.call.*`;
/// the media itself is the embedder's business.
#[uniffi::export(with_foreign)]
pub trait CallListener: Send + Sync {
    /// Somebody is calling, with the description they offered.
    fn on_incoming(&self, call_id: String, room_id: String, caller: String, sdp: String);
    /// A call we placed was answered, with the description to apply.
    fn on_answer(&self, call_id: String, sdp: String);
    /// The other end gathered candidates.
    fn on_candidates(&self, call_id: String, candidates: Vec<FfiIceCandidate>);
    /// The other end wants to renegotiate: apply the description, and
    /// when it is an offer answer it with `send_call_negotiate`.
    fn on_negotiate(&self, call_id: String, sdp: String, session_type: String);
    /// The call is over.
    fn on_ended(&self, call_id: String, reason: FfiCallEnd);
}

/// What feeds the foreign call listener from the core's calls.
///
/// The core's `Calls` is the state; this follows the one active call and
/// turns the application's events and states into the listener's five
/// calls.
#[derive(Default)]
struct CallBridge {
    listener: Mutex<Option<Arc<dyn CallListener>>>,
    /// The task following the active call.
    watch_handle: Mutex<Option<tokio::task::AbortHandle>>,
}

impl CallBridge {
    fn emit(&self, f: impl FnOnce(&Arc<dyn CallListener>)) {
        if let Some(listener) = self
            .listener
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
        {
            f(listener);
        }
    }

    /// Follow one call to its end.
    ///
    /// An incoming call is reported with its offer; from then on what the
    /// other end sends is handed over, and the end is reported with the
    /// closest of the listener's three reasons.
    fn follow(self: Arc<Self>, call: crate::session::Call) {
        use crate::session::{CallEvent, CallState};

        RUNTIME.spawn(async move {
            let call_id = call.call_id().to_string();
            let mut events = call.subscribe_events();
            let mut states = call.subscribe_state();

            if !call.is_outgoing()
                && let Some(offer) = call.pending_offer()
            {
                // A call that took over from ours in a glare is one the
                // application answers on the spot; this side has no way
                // to say so, and it rings.
                let room_id = call.room().room_id().to_string();
                let caller = call
                    .remote_user_id()
                    .map(|user_id| user_id.to_string())
                    .unwrap_or_default();
                let call_id = call_id.clone();
                self.emit(move |listener| {
                    listener.on_incoming(call_id, room_id, caller, offer.sdp);
                });
            }

            loop {
                if call.state().is_ended() {
                    let reason = ffi_call_end(call.end_reason());
                    let call_id = call_id.clone();
                    self.emit(move |listener| listener.on_ended(call_id, reason));
                    break;
                }

                tokio::select! {
                    event = events.recv() => match event {
                        Ok(CallEvent::Answer { sdp }) => {
                            let call_id = call_id.clone();
                            self.emit(move |listener| listener.on_answer(call_id, sdp));
                        }
                        Ok(CallEvent::Candidates(candidates)) => {
                            let candidates: Vec<FfiIceCandidate> = candidates
                                .iter()
                                // The empty candidate means "that is all of
                                // them"; WebRTC has nothing to do with it.
                                .filter(|candidate| !candidate.candidate.is_empty())
                                .map(|candidate| FfiIceCandidate {
                                    candidate: candidate.candidate.clone(),
                                    sdp_mid: candidate.sdp_mid.clone(),
                                    sdp_m_line_index: candidate
                                        .sdp_m_line_index
                                        .and_then(|index| u32::try_from(u64::from(index)).ok())
                                        .unwrap_or(0),
                                })
                                .collect();
                            if candidates.is_empty() {
                                continue;
                            }
                            let call_id = call_id.clone();
                            self.emit(move |listener| listener.on_candidates(call_id, candidates));
                        }
                        Ok(CallEvent::Negotiate { sdp, is_answer }) => {
                            let session_type = if is_answer { "answer" } else { "offer" };
                            let call_id = call_id.clone();
                            self.emit(move |listener| {
                                listener.on_negotiate(call_id, sdp, session_type.to_owned());
                            });
                        }
                        // The callee's crossed offer gives way; the
                        // listener has no call for a rollback, and the
                        // embedder's WebRTC settles it on its own.
                        Ok(CallEvent::RollbackLocalDescription)
                        | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    },
                    state = states.next() => {
                        if state.is_none() || state == Some(CallState::Ended) {
                            let reason = ffi_call_end(call.end_reason());
                            let call_id = call_id.clone();
                            self.emit(move |listener| listener.on_ended(call_id, reason));
                            break;
                        }
                    }
                }
            }
        });
    }
}

/// The listener's reason for a call ending, the closest of its three.
fn ffi_call_end(reason: crate::session::CallEndReason) -> FfiCallEnd {
    use crate::session::CallEndReason;

    match reason {
        CallEndReason::Declined => FfiCallEnd::Declined,
        CallEndReason::AnsweredElsewhere => FfiCallEnd::AnsweredElsewhere,
        CallEndReason::HungUp
        | CallEndReason::NotAnswered
        | CallEndReason::NoConnection
        | CallEndReason::MediaFailed
        | CallEndReason::Failed => FfiCallEnd::HungUp,
    }
}

impl From<crate::session::CallOutcome> for FfiCallOutcome {
    fn from(outcome: crate::session::CallOutcome) -> Self {
        use crate::session::CallOutcome;

        match outcome {
            CallOutcome::Ringing => Self::Ringing,
            CallOutcome::Answered => Self::Answered,
            CallOutcome::Declined => Self::Declined,
            CallOutcome::Missed => Self::Missed,
        }
    }
}

/// What became of the calls the session saw, keyed as the timeline items
/// carry the call ID.
fn ffi_call_outcomes(session: &Session) -> std::collections::HashMap<String, FfiCallOutcome> {
    session
        .calls()
        .outcomes_snapshot()
        .into_iter()
        .map(|(call_id, outcome)| (call_id.to_string(), outcome.into()))
        .collect()
}

/// What feeds the foreign verification listener from the core's list.
///
/// The core's `VerificationList` is the state; this is the task that
/// follows each verification it holds and turns the application's states
/// into the four calls the listener has.
#[derive(Default)]
struct VerificationBridge {
    listener: Mutex<Option<Arc<dyn VerificationListener>>>,
    /// The flows already being followed.
    followed: Mutex<std::collections::HashSet<String>>,
    /// The session whose list is being followed, if any.
    bound_session: Mutex<Option<String>>,
    /// The task following the list.
    watch_handle: Mutex<Option<tokio::task::AbortHandle>>,
}

impl VerificationBridge {
    fn emit(&self, f: impl FnOnce(&Arc<dyn VerificationListener>)) {
        if let Some(listener) = self
            .listener
            .lock()
            .expect("mutex is not poisoned")
            .as_ref()
        {
            f(listener);
        }
    }

    /// Follow one verification to its end, reporting what the listener can
    /// take: the request, the emojis, done, or cancelled.
    ///
    /// Nothing is started from here. This used to start SAS as soon as a
    /// request this side had accepted was ready, for want of a page to
    /// choose a method on. The request reports ready before the event that
    /// says so has left, so the start could reach the other session first,
    /// which drops it: this side then waited for an answer that would never
    /// come, and the other session's own start met a request already busy.
    /// The embedder asks, with `start_sas_verification()`.
    fn follow(self: Arc<Self>, verification: crate::session::IdentityVerification) {
        use crate::session::VerificationState;

        RUNTIME.spawn(async move {
            let flow_id = verification.flow_id().to_owned();
            let mut states = verification.subscribe_state();
            let mut reported_request = false;
            let mut reported_emojis = false;

            loop {
                let state = states.get();
                match state {
                    VerificationState::Requested if !reported_request => {
                        reported_request = true;
                        let flow_id = flow_id.clone();
                        let user_id = verification.other_user_id().to_string();
                        self.emit(move |listener| listener.on_request(flow_id, user_id));
                    }
                    VerificationState::SasConfirm if !reported_emojis => {
                        reported_emojis = true;
                        let emojis: Vec<FfiSasEmoji> = verification
                            .sas_emoji()
                            .map(|emojis| {
                                emojis
                                    .iter()
                                    .map(|emoji| FfiSasEmoji {
                                        symbol: emoji.symbol.to_owned(),
                                        description: emoji.description.to_owned(),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let flow_id = flow_id.clone();
                        self.emit(move |listener| listener.on_emojis(flow_id, emojis));
                    }
                    VerificationState::Done => {
                        let flow_id = flow_id.clone();
                        self.emit(move |listener| listener.on_done(flow_id));
                        break;
                    }
                    VerificationState::Cancelled
                    | VerificationState::Dismissed
                    | VerificationState::RoomLeft
                    | VerificationState::Error
                    | VerificationState::NoSupportedMethods => {
                        let reason = verification
                            .cancel_info()
                            .map_or_else(|| format!("{state:?}"), |info| info.reason().to_owned());
                        let flow_id = flow_id.clone();
                        self.emit(move |listener| listener.on_cancelled(flow_id, reason));
                        break;
                    }
                    _ => {}
                }

                if states.next().await.is_none() {
                    break;
                }
            }

            self.followed
                .lock()
                .expect("mutex is not poisoned")
                .remove(&flow_id);
        });
    }
}

/// The session a listener should follow: the active one, waited for.
///
/// While the session chosen as active is still being restored this waits
/// for it rather than taking the first that is ready, which is what
/// [`SessionList::active_session()`] falls back on. A listener armed in
/// that window — at start, or by a notification tapped for an account
/// whose session is slower to come up — used to follow the other account
/// for good, and the window showed its rooms under the chosen one's name.
async fn wait_for_ready_session(list: &SessionList) -> Session {
    let (_, mut stream) = list.subscribe_entries();

    loop {
        if !list.is_active_loading()
            && let Some(session) = list.active_session()
        {
            return session;
        }

        let _ = stream.next().await;
    }
}

/// Push the session's room list to the listener, now and on every change.
///
/// Snapshots rather than diffs, debounced: correctness first, the diff
/// bridge comes with the facade's real API pass.
async fn push_room_updates(session: &Session, listener: Arc<dyn RoomListListener>) {
    let room_list = session.room_list().clone();
    let (notify_tx, mut notify_rx) = mpsc::unbounded_channel::<()>();

    // Any room-list diff is a change, and every room added is watched for
    // the changes the sidebar shows.
    {
        let (rooms, mut stream) = room_list.subscribe_entries();
        for room in &rooms {
            watch_room(room, &room_list, &notify_tx);
        }

        let notify_tx = notify_tx.clone();
        let watched_list = room_list.clone();
        RUNTIME.spawn(async move {
            loop {
                let diff = tokio::select! {
                    () = notify_tx.closed() => break,
                    diff = stream.next() => diff,
                };
                let Some(diff) = diff else {
                    break;
                };

                for room in diff_added_rooms(&diff) {
                    watch_room(&room, &watched_list, &notify_tx);
                }

                if notify_tx.send(()).is_err() {
                    break;
                }
            }
        });
    }

    if let Some(event_cache) = session.client().event_cache() {
        // Subscribed to here rather than in the task, so that nothing the
        // first look is too early for is missed.
        let updates = event_cache.subscribe_to_room_generic_updates();
        RUNTIME.spawn(watch_latest_messages(
            room_list.clone(),
            updates,
            notify_tx.clone(),
        ));
    }

    loop {
        let snapshot: Vec<FfiRoom> = room_list.snapshot().iter().map(FfiRoom::from).collect();
        listener.on_update(snapshot);

        if notify_rx.recv().await.is_none() {
            break;
        }

        // Debounce: collect the burst before snapshotting again.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        while notify_rx.try_recv().is_ok() {}
    }
}

/// Keep what the newest message of each room needs looked up, and nudge the
/// notify channel when that changed a line of the list: once for every room,
/// and again for a room whose stored events changed.
///
/// The SDK's own answer is watched by `watch_room()`. This is for what it
/// does not say, a stable poll above all, which moves nothing there.
async fn watch_latest_messages(
    room_list: crate::session::RoomList,
    mut updates: tokio::sync::broadcast::Receiver<
        matrix_sdk::event_cache::RoomEventCacheGenericUpdate,
    >,
    notify_tx: mpsc::UnboundedSender<()>,
) {
    use tokio::sync::broadcast::error::RecvError;

    let mut has_changed = false;
    for room in room_list.snapshot() {
        if notify_tx.is_closed() {
            return;
        }
        has_changed |= room.refresh_latest_message().await;
    }
    if has_changed && notify_tx.send(()).is_err() {
        return;
    }

    loop {
        let update = tokio::select! {
            () = notify_tx.closed() => break,
            update = updates.recv() => update,
        };
        let room_id = match update {
            Ok(update) => update.room_id,
            // Too many at once to keep: the rooms that were missed are
            // looked at with their next event.
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => break,
        };

        let Some(room) = room_list.get(&room_id) else {
            continue;
        };
        // A room with something unread may have a notification up, showing
        // a message this very change edited or removed; the notifier looks
        // when it is given the list.
        let has_unread = room
            .matrix_room()
            .unread_notification_counts()
            .notification_count
            > 0;
        if (room.refresh_latest_message().await || has_unread) && notify_tx.send(()).is_err() {
            break;
        }
    }
}

/// The rooms the given diff adds to the list.
fn diff_added_rooms(diff: &eyeball_im::VectorDiff<Room>) -> Vec<Room> {
    use eyeball_im::VectorDiff;

    match diff {
        VectorDiff::Append { values } | VectorDiff::Reset { values } => {
            values.iter().cloned().collect()
        }
        VectorDiff::PushBack { value }
        | VectorDiff::PushFront { value }
        | VectorDiff::Insert { value, .. }
        | VectorDiff::Set { value, .. } => vec![value.clone()],
        _ => Vec::new(),
    }
}

/// Nudge the notify channel whenever something the sidebar shows changes on
/// the given room.
fn watch_room(
    room: &Room,
    room_list: &crate::session::RoomList,
    notify_tx: &mpsc::UnboundedSender<()>,
) {
    macro_rules! forward {
        ($subscriber:expr) => {{
            let notify_tx = notify_tx.clone();
            let mut subscriber = $subscriber;
            RUNTIME.spawn(async move {
                loop {
                    tokio::select! {
                        // The listener this feeds was replaced or its
                        // account is gone: a quiet room would otherwise
                        // never find out.
                        () = notify_tx.closed() => break,
                        next = subscriber.next() => {
                            if next.is_none() || notify_tx.send(()).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }};
    }

    forward!(room.subscribe_display_name());
    forward!(room.subscribe_category());
    forward!(room.subscribe_highlight());
    forward!(room.subscribe_notification_count());
    forward!(room.subscribe_latest_activity());
    forward!(room.subscribe_is_read());
    forward!(room.subscribe_avatar_url());

    // The latest event is the SDK's, worked out after the sync that raised
    // the count: none of the above moves when it lands, so the snapshot
    // taken for the count carried the message before — and a notification
    // built from it announced the previous message, one behind, every time.
    //
    // The homeserver's count is watched here as well. The core's own is
    // zero in a room whose timeline was read, and does not move when a
    // reply in one of its threads arrives or is read.
    let notify_tx = notify_tx.clone();
    let room_list = room_list.clone();
    let matrix_room = room.matrix_room().clone();
    RUNTIME.spawn(async move {
        let latest_id = |room: &matrix_sdk::Room| match room.latest_event() {
            matrix_sdk::latest_events::LatestEventValue::Remote(event) => {
                event.event_id().map(ToOwned::to_owned)
            }
            _ => None,
        };
        let counts = |room: &matrix_sdk::Room| {
            let counts = room.unread_notification_counts();
            (counts.notification_count, counts.highlight_count)
        };
        let mut seen = latest_id(&matrix_room);
        let mut seen_counts = counts(&matrix_room);
        let mut info = matrix_room.subscribe_info();

        loop {
            tokio::select! {
                // As above; this one also owns the SDK's room, and with
                // it the client and store of an account that logged out.
                () = notify_tx.closed() => break,
                next = info.next() => {
                    if next.is_none() {
                        break;
                    }
                    let now = latest_id(&matrix_room);
                    let now_counts = counts(&matrix_room);
                    let has_new_latest = now != seen;
                    if has_new_latest {
                        // An edit: when the message itself was sent is
                        // looked up before the list says it.
                        if let Some(room) = room_list.get(matrix_room.room_id()) {
                            room.refresh_latest_message().await;
                        }
                    }
                    if has_new_latest || now_counts != seen_counts {
                        seen = now;
                        seen_counts = now_counts;
                        if notify_tx.send(()).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
}

/// Convert an SDK timeline item for the FFI.
/// What the given state-event content change is, for the timeline's
/// sentences.
fn ffi_state_change(
    change: &matrix_sdk_ui::timeline::AnyOtherStateEventContentChange,
) -> FfiStateChange {
    use matrix_sdk_ui::timeline::AnyOtherStateEventContentChange as Change;
    use ruma::events::StateEventContentChange;

    match change {
        Change::RoomName(state) => FfiStateChange::Name {
            name: match state {
                StateEventContentChange::Original { content, .. } => {
                    Some(content.name.clone()).filter(|name| !name.is_empty())
                }
                StateEventContentChange::Redacted(_) => None,
            },
        },
        Change::RoomTopic(state) => FfiStateChange::Topic {
            topic: match state {
                StateEventContentChange::Original { content, .. } => {
                    Some(content.topic.clone()).filter(|topic| !topic.is_empty())
                }
                StateEventContentChange::Redacted(_) => None,
            },
        },
        Change::RoomAvatar(_) => FfiStateChange::Avatar,
        Change::RoomCreate(_) => FfiStateChange::Create,
        Change::RoomEncryption(_) => FfiStateChange::Encryption,
        Change::RoomJoinRules(_) => FfiStateChange::JoinRules,
        Change::RoomHistoryVisibility(_) => FfiStateChange::HistoryVisibility,
        Change::RoomCanonicalAlias(_) => FfiStateChange::CanonicalAlias,
        Change::RoomPinnedEvents(_) => FfiStateChange::PinnedEvents,
        _ => FfiStateChange::Other,
    }
}

/// How many replies sit in the thread rooted at the given event.
///
/// The larger of what the SDK's summary says and what the homeserver
/// counts: the summary is the SDK's count of the replies it holds, and is
/// missing altogether on a root read back from the event cache. See
/// [`crate::session::ThreadCounts`].
fn ffi_thread_replies(event: &matrix_sdk_ui::timeline::EventTimelineItem, room: &Room) -> u64 {
    use matrix_sdk_ui::timeline::TimelineItemContent;

    let held_here = match event.content() {
        TimelineItemContent::MsgLike(msg_like) => msg_like
            .thread_summary
            .as_ref()
            .map(|summary| summary.num_replies),
        _ => None,
    };

    u64::from(room.thread_counts().replies(event.event_id(), held_here))
}

/// The reactions on the given content, aggregated per key.
///
/// Since matrix-sdk 0.20 the SDK keeps reactions on the item rather than on
/// its message content, so that any event can carry them. Only message-like
/// items report them here, as before: nothing draws a reaction under a state
/// event's row, and nothing offers to send one.
fn ffi_reactions(
    event: &matrix_sdk_ui::timeline::EventTimelineItem,
    own_user_id: Option<&ruma::UserId>,
) -> Vec<FfiReaction> {
    use matrix_sdk_ui::timeline::TimelineItemContent;

    if !matches!(event.content(), TimelineItemContent::MsgLike(_)) {
        return Vec::new();
    }

    event
        .reactions()
        .iter()
        .map(|(key, senders)| FfiReaction {
            key: key.clone(),
            count: senders.len() as u64,
            is_own: own_user_id.is_some_and(|own| senders.contains_key(own)),
        })
        .collect()
}

/// The name a state line or a reply quote gives the given user: the one
/// the event itself carries when it has one, the room's member otherwise.
/// `None` when neither is known, and the foreign side falls back to the
/// localpart.
fn ffi_member_name(
    room: &Room,
    user_id: &ruma::UserId,
    from_event: Option<String>,
) -> Option<String> {
    from_event.filter(|name| !name.is_empty()).or_else(|| {
        room.member_list()
            .get(user_id)
            .map(|member| member.display_name_or_localpart())
    })
}

/// The reply context of the given content, if it is a reply.
fn ffi_in_reply_to(
    content: &matrix_sdk_ui::timeline::TimelineItemContent,
    room: &Room,
) -> Option<FfiInReplyTo> {
    use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineDetails, TimelineItemContent};

    let TimelineItemContent::MsgLike(msg_like) = content else {
        return None;
    };

    msg_like.in_reply_to.as_ref().map(|details| {
        let embedded = match &details.event {
            TimelineDetails::Ready(embedded) => Some(embedded),
            _ => None,
        };
        FfiInReplyTo {
            event_id: details.event_id.to_string(),
            sender: embedded.map(|event| event.sender.to_string()),
            sender_display_name: embedded.and_then(|event| {
                let from_profile = match &event.sender_profile {
                    TimelineDetails::Ready(profile) => profile.display_name.clone(),
                    _ => None,
                };
                ffi_member_name(room, &event.sender, from_profile)
            }),
            body: embedded.and_then(|event| match &event.content {
                TimelineItemContent::MsgLike(reply_like) => match &reply_like.kind {
                    MsgLikeKind::Message(message) => Some(message.msgtype().body().to_owned()),
                    MsgLikeKind::Sticker(sticker) => Some(sticker.content().body.clone()),
                    MsgLikeKind::Poll(poll) => {
                        Some(crate::session::poll_preview(&poll.results().question))
                    }
                    _ => None,
                },
                _ => None,
            }),
        }
    })
}

/// The events among the given items that reply to something the timeline
/// has not loaded the details of.
fn replies_missing_details(
    items: &eyeball_im::Vector<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
) -> Vec<ruma::OwnedEventId> {
    use matrix_sdk_ui::timeline::{TimelineDetails, TimelineItemContent};

    items
        .iter()
        .filter_map(|item| {
            let event = item.as_event()?;
            let TimelineItemContent::MsgLike(msg_like) = event.content() else {
                return None;
            };
            let in_reply_to = msg_like.in_reply_to.as_ref()?;
            matches!(in_reply_to.event, TimelineDetails::Unavailable)
                .then(|| event.event_id().map(ToOwned::to_owned))
                .flatten()
        })
        .collect()
}

/// Give the items of the given timeline to the given listener, now and on
/// every change, until the task is aborted.
///
/// A reply whose replied-to event the timeline does not hold is asked
/// for, once, as the application's reply row does; the SDK republishes
/// the item when the answer arrives, so the quote fills in by itself.
async fn push_timeline_items(
    timeline: crate::session::Timeline,
    session: Session,
    room: Room,
    listener: Arc<dyn TimelineListener>,
) {
    let Some((mut items, mut stream)) = timeline.subscribe_items().await else {
        return;
    };
    let own_user_id = session.user_id().clone();
    let mut asked = std::collections::HashSet::new();
    let mut duplicates = crate::session::DuplicateGuard::default();
    // The number under a thread's root is the homeserver's, which arrives
    // on its own time and is a reason to convert the items again.
    room.thread_counts().keep_fresh();
    let mut thread_counts = room.thread_counts().subscribe();
    let mut show_removed = session.settings().subscribe_show_removed_messages();

    loop {
        let show_removed_now = session.settings().show_removed_messages();
        let outcomes = ffi_call_outcomes(&session);
        // The stable form of a poll is aggregated from the items: its
        // votes, its end and its edits are items too, and are not drawn.
        let polls = timeline.stable_polls(&items).await;
        // An event the SDK holds twice crosses the boundary once.
        let superseded = duplicates.superseded(room.room_id(), &items);
        listener.on_update(
            items
                .iter()
                .filter(|item| {
                    let unique_id = &item.unique_id().0;
                    !polls.hides(unique_id)
                        && !superseded.contains(unique_id)
                        && (show_removed_now || !is_removed_message(item))
                })
                .map(|item| {
                    ffi_timeline_item(item, &session, &room, Some(&own_user_id), &outcomes, &polls)
                })
                .collect(),
        );

        for event_id in replies_missing_details(&items) {
            if asked.insert(event_id.clone()) {
                let timeline = timeline.clone();
                RUNTIME.spawn(async move { timeline.fetch_reply_details(event_id).await });
            }
        }

        tokio::select! {
            diffs = stream.next() => {
                let Some(diffs) = diffs else {
                    break;
                };
                for diff in diffs {
                    diff.apply(&mut items);
                }
            }
            Some(_) = thread_counts.next() => {}
            Some(_) = show_removed.next() => {}
        }
    }
}

/// The text a pinned message was last edited to, as the homeserver has it.
struct PinnedEdit {
    /// The plain body of the edit.
    body: String,
    /// Its formatted body, if it has one.
    formatted: Option<ruma::events::room::message::FormattedBody>,
    /// Whether the edit is an emote, which opens with its sender's name.
    is_emote: bool,
}

/// The newest edit of the given text message by its own sender, asked of
/// the homeserver.
async fn latest_edit_of(
    room: &Room,
    event_id: ruma::OwnedEventId,
    sender: ruma::OwnedUserId,
) -> Option<PinnedEdit> {
    use matrix_sdk::room::{IncludeRelations, RelationsOptions};
    use ruma::events::{
        AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
        relation::RelationType,
        room::message::{MessageType, Relation},
    };

    let relations = room
        .matrix_room()
        .relations(
            event_id,
            RelationsOptions {
                include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement),
                ..Default::default()
            },
        )
        .await
        .ok()?;

    relations
        .chunk
        .into_iter()
        .filter_map(|event| {
            let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
                SyncMessageLikeEvent::Original(message),
            )) = event.raw().deserialize().ok()?
            else {
                return None;
            };
            // Only the sender of a message can edit it; a replacement by
            // anybody else is noise a client must not show.
            if message.sender != sender {
                return None;
            }
            let Some(Relation::Replacement(replacement)) = message.content.relates_to else {
                return None;
            };
            let (body, formatted, is_emote) = match replacement.new_content.msgtype {
                MessageType::Text(content) => (content.body, content.formatted, false),
                MessageType::Notice(content) => (content.body, content.formatted, false),
                MessageType::Emote(content) => (content.body, content.formatted, true),
                _ => return None,
            };
            Some((
                message.origin_server_ts,
                PinnedEdit {
                    body,
                    formatted,
                    is_emote,
                },
            ))
        })
        .max_by_key(|(timestamp, _)| *timestamp)
        .map(|(_, edit)| edit)
}

/// Feed the pinned events of a room to the given listener, with each text
/// message as it was last edited.
///
/// The SDK loads a pinned event with its edits once, stores what it got,
/// and afterwards only learns of an edit that a sync hands it while it is
/// running: one that arrived in a sync it was not there for, or that the
/// room's own timeline paginated back to, never reaches the pinned list,
/// which then shows the words the message was first sent with next to a
/// timeline that shows the edit. So every text message in the list that
/// does not already read as edited is asked about once, and the answer is
/// laid over the item.
async fn push_pinned_items(
    timeline: crate::session::Timeline,
    session: Session,
    room: Room,
    listener: Arc<dyn TimelineListener>,
) {
    use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};

    let Some((mut items, mut stream)) = timeline.subscribe_items().await else {
        return;
    };
    let own_user_id = session.user_id().clone();
    let mut asked_replies = std::collections::HashSet::new();
    let mut asked_edits = std::collections::HashSet::new();
    let edits = Arc::new(Mutex::new(
        std::collections::HashMap::<String, PinnedEdit>::new(),
    ));
    let found = Arc::new(tokio::sync::Notify::new());
    let mut duplicates = crate::session::DuplicateGuard::default();
    let mut show_removed = session.settings().subscribe_show_removed_messages();

    loop {
        let show_removed_now = session.settings().show_removed_messages();
        let outcomes = ffi_call_outcomes(&session);
        let polls = timeline.stable_polls(&items).await;
        let superseded = duplicates.superseded(room.room_id(), &items);
        let update = {
            let edits = edits.lock().expect("mutex is not poisoned");
            items
                .iter()
                .filter(|item| {
                    let unique_id = &item.unique_id().0;
                    !polls.hides(unique_id)
                        && !superseded.contains(unique_id)
                        && (show_removed_now || !is_removed_message(item))
                })
                .map(|item| {
                    let mut ffi = ffi_timeline_item(
                        item,
                        &session,
                        &room,
                        Some(&own_user_id),
                        &outcomes,
                        &polls,
                    );
                    if let FfiTimelineItem::Event {
                        event_id: Some(event_id),
                        sender,
                        sender_display_name,
                        body,
                        rich,
                        is_edited,
                        ..
                    } = &mut ffi
                        && !*is_edited
                        && let Some(edit) = edits.get(event_id)
                    {
                        let resolver = RoomMentionNames {
                            session: &session,
                            room: &room,
                        };
                        let sender_name = edit.is_emote.then(|| {
                            sender_display_name.as_deref().unwrap_or_else(|| {
                                sender
                                    .strip_prefix('@')
                                    .and_then(|rest| rest.split(':').next())
                                    .unwrap_or(sender)
                            })
                        });
                        *rich = crate::matrix::rich_text::message_blocks(
                            edit.formatted.as_ref(),
                            &edit.body,
                            &resolver,
                            false,
                            sender_name,
                        )
                        .into_iter()
                        .map(Into::into)
                        .collect();
                        body.clone_from(&edit.body);
                        *is_edited = true;
                    }
                    ffi
                })
                .collect()
        };
        listener.on_update(update);

        for event_id in replies_missing_details(&items) {
            if asked_replies.insert(event_id.clone()) {
                let timeline = timeline.clone();
                RUNTIME.spawn(async move { timeline.fetch_reply_details(event_id).await });
            }
        }

        for item in &items {
            let Some(event) = item.as_event() else {
                continue;
            };
            let Some(event_id) = event.event_id() else {
                continue;
            };
            let TimelineItemContent::MsgLike(msg_like) = event.content() else {
                continue;
            };
            let MsgLikeKind::Message(message) = &msg_like.kind else {
                continue;
            };
            if message.is_edited() || !asked_edits.insert(event_id.to_owned()) {
                continue;
            }

            let room = room.clone();
            let event_id = event_id.to_owned();
            let sender = event.sender().to_owned();
            let edits = edits.clone();
            let found = found.clone();
            RUNTIME.spawn(async move {
                if let Some(edit) = latest_edit_of(&room, event_id.clone(), sender).await {
                    edits
                        .lock()
                        .expect("mutex is not poisoned")
                        .insert(event_id.to_string(), edit);
                    found.notify_one();
                }
            });
        }

        tokio::select! {
            diffs = stream.next() => {
                let Some(diffs) = diffs else {
                    break;
                };
                for diff in diffs {
                    diff.apply(&mut items);
                }
            }
            () = found.notified() => {}
            Some(_) = show_removed.next() => {}
        }
    }
}

/// Whether the given item is the placeholder a removed message leaves,
/// which the "show removed messages" setting keeps from crossing.
fn is_removed_message(item: &matrix_sdk_ui::timeline::TimelineItem) -> bool {
    use crate::matrix::ext_traits::TimelineItemContentExt;

    item.as_event()
        .is_some_and(|event| event.content().is_removed_message())
}

/// Map the SDK's send state to the FFI's.
fn ffi_send_state(
    send_state: Option<&matrix_sdk_ui::timeline::EventSendState>,
) -> Option<FfiSendState> {
    use matrix_sdk_ui::timeline::EventSendState;

    Some(match send_state? {
        EventSendState::NotSentYet { .. } => FfiSendState::Sending,
        EventSendState::SendingFailed { is_recoverable, .. } => {
            if *is_recoverable {
                FfiSendState::RecoverableError
            } else {
                FfiSendState::PermanentError
            }
        }
        EventSendState::Sent { .. } => FfiSendState::Sent,
    })
}

/// Why the event was not sent, when it was refused for good.
fn ffi_send_failure(
    send_state: Option<&matrix_sdk_ui::timeline::EventSendState>,
) -> Option<FfiSendFailure> {
    use matrix_sdk_ui::timeline::EventSendState;

    match send_state? {
        EventSendState::SendingFailed {
            error,
            is_recoverable: false,
        } => Some(crate::session::SendFailureReason::from_error(error).into()),
        _ => None,
    }
}

/// How much of a local echo's media is uploaded, between 0 and 1, while
/// the send queue says.
fn ffi_upload_progress(
    send_state: Option<&matrix_sdk_ui::timeline::EventSendState>,
) -> Option<f32> {
    use matrix_sdk_ui::timeline::EventSendState;

    let EventSendState::NotSentYet {
        progress: Some(progress),
    } = send_state?
    else {
        return None;
    };
    let total = progress.progress.total;
    if total == 0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a fraction for a progress bar, not an amount"
    )]
    let fraction = progress.progress.current as f32 / total as f32;
    Some(fraction.clamp(0.0, 1.0))
}

/// A declared width or height, when it fits and is not nothing.
fn ffi_dimension(value: ruma::UInt) -> Option<u32> {
    u32::try_from(u64::from(value))
        .ok()
        .filter(|value| *value > 0)
}

/// A declared duration in milliseconds.
fn ffi_millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The FFI view of an image or a sticker, from the info it declares.
///
/// `names` is the file name and the caption of an image message; a sticker
/// has neither and passes `None`.
fn ffi_image_kind(
    info: Option<&ruma::events::room::ImageInfo>,
    blurhash: Option<String>,
    names: Option<(String, Option<String>)>,
) -> FfiEventKind {
    let is_sticker = names.is_none();
    let (filename, caption) = names.map_or((None, None), |(filename, caption)| {
        (Some(filename), caption)
    });
    FfiEventKind::Media {
        kind: FfiMediaKind::Image,
        blurhash,
        width: info.and_then(|info| info.width).and_then(ffi_dimension),
        height: info.and_then(|info| info.height).and_then(ffi_dimension),
        size: info.and_then(|info| info.size).map(u64::from),
        duration_ms: None,
        mime_type: info.and_then(|info| info.mimetype.clone()),
        filename,
        caption,
        is_voice: false,
        is_sticker,
        waveform: Vec::new(),
    }
}

/// A caption worth showing: one that is not blank.
fn ffi_caption(caption: Option<&str>) -> Option<String> {
    caption
        .filter(|caption| !caption.trim().is_empty())
        .map(ToOwned::to_owned)
}

/// Build the FFI view of a message's kind and body.
fn ffi_message_kind(message: &matrix_sdk_ui::timeline::Message) -> (FfiEventKind, String) {
    use ruma::events::room::message::MessageType;

    let msgtype = message.msgtype();
    let kind = match msgtype {
        MessageType::Text(_)
        | MessageType::Notice(_)
        | MessageType::Emote(_)
        | MessageType::ServerNotice(_) => FfiEventKind::Text,
        MessageType::Location(location) => FfiEventKind::Location {
            geo_uri: location.geo_uri.clone(),
        },
        MessageType::Image(image) => ffi_image_kind(
            image.info.as_deref(),
            image.info.as_deref().and_then(|info| info.blurhash.clone()),
            Some((image.filename().to_owned(), ffi_caption(image.caption()))),
        ),
        MessageType::Video(video) => {
            let info = video.info.as_deref();
            FfiEventKind::Media {
                kind: FfiMediaKind::Video,
                blurhash: info.and_then(|info| info.blurhash.clone()),
                width: info.and_then(|info| info.width).and_then(ffi_dimension),
                height: info.and_then(|info| info.height).and_then(ffi_dimension),
                size: info.and_then(|info| info.size).map(u64::from),
                duration_ms: info.and_then(|info| info.duration).map(ffi_millis),
                mime_type: info.and_then(|info| info.mimetype.clone()),
                filename: Some(video.filename().to_owned()),
                caption: ffi_caption(video.caption()),
                is_voice: false,
                is_sticker: false,
                waveform: Vec::new(),
            }
        }
        MessageType::Audio(audio) => {
            let info = audio.info.as_deref();
            // The extensible block is where a voice message says how long
            // it is and what it looks like; `info` is where an ordinary
            // audio file says the first of those.
            let details = audio.audio.as_ref();
            FfiEventKind::Media {
                kind: FfiMediaKind::Audio,
                blurhash: None,
                width: None,
                height: None,
                size: info.and_then(|info| info.size).map(u64::from),
                duration_ms: info
                    .and_then(|info| info.duration)
                    .or_else(|| details.map(|details| details.duration))
                    .map(ffi_millis),
                mime_type: info.and_then(|info| info.mimetype.clone()),
                filename: Some(audio.filename().to_owned()),
                caption: ffi_caption(audio.caption()),
                is_voice: audio.voice.is_some(),
                is_sticker: false,
                waveform: details.map_or_else(Vec::new, |details| {
                    details
                        .waveform
                        .iter()
                        .map(|amplitude| {
                            let value = u16::try_from(u64::from(amplitude.get())).unwrap_or(1024);
                            f32::from(value.min(1024)) / 1024.0
                        })
                        .collect()
                }),
            }
        }
        MessageType::File(file) => {
            let info = file.info.as_deref();
            FfiEventKind::Media {
                kind: FfiMediaKind::File,
                blurhash: None,
                width: None,
                height: None,
                size: info.and_then(|info| info.size).map(u64::from),
                duration_ms: None,
                mime_type: info.and_then(|info| info.mimetype.clone()),
                filename: Some(file.filename().to_owned()),
                caption: ffi_caption(file.caption()),
                is_voice: false,
                is_sticker: false,
                waveform: Vec::new(),
            }
        }
        _ => FfiEventKind::Media {
            kind: FfiMediaKind::File,
            blurhash: None,
            width: None,
            height: None,
            size: None,
            duration_ms: None,
            mime_type: None,
            filename: None,
            caption: None,
            is_voice: false,
            is_sticker: false,
            waveform: Vec::new(),
        },
    };

    (kind, msgtype.body().to_owned())
}

/// The first link of the given message that a preview card belongs under,
/// by the application's rule: never in a room that is (or may be)
/// encrypted, since the homeserver would be told what the message is
/// about, and only while the setting is on.
fn ffi_preview_url(
    message: &matrix_sdk_ui::timeline::Message,
    session: &Session,
    room: &Room,
) -> Option<String> {
    use matrix_sdk::EncryptionState;
    use ruma::events::room::message::MessageType;

    // The SDK's tri-state is what is asked, rather than `is_encrypted()`:
    // that flag is `false` until an async check has answered. `Unknown` is
    // treated as encrypted here.
    if !matches!(
        room.matrix_room().encryption_state(),
        EncryptionState::NotEncrypted
    ) {
        return None;
    }

    if !session.settings().url_previews_enabled() {
        return None;
    }

    let (body, formatted) = match message.msgtype() {
        MessageType::Text(content) => (&content.body, content.formatted.as_ref()),
        MessageType::Notice(content) => (&content.body, content.formatted.as_ref()),
        MessageType::Emote(content) => (&content.body, content.formatted.as_ref()),
        _ => return None,
    };

    crate::matrix::previewable_url(body, formatted).map(|url| url.to_string())
}

/// The names a mention shows, looked up in the room the message was sent
/// in, the way the application's pills name themselves.
struct RoomMentionNames<'a> {
    /// The session the room belongs to.
    session: &'a Session,
    /// The room the message was sent in.
    room: &'a Room,
}

impl crate::matrix::rich_text::MentionResolver for RoomMentionNames<'_> {
    fn user_name(&self, user_id: &ruma::UserId) -> String {
        self.room.member_list().get(user_id).map_or_else(
            || user_id.localpart().to_owned(),
            |member| member.display_name_or_localpart(),
        )
    }

    fn room_name(&self, uri: &crate::matrix::MatrixRoomIdUri) -> String {
        let named = self
            .session
            .room_list()
            .get_by_identifier(&uri.id)
            .and_then(|room| match room.display_name() {
                RoomDisplayName::Named(name) | RoomDisplayName::EmptyWas(name) => Some(name),
                RoomDisplayName::Empty | RoomDisplayName::Unknown => None,
            });

        named.unwrap_or_else(|| uri.id.to_string())
    }
}

/// The document of the given message, for the FFI.
///
/// Empty for anything but a text message and the caption of a media message.
fn ffi_rich_blocks(
    message: &matrix_sdk_ui::timeline::Message,
    sender: &ruma::UserId,
    sender_display_name: Option<&str>,
    session: &Session,
    room: &Room,
) -> Vec<FfiRichBlock> {
    use ruma::events::room::{
        message::MessageType,
        power_levels::{NotificationPowerLevelType, PowerLevelAction},
    };

    use crate::matrix::ext_traits::AtMentionExt;

    let (body, formatted, is_emote) = match message.msgtype() {
        MessageType::Text(content) => (content.body.as_str(), content.formatted.as_ref(), false),
        MessageType::Notice(content) => (content.body.as_str(), content.formatted.as_ref(), false),
        MessageType::Emote(content) => (content.body.as_str(), content.formatted.as_ref(), true),
        MessageType::ServerNotice(content) => (content.body.as_str(), None, false),
        media => {
            // A media message is only words where it has a caption; its
            // body is the name of the file otherwise.
            let (caption, formatted) = match media {
                MessageType::Image(content) => (content.caption(), content.formatted_caption()),
                MessageType::Video(content) => (content.caption(), content.formatted_caption()),
                MessageType::Audio(content) => (content.caption(), content.formatted_caption()),
                MessageType::File(content) => (content.caption(), content.formatted_caption()),
                _ => (None, None),
            };
            match caption.filter(|caption| !caption.trim().is_empty()) {
                Some(caption) => (caption, formatted, false),
                None => return Vec::new(),
            }
        }
    };

    // The application detects `@room` where the message may carry one and
    // its sender may notify the room.
    let detect_at_room = message.can_contain_at_room()
        && room.permissions().user_is_allowed_to(
            sender,
            PowerLevelAction::TriggerNotification(NotificationPowerLevelType::Room),
        );

    // An emote opens with its sender's name.
    let sender_name = is_emote.then(|| sender_display_name.unwrap_or_else(|| sender.localpart()));

    let resolver = RoomMentionNames { session, room };
    crate::matrix::rich_text::message_blocks(
        formatted,
        body,
        &resolver,
        detect_at_room,
        sender_name,
    )
    .into_iter()
    .map(Into::into)
    .collect()
}

#[allow(
    clippy::too_many_lines,
    reason = "one match arm per kind of timeline item, and the record built from it"
)]
fn ffi_timeline_item(
    item: &matrix_sdk_ui::timeline::TimelineItem,
    session: &Session,
    room: &Room,
    own_user_id: Option<&ruma::UserId>,
    outcomes: &std::collections::HashMap<String, FfiCallOutcome>,
    polls: &crate::session::StablePolls,
) -> FfiTimelineItem {
    use matrix_sdk_ui::timeline::{
        MsgLikeKind, TimelineDetails, TimelineItemContent, TimelineItemKind, VirtualTimelineItem,
    };

    match item.kind() {
        TimelineItemKind::Event(event) => {
            let sender_display_name = match event.sender_profile() {
                TimelineDetails::Ready(profile) => profile.display_name.clone(),
                _ => None,
            };

            // A poll in either form: the SDK's aggregate of the unstable
            // one, or the stable one aggregated from the items.
            let poll = polls.poll_of(event, own_user_id);
            let poll_is_edited = poll.as_ref().is_some_and(|poll| poll.is_edited);

            let (kind, body) = match event.content() {
                TimelineItemContent::MsgLike(_) if poll.is_some() => {
                    let poll = poll.expect("the guard checked that there is a poll");
                    let question = poll.question.clone();
                    (FfiEventKind::Poll { poll: poll.into() }, question)
                }
                TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                    MsgLikeKind::Message(message) => ffi_message_kind(message),
                    MsgLikeKind::Sticker(sticker) => {
                        let content = sticker.content();
                        (
                            ffi_image_kind(
                                Some(&content.info),
                                content.info.blurhash.clone(),
                                None,
                            ),
                            content.body.clone(),
                        )
                    }
                    MsgLikeKind::Redacted => (
                        FfiEventKind::Redacted {
                            reason: event
                                .redaction_reason()
                                .and_then(crate::utils::redaction_reason_for_display),
                        },
                        String::new(),
                    ),
                    MsgLikeKind::UnableToDecrypt(encrypted_message) => (
                        FfiEventKind::UnableToDecrypt {
                            cause: encrypted_message.into(),
                        },
                        String::new(),
                    ),
                    _ => (FfiEventKind::Unsupported, String::new()),
                },
                TimelineItemContent::MembershipChange(membership) => (
                    FfiEventKind::Membership {
                        user: membership.user_id().to_string(),
                        user_display_name: ffi_member_name(
                            room,
                            membership.user_id(),
                            membership.display_name(),
                        ),
                        change: membership.change().into(),
                    },
                    String::new(),
                ),
                TimelineItemContent::ProfileChange(profile) => (
                    FfiEventKind::ProfileChange {
                        user: profile.user_id().to_string(),
                        user_display_name: ffi_member_name(room, profile.user_id(), None),
                    },
                    String::new(),
                ),
                // The invite is the event that says a call happened;
                // the rest of the module is signalling and would be a
                // dozen rows for one call. What became of it is what
                // this session watched happen.
                TimelineItemContent::CallInvite => {
                    let raw = event
                        .original_json()
                        .and_then(|raw| raw.deserialize_as::<serde_json::Value>().ok());
                    let content = raw.as_ref().and_then(|value| value.get("content"));
                    let call_id = content
                        .and_then(|content| content.get("call_id"))
                        .and_then(|id| id.as_str());
                    let sdp = content
                        .and_then(|content| content.pointer("/offer/sdp"))
                        .and_then(|sdp| sdp.as_str())
                        .unwrap_or_default();

                    (
                        FfiEventKind::Call {
                            has_video: crate::session::sdp_has_video(sdp),
                            outcome: call_id.and_then(|id| outcomes.get(id).copied()),
                        },
                        String::new(),
                    )
                }
                TimelineItemContent::OtherState(state) => (
                    FfiEventKind::OtherState {
                        change: ffi_state_change(state.content()),
                    },
                    String::new(),
                ),
                _ => (FfiEventKind::Unsupported, String::new()),
            };

            let rich = match event.content() {
                TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                    MsgLikeKind::Message(message) => ffi_rich_blocks(
                        message,
                        event.sender(),
                        sender_display_name.as_deref(),
                        session,
                        room,
                    ),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };

            let preview_url = match event.content() {
                TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                    MsgLikeKind::Message(message) => ffi_preview_url(message, session, room),
                    _ => None,
                },
                _ => None,
            };

            let thread_replies = ffi_thread_replies(event, room);

            let reactions = ffi_reactions(event, own_user_id);

            let is_edited = {
                use crate::matrix::ext_traits::TimelineItemContentExt;
                event.content().is_edited() || poll_is_edited
            };

            let in_reply_to = ffi_in_reply_to(event.content(), room);

            FfiTimelineItem::Event {
                unique_id: item.unique_id().0.clone(),
                event_id: event.event_id().map(ToString::to_string),
                thread_replies,
                reactions,
                in_reply_to,
                is_edited,
                receipts: event
                    .read_receipts()
                    .keys()
                    .map(ToString::to_string)
                    .collect(),
                sender: event.sender().to_string(),
                sender_display_name,
                timestamp: event.timestamp().get().into(),
                is_own: event.is_own(),
                kind,
                body,
                rich,
                shield: ffi_shield(event.get_shield(false)),
                is_pinned: event
                    .event_id()
                    .is_some_and(|event_id| room.is_pinned(event_id)),
                preview_url,
                send_state: ffi_send_state(event.send_state()),
                send_failure: ffi_send_failure(event.send_state()),
                upload_progress: ffi_upload_progress(event.send_state()),
            }
        }
        TimelineItemKind::Virtual(virtual_item) => match virtual_item {
            VirtualTimelineItem::DateDivider(timestamp) => FfiTimelineItem::DateDivider {
                timestamp: timestamp.get().into(),
            },
            VirtualTimelineItem::ReadMarker => FfiTimelineItem::ReadMarker,
            VirtualTimelineItem::TimelineStart => FfiTimelineItem::TimelineStart,
        },
    }
}

// ---------------------------------------------------------------------------
// The Android room's second round: what the action sheet may offer, a
// removal with a reason, a caption on an attachment, a waveform on a voice
// message, and a reaction inside a thread. One block, so that it merges as
// one.
// ---------------------------------------------------------------------------

/// What our own member may do to the messages of a room, for the action
/// sheet to offer only what will work.
#[derive(uniffi::Record)]
pub struct FfiMessagePermissions {
    /// Whether we can remove a message of our own.
    pub can_redact_own: bool,
    /// Whether we can remove somebody else's message.
    pub can_redact_other: bool,
    /// Whether we can pin and unpin messages.
    pub can_pin: bool,
}

#[uniffi::export]
impl CoreApp {
    /// What our own member may do to the messages of the given room.
    pub async fn message_permissions(
        &self,
        room_id: String,
    ) -> Result<FfiMessagePermissions, CoreError> {
        let room = self.room(&room_id)?;

        RUNTIME
            .spawn(async move {
                let permissions = room.permissions();
                permissions.ensure_loaded().await;
                let state = permissions.state();
                FfiMessagePermissions {
                    can_redact_own: state.can_redact_own,
                    can_redact_other: state.can_redact_other,
                    can_pin: state.can_pin_events,
                }
            })
            .await
            .map_err(|_aborted| CoreError::Failed {
                msg: "Could not read the room's permissions".to_owned(),
            })
    }

    /// Redact the given event in the given room, saying why. A blank
    /// reason is no reason.
    pub async fn redact_event_because(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;
        let reason = reason
            .map(|reason| reason.trim().to_owned())
            .filter(|reason| !reason.is_empty());

        room.redact(&[event_id], reason)
            .await
            .map_err(|_failed| CoreError::Failed {
                msg: "Could not remove the message".to_owned(),
            })
    }

    /// Send a file as an attachment with a caption, as `send_attachment()`
    /// sends one without. A blank caption is no caption.
    ///
    /// The send queue is also asked to report how far the upload has got,
    /// which is what fills `upload_progress` on the local echo.
    pub async fn send_attachment_captioned(
        &self,
        room_id: String,
        file_path: String,
        mime_type: String,
        info: Option<FfiMediaInfo>,
        caption: Option<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let session = self.session()?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let measure = info.map(FfiMediaInfo::into_measure).unwrap_or_default();

        RUNTIME
            .spawn(async move {
                session.client().send_queue().enable_upload_progress(true);
                room.live_timeline()
                    .send_attachment_captioned(file_path.into(), mime, measure, caption)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the attachment"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Replace the file of a message this account sent with another one:
    /// an edit that carries a new attachment. The caption is the whole
    /// new text, so one that is to stay is handed back in. The old file
    /// stays on the homeserver and in the message's edit history.
    pub async fn replace_attachment(
        &self,
        room_id: String,
        event_id: String,
        file_path: String,
        mime_type: String,
        info: Option<FfiMediaInfo>,
        caption: Option<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let session = self.session()?;
        let event_id = parse_event_id(&event_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let measure = info.map(FfiMediaInfo::into_measure).unwrap_or_default();

        RUNTIME
            .spawn(async move {
                session.client().send_queue().enable_upload_progress(true);
                room.live_timeline()
                    .replace_attachment(event_id, file_path.into(), mime, measure, caption)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not replace the file"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Send a recorded voice message with the waveform the embedder
    /// measured while recording: samples between 0 and 1, as the
    /// application's `load_audio_info` produces them.
    pub async fn send_voice_message_with_waveform(
        &self,
        room_id: String,
        file_path: String,
        mime_type: String,
        duration_ms: u64,
        waveform: Vec<f32>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let waveform = clamped_waveform(waveform);

        RUNTIME
            .spawn(async move {
                room.live_timeline()
                    .send_voice(
                        file_path.into(),
                        mime,
                        duration_ms,
                        VOICE_MESSAGE_FILENAME.to_owned(),
                        Some(waveform),
                    )
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the voice message"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Send a file as an attachment into the thread rooted at the given
    /// event, as `send_attachment_captioned()` sends one to the room: the
    /// same measure, the same caption, the same upload progress on the
    /// local echo — which is the thread timeline's.
    pub async fn send_thread_attachment(
        &self,
        room_id: String,
        root_event_id: String,
        file_path: String,
        mime_type: String,
        info: Option<FfiMediaInfo>,
        caption: Option<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let session = self.session()?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let measure = info.map(FfiMediaInfo::into_measure).unwrap_or_default();

        RUNTIME
            .spawn(async move {
                session.client().send_queue().enable_upload_progress(true);
                timeline
                    .send_attachment_captioned(file_path.into(), mime, measure, caption)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the attachment"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Send a recorded voice message into the thread rooted at the given
    /// event, as `send_voice_message_with_waveform()` sends one to the
    /// room.
    pub async fn send_thread_voice_message(
        &self,
        room_id: String,
        root_event_id: String,
        file_path: String,
        mime_type: String,
        duration_ms: u64,
        waveform: Vec<f32>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let mime = mime_type
            .parse::<mime::Mime>()
            .unwrap_or(mime::APPLICATION_OCTET_STREAM);

        RUNTIME
            .spawn(async move {
                timeline
                    .send_voice(
                        file_path.into(),
                        mime,
                        duration_ms,
                        VOICE_MESSAGE_FILENAME.to_owned(),
                        Some(clamped_waveform(waveform)),
                    )
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the voice message"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Send a sticker from a pack into the thread rooted at the given
    /// event, as `send_sticker()` sends one to the room.
    pub async fn send_thread_sticker(
        &self,
        room_id: String,
        root_event_id: String,
        sticker: FfiSticker,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let content = sticker_content(sticker);

        RUNTIME
            .spawn(async move { timeline.send_sticker(content).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| timeline_failure(error, "Could not send the sticker"))
    }

    /// Download the given GIF and send it into the thread rooted at the
    /// given event, as `send_gif()` sends one to the room.
    pub async fn send_thread_gif(
        &self,
        room_id: String,
        root_event_id: String,
        gif: FfiGif,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let selection = gif_selection(gif);
        let is_encrypted = room.is_encrypted();

        RUNTIME
            .spawn(async move { timeline.send_gif(selection, is_encrypted).await })
            .await
            .expect("task was not aborted")
            .map_err(|send_error| CoreError::Failed {
                msg: crate::UserFacingError::to_user_facing(&send_error),
            })
    }

    /// Send the user's location into the thread rooted at the given
    /// event, as `send_location()` sends it to the room.
    pub async fn send_thread_location(
        &self,
        room_id: String,
        root_event_id: String,
        geo_uri: String,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let body = location_body(&geo_uri);

        RUNTIME
            .spawn(async move {
                timeline
                    .send_location(geo_uri, body)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not send the location"))
            })
            .await
            .expect("task was not aborted")
    }

    /// Toggle the given reaction on an event of the open thread.
    ///
    /// The SDK reacts through a timeline that holds the event, and a reply
    /// in a thread is hidden from the room's own timeline, so the reaction
    /// goes through the thread's — the one the thread listener follows.
    pub async fn toggle_thread_reaction(
        &self,
        room_id: String,
        root_event_id: String,
        event_id: String,
        key: String,
    ) -> Result<(), CoreError> {
        let event_id = parse_event_id(&event_id)?;
        let timeline = self
            .open_thread_timeline(&room_id, &root_event_id)
            .ok_or_else(|| CoreError::Failed {
                msg: "The thread is not open".to_owned(),
            })?;

        RUNTIME
            .spawn(async move {
                timeline
                    .toggle_reaction(event_id, &key)
                    .await
                    .map_err(|error| timeline_failure(error, "Could not toggle the reaction"))
            })
            .await
            .expect("task was not aborted")
    }
}

/// Polls: sending one, voting in one and ending one. `doc/polls.md`.
#[uniffi::export]
impl CoreApp {
    /// Send a poll to the given room: the question, between two and twenty
    /// answers, whether the votes show while it runs, and how many answers
    /// one user may choose.
    ///
    /// Blank answers are dropped and the number of selections is brought
    /// within the number of answers; a poll with no question or fewer than
    /// two answers left is refused with a sentence saying so.
    pub async fn create_poll(
        &self,
        room_id: String,
        question: String,
        answers: Vec<String>,
        is_disclosed: bool,
        max_selections: u64,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let poll = new_poll(question, answers, is_disclosed, max_selections);

        RUNTIME
            .spawn(async move { poll_result(room.live_timeline().send_poll(poll).await) })
            .await
            .expect("task was not aborted")
    }

    /// Send a poll into the thread rooted at the given event, as
    /// `create_poll()` sends one to the room.
    pub async fn create_thread_poll(
        &self,
        room_id: String,
        root_event_id: String,
        question: String,
        answers: Vec<String>,
        is_disclosed: bool,
        max_selections: u64,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let timeline = self.thread_send_timeline(&room, &room_id, &root_event_id)?;
        let poll = new_poll(question, answers, is_disclosed, max_selections);

        RUNTIME
            .spawn(async move { poll_result(timeline.send_poll(poll).await) })
            .await
            .expect("task was not aborted")
    }

    /// Set our own user's vote in the given poll: the IDs of the answers
    /// chosen, all of them — a vote replaces the one before it — and none
    /// to take the vote back.
    ///
    /// Refused when the poll has ended, when an ID is not one of the
    /// poll's answers and when there are more than the poll takes. The poll
    /// is looked up in whichever open timeline holds it: the room's, the
    /// open thread's, the pinned list's or the one focused on an event.
    pub async fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        selections: Vec<String>,
    ) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;
        let shown = self.shown_timelines(&room_id);

        RUNTIME
            .spawn(async move {
                poll_result(
                    timeline_holding(&room, shown, &event_id)
                        .await
                        .vote_poll(event_id, selections)
                        .await,
                )
            })
            .await
            .expect("task was not aborted")
    }

    /// Who voted for each answer of the given poll, in the order of the
    /// answers.
    ///
    /// Asked for when somebody opens the list rather than carried in
    /// `FfiPoll`: a timeline item is handed over whole each time anything
    /// about it changes, and a poll in a large room would carry a user ID
    /// a vote across the boundary on every one of those. The lists are
    /// empty exactly when the counts are withheld — an undisclosed poll
    /// that has not ended — and there are none when the event is not a
    /// poll that an open timeline holds.
    pub async fn poll_voters(
        &self,
        room_id: String,
        event_id: String,
    ) -> Result<Vec<FfiPollAnswerVoters>, CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;
        let shown = self.shown_timelines(&room_id);

        Ok(RUNTIME
            .spawn(async move {
                let timeline = timeline_holding(&room, shown, &event_id).await;
                let Some((poll, _sender)) = timeline.poll(&event_id).await else {
                    return Vec::new();
                };

                poll.answers
                    .into_iter()
                    .map(|answer| FfiPollAnswerVoters {
                        answer_id: answer.id,
                        user_ids: answer.voters.into_iter().map(Into::into).collect(),
                    })
                    .collect()
            })
            .await
            .expect("task was not aborted"))
    }

    /// End the given poll.
    ///
    /// Refused unless the poll is our own or the room lets us remove other
    /// people's messages, which is who the specification lets end one —
    /// `FfiMessagePermissions::can_redact_other` is the same test, for the
    /// action to be offered only where it will work.
    pub async fn end_poll(&self, room_id: String, event_id: String) -> Result<(), CoreError> {
        let room = self.room(&room_id)?;
        let event_id = parse_event_id(&event_id)?;
        let shown = self.shown_timelines(&room_id);

        RUNTIME
            .spawn(async move {
                poll_result(
                    timeline_holding(&room, shown, &event_id)
                        .await
                        .end_poll(event_id)
                        .await,
                )
            })
            .await
            .expect("task was not aborted")
    }
}

/// The poll the FFI's four arguments describe.
fn new_poll(
    question: String,
    answers: Vec<String>,
    is_disclosed: bool,
    max_selections: u64,
) -> crate::session::NewPoll {
    crate::session::NewPoll {
        question,
        answers,
        kind: if is_disclosed {
            crate::session::PollKind::Disclosed
        } else {
            crate::session::PollKind::Undisclosed
        },
        max_selections,
    }
}

/// The FFI's rendering of a poll call's result: the core's own sentence,
/// which names what was wrong with the poll or the vote.
fn poll_result(result: Result<(), crate::session::PollError>) -> Result<(), CoreError> {
    result.map_err(CoreError::from)
}

/// A timeline focused on an event: where a search result, a pinned
/// message, a reply's quote or a permalink goes when the room's own
/// timeline has not loaded the message.
#[uniffi::export]
impl CoreApp {
    /// Open a timeline of the given room centered on the given event, and
    /// give it to the given listener, now and on every change. Replaces
    /// any previous focused timeline.
    ///
    /// The call returns once the timeline is built — the event and the
    /// messages around it fetched — or says why it could not be: the event
    /// is not in the room, is not visible to us, or the homeserver could
    /// not be reached. Canceling the call stops the build.
    ///
    /// Such a timeline can be paginated both ways, with
    /// `paginate_focused_backwards()` and `paginate_focused_forwards()`,
    /// but it never receives new events from sync: it is a window into the
    /// history, and `clear_focused_listener()` is the way back to the
    /// room's own timeline, which went on being fed meanwhile. When the
    /// event is a reply inside a thread, the timeline holds that thread
    /// and nothing else, as the SDK's automatic thread mode builds it.
    ///
    /// Items of this timeline are the same `FfiTimelineItem`s, and their
    /// unique IDs are understood by everything that takes one — the media
    /// fetches, `discard_local_echo()` — for as long as the timeline is
    /// open.
    pub async fn open_focused_timeline(
        &self,
        room_id: String,
        event_id: String,
        listener: Arc<dyn TimelineListener>,
    ) -> Result<(), CoreError> {
        self.clear_focused_listener();

        let session = self.session()?;
        let room = self.room(&room_id)?;
        let target = parse_event_id(&event_id)?;
        let timeline = room.focused_timeline(target);

        // Built before it is announced: the build is what fetches the
        // event, and a timeline that could not be built has nothing to
        // show and would leave the foreign side waiting on a listener that
        // never calls.
        let build = AbortOnDrop(RUNTIME.spawn({
            let timeline = timeline.clone();
            async move { timeline.matrix_timeline().await.is_some() }
        }));
        if !build.join().await.unwrap_or(false) {
            return Err(CoreError::Failed {
                msg: "Could not load that message".to_owned(),
            });
        }

        *self.open_focus.lock().expect("mutex is not poisoned") = Some(OpenFocus {
            room_id,
            event_id,
            timeline: timeline.clone(),
        });

        let handle = RUNTIME
            .spawn(push_timeline_items(timeline, session, room, listener))
            .abort_handle();
        if let Some(previous) = self
            .focus_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .replace(handle)
        {
            previous.abort();
        }

        Ok(())
    }

    /// Stop feeding the focused-timeline listener and let go of the
    /// timeline.
    pub fn clear_focused_listener(&self) {
        self.open_focus
            .lock()
            .expect("mutex is not poisoned")
            .take();

        if let Some(handle) = self
            .focus_listener_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }
    }

    /// Load one batch of older events into the timeline given to
    /// `open_focused_timeline()`. `Failed` when that timeline is not the
    /// open one.
    pub async fn paginate_focused_backwards(
        &self,
        room_id: String,
        event_id: String,
    ) -> FfiPagination {
        let Some(timeline) = self.open_focus_timeline(&room_id, &event_id) else {
            return FfiPagination::Failed;
        };

        paginate_one_batch(timeline).await
    }

    /// Load one batch of newer events into the timeline given to
    /// `open_focused_timeline()`.
    ///
    /// `ReachedStart` here means the other end: the newest event of the
    /// room is loaded and there is nothing after it — though the timeline
    /// still will not follow the room from there. `Failed` when that
    /// timeline is not the open one.
    pub async fn paginate_focused_forwards(
        &self,
        room_id: String,
        event_id: String,
    ) -> FfiPagination {
        let Some(timeline) = self.open_focus_timeline(&room_id, &event_id) else {
            return FfiPagination::Failed;
        };

        paginate_one_batch_forwards(timeline).await
    }
}

// ---------------------------------------------------------------------------
// Updates
//
// `crate::updates` does the work; these are the shapes it crosses the FFI in.
// Installing is the Kotlin side's job — Android will only take an APK from
// its own package installer, and it is the system, not this code, that checks
// the new package is signed by the same key as the installed one.
//
// `check_for_update()` and `download_update()` run their whole body inside
// `RUNTIME.spawn`, like every other async function in this facade: a UniFFI
// future is polled from the foreign side (a Kotlin coroutine thread), which
// never enters a tokio runtime of its own, and `crate::updates::check`/
// `download` call `reqwest`, whose connector needs a reactor to be current on
// the polling thread or it panics.
// ---------------------------------------------------------------------------

/// One downloadable artifact, over the FFI.
#[derive(uniffi::Record)]
pub struct FfiUpdateAsset {
    /// Where to fetch it.
    pub url: String,
    /// Its SHA-256 digest, as lowercase hex.
    pub sha256: String,
    /// Its size in bytes.
    pub size: u64,
}

impl From<&crate::updates::Asset> for FfiUpdateAsset {
    fn from(asset: &crate::updates::Asset) -> Self {
        Self {
            url: asset.url.clone(),
            sha256: asset.sha256.clone(),
            size: asset.size,
        }
    }
}

/// A release the feed advertises, over the FFI.
#[derive(uniffi::Record)]
pub struct FfiRelease {
    /// Its version, in the semver spelling.
    pub version: String,
    /// Its commit count, which orders two builds of one version.
    pub build: u64,
    /// When it was published, RFC 3339.
    pub published: String,
    /// Where a person can read what changed.
    pub notes_url: String,
    /// The artifact for this build, when the release carries one.
    pub asset: Option<FfiUpdateAsset>,
}

/// What a completed check found, over the FFI.
#[derive(uniffi::Record)]
pub struct FfiUpdateCheck {
    /// The version that is running.
    pub current_version: String,
    /// The build number that is running.
    pub current_build: u64,
    /// The release to move to, when there is one.
    pub available: Option<FfiRelease>,
}

/// The update settings, over the FFI.
#[derive(uniffi::Record)]
pub struct FfiUpdateSettings {
    /// Whether to check without being asked.
    pub check_automatically: bool,
    /// The channel being followed, resolved to the profile's default when the
    /// user has not chosen one.
    pub channel: String,
    /// Every channel this build may be pointed at, in the order to offer
    /// them.
    pub available_channels: Vec<String>,
    /// The version the user asked not to be told about again.
    pub skipped_version: Option<String>,
    /// Whether an automatic check is due now.
    pub check_due: bool,
}

/// Told how far a download has got.
#[uniffi::export(with_foreign)]
pub trait UpdateProgressListener: Send + Sync {
    /// How many bytes have arrived out of how many are expected.
    fn progress(&self, downloaded: u64, total: u64);
}

/// Adapts the FFI listener to what `crate::updates` calls.
struct FfiDownloadProgress {
    /// The foreign object to report to.
    listener: Arc<dyn UpdateProgressListener>,
}

impl crate::updates::DownloadProgress for FfiDownloadProgress {
    fn progress(&self, downloaded: u64, total: u64) {
        self.listener.progress(downloaded, total);
    }
}

/// Give an open file the date of a message sent at `timestamp_ms`,
/// milliseconds since the Unix epoch, as its modification time. Returns
/// whether it took.
///
/// This is here because Android has no way to do it: a saved file is only
/// ever at hand as a content URI, the Storage Access Framework has no
/// "set the date" at all, and the platform's `Os` does not expose
/// `futimens`. A descriptor opened from the URI is a real one, so the core
/// sets the time on that. The descriptor stays the caller's and stays open.
/// A time of zero or in the future is not used; see
/// [`crate::media_save::file_time_for`].
#[uniffi::export]
#[must_use]
pub fn set_saved_file_time(fd: i32, timestamp_ms: u64) -> bool {
    #[cfg(unix)]
    {
        crate::media_save::set_file_time_of_fd(fd, timestamp_ms)
    }
    #[cfg(not(unix))]
    {
        let _ = (fd, timestamp_ms);
        false
    }
}

/// The version of the core, which is the version of the application.
#[uniffi::export]
#[must_use]
pub fn app_version() -> String {
    crate::updates::current_version().to_owned()
}

/// The build number of this application, the same number the updater orders
/// two builds of one version by.
#[uniffi::export]
#[must_use]
pub fn app_build_number() -> u64 {
    crate::config::build_number()
}

/// The update settings as they stand.
#[uniffi::export]
#[must_use]
pub fn update_settings() -> FfiUpdateSettings {
    let settings = crate::updates::UpdateSettings::load();

    FfiUpdateSettings {
        check_automatically: settings.check_automatically,
        channel: settings.effective_channel().to_string(),
        available_channels: crate::updates::Channel::available_for_profile()
            .iter()
            .map(ToString::to_string)
            .collect(),
        skipped_version: settings.skipped_version.clone(),
        check_due: settings.is_check_due(crate::updates::now()),
    }
}

/// Turn automatic checks on or off.
#[uniffi::export]
pub fn set_update_check_automatically(enabled: bool) {
    let mut settings = crate::updates::UpdateSettings::load();
    settings.check_automatically = enabled;
    settings.save();
}

/// Follow the named channel, or the profile's default when the name is not
/// one this build offers.
#[uniffi::export]
pub fn set_update_channel(channel: &str) {
    let Ok(channel) = channel.parse::<crate::updates::Channel>() else {
        return;
    };

    let mut settings = crate::updates::UpdateSettings::load();
    settings.channel = Some(channel);
    // A channel the user just chose is one they want an answer about now.
    settings.last_check = None;
    settings.skipped_version = None;
    settings.save();
}

/// Stop offering the given version.
#[uniffi::export]
pub fn set_update_skipped_version(version: Option<String>) {
    let mut settings = crate::updates::UpdateSettings::load();
    settings.skipped_version = version;
    settings.save();
}

/// Point the feed somewhere other than the default for the rest of this
/// process's life, or clear the override with `None`.
///
/// For testing the updater on Android without publishing a release. A
/// release APK is `arm64` code that an `x86_64` emulator runs under
/// translation, and `Os.setenv` in `CommuneApplication` writes to the
/// environment of whichever libc that translation layer gives it — not
/// necessarily the one `reqwest` reads its environment through when the
/// override was tried first. Doing this entirely in-process, behind a lock
/// this crate owns, sidesteps the environment altogether. Trailing slashes
/// are trimmed, matching how the `COMMUNE_UPDATE_FEED` environment variable
/// is handled on the desktop platforms.
#[uniffi::export]
pub fn set_update_feed(base: Option<String>) {
    crate::updates::set_feed_override(base);
}

/// Ask the feed what the current release is, and record that we asked.
///
/// Uses whichever channel the settings resolve to, so that the Kotlin side
/// never has to know what the profile's default is.
#[uniffi::export]
pub async fn check_for_update() -> Result<FfiUpdateCheck, CoreError> {
    RUNTIME
        .spawn(async move {
            let channel = crate::updates::UpdateSettings::load().effective_channel();
            let result = crate::updates::check(channel).await;

            // Recorded whatever the answer was: a failed check that did not
            // count would be retried on every launch.
            let mut settings = crate::updates::UpdateSettings::load();
            settings.last_check = Some(crate::updates::now());
            settings.save();

            let check = result.map_err(|error| CoreError::Failed {
                msg: crate::UserFacingError::to_user_facing(&error),
            })?;

            Ok(FfiUpdateCheck {
                current_version: check.current_version,
                current_build: check.current_build,
                available: check.available.map(|release| FfiRelease {
                    asset: release.asset_for_current_platform().map(Into::into),
                    version: release.version,
                    build: release.build,
                    published: release.published,
                    notes_url: release.notes_url,
                }),
            })
        })
        .await
        .expect("task was not aborted")
}

/// Fetch the given artifact into the given directory, checking its digest.
///
/// Returns the path it was saved at, which is what the caller hands to the
/// system package installer.
#[uniffi::export]
pub async fn download_update(
    asset: FfiUpdateAsset,
    dest_dir: String,
    listener: Option<Arc<dyn UpdateProgressListener>>,
) -> Result<String, CoreError> {
    RUNTIME
        .spawn(async move {
            let asset = crate::updates::Asset {
                url: asset.url,
                sha256: asset.sha256,
                size: asset.size,
            };
            let progress = listener.map(|listener| {
                Arc::new(FfiDownloadProgress { listener })
                    as Arc<dyn crate::updates::DownloadProgress>
            });

            let path = crate::updates::download(&asset, std::path::Path::new(&dest_dir), progress)
                .await
                .map_err(|error| CoreError::Failed {
                    msg: crate::UserFacingError::to_user_facing(&error),
                })?;

            Ok(path.to_string_lossy().into_owned())
        })
        .await
        .expect("task was not aborted")
}

#[cfg(test)]
mod update_tests {
    use super::*;

    /// `UniFFI` polls an exported future from the foreign side — a Kotlin
    /// coroutine thread — which never enters a tokio runtime of its own.
    /// Before the fix, `check_for_update()`'s body called
    /// `crate::updates::check(..).await` directly, and `reqwest`'s connector
    /// panicked with "there is no reactor running, must be called from the
    /// context of a Tokio 1.x runtime" the moment it was polled from such a
    /// thread; the panic crossed a `nounwind` FFI boundary and aborted the
    /// process rather than returning an error. This test drives the exported
    /// function exactly that way: a plain `#[test]` (no `#[tokio::test]`, no
    /// ambient runtime) driving the future with `futures_executor::block_on`.
    ///
    /// Sets `COMMUNE_UPDATE_FEED` for the whole process. Takes
    /// `crate::updates::FEED_ENV_TEST_LOCK` because
    /// `updates::tests::feed_base_prefers_the_override_then_the_env_var_then_the_default`
    /// also sets it — without the lock, `cargo test`'s default
    /// multi-threaded runner could interleave the two.
    #[test]
    fn check_for_update_runs_without_an_ambient_runtime() {
        let _guard = crate::updates::FEED_ENV_TEST_LOCK
            .lock()
            .expect("feed env test lock poisoned");

        crate::config::init_test_config();

        // No override should be live going into this test, so `feed_base()`
        // falls through to the environment variable set just below.
        crate::updates::set_feed_override(None);

        // A closed local port: the connection is refused immediately, so the
        // test does not depend on the network and fails fast either way.
        // Safety: guarded by `FEED_ENV_TEST_LOCK` above.
        unsafe {
            std::env::set_var("COMMUNE_UPDATE_FEED", "http://127.0.0.1:9");
        }

        let result = futures_executor::block_on(check_for_update());

        // `FfiUpdateCheck` (the `Ok` side) has no `Debug` impl, so the match
        // does not try to format it.
        match result {
            Ok(_) => panic!("expected the check to fail against a closed port"),
            Err(CoreError::Failed { msg }) => {
                assert_eq!(msg, "Could not reach the update server.");
            }
        }
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    /// A member's whole user ID typed by hand is a mention of them, as
    /// their name picked from the completion is.
    #[test]
    fn a_user_id_typed_by_hand_is_a_mention() {
        use ruma::events::room::message::MessageType;

        let mentions = vec![FfiMention {
            user_id: "@bob:example.org".to_owned(),
            display_name: "Bob Fischer".to_owned(),
        }];

        let content = crate::session::compose_message(
            &composer_chunks("ask @bob:example.org about it", &mentions, &[], false),
            MARKDOWN_ENABLED,
        )
        .expect("the message is not empty");

        let user_id = ruma::UserId::parse("@bob:example.org").expect("the ID is valid");
        let sent = content.mentions.as_ref().expect("mentions are always sent");
        assert!(sent.user_ids.contains(&user_id));

        let MessageType::Text(text) = &content.msgtype else {
            panic!("a text message");
        };
        assert_eq!(text.body, "ask Bob Fischer about it");

        // Not in the middle of something else, an email address say.
        let content = crate::session::compose_message(
            &composer_chunks("mail x@bob:example.org", &mentions, &[], false),
            MARKDOWN_ENABLED,
        )
        .expect("the message is not empty");
        assert!(
            content
                .mentions
                .as_ref()
                .is_none_or(|sent| sent.user_ids.is_empty())
        );
    }

    /// The content `edit_message()` composes from an editor that still
    /// holds a mention: the mention keeps its place in `m.mentions` and its
    /// link in the formatted body. Before the fix the edit was composed
    /// with no mentions at all, so `@Bob Fischer` went out as plain text.
    #[test]
    fn an_edit_that_keeps_a_mention_keeps_its_link_and_its_mentions_entry() {
        use ruma::events::room::message::MessageType;

        let mentions = vec![FfiMention {
            user_id: "@bob:example.org".to_owned(),
            display_name: "Bob Fischer".to_owned(),
        }];

        let content = crate::session::compose_message(
            &composer_chunks("ping @Bob Fischer again", &mentions, &[], false),
            MARKDOWN_ENABLED,
        )
        .expect("the message is not empty");

        let user_id = ruma::UserId::parse("@bob:example.org").expect("the ID is valid");
        let sent = content.mentions.as_ref().expect("mentions are always sent");
        assert!(sent.user_ids.contains(&user_id));

        let MessageType::Text(text) = &content.msgtype else {
            panic!("the edit is a text message");
        };
        assert_eq!(text.body, "ping Bob Fischer again");
        let formatted = text.formatted.as_ref().expect("a mention is formatted");
        assert!(
            formatted
                .body
                .contains(r#"<a href="https://matrix.to/#/@bob:example.org">Bob Fischer</a>"#),
            "{}",
            formatted.body
        );

        // And one that drops it drops both.
        let content = crate::session::compose_message(
            &composer_chunks("ping again", &mentions, &[], false),
            MARKDOWN_ENABLED,
        )
        .expect("the message is not empty");
        assert!(
            content
                .mentions
                .as_ref()
                .is_some_and(|sent| sent.user_ids.is_empty())
        );
    }

    /// A name is a mention only where it stands as a whole word: not as
    /// the start of a longer name, and not inside an address.
    #[test]
    fn a_mention_is_a_whole_name_and_not_part_of_a_word_or_an_address() {
        use crate::session::ComposerChunk;

        let al = || FfiMention {
            user_id: "@al:example.org".to_owned(),
            display_name: "Al".to_owned(),
        };
        let mentions_in = |body: &str, mentions: &[FfiMention]| -> Vec<String> {
            composer_chunks(body, mentions, &[], false)
                .into_iter()
                .filter_map(|chunk| match chunk {
                    ComposerChunk::Mention { uri, .. } => Some(uri),
                    _ => None,
                })
                .collect()
        };
        let al_only = &[al()];

        for body in [
            "@Alex is here",
            "mail bob@Al.example",
            "mail bob@Al",
            "bob.smith+tag@Al",
            "a_@Al",
            "@Al2",
            "@Alé",
        ] {
            assert!(mentions_in(body, al_only).is_empty(), "{body}");
        }

        for body in [
            "@Al",
            "hi @Al",
            "hi @Al, you there?",
            "(@Al)",
            "@Al.",
            "@Al's turn",
            "line\n@Al\nline",
            "é @Al",
        ] {
            assert_eq!(mentions_in(body, al_only).len(), 1, "{body}");
        }

        // Each occurrence is judged by itself.
        assert_eq!(mentions_in("@Alex and @Al", al_only).len(), 1);

        // Two members under one name: the first is the one mentioned, once.
        let other_al = FfiMention {
            user_id: "@al2:example.org".to_owned(),
            display_name: "Al".to_owned(),
        };
        let both = [al(), other_al];
        let found = mentions_in("hi @Al", &both);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("@al:example.org"), "{}", found[0]);
        assert!(mentions_in("hi @Alex", &both).is_empty());

        // A longer name that starts with a shorter one still wins.
        let alex = FfiMention {
            user_id: "@alex:example.org".to_owned(),
            display_name: "Alex".to_owned(),
        };
        let found = mentions_in("hi @Alex", &[al(), alex]);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("@alex:example.org"), "{}", found[0]);

        // A member with no name is not found at every `@`.
        let nameless = FfiMention {
            user_id: "@none:example.org".to_owned(),
            display_name: String::new(),
        };
        assert!(mentions_in("mail @ noon", &[nameless]).is_empty());
    }
}
