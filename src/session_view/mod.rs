use adw::{prelude::*, subclass::prelude::*};
use commune_core::session::{RefusedAction, RefusedSend, SendFailureReason};
use gettextrs::gettext;
use gtk::{gdk, glib, glib::clone};
use ruma::{OwnedEventId, OwnedUserId, RoomId, RoomOrAliasId};
use tokio::sync::broadcast::error::RecvError;
use tracing::{error, warn};

// The call view is WebRTC over GStreamer, absent on Android; see
// `doc/android.md`.
#[cfg(not(target_os = "android"))]
mod call_view;
mod content;
mod create_direct_chat_dialog;
mod create_room_dialog;
mod explore;
mod invite;
mod invite_request;
mod media_viewer;
mod room_details;
mod room_history;
mod sidebar;
mod space;

#[cfg(not(target_os = "android"))]
use self::call_view::CallView;
use self::{
    content::Content, create_direct_chat_dialog::CreateDirectChatDialog,
    create_room_dialog::CreateRoomDialog, explore::Explore, invite::Invite,
    invite_request::InviteRequest, media_viewer::MediaViewer, room_details::RoomDetails,
    room_history::RoomHistory, sidebar::Sidebar, space::Space,
};
use crate::{
    Window,
    components::{RoomPreviewDialog, UserProfileDialog},
    intent::SessionIntent,
    prelude::*,
    session::{
        IdentityVerification, Room, RoomCategory, RoomList, Session, SidebarItemList,
        SidebarListModel, VerificationKey,
    },
    utils::{
        key_bindings,
        matrix::{MatrixEventIdUri, MatrixIdUri, MatrixRoomIdUri, VisualMediaMessage},
    },
};
#[cfg(not(target_os = "android"))]
use crate::{
    intent::{CallAction, CallActionKind},
    spawn,
};

