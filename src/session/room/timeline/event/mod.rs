use std::sync::Arc;

use commune_core::session::{Poll, SendFailureReason};
use gtk::{gio, glib, glib::closure_local, prelude::*, subclass::prelude::*};
use indexmap::IndexMap;
use matrix_sdk_ui::timeline::{
    AnyOtherStateEventContentChange, EmbeddedEvent, Error as TimelineError, EventSendState,
    EventTimelineItem, MembershipChange, Message, MsgLikeKind, ThreadSummary, TimelineDetails,
    TimelineEventItemId, TimelineEventShieldState, TimelineItemContent,
};
#[cfg(not(target_os = "android"))]
use ruma::events::{
    AnySyncMessageLikeEvent, SyncMessageLikeEvent, call::invite::CallInviteEventContent,
};
use ruma::{
    MatrixToUri, MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedTransactionId, OwnedUserId,
    events::{
        AnySyncTimelineEvent, MessageLikeEventType, StateEventType, TimelineEventType,
        receipt::Receipt,
    },
    serde::Raw,
};
use serde::{Deserialize, de::IgnoredAny};
use tracing::{debug, error};

mod reaction_group;
mod reaction_list;

pub(crate) use self::{
    reaction_group::{ReactionData, ReactionGroup},
    reaction_list::ReactionList,
};
use super::{Timeline, TimelineItem, TimelineItemImpl};
use crate::{
    prelude::*,
    session::Member,
    spawn_tokio,
    utils::matrix::{MediaMessage, raw_eq, timestamp_to_date},
};

/// The possible states of a message.
#[derive(Debug, Default, Hash, Eq, PartialEq, Clone, Copy, glib::Enum)]
#[enum_type(name = "MessageState")]
pub enum MessageState {
    /// The message has no particular state.
    #[default]
    None,
    /// The message is being sent.
    Sending,
    /// A transient error occurred when sending the message.
    ///
    /// The user can try to send it again.
    RecoverableError,
    /// A permanent error occurred when sending the message.
    ///
    /// The message can only be cancelled.
    PermanentError,
    /// The message was edited.
    Edited,
}

/// The read receipt of a user.
#[derive(Clone, Debug)]
pub(crate) struct UserReadReceipt {
    /// The ID of the user.
    pub(crate) user_id: OwnedUserId,
    /// The data of the receipt.
    pub(crate) receipt: Receipt,
}

/// The state of the header of an event in the room history.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, glib::Enum)]
#[enum_type(name = "EventHeaderState")]
pub enum EventHeaderState {
    /// The full header is displayed, with an avatar, a sender name and the
    /// timestamp.
    #[default]
    Full,
    /// Only the timestamp is displayed.
    TimestampOnly,
    /// The header is hidden.
    Hidden,
}

mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        marker::PhantomData,
        sync::LazyLock,
    };

    use glib::subclass::Signal;

    use super::*;

    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::Event)]
    pub struct Event {
        /// The underlying SDK timeline item.
        item: RefCell<Option<Arc<EventTimelineItem>>>,
        /// The global permanent ID of this event, if it has been received from
        /// the server, as a string.
        #[property(get = Self::event_id_string)]
        event_id_string: PhantomData<Option<String>>,
        /// The ID of the sender of this event, as a string.
        #[property(get = Self::sender_id_string)]
        sender_id_string: PhantomData<String>,
        /// The timestamp of this event, as a `GDateTime`.
        #[property(get = Self::timestamp)]
        timestamp: PhantomData<glib::DateTime>,
        /// The formatted timestamp of this event.
        #[property(get = Self::formatted_timestamp)]
        formatted_timestamp: PhantomData<String>,
        /// The pretty-formatted JSON source, if it has been echoed back by the
        /// server.
        #[property(get = Self::source)]
        source: PhantomData<Option<String>>,
        /// Whether we have the JSON source of this event.
        #[property(get = Self::has_source)]
        has_source: PhantomData<bool>,
        /// The state of this event.
        #[property(get, builder(MessageState::default()))]
        state: Cell<MessageState>,
        /// Whether this event was edited.
        #[property(get = Self::is_edited)]
        is_edited: PhantomData<bool>,
        /// The pretty-formatted JSON source for the latest edit of this
        /// event.
        ///
        /// This string is empty if the event is not edited.
        #[property(get = Self::latest_edit_source)]
        latest_edit_source: PhantomData<String>,
        /// The ID for the latest edit of this event, as a string.
        ///
        /// This string is empty if the event is not edited.
        #[property(get = Self::latest_edit_event_id_string)]
        latest_edit_event_id_string: PhantomData<String>,
        /// The timestamp for the latest edit of this event, as a `GDateTime`,
        /// if any.
        #[property(get = Self::latest_edit_timestamp)]
        latest_edit_timestamp: PhantomData<Option<glib::DateTime>>,
        /// The formatted timestamp for the latest edit of this event.
        ///
        /// This string is empty if the event is not edited.
        #[property(get = Self::latest_edit_formatted_timestamp)]
        latest_edit_formatted_timestamp: PhantomData<String>,
        /// Whether this event should be highlighted.
        #[property(get = Self::is_highlighted)]
        is_highlighted: PhantomData<bool>,
        /// The reactions on this event.
        #[property(get)]
        reactions: ReactionList,
        /// The read receipts on this event.
        #[property(get = Self::read_receipts_owned)]
        read_receipts: OnceCell<gio::ListStore>,
        /// Whether this event has any read receipt.
        #[property(get = Self::has_read_receipts)]
        has_read_receipts: PhantomData<bool>,
        /// The state of the header of the event in the room history.
        #[property(get, set = Self::set_header_state, explicit_notify, builder(EventHeaderState::default()))]
        header_state: Cell<EventHeaderState>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Event {
        const NAME: &'static str = "RoomEvent";
        type Type = super::Event;
        type ParentType = TimelineItem;
    }

    #[glib::derived_properties]
    impl ObjectImpl for Event {
        fn signals() -> &'static [Signal] {
            static SIGNALS: LazyLock<Vec<Signal>> =
                LazyLock::new(|| vec![Signal::builder("item-changed").build()]);
            SIGNALS.as_ref()
        }

        fn constructed(&self) {
            self.parent_constructed();

            if let Some(session) = self.obj().room().session() {
                self.reactions.set_user(session.user().clone());
            }
        }
    }

    impl TimelineItemImpl for Event {}

    impl Event {
        /// Set the underlying SDK timeline item.
        pub(super) fn set_item(&self, item: EventTimelineItem) {
            let obj = self.obj();

            let item = Arc::new(item);
            let prev_item = self.item.replace(Some(item.clone()));

            // The SDK keeps reactions on the item since matrix-sdk 0.20, so
            // that any event can carry them. Only a message-like event has
            // a row that draws them, as before.
            let reactions =
                matches!(item.content(), TimelineItemContent::MsgLike(_)).then(|| item.reactions());
            self.reactions.update(reactions);
            self.update_read_receipts(item.read_receipts());

            let prev_source = prev_item.as_ref().and_then(|i| i.original_json());
            let source = item.original_json();
            if !raw_eq(prev_source, source) {
                obj.notify_source();
            }
            if prev_source.is_some() != source.is_some() {
                obj.notify_has_source();
            }

            if prev_item.as_ref().and_then(|i| i.event_id()) != item.event_id() {
                obj.notify_event_id_string();
            }
            if prev_item
                .as_ref()
                .is_some_and(|i| i.content().is_edited() != item.content().is_edited())
            {
                obj.notify_is_edited();
            }
            if prev_item
                .as_ref()
                .is_some_and(|i| i.is_highlighted() != item.is_highlighted())
            {
                obj.notify_is_highlighted();
            }
            if !raw_eq(
                prev_item
                    .as_ref()
                    .and_then(|i| i.latest_edit_raw())
                    .as_ref(),
                item.latest_edit_raw().as_ref(),
            ) {
                obj.notify_latest_edit_source();
                obj.notify_latest_edit_event_id_string();
                obj.notify_latest_edit_timestamp();
                obj.notify_latest_edit_formatted_timestamp();
            }

            self.update_state();
            obj.emit_by_name::<()>("item-changed", &[]);
        }

        /// The underlying SDK timeline item.
        pub(super) fn item(&self) -> Arc<EventTimelineItem> {
            self.item
                .borrow()
                .clone()
                .expect("event should have timeline item after construction")
        }

        /// The global permanent or temporary identifier of this event.
        pub(super) fn identifier(&self) -> TimelineEventItemId {
            self.item().identifier()
        }

        /// The global permanent ID of this event, if it has been received from
        /// the server.
        pub(super) fn event_id(&self) -> Option<OwnedEventId> {
            self.item().event_id().map(ToOwned::to_owned)
        }

        /// The global permanent ID of this event, if it has been received from
        /// the server, as a string.
        fn event_id_string(&self) -> Option<String> {
            self.item().event_id().map(ToString::to_string)
        }

        /// The temporary ID of this event, if it has been sent with this
        /// session.
        pub(crate) fn transaction_id(&self) -> Option<OwnedTransactionId> {
            self.item().transaction_id().map(ToOwned::to_owned)
        }

        /// The ID of the sender of this event.
        pub(super) fn sender_id(&self) -> OwnedUserId {
            self.item().sender().to_owned()
        }

        /// The ID of the sender of this event, as a string.
        fn sender_id_string(&self) -> String {
            self.item().sender().to_string()
        }

        /// The timestamp of this event, as the number of milliseconds
        /// since Unix Epoch.
        pub(super) fn origin_server_ts(&self) -> MilliSecondsSinceUnixEpoch {
            self.item().timestamp()
        }

        /// The timestamp of this event, as a `GDateTime`.
        fn timestamp(&self) -> glib::DateTime {
            timestamp_to_date(self.origin_server_ts())
        }

        /// The formatted timestamp of this event.
        fn formatted_timestamp(&self) -> String {
            self.timestamp()
                .format("%c")
                .map(Into::into)
                .unwrap_or_default()
        }

        /// The raw JSON source, if it has been echoed back by the server.
        pub(super) fn raw(&self) -> Option<Raw<AnySyncTimelineEvent>> {
            self.item().original_json().cloned()
        }

        /// The pretty-formatted JSON source, if it has been echoed back by the
        /// server.
        fn source(&self) -> Option<String> {
            self.item()
                .original_json()
                .map(raw_to_pretty_string)
                .into_clean_string()
        }

        /// Whether we have the JSON source.
        fn has_source(&self) -> bool {
            self.item().original_json().is_some()
        }

        /// Why this event was not sent, when it was refused for good.
        pub(super) fn send_failure_reason(&self) -> Option<SendFailureReason> {
            match self.item().send_state()? {
                EventSendState::SendingFailed {
                    error,
                    is_recoverable: false,
                } => Some(SendFailureReason::from_error(error)),
                _ => None,
            }
        }

        /// Compute the current state of this event.
        fn compute_state(&self) -> MessageState {
            let item = self.item();

            if let Some(send_state) = item.send_state() {
                match send_state {
                    EventSendState::NotSentYet { .. } => return MessageState::Sending,
                    EventSendState::SendingFailed {
                        error,
                        is_recoverable,
                    } => {
                        if !matches!(
                            self.state.get(),
                            MessageState::PermanentError | MessageState::RecoverableError,
                        ) {
                            error!("Could not send message: {error}");
                        }

                        let new_state = if *is_recoverable {
                            MessageState::RecoverableError
                        } else {
                            MessageState::PermanentError
                        };

                        return new_state;
                    }
                    EventSendState::Sent { .. } => {}
                }
            }

            if item.content().is_edited() {
                MessageState::Edited
            } else {
                MessageState::None
            }
        }

        /// Update the state of this event.
        fn update_state(&self) {
            let state = self.compute_state();

            if self.state.get() == state {
                return;
            }

            self.state.set(state);
            self.obj().notify_state();
        }

        /// Whether this event was edited.
        fn is_edited(&self) -> bool {
            self.item().content().is_edited()
        }

        /// The JSON source for the latest edit of this event, if any.
        fn latest_edit_raw(&self) -> Option<Raw<AnySyncTimelineEvent>> {
            self.item().latest_edit_raw()
        }

        /// The pretty-formatted JSON source for the latest edit of this event.
        ///
        /// This string is empty if the event is not edited.
        fn latest_edit_source(&self) -> String {
            self.latest_edit_raw()
                .as_ref()
                .map(raw_to_pretty_string)
                .into_clean_string()
                .unwrap_or_default()
        }

        /// The ID of the latest edit of this `Event`.
        ///
        /// This string is empty if the event is not edited.
        fn latest_edit_event_id_string(&self) -> String {
            self.latest_edit_raw()
                .as_ref()
                .and_then(|r| r.get_field::<String>("event_id").ok().flatten())
                .unwrap_or_default()
        }

        /// The timestamp of the latest edit of this `Event`, as a `GDateTime`,
        /// if any.
        fn latest_edit_timestamp(&self) -> Option<glib::DateTime> {
            self.latest_edit_raw()
                .as_ref()
                .and_then(|r| {
                    r.get_field::<MilliSecondsSinceUnixEpoch>("origin_server_ts")
                        .ok()
                        .flatten()
                })
                .map(timestamp_to_date)
        }

        /// The formatted timestamp of the latest edit of this `Event`.
        fn latest_edit_formatted_timestamp(&self) -> String {
            self.latest_edit_timestamp()
                .and_then(|d| d.format("%c").ok())
                .map(Into::into)
                .unwrap_or_default()
        }

        /// Whether this `Event` should be highlighted.
        fn is_highlighted(&self) -> bool {
            self.item().is_highlighted()
        }

        /// The read receipts on this event.
        fn read_receipts(&self) -> &gio::ListStore {
            self.read_receipts
                .get_or_init(gio::ListStore::new::<glib::BoxedAnyObject>)
        }

        /// The owned read receipts on this event.
        fn read_receipts_owned(&self) -> gio::ListStore {
            self.read_receipts().clone()
        }

        /// Update the read receipts list with the given receipts.
        fn update_read_receipts(&self, new_read_receipts: &IndexMap<OwnedUserId, Receipt>) {
            let old_count = self.read_receipts().n_items();
            let new_count = new_read_receipts.len() as u32;

            if old_count == new_count {
                let mut is_all_same = true;
                for (i, new_user_id) in new_read_receipts.keys().enumerate() {
                    let Some(old_receipt) = self
                        .read_receipts()
                        .item(i as u32)
                        .and_downcast::<glib::BoxedAnyObject>()
                    else {
                        is_all_same = false;
                        break;
                    };

                    if old_receipt.borrow::<UserReadReceipt>().user_id != *new_user_id {
                        is_all_same = false;
                        break;
                    }
                }

                if is_all_same {
                    return;
                }
            }

            let new_read_receipts = new_read_receipts
                .into_iter()
                .map(|(user_id, receipt)| {
                    glib::BoxedAnyObject::new(UserReadReceipt {
                        user_id: user_id.clone(),
                        receipt: receipt.clone(),
                    })
                })
                .collect::<Vec<_>>();
            self.read_receipts()
                .splice(0, old_count, &new_read_receipts);

            let prev_has_read_receipts = old_count > 0;
            let has_read_receipts = new_count > 0;

            if prev_has_read_receipts != has_read_receipts {
                self.obj().notify_has_read_receipts();
            }
        }

        /// Whether this event has any read receipt.
        fn has_read_receipts(&self) -> bool {
            self.read_receipts().n_items() > 0
        }

        /// Set the state of the header of the event in the room history.
        fn set_header_state(&self, state: EventHeaderState) {
            if self.header_state.get() == state {
                return;
            }

            self.header_state.set(state);
            self.obj().notify_header_state();
        }
    }
}

