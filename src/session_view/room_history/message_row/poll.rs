use std::time::Duration;

use adw::prelude::*;
use commune_core::session::{Poll, PollError};
use gettextrs::gettext;
use gtk::{glib, glib::clone, pango, subclass::prelude::*};
use ruma::OwnedEventId;
use tracing::error;

use crate::{
    components::UserProfileDialog,
    gettext_f, ngettext_f,
    prelude::*,
    session::{Event, Room},
    session_view::room_history::member_timestamp::{MemberTimestamp, row::MemberTimestampRow},
    spawn, toast,
    utils::matrix::poll_error_message,
};

/// How long a vote is shown before the homeserver has counted it.
///
/// A vote that was never counted must not stay on screen, so the row goes
/// back to what the timeline says after this long whatever happened.
const PENDING_VOTE_TIMEOUT: Duration = Duration::from_secs(15);

/// The row of one answer of a poll.
#[derive(Debug)]
struct AnswerRow {
    /// The ID a vote names the answer by.
    id: String,
    /// The button that votes for the answer.
    button: gtk::Button,
    /// The mark that says whether the answer is chosen.
    mark: gtk::CheckButton,
    /// The words of the answer.
    label: gtk::Label,
    /// How many voted for the answer.
    count: gtk::Label,
    /// The share of the voters that voted for the answer.
    bar: gtk::LevelBar,
}

