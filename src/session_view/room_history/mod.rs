use std::time::Duration;

use adw::{prelude::*, subclass::prelude::*};
use futures_util::StreamExt;
use gettextrs::gettext;
use gtk::{gdk, gio, glib, glib::clone, graphene};
use matrix_sdk::{room::knock_requests::KnockRequest, ruma::EventId};
use matrix_sdk_ui::timeline::TimelineEventItemId;
use ruma::{
    OwnedEventId,
    api::client::receipt::create_receipt::v3::ReceiptType,
    events::room::{message::MessageType, power_levels::PowerLevelAction},
};
use tokio::task::AbortHandle;
use tracing::{error, warn};

#[cfg(not(target_os = "android"))]
mod call_row;
mod divider_row;
mod event_actions;
mod event_row;
mod event_timestamp;
mod member_timestamp;
mod message_row;
mod message_toolbar;
mod pinned;
mod read_receipts_list;
mod search;
mod state;
mod threads;
mod title;
mod typing_row;
mod verification_info_bar;

#[cfg(not(target_os = "android"))]
use self::call_row::CallRow;
use self::{
    divider_row::DividerRow,
    event_actions::*,
    event_row::EventRow,
    event_timestamp::EventTimestamp,
    message_row::MessageRow,
    message_toolbar::MessageToolbar,
    pinned::RoomHistoryPinned,
    read_receipts_list::ReadReceiptsList,
    search::RoomHistorySearch,
    state::{StateGroupRow, StateRow},
    threads::RoomHistoryThreads,
    title::RoomHistoryTitle,
    typing_row::TypingRow,
    verification_info_bar::VerificationInfoBar,
};
use super::{RoomDetails, room_details};
#[cfg(not(target_os = "android"))]
use crate::session::can_call;
use crate::{
    Window,
    components::{DragOverlay, confirm_leave_room_dialog, confirm_report_room_dialog},
    ngettext_f,
    prelude::*,
    session::{
        Event, MemberList, Membership, MembershipListKind, ReceiptPosition, Room,
        TargetRoomCategory, Timeline, VirtualItem, VirtualItemKind,
        is_cannot_leave_server_notice_room,
    },
    spawn, spawn_tokio, toast,
    utils::{
        BoundObject, GroupingListGroup, GroupingListModel, LoadingState, TemplateCallbacks,
        key_bindings,
    },
};

/// The time to wait before considering that scrolling has ended.
const SCROLL_TIMEOUT: Duration = Duration::from_millis(500);
/// The time to wait before considering that messages on a screen where read.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an event stays highlighted after the live timeline was scrolled
/// to it.
const HIGHLIGHT_SECONDS: u32 = 3;
/// The margin under the button that scrolls to the bottom of the history, as
/// the template sets it.
const SCROLL_BTN_MARGIN: i32 = 24;
/// The least height to count for that button, for when it has yet to be
/// shown and so measures nothing.
const SCROLL_BTN_MIN_HEIGHT: i32 = 34;
/// How often, and how many times, to try again to move a row out from under
/// that button when there was nothing below the row to scroll to.
const SCROLL_BTN_NUDGE_INTERVAL: Duration = Duration::from_millis(250);
/// See [`SCROLL_BTN_NUDGE_INTERVAL`].
const SCROLL_BTN_NUDGE_TRIES: u8 = 12;
/// How long to wait for an event to turn up in a loading live timeline before
/// giving up and building a timeline focused on it.
const HIGHLIGHT_WAIT_SECONDS: u32 = 2;
/// The number of batches one automatic walk of the history loads at most.
///
/// The scroll position is read between the batches of a walk, but the list
/// only reflects a batch in the layout of its next frame, so a walk that
/// never yields for one reads the same position every time. Between two
/// walks a frame goes by; the change of height it brings starts the next
/// walk when more is still needed.
const MAX_AUTO_LOAD_BATCHES: u32 = 3;

mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        ops::ControlFlow,
    };

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/org/gnome/Fractal/ui/session_view/room_history/mod.ui")]
    #[properties(wrapper_type = super::RoomHistory)]
    pub struct RoomHistory {
        #[template_child]
        pub(super) header_bar: TemplateChild<adw::HeaderBar>,
        #[template_child]
        room_title: TemplateChild<RoomHistoryTitle>,
        #[template_child]
        room_menu: TemplateChild<gtk::MenuButton>,
        #[template_child]
        call_button: TemplateChild<gtk::Button>,
        #[template_child]
        video_call_button: TemplateChild<gtk::Button>,
        #[template_child]
        server_notice_banner: TemplateChild<adw::Banner>,
        #[template_child]
        pending_knocks_banner: TemplateChild<adw::Banner>,
        #[template_child]
        listview: TemplateChild<gtk::ListView>,
        #[template_child]
        content: TemplateChild<gtk::Widget>,
        #[template_child]
        scrolled_window: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        scroll_btn: TemplateChild<gtk::Button>,
        #[template_child]
        scroll_btn_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub(super) message_toolbar: TemplateChild<MessageToolbar>,
        #[template_child]
        loading: TemplateChild<adw::Spinner>,
        #[template_child]
        error: TemplateChild<adw::StatusPage>,
        #[template_child]
        stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        search_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        search_view: TemplateChild<RoomHistorySearch>,
        #[template_child]
        drag_overlay: TemplateChild<DragOverlay>,
        #[template_child]
        pinned_view: TemplateChild<RoomHistoryPinned>,
        #[template_child]
        threads_view: TemplateChild<RoomHistoryThreads>,
        /// The context menu for rows presenting an [`Event`].
        event_context_menu: OnceCell<EventActionsContextMenu>,
        /// The timeline currently displayed.
        #[property(get, set = Self::set_timeline, explicit_notify, nullable)]
        timeline: BoundObject<Timeline>,
        /// Whether this is the only view visible, i.e. there is no sidebar.
        #[property(get, set)]
        is_only_view: Cell<bool>,
        /// Whether the pinned messages take the place of the timeline.
        #[property(get, set = Self::set_is_showing_pinned, explicit_notify)]
        is_showing_pinned: Cell<bool>,
        /// Whether the list of threads takes the place of the timeline.
        #[property(get, set = Self::set_is_showing_threads, explicit_notify)]
        is_showing_threads: Cell<bool>,
        /// The members of the current room.
        ///
        /// We hold a strong reference here to keep the list in memory as long
        /// as the room is opened.
        room_members: RefCell<Option<MemberList>>,
        /// Whether the current room history scrolling is automatic.
        is_auto_scrolling: Cell<bool>,
        /// Whether the room history should stick to the newest message in the
        /// timeline.
        #[property(get)]
        is_sticky: Cell<bool>,
        /// Whether we already scrolled to the focused event of the current
        /// timeline.
        focused_scroll_done: Cell<bool>,
        /// Whether the scroll to the focused event has been laid out, so
        /// that the scroll position of a focused timeline can be trusted.
        ///
        /// Until then the view sits at its top, which the automatic loading
        /// of older events reads as "near the start, load more", and it went
        /// on loading a busy room batch after batch until the app froze. A
        /// focused timeline loads nothing on its own before the jump lands.
        focused_scroll_landed: Cell<bool>,
        /// The event to scroll to and highlight without leaving the live
        /// timeline.
        ///
        /// A focused timeline never receives new events, so one must not be
        /// built for an event the live timeline already holds — arriving from
        /// a notification for a brand new message and then silently not seeing
        /// the next one is worse than the jump it saves.
        highlighted_event_id: RefCell<Option<OwnedEventId>>,
        /// Whether we already scrolled to the highlighted event.
        highlight_scroll_done: Cell<bool>,
        /// The timeout after which an event that never loaded is given a
        /// focused timeline after all.
        highlight_timeout: RefCell<Option<glib::SourceId>>,
        /// The timeout that ends the highlight.
        unhighlight_timeout: RefCell<Option<glib::SourceId>>,
        /// The source that keeps trying to move the row that was scrolled to
        /// out from under the scroll button.
        scroll_btn_nudge_source: RefCell<Option<glib::SourceId>>,
        /// The `GroupingListModel` used in the list view.
        grouping_model: OnceCell<GroupingListModel>,
        scroll_timeout: RefCell<Option<glib::SourceId>>,
        read_timeout: RefCell<Option<glib::SourceId>>,
        room_handler: RefCell<Option<glib::SignalHandlerId>>,
        call_handlers: RefCell<Vec<glib::SignalHandlerId>>,
        permissions_handlers: RefCell<Vec<glib::SignalHandlerId>>,
        membership_handler: RefCell<Option<glib::SignalHandlerId>>,
        join_rule_handler: RefCell<Option<glib::SignalHandlerId>>,
        /// The pending knock requests of the current room, from the SDK's
        /// subscription.
        knock_requests: RefCell<Vec<KnockRequest>>,
        /// The abort handles of the knock requests subscription.
        knock_requests_aborts: RefCell<Vec<AbortHandle>>,
        window_active_handler: RefCell<Option<glib::SignalHandlerId>>,
        /// The handler watching the dialog presented over the window.
        window_dialog_handler: RefCell<Option<glib::SignalHandlerId>>,
        /// The window the handlers above are actually connected to.
        ///
        /// The root can change - including becoming `None`, on unroot - without
        /// `dispose()` running, so the handlers must be disconnected from the
        /// window they were connected to, not from whatever `parent_window()`
        /// returns when we get around to disconnecting.
        watched_window: RefCell<Option<Window>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomHistory {
        const NAME: &'static str = "ContentRoomHistory";
        type Type = super::RoomHistory;
        type ParentType = adw::Bin;

        #[allow(clippy::too_many_lines)]
        fn class_init(klass: &mut Self::Class) {
            VerificationInfoBar::ensure_type();
            RoomHistoryPinned::ensure_type();
            RoomHistorySearch::ensure_type();
            RoomHistoryThreads::ensure_type();

            Self::bind_template(klass);
            Self::bind_template_callbacks(klass);
            TemplateCallbacks::bind_template_callbacks(klass);

            klass.set_accessible_role(gtk::AccessibleRole::Group);

            klass.install_action_async("room-history.leave", None, |obj, _, _| async move {
                obj.imp().leave().await;
            });
            klass.install_action_async("room-history.join", None, |obj, _, _| async move {
                obj.imp().join().await;
            });
            klass.install_action_async("room-history.forget", None, |obj, _, _| async move {
                obj.imp().forget().await;
            });
            klass.install_action_async("room-history.report", None, |obj, _, _| async move {
                obj.imp().report().await;
            });

            klass.install_action("room-history.details", None, |obj, _, _| {
                obj.imp().open_room_details(room_details::InitialView::None);
            });
            klass.install_action("room-history.invite-members", None, |obj, _, _| {
                obj.imp()
                    .open_room_details(room_details::InitialView::Subpage(
                        room_details::SubpageName::Invite,
                    ));
            });

            klass.install_action(
                "room-history.scroll-to-event",
                Some(&TimelineEventItemId::static_variant_type()),
                |obj, _, v| {
                    let Some(event_key) = v.and_then(TimelineEventItemId::from_variant) else {
                        error!("Could not parse event identifier to scroll to");
                        return;
                    };

                    obj.imp().scroll_to_event(&event_key);
                },
            );

            klass.install_action(
                "room-history.focus-on-event",
                Some(&String::static_variant_type()),
                |obj, _, v| {
                    let Some(event_id) = v
                        .and_then(String::from_variant)
                        .and_then(|s| EventId::parse(s).ok())
                    else {
                        error!("Could not parse event ID to show");
                        return;
                    };

                    obj.imp().show_event_from_row(event_id);
                },
            );

            klass.install_action(
                "room-history.reply",
                Some(&String::static_variant_type()),
                |obj, _, v| {
                    let Some(event_id) = v
                        .and_then(String::from_variant)
                        .and_then(|s| EventId::parse(s).ok())
                    else {
                        error!("Could not parse event ID to reply to");
                        return;
                    };

                    let Some(event) = obj.timeline().and_then(|timeline| {
                        timeline.event_by_identifier(&TimelineEventItemId::EventId(event_id))
                    }) else {
                        warn!("Could not find event to reply to");
                        return;
                    };

                    obj.imp().message_toolbar.set_reply_to(event);
                },
            );

            klass.install_action(
                "room-history.edit",
                Some(&String::static_variant_type()),
                |obj, _, v| {
                    let Some(event_id) = v
                        .and_then(String::from_variant)
                        .and_then(|s| EventId::parse(s).ok())
                    else {
                        error!("Could not parse event ID to edit");
                        return;
                    };

                    let Some(event) = obj.timeline().and_then(|timeline| {
                        timeline.event_by_identifier(&TimelineEventItemId::EventId(event_id))
                    }) else {
                        warn!("Could not find event to edit");
                        return;
                    };

                    obj.imp().message_toolbar.set_edit(&event);
                },
            );

            klass.install_action(
                "room-history.replace-file",
                Some(&String::static_variant_type()),
                |obj, _, v| {
                    let Some(event_id) = v
                        .and_then(String::from_variant)
                        .and_then(|s| EventId::parse(s).ok())
                    else {
                        error!("Could not parse event ID of the file to replace");
                        return;
                    };

                    // The caption the message has now: the replacement
                    // carries nothing over, so the dialog starts from it.
                    let caption = obj
                        .timeline()
                        .and_then(|timeline| {
                            timeline.event_by_identifier(&TimelineEventItemId::EventId(
                                event_id.clone(),
                            ))
                        })
                        .and_then(|event| event.media_message())
                        .and_then(|media| media.caption())
                        .map(|(caption, _)| caption);

                    spawn!(clone!(
                        #[weak]
                        obj,
                        async move {
                            obj.imp()
                                .message_toolbar
                                .replace_file(event_id, caption)
                                .await;
                        }
                    ));
                },
            );

            klass.install_action(
                "room-history.show-thread",
                Some(&String::static_variant_type()),
                |obj, _, v| {
                    let Some(root_event_id) = v
                        .and_then(String::from_variant)
                        .and_then(|s| EventId::parse(s).ok())
                    else {
                        error!("Could not parse event ID of thread root to show");
                        return;
                    };

                    obj.imp().show_thread(root_event_id);
                },
            );

            klass.install_action("room-history.return-to-live", None, |obj, _, _| {
                obj.return_to_live();
            });

            klass.install_action("room-history.toggle-search", None, |obj, _, _| {
                obj.imp().toggle_search();
            });
            klass.add_binding_action(
                gdk::Key::f,
                key_bindings::PRIMARY_MASK,
                "room-history.toggle-search",
            );

            klass.install_action("room-history.edit-latest-message", None, |obj, _, _| {
                let Some(timeline) = obj.timeline() else {
                    return;
                };

                let own_member = timeline.room().own_member();
                let own_user_id = own_member.user_id();

                // Find the latest editable message that was sent by our user.
                let Some(event) = timeline
                    .items()
                    .iter::<glib::Object>()
                    .rev()
                    .find_map(|item| {
                        item.ok().and_downcast::<Event>().filter(|event| {
                            event.sender_id() == *own_user_id
                                && event.event_id().is_some()
                                && event.message().is_some_and(|message| {
                                    matches!(
                                        message.msgtype(),
                                        MessageType::Text(_) | MessageType::Emote(_)
                                    )
                                })
                        })
                    })
                else {
                    warn!("Could not find latest event to edit");
                    return;
                };

                obj.imp().message_toolbar.set_edit(&event);
            });
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for RoomHistory {
        fn constructed(&self) {
            self.parent_constructed();

            self.init_listview();
            self.init_drop_target();
            self.init_search();
            self.init_pinned();
            self.init_threads();

            self.scroll_btn_revealer
                .connect_child_revealed_notify(|revealer| {
                    // Hide the revealer when we don't want to show the child and the animation is
                    // finished.
                    if !revealer.reveals_child() && !revealer.is_child_revealed() {
                        revealer.set_visible(false);
                    }
                });

            self.obj().connect_root_notify(|obj| {
                let imp = obj.imp();

                // Whatever was watched before is not necessarily the current root
                // anymore - including on unroot, where there is no new window to
                // take its place - so always disconnect first.
                imp.disconnect_window_handlers();

                let Some(window) = imp.parent_window() else {
                    return;
                };

                let active_handler = window.connect_is_active_notify(clone!(
                    #[weak]
                    imp,
                    move |window| {
                        if !window.is_active() {
                            return;
                        }

                        // When the window becomes active, trigger a read receipt update.
                        imp.trigger_read_receipts_update();
                    }
                ));
                imp.window_active_handler.replace(Some(active_handler));

                // On Windows the window is a plain `gtk::ApplicationWindow` and a
                // dialog is a window of its own, which takes the activity with it.
                if let Some(adw_window) = window.dynamic_cast_ref::<adw::ApplicationWindow>() {
                    let dialog_handler = adw_window.connect_visible_dialog_notify(clone!(
                        #[weak]
                        imp,
                        move |window| {
                            if window.visible_dialog().is_some() {
                                return;
                            }

                            // The dialog over the history closed: what is below it is
                            // being read again.
                            imp.trigger_read_receipts_update();
                        }
                    ));
                    imp.window_dialog_handler.replace(Some(dialog_handler));
                }

                imp.watched_window.replace(Some(window));
            });
        }

        fn dispose(&self) {
            self.disconnect_all();
            self.disconnect_window_handlers();
        }
    }

    impl WidgetImpl for RoomHistory {
        fn grab_focus(&self) -> bool {
            if self.message_toolbar.grab_focus() {
                true
            } else {
                self.room_title.grab_focus()
            }
        }

        fn map(&self) {
            self.parent_map();

            // When the room history becomes mapped, trigger a read receipt update.
            self.trigger_read_receipts_update();
        }
    }

    impl BinImpl for RoomHistory {}

    #[gtk::template_callbacks]
    impl RoomHistory {
        /// Show the call buttons only where a call means anything.
        ///
        /// A call invite goes to the room, not to a person, and anybody in the
        /// room can answer it. The spec says so plainly — "calls should only be
        /// placed to rooms with one other user in them" — so the buttons are
        /// there for a two-person room and nowhere else.
        ///
        /// Android has no `GStreamer` and so no calls at all, which this same
        /// mechanism expresses: the buttons are simply never shown. See
        /// `doc/android.md`.
        fn update_call_buttons(&self) {
            #[cfg(target_os = "android")]
            let can_call = false;
            #[cfg(not(target_os = "android"))]
            let can_call = self.room().is_some_and(|room| can_call(&room));

            self.call_button.set_visible(can_call);
            self.video_call_button.set_visible(can_call);
        }

        /// Place a voice call.
        #[template_callback]
        fn start_call(&self) {
            self.place_call(false);
        }

        /// Place a video call.
        #[template_callback]
        fn start_video_call(&self) {
            self.place_call(true);
        }

        /// Place a call.
        ///
        /// Unreachable on Android, where `update_call_buttons` keeps both
        /// buttons hidden. The two template callbacks above still exist there,
        /// because the template that references them is bound either way and a
        /// missing callback would fail at instantiation. See `doc/android.md`.
        #[cfg(target_os = "android")]
        #[allow(
            clippy::unused_self,
            reason = "the signature has to match the one the callbacks above call"
        )]
        fn place_call(&self, _with_video: bool) {}

        #[cfg(not(target_os = "android"))]
        fn place_call(&self, with_video: bool) {
            let Some(room) = self.room() else {
                return;
            };
            let Some(calls) = room.session().map(|session| session.calls()) else {
                return;
            };

            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    if calls.place(&room, with_video).await.is_none() {
                        toast!(imp.obj(), gettext("Could not start the call"));
                    }
                }
            ));
        }

        /// Whether to show the button that opens the pinned messages.
        ///
        /// Shown when the room has pinned something, and kept while the pinned
        /// messages are open even after the last one is unpinned — it is the
        /// only way back to the timeline, and hiding it there would strand
        /// whoever did the unpinning on the empty page.
        ///
        /// `function` for the same reason as
        /// [`Self::server_notice_button_label()`].
        #[template_callback(function)]
        fn show_pinned_button(pinned_count: u32, is_showing_pinned: bool) -> bool {
            pinned_count > 0 || is_showing_pinned
        }

        /// Set whether the pinned messages take the place of the timeline.
        fn set_is_showing_pinned(&self, is_showing_pinned: bool) {
            if self.is_showing_pinned.get() == is_showing_pinned {
                return;
            }

            self.is_showing_pinned.set(is_showing_pinned);

            if is_showing_pinned {
                // Only one list can take the place of the timeline.
                self.set_is_showing_threads(false);
            }

            self.update_view();
            self.obj().notify_is_showing_pinned();
        }

        /// Set whether the list of threads takes the place of the timeline.
        fn set_is_showing_threads(&self, is_showing_threads: bool) {
            if self.is_showing_threads.get() == is_showing_threads {
                return;
            }

            self.is_showing_threads.set(is_showing_threads);

            if is_showing_threads {
                // Only one list can take the place of the timeline.
                self.set_is_showing_pinned(false);
            }

            self.update_view();
            self.obj().notify_is_showing_threads();
        }

        /// Whether the composer should be presented.
        ///
        /// A list that takes the place of the timeline — search results, the
        /// pinned messages, the list of threads — is not something a
        /// message is sent to, so the composer goes away with the
        /// timeline.
        #[template_callback(function)]
        fn show_message_toolbar(
            is_searching: bool,
            is_showing_pinned: bool,
            is_showing_threads: bool,
        ) -> bool {
            !is_searching && !is_showing_pinned && !is_showing_threads
        }

        /// Whether the banner naming the thread view should be revealed.
        ///
        /// Not over the list of threads: that is where somebody goes to switch
        /// threads, and a banner saying they are viewing one would only
        /// confuse.
        ///
        /// `function` for the same reason as
        /// [`Self::server_notice_button_label()`].
        #[template_callback(function)]
        fn thread_banner_revealed(is_thread: bool, is_showing_threads: bool) -> bool {
            is_thread && !is_showing_threads
        }

        /// The label of the button of the server notice banner.
        ///
        /// Returns an empty string, which hides the button, when there is no
        /// contact method or when it is not one we are willing to hand to the
        /// system. The URI comes from the homeserver, and the notice itself is
        /// readable without it.
        ///
        /// `function` because this takes no `self`. Without it the macro reads
        /// the first argument from index 0 of the closure's values, and index 0
        /// is the object the expression is evaluated against — so the callback
        /// is handed a `ContentRoomHistory` where it expects a string, and
        /// panics the first time a room is opened.
        #[template_callback(function)]
        fn server_notice_button_label(admin_contact: Option<&str>) -> String {
            if admin_contact.is_some_and(is_openable_admin_contact) {
                // Translators: The administrator of the homeserver, contacted through
                // the address that the homeserver gave with a server notice.
                gettext("Contact Administrator")
            } else {
                String::new()
            }
        }

        /// Open the contact method of the administrator of the homeserver.
        #[template_callback]
        fn contact_server_administrator(&self) {
            let Some(admin_contact) = self
                .timeline
                .obj()
                .and_then(|timeline| timeline.room().server_notice_admin_contact())
            else {
                return;
            };

            if !is_openable_admin_contact(&admin_contact) {
                return;
            }

            let window = self.obj().root().and_downcast::<gtk::Window>();

            gtk::UriLauncher::new(&admin_contact).launch(
                window.as_ref(),
                gio::Cancellable::NONE,
                |result| {
                    if let Err(error) = result {
                        warn!("Could not open the contact method of the administrator: {error}");
                    }
                },
            );
        }

        /// Initialize the list view.
        fn init_listview(&self) {
            let factory = gtk::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let Some(list_item) = list_item.downcast_ref::<gtk::ListItem>() else {
                    error!("List item factory did not receive a list item: {list_item:?}");
                    return;
                };

                list_item.set_activatable(false);
                list_item.set_selectable(false);
            });
            factory.connect_bind(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, list_item| {
                    let Some(list_item) = list_item.downcast_ref::<gtk::ListItem>() else {
                        error!("List item factory did not receive a list item: {list_item:?}");
                        return;
                    };

                    imp.bind_list_item_to_item(list_item);
                }
            ));
            self.listview.set_factory(Some(&factory));

            // Needed to use the natural height of GtkPictures
            self.listview
                .set_vscroll_policy(gtk::ScrollablePolicy::Natural);

            let selection_model = gtk::NoSelection::new(Some(self.grouping_model().clone()));
            self.listview.set_model(Some(&selection_model));

            self.set_sticky(true);
            let adj = self.listview.vadjustment().unwrap();

            adj.connect_value_changed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.scroll_value_changed();
                }
            ));
            adj.connect_upper_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.scroll_max_value_changed();
                }
            ));
            adj.connect_page_size_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.scroll_max_value_changed();
                }
            ));
        }

        /// Initialize the search of the messages of the room.
        fn init_search(&self) {
            // The search bar is not the direct parent of the entry, so it must be
            // connected explicitly.
            self.search_bar.connect_entry(&*self.search_entry);

            self.search_entry.connect_search_changed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |entry| {
                    imp.search_view.set_search_term(&entry.text());
                }
            ));

            self.search_bar.connect_search_mode_enabled_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |search_bar| {
                    if !search_bar.is_search_mode() {
                        // Forget the previous search, so that reopening the search
                        // starts fresh.
                        imp.search_entry.set_text("");
                    }

                    imp.update_view();
                }
            ));

            self.search_view.connect_result_activated(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, event_id| {
                    let Ok(event_id) = EventId::parse(&event_id) else {
                        error!("Could not parse event ID of activated search result");
                        return;
                    };

                    // Close the search to show the message in the timeline.
                    imp.search_bar.set_search_mode(false);
                    imp.obj().focus_on_event(event_id);
                }
            ));

            // The entry closes the search on Esc by itself, but leaves the focus on
            // a widget that is about to be hidden; hand it to the composer instead.
            self.search_entry.connect_stop_search(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.obj().grab_focus();
                }
            ));

            // Esc belongs to the search before it belongs to the room. The session
            // view binds it to closing the room, above this widget, so with the
            // focus anywhere but the entry the first Esc threw the user out of the
            // room and left the search open for when they came back. This runs in
            // the bubble phase so that a popover or anything else inside the room
            // that answers Esc still gets it first, and the session view only sees
            // it once the search is already closed.
            let key_events = gtk::EventControllerKey::new();
            key_events.connect_key_pressed(clone!(
                #[weak(rename_to = imp)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if key != gdk::Key::Escape || !imp.search_bar.is_search_mode() {
                        return glib::Propagation::Proceed;
                    }

                    imp.search_bar.set_search_mode(false);
                    imp.obj().grab_focus();
                    glib::Propagation::Stop
                }
            ));
            self.obj().add_controller(key_events);
        }

        /// Initialize the view of the pinned messages of the room.
        fn init_pinned(&self) {
            self.pinned_view.connect_event_activated(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, event_id| {
                    let Ok(event_id) = EventId::parse(&event_id) else {
                        error!("Could not parse event ID of activated pinned message");
                        return;
                    };

                    // Close the pinned messages to show the message in the timeline.
                    imp.set_is_showing_pinned(false);
                    imp.obj().focus_on_event(event_id);
                }
            ));
        }

        /// Initialize the view of the threads of the room.
        fn init_threads(&self) {
            self.threads_view.connect_thread_activated(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, root_event_id| {
                    let Ok(root_event_id) = EventId::parse(&root_event_id) else {
                        error!("Could not parse event ID of activated thread");
                        return;
                    };

                    // Close the list of threads to show the thread.
                    imp.set_is_showing_threads(false);
                    imp.show_thread(root_event_id);
                }
            ));
        }

        /// Toggle the search of the messages of the room.
        fn toggle_search(&self) {
            let enable = !self.search_bar.is_search_mode();
            self.search_bar.set_search_mode(enable);

            if enable {
                self.search_entry.grab_focus();
            }
        }

        /// Initialize the drop target.
        fn init_drop_target(&self) {
            let target = gtk::DropTarget::new(
                gio::File::static_type(),
                gdk::DragAction::COPY | gdk::DragAction::MOVE,
            );
            // A drop of several files arrives as a list; one file still
            // arrives on its own.
            target.set_types(&[gdk::FileList::static_type(), gio::File::static_type()]);
            // The overlay covers the composer, whose text view has a drop
            // target of its own for text. Claiming the drag on the way down
            // keeps a file dropped onto the composer from landing there as
            // its path; a drag that carries no file is left alone and still
            // reaches the text view.
            target.set_propagation_phase(gtk::PropagationPhase::Capture);

            target.connect_drop(clone!(
                #[weak(rename_to = imp)]
                self,
                #[upgrade_or]
                false,
                move |_, value, _, _| {
                    if let Ok(list) = value.get::<gdk::FileList>() {
                        let files = list.files();
                        if files.is_empty() {
                            return false;
                        }
                        spawn!(async move {
                            imp.message_toolbar.send_files(files).await;
                        });
                        return true;
                    }

                    match value.get::<gio::File>() {
                        Ok(file) => {
                            spawn!(async move {
                                imp.message_toolbar.send_file(file).await;
                            });
                            true
                        }
                        Err(error) => {
                            warn!("Could not get file from drop: {error:?}");
                            toast!(imp.obj(), gettext("Error getting file from drop"));

                            false
                        }
                    }
                }
            ));

            self.drag_overlay.set_drop_target(target);
        }

        /// Disconnect all the signals.
        fn disconnect_all(&self) {
            if let Some(room) = self.room() {
                if let Some(handler) = self.room_handler.take() {
                    room.disconnect(handler);
                }
                for handler in self.call_handlers.take() {
                    room.disconnect(handler);
                }

                let permissions = room.permissions();
                for handler in self.permissions_handlers.take() {
                    permissions.disconnect(handler);
                }

                if let Some(handler) = self.membership_handler.take() {
                    room.own_member().disconnect(handler);
                }
                if let Some(handler) = self.join_rule_handler.take() {
                    room.join_rule().disconnect(handler);
                }
            }

            self.room_members.take();

            for abort_handle in self.knock_requests_aborts.take() {
                abort_handle.abort();
            }
            self.knock_requests.take();

            self.timeline.disconnect_signals();
        }

        /// Set the timeline currently displayed.
        #[allow(clippy::too_many_lines)]
        fn set_timeline(&self, timeline: Option<Timeline>) {
            if self.timeline.obj() == timeline {
                return;
            }

            // A search only applies to the room it was started in, so leave it when
            // another room is opened.
            let new_room = timeline.as_ref().map(Timeline::room);
            if self.room() != new_room {
                self.search_bar.set_search_mode(false);
            }

            self.disconnect_all();
            self.clear_highlight();
            if let Some(source_id) = self.scroll_timeout.take() {
                source_id.remove();
            }
            if let Some(source_id) = self.read_timeout.take() {
                source_id.remove();
            }

            if let Some(timeline) = timeline {
                let room = timeline.room();

                // The number under a thread's root is the homeserver's,
                // asked for when the room is opened.
                room.core().thread_counts().keep_fresh();

                // Keep a strong reference to the members list before changing the model, so all
                // events use the same list.
                let room_members = room.get_or_create_members();

                self.room_members.replace(Some(room_members));

                spawn!(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    async move {
                        imp.watch_knock_requests().await;
                    }
                ));

                let membership_handler = room.own_member().connect_membership_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_room_menu();
                    }
                ));
                self.membership_handler.replace(Some(membership_handler));

                let join_rule_handler = room.join_rule().connect_we_can_join_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_room_menu();
                    }
                ));
                self.join_rule_handler.replace(Some(join_rule_handler));

                let can_invite_handler = room.permissions().connect_can_invite_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_invite_action();
                    }
                ));
                let changed_handler = room.permissions().connect_changed(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_pending_knocks();
                        imp.update_call_buttons();
                    }
                ));
                self.permissions_handlers
                    .replace(vec![can_invite_handler, changed_handler]);

                let is_direct_handler = room.connect_is_direct_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_invite_action();
                        imp.update_call_buttons();
                    }
                ));
                let members_count_handler = room.connect_joined_members_count_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_call_buttons();
                    }
                ));

                self.room_handler.replace(Some(is_direct_handler));
                self.call_handlers.replace(vec![members_count_handler]);

                let empty_handler = timeline.connect_is_empty_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_view();
                        imp.scroll_to_focused_event_if_needed();
                        imp.scroll_to_highlighted_event_if_needed();
                    }
                ));

                let state_handler = timeline.connect_state_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |timeline| {
                        imp.update_view();

                        // Always test if we need to load more when the timeline is ready.
                        // This is mostly to make sure that we load events if the timeline was not
                        // initialized when the room was opened.
                        if timeline.state() == LoadingState::Ready {
                            imp.load_more_events_if_needed();
                            imp.scroll_to_focused_event_if_needed();
                            imp.scroll_to_highlighted_event_if_needed();
                        } else if timeline.state() == LoadingState::Error && timeline.is_focused() {
                            // The focused timeline could not be loaded and its error page
                            // has no way back, so return to the live timeline.
                            toast!(imp.obj(), gettext("Could not load the message"));
                            imp.obj().return_to_live();
                        }
                    }
                ));

                self.timeline
                    .set(timeline.clone(), vec![empty_handler, state_handler]);

                timeline.remove_empty_typing_row();
                self.grouping_model().set_model(Some(timeline.items()));

                self.search_view.set_room(Some(room.clone()));
                self.pinned_view.set_room(Some(room.clone()));
                self.threads_view.set_room(Some(room.clone()));

                if timeline.is_focused() {
                    // The bottom of a focused timeline is not the present, so we must not
                    // stick to it, and the scroll button returns to the live timeline
                    // instead of scrolling down.
                    self.focused_scroll_done.set(false);
                    self.focused_scroll_landed.set(false);
                    self.set_sticky(false);
                    self.update_scroll_btn();
                    self.scroll_to_focused_event_if_needed();
                } else {
                    self.trigger_read_receipts_update();
                    self.scroll_down();
                }
            } else {
                self.grouping_model().set_model(None::<gio::ListModel>);
                self.search_view.set_room(None::<Room>);
                self.pinned_view.set_room(None::<Room>);
                self.threads_view.set_room(None::<Room>);
            }

            // A room is not left showing the pinned messages or the threads of
            // the last one.
            self.set_is_showing_pinned(false);
            self.set_is_showing_threads(false);

            self.update_view();
            self.load_more_events_if_needed();
            self.update_room_menu();
            self.update_invite_action();
            self.update_pending_knocks();
            self.update_call_buttons();

            self.obj().notify_timeline();
        }

        /// The room of the current timeline, if any.
        pub(super) fn room(&self) -> Option<Room> {
            self.timeline.obj().map(|timeline| timeline.room())
        }

        /// The `GroupingListModel` used in the list view.
        fn grouping_model(&self) -> &GroupingListModel {
            self.grouping_model.get_or_init(|| {
                GroupingListModel::new(|lhs, rhs| {
                    lhs.downcast_ref::<Event>()
                        .is_some_and(Event::is_state_group_event)
                        && rhs
                            .downcast_ref::<Event>()
                            .is_some_and(Event::is_state_group_event)
                })
            })
        }

        /// Bind the given `GtkListItem` to its item.
        fn bind_list_item_to_item(&self, list_item: &gtk::ListItem) {
            let Some(item) = list_item.item() else {
                error!("List item does not have an item",);
                list_item.set_child(None::<&gtk::Widget>);
                return;
            };

            if let Some(event) = item.downcast_ref::<Event>() {
                let child = list_item.child_or_else::<EventRow>(|| EventRow::new(&self.obj()));
                child.set_event(Some(event.clone()));

                // Rows are recycled, so this must be set for every row.
                child.set_is_focused_event(self.is_target_event(event));
            } else if let Some(virtual_item) = item.downcast_ref::<VirtualItem>() {
                set_virtual_item_child(list_item, virtual_item);
            } else if let Some(group) = item.downcast_ref::<GroupingListGroup>() {
                let child = list_item.child_or_default::<StateGroupRow>();
                child.set_group(Some(group.clone()));
            } else {
                error!("Could not build widget for unsupported room history item: {item:?}");
            }
        }

        /// Handle when the scroll value changed.
        fn scroll_value_changed(&self) {
            let is_at_bottom = self.is_at_bottom();

            if self.is_auto_scrolling.get() && !is_at_bottom {
                // Force to scroll to the very bottom.
                self.scrolled_window
                    .emit_scroll_child(gtk::ScrollType::End, false);
            } else {
                self.set_is_auto_scrolling(false);
                // The bottom of a focused timeline is not the newest message, so never
                // stick to it. Nor while an event is being shown: see
                // `can_stick_to_bottom()`.
                self.set_sticky(is_at_bottom && self.can_stick_to_bottom());
                self.update_scroll_btn();

                // Remove the typing row if the user scrolls up.
                if !is_at_bottom && let Some(timeline) = self.timeline.obj() {
                    timeline.remove_empty_typing_row();
                }

                self.trigger_read_receipts_update();
                self.load_more_events_if_needed();
            }
        }

        /// Handle when the maximum scroll value changed.
        fn scroll_max_value_changed(&self) {
            if self.is_auto_scrolling.get() {
                // We are handling it.
                return;
            }

            if self.is_sticky.get() && self.can_stick_to_bottom() {
                self.scroll_down();
            } else {
                self.update_scroll_btn();
            }

            self.load_more_events_if_needed();
        }

        /// Whether the history may follow its bottom at all right now.
        ///
        /// Not in a timeline focused on an event, whose bottom is not the
        /// present. And not while an event of the live timeline is being
        /// shown: the history is scrolled to that event from where it was,
        /// which is usually the bottom, and it was sticking there. Closing
        /// the search or the list of pinned messages to show the event maps
        /// the list again, which changes the adjustment, which a history
        /// that sticks answers by scrolling back down -- after the scroll to
        /// the event, so that the click on a search result closed the search
        /// and went nowhere.
        fn can_stick_to_bottom(&self) -> bool {
            !self.is_focused() && self.highlighted_event_id.borrow().is_none()
        }

        /// Set whether the room history should stick to the newest message in
        /// the timeline.
        pub(super) fn set_sticky(&self, is_sticky: bool) {
            if self.is_sticky.get() == is_sticky {
                return;
            }

            self.is_sticky.set(is_sticky);
            self.obj().notify_is_sticky();
        }

        /// Set whether the current room history scrolling is automatic.
        fn set_is_auto_scrolling(&self, is_auto: bool) {
            if self.is_auto_scrolling.get() == is_auto {
                return;
            }

            self.is_auto_scrolling.set(is_auto);
        }

        /// Scroll to the bottom of the timeline.
        #[template_callback]
        fn scroll_down(&self) {
            if self.is_at_bottom() {
                // Nothing to do.
                return;
            }

            self.set_is_auto_scrolling(true);

            let n_items = self.grouping_model().n_items();

            if n_items > 0 {
                // Wait until the next tick, to make sure that the GtkListView has created the
                // item before focusing it.
                glib::idle_add_local_once(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move || {
                        if !imp.is_auto_scrolling.get() {
                            // Something else took the history elsewhere in
                            // the meantime: an event to show.
                            return;
                        }

                        // Counted again: the room may have been changed
                        // for one with fewer items since this was queued,
                        // and GTK logs a critical for a row that is not
                        // there.
                        let n_items = imp.grouping_model().n_items();
                        if n_items > 0 {
                            imp.listview
                                .scroll_to(n_items - 1, gtk::ListScrollFlags::FOCUS, None);
                        }
                    }
                ));
            }
        }

        /// Whether the list view is scrolled at the bottom.
        pub(super) fn is_at_bottom(&self) -> bool {
            let adj = self
                .listview
                .vadjustment()
                .expect("GtkListView has a vadjustment");
            is_scrolled_to_bottom(adj.value(), adj.page_size(), adj.upper())
        }

        /// Update the visibility of the scroll button.
        fn update_scroll_btn(&self) {
            // In focused mode the button returns to the live timeline, so it is always
            // useful, wherever we are scrolled.
            let is_focused = self.is_focused();
            let reveal = is_focused || !self.is_at_bottom();

            if reveal {
                // Show the revealer so we can reveal the button.
                self.scroll_btn_revealer.set_visible(true);
                self.update_scroll_btn_content(is_focused);
            }

            self.scroll_btn_revealer.set_reveal_child(reveal);
        }

        /// Update the content of the scroll button.
        ///
        /// Leaving a focused timeline is not a common action, so the button
        /// says what it does rather than relying on an icon alone.
        fn update_scroll_btn_content(&self, is_focused: bool) {
            let has_label = self
                .scroll_btn
                .child()
                .is_some_and(|child| child.is::<adw::ButtonContent>());

            if has_label == is_focused {
                // The button is already in the proper state, and this is called for
                // every scroll event.
                return;
            }

            if is_focused {
                let content = adw::ButtonContent::builder()
                    .icon_name("go-last-symbolic")
                    .label(gettext("Back to Latest"))
                    .build();
                self.scroll_btn.set_child(Some(&content));
                self.scroll_btn.remove_css_class("circular");
                self.scroll_btn.add_css_class("pill");
                self.scroll_btn
                    .set_tooltip_text(Some(&gettext("Go back to the latest messages")));
            } else {
                self.scroll_btn.set_icon_name("go-bottom-symbolic");
                self.scroll_btn.remove_css_class("pill");
                self.scroll_btn.add_css_class("circular");
                self.scroll_btn
                    .set_tooltip_text(Some(&gettext("Scroll to Bottom")));
            }
        }

        /// Whether the timeline currently displayed is focused on an event.
        fn is_focused(&self) -> bool {
            self.timeline
                .obj()
                .is_some_and(|timeline| timeline.is_focused())
        }

        /// Show the thread rooted at the event with the given ID.
        pub(super) fn show_thread(&self, root_event_id: OwnedEventId) {
            let Some(room) = self.room() else {
                return;
            };

            if self
                .timeline
                .obj()
                .is_some_and(|timeline| timeline.thread_root().as_ref() == Some(&root_event_id))
            {
                // We are already showing that thread.
                return;
            }

            self.obj()
                .set_timeline(Some(Timeline::new_threaded(&room, root_event_id)));
        }

        /// Leave the thread view and show the live timeline again.
        #[template_callback]
        fn leave_thread(&self) {
            self.obj().return_to_live();
        }

        /// The timeline messages are composed into.
        ///
        /// A thread timeline receives its own local echoes and scopes what is
        /// sent to the thread, so it is composed into directly. Any other
        /// timeline defers to the room's live timeline: a focused timeline
        /// never receives local echoes, so a message sent through it would not
        /// appear.
        ///
        /// `function` for the same reason as
        /// [`Self::server_notice_button_label()`].
        #[template_callback(function)]
        fn compose_timeline(timeline: Option<Timeline>) -> Option<Timeline> {
            timeline.map(|timeline| {
                if timeline.is_thread() {
                    timeline
                } else {
                    timeline.room().live_timeline()
                }
            })
        }

        /// Handle a click on the scroll button.
        #[template_callback]
        fn scroll_btn_clicked(&self) {
            if self.is_focused() {
                self.obj().return_to_live();
            } else {
                self.scroll_down();
            }
        }

        /// Scroll to the focused event of the current timeline, if it has not
        /// been done already.
        fn scroll_to_focused_event_if_needed(&self) {
            if self.focused_scroll_done.get() {
                return;
            }

            let Some(timeline) = self.timeline.obj() else {
                return;
            };
            let Some(event_id) = timeline.focused_event_id() else {
                return;
            };
            if timeline.is_empty() {
                // Wait until the events are loaded.
                return;
            }

            self.focused_scroll_done.set(true);

            // Wait until the next tick, to make sure that the GtkListView has created the
            // item before scrolling to it.
            glib::idle_add_local_once(clone!(
                #[weak(rename_to = imp)]
                self,
                move || {
                    imp.scroll_to_event(&TimelineEventItemId::EventId(event_id));
                    imp.wait_for_focused_scroll_to_land(timeline);
                }
            ));
        }

        /// Open the automatic loading of the given focused timeline once the
        /// scroll to its event has been laid out.
        ///
        /// The scroll asks the list for a new position; the list gives it
        /// during the layout of its next frame. A tick callback runs at the
        /// start of that frame, and an idle source is dispatched only once
        /// the frame is done, so the position is there when it runs. The
        /// timeline is checked again then, as another one may have taken its
        /// place in the meantime, with a jump of its own to wait for.
        fn wait_for_focused_scroll_to_land(&self, timeline: Timeline) {
            self.listview.add_tick_callback(clone!(
                #[weak(rename_to = imp)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |_, _| {
                    glib::idle_add_local_once(clone!(
                        #[weak]
                        imp,
                        #[strong]
                        timeline,
                        move || {
                            if imp.timeline.obj().as_ref() != Some(&timeline) {
                                return;
                            }

                            imp.focused_scroll_landed.set(true);
                            imp.load_more_events_if_needed();
                        }
                    ));

                    glib::ControlFlow::Break
                }
            ));
        }

        /// The event the timeline is pointed at, whether by a focused
        /// timeline or by a highlight on the live one.
        fn target_event_id(&self) -> Option<OwnedEventId> {
            // The highlight first: in a timeline focused on one event, a row
            // can still point at another.
            self.highlighted_event_id.borrow().clone().or_else(|| {
                self.timeline
                    .obj()
                    .and_then(|timeline| timeline.focused_event_id())
            })
        }

        /// Whether the given event is the one the timeline is pointed at.
        fn is_target_event(&self, event: &Event) -> bool {
            self.target_event_id().is_some_and(|event_id| {
                event.matches_identifier(&TimelineEventItemId::EventId(event_id))
            })
        }

        /// Update the highlight of the rows that are built.
        ///
        /// Binding a row picks the highlight up on its own; this is for the
        /// rows that are already on screen when it is set or cleared.
        fn update_target_event_rows(&self) {
            let mut child = self.listview.first_child();

            while let Some(widget) = child {
                if let Some(row) = widget.first_child().and_downcast::<EventRow>()
                    && let Some(event) = row.event()
                {
                    row.set_is_focused_event(self.is_target_event(&event));
                }

                child = widget.next_sibling();
            }
        }

        /// Scroll to the highlighted event of the live timeline, once it is
        /// loaded.
        fn scroll_to_highlighted_event_if_needed(&self) {
            if self.highlight_scroll_done.get() {
                return;
            }

            let Some(event_id) = self.highlighted_event_id.borrow().clone() else {
                return;
            };
            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            let key = TimelineEventItemId::EventId(event_id);
            if !timeline.has_event(&key) {
                if !timeline.is_empty() && timeline.state() == LoadingState::Ready {
                    // The timeline is loaded and the event is not in it, so it
                    // is old enough to need one of its own. The timeout is
                    // only for a timeline that never becomes ready at all.
                    self.give_up_on_highlight();
                }

                // Otherwise wait until it is loaded.
                return;
            }

            self.highlight_scroll_done.set(true);
            if let Some(source_id) = self.highlight_timeout.take() {
                source_id.remove();
            }

            // Wait until the next tick, to make sure that the GtkListView has created the
            // item before scrolling to it.
            glib::idle_add_local_once(clone!(
                #[weak(rename_to = imp)]
                self,
                move || {
                    imp.scroll_to_event(&key);
                    imp.update_target_event_rows();
                    imp.arm_unhighlight();
                }
            ));
        }

        /// Show the given event of the live timeline, rather than building a
        /// timeline focused on it.
        ///
        /// `wait` means the event was not found yet and the timeline is still
        /// loading, so it is worth waiting for.
        pub(super) fn highlight_event(
            &self,
            timeline: &Timeline,
            event_id: OwnedEventId,
            wait: bool,
        ) {
            if self.timeline.obj().as_ref() != Some(timeline) {
                self.obj().set_timeline(Some(timeline.clone()));
            }

            self.clear_highlight();
            self.highlighted_event_id.replace(Some(event_id));
            self.highlight_scroll_done.set(false);

            // The history goes to the event now, not to its bottom: see
            // `can_stick_to_bottom()`.
            self.set_is_auto_scrolling(false);
            self.set_sticky(false);

            if wait {
                let source_id = glib::timeout_add_seconds_local_once(
                    HIGHLIGHT_WAIT_SECONDS,
                    clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move || {
                            imp.give_up_on_highlight();
                        }
                    ),
                );
                self.highlight_timeout.replace(Some(source_id));
            }

            self.scroll_to_highlighted_event_if_needed();
            self.update_target_event_rows();
        }

        /// Show the event with the given ID, for a row of the history that
        /// points at it: the quote of a reply.
        ///
        /// A thread and a timeline focused on an event are not the room's
        /// live timeline, and what a row of theirs points at is usually
        /// beside it: when the timeline on screen holds the event it is
        /// shown there, rather than by leaving for the live timeline.
        /// Everything else is [`RoomHistory::focus_on_event()`], which is
        /// what a link to an event does.
        fn show_event_from_row(&self, event_id: OwnedEventId) {
            if let Some(timeline) = self.timeline.obj().filter(|timeline| {
                (timeline.is_thread() || timeline.is_focused())
                    && timeline.has_event(&TimelineEventItemId::EventId(event_id.clone()))
            }) {
                self.highlight_event(&timeline, event_id, false);
                return;
            }

            self.obj().focus_on_event(event_id);
        }

        /// Stop highlighting an event, after a moment of it being highlighted.
        fn arm_unhighlight(&self) {
            if let Some(source_id) = self.unhighlight_timeout.take() {
                source_id.remove();
            }

            let source_id = glib::timeout_add_seconds_local_once(
                HIGHLIGHT_SECONDS,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move || {
                        imp.unhighlight_timeout.take();
                        imp.highlighted_event_id.take();
                        imp.update_target_event_rows();
                        imp.restore_sticky();
                    }
                ),
            );
            self.unhighlight_timeout.replace(Some(source_id));
        }

        /// Give up waiting for the highlighted event to load, and focus a
        /// timeline on it instead.
        fn give_up_on_highlight(&self) {
            self.highlight_timeout.take();

            let Some(event_id) = self.highlighted_event_id.take() else {
                return;
            };
            let Some(room) = self.room() else {
                return;
            };

            self.highlight_scroll_done.set(true);
            self.obj()
                .set_timeline(Some(Timeline::new_focused(&room, event_id)));
        }

        /// Forget the highlighted event and the timeouts around it.
        pub(super) fn clear_highlight(&self) {
            if let Some(source_id) = self.highlight_timeout.take() {
                source_id.remove();
            }
            if let Some(source_id) = self.unhighlight_timeout.take() {
                source_id.remove();
            }

            self.highlight_scroll_done.set(false);

            if self.highlighted_event_id.take().is_some() {
                self.update_target_event_rows();
                self.restore_sticky();
            }
        }

        /// Stick to the bottom of the history again if that is where it is,
        /// once the event that was being shown is not anymore.
        ///
        /// While it was, nothing stuck; and nothing says so again until the
        /// next scroll, so an event shown at the very bottom would leave
        /// the history not following new messages.
        fn restore_sticky(&self) {
            self.set_sticky(self.is_at_bottom() && self.can_stick_to_bottom());
        }

        /// Update the room menu for the current state.
        fn update_room_menu(&self) {
            let Some(room) = self.room() else {
                self.room_menu.set_visible(false);
                return;
            };

            let obj = self.obj();
            let membership = room.own_member().membership();
            obj.action_set_enabled("room-history.leave", membership == Membership::Join);
            obj.action_set_enabled(
                "room-history.join",
                membership == Membership::Leave && room.join_rule().we_can_join(),
            );
            obj.action_set_enabled(
                "room-history.forget",
                matches!(membership, Membership::Leave | Membership::Ban),
            );

            self.room_menu.set_visible(true);
        }

        /// Update the view for the current state.
        fn update_view(&self) {
            if self.search_bar.is_search_mode() {
                // The search results take the place of the timeline.
                self.stack.set_visible_child_name("search");
                return;
            }

            if self.is_showing_pinned.get() {
                // So do the pinned messages.
                self.stack.set_visible_child_name("pinned");
                return;
            }

            if self.is_showing_threads.get() {
                // And the list of threads.
                self.stack.set_visible_child_name("threads");
                return;
            }

            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            let visible_child_name = if timeline.is_empty() {
                if timeline.state() == LoadingState::Error {
                    "error"
                } else {
                    "loading"
                }
            } else {
                "content"
            };
            self.stack.set_visible_child_name(visible_child_name);
        }

        /// Whether we need to load more events at the start of the timeline.
        fn needs_more_events_at_the_start(&self) -> bool {
            if self.is_focused() {
                if !self.focused_scroll_landed.get() {
                    // The events around the focused one come with the timeline, and
                    // the view is at its top until the jump to it lands, so nothing
                    // it says about the scroll position is worth loading for yet.
                    return false;
                }
            } else if self.grouping_model().n_items() == 0 {
                // We definitely want events if the history is empty.
                return true;
            }

            // Load more messages when the user gets close to the top of the known room
            // history. Use the page size twice to detect if the user gets close to
            // the top.
            let adj = self
                .listview
                .vadjustment()
                .expect("GtkListView has a vadjustment");
            adj.value() < adj.page_size() * 2.0
        }

        /// Whether we need to load more events at the end of the timeline.
        fn needs_more_events_at_the_end(&self) -> bool {
            if !self.is_focused() {
                // The live timeline is already at the end of the room's history.
                return false;
            }

            if !self.focused_scroll_landed.get() {
                // The initial events are loaded with the timeline, and the scroll
                // position means nothing until the jump to the focused event lands.
                return false;
            }

            // Load more messages when the user gets close to the bottom of the known
            // room history. Use the page size twice to detect if the user gets close to
            // the bottom.
            let adj = self
                .listview
                .vadjustment()
                .expect("GtkListView has a vadjustment");
            adj.value() + adj.page_size() * 2.0 >= adj.upper()
        }

        /// Load more events in the history if needed.
        fn load_more_events_if_needed(&self) {
            if self.needs_more_events_at_the_start() {
                self.load_more_events_at_the_start();
            }
            if self.needs_more_events_at_the_end() {
                self.load_more_events_at_the_end();
            }
        }

        /// Load more events at the end of the history.
        fn load_more_events_at_the_end(&self) {
            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            let batches = Cell::new(0);
            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    timeline
                        .paginate_forwards(clone!(
                            #[weak]
                            imp,
                            #[upgrade_or]
                            ControlFlow::Break(()),
                            move || {
                                batches.set(batches.get() + 1);
                                if batches.get() < MAX_AUTO_LOAD_BATCHES
                                    && imp.needs_more_events_at_the_end()
                                {
                                    ControlFlow::Continue(())
                                } else {
                                    ControlFlow::Break(())
                                }
                            }
                        ))
                        .await;
                }
            ));
        }

        /// Load more events at the beginning of the history.
        fn load_more_events_at_the_start(&self) {
            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            let batches = Cell::new(0);
            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    timeline
                        .paginate_backwards(clone!(
                            #[weak]
                            imp,
                            #[upgrade_or]
                            ControlFlow::Break(()),
                            move || {
                                batches.set(batches.get() + 1);
                                if batches.get() < MAX_AUTO_LOAD_BATCHES
                                    && imp.needs_more_events_at_the_start()
                                {
                                    ControlFlow::Continue(())
                                } else {
                                    ControlFlow::Break(())
                                }
                            }
                        ))
                        .await;
                }
            ));
        }

        /// Load more events in the history, regardless of if we need them.
        ///
        /// This should only be used to try to fix timeline loading errors.
        #[template_callback]
        fn load_more_events(&self) {
            self.load_more_events_at_the_start();
        }

        /// Scroll to the event with the given identifier.
        fn scroll_to_event(&self, key: &TimelineEventItemId) {
            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            let Some(pos) = timeline
                .find_event_position(key)
                .and_then(|pos| u32::try_from(pos).ok())
            else {
                return;
            };

            // The list view is bound to the grouping model, which can merge several
            // items of the timeline into a single row, so the positions differ.
            let Some(index) = self.grouping_model().index_for_model_position(pos) else {
                return;
            };

            self.listview
                .scroll_to(index, gtk::ListScrollFlags::FOCUS, None);
            self.clear_scroll_btn_after_scroll();
        }

        /// Keep the row that was just scrolled to clear of the button that
        /// lies over the bottom of the history.
        ///
        /// `GtkListView` scrolls no further than it has to, so a row that was
        /// below the view lands flush with its bottom edge -- under _Back to
        /// Latest_, which is drawn over exactly that corner whenever there is
        /// somewhere to go back to. The list view has no way to ask for a
        /// margin, so the row is nudged up once it has been placed: the first
        /// frame after the scroll does the layout, the second can measure it.
        ///
        /// A timeline that was just focused on the event often has nothing
        /// under it yet, and so nowhere to scroll to; what comes after the
        /// event is loaded a moment later. So the nudge is tried again for a
        /// little while, for as long as the row is still sitting in that
        /// corner.
        fn clear_scroll_btn_after_scroll(&self) {
            if let Some(source_id) = self.scroll_btn_nudge_source.take() {
                source_id.remove();
            }

            let frames = Cell::new(0_u8);
            self.listview.add_tick_callback(clone!(
                #[weak(rename_to = imp)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |_, _| {
                    if frames.get() == 0 {
                        frames.set(1);
                        return glib::ControlFlow::Continue;
                    }

                    if imp.nudge_focused_row_above_scroll_btn() {
                        imp.retry_scroll_btn_nudge();
                    }

                    glib::ControlFlow::Break
                }
            ));
        }

        /// Try the nudge again every so often, until it has nothing left to do
        /// or has been tried enough.
        fn retry_scroll_btn_nudge(&self) {
            let tries = Cell::new(0_u8);
            let source_id = glib::timeout_add_local(
                SCROLL_BTN_NUDGE_INTERVAL,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        tries.set(tries.get() + 1);

                        if imp.nudge_focused_row_above_scroll_btn()
                            && tries.get() < SCROLL_BTN_NUDGE_TRIES
                        {
                            return glib::ControlFlow::Continue;
                        }

                        imp.scroll_btn_nudge_source.take();
                        glib::ControlFlow::Break
                    }
                ),
            );
            self.scroll_btn_nudge_source.replace(Some(source_id));
        }

        /// Scroll down by as much as it takes for the focused row to end above
        /// the scroll button, without pushing its top out of the view.
        ///
        /// Returns whether the row is still under the button afterwards,
        /// which is to say that there was not enough below it to scroll to.
        fn nudge_focused_row_above_scroll_btn(&self) -> bool {
            let Some(row) = self.listview.focus_child() else {
                return false;
            };
            let Some(bounds) = row.compute_bounds(&*self.scrolled_window) else {
                return false;
            };

            // The button, its margin under it, and as much again over it.
            let clearance = self.scroll_btn_revealer.height().max(SCROLL_BTN_MIN_HEIGHT)
                + 2 * SCROLL_BTN_MARGIN;
            let height = self.scrolled_window.height() as f32;
            let bottom = bounds.y() + bounds.height();

            if bottom > height + 1.0 {
                // The row is not where the scroll put it anymore: somebody
                // scrolled, and it is theirs to place now.
                return false;
            }

            let overlap = bottom - (height - clearance as f32);
            let shift = f64::from(overlap.min(bounds.y()));

            if shift <= 0.0 {
                return false;
            }

            let adj = self.scrolled_window.vadjustment();
            let room = (adj.upper() - adj.page_size() - adj.value()).max(0.0);
            adj.set_value(adj.value() + shift.min(room));

            room < shift
        }

        /// The ancestor window of the room history.
        fn parent_window(&self) -> Option<Window> {
            self.obj().root().and_downcast()
        }

        /// Disconnect the handlers watching the window, if any are connected.
        ///
        /// Disconnects from the window they were actually connected to
        /// (`watched_window`), not from `parent_window()`: the root can have
        /// changed, or gone away entirely, since they were connected.
        fn disconnect_window_handlers(&self) {
            let Some(window) = self.watched_window.take() else {
                return;
            };

            if let Some(handler) = self.window_active_handler.take() {
                window.disconnect(handler);
            }
            if let Some(handler) = self.window_dialog_handler.take() {
                window.disconnect(handler);
            }
        }

        /// Whether the room history is active.
        ///
        /// It means that the ancestor window is active with no dialog over it
        /// — a room's details, its media history — and the room history is
        /// mapped. A dialog leaves the history mapped and the window active,
        /// so without this a message arriving while the media history is
        /// open would be marked read unseen.
        fn is_active(&self) -> bool {
            self.parent_window().is_some_and(|window| {
                window.is_active()
                    && window
                        .dynamic_cast_ref::<adw::ApplicationWindow>()
                        .is_none_or(|window| window.visible_dialog().is_none())
            }) && self.obj().is_mapped()
        }

        /// Trigger the process to update read receipts.
        fn trigger_read_receipts_update(&self) {
            let Some(timeline) = self.timeline.obj() else {
                return;
            };

            if timeline.is_focused() {
                // A focused timeline shows old messages, sending a read receipt for them
                // would move the read marker backwards or mark the room as fully read.
                return;
            }

            if !timeline.is_empty() {
                if let Some(source_id) = self.scroll_timeout.take() {
                    source_id.remove();
                }
                if let Some(source_id) = self.read_timeout.take() {
                    source_id.remove();
                }

                if !self.is_active() {
                    return;
                }

                // Only send read receipt when scrolling stopped.
                self.scroll_timeout
                    .replace(Some(glib::timeout_add_local_once(
                        SCROLL_TIMEOUT,
                        clone!(
                            #[weak(rename_to = imp)]
                            self,
                            move || {
                                imp.update_read_receipts();
                            }
                        ),
                    )));
            }
        }

        /// Update the read receipts.
        fn update_read_receipts(&self) {
            self.scroll_timeout.take();

            if let Some(source_id) = self.read_timeout.take() {
                source_id.remove();
            }

            if !self.is_active() {
                return;
            }

            self.read_timeout.replace(Some(glib::timeout_add_local_once(
                READ_TIMEOUT,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move || {
                        imp.update_read_marker();
                    }
                ),
            )));

            let Some(position) = self.receipt_position() else {
                return;
            };

            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    let Some(timeline) = imp.timeline.obj() else {
                        return;
                    };
                    // Sent through the displayed timeline, so that reading a
                    // thread moves the thread's receipt rather than the
                    // room's.
                    timeline.send_receipt(ReceiptType::Read, position).await;
                }
            ));
        }

        /// Update the read marker.
        fn update_read_marker(&self) {
            self.read_timeout.take();

            if !self.is_active() {
                return;
            }

            if self
                .timeline
                .obj()
                .is_some_and(|timeline| timeline.is_thread())
            {
                // The fully-read marker belongs to the room, and a thread
                // event may sit far back in the room's own order: moving the
                // marker there would rewind it.
                return;
            }

            let Some(position) = self.receipt_position() else {
                return;
            };

            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    let Some(room) = imp.room() else { return };
                    room.send_receipt(ReceiptType::FullyRead, position).await;
                }
            ));
        }

        /// The position where a receipt should point to.
        fn receipt_position(&self) -> Option<ReceiptPosition> {
            let position = if self.is_at_bottom() {
                ReceiptPosition::End
            } else {
                ReceiptPosition::Event(self.last_visible_event_id()?)
            };

            Some(position)
        }

        /// Get the ID of the last visible event in the room history.
        fn last_visible_event_id(&self) -> Option<OwnedEventId> {
            let listview = &*self.listview;
            let mut child = listview.last_child();
            // The visible part of the listview spans between 0 and max.
            let max = listview.height() as f32;

            while let Some(item) = child {
                // Vertical position of the top of the item.
                let top_pos = item
                    .compute_point(listview, &graphene::Point::new(0.0, 0.0))
                    .unwrap()
                    .y();
                // Vertical position of the bottom of the item.
                let bottom_pos = item
                    .compute_point(listview, &graphene::Point::new(0.0, item.height() as f32))
                    .unwrap()
                    .y();

                let top_in_view = top_pos > 0.0 && top_pos <= max;
                let bottom_in_view = bottom_pos > 0.0 && bottom_pos <= max;
                // If a message is too big and takes more space than the current view.
                let content_in_view = top_pos <= max && bottom_pos > 0.0;
                if (top_in_view || bottom_in_view || content_in_view)
                    && let Some(event_id) = item
                        .first_child()
                        .and_downcast::<EventRow>()
                        .and_then(|row| row.event())
                        .and_then(|event| event.event_id())
                {
                    return Some(event_id);
                }

                child = item.prev_sibling();
            }

            None
        }

        /// Leave the room.
        async fn leave(&self) {
            let Some(room) = self.room() else {
                return;
            };

            if confirm_leave_room_dialog(&room, &*self.obj())
                .await
                .is_none()
            {
                return;
            }

            if let Err(error) = room.change_category(TargetRoomCategory::Left).await {
                if is_cannot_leave_server_notice_room(&error) {
                    toast!(
                        self.obj(),
                        gettext("Your homeserver does not allow leaving its server notices room",)
                    );
                } else {
                    toast!(
                        self.obj(),
                        gettext(
                            // Translators: Do NOT translate the content between '{' and '}', this is a variable name.
                            "Could not leave {room}",
                        ),
                        @room,
                    );
                }
            }
        }

        /// Report the room to the administrator of our homeserver.
        async fn report(&self) {
            let Some(room) = self.room() else {
                return;
            };
            let obj = self.obj();

            let Some(reason) = confirm_report_room_dialog(&room, &*obj).await else {
                return;
            };

            if room.report(reason).await.is_err() {
                toast!(
                    obj,
                    gettext(
                        // Translators: Do NOT translate the content between '{' and '}', this is a variable name.
                        "Could not report {room}",
                    ),
                    @room,
                );
            } else {
                toast!(obj, gettext("Report sent"));
            }
        }

        /// Join the room.
        async fn join(&self) {
            let Some(room) = self.room() else {
                return;
            };

            if room
                .change_category(TargetRoomCategory::Normal)
                .await
                .is_err()
            {
                toast!(
                    self.obj(),
                    gettext(
                        // Translators: Do NOT translate the content between '{' and '}', this is a
                        // variable name.
                        "Could not join {room}",
                    ),
                    @room,
                );
            }
        }

        /// Forget the room.
        async fn forget(&self) {
            let Some(room) = self.room() else {
                return;
            };

            if room.forget().await.is_err() {
                toast!(
                    self.obj(),
                    // Translators: Do NOT translate the content between '{' and '}', this is a variable name.
                    gettext("Could not forget {room}"),
                    @room,
                );
            }
        }

        // Update the invite action according to the current state.
        fn update_invite_action(&self) {
            let Some(room) = self.room() else {
                return;
            };

            // Enable the invite action when we can invite but it is not a direct room.
            let can_invite = !room.is_direct() && room.permissions().can_invite();

            self.obj()
                .action_set_enabled("room-history.invite-members", can_invite);
        }

        /// Watch the knock requests of the current room.
        ///
        /// The SDK's subscription folds the member events and the list of
        /// already-seen requests into one stream, which is what lets the
        /// banner stay quiet about a knock already reviewed on this device —
        /// the seen list lives in the SDK's local store.
        async fn watch_knock_requests(&self) {
            let Some(room) = self.room() else {
                return;
            };

            let matrix_room = room.matrix_room().clone();
            let handle =
                spawn_tokio!(async move { matrix_room.subscribe_to_knock_requests().await });
            let (stream, cleanup_handle) = match handle.await.expect("task was not aborted") {
                Ok(subscription) => subscription,
                Err(error) => {
                    error!("Could not subscribe to the knock requests: {error}");
                    return;
                }
            };

            if self.room() != Some(room) {
                // The room changed while subscribing.
                cleanup_handle.abort();
                return;
            }

            let obj_weak = glib::SendWeakRef::from(self.obj().downgrade());
            let fut = stream.for_each(move |requests| {
                let obj_weak = obj_weak.clone();
                async move {
                    let ctx = glib::MainContext::default();
                    ctx.spawn(async move {
                        spawn!(async move {
                            if let Some(obj) = obj_weak.upgrade() {
                                obj.imp().knock_requests.replace(requests);
                                obj.imp().update_pending_knocks();
                            }
                        });
                    });
                }
            });
            let stream_handle = spawn_tokio!(fut);

            self.knock_requests_aborts.replace(vec![
                stream_handle.abort_handle(),
                cleanup_handle.abort_handle(),
            ]);
        }

        // Update the pending knocks according to the current state.
        fn update_pending_knocks(&self) {
            if self.room().is_none_or(|room| {
                let permissions = room.permissions();
                !permissions.is_allowed_to(PowerLevelAction::Invite)
                    && !permissions.is_allowed_to(PowerLevelAction::Kick)
                    && !permissions.is_allowed_to(PowerLevelAction::Ban)
            }) {
                // Our user cannot act on the knock.
                self.pending_knocks_banner.set_revealed(false);
                return;
            }

            // Only the requests not yet reviewed on this device raise the
            // banner: a knock already looked at stays available on the
            // members page without nagging.
            let n = u32::try_from(
                self.knock_requests
                    .borrow()
                    .iter()
                    .filter(|request| !request.is_seen)
                    .count(),
            )
            .unwrap_or(u32::MAX);
            let reveal = n > 0;

            if reveal {
                self.pending_knocks_banner.set_title(&ngettext_f(
                    // Translators: Do NOT translate the content between '{' and '}',
                    // this is a variable name.
                    "There is a pending invite request",
                    "There are {n} pending invite requests",
                    n,
                    &[("n", &n.to_string())],
                ));
            }

            self.pending_knocks_banner.set_revealed(reveal);
        }

        /// The context menu for rows presenting an [`Event`].
        pub(super) fn event_context_menu(&self) -> &EventActionsContextMenu {
            self.event_context_menu.get_or_init(Default::default)
        }

        /// Opens the room details with the given initial view.
        fn open_room_details(&self, initial_view: room_details::InitialView) {
            let Some(room) = self.room() else {
                return;
            };

            let dialog = RoomDetails::new(&room, initial_view);
            dialog.present(Some(&*self.obj()));
        }

        /// Try the messages of this room that failed to send again.
        #[template_callback]
        async fn retry_failed_sends(&self) {
            if let Some(room) = self.room() {
                room.core().retry_failed_sends().await;
            }
        }

        /// View the list of pending knock requests.
        ///
        /// Viewing them is reviewing them: every request the banner counted
        /// is marked as seen, so the banner stands down until somebody new
        /// knocks. The seen list is the SDK's and local to this device.
        #[template_callback]
        fn view_pending_knocks(&self) {
            self.open_room_details(room_details::InitialView::Members(
                MembershipListKind::Knock,
            ));

            let unseen: Vec<KnockRequest> = self
                .knock_requests
                .borrow()
                .iter()
                .filter(|request| !request.is_seen)
                .cloned()
                .collect();
            if unseen.is_empty() {
                return;
            }

            spawn_tokio!(async move {
                for request in unseen {
                    if let Err(error) = request.mark_as_seen().await {
                        warn!("Could not mark a knock request as seen: {error}");
                    }
                }
            });
        }
    }
}

