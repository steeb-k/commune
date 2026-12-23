//! Polls, as the room history draws them.
//!
//! A poll is three kinds of event — a start, any number of responses, an
//! end — and what is drawn is none of them: it is the question with the
//! answers counted. [`Poll`] is that, computed, and is the same for both
//! of the forms a poll comes in:
//!
//! * the unstable `org.matrix.msc3381.poll.*` events, which the SDK's timeline
//!   aggregates itself into a `PollState`; and
//! * the stable `m.poll.*` events of the specification, which the SDK does not
//!   aggregate at all — it shows each as an event of a type it does not know.
//!   Those are aggregated here, from the timeline's own items.
//!
//! The counting follows the specification either way: the latest response
//! of each user counts, a response naming an answer the poll does not have
//! is spoiled, selections past the maximum are dropped, and nothing sent
//! after the end is counted.
//!
//! Nothing in this module draws. `doc/polls.md` is the ledger.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use matrix_sdk_ui::timeline::{
    EventTimelineItem, MsgLikeKind, PollState, TimelineItem as SdkTimelineItem, TimelineItemContent,
};
use ruma::{
    OwnedEventId, OwnedUserId, UserId,
    events::{MessageLikeEventType, poll::start::PollKind as RumaPollKind},
};
use serde_json::Value;

use super::TimelineError;
use crate::UserFacingError;

/// The fewest answers a poll made here has.
///
/// The specification takes a poll of one answer; nobody means to ask one.
pub const MIN_POLL_ANSWERS: usize = 2;

/// The most answers a poll has, per the specification: a client truncates
/// the list of a poll that has more.
pub const MAX_POLL_ANSWERS: usize = 20;

/// Whether polls are let into the timelines.
static POLLS_IN_TIMELINES: AtomicBool = AtomicBool::new(false);

/// Let polls into the timelines built from now on, or keep them out.
///
/// Off unless the embedder turns it on, because a timeline with polls in
/// it holds items an embedder has to know about: a poll, and — for the
/// stable form — its responses, its end and its edits as items of their
/// own, which [`StablePolls`] folds into the poll and names as hidden. An
/// embedder that draws polls turns this on once, before it opens a room.
pub fn set_polls_in_timelines(enabled: bool) {
    POLLS_IN_TIMELINES.store(enabled, Ordering::Relaxed);
}

/// Whether polls are let into the timelines.
#[must_use]
pub fn polls_in_timelines() -> bool {
    POLLS_IN_TIMELINES.load(Ordering::Relaxed)
}

/// When the results of a poll may be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollKind {
    /// The votes are visible while the poll runs.
    Disclosed,
    /// The votes are visible once the poll has ended.
    Undisclosed,
}

impl PollKind {
    /// The kind a string of the specification names. One this version does
    /// not know is undisclosed, as the specification asks.
    fn from_wire(kind: Option<&str>) -> Self {
        match kind {
            Some("m.disclosed" | "org.matrix.msc3381.poll.disclosed") => Self::Disclosed,
            _ => Self::Undisclosed,
        }
    }
}

impl From<&RumaPollKind> for PollKind {
    fn from(kind: &RumaPollKind) -> Self {
        match kind {
            RumaPollKind::Disclosed => Self::Disclosed,
            _ => Self::Undisclosed,
        }
    }
}

impl From<PollKind> for RumaPollKind {
    fn from(kind: PollKind) -> Self {
        match kind {
            PollKind::Disclosed => Self::Disclosed,
            PollKind::Undisclosed => Self::Undisclosed,
        }
    }
}

/// Which events a poll is made of, and so which it is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollForm {
    /// `org.matrix.msc3381.poll.start` and its relatives.
    Unstable,
    /// `m.poll.start` and its relatives.
    Stable,
}

/// One answer of a poll, counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollAnswer {
    /// The ID a response names the answer by.
    pub id: String,
    /// The words of the answer.
    pub text: String,
    /// How many users voted for it; zero while the results may not be
    /// shown.
    pub votes: u64,
    /// Who voted for it, each user once; empty while the results may not
    /// be shown, exactly as `votes` is zero then.
    ///
    /// In the order the votes that count were cast for a stable poll. For
    /// an unstable one the order is the SDK's, which is by user ID: it
    /// keeps the time of each response to itself.
    pub voters: Vec<OwnedUserId>,
    /// Whether our own user's vote counts for it.
    pub is_own_vote: bool,
    /// Whether the poll has ended and no answer has more votes.
    pub is_winner: bool,
}

/// A poll, as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four separate facts about a poll, each read on its own"
)]
pub struct Poll {
    /// What is asked.
    pub question: String,
    /// When the results may be seen.
    pub kind: PollKind,
    /// How many answers one user may choose.
    pub max_selections: u64,
    /// The answers, in the order they were written.
    pub answers: Vec<PollAnswer>,
    /// How many users have a vote that counts.
    pub total_voters: u64,
    /// Whether the poll has ended.
    pub is_ended: bool,
    /// When it ended, in milliseconds since the Unix epoch.
    pub end_time: Option<u64>,
    /// Whether the counts may be shown: always for a disclosed poll, and
    /// once it has ended for an undisclosed one. While this is false every
    /// answer's `votes` is zero and none is a winner, so that a view cannot
    /// show by accident what the poll's author asked to keep back.
    pub results_visible: bool,
    /// Whether the poll was edited after it was sent.
    pub is_edited: bool,
    /// Which events the poll is made of.
    pub form: PollForm,
}

/// What a poll asks, before anybody has answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollDefinition {
    /// What is asked.
    pub question: String,
    /// When the results may be seen.
    pub kind: PollKind,
    /// How many answers one user may choose.
    pub max_selections: u64,
    /// The answers: the ID of each, and its words.
    pub answers: Vec<(String, String)>,
}

/// One response to a poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollVote {
    /// Who answered.
    pub sender: OwnedUserId,
    /// When the server received the response, in milliseconds since the
    /// Unix epoch.
    pub timestamp: u64,
    /// The IDs of the answers chosen.
    pub selections: Vec<String>,
}

