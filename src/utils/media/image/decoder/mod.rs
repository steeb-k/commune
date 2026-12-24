//! The image decoder backend.
//!
//! Image decoding is the one part of the media stack that is not portable.
//! Linux decodes with [glycin], which runs format-specific loaders in a
//! sandboxed subprocess; glycin is a set of C libraries plus D-Bus and Flatpak
//! machinery that only exists there. Everywhere else we decode in-process with
//! the pure-Rust `image` crate.
//!
//! Both backends expose the same small API, so callers never mention either by
//! name:
//!
//! * [`Loader`] takes bytes or a file and produces an [`Image`].
//! * [`Image`] knows its natural dimensions and produces [`Frame`]s, either the
//!   next one in sequence or one scaled to a [`FrameRequest`].
//! * [`Frame`] is a [`gdk::Texture`] plus, if the image is animated, how long
//!   to show it for.
//! * [`Error`] reports whether the failure was an unrecognised format, which is
//!   the one case the UI distinguishes.
//!
//! The backends are not identical in what they can decode. glycin handles SVG,
//! HEIC, AVIF and JXL natively; the `image` backend covers the common raster
//! formats itself and hands the rest to `GdkPixbuf`, so its reach depends on
//! which loaders the platform ships. See [`image_rs`](self::image_rs) for the
//! current list.
//!
//! [`Loader`] and [`Image`] are defined here rather than by the backend,
//! because what they add is the same for both: an [`Image`] is a handle that
//! can be cloned, every clone drives the same decoder, and a decoder takes one
//! frame request at a time. The `sequence` module has the reasoning, and is
//! where a frame request goes on its way to the backend.
//!
//! [glycin]: https://gitlab.gnome.org/GNOME/glycin

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use cfg_if::cfg_if;
use gtk::{gio, glib};

mod sequence;

use self::sequence::FrameSequence;

cfg_if! {
    if #[cfg(target_os = "linux")] {
        mod glycin;

        use self::glycin as backend;
    } else {
        mod image_rs;

        use self::image_rs as backend;
    }
}

pub(crate) use self::backend::{Error, Frame, FrameRequest};

/// A loader for a single image.
pub(crate) struct Loader(backend::Loader);

impl Loader {
    /// Construct a loader for the given encoded bytes.
    pub(crate) fn for_bytes(bytes: &glib::Bytes) -> Self {
        Self(backend::Loader::for_bytes(bytes))
    }

    /// Construct a loader for the given file.
    pub(crate) fn for_file(file: &gio::File) -> Self {
        Self(backend::Loader::for_file(file))
    }

    /// Load the image, decoding enough of it to know its dimensions.
    pub(crate) async fn load(self) -> Result<Image, Error> {
        let decoder = self.0.load().await?;

        Ok(Image {
            shared: Arc::new(SharedImage {
                // Asked for once, here, while nothing else can be using the
                // decoder: glycin cannot answer this while a frame request is
                // in flight.
                width: decoder.width(),
                height: decoder.height(),
                decoder,
                frames: FrameSequence::default(),
            }),
            seen: AtomicU64::new(0),
        })
    }
}

/// A loaded image, which produces frames on demand.
///
/// This is a handle: cloning it gives another handle to the same decoder, not
/// a second decoder. The handles share the decoder's frames, so two paintables
/// built from clones of one image show the same animation in step, and neither
/// takes frames away from the other.
pub(crate) struct Image {
    /// The decoder and what its handles have in common.
    shared: Arc<SharedImage>,
    /// How many frames the decoder had produced when this handle was last given
    /// one.
    seen: AtomicU64,
}

/// A decoder and what its handles have in common.
struct SharedImage {
    /// The backend's decoder.
    ///
    /// Only [`FrameSequence`] may ask it for a frame.
    decoder: backend::Image,
    /// The natural width of the image, in pixels.
    width: u32,
    /// The natural height of the image, in pixels.
    height: u32,
    /// The frames the decoder has produced.
    frames: FrameSequence<Frame>,
}

impl Image {
    /// The natural width of the image, in pixels.
    pub(crate) fn width(&self) -> u32 {
        self.shared.width
    }

    /// The natural height of the image, in pixels.
    pub(crate) fn height(&self) -> u32 {
        self.shared.height
    }

    /// The next frame of the image for this handle.
    ///
    /// For an animated image this cycles through the frames, looping back to
    /// the first one after the last. If another handle to the same decoder is
    /// ahead of this one, this returns the frame that handle is on.
    ///
    /// This is safe to call while another request on the same decoder is in
    /// flight, from this handle or another: the requests are answered in turn.
    pub(crate) async fn next_frame(&self) -> Result<Frame, Error> {
        self.shared
            .frames
            .next(&self.seen, || self.shared.decoder.next_frame())
            .await
    }

    /// Decode the frame matching the given request.
    pub(crate) async fn specific_frame(&self, request: &FrameRequest) -> Result<Frame, Error> {
        self.shared
            .frames
            .decode(&self.seen, || self.shared.decoder.specific_frame(request))
            .await
    }
}

impl Clone for Image {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            seen: AtomicU64::new(self.seen.load(Ordering::Relaxed)),
        }
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image").finish_non_exhaustive()
    }
}
