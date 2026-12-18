//! The saves of whole rooms, as rows: where each one stands, and the
//! buttons to pause, carry on with and drop it.
//!
//! The jobs themselves are the core's (`commune_core::media_save`); this
//! only draws them. It is used twice: on a history viewer, where it shows
//! the job of that room and that kind and is hidden when there is none,
//! and in the account settings, where it shows them all. It is built in
//! code rather than from a template because it is a handful of widgets
//! that are made and thrown away as jobs come and go.
//!
//! See `doc/media-saving.md`.

use std::{cell::RefCell, collections::HashMap};

use adw::{prelude::*, subclass::prelude::*};
use commune_core::{
    media_save::{MediaSaver, SaveJob, SaveKind, SavePhase, SaveWait},
    session::MediaHistoryKind,
};
use gettextrs::gettext;
use gtk::{glib, glib::clone};
use ruma::OwnedRoomId;
use tokio::task::AbortHandle;

use crate::{
    core_bridge::observe::ObjectWatcher,
    i18n::{gettext_f, ngettext_f},
    prelude::*,
    session::{Room, Session},
};

/// The widgets of one job.
#[derive(Debug)]
struct JobRow {
    row: gtk::ListBoxRow,
    title: gtk::Label,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    pause: gtk::Button,
    cancel: gtk::Button,
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct MediaSaveJobs {
        pub(super) list_box: gtk::ListBox,
        pub(super) rows: RefCell<HashMap<String, JobRow>>,
        pub(super) saver: RefCell<Option<MediaSaver>>,
        /// The room and kind whose job is shown; without one, every job
        /// is, each named after its room.
        pub(super) only: RefCell<Option<(OwnedRoomId, SaveKind)>>,
        pub(super) watch: RefCell<Option<AbortHandle>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MediaSaveJobs {
        const NAME: &'static str = "MediaSaveJobs";
        type Type = super::MediaSaveJobs;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for MediaSaveJobs {
        fn constructed(&self) {
            self.parent_constructed();

            self.list_box.set_selection_mode(gtk::SelectionMode::None);
            self.list_box.add_css_class("boxed-list");

            let obj = self.obj();
            obj.set_child(Some(&self.list_box));
            // Nothing to show until a job says otherwise.
            obj.set_visible(false);
        }

        fn dispose(&self) {
            if let Some(handle) = self.watch.take() {
                handle.abort();
            }
        }
    }

    impl WidgetImpl for MediaSaveJobs {}
    impl BinImpl for MediaSaveJobs {}

    impl MediaSaveJobs {
        /// Show the given jobs.
        pub(super) fn update(&self, jobs: &[SaveJob]) {
            let only = self.only.borrow().clone();
            let shown: Vec<&SaveJob> = jobs
                .iter()
                .filter(|job| {
                    only.as_ref()
                        .is_none_or(|(room_id, kind)| job.room_id == *room_id && job.kind == *kind)
                })
                .collect();

            let mut rows = self.rows.borrow_mut();
            rows.retain(|id, job_row| {
                let keep = shown.iter().any(|job| job.id == *id);
                if !keep {
                    self.list_box.remove(&job_row.row);
                }
                keep
            });

            for job in &shown {
                let job_row = rows.entry(job.id.clone()).or_insert_with(|| {
                    let job_row = self.build_row(&job.id);
                    self.list_box.append(&job_row.row);
                    job_row
                });
                Self::update_row(job_row, job, only.is_none());
            }

            self.obj().set_visible(!rows.is_empty());
        }

        fn build_row(&self, id: &str) -> JobRow {
            let title = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let status = gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build();
            status.add_css_class("dim-label");
            status.add_css_class("caption");
            let progress = gtk::ProgressBar::builder().pulse_step(0.1).build();

            let text = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            text.append(&title);
            text.append(&status);
            text.append(&progress);

            let pause = gtk::Button::builder().valign(gtk::Align::Center).build();
            pause.add_css_class("flat");
            let cancel = gtk::Button::builder()
                .icon_name("window-close-symbolic")
                .valign(gtk::Align::Center)
                .build();
            cancel.add_css_class("flat");

            pause.connect_clicked(clone!(
                #[weak(rename_to = imp)]
                self,
                #[to_owned]
                id,
                move |_| {
                    let Some(saver) = imp.saver.borrow().clone() else {
                        return;
                    };
                    let paused = saver
                        .jobs()
                        .iter()
                        .find(|job| job.id == id)
                        .is_some_and(|job| job.paused);
                    if paused {
                        saver.resume(&id);
                    } else {
                        saver.pause(&id);
                    }
                }
            ));
            cancel.connect_clicked(clone!(
                #[weak(rename_to = imp)]
                self,
                #[to_owned]
                id,
                move |_| {
                    if let Some(saver) = imp.saver.borrow().as_ref() {
                        saver.cancel(&id);
                    }
                }
            ));

            let content = gtk::Box::builder()
                .spacing(6)
                .margin_top(9)
                .margin_bottom(9)
                .margin_start(12)
                .margin_end(6)
                .build();
            content.append(&text);
            content.append(&pause);
            content.append(&cancel);

            let row = gtk::ListBoxRow::builder()
                .activatable(false)
                .child(&content)
                .build();

            JobRow {
                row,
                title,
                status,
                progress,
                pause,
                cancel,
            }
        }

        fn update_row(job_row: &JobRow, job: &SaveJob, name_room: bool) {
            let done = job.phase == SavePhase::Done;

            let what = match job.kind {
                SaveKind::Media => gettext("Pictures and videos"),
                SaveKind::File => gettext("Files"),
                SaveKind::Audio => gettext("Audio"),
            };
            job_row.title.set_label(&if name_room {
                format!("{} · {what}", job.room_name)
            } else if job.selection {
                if done {
                    gettext("Saved the Selection")
                } else {
                    gettext("Saving the Selection")
                }
            } else if done {
                gettext("Saved Everything")
            } else {
                gettext("Saving Everything")
            });

            job_row.status.set_label(&status_text(job));
            if job.error.is_some() {
                job_row.status.add_css_class("error");
            } else {
                job_row.status.remove_css_class("error");
            }

            job_row.progress.set_visible(!done);
            if job.phase == SavePhase::Saving && job.total > 0 {
                #[allow(clippy::cast_precision_loss, reason = "a fraction for a progress bar")]
                job_row
                    .progress
                    .set_fraction(job.done() as f64 / job.total as f64);
            } else if job.paused {
                job_row.progress.set_fraction(0.0);
            } else {
                // Listing has no fraction to show; every update that
                // arrives moves the bar along instead.
                job_row.progress.pulse();
            }

            job_row.pause.set_visible(!done);
            if job.paused {
                job_row.pause.set_icon_name("media-playback-start-symbolic");
                job_row.pause.set_tooltip_text(Some(&gettext("Carry On")));
            } else {
                job_row.pause.set_icon_name("media-playback-pause-symbolic");
                job_row.pause.set_tooltip_text(Some(&gettext("Pause")));
            }
            job_row.cancel.set_tooltip_text(Some(&if done {
                gettext("Dismiss")
            } else {
                gettext("Cancel")
            }));
        }
    }
}

glib::wrapper! {
    /// The saves of whole rooms, as rows.
    pub struct MediaSaveJobs(ObjectSubclass<imp::MediaSaveJobs>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MediaSaveJobs {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MediaSaveJobs {
    /// Show the jobs of the given session: every one of them, or with a
    /// room and a kind only the one that saves those.
    pub(crate) fn set_session(
        &self,
        session: &Session,
        only: Option<(OwnedRoomId, MediaHistoryKind)>,
    ) {
        let imp = self.imp();
        if let Some(handle) = imp.watch.take() {
            handle.abort();
        }

        let saver = session.core().media_saver().clone();
        imp.only
            .replace(only.map(|(room_id, kind)| (room_id, kind.into())));

        let handle = ObjectWatcher::new(self)
            .follow(saver.subscribe_jobs(), |obj: &Self, jobs: Vec<SaveJob>| {
                obj.imp().update(&jobs);
            })
            .spawn();
        imp.watch.replace(Some(handle));

        imp.update(&saver.jobs());
        imp.saver.replace(Some(saver));
    }

    /// Whether a save of the shown room and kind is under way.
    pub(crate) fn is_saving(&self) -> bool {
        let imp = self.imp();
        let only = imp.only.borrow();
        let (Some(saver), Some((room_id, kind))) = (imp.saver.borrow().clone(), only.as_ref())
        else {
            return false;
        };
        saver
            .jobs()
            .iter()
            .any(|job| job.room_id == *room_id && job.kind == *kind && job.phase != SavePhase::Done)
    }

    /// Ask whether to save everything of the given kind the room holds,
    /// and queue the save if the answer is yes.
    pub(crate) async fn ask_save_all(&self, room: &Room, kind: MediaHistoryKind) {
        let Some(session) = room.session() else {
            return;
        };
        let saver = session.core().media_saver().clone();
        let folder = saver.folder().display().to_string();

        let body = match kind {
            MediaHistoryKind::Media => gettext_f(
                // Translators: Do NOT translate the content between '{' and '}',
                // this is a variable name. It is the path of a folder.
                "Every picture and video other people have sent to this room is saved to {folder}. Anything already saved is skipped.",
                &[("folder", &folder)],
            ),
            MediaHistoryKind::File => gettext_f(
                // Translators: Do NOT translate the content between '{' and '}',
                // this is a variable name. It is the path of a folder.
                "Every file other people have sent to this room is saved to {folder}. Anything already saved is skipped.",
                &[("folder", &folder)],
            ),
            MediaHistoryKind::Audio => gettext_f(
                // Translators: Do NOT translate the content between '{' and '}',
                // this is a variable name. It is the path of a folder.
                "Every audio file other people have sent to this room is saved to {folder}. Anything already saved is skipped.",
                &[("folder", &folder)],
            ),
        };
        let body = format!(
            "{body}\n\n{}",
            gettext(
                "It carries on in the background, through a dropped connection and after the app is closed and opened again. The folder is chosen in the account settings, where the save can also be paused or stopped."
            )
        );

        let dialog = adw::AlertDialog::builder()
            .heading(gettext("Save Everything?"))
            .body(body)
            .default_response("save")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("save", &gettext("Save All")),
        ]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);

        // Off, so that the save does what the saving of new media does.
        let include_own = gtk::CheckButton::builder()
            .label(gettext("Also save what I sent"))
            .halign(gtk::Align::Center)
            .build();
        dialog.set_extra_child(Some(&include_own));

        if dialog.choose_future(Some(self)).await == "save" {
            saver.enqueue(
                room.room_id(),
                &room.display_name(),
                kind,
                include_own.is_active(),
            );
        }
    }
}

/// The line that says where a job stands.
fn status_text(job: &SaveJob) -> String {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let failed = (job.failed > 0).then(|| {
        ngettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "{n} could not be fetched",
            "{n} could not be fetched",
            count(job.failed),
            &[("n", &job.failed.to_string())],
        )
    });

    if job.phase == SavePhase::Done {
        let mut parts = vec![ngettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "Saved {n} file",
            "Saved {n} files",
            count(job.saved),
            &[("n", &job.saved.to_string())],
        )];
        if job.skipped > 0 {
            parts.push(ngettext_f(
                // Translators: Do NOT translate the content between '{' and
                // '}', this is a variable name.
                "{n} already saved",
                "{n} already saved",
                count(job.skipped),
                &[("n", &job.skipped.to_string())],
            ));
        }
        parts.extend(failed);
        return parts.join(" · ");
    }

    let progress = match job.phase {
        SavePhase::Indexing => gettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "Listing the room · {n} found",
            &[("n", &job.total.to_string())],
        ),
        _ => gettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // these are variable names.
            "{done} of {total}",
            &[
                ("done", &job.done().to_string()),
                ("total", &job.total.to_string()),
            ],
        ),
    };

    let mut parts = Vec::new();
    if job.paused {
        parts.push(gettext("Paused"));
        parts.extend(job.error.clone());
    } else if let Some(SaveWait::Unreachable { retry_in }) = &job.waiting {
        parts.push(ngettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "The homeserver cannot be reached · trying again in {n} second",
            "The homeserver cannot be reached · trying again in {n} seconds",
            u32::try_from(*retry_in).unwrap_or(u32::MAX),
            &[("n", &retry_in.to_string())],
        ));
    }
    parts.push(progress);
    parts.extend(failed);
    parts.join(" · ")
}