glib::wrapper! {
    /// A Matrix room event.
    pub struct Event(ObjectSubclass<imp::Event>) @extends TimelineItem;
}

impl Event {
    /// Why this event was not sent, when it was refused for good.
    pub(crate) fn send_failure_reason(&self) -> Option<SendFailureReason> {
        self.imp().send_failure_reason()
    }

    /// Create a new `Event` in the given room with the given SDK timeline item.
    pub fn new(timeline: &Timeline, item: EventTimelineItem, timeline_id: &str) -> Self {
        let obj = glib::Object::builder::<Self>()
            .property("timeline", timeline)
            .property("timeline-id", timeline_id)
            .build();

        obj.imp().set_item(item);

        obj
    }

    /// Update this event with the given SDK timeline item.
    pub(crate) fn update_with(&self, item: EventTimelineItem) {
        self.imp().set_item(item);
    }

    /// The underlying SDK timeline item.
    pub(crate) fn item(&self) -> Arc<EventTimelineItem> {
        self.imp().item()
    }

    /// The global permanent or temporary identifier of this event.
    pub(crate) fn identifier(&self) -> TimelineEventItemId {
        self.imp().identifier()
    }

    /// Whether the given identifier matches this event.
    ///
    /// The result can be different from comparing two [`TimelineEventItemId`]s
    /// because an event can have a transaction ID and an event ID.
    pub(crate) fn matches_identifier(&self, identifier: &TimelineEventItemId) -> bool {
        let item = self.item();
        match identifier {
            TimelineEventItemId::TransactionId(txn_id) => {
                item.transaction_id().is_some_and(|id| id == txn_id)
            }
            TimelineEventItemId::EventId(event_id) => {
                item.event_id().is_some_and(|id| id == event_id)
            }
        }
    }