mod imp {
    use std::cell::RefCell;

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/org/gnome/Fractal/ui/session_view/mod.ui")]
    #[properties(wrapper_type = super::SessionView)]
    pub struct SessionView {
        #[template_child]
        stack: TemplateChild<gtk::Stack>,
        #[template_child]
        overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        split_view: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        sidebar: TemplateChild<Sidebar>,
        #[template_child]
        pub(super) content: TemplateChild<Content>,
        #[template_child]
        media_viewer: TemplateChild<MediaViewer>,
        /// The current session.
        #[property(get, set = Self::set_session, explicit_notify, nullable)]
        session: glib::WeakRef<Session>,
        /// The task showing what was refused in this session.
        refused_sends_handle: RefCell<Option<glib::JoinHandle<()>>>,
        window_active_handler_id: RefCell<Option<glib::SignalHandlerId>>,
        /// The window of the call that is happening, if it is still open.
        #[cfg(not(target_os = "android"))]
        call_view: RefCell<Option<CallView>>,
        /// The dialog the media viewer was opened over, to present again
        /// once the viewer is closed.
        #[cfg(not(target_os = "android"))]
        dialog_under_media_viewer: RefCell<Option<adw::Dialog>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SessionView {
        const NAME: &'static str = "SessionView";
        type Type = super::SessionView;
        type ParentType = adw::Bin;

        #[allow(clippy::too_many_lines)]
        fn class_init(klass: &mut Self::Class) {
            Self::bind_template(klass);

            klass.install_action("session.open-account-settings", None, |obj, _, _| {
                let Some(session) = obj.session() else {
                    return;
                };

                if obj
                    .activate_action(
                        "win.open-account-settings",
                        Some(&session.session_id().to_variant()),
                    )
                    .is_err()
                {
                    error!("Could not activate action `win.open-account-settings`");
                }
            });
            klass.add_binding_action(
                gdk::Key::comma,
                key_bindings::PRIMARY_MASK,
                "session.open-account-settings",
            );

            klass.install_action("session.open-image-packs", None, |obj, _, _| {
                let Some(session) = obj.session() else {
                    return;
                };

                if obj
                    .activate_action(
                        "win.open-image-packs",
                        Some(&session.session_id().to_variant()),
                    )
                    .is_err()
                {
                    error!("Could not activate action `win.open-image-packs`");
                }
            });

            klass.install_action("session.close-room", None, |obj, _, _| {
                obj.imp().select_item(None);
            });
            klass.add_binding_action(
                gdk::Key::Escape,
                gdk::ModifierType::empty(),
                "session.close-room",
            );

            klass.install_action(
                "session.show-room",
                Some(&String::static_variant_type()),
                |obj, _, parameter| {
                    let Some(parameter) = parameter else {
                        error!("Could not show room without an ID");
                        return;
                    };
                    let Some(room_id_str) = parameter.get::<String>() else {
                        error!("Could not show room with non-string ID");
                        return;
                    };
                    let Ok(room_id) = <&RoomId>::try_from(room_id_str.as_str()) else {
                        error!("Could not show room with invalid ID");
                        return;
                    };

                    obj.imp().select_room_by_id(room_id);
                },
            );

            klass.install_action("session.create-room", None, |obj, _, _| {
                obj.imp().create_room();
            });

            klass.install_action("session.join-room", None, |obj, _, _| {
                obj.imp().preview_room(None);
            });
            klass.add_binding_action(gdk::Key::L, key_bindings::PRIMARY_MASK, "session.join-room");

            klass.install_action("session.create-direct-chat", None, |obj, _, _| {
                obj.imp().create_direct_chat();
            });

            klass.install_action("session.toggle-room-search", None, |obj, _, _| {
                obj.imp().toggle_room_search();
            });
            klass.add_binding_action(
                gdk::Key::k,
                key_bindings::PRIMARY_MASK,
                "session.toggle-room-search",
            );

            klass.install_action("session.select-unread-room", None, |obj, _, _| {
                obj.imp().select_unread_room();
            });
            klass.add_binding_action(
                gdk::Key::asterisk,
                key_bindings::PRIMARY_MASK,
                "session.select-unread-room",
            );

            klass.install_action("session.select-prev-room", None, |obj, _, _| {
                obj.imp().select_next_room(ReadState::Any, Direction::Up);
            });

            klass.install_action("session.select-prev-unread-room", None, |obj, _, _| {
                obj.imp().select_next_room(ReadState::Unread, Direction::Up);
            });

            klass.install_action("session.select-next-room", None, |obj, _, _| {
                obj.imp().select_next_room(ReadState::Any, Direction::Down);
            });

            klass.install_action("session.select-next-unread-room", None, |obj, _, _| {
                obj.imp()
                    .select_next_room(ReadState::Unread, Direction::Down);
            });

            klass.install_action(
                "session.show-matrix-uri",
                Some(&MatrixIdUri::variant_type()),
                |obj, _, parameter| {
                    let Some(parameter) = parameter else {
                        error!("Could not show missing Matrix URI");
                        return;
                    };
                    let Some(uri) = MatrixIdUri::from_variant(parameter) else {
                        error!("Could not show invalid Matrix URI");
                        return;
                    };

                    obj.imp().show_matrix_uri(uri);
                },
            );
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for SessionView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            self.content.connect_item_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |content| {
                    let show_content = content.item().is_some();
                    imp.split_view.set_show_content(show_content);

                    // Only grab focus for the sidebar here. We handle the other case in
                    // `Content::set_item()` directly, because we need to grab focus only
                    // after the visible content changed.
                    if !show_content {
                        imp.sidebar.grab_focus();
                    }

                    // Withdraw the notifications of the newly selected item.
                    imp.withdraw_selected_item_notifications();
                }
            ));

