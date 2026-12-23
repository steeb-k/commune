use std::time::Duration;

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib, glib::clone};
use tracing::{error, warn};

use super::video_player_renderer::VideoPlayerRenderer;
use crate::utils::{LoadingState, media};

/// How long the thread that releases a player waits before looking again for
/// a message that was keeping the player alive.
const RELEASE_RETRY_INTERVAL: Duration = Duration::from_millis(20);
/// How many times the thread that releases a player looks again before
/// giving up. With the interval, about ten seconds.
const RELEASE_MAX_RETRIES: u32 = 500;

/// Let go of the last reference to the given player, somewhere it is safe to.
///
/// There are two threads that must never be the one to drop it.
///
/// **Not the main thread.** Dropping the last reference disposes `GstPlay`,
/// and its dispose joins the player's own thread, which first has to take the
/// pipeline down. On the main thread that is a deadlock whenever the pipeline
/// is still starting: the streaming threads are inside `gtk4paintablesink`'s
/// state change, which hands work to the main context and waits for it, the
/// player's thread waits for the streaming threads in `gst_pad_stop_task`, and
/// the main thread waits for the player's thread in `g_thread_join`. Nothing
/// ever moves again. Seen on Linux on 22 December 2026 with a timeline video
/// row disposed while its player was starting, both from replacing the row's
/// child and from switching rooms.
///
/// **Not the player's own thread.** Every message `GstPlay` posts holds a
/// reference to the player until it is freed. If ours is dropped while one is
/// being made, the message holds the last one, and a bus that is flushing
/// frees a message where it is posted: on the player's thread, in the middle
/// of the function that posted it. `gst_play_dispose()` sees it is on its own
/// thread, skips the join, the object is freed, and the function it returns
/// into goes on using it. That was a segmentation fault in
/// `gst_message_new_custom()` within forty room switches, the first time this
/// function existed and set the bus flushing.
///
/// So the join happens on a thread of its own, the bus is left to queue what
/// it is given, and that thread empties it for as long as something still
/// holds the player. The main loop stays free to serve the sink throughout.
///
/// Every `gst_play::Play` we make must end here. The caller must hold the only
/// reference and **must have removed its watch on the player's bus**: a
/// message popped on the main thread could be the one holding the last
/// reference, which is the first case again.
pub(super) fn release_player(player: gst_play::Play) {
    let result = std::thread::Builder::new()
        .name("play-release".to_owned())
        .spawn(move || {
            let bus = player.message_bus();
            let weak = player.downgrade();
            drop(player);

            for _ in 0..RELEASE_MAX_RETRIES {
                // Still alive: a message holds it, queued or about to be.
                let Some(player) = weak.upgrade() else {
                    return;
                };

                // Not the last reference of any of them, because we hold one.
                while bus.pop().is_some() {}

                // This one might be, and here is where it may.
                drop(player);

                std::thread::sleep(RELEASE_RETRY_INTERVAL);
            }

            warn!("Could not release video player: something is still holding it");
        });

    if let Err(error) = result {
        // The closure, and the player in it, was dropped right here.
        warn!("Could not spawn thread to release video player: {error}");
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/org/gnome/Fractal/ui/components/media/video_player.ui")]
    #[properties(wrapper_type = super::VideoPlayer)]
    pub struct VideoPlayer {
        #[template_child]
        video: TemplateChild<gtk::Picture>,
        #[template_child]
        timestamp: TemplateChild<gtk::Label>,
        /// The player.
        ///
        /// It is made here rather than in the template so that this widget
        /// holds the only reference to it, and can decide where the last one
        /// is dropped: see [`release_player()`]. It is gone once the widget
        /// is disposed.
        player: RefCell<Option<gst_play::Play>>,
        /// The file that is currently played.
        file: RefCell<Option<gio::File>>,
        /// Whether the player is displayed in its compact form.
        #[property(get, set = Self::set_compact, explicit_notify)]
        compact: Cell<bool>,
        /// The state of the video in this player.
        #[property(get, builder(LoadingState::default()))]
        state: Cell<LoadingState>,
        /// The current error, if any.
        pub(super) error: RefCell<Option<glib::Error>>,
        /// The duration of the video, if it is known.
        duration: Cell<Option<gst::ClockTime>>,
        bus_guard: RefCell<Option<gst::bus::BusWatchGuard>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VideoPlayer {
        const NAME: &'static str = "VideoPlayer";
        type Type = super::VideoPlayer;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            VideoPlayerRenderer::ensure_type();

            Self::bind_template(klass);
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for VideoPlayer {
        fn constructed(&self) {
            self.parent_constructed();

            let renderer = VideoPlayerRenderer::new();
            self.video.set_paintable(Some(&renderer.paintable()));
            let player = gst_play::Play::new(Some(renderer));

            let bus_guard = player
                .message_bus()
                .add_watch_local(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move |_, message| {
                        if let Ok(message) = gst_play::PlayMessage::parse(message) {
                            imp.handle_message(&message);
                        }

                        glib::ControlFlow::Continue
                    }
                ))
                .expect("adding message bus watch succeeds");
            self.bus_guard.replace(Some(bus_guard));
            self.player.replace(Some(player));
        }

        fn dispose(&self) {
            // First, so that no message is ever freed on this thread again.
            self.bus_guard.take();

            if let Some(player) = self.player.take() {
                release_player(player);
            }
        }
    }

    impl WidgetImpl for VideoPlayer {
        fn map(&self) {
            self.parent_map();

            // Avoid more errors in the logs.
            if self.state.get() != LoadingState::Error
                && let Some(player) = self.player()
            {
                player.play();
            }
        }

        fn unmap(&self) {
            if let Some(player) = self.player() {
                player.stop();
            }
            self.parent_unmap();
        }
    }

    impl BinImpl for VideoPlayer {}

    impl VideoPlayer {
        /// The player, if this widget was not disposed.
        fn player(&self) -> Option<gst_play::Play> {
            self.player.borrow().clone()
        }

        /// Set whether this player should be displayed in a compact format.
        fn set_compact(&self, compact: bool) {
            if self.compact.get() == compact {
                return;
            }

            self.compact.set(compact);

            self.update_timestamp();
            self.obj().notify_compact();
        }

        /// Set the state of the media.
        fn set_state(&self, state: LoadingState) {
            if self.state.get() == state {
                return;
            }

            self.state.set(state);
            self.obj().notify_state();
        }

        /// Set the video file to play.
        pub(super) fn play_video_file(&self, file: gio::File) {
            let Some(player) = self.player() else {
                return;
            };

            let uri = file.uri();
            self.file.replace(Some(file));

            self.set_duration(None);
            self.set_state(LoadingState::Loading);

            player.set_uri(Some(uri.as_ref()));
            player.set_audio_track_enabled(false);

            if self.obj().is_mapped() {
                player.play();
            } else {
                // Pause, unlike stop, loads the info of the video.
                player.pause();
            }
        }

        /// Handle a message from the player.
        fn handle_message(&self, message: &gst_play::PlayMessage) {
            match message {
                gst_play::PlayMessage::StateChanged(change) => {
                    if matches!(
                        change.state(),
                        gst_play::PlayState::Playing | gst_play::PlayState::Paused
                    ) {
                        // Files that fail to play go from `Buffering` to `Stopped`.
                        self.set_state(LoadingState::Ready);
                    }
                }
                gst_play::PlayMessage::DurationChanged(change) => {
                    self.set_duration(change.duration());
                }
                gst_play::PlayMessage::Warning(warning) => {
                    warn!("Warning playing video: {}", warning.error());
                }
                gst_play::PlayMessage::Error(error) => {
                    let error = error.error().clone();
                    error!("Error playing video: {error}");
                    self.error.replace(Some(error));
                    self.set_state(LoadingState::Error);
                }
                _ => {}
            }
        }

        /// Set the duration of the video.
        fn set_duration(&self, duration: Option<gst::ClockTime>) {
            if self.duration.get() == duration {
                return;
            }

            self.duration.set(duration);
            self.update_timestamp();
        }

        /// Update the timestamp for the current state.
        fn update_timestamp(&self) {
            // We show the duration if we know it and if we are not in compact mode.
            let visible_duration = self.duration.get().filter(|_| !self.compact.get());
            let is_visible = visible_duration.is_some();

            if let Some(duration) = visible_duration {
                let label = media::time_to_label(&duration.into());
                self.timestamp.set_label(&label);
            }

            self.timestamp.set_visible(is_visible);
        }
    }
}

glib::wrapper! {
    /// A widget to preview a video file without controls or sound.
    pub struct VideoPlayer(ObjectSubclass<imp::VideoPlayer>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl VideoPlayer {
    /// Create a new video player.
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Set the video file to play.
    pub(crate) fn play_video_file(&self, file: gio::File) {
        self.imp().play_video_file(file);
    }

    /// The current error, if any.
    pub(crate) fn error(&self) -> Option<glib::Error> {
        self.imp().error.borrow().clone()
    }
}
