//! The desktop entry point.
//!
//! Everything is in the library next to this file; see `src/lib.rs` for why it
//! is arranged that way. Android never runs this: its glue loads the library
//! itself and calls `main` in there.

// A Windows GUI application that asks for a console gets one, and it flashes up
// behind the window for as long as the app runs. Development builds keep it,
// because it is where `tracing` writes and where a panic is legible; release
// builds do without.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

fn main() {
    limit_malloc_arenas();
    commune::run();
}

/// Have glibc share two heaps between all the threads, instead of making up to
/// eight for each processor.
///
/// Every thread of the runtime that decodes a picture or reads the store fills
/// a heap of its own, and glibc keeps what is freed there: going in and out of
/// a room with pictures 200 times left 640 MB, of which 400 were not in use.
/// See "Memory that was free and not given back" in `doc/guardrails.md`.
fn limit_malloc_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: Only sets a tunable of the allocator, before any other thread is
    // started. It returns 0 when it fails, and then nothing has changed.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}