/// Count the given responses to the given poll: for each answer, the users
/// whose vote counts for it, each once, in the order those votes were cast
/// — by the time of the response that counts, and by user ID where two
/// have one time.
///
/// The specification's rules, which are also `ruma`'s: a response after
/// the end is ignored; of several responses from one user the latest
/// counts, and the first of two with the same timestamp; a response that
/// names an answer the poll does not have is spoiled, and its sender has
/// no vote; selections past the maximum are dropped; a response with no
/// selection takes the vote back.
#[must_use]
pub fn tally(
    definition: &PollDefinition,
    votes: &[PollVote],
    end_time: Option<u64>,
) -> HashMap<String, Vec<OwnedUserId>> {
    let known = definition
        .answers
        .iter()
        .map(|(id, _)| id.as_str())
        .collect::<HashSet<_>>();
    let max = usize::try_from(definition.max_selections.max(1)).unwrap_or(usize::MAX);

    let mut latest = HashMap::<&UserId, &PollVote>::new();
    for vote in votes {
        if end_time.is_some_and(|end| vote.timestamp > end) {
            continue;
        }
        match latest.get(&*vote.sender) {
            Some(kept) if kept.timestamp >= vote.timestamp => {}
            _ => {
                latest.insert(&vote.sender, vote);
            }
        }
    }

    let mut results = definition
        .answers
        .iter()
        .map(|(id, _)| (id.clone(), Vec::<OwnedUserId>::new()))
        .collect::<HashMap<_, _>>();
    let mut latest = latest.into_iter().collect::<Vec<_>>();
    latest.sort_unstable_by_key(|(sender, vote)| (vote.timestamp, *sender));
    for (sender, vote) in latest {
        if vote
            .selections
            .iter()
            .any(|selection| !known.contains(selection.as_str()))
        {
            continue;
        }
        for selection in vote.selections.iter().take(max) {
            if let Some(voters) = results.get_mut(selection) {
                // A response may name one answer twice; it is one vote.
                if voters
                    .last()
                    .is_none_or(|last| last.as_str() != sender.as_str())
                {
                    voters.push(sender.to_owned());
                }
            }
        }
    }

    results
}

impl Poll {
    /// The poll with the given definition and the given voters of each
    /// answer — each user once an answer, in the order they are to be
    /// listed — as our own user sees it.
    #[must_use]
    pub fn new(
        definition: PollDefinition,
        voters: &HashMap<String, Vec<OwnedUserId>>,
        end_time: Option<u64>,
        is_edited: bool,
        form: PollForm,
        own_user_id: Option<&UserId>,
    ) -> Self {
        let is_ended = end_time.is_some();
        let results_visible = is_ended || definition.kind == PollKind::Disclosed;
        let total_voters = voters
            .values()
            .flat_map(|users| users.iter())
            .collect::<HashSet<_>>()
            .len() as u64;
        let most = voters.values().map(Vec::len).max().unwrap_or(0);

        let answers = definition
            .answers
            .into_iter()
            .take(MAX_POLL_ANSWERS)
            .map(|(id, text)| {
                let users = voters.get(&id);
                let count = users.map_or(0, Vec::len);
                PollAnswer {
                    votes: if results_visible { count as u64 } else { 0 },
                    // Withheld with the counts: a name is a count of one.
                    voters: users
                        .filter(|_| results_visible)
                        .cloned()
                        .unwrap_or_default(),
                    is_own_vote: own_user_id
                        .zip(users)
                        .is_some_and(|(own, users)| users.iter().any(|user| user == own)),
                    is_winner: is_ended && count > 0 && count == most,
                    id,
                    text,
                }
            })
            .collect();

        Self {
            question: definition.question,
            kind: definition.kind,
            max_selections: definition.max_selections.max(1),
            answers,
            total_voters,
            is_ended,
            end_time,
            results_visible,
            is_edited,
            form,
        }
    }

    /// The poll the SDK aggregated out of the unstable events.
    #[must_use]
    pub fn from_state(state: &PollState, own_user_id: Option<&UserId>) -> Self {
        let results = state.results();

        let voters = results
            .votes
            .into_iter()
            .map(|(answer, users)| {
                (
                    answer,
                    users
                        .into_iter()
                        .filter_map(|user| UserId::parse(user).ok())
                        .collect(),
                )
            })
            .collect();
        let definition = PollDefinition {
            question: results.question,
            kind: PollKind::from(&results.kind),
            max_selections: results.max_selections,
            answers: results
                .answers
                .into_iter()
                .map(|answer| (answer.id, answer.text))
                .collect(),
        };

        Self::new(
            definition,
            &voters,
            results.end_time.map(|time| time.get().into()),
            results.has_been_edited,
            PollForm::Unstable,
            own_user_id,
        )
    }

    /// The IDs of the answers our own user's vote counts for.
    #[must_use]
    pub fn own_selections(&self) -> Vec<String> {
        self.answers
            .iter()
            .filter(|answer| answer.is_own_vote)
            .map(|answer| answer.id.clone())
            .collect()
    }

    /// What our own user's selections become when the given answer is
    /// pressed, or `None` when the press changes nothing.
    ///
    /// Pressing a chosen answer takes it back. Pressing another chooses it:
    /// in place of the one chosen when the poll takes a single answer, and
    /// beside the others when it takes several and there is room for one
    /// more. A poll that has ended takes no press at all.
    #[must_use]
    pub fn toggled(&self, answer_id: &str) -> Option<Vec<String>> {
        toggle_poll_selection(
            &self.own_selections(),
            answer_id,
            self.max_selections,
            self.is_ended,
            self.answers.iter().map(|answer| answer.id.as_str()),
        )
    }

    /// The given selections as a response may carry them: each once, in the
    /// order given.
    ///
    /// Refused rather than repaired when they name an answer the poll does
    /// not have or are more than it takes — such a response is spoiled or
    /// cut short by every client that counts it, so sending it would vote
    /// for something other than what was asked for.
    pub fn valid_selections(&self, selections: &[String]) -> Result<Vec<String>, PollError> {
        if self.is_ended {
            return Err(PollError::Ended);
        }

        let mut valid = Vec::<String>::with_capacity(selections.len());
        for selection in selections {
            if !self.answers.iter().any(|answer| answer.id == *selection) {
                return Err(PollError::UnknownAnswer);
            }
            if !valid.contains(selection) {
                valid.push(selection.clone());
            }
        }

        if valid.len() as u64 > self.max_selections {
            return Err(PollError::TooManySelections {
                max: self.max_selections,
            });
        }

        Ok(valid)
    }

    /// The words an end event carries for clients that do not count the
    /// votes themselves.
    #[must_use]
    pub fn end_text(&self) -> String {
        // The counts are ours to name only where everybody may see them:
        // ending an undisclosed poll discloses it, and a disclosed one was
        // never hidden.
        let top = self
            .answers
            .iter()
            .map(|answer| answer.votes)
            .max()
            .filter(|votes| *votes > 0);
        let leaders = top.map_or_else(Vec::new, |top| {
            self.answers
                .iter()
                .filter(|answer| answer.votes == top)
                .collect::<Vec<_>>()
        });

        match leaders.as_slice() {
            [leader] => format!("The poll has ended. Top answer: {}", leader.text),
            _ => "The poll has ended.".to_owned(),
        }
    }
}