mod imp {
    use std::cell::{Cell, RefCell};

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/org/gnome/Fractal/ui/session_view/room_history/message_row/poll.ui")]
    pub struct MessagePoll {
        #[template_child]
        question: TemplateChild<gtk::Label>,
        #[template_child]
        hint: TemplateChild<gtk::Label>,
        #[template_child]
        edited: TemplateChild<gtk::Label>,
        #[template_child]
        answers: TemplateChild<gtk::Box>,
        #[template_child]
        footer_button: TemplateChild<gtk::Button>,
        #[template_child]
        footer: TemplateChild<gtk::Label>,
        /// The event of the poll that is presented.
        event: glib::WeakRef<Event>,
        /// The poll that is presented, as the timeline counted it last.
        poll: RefCell<Option<Poll>>,
        /// The rows of the answers.
        rows: RefCell<Vec<AnswerRow>>,
        /// What the rows were built for: the answers, and whether one or
        /// several may be chosen. The role of a row cannot change once it
        /// is built, so the rows are built again when this does.
        rows_signature: RefCell<(Vec<(String, String)>, bool)>,
        /// The mark that the marks of a single-choice poll are grouped
        /// with, which is what makes them draw as radio buttons.
        radio_group: gtk::CheckButton,
        /// The vote that was sent and that the timeline has not counted
        /// yet, with the event it is for.
        pending: RefCell<Option<(OwnedEventId, Vec<String>)>>,
        /// The number of the latest pending vote, so that the timeout of an
        /// older one does not end a newer one.
        pending_generation: Cell<u64>,
        /// The popover that lists the voters, while it is open.
        voters_popover: glib::WeakRef<gtk::Popover>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MessagePoll {
        const NAME: &'static str = "ContentMessagePoll";
        type Type = super::MessagePoll;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            Self::bind_template(klass);
            Self::bind_template_callbacks(klass);
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MessagePoll {}
    impl WidgetImpl for MessagePoll {}
    impl BoxImpl for MessagePoll {}

    #[gtk::template_callbacks]
    impl MessagePoll {
        /// Show who voted for each answer, in a popover on the line under
        /// the answers.
        ///
        /// What is listed is what the timeline counted: a vote of our own
        /// that is still on its way is not in it. Nothing is listed while
        /// the results are kept back, because the core hands over no
        /// voters then.
        #[template_callback]
        fn show_voters(&self) {
            let Some(room) = self.event.upgrade().map(|event| event.room()) else {
                return;
            };
            let Some(poll) = self.poll.borrow().clone() else {
                return;
            };
            if !has_voters(&poll) {
                return;
            }

            let popover = voters_popover(&room, &poll);
            popover.set_parent(&*self.footer_button);
            popover.connect_closed(|popover| {
                popover.unparent();
            });
            popover.popup();
            self.voters_popover.set(Some(&popover));
        }

        /// Bring the open list of voters up to the poll as the timeline
        /// counts it now, or close it when there is nobody left to name.
        fn update_voters_popover(&self) {
            let Some(popover) = self.voters_popover.upgrade() else {
                return;
            };
            if !popover.is_visible() {
                return;
            }

            let room = self.event.upgrade().map(|event| event.room());
            let poll = self.poll.borrow().clone().filter(has_voters);

            if let Some((room, poll)) = room.zip(poll) {
                fill_voters_popover(&popover, &room, &poll);
            } else {
                popover.popdown();
            }
        }

        /// Present the poll of the given event.
        pub(super) fn set_event(&self, event: &Event) {
            let event_id = event.event_id();

            // The rows are recycled: a vote on its way belongs to the poll
            // it was cast in.
            if self
                .pending
                .borrow()
                .as_ref()
                .is_some_and(|(pending_id, _)| Some(pending_id) != event_id.as_ref())
            {
                self.pending.take();
            }

            // So is the list of voters: it belongs to the poll it was
            // opened on.
            let same_event = self
                .event
                .upgrade()
                .is_some_and(|shown| shown.event_id() == event_id);
            if !same_event && let Some(popover) = self.voters_popover.upgrade() {
                popover.popdown();
            }

            self.event.set(Some(event));
            self.poll.replace(event.poll());
            self.update_voters_popover();

            // Once the timeline counts the vote, it is not pending anymore.
            let landed = {
                let poll = self.poll.borrow();
                let pending = self.pending.borrow();

                match (&*poll, &*pending) {
                    (Some(poll), Some((_, selections))) => {
                        same_selections(&poll.own_selections(), selections)
                    }
                    _ => false,
                }
            };
            if landed {
                self.pending.take();
            }

            self.update();
        }

        /// The poll as it is shown: as the timeline counted it, with the
        /// vote that is on its way.
        fn shown_poll(&self) -> Option<Poll> {
            let poll = self.poll.borrow().clone()?;

            Some(match &*self.pending.borrow() {
                Some((_, selections)) => poll_with_pending(poll, selections),
                None => poll,
            })
        }

        /// Update this widget for the poll as it is shown.
        fn update(&self) {
            let Some(poll) = self.shown_poll() else {
                // A stable poll that the timeline has yet to count: its
                // event is there and nothing of it has been read.
                self.question.set_label(&gettext("Poll"));
                self.hint.set_visible(false);
                self.edited.set_visible(false);
                self.footer_button.set_visible(false);
                self.build_rows(&[], false);
                return;
            };

            let multiple = poll.max_selections > 1;
            let can_vote = !poll.is_ended
                && self
                    .event
                    .upgrade()
                    .is_some_and(|event| event.event_id().is_some());

            self.question.set_label(&poll.question);

            self.hint.set_visible(!poll.is_ended);
            self.hint.set_label(&ngettext_f(
                // Translators: Do NOT translate the content between '{' and
                // '}', this is a variable name. This says how many answers of
                // a poll one person may choose.
                "Choose one",
                "Choose up to {n}",
                count_u32(poll.max_selections),
                &[("n", &poll.max_selections.to_string())],
            ));
            self.edited.set_visible(poll.is_edited);

            self.footer_button.set_visible(true);
            self.footer.set_label(&footer_text(&poll));

            // A button's label is bold, and this is the line it always was.
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrInt::new_weight(pango::Weight::Normal));
            self.footer.set_attributes(Some(&attributes));

            // The line names the voters when it is pressed, once there are
            // any the core lets be named; until then it is only a line.
            let can_show_voters = self.poll.borrow().as_ref().is_some_and(has_voters);
            self.footer_button.set_can_target(can_show_voters);
            self.footer_button.set_focusable(can_show_voters);
            self.footer_button
                .set_tooltip_text(can_show_voters.then(|| gettext("View Votes")).as_deref());
            self.footer_button
                .update_state(&[gtk::accessible::State::Disabled(!can_show_voters)]);

            let answers = poll
                .answers
                .iter()
                .map(|answer| (answer.id.clone(), answer.text.clone()))
                .collect::<Vec<_>>();
            self.build_rows(&answers, multiple);

            for (row, answer) in self.rows.borrow().iter().zip(&poll.answers) {
                row.mark.set_active(answer.is_own_vote);
                // Once the poll has ended there is nothing left to choose,
                // and the mark only says what our own vote was.
                row.mark
                    .set_opacity(if poll.is_ended && !answer.is_own_vote {
                        0.0
                    } else {
                        1.0
                    });

                // A button's label is bold; an answer is not, until it wins.
                let attributes = pango::AttrList::new();
                attributes.insert(pango::AttrInt::new_weight(if answer.is_winner {
                    pango::Weight::Bold
                } else {
                    pango::Weight::Normal
                }));
                row.label.set_attributes(Some(&attributes));
                row.count.set_attributes(Some(&attributes));

                row.count.set_visible(poll.results_visible);
                row.count.set_label(&answer.votes.to_string());

                row.bar.set_visible(poll.results_visible);
                let share = if poll.total_voters == 0 {
                    0.0
                } else {
                    (answer.votes as f64 / poll.total_voters as f64).clamp(0.0, 1.0)
                };
                row.bar.set_value(share);
                if poll.is_ended && !answer.is_winner {
                    row.bar.add_css_class("dimmed");
                } else {
                    row.bar.remove_css_class("dimmed");
                }

                row.button.set_can_target(can_vote);
                row.button.set_focusable(can_vote);
                row.button.set_tooltip_text(
                    can_vote
                        .then(|| {
                            if answer.is_own_vote {
                                gettext("Take Back Vote")
                            } else {
                                gettext("Vote")
                            }
                        })
                        .as_deref(),
                );

                let mut description = vec![answer.text.clone()];
                if answer.is_own_vote {
                    description.push(gettext("your vote"));
                }
                if poll.results_visible {
                    description.push(votes_text(answer.votes));
                }
                if answer.is_winner {
                    description.push(gettext("winner"));
                }
                // Translators: This joins the parts of what a screen reader
                // says of one answer of a poll, e.g. "Pizza, your vote, 3
                // votes, winner".
                let description = description.join(&gettext(", "));

                row.button
                    .update_property(&[gtk::accessible::Property::Label(&description)]);
                row.button.update_state(&[
                    gtk::accessible::State::Checked(if answer.is_own_vote {
                        gtk::AccessibleTristate::True
                    } else {
                        gtk::AccessibleTristate::False
                    }),
                    gtk::accessible::State::Disabled(!can_vote),
                ]);
            }
        }

        /// Build the rows for the given answers, if they are not the ones
        /// that are built.
        fn build_rows(&self, answers: &[(String, String)], multiple: bool) {
            {
                let signature = self.rows_signature.borrow();
                if signature.0 == answers && signature.1 == multiple {
                    return;
                }
            }
            self.rows_signature.replace((answers.to_vec(), multiple));

            for row in self.rows.take() {
                self.answers.remove(&row.button);
            }

            let rows = answers
                .iter()
                .map(|(id, text)| self.build_row(id, text, multiple))
                .collect();
            self.rows.replace(rows);
        }

        /// Build the row of the answer with the given ID and text.
        fn build_row(&self, id: &str, text: &str, multiple: bool) -> AnswerRow {
            // The mark is a picture of the state: the button around it is
            // what is pressed, and what a screen reader is told about.
            let mark = gtk::CheckButton::builder()
                .can_target(false)
                .can_focus(false)
                .valign(gtk::Align::Start)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            if !multiple {
                mark.set_group(Some(&self.radio_group));
            }

            let label = gtk::Label::builder()
                .label(text)
                .hexpand(true)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .max_width_chars(36)
                .build();
            let count = gtk::Label::builder()
                .valign(gtk::Align::Start)
                .css_classes(["numeric"])
                .build();

            let line = gtk::Box::builder().spacing(8).build();
            line.append(&mark);
            line.append(&label);
            line.append(&count);

            let bar = gtk::LevelBar::builder()
                .min_value(0.0)
                .max_value(1.0)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            // Without its offsets the bar is one color however full it is,
            // rather than orange for the answer with the fewest votes.
            for offset in [
                gtk::LEVEL_BAR_OFFSET_LOW,
                gtk::LEVEL_BAR_OFFSET_HIGH,
                gtk::LEVEL_BAR_OFFSET_FULL,
            ] {
                bar.remove_offset_value(Some(offset));
            }

            let content = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .build();
            content.append(&line);
            content.append(&bar);

            let button = gtk::Button::builder()
                .child(&content)
                .css_classes(["flat"])
                // As for the line under the answers: a press must not
                // scroll the row from under the pointer.
                .focus_on_click(false)
                .accessible_role(if multiple {
                    gtk::AccessibleRole::Checkbox
                } else {
                    gtk::AccessibleRole::Radio
                })
                .build();
            button.connect_clicked(clone!(
                #[weak(rename_to = imp)]
                self,
                #[to_owned]
                id,
                move |_| {
                    imp.answer_pressed(&id);
                }
            ));
            self.answers.append(&button);

            AnswerRow {
                id: id.to_owned(),
                button,
                mark,
                label,
                count,
                bar,
            }
        }

        /// Vote for the answer with the given ID, or take the vote for it
        /// back.
        fn answer_pressed(&self, answer_id: &str) {
            let Some(event) = self.event.upgrade() else {
                return;
            };
            let Some(event_id) = event.event_id() else {
                return;
            };
            let Some(poll) = self.shown_poll() else {
                return;
            };
            if poll.is_ended || !self.rows.borrow().iter().any(|row| row.id == answer_id) {
                return;
            }

            let Some(selections) = poll.toggled(answer_id) else {
                // The only press that changes nothing in a poll that is
                // open is one more answer than it takes.
                toast!(
                    self.obj(),
                    poll_error_message(&PollError::TooManySelections {
                        max: poll.max_selections,
                    })
                );
                return;
            };

            let generation = self.pending_generation.get() + 1;
            self.pending_generation.set(generation);
            self.pending
                .replace(Some((event_id.clone(), selections.clone())));
            self.update();

            glib::timeout_add_local_once(
                PENDING_VOTE_TIMEOUT,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move || {
                        imp.drop_pending(generation);
                    }
                ),
            );

            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    let result = event.timeline().vote_poll(event_id, selections).await;

                    if let Err(error) = result {
                        error!("Could not vote in poll: {error}");
                        toast!(imp.obj(), poll_error_message(&error));
                        imp.drop_pending(generation);
                    }
                }
            ));
        }

        /// Stop showing the pending vote with the given number, if it is
        /// still the one that is shown.
        fn drop_pending(&self, generation: u64) {
            if self.pending_generation.get() != generation || self.pending.take().is_none() {
                return;
            }

            self.update();
        }
    }
}