glib::wrapper! {
    /// A view that displays the timeline of a room and ways to send new messages.
    pub struct RoomHistory(ObjectSubclass<imp::RoomHistory>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RoomHistory {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// The header bar of the room history.
    pub(crate) fn header_bar(&self) -> &adw::HeaderBar {
        &self.imp().header_bar
    }

    /// Close the search of the messages of the room, if it is open.
    pub(crate) fn close_search(&self) {
        self.imp().search_bar.set_search_mode(false);
    }

    /// The message toolbar of the room history.
    pub(super) fn message_toolbar(&self) -> &MessageToolbar {
        &self.imp().message_toolbar
    }

    /// Enable or disable the mode allowing the room history to stick to the
    /// bottom based on scrollbar position.
    pub(crate) fn enable_sticky_mode(&self, enable: bool) {
        let imp = self.imp();
        if enable {
            imp.set_sticky(imp.is_at_bottom() && !self.timeline().is_some_and(|t| t.is_focused()));
        } else {
            imp.set_sticky(false);
        }
    }

    /// Show the event with the given ID.
    ///
    /// When the room's live timeline already holds the event, it is scrolled
    /// to and highlighted there. Only an event that is not loaded gets a
    /// timeline focused on it, which is the case that timeline exists for:
    /// **a focused timeline never receives new events**, so
    /// [`RoomHistory::return_to_live()`] must be used to go back to the live
    /// timeline of the room.
    ///
    /// Building one for an event that was already on screen is what clicking
    /// the notification for a brand new message used to do, and it left the
    /// room silently frozen at the moment it was opened.
    /// Put the keyboard focus in the composer.
    ///
    /// Returns `false` when the composer cannot take it, which is the case
    /// while the room's permissions are not known yet.
    pub(crate) fn focus_composer(&self) -> bool {
        self.imp().message_toolbar.grab_focus()
    }

    pub(crate) fn focus_on_event(&self, event_id: OwnedEventId) {
        let imp = self.imp();
        let Some(room) = imp.room() else {
            return;
        };

        if self
            .timeline()
            .is_some_and(|timeline| timeline.focused_event_id().as_ref() == Some(&event_id))
        {
            // We are already showing that event.
            return;
        }

        let live_timeline = room.live_timeline();
        let is_loaded = live_timeline.has_event(&TimelineEventItemId::EventId(event_id.clone()));
        // The live timeline of a room that has never been opened is still
        // being built, so "not found" is not yet an answer.
        let may_still_load =
            live_timeline.is_empty() || live_timeline.state() != LoadingState::Ready;

        if is_loaded || may_still_load {
            imp.highlight_event(&live_timeline, event_id, !is_loaded);
            return;
        }

        imp.clear_highlight();
        self.set_timeline(Some(Timeline::new_focused(&room, event_id)));
    }

    /// Show the live timeline of the room again, after it was focused on an
    /// event or showing a thread.
    pub(crate) fn return_to_live(&self) {
        let Some(room) = self.imp().room() else {
            return;
        };

        if self
            .timeline()
            .is_some_and(|t| !t.is_focused() && !t.is_thread())
        {
            // We are already showing the live timeline.
            return;
        }

        self.set_timeline(Some(room.live_timeline()));
    }

    /// Handle a paste action.
    pub(crate) fn handle_paste_action(&self) {
        self.imp().message_toolbar.handle_paste_action();
    }

    /// The context menu for rows presenting an [`Event`].
    fn event_context_menu(&self) -> &EventActionsContextMenu {
        self.imp().event_context_menu()
    }
}

/// Set the proper child of the given `GtkListItem` for the given
/// [`VirtualItem`].
///
/// Constructs or reuses the child widget as necessary.
fn set_virtual_item_child(list_item: &gtk::ListItem, virtual_item: &VirtualItem) {
    let kind = &virtual_item.kind();

    match kind {
        VirtualItemKind::Spinner => {
            if !list_item
                .child()
                .is_some_and(|widget| widget.is::<adw::Spinner>())
            {
                let spinner = adw::Spinner::builder()
                    .margin_top(12)
                    .margin_bottom(12)
                    .height_request(24)
                    .width_request(24)
                    .build();
                spinner.add_css_class("room-history-row");
                spinner.set_accessible_role(gtk::AccessibleRole::ListItem);
                list_item.set_child(Some(&spinner));
            }
        }
        VirtualItemKind::Typing => {
            let child = list_item.child_or_default::<TypingRow>();
            let typing_list = virtual_item.room().typing_list();
            child.set_list(Some(typing_list));
        }
        VirtualItemKind::TimelineStart
        | VirtualItemKind::DayDivider(_)
        | VirtualItemKind::NewMessages => {
            let divider = list_item.child_or_default::<DividerRow>();
            divider.set_virtual_item(Some(virtual_item));
        }
    }
}

/// Whether the given contact method of a server administrator is one that we
/// are willing to hand to the system.
///
/// The URI is set by the homeserver, so the schemes are limited to the ones
/// that mean "get in touch": a URI handler is a lot of surface to open on the
/// say-so of a server.
fn is_openable_admin_contact(admin_contact: impl AsRef<str>) -> bool {
    let admin_contact = admin_contact.as_ref();

    let Some((scheme, rest)) = admin_contact.split_once(':') else {
        return false;
    };

    if rest.is_empty() {
        return false;
    }

    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "mailto" | "http" | "https" | "tel" | "sms" | "xmpp" | "matrix"
    )
}

/// How far from its end a history can be and still be at the bottom, in
/// pixels.
///
/// `GtkListView` keeps its position as a fraction of its height and turns it
/// back into whole pixels every time it is allocated, which can lose one right
/// after we scrolled to the very end. This is less than any scroll that
/// somebody would notice, so a view that was moved up on purpose is past it.
const BOTTOM_TOLERANCE: f64 = 2.0;

/// Whether a scrolled view with the given adjustment values presents the end of
/// its content.
fn is_scrolled_to_bottom(value: f64, page_size: f64, upper: f64) -> bool {
    upper - (value + page_size) <= BOTTOM_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::is_scrolled_to_bottom;

    #[test]
    fn a_rounded_position_is_at_the_bottom() {
        assert!(is_scrolled_to_bottom(1170.0, 830.0, 2000.0));
        // One pixel short, which is what a list view can settle on.
        assert!(is_scrolled_to_bottom(1169.0, 830.0, 2000.0));
        // Content that does not fill the view.
        assert!(is_scrolled_to_bottom(0.0, 830.0, 830.0));
        assert!(is_scrolled_to_bottom(0.0, 0.0, 0.0));
    }

    #[test]
    fn a_view_that_was_scrolled_up_is_not_at_the_bottom() {
        assert!(!is_scrolled_to_bottom(1167.0, 830.0, 2000.0));
        // One line of text.
        assert!(!is_scrolled_to_bottom(1150.0, 830.0, 2000.0));
        assert!(!is_scrolled_to_bottom(0.0, 830.0, 2000.0));
        // A message arrived below what is on screen.
        assert!(!is_scrolled_to_bottom(1170.0, 830.0, 2040.0));
    }
}