/// The selection logic of [`Poll::toggled()`], on its parts: what the
/// `current` selections become when the given answer is pressed, in a poll
/// with the given answers that takes `max_selections` of them.
///
/// Apart from the poll so that a view that shows a vote before the server
/// has it can press against what it shows.
#[must_use]
pub fn toggle_poll_selection<'a>(
    current: &[String],
    answer_id: &str,
    max_selections: u64,
    is_ended: bool,
    mut answers: impl Iterator<Item = &'a str>,
) -> Option<Vec<String>> {
    if is_ended || !answers.any(|id| id == answer_id) {
        return None;
    }

    if current.iter().any(|id| id == answer_id) {
        return Some(
            current
                .iter()
                .filter(|id| *id != answer_id)
                .cloned()
                .collect(),
        );
    }

    if max_selections <= 1 {
        return Some(vec![answer_id.to_owned()]);
    }
    if current.len() as u64 >= max_selections {
        return None;
    }

    let mut selections = current.to_vec();
    selections.push(answer_id.to_owned());
    Some(selections)
}

/// A poll to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPoll {
    /// What is asked.
    pub question: String,
    /// The words of each answer, in order.
    pub answers: Vec<String>,
    /// When the results may be seen.
    pub kind: PollKind,
    /// How many answers one user may choose.
    pub max_selections: u64,
}

impl NewPoll {
    /// The poll as it can be sent: trimmed, the blank answers gone, and the
    /// number of selections brought within the number of answers.
    pub fn validated(self) -> Result<Self, PollError> {
        let question = self.question.trim().to_owned();
        if question.is_empty() {
            return Err(PollError::NoQuestion);
        }

        let answers = self
            .answers
            .iter()
            .map(|answer| answer.trim().to_owned())
            .filter(|answer| !answer.is_empty())
            .collect::<Vec<_>>();
        if answers.len() < MIN_POLL_ANSWERS {
            return Err(PollError::TooFewAnswers);
        }
        if answers.len() > MAX_POLL_ANSWERS {
            return Err(PollError::TooManyAnswers);
        }

        let max_selections = self.max_selections.clamp(1, answers.len() as u64);

        Ok(Self {
            question,
            answers,
            kind: self.kind,
            max_selections,
        })
    }

    /// The words the poll carries for clients that do not draw polls: the
    /// question, and the answers numbered under it.
    #[must_use]
    pub fn fallback_text(&self) -> String {
        let mut text = self.question.clone();
        for (index, answer) in self.answers.iter().enumerate() {
            text.push_str(&format!("\n{}. {answer}", index + 1));
        }
        text
    }
}

/// An error encountered while acting on a poll.
#[derive(Debug, thiserror::Error)]
pub enum PollError {
    /// The event is not a poll, or not one this timeline holds.
    #[error("the event is not a poll in this timeline")]
    NotAPoll,
    /// The poll has ended.
    #[error("the poll has ended")]
    Ended,
    /// Our own user may not end the poll: it is somebody else's, and the
    /// room does not let us remove other people's messages.
    #[error("ending this poll is not allowed")]
    NotAllowed,
    /// A selection names an answer the poll does not have.
    #[error("the poll has no such answer")]
    UnknownAnswer,
    /// More answers were selected than the poll takes.
    #[error("the poll takes {max} selections")]
    TooManySelections {
        /// How many the poll takes.
        max: u64,
    },
    /// A poll needs a question.
    #[error("the poll has no question")]
    NoQuestion,
    /// A poll needs at least [`MIN_POLL_ANSWERS`] answers.
    #[error("the poll has too few answers")]
    TooFewAnswers,
    /// A poll has at most [`MAX_POLL_ANSWERS`] answers.
    #[error("the poll has too many answers")]
    TooManyAnswers,
    /// The timeline could not send.
    #[error(transparent)]
    Timeline(#[from] TimelineError),
}

impl UserFacingError for PollError {
    fn to_user_facing(&self) -> String {
        match self {
            Self::NotAPoll => "This is not a poll".to_owned(),
            Self::Ended => "The poll has ended".to_owned(),
            Self::NotAllowed => "Only the poll's author or a moderator can end it".to_owned(),
            Self::UnknownAnswer => "The poll has no such answer".to_owned(),
            Self::TooManySelections { max: 1 } => "This poll takes one answer".to_owned(),
            Self::TooManySelections { max } => format!("This poll takes up to {max} answers"),
            Self::NoQuestion => "A poll needs a question".to_owned(),
            Self::TooFewAnswers => format!("A poll needs at least {MIN_POLL_ANSWERS} answers"),
            Self::TooManyAnswers => format!("A poll has at most {MAX_POLL_ANSWERS} answers"),
            Self::Timeline(_) => "Could not send to the poll".to_owned(),
        }
    }
}

/// What a stable poll event says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StablePollContent {
    /// `m.poll.start`: a poll.
    Start(PollDefinition),
    /// `m.poll.start` replacing another: the poll, edited.
    Edit {
        /// The poll replaced.
        target: OwnedEventId,
        /// What it asks now.
        definition: PollDefinition,
    },
    /// `m.poll.response`: a vote.
    Response {
        /// The poll voted in.
        target: OwnedEventId,
        /// The IDs of the answers chosen.
        selections: Vec<String>,
    },
    /// `m.poll.end`: the end of a poll.
    End {
        /// The poll ended.
        target: OwnedEventId,
    },
}

impl StablePollContent {
    /// Read the content of an event of the given type, if it is a stable
    /// poll event that says something.
    #[must_use]
    pub fn parse(event_type: &str, content: &Value) -> Option<Self> {
        let relation = content.get("m.relates_to");
        let related = |rel_type: &str| {
            relation
                .filter(|relation| {
                    relation.get("rel_type").and_then(Value::as_str) == Some(rel_type)
                })
                .and_then(|relation| relation.get("event_id"))
                .and_then(Value::as_str)
                .and_then(|event_id| ruma::EventId::parse(event_id).ok())
        };

        match event_type {
            "m.poll.start" => {
                if let Some(target) = related("m.replace") {
                    let definition = stable_definition(content.get("m.new_content")?)?;
                    Some(Self::Edit { target, definition })
                } else {
                    stable_definition(content).map(Self::Start)
                }
            }
            "m.poll.response" => {
                let target = related("m.reference")?;
                let selections = content
                    .get("m.selections")?
                    .as_array()?
                    .iter()
                    .filter_map(|selection| selection.as_str().map(ToOwned::to_owned))
                    .collect();
                Some(Self::Response { target, selections })
            }
            "m.poll.end" => related("m.reference").map(|target| Self::End { target }),
            _ => None,
        }
    }
}

