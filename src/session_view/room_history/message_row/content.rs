use adw::{prelude::*, subclass::prelude::*};
use commune_core::session::Poll;
use gettextrs::gettext;
use gtk::{gdk, glib, glib::clone};
use matrix_sdk::EncryptionState;
use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::timeline::{
    EncryptedMessage, MsgLikeKind, TimelineDetails, TimelineItemContent,
};
use ruma::{
    OwnedEventId, OwnedTransactionId,
    events::{
        MessageLikeEventType,
        room::message::{FormattedBody, MessageType},
    },
};
use tracing::{error, warn};
use url::Url;

#[cfg(not(target_os = "android"))]
use super::location::MessageLocation;
use super::{
    audio::MessageAudio,
    caption::MessageCaption,
    file::MessageFile,
    info::{MessageInfo, MessageInfoIcon},
    poll::MessagePoll,
    reply::MessageReply,
    text::MessageText,
    url_preview::MessageUrlPreview,
    visual_media::MessageVisualMedia,
};
use crate::{
    Application,
    components::AudioPlayerMessage,
    gettext_f,
    prelude::*,
    session::{Event, Member, Room},
    session_view::room_history::message_toolbar::MessageEventSource,
    spawn,
    utils::matrix::{MediaMessage, MessageCacheKey, poll_summary, previewable_url},
};

/// The setting that says whether a link should be previewed.
const URL_PREVIEWS_ENABLED_SETTING: &str = "url-previews-enabled";

#[derive(Debug, Default, Hash, Eq, PartialEq, Clone, Copy, glib::Enum)]
#[repr(i32)]
#[enum_type(name = "ContentFormat")]
pub enum ContentFormat {
    /// The content should appear at its natural size.
    #[default]
    Natural = 0,

    /// The content should appear in a smaller format without interactions, if
    /// possible.
    ///
    /// This has no effect on text replies.
    ///
    /// The related events of replies are not displayed.
    Compact = 1,

    /// Like `Compact`, but the content should be ellipsized if possible to show
    /// only a single line.
    Ellipsized = 2,
}

mod imp {
    use std::{cell::Cell, marker::PhantomData};

