//! The versions of a message that was edited: `doc/edit-history.md`.

use adw::prelude::*;
use commune_core::session::{EditRevision, EditRevisionContent};
use gettextrs::gettext;
use gtk::{glib, glib::clone, pango};

use crate::{prelude::*, session::Event, spawn};

/// Present the versions of the given event over the given widget, oldest
/// first. The dialog opens at once and fills when the versions arrive,
/// since the homeserver may have to be asked for them.
pub(super) fn present_edit_history_dialog(event: &Event, parent: &impl IsA<gtk::Widget>) {
    let Some(event_id) = event.event_id() else {
        return;
    };
    let timeline = event.timeline().core();

    let stack = gtk::Stack::new();
    stack.add_named(
        &adw::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(32)
            .height_request(32)
            .build(),
        Some("loading"),
    );
    let status = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .build();
    status.add_css_class("compact");
    stack.add_named(&status, Some("status"));

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .valign(gtk::Align::Start)
        .build();
    list.add_css_class("boxed-list");
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(
            &adw::Clamp::builder()
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .child(&list)
                .build(),
        )
        .build();
    stack.add_named(&scrolled, Some("list"));

    let toolbar_view = adw::ToolbarView::builder().content(&stack).build();
    toolbar_view.add_top_bar(&adw::HeaderBar::new());

    let dialog = adw::Dialog::builder()
        .title(gettext("Message Edits"))
        .content_width(500)
        .content_height(400)
        .child(&toolbar_view)
        .build();
    dialog.present(Some(parent));

    spawn!(clone!(
        #[weak]
        stack,
        #[weak]
        status,
        #[weak]
        list,
        async move {
            match timeline.edit_revisions(event_id).await {
                Ok(revisions) if revisions.is_empty() => {
                    status.set_icon_name(Some("document-edit-symbolic"));
                    status.set_title(&gettext("No Edits Found"));
                    stack.set_visible_child_name("status");
                }
                Ok(revisions) => {
                    let last = revisions.len() - 1;
                    for (position, revision) in revisions.iter().enumerate() {
                        list.append(&revision_row(revision, position, last));
                    }
                    stack.set_visible_child_name("list");
                }
                Err(_) => {
                    status.set_title(&gettext("Could Not Load the Edits"));
                    stack.set_visible_child_name("status");
                }
            }
        }
    ));
}

/// The row of one version: which it is and when, over what it said.
fn revision_row(revision: &EditRevision, position: usize, last: usize) -> gtk::ListBoxRow {
    let which = if position == 0 {
        gettext("Original")
    } else if position == last {
        gettext("Current")
    } else {
        gettext("Edit")
    };
    let time = revision
        .timestamp_ms
        .and_then(|ms| i64::try_from(ms / 1000).ok())
        .and_then(|secs| glib::DateTime::from_unix_local(secs).ok())
        .and_then(|time| time.format("%c").ok());
    let caption = match time {
        Some(time) => format!("{which} · {time}"),
        None => which,
    };

    let caption = gtk::Label::builder()
        .label(caption)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    caption.add_css_class("caption");
    caption.add_css_class("dim-label");

    let (text, is_text) = match &revision.content {
        EditRevisionContent::Text(body) => (body.clone(), true),
        EditRevisionContent::UnableToDecrypt => {
            (gettext("This version could not be decrypted"), false)
        }
        EditRevisionContent::Removed => (gettext("This version was removed"), false),
        EditRevisionContent::Other => (gettext("This version has no text to show"), false),
    };
    let body = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .selectable(is_text)
        .build();
    if !is_text {
        body.add_css_class("dim-label");
    }

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&caption);
    content.append(&body);

    gtk::ListBoxRow::builder()
        .activatable(false)
        .child(&content)
        .build()
}