/// The plain text of an `m.text` content block.
///
/// The block is a list of representations; the plain one is the one with
/// no MIME type or with `text/plain`, and the first of any kind is better
/// than nothing.
fn text_block(block: Option<&Value>) -> Option<String> {
    let representations = block?.as_array()?;

    representations
        .iter()
        .find(|representation| {
            matches!(
                representation.get("mimetype").and_then(Value::as_str),
                None | Some("text/plain")
            )
        })
        .or_else(|| representations.first())
        .and_then(|representation| representation.get("body"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

/// The definition in the content of a stable `m.poll.start`.
fn stable_definition(content: &Value) -> Option<PollDefinition> {
    let poll = content.get("m.poll")?;

    let question = text_block(poll.get("question")?.get("m.text"))?;
    let answers = poll
        .get("answers")?
        .as_array()?
        .iter()
        .filter_map(|answer| {
            Some((
                answer.get("m.id")?.as_str()?.to_owned(),
                text_block(answer.get("m.text"))?,
            ))
        })
        .take(MAX_POLL_ANSWERS)
        .collect::<Vec<_>>();
    if answers.is_empty() {
        return None;
    }

    Some(PollDefinition {
        question,
        kind: PollKind::from_wire(poll.get("kind").and_then(Value::as_str)),
        max_selections: poll
            .get("max_selections")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .max(1),
        answers,
    })
}

/// One stable poll event of a timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StablePollEvent {
    /// The ID of the event, once the server gave it one.
    pub event_id: Option<OwnedEventId>,
    /// Who sent it.
    pub sender: OwnedUserId,
    /// When the server received it, in milliseconds since the Unix epoch.
    pub timestamp: u64,
    /// What it says.
    pub content: StablePollContent,
}

/// Aggregate the given stable poll events: every poll among them, by the
/// ID of its start event, as our own user sees it.
///
/// `may_end` says whether the given user may end a poll that is not their
/// own — whether the room lets them remove other people's messages, which
/// is the specification's test. An end from anybody else is ignored, as is
/// an edit by anybody but the poll's author and an edit made after the end.
#[must_use]
pub fn aggregate_stable_polls(
    events: &[StablePollEvent],
    own_user_id: Option<&UserId>,
    may_end: &dyn Fn(&UserId) -> bool,
) -> HashMap<OwnedEventId, Poll> {
    let mut polls = HashMap::new();

    for start in events {
        let (Some(start_id), StablePollContent::Start(definition)) =
            (&start.event_id, &start.content)
        else {
            continue;
        };

        // The first end that counts is the end.
        let end_time = events
            .iter()
            .filter(|event| {
                matches!(&event.content, StablePollContent::End { target } if target == start_id)
                    && (event.sender == start.sender || may_end(&event.sender))
            })
            .map(|event| event.timestamp)
            .min();

        // The latest edit by the author, made while the poll was open.
        let edit = events
            .iter()
            .filter_map(|event| match &event.content {
                StablePollContent::Edit { target, definition }
                    if target == start_id
                        && event.sender == start.sender
                        && end_time.is_none_or(|end| event.timestamp <= end) =>
                {
                    Some((event.timestamp, definition))
                }
                _ => None,
            })
            .max_by_key(|(timestamp, _)| *timestamp)
            .map(|(_, definition)| definition);

        let votes = events
            .iter()
            .filter_map(|event| match &event.content {
                StablePollContent::Response { target, selections } if target == start_id => {
                    Some(PollVote {
                        sender: event.sender.clone(),
                        timestamp: event.timestamp,
                        selections: selections.clone(),
                    })
                }
                _ => None,
            })
            .collect::<Vec<_>>();

        let definition = edit.unwrap_or(definition).clone();
        let voters = tally(&definition, &votes, end_time);

        polls.insert(
            start_id.clone(),
            Poll::new(
                definition,
                &voters,
                end_time,
                edit.is_some(),
                PollForm::Stable,
                own_user_id,
            ),
        );
    }

    polls
}

/// Which stable poll event the given timeline item is, by its type alone.
///
/// The SDK holds an event of a type it does not aggregate as "another
/// message-like event" and keeps nothing of it but the type; the rest is
/// read from the event's JSON, which a local echo does not have.
fn stable_poll_type(event: &EventTimelineItem) -> Option<&'static str> {
    let TimelineItemContent::MsgLike(msg_like) = event.content() else {
        return None;
    };
    let MsgLikeKind::Other(other) = &msg_like.kind else {
        return None;
    };

    match other.event_type() {
        MessageLikeEventType::PollStart => Some("m.poll.start"),
        MessageLikeEventType::PollResponse => Some("m.poll.response"),
        MessageLikeEventType::PollEnd => Some("m.poll.end"),
        _ => None,
    }
}

/// The stable poll event the given timeline item is, if it is one.
fn stable_poll_event(event: &EventTimelineItem) -> Option<StablePollEvent> {
    let event_type = stable_poll_type(event)?;
    let json = event.original_json()?.deserialize_as::<Value>().ok()?;
    let content = StablePollContent::parse(event_type, json.get("content")?)?;

    Some(StablePollEvent {
        event_id: event.event_id().map(ToOwned::to_owned),
        sender: event.sender().to_owned(),
        timestamp: event.timestamp().get().into(),
        content,
    })
}

/// The stable polls among the items of a timeline.
///
/// Made from the whole list of items each time it changes: a stable poll's
/// votes are items of the same list, so a poll is only as counted as the
/// list is loaded — every vote newer than the poll is there once the poll
/// is, in a timeline that reaches the present.
#[derive(Debug, Clone, Default)]
pub struct StablePolls {
    /// The polls, by the event ID of their start.
    polls: HashMap<OwnedEventId, Poll>,
    /// The unique IDs of the items that are not to be drawn: responses,
    /// ends and edits, which are part of a poll rather than messages.
    hidden: HashSet<String>,
    /// Who sent each poll.
    senders: HashMap<OwnedEventId, OwnedUserId>,
}

impl StablePolls {
    /// The stable poll events among the given items, and the unique IDs of
    /// the items that are part of a poll rather than messages.
    fn events<'a>(
        items: impl IntoIterator<Item = &'a Arc<SdkTimelineItem>>,
    ) -> (Vec<StablePollEvent>, HashSet<String>) {
        let mut events = Vec::new();
        let mut hidden = HashSet::new();

        for item in items {
            let Some(event) = item.as_event() else {
                continue;
            };
            let Some(event_type) = stable_poll_type(event) else {
                continue;
            };
            let parsed = stable_poll_event(event);

            // A start is a message, unless it is an edit; everything else
            // is never one, whether or not it could be read.
            let is_poll = event_type == "m.poll.start"
                && !matches!(
                    parsed.as_ref().map(|parsed| &parsed.content),
                    Some(StablePollContent::Edit { .. })
                );
            if !is_poll {
                hidden.insert(item.unique_id().0.clone());
            }

            events.extend(parsed);
        }

        (events, hidden)
    }

    /// Whether the given items hold an end of a stable poll, which is what
    /// the room's power levels are needed to judge.
    #[must_use]
    pub fn has_end<'a>(items: impl IntoIterator<Item = &'a Arc<SdkTimelineItem>>) -> bool {
        items.into_iter().any(|item| {
            item.as_event()
                .and_then(stable_poll_type)
                .is_some_and(|event_type| event_type == "m.poll.end")
        })
    }

    /// Aggregate the stable polls among the given items.
    ///
    /// See [`aggregate_stable_polls()`] for `may_end`.
    #[must_use]
    pub fn collect<'a>(
        items: impl IntoIterator<Item = &'a Arc<SdkTimelineItem>>,
        own_user_id: Option<&UserId>,
        may_end: &dyn Fn(&UserId) -> bool,
    ) -> Self {
        let (events, hidden) = Self::events(items);
        if events.is_empty() {
            return Self {
                hidden,
                ..Default::default()
            };
        }

        let senders = events
            .iter()
            .filter(|event| matches!(event.content, StablePollContent::Start(_)))
            .filter_map(|event| Some((event.event_id.clone()?, event.sender.clone())))
            .collect();

        Self {
            polls: aggregate_stable_polls(&events, own_user_id, may_end),
            hidden,
            senders,
        }
    }

    /// Whether the item with the given unique ID is part of a poll rather
    /// than a message, and is not to be drawn.
    #[must_use]
    pub fn hides(&self, unique_id: &str) -> bool {
        self.hidden.contains(unique_id)
    }

    /// The poll the given event is, when it is one: the SDK's aggregate of
    /// an unstable poll, or the stable poll aggregated here.
    #[must_use]
    pub fn poll_of(&self, event: &EventTimelineItem, own_user_id: Option<&UserId>) -> Option<Poll> {
        if let Some(state) = event.content().as_poll() {
            return Some(Poll::from_state(state, own_user_id));
        }

        self.polls.get(event.event_id()?).cloned()
    }

    /// The stable poll that starts with the given event, and who sent it.
    #[must_use]
    pub fn stable_poll(&self, event_id: &ruma::EventId) -> Option<(&Poll, &UserId)> {
        Some((
            self.polls.get(event_id)?,
            self.senders.get(event_id).map(|sender| &**sender)?,
        ))
    }
}