    use super::*;

    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::MessageContent)]
    pub struct MessageContent {
        /// The displayed format of the message.
        #[property(get, set = Self::set_format, explicit_notify, builder(ContentFormat::default()))]
        format: Cell<ContentFormat>,
        /// The texture of the image preview displayed by the descendant of this
        /// widget, if any.
        #[property(get = Self::texture)]
        texture: PhantomData<Option<gdk::Texture>>,
        /// The widget with the visual media content of the event, if any.
        visual_media_widget: glib::WeakRef<MessageVisualMedia>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MessageContent {
        const NAME: &'static str = "ContentMessageContent";
        type Type = super::MessageContent;
        type ParentType = adw::Bin;
    }

    #[glib::derived_properties]
    impl ObjectImpl for MessageContent {
        fn constructed(&self) {
            self.parent_constructed();

            // `AdwBin` comes with a layout manager, and a widget that has
            // one is never asked to measure itself.
            self.obj().set_layout_manager(None::<gtk::LayoutManager>);
        }
    }

    impl WidgetImpl for MessageContent {
        /// Measure the content, saying the truth about how low it can be.
        ///
        /// A bubble is not stretched over the line, and for a widget that is
        /// not stretched GTK asks how wide it would be at the height it was
        /// given, after checking that height against the least the widget
        /// says it can ever be. A `GtkGrid` answers that last question with
        /// its height at its *narrowest*, where every label is one word
        /// wide: a reply, or a message of several blocks, said it needed
        /// over a thousand pixels, was given the eighty it does need, and
        /// GTK warned on every allocation of every such row. What it can
        /// least be is its height at its widest, so that is the answer
        /// here, and the width for a height below what the child claims is
        /// the width without one.
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().child().filter(WidgetExt::should_layout) else {
                return (0, 0, -1, -1);
            };

            let unbounded = child.measure(gtk::Orientation::Vertical, -1);

            if orientation == gtk::Orientation::Horizontal {
                let for_size = if for_size < unbounded.0 { -1 } else { for_size };
                let (min, nat, ..) = child.measure(orientation, for_size);
                return (min, nat, -1, -1);
            }

            if for_size >= 0 {
                return child.measure(orientation, for_size);
            }

            let (_, nat_width, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let widest = child.measure(orientation, nat_width);

            if widest.0 < unbounded.0 {
                widest
            } else {
                unbounded
            }
        }

        fn request_mode(&self) -> gtk::SizeRequestMode {
            // What the layout manager used to say for it: without this a
            // widget is taken to have one size, and a message that wraps is
            // given the height of one that does not.
            self.obj()
                .child()
                .map_or(gtk::SizeRequestMode::ConstantSize, |child| {
                    child.request_mode()
                })
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().child().filter(WidgetExt::should_layout) {
                child.allocate(width, height, baseline, None);
            }
        }
    }
    impl BinImpl for MessageContent {}

    impl MessageContent {
        /// Set the displayed format of the message.
        fn set_format(&self, format: ContentFormat) {
            if self.format.get() == format {
                return;
            }

            self.format.set(format);
            self.obj().notify_format();
        }

        /// The texture of the image preview displayed by the descendant of this
        /// widget, if any.
        fn texture(&self) -> Option<gdk::Texture> {
            self.visual_media_widget.upgrade()?.texture()
        }

        /// Update the current visual media widget if necessary.
        pub(super) fn update_visual_media_widget(&self) {
            let prev_widget = self.visual_media_widget.upgrade();
            let current_widget = self.visual_media_widget();

            if prev_widget == current_widget {
                return;
            }

            let obj = self.obj();

            if let Some(visual_media) = &current_widget {
                visual_media.connect_texture_notify(clone!(
                    #[weak]
                    obj,
                    move |_| {
                        obj.notify_texture();
                    }
                ));
            }
            self.visual_media_widget.set(current_widget.as_ref());

            let prev_texture = prev_widget.and_then(|visual_media| visual_media.texture());
            let current_texture = current_widget.and_then(|visual_media| visual_media.texture());
            if prev_texture != current_texture {
                obj.notify_texture();
            }
        }

        /// The widget with the visual media content of the event, if any.
        ///
        /// This allows to access the descendant content while discarding the
        /// content of a related message, like a replied-to event, or the
        /// caption of the event.
        fn visual_media_widget(&self) -> Option<MessageVisualMedia> {
            let mut child = self.obj().child()?;

            // If it is a reply, the media is in the main content.
            if let Some(reply) = child.downcast_ref::<MessageReply>() {
                child = reply.content().child()?;
            }

            // If it is a caption, the media is the child of the caption.
            if let Some(caption) = child.downcast_ref::<MessageCaption>() {
                child = caption.child()?;
            }

            child.downcast::<MessageVisualMedia>().ok()
        }
    }
}