            // A dialog that stepped aside for the media viewer comes back
            // once the viewer has gone.
            #[cfg(not(target_os = "android"))]
            self.media_viewer.connect_visible_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |media_viewer| {
                    if media_viewer.is_visible() {
                        return;
                    }

                    if let Some(dialog) = imp.dialog_under_media_viewer.take() {
                        dialog.present(Some(&*imp.obj()));
                    }
                }
            ));

            obj.connect_root_notify(|obj| {
                let imp = obj.imp();

                let Some(window) = imp.parent_window() else {
                    return;
                };

                let handler_id = window.connect_is_active_notify(clone!(
                    #[weak]
                    imp,
                    move |window| {
                        if !window.is_active() {
                            return;
                        }

                        // When the window becomes active, withdraw the notifications
                        // of the selected item.
                        imp.withdraw_selected_item_notifications();
                    }
                ));
                imp.window_active_handler_id.replace(Some(handler_id));
            });

            // Make sure all header bars on the same screen have the same height.
            // Necessary when the text scaling changes.
            let size_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
            size_group.add_widget(self.sidebar.header_bar());

            for header_bar in self.content.header_bars() {
                size_group.add_widget(header_bar);
            }
        }

        fn dispose(&self) {
            if let Some(handle) = self.refused_sends_handle.take() {
                handle.abort();
            }

            if let Some(handler_id) = self.window_active_handler_id.take()
                && let Some(window) = self.parent_window()
            {
                window.disconnect(handler_id);
            }
        }
    }

    impl WidgetImpl for SessionView {}
    impl BinImpl for SessionView {}

    impl SessionView {
        /// Set the current session.
        fn set_session(&self, session: Option<&Session>) {
            if self.session.upgrade().as_ref() == session {
                return;
            }

            self.session.set(session);

            #[cfg(not(target_os = "android"))]
            if let Some(session) = session {
                self.watch_calls(session);
            }

            if let Some(handle) = self.refused_sends_handle.take() {
                handle.abort();
            }
            if let Some(session) = session {
                self.watch_refused_sends(session);
            }

            self.obj().notify_session();
        }

        /// Say so when a reaction, an edit or the like is refused and undone,
        /// since nothing in the timeline does.
        fn watch_refused_sends(&self, session: &Session) {
            let mut receiver = session.core().subscribe_refused_sends();

            let handle = spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    loop {
                        match receiver.recv().await {
                            Ok(refused) => imp.show_refused_send(refused),
                            Err(RecvError::Lagged(_)) => {}
                            Err(RecvError::Closed) => break,
                        }
                    }
                }
            ));
            self.refused_sends_handle.replace(Some(handle));
        }

        /// Show a toast about the given refused request.
        fn show_refused_send(&self, refused: RefusedSend) {
            let message = match (refused.action, refused.reason) {
                (RefusedAction::Reaction, SendFailureReason::NotAllowed) => {
                    gettext("You do not have permission to react in this room")
                }
                (RefusedAction::Reaction, _) => gettext("Your reaction was not sent"),
                (RefusedAction::Edit, SendFailureReason::NotAllowed) => {
                    gettext("Your edit was not saved: you do not have permission")
                }
                (RefusedAction::Edit, SendFailureReason::TooLarge) => {
                    gettext("Your edit was not saved: the message is too long")
                }
                (RefusedAction::Edit, _) => gettext("Your edit was not saved"),
                (RefusedAction::Removal, _) => gettext("Could not remove message"),
                (RefusedAction::Poll, SendFailureReason::NotAllowed) => {
                    gettext("You do not have permission to answer polls in this room")
                }
                (RefusedAction::Poll, _) => gettext("Your poll answer was not sent"),
                (RefusedAction::Other, _) => gettext("Something you did was not sent"),
            };

            let toast = adw::Toast::new(&message);
            // Not behind another toast: by then it is unclear what it is about.
            toast.set_priority(adw::ToastPriority::High);
            if let Some(text) = refused.text {
                // The words would otherwise be gone with the edit.
                toast.set_timeout(0);
                toast.set_button_label(Some(&gettext("Copy Text")));
                toast.connect_button_clicked(clone!(
                    #[weak(rename_to = obj)]
                    self.obj(),
                    move |_| {
                        obj.clipboard().set_text(&text);
                    }
                ));
            }

            if let Some(window) = self.parent_window() {
                window.add_toast(toast);
            }
        }

        /// Open a window for a call as soon as there is one.
        ///
        /// A call is its own window rather than a page in this one, because a
        /// call outlives whichever room the person happens to be looking at and
        /// a window is the thing their compositor already knows how to keep on
        /// top, move to another workspace, or put away.
        #[cfg(not(target_os = "android"))]
        fn watch_calls(&self, session: &Session) {
            let calls = session.calls();

            calls.connect_active_call_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |calls| {
                    if calls.active_call().is_none() {
                        return;
                    }

                    imp.present_call_view();
                }
            ));

            if calls.active_call().is_some() {
                self.present_call_view();
            }
        }

        /// Show the call window, making one if there is not one already.
        #[cfg(not(target_os = "android"))]
        fn present_call_view(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let view = self.call_view.borrow().clone().filter(|view| {
                // A window the person closed is gone; the next call gets a new
                // one rather than reopening the corpse of the last.
                view.is_visible()
            });

            let view = if let Some(view) = view {
                view
            } else {
                let view = CallView::new(&session.calls());
                view.set_transient_for(self.obj().root().and_downcast::<gtk::Window>().as_ref());
                self.call_view.replace(Some(view.clone()));
                view
            };

            view.present();
        }

        /// Get the [`SidebarListModel`] of the current session.
        fn sidebar_list_model(&self) -> Option<SidebarListModel> {
            self.session
                .upgrade()
                .map(|session| session.sidebar_list_model())
        }

        /// Get the [`SidebarItemList`] of the current session.
        fn item_list(&self) -> Option<SidebarItemList> {
            self.sidebar_list_model()
                .map(|sidebar_list_model| sidebar_list_model.item_list())
        }

        /// Get the [`RoomList`] of the current session.
        fn room_list(&self) -> Option<RoomList> {
            self.session.upgrade().map(|session| session.room_list())
        }

        /// Select the given item.
        pub(super) fn select_item(&self, item: Option<glib::Object>) {
            let Some(sidebar_list_model) = self.sidebar_list_model() else {
                return;
            };

            sidebar_list_model.selection_model().set_selected_item(item);
        }

        /// The currently selected item, if any.
        pub(super) fn selected_item(&self) -> Option<glib::Object> {
            self.content.item()
        }

        /// Select the given room.
        pub(super) fn select_room(&self, room: Room) {
            // Make sure the room is visible in the sidebar.
            // First, ensure that the section containing the room is expanded.
            if let Some(section) = self
                .item_list()
                .and_then(|item_list| item_list.section_from_room_category(room.category()))
            {
                section.set_is_expanded(true);
            }

            self.select_item(Some(room.upcast()));

            // Now scroll to the room to make sure that it is in the viewport, and that it
            // is focused in the list for users using keyboard navigation.
            self.sidebar.scroll_to_selection();
        }

        /// The currently selected room, if any.
        pub(super) fn selected_room(&self) -> Option<Room> {
            self.selected_item().and_downcast()
        }

        /// Select the room with the given ID in this view.
        pub(super) fn select_room_by_id(&self, room_id: &RoomId) {
            if let Some(room) = self
                .room_list()
                .and_then(|room_list| room_list.get(room_id))
            {
                self.select_room(room);
            } else {
                warn!("The room with ID {room_id} could not be found");
            }
        }

        /// Select the room with the given identifier in this view, if it
        /// exists.
        ///
        /// Returns `true` if the room was found.
        pub(super) fn select_room_if_exists(&self, identifier: &RoomOrAliasId) -> bool {
            if let Some(room) = self
                .room_list()
                .and_then(|room_list| room_list.get_by_identifier(identifier))
            {
                self.select_room(room);
                true
            } else {
                false
            }
        }

        /// Select the identity verification with the given key in this view.
        pub(super) fn select_identity_verification_by_id(&self, key: &VerificationKey) {
            if let Some(verification) = self
                .session
                .upgrade()
                .and_then(|s| s.verification_list().get(key))
            {
                self.select_identity_verification(verification);
            } else {
                warn!(
                    "Identity verification for user {} with flow ID {} could not be found",
                    key.user_id, key.flow_id
                );
            }
        }

        /// Select the given identity verification in this view.
        pub(super) fn select_identity_verification(&self, verification: IdentityVerification) {
            self.select_item(Some(verification.upcast()));
        }

        /// Withdraw the notifications for the currently selected item.
        fn withdraw_selected_item_notifications(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let Some(item) = self.selected_item() else {
                return;
            };

            let notifications = session.notifications();

            if let Some(room) = item.downcast_ref::<Room>() {
                notifications.withdraw_all_for_room(room.room_id());
            } else if let Some(verification) = item.downcast_ref::<IdentityVerification>() {
                notifications.withdraw_identity_verification(&verification.key());
            }
        }

        /// Select the next room with the given read state in the given
        /// direction.
        ///
        /// The search wraps: if no room matches below (for `direction == Down`)
        /// then search continues in the down direction from the first room.
        fn select_next_room(&self, read_state: ReadState, direction: Direction) {
            let Some(sidebar_list_model) = self.sidebar_list_model() else {
                return;
            };

            let selection_list = sidebar_list_model.selection_model();
            let len = selection_list.n_items();
            let current_index = selection_list.selected().min(len);

            let search_order: Box<dyn Iterator<Item = u32>> = {
                // Iterate over every item except the current one.
                let order = ((current_index + 1)..len).chain(0..current_index);
                match direction {
                    Direction::Up => Box::new(order.rev()),
                    Direction::Down => Box::new(order),
                }
            };

            for index in search_order {
                let Some(item) = selection_list.item(index) else {
                    // The list of rooms was mutated: let's give up responding to the key binding.
                    return;
                };

                if let Ok(room) = item.downcast::<Room>()
                    && (read_state == ReadState::Any || !room.is_read())
                {
                    self.select_room(room);
                    return;
                }
            }
        }

        /// Select a room with unread messages.
        fn select_unread_room(&self) {
            let Some(room_list) = self.room_list() else {
                return;
            };
            let current_room = self.selected_room();

            if let Some((unread_room, _score)) = room_list
                .snapshot()
                .into_iter()
                .filter(|room| Some(room) != current_room.as_ref())
                .filter_map(|room| Self::score_for_unread_room(&room).map(|score| (room, score)))
                .max_by_key(|(_room, score)| *score)
            {
                self.select_room(unread_room);
            }
        }

        /// The score to determine the order in which unread rooms are selected.
        ///
        /// First by category, then by notification count so DMs are selected
        /// before group chats, and finally by recency.
        ///
        /// Returns `None` if the room should never be selected.
        fn score_for_unread_room(room: &Room) -> Option<(u8, u64, u64)> {
            if room.is_read() {
                return None;
            }

            let category_score = match room.category() {
                // The homeserver talking to the user in an official capacity
                // outranks everything else that is unread.
                RoomCategory::ServerNotice => 6,
                RoomCategory::Invited => 5,
                RoomCategory::Favorite => 4,
                RoomCategory::Normal => 3,
                RoomCategory::LowPriority => 2,
                RoomCategory::Left => 1,
                RoomCategory::Knocked
                | RoomCategory::Ignored
                | RoomCategory::Outdated
                | RoomCategory::Space => return None,
            };

            Some((
                category_score,
                room.notification_count(),
                room.latest_activity(),
            ))
        }

        /// Toggle the visibility of the room search bar.
        fn toggle_room_search(&self) {
            let room_search = self.sidebar.room_search_bar();
            room_search.set_search_mode(!room_search.is_search_mode());
        }

        /// Returns the ancestor window containing this widget.
        fn parent_window(&self) -> Option<Window> {
            self.obj().root().and_downcast()
        }

        /// Show the dialog to create a room.
        fn create_room(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let dialog = CreateRoomDialog::new(&session);
            dialog.present(Some(&*self.obj()));
        }

        /// Show the dialog to create a direct chat.
        fn create_direct_chat(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let dialog = CreateDirectChatDialog::new(&session);
            dialog.present(Some(&*self.obj()));
        }

        /// Show the dialog to preview a room.
        ///
        /// If no room URI is provided, the user will have to enter one.
        pub(super) fn preview_room(&self, room_uri: Option<MatrixRoomIdUri>) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            if room_uri
                .as_ref()
                .is_some_and(|room_uri| self.select_room_if_exists(&room_uri.id))
            {
                return;
            }

            let dialog = RoomPreviewDialog::new(&session);

            if let Some(uri) = room_uri {
                dialog.set_uri(uri);
            }

            dialog.present(Some(&*self.obj()));
        }

        /// Handle when the paste shortcut was activated.
        pub(super) fn handle_paste_action(&self) {
            self.content.handle_paste_action();
        }

        /// Show the given media event in the media viewer.
        pub(super) fn show_media_viewer(
            &self,
            source_widget: &gtk::Widget,
            room: &Room,
            media_message: VisualMediaMessage,
            event_id: Option<OwnedEventId>,
        ) {
            self.media_viewer.set_message(room, media_message, event_id);
            self.media_viewer.reveal(Some(source_widget));
        }

        /// Show the given media event in the media viewer, in place of
        /// `dialog`.
        ///
        /// A dialog has no room for a fullscreen viewer of its own: presented
        /// in the window it floats with margins around it, and on Windows it
        /// is a separate window altogether, so fullscreening the window does
        /// nothing for it. The dialog steps aside instead, the media shows in
        /// this view's viewer as it does from the room history, and the
        /// dialog is presented again when the viewer closes.
        #[cfg(not(target_os = "android"))]
        pub(super) fn show_media_viewer_over_dialog(
            &self,
            dialog: &adw::Dialog,
            room: &Room,
            media_message: VisualMediaMessage,
            event_id: Option<OwnedEventId>,
        ) {
            if dialog.close() {
                self.dialog_under_media_viewer.replace(Some(dialog.clone()));
            } else {
                warn!("Could not close the dialog under the media viewer");
            }

            self.media_viewer.set_message(room, media_message, event_id);
            self.media_viewer.reveal(None);
        }

        /// Go back one step within this view, if there is one to go back
        /// from.
        ///
        /// Returns whether anything was closed. See `Window::close_request()`.
        #[cfg(target_os = "android")]
        pub(super) fn handle_back_navigation(&self) -> bool {
            if self.media_viewer.is_open() {
                self.media_viewer.close();
                return true;
            }

            // A search bar is a mode the view is in, so it is the next thing
            // to come out of.
            if let Some(search_bar) = open_search_bar(self.obj().upcast_ref()) {
                search_bar.set_search_mode(false);
                return true;
            }

            // The sidebar and the content are two pages of the same view when
            // the window is narrow, and only then is the content something to
            // come back from.
            if self.split_view.is_collapsed() && self.split_view.shows_content() {
                self.select_item(None);
                return true;
            }

            false
        }

        /// Show the profile of the given user.
        pub(super) fn show_user_profile_dialog(&self, user_id: OwnedUserId) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let dialog = UserProfileDialog::new();
            dialog.load_user(&session, user_id);
            dialog.present(Some(&*self.obj()));
        }

        /// Process the given intent.
        pub(super) fn process_intent(&self, intent: SessionIntent) {
            match intent {
                SessionIntent::ShowMatrixId(matrix_uri) => {
                    self.show_matrix_uri(matrix_uri);
                }
                SessionIntent::ShowIdentityVerification(key) => {
                    self.select_identity_verification_by_id(&key);
                }
                // Android never shows a call notification, so no button on one can
                // be pressed and there is nothing to act on. See `doc/android.md`.
                #[cfg(not(target_os = "android"))]
                SessionIntent::CallAction(action) => {
                    self.handle_call_action(&action);
                }
                #[cfg(target_os = "android")]
                SessionIntent::CallAction(_) => {}
            }
        }

        /// Act on a button of the notification for a ringing call.
        ///
        /// The call ID is checked rather than trusted: a notification outlives
        /// the call it is about, and answering "the call that is happening"
        /// would answer whichever one is happening now.
        #[cfg(not(target_os = "android"))]
        fn handle_call_action(&self, action: &CallAction) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let calls = session.calls();
            let Some(call) = calls.active_call() else {
                return;
            };

            if call
                .call_id()
                .is_none_or(|id| id.as_str() != action.call_id)
            {
                return;
            }

            match action.kind {
                CallActionKind::Show => {}
                CallActionKind::Answer => {
                    spawn!(async move {
                        calls.accept_active_call().await;
                    });
                }
                CallActionKind::Decline => call.reject(),
            }

            // Whatever the button was, the window is what the person expects
            // to see next: answered, it is the call; declined, it says so and
            // closes on its own.
            self.present_call_view();
        }

        /// Show the given `MatrixIdUri`.
        pub(super) fn show_matrix_uri(&self, uri: MatrixIdUri) {
            match uri {
                MatrixIdUri::Room(room_uri) => {
                    self.preview_room(Some(room_uri));
                }
                MatrixIdUri::Event(MatrixEventIdUri { room_uri, event_id }) => {
                    self.show_room_event(room_uri, event_id);
                }
                MatrixIdUri::User(user_id) => {
                    self.show_user_profile_dialog(user_id);
                }
            }
        }

        /// Show the event with the given ID in the room with the given URI.
        ///
        /// If we are not in the room, we can only show its preview, since we
        /// cannot fetch the event.
        fn show_room_event(&self, room_uri: MatrixRoomIdUri, event_id: OwnedEventId) {
            let Some(room) = self
                .room_list()
                .and_then(|room_list| room_list.get_by_identifier(&room_uri.id))
            else {
                self.preview_room(Some(room_uri));
                return;
            };

            self.select_room(room);
            self.content.room_history().focus_on_event(event_id);
        }
    }
}

