//! Extension traits for Matrix types.
//!
//! The application's `utils/matrix/ext_traits.rs` minus its one GTK piece
//! (the `GVariant` conversions for `TimelineEventItemId`, which stay with
//! the widgets).

use matrix_sdk_ui::timeline::{
    EventTimelineItem, MembershipChange, Message, MsgLikeKind, TimelineItemContent,
};
use ruma::{
    UserId,
    events::{
        AnySyncTimelineEvent,
        room::message::{FormattedBody, MessageType},
    },
    serde::Raw,
};
use serde::Deserialize;

use crate::utils::StrMutExt;

/// Helper trait for types possibly containing an `@room` mention.
pub trait AtMentionExt {
    /// Whether this event might contain an `@room` mention.
    ///
    /// This means that either it does not have intentional mentions, or it has
    /// intentional mentions and `room` is set to `true`.
    fn can_contain_at_room(&self) -> bool;
}

impl AtMentionExt for TimelineItemContent {
    fn can_contain_at_room(&self) -> bool {
        match self {
            TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                MsgLikeKind::Message(message) => message.can_contain_at_room(),
                _ => false,
            },
            _ => false,
        }
    }
}

impl AtMentionExt for Message {
    fn can_contain_at_room(&self) -> bool {
        self.mentions().is_none_or(|mentions| mentions.room)
    }
}

/// Extension trait for [`TimelineItemContent`].
pub trait TimelineItemContentExt {
    /// Whether this content can count as an unread message.
    ///
    /// This follows the algorithm in [MSC2654], excluding events that we do not
    /// show in the timeline.
    ///
    /// [MSC2654]: https://github.com/matrix-org/matrix-spec-proposals/pull/2654
    fn counts_as_unread(&self) -> bool;

    /// Whether this content can count as the latest activity in a room.
    ///
    /// This includes content that counts as unread, plus membership changes for
    /// our own user towards joining a room, so that freshly joined rooms are at
    /// the top of the list.
    fn counts_as_activity(&self, own_user_id: &UserId) -> bool;

    /// Whether we can show the header for this content.
    fn can_show_header(&self) -> bool;

    /// Whether this content is edited.
    fn is_edited(&self) -> bool;

    /// Whether this is the placeholder a removed message leaves: the row
    /// that the "show removed messages" setting takes away.
    fn is_removed_message(&self) -> bool;
}

impl TimelineItemContentExt for TimelineItemContent {
    fn counts_as_unread(&self) -> bool {
        match self {
            TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                MsgLikeKind::Message(message) => {
                    !matches!(message.msgtype(), MessageType::Notice(_))
                }
                MsgLikeKind::Sticker(_) | MsgLikeKind::Poll(_) => true,
                // The stable form of a poll, which the SDK holds as an
                // event of a type it does not know. Its votes and its end
                // are not something new to read.
                MsgLikeKind::Other(other) => {
                    *other.event_type() == ruma::events::MessageLikeEventType::PollStart
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn counts_as_activity(&self, own_user_id: &UserId) -> bool {
        if self.counts_as_unread() {
            return true;
        }

        match self {
            TimelineItemContent::MembershipChange(membership) => {
                if membership.user_id() != own_user_id {
                    return false;
                }

                // We need to bump the room for every meaningful change towards joining a room.
                //
                // The change cannot be computed in two cases:
                // - This is the first membership event for our user in the room: we need to
                //   count it.
                // - The event was redacted: we do not know if we should count it or not, so we
                //   count it too for simplicity.
                membership.change().is_none_or(|change| {
                    matches!(
                        change,
                        MembershipChange::Joined
                            | MembershipChange::Unbanned
                            | MembershipChange::Invited
                            | MembershipChange::InvitationAccepted
                            | MembershipChange::KnockAccepted
                            | MembershipChange::Knocked
                    )
                })
            }
            _ => false,
        }
    }

    fn is_removed_message(&self) -> bool {
        matches!(
            self,
            TimelineItemContent::MsgLike(msg_like) if matches!(msg_like.kind, MsgLikeKind::Redacted)
        )
    }

    fn can_show_header(&self) -> bool {
        match self {
            TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
                MsgLikeKind::Message(message) => {
                    matches!(
                        message.msgtype(),
                        MessageType::Audio(_)
                            | MessageType::File(_)
                            | MessageType::Image(_)
                            | MessageType::Location(_)
                            | MessageType::Notice(_)
                            | MessageType::Text(_)
                            | MessageType::Video(_)
                    )
                }
                // A removed message is still somebody's: the row says whose
                // it was, now that a removal leaves a row.
                MsgLikeKind::Sticker(_)
                | MsgLikeKind::UnableToDecrypt(_)
                | MsgLikeKind::Redacted => true,
                _ => false,
            },
            _ => false,
        }
    }

    fn is_edited(&self) -> bool {
        match self {
            TimelineItemContent::MsgLike(msg_like) => {
                matches!(&msg_like.kind, MsgLikeKind::Message(message) if message.is_edited())
            }
            _ => false,
        }
    }
}

/// Extension trait for [`EventTimelineItem`].
pub trait EventTimelineItemExt {
    /// The JSON source for the latest edit of this item, if any.
    fn latest_edit_raw(&self) -> Option<Raw<AnySyncTimelineEvent>>;
}

impl EventTimelineItemExt for EventTimelineItem {
    /// The JSON source for the latest edit of this event, if any.
    fn latest_edit_raw(&self) -> Option<Raw<AnySyncTimelineEvent>> {
        if let Some(raw) = self.latest_edit_json() {
            return Some(raw.clone());
        }

        self.original_json()?
            .get_field::<RawUnsigned>("unsigned")
            .ok()
            .flatten()?
            .relations?
            .replace
    }
}

/// Raw unsigned event data.
///
/// Used as a fallback to get the JSON of the latest edit.
#[derive(Debug, Clone, Deserialize)]
struct RawUnsigned {
    #[serde(rename = "m.relations")]
    relations: Option<RawBundledRelations>,
}

/// Raw bundled event relations.
///
/// Used as a fallback to get the JSON of the latest edit.
#[derive(Debug, Clone, Deserialize)]
struct RawBundledRelations {
    #[serde(rename = "m.replace")]
    replace: Option<Raw<AnySyncTimelineEvent>>,
}

/// Extension trait for `Option<FormattedBody>`.
pub trait FormattedBodyExt {
    /// Clean the body in the `FormattedBody`.
    ///
    /// Replaces it with `None` if the body is empty after being cleaned.
    fn clean_string(&mut self);
}

impl FormattedBodyExt for Option<FormattedBody> {
    fn clean_string(&mut self) {
        self.take_if(|formatted| {
            formatted.body.clean_string();
            formatted.body.is_empty()
        });
    }
}
