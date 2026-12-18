//! The headless Commune core.
//!
//! Everything here must build with no GTK, no glib and no display: this
//! crate is what the Kotlin UI reaches over `UniFFI`, and what the GTK UI
//! is being moved onto module by module — see `doc/track3-convergence.md`.
//! The `UniFFI` surface is behind the `ffi` feature, so the GTK build links
//! this crate without an FFI runtime; the Android build turns it on.

// Clippy's layout lints walk the async blocks of `session/room/search.rs`
// deeper than the default limit lets them; the Linux toolchain overflows
// without this, and reports nothing else.
#![recursion_limit = "256"]

use std::sync::LazyLock;

pub mod config;
pub mod events;
#[cfg(feature = "ffi")]
pub mod facade;
pub mod http;
pub mod klipy;
pub mod login;
pub mod matrix;
pub mod media_save;
pub mod paths;
pub mod platform;
pub mod secret;
pub mod session;
pub mod session_list;
pub mod settings;
pub mod tls;
pub mod updates;
pub mod utils;

/// The shape of a change to one of the core's lists, for whoever presents
/// them.
pub use eyeball_im::VectorDiff;

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

/// The default tokio runtime to be used for async tasks.
///
/// Public so that the `spawn_tokio!` macro works from a consuming crate;
/// reach it through the macro rather than directly.
#[doc(hidden)]
pub static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Runtime::new().expect("creating tokio runtime should succeed")
});

/// Spawn a future on the tokio runtime.
#[macro_export]
macro_rules! spawn_tokio {
    ($future:expr) => {
        $crate::RUNTIME.spawn($future)
    };
}

/// An error whose message is meant to be read by a person.
///
/// The application used `gettext` inside these implementations; the core
/// returns plain English and leaves translation to the UI layer, which is
/// the arrangement `doc/kotlin-plan.md` records under "Strings".
pub trait UserFacingError {
    /// A human-readable message for this error.
    fn to_user_facing(&self) -> String;
}

/// The core's own version, exported so the very first generated Kotlin
/// binding has something real to call.
#[cfg_attr(feature = "ffi", uniffi::export)]
#[must_use]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}
