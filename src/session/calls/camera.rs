//! Where a call gets its camera from.
//!
//! Outside a sandbox that is `autovideosrc`, which finds the camera by
//! itself. Inside a Flatpak it cannot: the sandbox has no camera device, so
//! `autovideosrc` tries every source there is, opens none, and falls back on
//! the test pattern — colored bars sent to the other end as if they were a
//! camera. There the camera is asked for through the portal, which answers
//! with a `PipeWire` connection that carries the cameras the person allowed,
//! and the source is made from the first of them.
//!
//! The portal is asked before a pipeline is built, because asking takes a
//! dialog and building does not wait: [`prepare()`] is awaited where a call
//! is about to carry video, and [`source()`] is what the pipeline calls.

use tracing::warn;

/// Whether the call is to carry made-up media in place of the devices.
///
/// For `testing/headless`, which has no microphone, speaker or camera and
/// could not get a call past its first second without them: a ticking tone
/// and a bouncing ball go out, and what comes in is thrown away. Set by
/// `COMMUNE_CALL_TEST_MEDIA` and by nothing else.
pub(crate) fn test_media() -> bool {
    std::env::var_os("COMMUNE_CALL_TEST_MEDIA").is_some()
}

/// A source for the microphone.
pub(crate) fn microphone() -> Result<gst::Element, gst::glib::BoolError> {
    if test_media() {
        warn!("COMMUNE_CALL_TEST_MEDIA is set: the call sends a test tone, not the microphone");
        return gst::ElementFactory::make("audiotestsrc")
            .property("is-live", true)
            .property_from_str("wave", "ticks")
            .build();
    }

    gst::ElementFactory::make("autoaudiosrc").build()
}

/// A sink for what the other end says.
pub(crate) fn speaker() -> Result<gst::Element, gst::glib::BoolError> {
    if test_media() {
        return gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build();
    }

    gst::ElementFactory::make("autoaudiosink").build()
}

/// Whether this process runs in a Flatpak sandbox.
fn is_sandboxed() -> bool {
    cfg!(target_os = "linux") && std::path::Path::new("/.flatpak-info").exists()
}

#[cfg(target_os = "linux")]
mod portal {
    use std::{
        os::fd::{AsRawFd, OwnedFd},
        sync::Mutex,
    };

    use ashpd::desktop::camera::Camera;
    use gst::prelude::*;
    use tracing::warn;

    use crate::spawn_tokio;

    /// The portal's `PipeWire` connection and the devices on it.
    ///
    /// Kept for as long as the application runs: the connection is what the
    /// sources made from it stream over, and asking again would show the
    /// person the same dialog again.
    struct Portal {
        /// Never read, and never to be closed while the provider is used.
        _remote: OwnedFd,
        provider: gst::DeviceProvider,
    }

    static PORTAL: Mutex<Option<Portal>> = Mutex::new(None);

    /// Ask the portal for the camera, unless it was already given.
    pub(super) async fn prepare() {
        if PORTAL.lock().expect("mutex is not poisoned").is_some() {
            return;
        }

        let handle = spawn_tokio!(async move {
            let camera = Camera::new().await?;
            camera
                .request_access(Default::default())
                .await?
                .response()?;
            camera.open_pipe_wire_remote(Default::default()).await
        });
        let remote = match handle.await.expect("task was not aborted") {
            Ok(remote) => remote,
            Err(error) => {
                warn!("The camera portal did not give a camera: {error}");
                return;
            }
        };

        let Some(provider) = gst::DeviceProviderFactory::by_name("pipewiredeviceprovider") else {
            warn!("There is no PipeWire device provider to find the camera with");
            return;
        };
        provider.set_property("fd", remote.as_raw_fd());
        if let Err(error) = provider.start() {
            warn!("Could not list the cameras the portal gave: {error}");
            return;
        }

        *PORTAL.lock().expect("mutex is not poisoned") = Some(Portal {
            _remote: remote,
            provider,
        });
    }

    /// A source for the first camera the portal gave, if it gave one.
    pub(super) fn source() -> Option<gst::Element> {
        let portal = PORTAL.lock().expect("mutex is not poisoned");
        let provider = &portal.as_ref()?.provider;

        let device = provider
            .devices()
            .into_iter()
            .find(|device| device.has_classes("Video/Source"))?;

        device
            .create_element(None)
            .inspect_err(|error| warn!("Could not make a source for the camera: {error}"))
            .ok()
    }
}

/// Get ready to make a camera source: in a sandbox, ask for the camera.
///
/// To be awaited before a pipeline that carries video is built. It shows the
/// portal's dialog the first time, and does nothing outside a sandbox.
pub(crate) async fn prepare() {
    #[cfg(target_os = "linux")]
    if is_sandboxed() {
        portal::prepare().await;
    }
}

/// A source for the camera, or `None` when there is no camera to send.
pub(crate) fn source() -> Option<gst::Element> {
    if test_media() {
        return gst::ElementFactory::make("videotestsrc")
            .property("is-live", true)
            .property_from_str("pattern", "ball")
            .build()
            .ok();
    }

    #[cfg(target_os = "linux")]
    if is_sandboxed() {
        // Never `autovideosrc` here: it would answer with the test pattern.
        let source = portal::source();
        if source.is_none() {
            warn!("No camera was given by the portal");
        }
        return source;
    }

    gst::ElementFactory::make("autovideosrc").build().ok()
}