glib::wrapper! {
    /// A widget presenting a poll: its question, its answers to vote for,
    /// and its results when they may be seen.
    pub struct MessagePoll(ObjectSubclass<imp::MessagePoll>)
        @extends gtk::Widget, gtk::Box,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl MessagePoll {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Present the poll of the given event.
    pub(crate) fn set_event(&self, event: &Event) {
        self.imp().set_event(event);
    }
}

impl Default for MessagePoll {
    fn default() -> Self {
        Self::new()
    }
}

/// The given count as the number a plural form is chosen by.
fn count_u32(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// "1 vote", "3 votes".
fn votes_text(votes: u64) -> String {
    ngettext_f(
        // Translators: Do NOT translate the content between '{' and '}', this
        // is a variable name.
        "1 vote",
        "{n} votes",
        count_u32(votes),
        &[("n", &votes.to_string())],
    )
}

/// What is under the answers: how many voted, and what state the poll is
/// in.
fn footer_text(poll: &Poll) -> String {
    if poll.is_ended {
        gettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name. `votes` is a count of votes that is
            // already translated, like "3 votes".
            "Final results · {votes}",
            &[("votes", &votes_text(poll.total_voters))],
        )
    } else if !poll.results_visible {
        gettext("Results are shown when the poll ends")
    } else if poll.total_voters == 0 {
        gettext("No votes yet")
    } else {
        votes_text(poll.total_voters)
    }
}

/// Whether the given poll has a voter that may be named.
fn has_voters(poll: &Poll) -> bool {
    poll.results_visible && poll.answers.iter().any(|answer| !answer.voters.is_empty())
}

/// A popover that lists who voted for each answer of the given poll of the
/// given room, in the style of the one that lists who sent a reaction.
///
/// An answer nobody voted for is listed with its count and no names, so
/// that the popover reads as the whole result. A press on a voter opens
/// their profile.
fn voters_popover(room: &Room, poll: &Poll) -> gtk::Popover {
    MemberTimestampRow::ensure_type();

    let popover = gtk::Popover::builder()
        .autohide(true)
        .width_request(260)
        .css_classes(["avatar-row-list"])
        .build();
    fill_voters_popover(&popover, room, poll);

    popover
}

/// Fill the given popover with who voted for each answer of the given poll
/// of the given room, in place of what it holds.
///
/// This is what keeps an open list current: a vote that arrives while it is
/// open is counted by the row behind it, and a list that still named
/// yesterday's voters under today's count would be wrong where the row is
/// right.
fn fill_voters_popover(popover: &gtk::Popover, room: &Room, poll: &Poll) {
    let members = room.get_or_create_members();

    // Where the list was scrolled to, to put it back there.
    let scrolled_to = popover
        .child()
        .and_downcast::<gtk::ScrolledWindow>()
        .map(|scrolled_window| scrolled_window.vadjustment().value());

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();

    for (position, answer) in poll.answers.iter().enumerate() {
        let heading = gtk::Label::builder()
            .label(gettext_f(
                // Translators: Do NOT translate the content between '{' and
                // '}', these are variable names. This is the heading over
                // the people who voted for one answer of a poll; `votes` is
                // a count of votes that is already translated, like
                // "3 votes".
                "{answer} · {votes}",
                &[
                    ("answer", &answer.text),
                    ("votes", &votes_text(answer.votes)),
                ],
            ))
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .max_width_chars(30)
            .css_classes(["heading"])
            // In line with the names under it, and apart from the answer
            // before it.
            .margin_start(6)
            .margin_end(6)
            .margin_top(if position == 0 { 4 } else { 12 })
            .margin_bottom(2)
            .build();
        content.append(&heading);

        if answer.voters.is_empty() {
            continue;
        }

        // The rows hold their data weakly, so the list keeps it.
        let voters = answer
            .voters
            .iter()
            .map(|user_id| MemberTimestamp::new(&members.get_or_create(user_id.clone()), None))
            .collect::<Vec<_>>();

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            heading.upcast_ref()
        ])]);
        for voter in &voters {
            let row = MemberTimestampRow::new();
            row.set_data(Some(voter));
            list.append(&row);
        }
        list.connect_row_activated(clone!(
            #[weak]
            popover,
            move |_, row| {
                let Some(voter) = usize::try_from(row.index())
                    .ok()
                    .and_then(|index| voters.get(index))
                else {
                    return;
                };

                let dialog = UserProfileDialog::new();
                dialog.set_room_member(voter.member());
                dialog.present(Some(&popover));

                popover.popdown();
            }
        ));
        content.append(&list);
    }

    let scrolled_window = gtk::ScrolledWindow::builder()
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(320)
        .child(&content)
        .build();
    popover.set_child(Some(&scrolled_window));

    if let Some(scrolled_to) = scrolled_to {
        let adjustment = scrolled_window.vadjustment();
        glib::idle_add_local_once(move || adjustment.set_value(scrolled_to));
    }
}

/// Whether the two lists name the same answers.
fn same_selections(lhs: &[String], rhs: &[String]) -> bool {
    lhs.len() == rhs.len() && lhs.iter().all(|id| rhs.contains(id))
}

/// The poll as it will stand once the given vote of ours has been counted:
/// the marks moved, and the counts with them where the counts may be seen.
fn poll_with_pending(mut poll: Poll, pending: &[String]) -> Poll {
    let before = poll.own_selections();
    if same_selections(&before, pending) {
        return poll;
    }

    for answer in &mut poll.answers {
        let was = answer.is_own_vote;
        let now = pending.contains(&answer.id);

        if poll.results_visible {
            if was && !now {
                answer.votes = answer.votes.saturating_sub(1);
            } else if !was && now {
                answer.votes += 1;
            }
        }
        answer.is_own_vote = now;
    }

    if before.is_empty() && !pending.is_empty() {
        poll.total_voters += 1;
    } else if !before.is_empty() && pending.is_empty() {
        poll.total_voters = poll.total_voters.saturating_sub(1);
    }

    poll
}