    /// The permanent global ID of this event, if it has been received from the
    /// server.
    pub(crate) fn event_id(&self) -> Option<OwnedEventId> {
        self.imp().event_id()
    }

    /// The temporary ID of this event, if it has been sent with this session.
    pub(crate) fn transaction_id(&self) -> Option<OwnedTransactionId> {
        self.imp().transaction_id()
    }

    /// The ID of the sender of this event.
    pub(crate) fn sender_id(&self) -> OwnedUserId {
        self.imp().sender_id()
    }

    /// The sender of this event.
    ///
    /// This should only be called when the event's room members list is
    /// available, otherwise it will be created on every call.
    pub(crate) fn sender(&self) -> Member {
        self.room()
            .get_or_create_members()
            .get_or_create(self.sender_id())
    }

    /// The ID of the user targeted by this event, if any.
    ///
    /// A targeted user is only encountered with `m.room.member` events. This
    /// only returns `Some(_)` if the targeted user is different from the
    /// sender.
    pub(crate) fn target_user_id(&self) -> Option<OwnedUserId> {
        let item = self.item();
        match item.content() {
            TimelineItemContent::MembershipChange(membership_change) => {
                let target_user_id = membership_change.user_id();
                (target_user_id != item.sender()).then(|| target_user_id.to_owned())
            }
            _ => None,
        }
    }

