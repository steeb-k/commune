//! Sharing one decoder's frames between everything that shows them.
//!
//! A decoder is a single cursor over an animation, and a loaded image is
//! handed out by cloning it: the image queue answers every caller that asked
//! for the same image while it was loading with a clone of the one result, and
//! a paintable that is paused and resumed asks for a frame again without
//! knowing whether its last request came back. So the same decoder gets asked
//! for its next frame by more than one party, sometimes at the same moment.
//!
//! Neither backend can take that as it comes. glycin aborts the process: its
//! `GlyImage` holds a lock for as long as a frame request is in flight and
//! panics on a second use, inside a C function that cannot unwind. The `image`
//! backend queues the requests, but then two paintables over one decoder each
//! get every other frame.
//!
//! [`FrameSequence`] is the one place frames are asked for. It lets one request
//! reach the decoder at a time, and it remembers the newest frame so that a
//! handle that has fallen behind is given that frame rather than a fresh one.
//! Two handles over one decoder therefore show the same frames at the
//! animation's own pace, and the decoder advances once per frame however many
//! handles there are.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Mutex;

/// The frames one decoder has produced, shared by every handle to it.
pub(super) struct FrameSequence<F> {
    state: Mutex<State<F>>,
}

/// What the handles of a decoder have in common.
struct State<F> {
    /// The number of frames the decoder has produced so far.
    produced: u64,
    /// The newest of those frames.
    latest: Option<F>,
}

impl<F> Default for FrameSequence<F> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                produced: 0,
                latest: None,
            }),
        }
    }
}

impl<F: Clone> FrameSequence<F> {
    /// The frame that follows the last one the handle with the given position
    /// was given.
    ///
    /// `seen` is the handle's position: the number of frames the decoder had
    /// produced when the handle was last given one. If the decoder has moved on
    /// since — another handle asked first — this returns the newest frame
    /// without touching the decoder. Otherwise it calls `decode`, which must
    /// ask the decoder for its next frame.
    ///
    /// Only one `decode` runs at a time for a given sequence; other callers
    /// wait for it.
    pub(super) async fn next<E, Fut>(
        &self,
        seen: &AtomicU64,
        decode: impl FnOnce() -> Fut,
    ) -> Result<F, E>
    where
        Fut: Future<Output = Result<F, E>>,
    {
        let mut state = self.state.lock().await;

        if seen.load(Ordering::Relaxed) < state.produced
            && let Some(latest) = &state.latest
        {
            seen.store(state.produced, Ordering::Relaxed);
            return Ok(latest.clone());
        }

        Self::advance(&mut state, seen, decode).await
    }

    /// Ask the decoder for a frame regardless of the handle's position.
    ///
    /// This is for a request that only the decoder can answer, such as a frame
    /// at particular dimensions. It still waits its turn, and the frame still
    /// counts as the newest one.
    pub(super) async fn decode<E, Fut>(
        &self,
        seen: &AtomicU64,
        decode: impl FnOnce() -> Fut,
    ) -> Result<F, E>
    where
        Fut: Future<Output = Result<F, E>>,
    {
        let mut state = self.state.lock().await;

        Self::advance(&mut state, seen, decode).await
    }

