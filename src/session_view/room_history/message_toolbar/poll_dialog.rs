use adw::{prelude::*, subclass::prelude::*};
use commune_core::session::{MAX_POLL_ANSWERS, MIN_POLL_ANSWERS, NewPoll, PollKind};
use gettextrs::gettext;
use gtk::{glib, glib::clone};
use tracing::error;

use crate::{gettext_f, ngettext_f, session::Timeline, spawn, utils::matrix::poll_error_message};

mod imp {
    use std::cell::{Cell, RefCell};

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(
        resource = "/org/gnome/Fractal/ui/session_view/room_history/message_toolbar/poll_dialog.ui"
    )]
    pub struct PollCreateDialog {
        #[template_child]
        send_button: TemplateChild<gtk::Button>,
        #[template_child]
        toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        question: TemplateChild<adw::EntryRow>,
        #[template_child]
        answers_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        add_answer_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        multiple_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        undisclosed_row: TemplateChild<adw::SwitchRow>,
        /// The timeline the poll is sent through: the room's, or a
        /// thread's.
        pub(super) timeline: glib::WeakRef<Timeline>,
        /// The rows of the answers, in order, each with the button that
        /// removes it.
        answers: RefCell<Vec<(adw::EntryRow, gtk::Button)>>,
        /// Whether the poll is being sent.
        is_sending: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PollCreateDialog {
        const NAME: &'static str = "PollCreateDialog";
        type Type = super::PollCreateDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            Self::bind_template(klass);
            Self::bind_template_callbacks(klass);
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PollCreateDialog {
        fn constructed(&self) {
            self.parent_constructed();

            for _ in 0..MIN_POLL_ANSWERS {
                self.add_answer();
            }
        }
    }

    impl WidgetImpl for PollCreateDialog {
        fn grab_focus(&self) -> bool {
            self.question.grab_focus()
        }
    }

    impl AdwDialogImpl for PollCreateDialog {}

    #[gtk::template_callbacks]
    impl PollCreateDialog {
        /// Add a row for one more answer, while the poll takes one.
        #[template_callback]
        fn add_answer(&self) {
            if self.answers.borrow().len() >= MAX_POLL_ANSWERS {
                return;
            }

            let row = adw::EntryRow::new();
            row.connect_changed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.update_send_button();
                }
            ));
            // Enter in an answer goes on to the next, and adds one after
            // the last: a poll is written top to bottom.
            row.connect_entry_activated(clone!(
                #[weak(rename_to = imp)]
                self,
                move |row| {
                    imp.answer_activated(row);
                }
            ));

            let remove_button = gtk::Button::builder()
                .icon_name("list-remove-symbolic")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            remove_button.connect_clicked(clone!(
                #[weak(rename_to = imp)]
                self,
                #[weak]
                row,
                move |_| {
                    imp.remove_answer(&row);
                }
            ));
            row.add_suffix(&remove_button);

            self.answers_group.add(&row);
            let had_answers = self.answers.borrow().len() >= MIN_POLL_ANSWERS;
            self.answers.borrow_mut().push((row.clone(), remove_button));

            self.update_answers();
            self.update_send_button();

            // The rows the dialog opens with are not asked for; one that is
            // added is about to be written.
            if had_answers {
                row.grab_focus();
            }
        }

        /// Remove the row of the given answer, while the poll keeps enough.
        fn remove_answer(&self, row: &adw::EntryRow) {
            if self.answers.borrow().len() <= MIN_POLL_ANSWERS {
                return;
            }

            self.answers
                .borrow_mut()
                .retain(|(answer, _)| answer != row);
            self.answers_group.remove(row);

            self.update_answers();
            self.update_send_button();
        }

        /// Go on from the given answer: to the next, or to a new one.
        fn answer_activated(&self, row: &adw::EntryRow) {
            let next = {
                let answers = self.answers.borrow();
                answers
                    .iter()
                    .position(|(answer, _)| answer == row)
                    .and_then(|position| answers.get(position + 1))
                    .map(|(answer, _)| answer.clone())
            };

            if let Some(next) = next {
                next.grab_focus();
            } else {
                self.add_answer();
            }
        }

        /// Update the rows of the answers for how many there are: their
        /// numbers, whether one can be removed and whether one can be
        /// added.
        fn update_answers(&self) {
            let answers = self.answers.borrow();
            let can_remove = answers.len() > MIN_POLL_ANSWERS;

            for (position, (row, remove_button)) in answers.iter().enumerate() {
                let number = (position + 1).to_string();
                row.set_title(&gettext_f(
                    // Translators: Do NOT translate the content between '{'
                    // and '}', this is a variable name. This is the label of
                    // the field for one answer of a poll.
                    "Answer {n}",
                    &[("n", &number)],
                ));

                let remove_label = gettext_f(
                    // Translators: Do NOT translate the content between '{'
                    // and '}', this is a variable name.
                    "Remove Answer {n}",
                    &[("n", &number)],
                );
                remove_button.set_sensitive(can_remove);
                remove_button.set_tooltip_text(Some(&remove_label));
                remove_button.update_property(&[gtk::accessible::Property::Label(&remove_label)]);
            }

            let is_full = answers.len() >= MAX_POLL_ANSWERS;
            self.add_answer_row.set_sensitive(!is_full);
            self.answers_group.set_description(
                is_full
                    .then(|| {
                        ngettext_f(
                            // Translators: Do NOT translate the content
                            // between '{' and '}', this is a variable name.
                            "A poll has at most {n} answer",
                            "A poll has at most {n} answers",
                            u32::try_from(MAX_POLL_ANSWERS).unwrap_or(u32::MAX),
                            &[("n", &MAX_POLL_ANSWERS.to_string())],
                        )
                    })
                    .as_deref(),
            );
        }

        /// The answers that are written, without the blank ones.
        fn written_answers(&self) -> Vec<String> {
            self.answers
                .borrow()
                .iter()
                .map(|(row, _)| row.text().trim().to_owned())
                .filter(|answer| !answer.is_empty())
                .collect()
        }

        /// Update whether the poll can be sent: it needs a question and
        /// enough answers.
        #[template_callback]
        fn update_send_button(&self) {
            let can_send = !self.is_sending.get()
                && !self.question.text().trim().is_empty()
                && self.written_answers().len() >= MIN_POLL_ANSWERS;

            self.send_button.set_sensitive(can_send);
        }

        /// Send the poll, and close the dialog once it has been taken.
        ///
        /// What was written stays when it has not, to be sent again.
        #[template_callback]
        fn send(&self) {
            if self.is_sending.get() {
                return;
            }
            let Some(timeline) = self.timeline.upgrade() else {
                return;
            };

            let answers = self.written_answers();
            // "Multiple" is as many as there are answers: the dialog asks
            // whether more than one may be chosen, not how many.
            let max_selections = if self.multiple_row.is_active() {
                answers.len() as u64
            } else {
                1
            };
            let poll = NewPoll {
                question: self.question.text().trim().to_owned(),
                answers,
                kind: if self.undisclosed_row.is_active() {
                    PollKind::Undisclosed
                } else {
                    PollKind::Disclosed
                },
                max_selections,
            };

            self.is_sending.set(true);
            self.update_send_button();

            spawn!(clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    let result = timeline.send_poll(poll).await;
                    imp.is_sending.set(false);

                    match result {
                        Ok(()) => {
                            imp.obj().close();
                        }
                        Err(error) => {
                            error!("Could not send poll: {error}");
                            imp.toast_overlay.add_toast(adw::Toast::new(&match error {
                                commune_core::session::PollError::Timeline(_) => {
                                    gettext("Could not send the poll")
                                }
                                error => poll_error_message(&error),
                            }));
                            imp.update_send_button();
                        }
                    }
                }
            ));
        }
    }
}

glib::wrapper! {
    /// A dialog to write a poll and send it.
    pub struct PollCreateDialog(ObjectSubclass<imp::PollCreateDialog>)
        @extends gtk::Widget, adw::Dialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PollCreateDialog {
    /// Create a dialog to send a poll through the given timeline.
    pub fn new(timeline: &Timeline) -> Self {
        let obj = glib::Object::new::<Self>();
        obj.imp().timeline.set(Some(timeline));
        obj
    }
}