    /// The user targeted by this event, if any.
    ///
    /// A targeted user is only encountered with `m.room.member` events. This
    /// only returns `Some(_)` if the targettd user is different from the
    /// sender.
    ///
    /// This should only be called when the event's room members list is
    /// available, otherwise it will be created on every call.
    pub(crate) fn target_user(&self) -> Option<Member> {
        let target_user_id = self.target_user_id()?;
        Some(
            self.room()
                .get_or_create_members()
                .get_or_create(target_user_id),
        )
    }

    /// The timestamp of this event, as the number of milliseconds
    /// since Unix Epoch.
    pub(crate) fn origin_server_ts(&self) -> MilliSecondsSinceUnixEpoch {
        self.imp().origin_server_ts()
    }

    /// The raw JSON source for this event, if it has been echoed back
    /// by the server.
    pub(crate) fn raw(&self) -> Option<Raw<AnySyncTimelineEvent>> {
        self.imp().raw()
    }

    /// The content of this event.
    /// The reason given with the removal of this event, when it was removed
    /// and a reason was given: one line of plain text, cut to a length that
    /// can be shown.
    pub(crate) fn redaction_reason(&self) -> Option<String> {
        self.item()
            .redaction_reason()
            .and_then(commune_core::utils::redaction_reason_for_display)
    }

    pub(crate) fn content(&self) -> TimelineItemContent {
        self.item().content().clone()
    }

