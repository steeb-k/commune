use std::ops::Deref;

use adw::{prelude::*, subclass::prelude::*};
use gettextrs::gettext;
use gtk::{gdk, gio, glib, glib::clone};
use matrix_sdk_ui::timeline::MembershipChange;
use ruma::events::room::{message::MessageType, power_levels::PowerLevelUserAction};
use tracing::error;

use super::{EventPropertiesDialog, edit_history_dialog::present_edit_history_dialog};
use crate::{
    components::{
        RoomMemberDestructiveAction, confirm_report_dialog,
        confirm_room_member_destructive_action_dialog,
    },
    prelude::*,
    session::{Event, Membership, MessageState, Room},
    spawn, spawn_tokio, toast,
    utils::matrix::poll_error_message,
};

/// Trait to help a row that presents an `Event` to provide the proper actions.
pub(crate) trait EventActionsGroup: ObjectSubclass {
    /// The current event of the row, if any.
    fn event(&self) -> Option<Event>;

    /// The current `GdkTexture` of the row, if any.
    fn texture(&self) -> Option<gdk::Texture>;

    /// The current `GtkPopoverMenu` of the row, if any.
    fn popover(&self) -> Option<gtk::PopoverMenu>;

    /// Get the `GActionGroup` with the proper actions for the current event.
    fn event_actions_group(&self) -> Option<gio::SimpleActionGroup>
    where
        Self: glib::clone::Downgrade,
        Self::Type: IsA<gtk::Widget>,
        Self::Weak: 'static,
        <Self::Weak as glib::clone::Upgrade>::Strong: Deref,
        <<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target: EventActionsGroup,
        <<<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target as ObjectSubclass>::Type:
            IsA<gtk::Widget>,
    {
        let event = self.event()?;
        let action_group = gio::SimpleActionGroup::new();
        let room = event.room();
        let has_event_id = event.event_id().is_some();

        if has_event_id {
            action_group.add_action_entries([
                // Create a permalink.
                gio::ActionEntry::builder("permalink")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                let Some(event) = imp.event() else {
                                    return;
                                };
                                let Some(permalink) = event.matrix_to_uri().await else {
                                    return;
                                };

                                let obj = imp.obj();
                                obj.clipboard().set_text(&permalink.to_string());
                                toast!(obj, gettext("Message link copied to clipboard"));
                            });
                        }
                    ))
                    .build(),
                // View event properties.
                gio::ActionEntry::builder("properties")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            let Some(event) = imp.event() else {
                                return;
                            };

                            let dialog = EventPropertiesDialog::new(&event);
                            dialog.present(Some(&*imp.obj()));
                        }
                    ))
                    .build(),
            ]);

            // The versions of a message that was edited.
            if event.is_edited() {
                action_group.add_action_entries([gio::ActionEntry::builder("edit-history")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            let Some(event) = imp.event() else {
                                return;
                            };
                            present_edit_history_dialog(&event, &*imp.obj());
                        }
                    ))
                    .build()]);
            }

            // Nobody reports what they said themselves: the report goes to
            // the homeserver's administrators about the sender.
            let is_from_own_user = event.sender_id() == *room.own_member().user_id();

            if room.is_joined() && !is_from_own_user {
                action_group.add_action_entries([
                    // Report the event.
                    gio::ActionEntry::builder("report")
                        .activate(clone!(
                            #[weak(rename_to = imp)]
                            self,
                            move |_, _, _| {
                                spawn!(async move {
                                    imp.report_event().await;
                                });
                            }
                        ))
                        .build(),
                ]);
            }
        } else {
            let state = event.state();

            if matches!(
                state,
                MessageState::Sending
                    | MessageState::RecoverableError
                    | MessageState::PermanentError
            ) {
                // Cancel the event.
                action_group.add_action_entries([gio::ActionEntry::builder("cancel-send")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                imp.cancel_send().await;
                            });
                        }
                    ))
                    .build()]);
            }

            if matches!(
                state,
                MessageState::RecoverableError | MessageState::PermanentError
            ) {
                // Retry sending the event.
                action_group.add_action_entries([gio::ActionEntry::builder("retry-send")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                imp.retry_send().await;
                            });
                        }
                    ))
                    .build()]);
            }
        }

        self.add_message_like_actions(&action_group, &room, &event);
        self.add_state_actions(&action_group, &room, &event);

        Some(action_group)
    }

    /// Add actions to the given action group for the given event, if it is
    /// message-like.
    ///
    /// See [`Event::is_message_like()`] for the definition of a message
    /// event.
    #[allow(clippy::too_many_lines)]
    fn add_message_like_actions(
        &self,
        action_group: &gio::SimpleActionGroup,
        room: &Room,
        event: &Event,
    ) where
        Self: glib::clone::Downgrade,
        Self::Type: IsA<gtk::Widget>,
        Self::Weak: 'static,
        <Self::Weak as glib::clone::Upgrade>::Strong: Deref,
        <<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target: EventActionsGroup,
        <<<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target as ObjectSubclass>::Type:
            IsA<gtk::Widget>,
    {
        if !event.is_message_like() {
            return;
        }

        let own_member = room.own_member();
        let own_user_id = own_member.user_id();
        let is_from_own_user = event.sender_id() == *own_user_id;
        let permissions = room.permissions();
        let has_event_id = event.event_id().is_some();

        // Redact/remove the event.
        if has_event_id
            && ((is_from_own_user && permissions.can_redact_own())
                || permissions.can_redact_other())
        {
            action_group.add_action_entries([gio::ActionEntry::builder("remove")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        spawn!(async move {
                            imp.redact_message().await;
                        });
                    }
                ))
                .build()]);
        }

        // Send/redact a reaction.
        if event.can_be_reacted_to() {
            action_group.add_action_entries([
                gio::ActionEntry::builder("toggle-reaction")
                    .parameter_type(Some(&String::static_variant_type()))
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, variant| {
                            let Some(key) = variant
                                .expect("toggle-reaction action should have a parameter")
                                .get::<String>()
                            else {
                                error!("Could not parse reaction to toggle");
                                return;
                            };

                            spawn!(async move {
                                imp.toggle_reaction(key).await;
                            });
                        }
                    ))
                    .build(),
                gio::ActionEntry::builder("show-reactions-chooser")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            imp.show_reactions_chooser();
                        }
                    ))
                    .build(),
            ]);
        }

        // Reply.
        if event.can_be_replied_to() {
            action_group.add_action_entries([gio::ActionEntry::builder("reply")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        let Some(event) = imp.event() else {
                            error!("Could not reply to timeline item that is not an event");
                            return;
                        };
                        let Some(event_id) = event.event_id() else {
                            error!("Event to reply to does not have an event ID");
                            return;
                        };

                        if imp
                            .obj()
                            .activate_action(
                                "room-history.reply",
                                Some(&event_id.as_str().to_variant()),
                            )
                            .is_err()
                        {
                            error!("Could not activate `room-history.reply` action");
                        }
                    }
                ))
                .build()]);
        }

        // View the thread the event is in, or is the root of.
        //
        // A threaded reply names its root; a root carries a summary of its
        // thread and is its own root.
        let thread_root = event.thread_root().or_else(|| {
            (event.thread_replies() > 0)
                .then(|| event.event_id())
                .flatten()
        });
        let is_in_thread = thread_root.is_some();
        // Inside a thread's own view there is no thread to go to, and none to
        // start: the row would open the view it is in. The root needs this
        // said for it, because a timeline focused on a thread does not keep
        // the root's summary.
        let is_thread_view = event.timeline().thread_root().is_some();
        if let Some(thread_root) = thread_root.filter(|_| !is_thread_view) {
            action_group.add_action_entries([gio::ActionEntry::builder("view-thread")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        if imp
                            .obj()
                            .activate_action(
                                "room-history.show-thread",
                                Some(&thread_root.as_str().to_variant()),
                            )
                            .is_err()
                        {
                            error!("Could not activate `room-history.show-thread` action");
                        }
                    }
                ))
                .build()]);
        }

        // Root a new thread at the event.
        //
        // Only an event in no thread can root one: a threaded reply continues
        // its own thread, and a root's thread is viewed instead. The thread
        // view's composer scopes the send, so starting a thread is just
        // opening the view on the future root.
        if !is_in_thread
            && !is_thread_view
            && event.can_be_replied_to()
            && let Some(event_id) = event.event_id()
        {
            action_group.add_action_entries([gio::ActionEntry::builder("reply-in-thread")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        if imp
                            .obj()
                            .activate_action(
                                "room-history.show-thread",
                                Some(&event_id.as_str().to_variant()),
                            )
                            .is_err()
                        {
                            error!("Could not activate `room-history.show-thread` action");
                        }
                    }
                ))
                .build()]);
        }

        // Pin or unpin the event.
        if has_event_id && permissions.can_pin_events() {
            let is_pinned = event
                .event_id()
                .is_some_and(|event_id| room.is_pinned(&event_id));

            let name = if is_pinned { "unpin" } else { "pin" };
            action_group.add_action_entries([gio::ActionEntry::builder(name)
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        spawn!(async move {
                            imp.set_message_pinned(!is_pinned).await;
                        });
                    }
                ))
                .build()]);
        }

        self.add_poll_actions(action_group, room, event);
        self.add_message_actions(action_group, room, event);
    }

    /// Add actions to the given action group for the given event, if it
    /// is a poll.
    ///
    /// A poll is content like any other, so it has everything a message-like
    /// event has; these are its own. It cannot be edited here, and what its
    /// text is, is its question.
    fn add_poll_actions(&self, action_group: &gio::SimpleActionGroup, room: &Room, event: &Event)
    where
        Self: glib::clone::Downgrade,
        Self::Type: IsA<gtk::Widget>,
        Self::Weak: 'static,
        <Self::Weak as glib::clone::Upgrade>::Strong: Deref,
        <<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target: EventActionsGroup,
        <<<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target as ObjectSubclass>::Type:
            IsA<gtk::Widget>,
    {
        let Some(poll) = event.poll() else {
            return;
        };

        // Copy the question.
        action_group.add_action_entries([gio::ActionEntry::builder("copy-text")
            .activate(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, _, _| {
                    imp.copy_text();
                }
            ))
            .build()]);

        // End the poll: its author may, and whoever may remove other
        // people's messages. The core checks the same against the power
        // levels before it sends anything.
        let is_from_own_user = event.sender_id() == *room.own_member().user_id();
        if !poll.is_ended
            && event.event_id().is_some()
            && (is_from_own_user || room.permissions().can_redact_other())
        {
            action_group.add_action_entries([gio::ActionEntry::builder("end-poll")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        spawn!(async move {
                            imp.end_poll().await;
                        });
                    }
                ))
                .build()]);
        }
    }

    /// Add actions to the given action group for the given event, if it
    /// is a message.
    #[allow(clippy::too_many_lines)]
    fn add_message_actions(&self, action_group: &gio::SimpleActionGroup, room: &Room, event: &Event)
    where
        Self: glib::clone::Downgrade,
        Self::Type: IsA<gtk::Widget>,
        Self::Weak: 'static,
        <Self::Weak as glib::clone::Upgrade>::Strong: Deref,
        <<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target: EventActionsGroup,
        <<<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target as ObjectSubclass>::Type:
            IsA<gtk::Widget>,
    {
        let Some(message) = event.message() else {
            return;
        };

        let own_member = room.own_member();
        let own_user_id = own_member.user_id();
        let is_from_own_user = event.sender_id() == *own_user_id;
        let permissions = room.permissions();
        let has_event_id = event.event_id().is_some();

        // Put another file in the place of this one: an edit, so for the
        // sender alone. See `doc/replace-attachment.md`.
        if has_event_id
            && is_from_own_user
            && permissions.can_send_message()
            && matches!(
                message.msgtype(),
                MessageType::File(_)
                    | MessageType::Image(_)
                    | MessageType::Video(_)
                    | MessageType::Audio(_)
            )
        {
            action_group.add_action_entries([gio::ActionEntry::builder("replace-file")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        let Some(event_id) = imp.event().and_then(|event| event.event_id()) else {
                            return;
                        };
                        if imp
                            .obj()
                            .activate_action(
                                "room-history.replace-file",
                                Some(&event_id.as_str().to_variant()),
                            )
                            .is_err()
                        {
                            error!("Could not activate `room-history.replace-file` action");
                        }
                    }
                ))
                .build()]);
        }

        match message.msgtype() {
            MessageType::Text(_) | MessageType::Emote(_) => {
                // Copy text.
                action_group.add_action_entries([gio::ActionEntry::builder("copy-text")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            imp.copy_text();
                        }
                    ))
                    .build()]);

                // Edit message.
                if has_event_id && is_from_own_user && permissions.can_send_message() {
                    action_group.add_action_entries([gio::ActionEntry::builder("edit")
                        .activate(clone!(
                            #[weak(rename_to = imp)]
                            self,
                            move |_, _, _| {
                                imp.edit_message();
                            }
                        ))
                        .build()]);
                }
            }
            MessageType::File(_) => {
                // Save message's file.
                action_group.add_action_entries([gio::ActionEntry::builder("file-save")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                imp.save_file().await;
                            });
                        }
                    ))
                    .build()]);
            }
            MessageType::Notice(_) => {
                // Copy text.
                action_group.add_action_entries([gio::ActionEntry::builder("copy-text")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            imp.copy_text();
                        }
                    ))
                    .build()]);
            }
            MessageType::Image(_) => {
                action_group.add_action_entries([
                    // Copy the texture to the clipboard.
                    gio::ActionEntry::builder("copy-image")
                        .activate(clone!(
                            #[weak(rename_to = imp)]
                            self,
                            move |_, _, _| {
                                let Some(texture) = imp.texture() else {
                                    error!("Could not find texture to copy");
                                    return;
                                };

                                let obj = imp.obj();
                                obj.clipboard().set_texture(&texture);
                                toast!(obj, gettext("Thumbnail copied to clipboard"));
                            }
                        ))
                        .build(),
                    // Save the image to a file.
                    gio::ActionEntry::builder("save-image")
                        .activate(clone!(
                            #[weak(rename_to = imp)]
                            self,
                            move |_, _, _| {
                                spawn!(async move {
                                    imp.save_file().await;
                                });
                            }
                        ))
                        .build(),
                ]);
            }
            MessageType::Video(_) => {
                // Save the video to a file.
                action_group.add_action_entries([gio::ActionEntry::builder("save-video")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                imp.save_file().await;
                            });
                        }
                    ))
                    .build()]);
            }
            MessageType::Audio(_) => {
                // Save the audio to a file.
                action_group.add_action_entries([gio::ActionEntry::builder("save-audio")
                    .activate(clone!(
                        #[weak(rename_to = imp)]
                        self,
                        move |_, _, _| {
                            spawn!(async move {
                                imp.save_file().await;
                            });
                        }
                    ))
                    .build()]);
            }
            _ => {}
        }

        if event
            .media_message()
            .is_some_and(|media_message| media_message.caption().is_some())
        {
            // Copy caption.
            action_group.add_action_entries([gio::ActionEntry::builder("copy-text")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        imp.copy_text();
                    }
                ))
                .build()]);
        }
    }

    /// Add actions to the given action group for the given event, if it is a
    /// state event.
    fn add_state_actions(&self, action_group: &gio::SimpleActionGroup, room: &Room, event: &Event)
    where
        Self: glib::clone::Downgrade,
        Self::Weak: 'static,
        <Self::Weak as glib::clone::Upgrade>::Strong: Deref,
        <<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target: EventActionsGroup,
        <<<Self::Weak as glib::clone::Upgrade>::Strong as Deref>::Target as ObjectSubclass>::Type:
            IsA<gtk::Widget>,
    {
        let Some(membership_change) = event.membership_change() else {
            return;
        };
        let Some(target_user) = event.target_user() else {
            return;
        };

        let permissions = room.permissions();

        // Revoke invite.
        if membership_change == MembershipChange::Invited
            && target_user.membership() == Membership::Invite
            && permissions.can_do_to_user(target_user.user_id(), PowerLevelUserAction::Kick)
        {
            action_group.add_action_entries([gio::ActionEntry::builder("revoke-invite")
                .activate(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _| {
                        spawn!(async move {
                            imp.revoke_invite().await;
                        });
                    }
                ))
                .build()]);
        }
    }

    /// Replace the context menu with an emoji chooser for reactions.
    fn show_reactions_chooser(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(popover) = self.popover() else {
            return;
        };

        let obj = self.obj();
        let (_, rectangle) = popover.pointing_to();

        let emoji_chooser = gtk::EmojiChooser::builder()
            .has_arrow(false)
            .pointing_to(&rectangle)
            .build();

        emoji_chooser.connect_emoji_picked(clone!(
            #[strong]
            obj,
            move |_, emoji| {
                let _ = obj.activate_action("event.toggle-reaction", Some(&emoji.to_variant()));
            }
        ));
        emoji_chooser.connect_closed(|emoji_chooser| {
            emoji_chooser.unparent();
        });
        emoji_chooser.set_parent(&*obj);

        popover.popdown();
        emoji_chooser.popup();
    }

    /// Copy the text of this row.
    fn copy_text(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not copy text of timeline item that is not an event");
            return;
        };
        let obj = self.obj();

        // The text of a poll is its question.
        if let Some(poll) = event.poll() {
            obj.clipboard().set_text(&poll.question);
            toast!(obj, gettext("Text copied to clipboard"));
            return;
        }

        let Some(message) = event.message() else {
            error!("Could not copy text of event that is not a message");
            return;
        };

        let text = match message.msgtype() {
            MessageType::Text(text_message) => text_message.body.clone(),
            MessageType::Emote(emote_message) => {
                let display_name = event.sender().display_name();
                format!("{display_name} {}", emote_message.body)
            }
            MessageType::Notice(notice_message) => notice_message.body.clone(),
            _ => {
                if let Some(caption) = event
                    .media_message()
                    .and_then(|m| m.caption().map(|(caption, _)| caption))
                {
                    caption
                } else {
                    error!("Could not copy text of event that is not a textual message");
                    return;
                }
            }
        };

        obj.clipboard().set_text(&text);
        toast!(obj, gettext("Text copied to clipboard"));
    }

    /// End the poll of this row, after asking: it cannot be taken back.
    async fn end_poll(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not end poll of timeline item that is not an event");
            return;
        };
        let Some(event_id) = event.event_id() else {
            error!("Poll to end does not have an event ID");
            return;
        };
        let obj = self.obj();

        let confirm_dialog = adw::AlertDialog::builder()
            .default_response("cancel")
            .heading(gettext("End Poll?"))
            .body(gettext(
                "Nobody will be able to vote after this, and the results will be final.",
            ))
            .build();
        confirm_dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("end", &gettext("End Poll")),
        ]);
        confirm_dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);

        if confirm_dialog.choose_future(Some(&*obj)).await != "end" {
            return;
        }

        if let Err(error) = event.timeline().end_poll(event_id).await {
            error!("Could not end poll: {error}");
            toast!(obj, poll_error_message(&error));
        }
    }

    /// Edit the message of this row.
    fn edit_message(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not edit timeline item that is not an event");
            return;
        };
        let Some(event_id) = event.event_id() else {
            error!("Could not edit event without an event ID");
            return;
        };

        if self
            .obj()
            .activate_action("room-history.edit", Some(&event_id.as_str().to_variant()))
            .is_err()
        {
            error!("Could not activate `room-history.edit` action");
        }
    }

    /// Save the media file of this row.
    async fn save_file(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not save file of timeline item that is not an event");
            return;
        };
        let Some(session) = event.room().session() else {
            // Should only happen if the process is being closed.
            return;
        };
        let Some(media_message) = event.media_message() else {
            error!("Could not save file for non-media event");
            return;
        };

        let client = session.client();
        media_message
            .save_to_file(&event.timestamp(), &client, &*self.obj())
            .await;
    }

    /// Redact the event of this row.
    async fn redact_message(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not redact timeline item that is not an event");
            return;
        };
        let Some(event_id) = event.event_id() else {
            error!("Event to redact does not have an event ID");
            return;
        };
        let obj = self.obj();

        let confirm_dialog = adw::AlertDialog::builder()
            .default_response("cancel")
            .heading(gettext("Remove Message?"))
            .body(gettext(
                "Do you really want to remove this message? This cannot be undone.",
            ))
            .build();
        confirm_dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("remove", &gettext("Remove")),
        ]);
        confirm_dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);

        if confirm_dialog.choose_future(Some(&*obj)).await != "remove" {
            return;
        }

        if event.room().redact(&[event_id], None).await.is_err() {
            toast!(obj, gettext("Could not remove message"));
        }
    }

    /// Pin or unpin the event of this row.
    async fn set_message_pinned(&self, pinned: bool)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not pin timeline item that is not an event");
            return;
        };
        let Some(event_id) = event.event_id() else {
            error!("Event to pin does not have an event ID");
            return;
        };
        let obj = self.obj();
        let room = event.room();

        let result = if pinned {
            room.pin_event(event_id).await
        } else {
            room.unpin_event(event_id).await
        };

        if result.is_err() {
            if pinned {
                toast!(obj, gettext("Could not pin message"));
            } else {
                toast!(obj, gettext("Could not unpin message"));
            }
        }
    }

    /// Toggle the reaction with the given key for the event of this row.
    async fn toggle_reaction(&self, key: String)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not toggle reaction on timeline item that is not an event");
            return;
        };

        if event.room().toggle_reaction(key, &event).await.is_err() {
            toast!(self.obj(), gettext("Could not toggle reaction"));
        }
    }

    /// Report the current event.
    async fn report_event(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not report timeline item that is not an event");
            return;
        };
        let Some(event_id) = event.event_id() else {
            error!("Event to report does not have an event ID");
            return;
        };
        let obj = self.obj();

        // Ask the user to confirm, and provide optional reason.
        let Some(reason) = confirm_report_dialog(
            gettext("Report Event?"),
            gettext(
                "Reporting an event will send its unique ID to the administrator of your homeserver. The administrator will not be able to see the content of the event if it is encrypted or redacted.",
            ),
            &*obj,
        )
        .await
        else {
            return;
        };

        let reason = Some(reason).filter(|s| !s.is_empty());

        if event
            .room()
            .report_events(&[(event_id, reason)])
            .await
            .is_err()
        {
            toast!(obj, gettext("Could not report event"));
        }
    }

    /// Cancel sending the event of this row.
    /// Try to send the current failed event again.
    async fn retry_send(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not retry timeline item that is not an event");
            return;
        };
        let Some(handle) = event.item().local_echo_send_handle() else {
            error!("Could not retry event without a send handle");
            return;
        };

        let result = spawn_tokio!(async move { handle.unwedge().await })
            .await
            .expect("task was not aborted");
        if let Err(error) = result {
            error!("Could not retry sending the message: {error}");
            toast!(
                self.obj(),
                gettext("Could not try sending the message again")
            );
        }
    }

    async fn cancel_send(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not discard timeline item that is not an event");
            return;
        };

        let matrix_timeline = event.timeline().matrix_timeline();
        let identifier = event.identifier();
        let handle = spawn_tokio!(async move { matrix_timeline.redact(&identifier, None).await });

        if let Err(error) = handle.await.unwrap() {
            error!("Could not discard local event: {error}");
            toast!(self.obj(), gettext("Could not discard message"));
        }
    }

    /// Revoke the invite of the target user of the current event.
    async fn revoke_invite(&self)
    where
        Self::Type: IsA<gtk::Widget>,
    {
        let Some(event) = self.event() else {
            error!("Could not revoke invite for timeline item that is not an event");
            return;
        };
        let Some(target_user) = event.target_user() else {
            error!("Could not revoke invite for event without a target user");
            return;
        };
        let obj = self.obj();

        let Some(response) = confirm_room_member_destructive_action_dialog(
            &target_user,
            RoomMemberDestructiveAction::Kick,
            &*obj,
        )
        .await
        else {
            return;
        };

        toast!(obj, gettext("Revoking invite…"));

        let room = target_user.room();
        let user_id = target_user.user_id().clone();
        if room.kick(&[(user_id, response.reason)]).await.is_err() {
            toast!(obj, gettext("Could not revoke invite of user"));
        }
    }
}