glib::wrapper! {
    /// A view for a Matrix user session.
    pub struct SessionView(ObjectSubclass<imp::SessionView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SessionView {
    /// Create a new session view.
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// The currently selected room, if any.
    pub(crate) fn selected_room(&self) -> Option<Room> {
        self.imp().selected_room()
    }

    /// Select the given room.
    pub(crate) fn select_room(&self, room: Room) {
        self.imp().select_room(room);
    }

    /// Put the keyboard focus in what is shown beside the sidebar: the
    /// composer, when that is a room.
    ///
    /// The composer of a room that was just made is not there to take it:
    /// until the room's power levels have arrived the toolbar shows that
    /// there is no permission to write. So the focus goes to the page, and
    /// the composer is tried again for three seconds, for as long as the
    /// focus is still where this put it.
    pub(crate) async fn focus_content(&self) {
        let content = &self.imp().content;
        let focus = || self.root().and_then(|root| root.focus());

        if content.focus_composer() {
            return;
        }
        content.focus_page();
        let ours = focus();

        for _ in 0..30 {
            glib::timeout_future(std::time::Duration::from_millis(100)).await;

            if focus() != ours {
                // The user has put it somewhere.
                return;
            }
            if content.focus_composer() {
                return;
            }
        }
    }

    /// Select the room with the given identifier in this view, if it exists.
    ///
    /// Returns `true` if the room was found.
    pub(crate) fn select_room_if_exists(&self, identifier: &RoomOrAliasId) -> bool {
        self.imp().select_room_if_exists(identifier)
    }

    /// Select the given identity verification in this view.
    pub(crate) fn select_identity_verification(&self, verification: IdentityVerification) {
        self.imp().select_identity_verification(verification);
    }

    /// Handle when the paste action was activated.
    pub(crate) fn handle_paste_action(&self) {
        self.imp().handle_paste_action();
    }

    /// Show the given media event in the media viewer.
    pub(crate) fn show_media_viewer(
        &self,
        source_widget: &impl IsA<gtk::Widget>,
        room: &Room,
        media_message: VisualMediaMessage,
        event_id: Option<OwnedEventId>,
    ) {
        self.imp()
            .show_media_viewer(source_widget.upcast_ref(), room, media_message, event_id);
    }

    /// Show the given media event in the media viewer, in place of `dialog`,
    /// which is presented again when the viewer closes.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn show_media_viewer_over_dialog(
        &self,
        dialog: &impl IsA<adw::Dialog>,
        room: &Room,
        media_message: VisualMediaMessage,
        event_id: Option<OwnedEventId>,
    ) {
        self.imp().show_media_viewer_over_dialog(
            dialog.upcast_ref(),
            room,
            media_message,
            event_id,
        );
    }

    /// Show the given `MatrixIdUri`.
    pub(crate) fn show_matrix_uri(&self, uri: MatrixIdUri) {
        self.imp().show_matrix_uri(uri);
    }

    /// Process the given intent.
    pub(crate) fn process_intent(&self, intent: SessionIntent) {
        self.imp().process_intent(intent);
    }

    /// Go back one step within this view, if there is one to go back from.
    ///
    /// Returns whether anything was closed. See `Window::close_request()`.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_back_navigation(&self) -> bool {
        self.imp().handle_back_navigation()
    }
}