    /// The content of this event, if it is a message.
    ///
    /// This definition matches the `m.room.message` event type.
    pub(crate) fn message(&self) -> Option<Message> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => msg_like.as_message(),
            _ => None,
        }
    }

    /// Whether this event contains a message-like content.
    ///
    /// This definition matches the following event types:
    ///
    /// - `m.room.message`
    /// - `m.sticker`
    /// - a poll, in either form
    pub(crate) fn is_message_like(&self) -> bool {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => {
                matches!(
                    msg_like.kind,
                    MsgLikeKind::Message(_) | MsgLikeKind::Sticker(_)
                ) || self.is_poll()
            }
            _ => false,
        }
    }

    /// Which event of a stable poll this is, if it is one.
    ///
    /// The SDK does not aggregate `m.poll.start`, `m.poll.response` and
    /// `m.poll.end`: it holds each as a message-like event of a type it
    /// does not know and keeps nothing of it but that type. The core counts
    /// them into a poll; see `doc/polls.md`.
    fn stable_poll_type(&self) -> Option<MessageLikeEventType> {
        let item = self.item();
        let TimelineItemContent::MsgLike(msg_like) = item.content() else {
            return None;
        };
        let MsgLikeKind::Other(other) = &msg_like.kind else {
            return None;
        };

        let event_type = other.event_type();
        matches!(
            event_type,
            MessageLikeEventType::PollStart
                | MessageLikeEventType::PollResponse
                | MessageLikeEventType::PollEnd
        )
        .then(|| event_type.clone())
    }

    /// Whether this is an event of a stable poll, of any kind.
    pub(super) fn is_stable_poll_event(&self) -> bool {
        self.stable_poll_type().is_some()
    }

    /// Whether this is a part of a stable poll rather than a message: a
    /// vote, an end or an edit, which the timeline holds as items of their
    /// own and which are never drawn.
    ///
    /// This is the rule of the core's `StablePolls::hides()`, answered from
    /// the event alone so that the timeline's filter does not have to wait
    /// for the aggregation: everything but a start, and a start that
    /// replaces another.
    pub(crate) fn is_stable_poll_part(&self) -> bool {
        match self.stable_poll_type() {
            None => false,
            Some(MessageLikeEventType::PollStart) => self
                .raw()
                .and_then(|raw| {
                    raw.get_field::<PollRelationDeHelper>("content")
                        .ok()
                        .flatten()
                })
                .and_then(|content| content.relates_to)
                .is_some_and(|relation| {
                    relation.rel_type.as_deref() == Some("m.replace") && relation.event_id.is_some()
                }),
            Some(_) => true,
        }
    }

    /// Whether this event is a poll, in either form.
    pub(crate) fn is_poll(&self) -> bool {
        if self.item().content().as_poll().is_some() {
            return true;
        }

        matches!(
            self.stable_poll_type(),
            Some(MessageLikeEventType::PollStart)
        ) && !self.is_stable_poll_part()
    }

    /// The poll this event is, counted, if it is one.
    ///
    /// The unstable form is the SDK's aggregate, and is there as soon as
    /// the event is. The stable form is aggregated by the core from the
    /// items of the timeline, which happens a moment after they change, so
    /// this can be `None` for an event that [`Self::is_poll()`].
    pub(crate) fn poll(&self) -> Option<Poll> {
        self.timeline().poll_of(self)
    }

    /// Tell whoever presents this event that it changed, when what changed
    /// is not in the SDK's item: the count of a stable poll.
    pub(super) fn emit_item_changed(&self) {
        self.emit_by_name::<()>("item-changed", &[]);
    }

    /// Whether this is a call event.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn is_call_event(&self) -> bool {
        matches!(
            self.item().content(),
            TimelineItemContent::RtcNotification { .. } | TimelineItemContent::CallInvite
        )
    }

    /// The content of this event, if it is an invite to a one-to-one call.
    ///
    /// The SDK's timeline item for an `m.call.invite` carries nothing at all —
    /// it is a unit variant — so what the row needs comes back out of the
    /// event's own JSON. In an encrypted room that JSON is the decrypted
    /// event, which is what makes this work in the rooms calls happen in.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn call_invite(&self) -> Option<CallInviteEventContent> {
        if !matches!(self.item().content(), TimelineItemContent::CallInvite) {
            return None;
        }

        let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::CallInvite(
            SyncMessageLikeEvent::Original(event),
        )) = self.raw()?.deserialize().ok()?
        else {
            return None;
        };

        Some(event.content)
    }

    /// Whether this is a state event.
    pub(crate) fn is_state_event(&self) -> bool {
        matches!(
            self.item().content(),
            TimelineItemContent::MembershipChange(_)
                | TimelineItemContent::ProfileChange(_)
                | TimelineItemContent::OtherState(_)
        ) || self.is_unparsed_policy_server_change()
    }

    /// Whether this is an `m.room.policy` event whose content does not parse.
    ///
    /// The spec reads an invalid or empty `m.room.policy` content as the room
    /// using no policy server, so this parse failure is itself the change
    /// worth a sentence — the policy server was removed. Every other
    /// unparsable event says nothing and stays hidden.
    pub(crate) fn is_unparsed_policy_server_change(&self) -> bool {
        matches!(
            self.item().content(),
            TimelineItemContent::FailedToParseState {
                event_type: StateEventType::RoomPolicy,
                ..
            }
        )
    }

    /// Whether this is the placeholder a removed message leaves, which the
    /// "Removed Messages" setting takes out of the timeline.
    pub(crate) fn is_removed_message(&self) -> bool {
        self.item().content().is_removed_message()
    }

    /// Whether this event's content failed to deserialize.
    pub(crate) fn failed_to_parse(&self) -> bool {
        matches!(
            self.item().content(),
            TimelineItemContent::FailedToParseMessageLike { .. }
                | TimelineItemContent::FailedToParseState { .. }
        )
    }

    /// Whether this is a state event that can be grouped with others.
    pub(crate) fn is_state_group_event(&self) -> bool {
        match self.item().content() {
            TimelineItemContent::MembershipChange(_) | TimelineItemContent::ProfileChange(_) => {
                true
            }
            TimelineItemContent::OtherState(other_state) => {
                // `m.room.create` should only occur once per room and it has special rendering
                // so we do not group it.
                !matches!(
                    other_state.content(),
                    AnyOtherStateEventContentChange::RoomCreate(_)
                )
            }
            _ => self.is_unparsed_policy_server_change(),
        }
    }

    /// Whether this is the `m.room.create` event of the room.
    pub(crate) fn is_room_create(&self) -> bool {
        match self.item().content() {
            TimelineItemContent::OtherState(other_state) => {
                matches!(
                    other_state.content(),
                    AnyOtherStateEventContentChange::RoomCreate(_),
                )
            }
            _ => false,
        }
    }

    /// The membership change, if this is an `m.room.member` event that contains
    /// one.
    pub(crate) fn membership_change(&self) -> Option<MembershipChange> {
        match self.item().content() {
            TimelineItemContent::MembershipChange(membership_change) => membership_change.change(),
            _ => None,
        }
    }

    /// The media message of this event, if any.
    pub(crate) fn media_message(&self) -> Option<MediaMessage> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                MsgLikeKind::Message(message) => MediaMessage::from_message(message.msgtype()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether this event might contain an `@room` mention.
    ///
    /// This means that either it does not have intentional mentions, or it has
    /// intentional mentions and `room` is set to `true`.
    pub(crate) fn can_contain_at_room(&self) -> bool {
        self.item().content().can_contain_at_room()
    }

    /// Whether this event can show a header.
    pub(crate) fn can_show_header(&self) -> bool {
        // The core has no header for a poll, because it had no polls when
        // the rule was written; a poll is said by somebody like any message.
        self.item().content().can_show_header() || self.is_poll()
    }

    /// Get the ID of the event this event replies to, if any.
    pub(crate) fn reply_to_id(&self) -> Option<OwnedEventId> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => {
                msg_like.in_reply_to.as_ref().map(|d| d.event_id.clone())
            }
            _ => None,
        }
    }

    /// The summary of the thread this event is the root of, as the SDK
    /// keeps it.
    ///
    /// Since `matrix-sdk` 0.20 it counts the replies the SDK holds, and an
    /// event read back from the event cache has none unless the thread was
    /// loaded here: the `m.thread` aggregation the server bundles with the
    /// root is only read off an event that just came from the network. So
    /// this is not what to count the replies with; that is
    /// [`Self::thread_replies()`].
    fn thread_summary(&self) -> Option<ThreadSummary> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => msg_like.thread_summary.clone(),
            _ => None,
        }
    }

    /// The number of replies in the thread this event is the root of; zero
    /// when it is the root of none.
    ///
    /// The larger of what the SDK's summary says and what the homeserver
    /// counts, which the core asks for when the room is opened. A change of
    /// the homeserver's number is announced through `item-changed`.
    pub(crate) fn thread_replies(&self) -> u32 {
        let held_here = self.thread_summary().map(|summary| summary.num_replies);

        self.room()
            .core()
            .thread_counts()
            .replies(self.event_id().as_deref(), held_here)
    }

    /// The authenticity verdict on this event.
    ///
    /// The SDK computes it for every item of an encrypted room: whether the
    /// sending device is known and signed, whether the sender is verified,
    /// and whether the event was encrypted at all. The non-strict mode is
    /// asked for, the same bar the other clients present by default.
    pub(crate) fn shield(&self) -> TimelineEventShieldState {
        self.item().get_shield(false)
    }

    /// The root of the thread this event belongs to, if any.
    ///
    /// This is the thread the event is *in*; an event that is itself the root
    /// of a thread carries a [`Self::thread_summary()`] instead.
    pub(crate) fn thread_root(&self) -> Option<OwnedEventId> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => msg_like.thread_root.clone(),
            _ => None,
        }
    }

    /// Get the details of the event this event replies to, if any.
    ///
    /// Returns `None(_)` if this event is not a reply.
    pub(crate) fn reply_to_event_content(&self) -> Option<TimelineDetails<Box<EmbeddedEvent>>> {
        match self.item().content() {
            TimelineItemContent::MsgLike(msg_like) => {
                msg_like.in_reply_to.as_ref().map(|d| d.event.clone())
            }
            _ => None,
        }
    }

    /// Fetch missing details for this event.
    ///
    /// This is a no-op if called for a local event.
    pub(crate) async fn fetch_missing_details(&self) -> Result<(), TimelineError> {
        let Some(event_id) = self.event_id() else {
            return Ok(());
        };

        let timeline = self.timeline().matrix_timeline();
        spawn_tokio!(async move { timeline.fetch_details_for_event(&event_id).await })
            .await
            .expect("task was not aborted")
    }

    /// Whether this event can be replied to.
    pub(crate) fn can_be_replied_to(&self) -> bool {
        let item = self.item();

        // We only allow to reply to messages, stickers and polls.
        let content = item.content();
        if !content.is_message() && !content.is_sticker() && !self.is_poll() {
            return false;
        }

        // The SDK API has its own rules.
        if !item.can_be_replied_to() {
            return false;
        }

        // Finally, check that the current permissions allow us to send messages.
        self.room().permissions().can_send_message()
    }

    /// Whether this event can be reacted to.
    pub(crate) fn can_be_reacted_to(&self) -> bool {
        // We only allow to react to messages, stickers and polls.
        let item = self.item();
        let content = item.content();
        if !content.is_message() && !content.is_sticker() && !self.is_poll() {
            return false;
        }

        // We cannot react to an event that is being sent.
        if self.event_id().is_none() {
            return false;
        }

        // Finally, check that the current permissions allow us to send messages.
        self.room().permissions().can_send_reaction()
    }

    /// Whether this event can be redacted.
    ///
    /// This uses the raw JSON to be able to redact even events that failed to
    /// deserialize.
    pub(crate) fn can_be_redacted(&self) -> bool {
        let Some(raw) = self.raw() else {
            // Events without raw JSON are already redacted events, and events that are not
            // sent yet, we can ignore them.
            return false;
        };

        let is_redacted = match raw.get_field::<UnsignedRedactedDeHelper>("unsigned") {
            Ok(Some(unsigned)) => unsigned.redacted_because.is_some(),
            Ok(None) => {
                debug!("Missing unsigned field in event");
                false
            }
            Err(error) => {
                error!("Could not deserialize unsigned field in event: {error}");
                false
            }
        };
        if is_redacted {
            // There is no point in redacting it twice.
            return false;
        }

        match raw.get_field::<TimelineEventType>("type") {
            Ok(Some(t)) => !NON_REDACTABLE_EVENTS.contains(&t),
            Ok(None) => {
                debug!("Missing type field in event");
                true
            }
            Err(error) => {
                error!("Could not deserialize type field in event: {error}");
                true
            }
        }
    }

    /// Whether this `Event` can count as an unread message.
    ///
    /// This follows the algorithm in [MSC2654], excluding events that we don't
    /// show in the timeline.
    ///
    /// [MSC2654]: https://github.com/matrix-org/matrix-spec-proposals/pull/2654
    pub(crate) fn counts_as_unread(&self) -> bool {
        let item = self.item();
        item.is_remote_event() && item.content().counts_as_unread()
    }

    /// The `matrix.to` URI representation for this event.
    ///
    /// Returns `None` if we don't have the ID of the event.
    pub(crate) async fn matrix_to_uri(&self) -> Option<MatrixToUri> {
        Some(self.room().matrix_to_event_uri(self.event_id()?).await)
    }

    /// Listen to the signal emitted when the SDK item changed.
    pub(crate) fn connect_item_changed<F: Fn(&Self) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "item-changed",
            true,
            closure_local!(move |obj: Self| {
                f(&obj);
            }),
        )
    }
}

/// Convert raw JSON to a pretty-formatted JSON string.
fn raw_to_pretty_string<T>(raw: &Raw<T>) -> String {
    // We have to convert it to a Value, because a RawValue cannot be
    // pretty-printed.
    let json = serde_json::to_value(raw).unwrap();

    serde_json::to_string_pretty(&json).unwrap()
}

/// List of events that should not be redacted to avoid bricking a room.
const NON_REDACTABLE_EVENTS: &[TimelineEventType] = &[
    TimelineEventType::RoomCreate,
    TimelineEventType::RoomEncryption,
    TimelineEventType::RoomServerAcl,
];

/// A helper type to know whether an event was redacted.
#[derive(Deserialize)]
struct UnsignedRedactedDeHelper {
    redacted_because: Option<IgnoredAny>,
}

/// A helper type to read the relation of a stable poll event.
#[derive(Deserialize)]
struct PollRelationDeHelper {
    #[serde(rename = "m.relates_to")]
    relates_to: Option<PollRelationTargetDeHelper>,
}

/// The relation inside a [`PollRelationDeHelper`].
#[derive(Deserialize)]
struct PollRelationTargetDeHelper {
    rel_type: Option<String>,
    event_id: Option<IgnoredAny>,
}