    /// Run `decode` and record its frame as the newest one.
    ///
    /// The caller holds the lock on `state` for the whole call, which is what
    /// keeps a second request away from the decoder.
    async fn advance<E, Fut>(
        state: &mut State<F>,
        seen: &AtomicU64,
        decode: impl FnOnce() -> Fut,
    ) -> Result<F, E>
    where
        Fut: Future<Output = Result<F, E>>,
    {
        let frame = decode().await?;

        state.produced += 1;
        state.latest = Some(frame.clone());
        seen.store(state.produced, Ordering::Relaxed);

        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        future::poll_fn,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    use futures_util::future::join;

    use super::*;

    /// A decoder that behaves like glycin's: it counts up, takes several polls
    /// to produce a frame, and panics if it is asked for a frame while it is
    /// already producing one.
    #[derive(Default)]
    struct ExclusiveDecoder {
        busy: Cell<bool>,
        next: Cell<u32>,
    }

    impl ExclusiveDecoder {
        async fn next_frame(&self) -> Result<u32, ()> {
            assert!(
                !self.busy.replace(true),
                "Image may not be used from two threads at the same time."
            );

            // Stay in flight across a few polls, as a request to a sandboxed
            // loader does.
            let mut polls = 0;
            poll_fn(|cx| {
                polls += 1;
                if polls < 4 {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;

            self.busy.set(false);
            let frame = self.next.get();
            self.next.set(frame + 1);

            Ok(frame)
        }
    }

    /// Drive a future to completion on this thread.
    fn block_on<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());

        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
        }
    }

    /// The decoder double really does refuse overlapping requests, so the
    /// tests below are testing something.
    #[test]
    #[should_panic(expected = "two threads")]
    fn unguarded_overlap_panics() {
        let decoder = ExclusiveDecoder::default();

        let _ = block_on(join(decoder.next_frame(), decoder.next_frame()));
    }

    #[test]
    fn overlapping_requests_from_one_handle_are_serialized() {
        let decoder = ExclusiveDecoder::default();
        let sequence = FrameSequence::default();
        let seen = AtomicU64::new(0);

        // A paintable that is paused and resumed while a request is in flight
        // used to send a second one.
        let frames = block_on(join(
            sequence.next(&seen, || decoder.next_frame()),
            sequence.next(&seen, || decoder.next_frame()),
        ));

        assert_eq!(frames, (Ok(0), Ok(1)));
        assert_eq!(seen.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn two_handles_see_the_same_frames() {
        let decoder = ExclusiveDecoder::default();
        let sequence = FrameSequence::default();

        // The first frame is decoded before the image is handed out, so every
        // handle starts having seen it.
        let first = AtomicU64::new(0);
        assert_eq!(
            block_on(sequence.decode(&first, || decoder.next_frame())),
            Ok(0)
        );
        let second = AtomicU64::new(first.load(Ordering::Relaxed));

        for expected in 1..20 {
            // Both paintables ask for the frame after the one they show, at the
            // same moment.
            let frames = block_on(join(
                sequence.next(&first, || decoder.next_frame()),
                sequence.next(&second, || decoder.next_frame()),
            ));

            assert_eq!(frames, (Ok(expected), Ok(expected)));
        }

        // The decoder advanced once per frame, not once per handle.
        assert_eq!(decoder.next.get(), 20);
    }

    #[test]
    fn a_handle_that_fell_behind_catches_up() {
        let decoder = ExclusiveDecoder::default();
        let sequence = FrameSequence::default();
        let playing = AtomicU64::new(0);
        let paused = AtomicU64::new(0);

        for _ in 0..5 {
            block_on(sequence.next(&playing, || decoder.next_frame())).unwrap();
        }

        // The paused handle resumes at the frame the other one is showing, and
        // then they advance together.
        assert_eq!(
            block_on(sequence.next(&paused, || decoder.next_frame())),
            Ok(4)
        );
        assert_eq!(
            block_on(sequence.next(&paused, || decoder.next_frame())),
            Ok(5)
        );
        assert_eq!(
            block_on(sequence.next(&playing, || decoder.next_frame())),
            Ok(5)
        );
    }

    #[test]
    fn a_failed_request_does_not_advance() {
        let decoder = ExclusiveDecoder::default();
        let sequence = FrameSequence::default();
        let seen = AtomicU64::new(0);

        assert_eq!(
            block_on(sequence.next(&seen, || async { Err::<u32, ()>(()) })),
            Err(())
        );
        assert_eq!(seen.load(Ordering::Relaxed), 0);
        assert_eq!(
            block_on(sequence.next(&seen, || decoder.next_frame())),
            Ok(0)
        );
    }
}