/// The media viewer that is open in the given widget's mapped subtree, if
/// there is one.
///
/// The session view's own viewer is a template child and does not need
/// finding. This is for the one the media history viewer carries inside room
/// details, which is several subpages down from anything that can name it.
#[cfg(target_os = "android")]
pub(super) fn open_media_viewer(widget: &gtk::Widget) -> Option<MediaViewer> {
    let mut child = widget.first_child();

    while let Some(current) = child {
        if current.is_mapped() {
            if let Some(media_viewer) = current.downcast_ref::<MediaViewer>()
                && media_viewer.is_open()
            {
                return Some(media_viewer.clone());
            }

            if let Some(found) = open_media_viewer(&current) {
                return Some(found);
            }
        }

        child = current.next_sibling();
    }

    None
}

/// The search bar that is open in the given widget's mapped subtree, if there
/// is one.
///
/// A walk rather than a list of the search bars this view contains: only the
/// page that is on screen is mapped, so this finds whichever one the user is
/// actually looking at without having to know where any of them live.
#[cfg(target_os = "android")]
fn open_search_bar(widget: &gtk::Widget) -> Option<gtk::SearchBar> {
    let mut child = widget.first_child();

    while let Some(current) = child {
        // An unmapped subtree is a page that is not on screen, and a search bar
        // in one is not what a back gesture is about.
        if current.is_mapped() {
            // A search bar is mapped whether or not it is open -- it is a
            // revealer -- so the mode is what makes it something to close.
            if let Some(search_bar) = current.downcast_ref::<gtk::SearchBar>()
                && search_bar.is_search_mode()
            {
                return Some(search_bar.clone());
            }

            if let Some(found) = open_search_bar(&current) {
                return Some(found);
            }
        }

        child = current.next_sibling();
    }

    None
}

/// A predicate to filter rooms depending on whether they have unread messages.
#[derive(Eq, PartialEq, Copy, Clone)]
enum ReadState {
    /// Any room can be selected.
    Any,
    /// Only rooms with unread messages can be selected.
    Unread,
}

/// A direction in the room list.
#[derive(Eq, PartialEq, Copy, Clone)]
enum Direction {
    /// We are navigating from bottom to top.
    Up,
    /// We are navigating from top to bottom.
    Down,
}