/// The question of the poll the given event starts, in either form, when
/// it starts one: what a room list or a notification says of it.
#[must_use]
pub fn poll_question(event_type: &str, content: &Value) -> Option<String> {
    match event_type {
        "m.poll.start" => match StablePollContent::parse(event_type, content)? {
            StablePollContent::Start(definition) => Some(definition.question),
            _ => None,
        },
        "org.matrix.msc3381.poll.start" => {
            // An edit of a poll is not a poll.
            if content
                .get("m.relates_to")
                .and_then(|relation| relation.get("rel_type"))
                .and_then(Value::as_str)
                == Some("m.replace")
            {
                return None;
            }

            let question = content
                .get("org.matrix.msc3381.poll.start")?
                .get("question")?;
            question
                .get("org.matrix.msc1767.text")
                .or_else(|| question.get("body"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        }
        _ => None,
    }
}

/// The line a room list or a notification gives a poll with the given
/// question.
///
/// English, as every sentence the core makes is; a shared type for it —
/// a variant of `NotificationBody` — waits for the application to have a
/// sentence of its own.
#[must_use]
pub fn poll_preview(question: &str) -> String {
    format!("Poll: {question}")
}

#[cfg(test)]
mod tests {
    use ruma::{event_id, owned_event_id, owned_user_id, user_id};
    use serde_json::json;

    use super::*;

    fn definition(kind: PollKind, max_selections: u64) -> PollDefinition {
        PollDefinition {
            question: "Lunch?".to_owned(),
            kind,
            max_selections,
            answers: vec![
                ("a".to_owned(), "Pizza".to_owned()),
                ("b".to_owned(), "Soup".to_owned()),
                ("c".to_owned(), "Salad".to_owned()),
            ],
        }
    }

    fn vote(sender: &str, timestamp: u64, selections: &[&str]) -> PollVote {
        PollVote {
            sender: UserId::parse(sender).unwrap(),
            timestamp,
            selections: selections.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    fn poll(kind: PollKind, max: u64, votes: &[PollVote], end: Option<u64>) -> Poll {
        let definition = definition(kind, max);
        let voters = tally(&definition, votes, end);
        Poll::new(
            definition,
            &voters,
            end,
            false,
            PollForm::Unstable,
            Some(user_id!("@me:example.org")),
        )
    }

    fn counts(poll: &Poll) -> Vec<u64> {
        poll.answers.iter().map(|answer| answer.votes).collect()
    }

    fn voters(poll: &Poll) -> Vec<Vec<&str>> {
        poll.answers
            .iter()
            .map(|answer| answer.voters.iter().map(|user| user.as_str()).collect())
            .collect()
    }

    #[test]
    fn the_voters_of_an_answer_are_in_the_order_they_voted() {
        let poll = poll(
            PollKind::Disclosed,
            2,
            &[
                // Zoe voted first and Bob changed his mind last, so the
                // order is not the one the user IDs sort in.
                vote("@zoe:example.org", 10, &["a", "b"]),
                vote("@bob:example.org", 11, &["b"]),
                vote("@me:example.org", 12, &["a"]),
                vote("@bob:example.org", 13, &["a", "a"]),
                // A spoiled vote and one taken back name nobody.
                vote("@carol:example.org", 14, &["a", "nope"]),
                vote("@dave:example.org", 15, &["c"]),
                vote("@dave:example.org", 16, &[]),
            ],
            None,
        );

        assert_eq!(
            voters(&poll),
            [
                vec!["@zoe:example.org", "@me:example.org", "@bob:example.org"],
                vec!["@zoe:example.org"],
                vec![],
            ]
        );
        assert_eq!(counts(&poll), [3, 1, 0]);
        assert_eq!(poll.total_voters, 3);
    }

    #[test]
    fn two_votes_at_one_time_are_listed_by_user_id() {
        let poll = poll(
            PollKind::Disclosed,
            1,
            &[
                vote("@zoe:example.org", 10, &["a"]),
                vote("@bob:example.org", 10, &["a"]),
            ],
            None,
        );

        assert_eq!(voters(&poll)[0], ["@bob:example.org", "@zoe:example.org"]);
    }

    #[test]
    fn an_undisclosed_poll_keeps_its_voters_back_until_it_ends() {
        let votes = [
            vote("@me:example.org", 10, &["a"]),
            vote("@bob:example.org", 11, &["b"]),
            vote("@carol:example.org", 40, &["b"]),
        ];

        let open = poll(PollKind::Undisclosed, 1, &votes, None);
        assert!(!open.results_visible);
        assert!(open.answers.iter().all(|answer| answer.voters.is_empty()));
        // Our own vote is still marked, as it was before.
        assert_eq!(open.own_selections(), ["a"]);

        // Nobody who voted after the end is named.
        let ended = poll(PollKind::Undisclosed, 1, &votes, Some(30));
        assert!(ended.results_visible);
        assert_eq!(
            voters(&ended),
            [vec!["@me:example.org"], vec!["@bob:example.org"], vec![]]
        );
    }

    #[test]
    fn the_latest_response_of_each_user_counts() {
        let poll = poll(
            PollKind::Disclosed,
            1,
            &[
                vote("@me:example.org", 10, &["a"]),
                vote("@bob:example.org", 11, &["a"]),
                vote("@me:example.org", 12, &["b"]),
            ],
            None,
        );

        assert_eq!(counts(&poll), [1, 1, 0]);
        assert_eq!(poll.total_voters, 2);
        assert_eq!(poll.own_selections(), ["b"]);
        assert!(!poll.is_ended);
        assert!(poll.results_visible);
        assert!(poll.answers.iter().all(|answer| !answer.is_winner));
    }

    #[test]
    fn a_response_out_of_order_does_not_replace_a_later_one() {
        let poll = poll(
            PollKind::Disclosed,
            1,
            &[
                vote("@bob:example.org", 20, &["c"]),
                vote("@bob:example.org", 5, &["a"]),
            ],
            None,
        );

        assert_eq!(counts(&poll), [0, 0, 1]);
    }

    #[test]
    fn an_unknown_answer_spoils_the_vote_and_an_empty_one_takes_it_back() {
        let poll = poll(
            PollKind::Disclosed,
            2,
            &[
                vote("@bob:example.org", 1, &["a"]),
                vote("@bob:example.org", 2, &["a", "nope"]),
                vote("@me:example.org", 1, &["b"]),
                vote("@me:example.org", 3, &[]),
            ],
            None,
        );

        assert_eq!(counts(&poll), [0, 0, 0]);
        assert_eq!(poll.total_voters, 0);
        assert!(poll.own_selections().is_empty());
    }

    #[test]
    fn selections_past_the_maximum_are_dropped() {
        let poll = poll(
            PollKind::Disclosed,
            2,
            &[vote("@bob:example.org", 1, &["a", "b", "c"])],
            None,
        );

        assert_eq!(counts(&poll), [1, 1, 0]);
        assert_eq!(poll.total_voters, 1);
    }

    #[test]
    fn nothing_after_the_end_counts_and_the_most_voted_wins() {
        let poll = poll(
            PollKind::Disclosed,
            1,
            &[
                vote("@me:example.org", 10, &["a"]),
                vote("@bob:example.org", 11, &["a"]),
                vote("@carol:example.org", 12, &["b"]),
                vote("@bob:example.org", 40, &["b"]),
                vote("@dave:example.org", 41, &["b"]),
            ],
            Some(30),
        );

        assert!(poll.is_ended);
        assert_eq!(poll.end_time, Some(30));
        assert_eq!(counts(&poll), [2, 1, 0]);
        assert_eq!(
            poll.answers
                .iter()
                .map(|answer| answer.is_winner)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(poll.end_text(), "The poll has ended. Top answer: Pizza");
    }

    #[test]
    fn a_tie_has_two_winners_and_no_votes_has_none() {
        let tied = poll(
            PollKind::Disclosed,
            1,
            &[
                vote("@me:example.org", 1, &["a"]),
                vote("@bob:example.org", 2, &["b"]),
            ],
            Some(5),
        );
        assert_eq!(
            tied.answers
                .iter()
                .filter(|answer| answer.is_winner)
                .count(),
            2
        );
        assert_eq!(tied.end_text(), "The poll has ended.");

        let empty = poll(PollKind::Disclosed, 1, &[], Some(5));
        assert!(empty.answers.iter().all(|answer| !answer.is_winner));
    }

    #[test]
    fn an_undisclosed_poll_keeps_its_counts_back_until_it_ends() {
        let votes = [
            vote("@me:example.org", 10, &["a"]),
            vote("@bob:example.org", 11, &["b"]),
            vote("@carol:example.org", 12, &["b"]),
        ];

        let open = poll(PollKind::Undisclosed, 1, &votes, None);
        assert!(!open.results_visible);
        assert_eq!(counts(&open), [0, 0, 0]);
        assert!(open.answers.iter().all(|answer| !answer.is_winner));
        // What our own user chose is theirs to see, and so is how many
        // have voted.
        assert_eq!(open.own_selections(), ["a"]);
        assert_eq!(open.total_voters, 3);

        let ended = poll(PollKind::Undisclosed, 1, &votes, Some(20));
        assert!(ended.results_visible);
        assert_eq!(counts(&ended), [1, 2, 0]);
        assert!(ended.answers[1].is_winner);
    }

    #[test]
    fn pressing_an_answer_of_a_single_choice_poll() {
        let open = poll(
            PollKind::Disclosed,
            1,
            &[vote("@me:example.org", 1, &["a"])],
            None,
        );

        // Another answer replaces the one chosen; the chosen one is taken
        // back.
        assert_eq!(open.toggled("b"), Some(vec!["b".to_owned()]));
        assert_eq!(open.toggled("a"), Some(Vec::new()));
        assert_eq!(open.toggled("nope"), None);

        let ended = poll(
            PollKind::Disclosed,
            1,
            &[vote("@me:example.org", 1, &["a"])],
            Some(5),
        );
        assert_eq!(ended.toggled("b"), None);
    }

    #[test]
    fn pressing_an_answer_of_a_multiple_choice_poll() {
        let one = poll(
            PollKind::Disclosed,
            2,
            &[vote("@me:example.org", 1, &["a"])],
            None,
        );
        assert_eq!(one.toggled("c"), Some(vec!["a".to_owned(), "c".to_owned()]));

        let full = poll(
            PollKind::Disclosed,
            2,
            &[vote("@me:example.org", 1, &["a", "b"])],
            None,
        );
        // No room for a third, until one is taken back.
        assert_eq!(full.toggled("c"), None);
        assert_eq!(full.toggled("a"), Some(vec!["b".to_owned()]));
    }

    #[test]
    fn selections_are_checked_before_they_are_sent() {
        let open = poll(PollKind::Disclosed, 2, &[], None);

        assert_eq!(
            open.valid_selections(&["b".to_owned(), "b".to_owned(), "a".to_owned()])
                .unwrap(),
            ["b", "a"]
        );
        assert!(open.valid_selections(&[]).unwrap().is_empty());
        assert!(matches!(
            open.valid_selections(&["nope".to_owned()]),
            Err(PollError::UnknownAnswer)
        ));
        assert!(matches!(
            open.valid_selections(&["a".to_owned(), "b".to_owned(), "c".to_owned()]),
            Err(PollError::TooManySelections { max: 2 })
        ));

        let ended = poll(PollKind::Disclosed, 2, &[], Some(1));
        assert!(matches!(
            ended.valid_selections(&["a".to_owned()]),
            Err(PollError::Ended)
        ));
    }

    #[test]
    fn a_new_poll_is_trimmed_and_bounded() {
        let poll = NewPoll {
            question: "  Lunch?  ".to_owned(),
            answers: vec![" Pizza ".to_owned(), "   ".to_owned(), "Soup".to_owned()],
            kind: PollKind::Disclosed,
            max_selections: 7,
        }
        .validated()
        .unwrap();

        assert_eq!(poll.question, "Lunch?");
        assert_eq!(poll.answers, ["Pizza", "Soup"]);
        assert_eq!(poll.max_selections, 2);
        assert_eq!(poll.fallback_text(), "Lunch?\n1. Pizza\n2. Soup");

        let new = |question: &str, answers: usize| NewPoll {
            question: question.to_owned(),
            answers: (0..answers)
                .map(|index| format!("Answer {index}"))
                .collect(),
            kind: PollKind::Undisclosed,
            max_selections: 0,
        };
        assert!(matches!(
            new(" ", 2).validated(),
            Err(PollError::NoQuestion)
        ));
        assert!(matches!(
            new("Q", 1).validated(),
            Err(PollError::TooFewAnswers)
        ));
        assert!(matches!(
            new("Q", 21).validated(),
            Err(PollError::TooManyAnswers)
        ));
        assert_eq!(new("Q", 20).validated().unwrap().max_selections, 1);
    }

    fn stable_start(kind: &str, max_selections: u64) -> Value {
        json!({
            "m.text": [{ "body": "Lunch?\n1. Pizza\n2. Soup" }],
            "m.poll": {
                "kind": kind,
                "max_selections": max_selections,
                "question": { "m.text": [
                    { "mimetype": "text/html", "body": "<b>Lunch?</b>" },
                    { "body": "Lunch?" },
                ] },
                "answers": [
                    { "m.id": "a", "m.text": [{ "body": "Pizza" }] },
                    { "m.id": "b", "m.text": [{ "body": "Soup" }] },
                ],
            },
        })
    }

    fn stable_event(
        event_id: &str,
        sender: &str,
        timestamp: u64,
        event_type: &str,
        content: &Value,
    ) -> StablePollEvent {
        StablePollEvent {
            event_id: Some(ruma::EventId::parse(event_id).unwrap()),
            sender: UserId::parse(sender).unwrap(),
            timestamp,
            content: StablePollContent::parse(event_type, content).unwrap(),
        }
    }

    fn stable_response(selections: &[&str]) -> Value {
        json!({
            "m.selections": selections,
            "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll" },
        })
    }

    fn stable_end() -> Value {
        json!({
            "m.text": [{ "body": "The poll has ended." }],
            "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll" },
        })
    }

    #[test]
    fn a_stable_start_is_read() {
        let content = StablePollContent::parse("m.poll.start", &stable_start("m.disclosed", 2));

        assert_eq!(
            content,
            Some(StablePollContent::Start(PollDefinition {
                question: "Lunch?".to_owned(),
                kind: PollKind::Disclosed,
                max_selections: 2,
                answers: vec![
                    ("a".to_owned(), "Pizza".to_owned()),
                    ("b".to_owned(), "Soup".to_owned()),
                ],
            }))
        );

        // A kind this version does not know is undisclosed, and so is none.
        let mut odd = stable_start("org.example.odd", 1);
        assert!(matches!(
            StablePollContent::parse("m.poll.start", &odd),
            Some(StablePollContent::Start(PollDefinition {
                kind: PollKind::Undisclosed,
                ..
            }))
        ));
        odd["m.poll"].as_object_mut().unwrap().remove("kind");
        odd["m.poll"]
            .as_object_mut()
            .unwrap()
            .remove("max_selections");
        assert!(matches!(
            StablePollContent::parse("m.poll.start", &odd),
            Some(StablePollContent::Start(PollDefinition {
                kind: PollKind::Undisclosed,
                max_selections: 1,
                ..
            }))
        ));

        assert_eq!(
            StablePollContent::parse("m.poll.start", &json!({ "m.text": [] })),
            None
        );
        assert_eq!(
            StablePollContent::parse("m.room.message", &stable_start("m.disclosed", 1)),
            None
        );
    }

    #[test]
    fn stable_responses_ends_and_edits_are_read() {
        assert_eq!(
            StablePollContent::parse("m.poll.response", &stable_response(&["a"])),
            Some(StablePollContent::Response {
                target: owned_event_id!("$poll"),
                selections: vec!["a".to_owned()],
            })
        );
        assert_eq!(
            StablePollContent::parse("m.poll.end", &stable_end()),
            Some(StablePollContent::End {
                target: owned_event_id!("$poll"),
            })
        );
        // A response that relates to nothing is a response to nothing.
        assert_eq!(
            StablePollContent::parse("m.poll.response", &json!({ "m.selections": ["a"] })),
            None
        );

        let mut edit = stable_start("m.disclosed", 1);
        edit["m.new_content"] = stable_start("m.undisclosed", 1);
        edit["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": "$poll" });
        assert!(matches!(
            StablePollContent::parse("m.poll.start", &edit),
            Some(StablePollContent::Edit {
                definition: PollDefinition {
                    kind: PollKind::Undisclosed,
                    ..
                },
                ..
            })
        ));
    }

    #[test]
    fn stable_events_make_a_poll() {
        let events = [
            stable_event(
                "$poll",
                "@alice:example.org",
                10,
                "m.poll.start",
                &stable_start("m.disclosed", 1),
            ),
            stable_event(
                "$r1",
                "@me:example.org",
                11,
                "m.poll.response",
                &stable_response(&["a"]),
            ),
            stable_event(
                "$r2",
                "@bob:example.org",
                12,
                "m.poll.response",
                &stable_response(&["b"]),
            ),
            stable_event(
                "$r3",
                "@me:example.org",
                13,
                "m.poll.response",
                &stable_response(&["b"]),
            ),
        ];

        let polls =
            aggregate_stable_polls(&events, Some(user_id!("@me:example.org")), &|_user| false);
        let poll = &polls[event_id!("$poll")];

        assert_eq!(poll.form, PollForm::Stable);
        assert_eq!(poll.question, "Lunch?");
        assert_eq!(counts(poll), [0, 2]);
        assert_eq!(poll.own_selections(), ["b"]);
        assert!(!poll.is_ended);
        assert!(!poll.is_edited);
        assert_eq!(polls.len(), 1);
    }

    #[test]
    fn only_the_author_or_a_moderator_ends_a_stable_poll() {
        let start = stable_event(
            "$poll",
            "@alice:example.org",
            10,
            "m.poll.start",
            &stable_start("m.undisclosed", 1),
        );
        let response = stable_event(
            "$r1",
            "@bob:example.org",
            11,
            "m.poll.response",
            &stable_response(&["a"]),
        );
        let late = stable_event(
            "$r2",
            "@carol:example.org",
            30,
            "m.poll.response",
            &stable_response(&["b"]),
        );
        let end_by = |sender: &str| stable_event("$end", sender, 20, "m.poll.end", &stable_end());
        let moderator = owned_user_id!("@mod:example.org");
        let may_end = |user: &UserId| user == moderator;
        let aggregate = |end: StablePollEvent| {
            aggregate_stable_polls(
                &[start.clone(), response.clone(), end, late.clone()],
                None,
                &may_end,
            )
            .remove(event_id!("$poll"))
            .unwrap()
        };

        let by_stranger = aggregate(end_by("@bob:example.org"));
        assert!(!by_stranger.is_ended);
        assert!(!by_stranger.results_visible);
        assert_eq!(by_stranger.total_voters, 2);

        for sender in ["@alice:example.org", "@mod:example.org"] {
            let ended = aggregate(end_by(sender));
            assert!(ended.is_ended);
            assert_eq!(ended.end_time, Some(20));
            // The vote sent after the end is not counted.
            assert_eq!(counts(&ended), [1, 0]);
            assert!(ended.answers[0].is_winner);
        }
    }

    #[test]
    fn a_stable_poll_is_edited_by_its_author_while_it_is_open() {
        let mut edit = stable_start("m.disclosed", 1);
        edit["m.new_content"] = json!({
            "m.text": [{ "body": "Dinner?" }],
            "m.poll": {
                "kind": "m.disclosed",
                "question": { "m.text": [{ "body": "Dinner?" }] },
                "answers": [
                    { "m.id": "a", "m.text": [{ "body": "Pizza" }] },
                    { "m.id": "z", "m.text": [{ "body": "Curry" }] },
                ],
            },
        });
        edit["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": "$poll" });

        let start = stable_event(
            "$poll",
            "@alice:example.org",
            10,
            "m.poll.start",
            &stable_start("m.disclosed", 1),
        );
        let votes = [
            stable_event(
                "$r1",
                "@bob:example.org",
                11,
                "m.poll.response",
                &stable_response(&["a"]),
            ),
            // For an answer the edit took away: spoiled once it is gone.
            stable_event(
                "$r2",
                "@carol:example.org",
                12,
                "m.poll.response",
                &stable_response(&["b"]),
            ),
        ];
        let aggregate = |edit_event: StablePollEvent, end: Option<StablePollEvent>| {
            let mut events = vec![start.clone(), edit_event];
            events.extend(votes.iter().cloned());
            events.extend(end);
            aggregate_stable_polls(&events, None, &|_user| false)
                .remove(event_id!("$poll"))
                .unwrap()
        };

        let edited = aggregate(
            stable_event("$edit", "@alice:example.org", 15, "m.poll.start", &edit),
            None,
        );
        assert!(edited.is_edited);
        assert_eq!(edited.question, "Dinner?");
        assert_eq!(
            edited
                .answers
                .iter()
                .map(|answer| (answer.text.as_str(), answer.votes))
                .collect::<Vec<_>>(),
            [("Pizza", 1), ("Curry", 0)]
        );

        // Somebody else's edit is nothing, and neither is one after the
        // end.
        let by_stranger = aggregate(
            stable_event("$edit", "@bob:example.org", 15, "m.poll.start", &edit),
            None,
        );
        assert!(!by_stranger.is_edited);
        assert_eq!(by_stranger.question, "Lunch?");

        let after_end = aggregate(
            stable_event("$edit", "@alice:example.org", 25, "m.poll.start", &edit),
            Some(stable_event(
                "$end",
                "@alice:example.org",
                20,
                "m.poll.end",
                &stable_end(),
            )),
        );
        assert!(!after_end.is_edited);
        assert_eq!(counts(&after_end), [1, 1]);
    }

    #[test]
    fn a_poll_has_a_line_for_the_room_list() {
        assert_eq!(
            poll_question("m.poll.start", &stable_start("m.disclosed", 1)).as_deref(),
            Some("Lunch?")
        );

        let unstable = json!({
            "org.matrix.msc1767.text": "Lunch?\n1. Pizza\n2. Soup",
            "org.matrix.msc3381.poll.start": {
                "kind": "org.matrix.msc3381.poll.disclosed",
                "max_selections": 1,
                "question": { "org.matrix.msc1767.text": "Lunch?" },
                "answers": [
                    { "id": "a", "org.matrix.msc1767.text": "Pizza" },
                    { "id": "b", "org.matrix.msc1767.text": "Soup" },
                ],
            },
        });
        assert_eq!(
            poll_question("org.matrix.msc3381.poll.start", &unstable).as_deref(),
            Some("Lunch?")
        );
        assert_eq!(poll_preview("Lunch?"), "Poll: Lunch?");

        let mut edit = unstable.clone();
        edit["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": "$poll" });
        assert_eq!(poll_question("org.matrix.msc3381.poll.start", &edit), None);
        assert_eq!(
            poll_question("m.poll.response", &stable_response(&["a"])),
            None
        );
        assert_eq!(
            poll_question("m.room.message", &json!({ "body": "hi" })),
            None
        );
    }
}