glib::wrapper! {
    /// The content of a message in the timeline.
    pub struct MessageContent(ObjectSubclass<imp::MessageContent>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MessageContent {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Update this widget to present the given `Event`.
    pub(crate) fn update_for_event(&self, event: &Event) {
        let detect_at_room = event.can_contain_at_room() && event.sender().can_notify_room();

        let format = self.format();
        if format == ContentFormat::Natural
            && let Some(related_content) = event.reply_to_event_content()
        {
            match related_content {
                TimelineDetails::Unavailable => {
                    spawn!(
                        glib::Priority::HIGH,
                        clone!(
                            #[weak]
                            event,
                            async move {
                                if let Err(error) = event.fetch_missing_details().await {
                                    error!("Could not fetch event details: {error}");
                                }
                            }
                        )
                    );
                }
                TimelineDetails::Error(error) => {
                    error!(
                        "Could not fetch replied to event '{}': {error}",
                        event
                            .reply_to_id()
                            .expect("reply event should have replied-to event ID")
                    );
                }
                TimelineDetails::Ready(replied_to_event) => {
                    // We should have a strong reference to the list in the RoomHistory so we
                    // can use `get_or_create_members()`.
                    let replied_to_sender = event
                        .room()
                        .get_or_create_members()
                        .get_or_create(replied_to_event.sender);
                    let replied_to_detect_at_room = replied_to_event.content.can_contain_at_room()
                        && replied_to_sender.can_notify_room();

                    let reply = MessageReply::new();
                    // The core has no header for a poll; see
                    // `Event::can_show_header()`.
                    reply.set_show_related_content_header(
                        replied_to_event.content.can_show_header()
                            || replied_to_event.content.as_poll().is_some(),
                    );
                    reply.set_related_content_sender(replied_to_sender.upcast_ref());
                    reply.related_content().build_content(
                        replied_to_event.content,
                        ContentFormat::Compact,
                        &replied_to_sender,
                        replied_to_detect_at_room,
                        None,
                        event.reply_to_id(),
                    );
                    reply.set_related_event_id(event.reply_to_id());
                    if event.is_poll() {
                        reply
                            .content()
                            .build_poll_content(event, ContentFormat::Natural);
                    } else {
                        reply.content().build_content(
                            event.content(),
                            ContentFormat::Natural,
                            &event.sender(),
                            detect_at_room,
                            event.transaction_id(),
                            event.event_id(),
                        );
                    }
                    self.set_child(Some(&reply));

                    self.imp().update_visual_media_widget();

                    return;
                }
                TimelineDetails::Pending => {}
            }
        }

        if event.is_poll() {
            self.build_poll_content(event, format);
        } else {
            self.build_content(
                event.content(),
                format,
                &event.sender(),
                detect_at_room,
                event.transaction_id(),
                event.event_id(),
            );

            // The reason is on the event and not in its content, so the row
            // of the removed message says it and a quote of one does not.
            if let Some(reason) = event.redaction_reason() {
                let child = self.child_or_default::<MessageInfo>();
                child.set_info(
                    MessageInfoIcon::Info,
                    &gettext_f(
                        // Translators: Do NOT translate the content between
                        // '{' and '}', this is a variable name.
                        "This message was removed: {reason}",
                        &[("reason", &reason)],
                    ),
                );
            }
        }

        self.imp().update_visual_media_widget();
    }

    /// Update this widget to present the given related event.
    pub(crate) fn update_for_related_event(
        &self,
        msgtype: &MessageType,
        message_event: &MessageEventSource,
        sender: &Member,
    ) {
        let detect_at_room = message_event.can_contain_at_room() && sender.can_notify_room();

        self.build_message_content(
            msgtype,
            self.format(),
            sender,
            detect_at_room,
            MessageCacheKey {
                transaction_id: None,
                event_id: Some(message_event.event_id()),
                is_edited: message_event.is_edited(),
            },
        );
    }
}

impl IsABin for MessageContent {}

/// Helper trait for types used to build a message's content.
trait MessageContentContainer: ChildPropertyExt {
    /// Build the content widget of `event` as a child of this widget.
    fn build_content(
        &self,
        content: TimelineItemContent,
        format: ContentFormat,
        sender: &Member,
        detect_at_room: bool,
        transaction_id: Option<OwnedTransactionId>,
        event_id: Option<OwnedEventId>,
    ) {
        let room = sender.room();

        #[allow(clippy::match_wildcard_for_single_variants)]
        match content {
            TimelineItemContent::MsgLike(msg_like) => match msg_like.kind {
                MsgLikeKind::Message(message) => {
                    self.build_message_content(
                        message.msgtype(),
                        format,
                        sender,
                        detect_at_room,
                        MessageCacheKey {
                            transaction_id,
                            event_id,
                            is_edited: message.is_edited(),
                        },
                    );
                }
                MsgLikeKind::Sticker(sticker) => {
                    self.build_media_message_content(
                        sticker.content().clone().into(),
                        format,
                        &room,
                        detect_at_room,
                        MessageCacheKey {
                            transaction_id,
                            event_id,
                            is_edited: false,
                        },
                    );
                }
                MsgLikeKind::UnableToDecrypt(encrypted_message) => {
                    let child = self.child_or_default::<MessageInfo>();
                    child.set_info(
                        MessageInfoIcon::Warning,
                        &could_not_decrypt_message(&encrypted_message),
                    );
                }
                MsgLikeKind::Redacted => {
                    let child = self.child_or_default::<MessageInfo>();
                    child.set_info(MessageInfoIcon::Info, &gettext("This message was removed."));
                }
                // A poll gets here when it is quoted: the poll of a row is
                // built by `build_poll_content()`, from its event. The
                // unstable form carries its question; of the stable form the
                // SDK keeps nothing but the type.
                MsgLikeKind::Poll(state) => {
                    let child = self.child_or_default::<MessageText>();
                    child.with_markup(
                        None,
                        poll_summary(Some(&Poll::from_state(&state, None).question)),
                        &room,
                        format,
                        false,
                    );
                }
                MsgLikeKind::Other(other)
                    if *other.event_type() == MessageLikeEventType::PollStart =>
                {
                    let child = self.child_or_default::<MessageText>();
                    child.with_markup(None, poll_summary(None), &room, format, false);
                }
                msg_like_kind => {
                    warn!("Unsupported message-like event content: {msg_like_kind:?}");
                    let child = self.child_or_default::<MessageInfo>();
                    child.set_info(MessageInfoIcon::Warning, &gettext("Unsupported event"));
                }
            },
            content => {
                warn!("Unsupported event content: {content:?}");
                let child = self.child_or_default::<MessageInfo>();
                child.set_info(MessageInfoIcon::Warning, &gettext("Unsupported event"));
            }
        }
    }

    /// Build the content widget of the poll that the given event is as a child
    /// of this widget.
    ///
    /// A poll is drawn from its event rather than from the event's content,
    /// because the count of a stable poll is the timeline's and not the
    /// item's. Where there is only room for a line, it is its question.
    fn build_poll_content(&self, event: &Event, format: ContentFormat) {
        if format == ContentFormat::Natural {
            let child = self.child_or_default::<MessagePoll>();
            child.set_event(event);
            return;
        }

        let poll = event.poll();
        let summary = poll_summary(poll.as_ref().map(|poll| poll.question.as_str()));
        let child = self.child_or_default::<MessageText>();
        child.with_markup(None, summary, &event.room(), format, false);
    }

    /// Build the content widget of the given message as a child of this widget.
    fn build_message_content(
        &self,
        msgtype: &MessageType,
        format: ContentFormat,
        sender: &Member,
        detect_at_room: bool,
        cache_key: MessageCacheKey,
    ) {
        let room = sender.room();

        if let Some(media_message) = MediaMessage::from_message(msgtype) {
            self.build_media_message_content(
                media_message,
                format,
                &room,
                detect_at_room,
                cache_key,
            );
            return;
        }

        match msgtype {
            MessageType::Emote(message) => {
                let child = self.child_or_default::<MessageText>();
                child.with_emote(
                    message.formatted.clone(),
                    message.body.clone(),
                    sender,
                    &room,
                    format,
                    detect_at_room,
                );
            }
            // Drawing a map needs libshumate, which is not cross-built for Android, so
            // there a location falls through to the unsupported-event arm at the end
            // rather than growing a message of its own. See `doc/android.md`.
            #[cfg(not(target_os = "android"))]
            MessageType::Location(message) => {
                let child = self.child_or_default::<MessageLocation>();
                child.set_geo_uri(&message.geo_uri, format);
            }
            MessageType::Notice(message) => {
                self.build_text_message_content(
                    message.formatted.clone(),
                    message.body.clone(),
                    &room,
                    format,
                    detect_at_room,
                );
            }
            MessageType::ServerNotice(message) => {
                let child = self.child_or_default::<MessageInfo>();
                child.set_info(MessageInfoIcon::Warning, &message.body.clone());
            }
            MessageType::Text(message) => {
                self.build_text_message_content(
                    message.formatted.clone(),
                    message.body.clone(),
                    &room,
                    format,
                    detect_at_room,
                );
            }
            msgtype => {
                warn!("Event not supported: {msgtype:?}");
                let child = self.child_or_default::<MessageInfo>();
                child.set_info(MessageInfoIcon::Warning, &gettext("Unsupported event"));
            }
        }
    }

    /// Build the content widget of the given text message as a child of this
    /// widget.
    ///
    /// The message is wrapped in a card for its first link when it has one and
    /// the link can be previewed.
    fn build_text_message_content(
        &self,
        formatted: Option<FormattedBody>,
        body: String,
        room: &Room,
        format: ContentFormat,
        detect_at_room: bool,
    ) {
        let Some(url) = previewable_message_url(&body, formatted.as_ref(), room, format) else {
            let child = self.child_or_default::<MessageText>();
            child.with_markup(formatted, body, room, format, detect_at_room);
            return;
        };

        let preview = self.child_or_default::<MessageUrlPreview>();
        let child = preview.child_or_default::<MessageText>();

        child.with_markup(formatted, body, room, format, detect_at_room);
        preview.set_url(room, url);
    }

    /// Build the content widget of the given media message as a child of this
    /// widget.
    fn build_media_message_content(
        &self,
        media_message: MediaMessage,
        format: ContentFormat,
        room: &Room,
        detect_at_room: bool,
        cache_key: MessageCacheKey,
    ) {
        if let Some((caption, formatted_caption)) = media_message.caption() {
            let caption_widget = self.child_or_default::<MessageCaption>();

            caption_widget.set_caption(caption, formatted_caption, room, format, detect_at_room);

            caption_widget.build_media_content(media_message, format, room, cache_key);
        } else {
            self.build_media_content(media_message, format, room, cache_key);
        }
    }

    /// Build the content widget of the given media content as the child of this
    /// widget.
    ///
    /// If the child of the parent is already of the proper type, it is reused.
    fn build_media_content(
        &self,
        media_message: MediaMessage,
        format: ContentFormat,
        room: &Room,
        cache_key: MessageCacheKey,
    ) {
        match media_message {
            MediaMessage::Audio(audio) => {
                let Some(session) = room.session() else {
                    return;
                };
                let widget = self.child_or_default::<MessageAudio>();
                widget.set_audio_message(
                    AudioPlayerMessage::new(audio.into(), &session, cache_key),
                    format,
                );
            }
            MediaMessage::File(file) => {
                let widget = self.child_or_default::<MessageFile>();

                let media_message = MediaMessage::from(file);
                widget.set_filename(Some(media_message.display_name()));
                widget.set_format(format);
            }
            MediaMessage::Image(image) => {
                let widget = self.child_or_default::<MessageVisualMedia>();
                widget.set_media_message(image.into(), room, format, cache_key);
            }
            MediaMessage::Video(video) => {
                let widget = self.child_or_default::<MessageVisualMedia>();
                widget.set_media_message(video.into(), room, format, cache_key);
            }
            MediaMessage::Sticker(sticker) => {
                let widget = self.child_or_default::<MessageVisualMedia>();
                widget.set_media_message(sticker.into(), room, format, cache_key);
            }
        }
    }
}

impl<W> MessageContentContainer for W where W: IsABin {}

impl MessageContentContainer for MessageCaption {}

impl MessageContentContainer for MessageUrlPreview {}

/// The sentence for a message that could not be decrypted.
///
/// The SDK works out why — sent before the account joined, withheld by the
/// sender, a verification problem — and each cause reads differently,
/// because "waiting for keys" and "the sender refused this device" call for
/// different reactions. Only the unknown cause promises a retry; for the
/// others, the sentence is the outcome.
fn could_not_decrypt_message(encrypted_message: &EncryptedMessage) -> String {
    let EncryptedMessage::MegolmV1AesSha2 { cause, .. } = encrypted_message else {
        return gettext("Could not decrypt this message, it uses an unsupported algorithm.");
    };

    match cause {
        UtdCause::SentBeforeWeJoined => {
            gettext("This message cannot be decrypted, it was sent before you joined the room.")
        }
        UtdCause::VerificationViolation => gettext(
            "This message cannot be decrypted, the sender was verified once and has changed identity since.",
        ),
        UtdCause::UnsignedDevice => gettext(
            "This message cannot be decrypted, the device that sent it has not been verified by its owner.",
        ),
        UtdCause::UnknownDevice => gettext(
            "This message cannot be decrypted, the device that sent it could not be securely found.",
        ),
        UtdCause::HistoricalMessageAndBackupIsDisabled => gettext(
            "This message predates this session, and key backup is off, so it is not available on this device.",
        ),
        UtdCause::HistoricalMessageAndDeviceIsUnverified => gettext(
            "This message predates this session. Verify this session to read the history it is allowed.",
        ),
        UtdCause::WithheldForUnverifiedOrInsecureDevice => gettext(
            "The sender did not share the key with this device, because it is not verified.",
        ),
        UtdCause::WithheldBySender => gettext("The sender did not share the key with this device."),
        UtdCause::Malformed => gettext(
            "This message cannot be decrypted, what was sent is not a valid encrypted message.",
        ),
        UtdCause::Unknown => gettext(
            "Could not decrypt this message, decryption will be retried once the keys are available.",
        ),
    }
}

/// The link of the given message that should be previewed, if there is one.
///
/// Returns `None` when a preview must not be requested, whatever the message
/// contains.
fn previewable_message_url(
    body: &str,
    formatted: Option<&FormattedBody>,
    room: &Room,
    format: ContentFormat,
) -> Option<Url> {
    // A card only belongs under the message itself, not under the copy of it
    // shown in a reply or in the sidebar.
    if format != ContentFormat::Natural {
        return None;
    }

    // The spec asks clients to consider avoiding the endpoint for a URL posted
    // in an encrypted room: the homeserver cannot read the message, and the
    // link is usually what the message is about. This is not negotiable from
    // the settings, which is why the check is here and not in the switch.
    //
    // The SDK's tri-state is what is asked, rather than `Room::is_encrypted()`:
    // that property is `false` until an async check has answered, so a room
    // whose state has not been synced yet would leak through the window before
    // it flips. `Unknown` is treated as encrypted here.
    if !matches!(
        room.matrix_room().encryption_state(),
        EncryptionState::NotEncrypted
    ) {
        return None;
    }

    if !Application::default()
        .settings()
        .boolean(URL_PREVIEWS_ENABLED_SETTING)
    {
        return None;
    }

    previewable_url(body, formatted)
}
