//! The two dialogs of scheduled messages: when to send, and what is
//! waiting. See `doc/scheduled-messages.md`.

use adw::prelude::*;
use commune_core::session::{
    MAX_SCHEDULE_DAYS, ScheduleError, ScheduledMessage, cancel_scheduled, scheduled_messages,
    send_scheduled_now,
};
use gettextrs::gettext;
use gtk::{glib, glib::clone, pango};

use crate::{
    Application, gettext_f, prelude::*, session::Session, spawn, system_settings::ClockFormat,
    toast,
};

/// Ask when the message in the composer is to be sent. Returns the time
/// in milliseconds since the epoch, or `None` when it was cancelled.
pub(super) async fn ask_send_time(parent: &impl IsA<gtk::Widget>) -> Option<u64> {
    // An hour from now, on the minute, is where it starts.
    let start = glib::DateTime::now_local()
        .ok()
        .and_then(|now| now.add_hours(1).ok())?;

    let calendar = gtk::Calendar::new();
    let hour = gtk::SpinButton::with_range(0.0, 23.0, 1.0);
    hour.set_orientation(gtk::Orientation::Vertical);
    hour.set_wrap(true);
    hour.set_value(f64::from(start.hour()));
    hour.set_tooltip_text(Some(&gettext("Hour")));
    let minute = gtk::SpinButton::with_range(0.0, 59.0, 1.0);
    minute.set_orientation(gtk::Orientation::Vertical);
    minute.set_wrap(true);
    minute.set_value(f64::from(start.minute()));
    minute.set_tooltip_text(Some(&gettext("Minute")));

    let time_box = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::Center)
        .build();
    time_box.append(&hour);
    time_box.append(&gtk::Label::new(Some(":")));
    time_box.append(&minute);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .build();
    content.append(&calendar);
    content.append(&time_box);

    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Send Later"))
        .body(gettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "Your homeserver keeps the message and sends it at this time, even if this app is closed. Up to {days} days ahead.",
            &[("days", &MAX_SCHEDULE_DAYS.to_string())],
        ))
        .extra_child(&content)
        .default_response("schedule")
        .close_response("cancel")
        .build();
    dialog.add_responses(&[
        ("cancel", &gettext("Cancel")),
        ("schedule", &gettext("Schedule")),
    ]);
    dialog.set_response_appearance("schedule", adw::ResponseAppearance::Suggested);

    if dialog.choose_future(Some(parent)).await != "schedule" {
        return None;
    }

    let date = calendar.date();
    let chosen = glib::DateTime::from_local(
        date.year(),
        date.month(),
        date.day_of_month(),
        hour.value_as_int(),
        minute.value_as_int(),
        0.0,
    )
    .ok()?;
    u64::try_from(chosen.to_unix()).ok().map(|secs| secs * 1000)
}

/// The sentence for a message that could not be scheduled.
pub(super) fn schedule_error_message(error: &ScheduleError) -> String {
    match error {
        ScheduleError::InPast => gettext("That time has already passed"),
        ScheduleError::TooFarAhead => gettext_f(
            // Translators: Do NOT translate the content between '{' and '}',
            // this is a variable name.
            "A message can be scheduled up to {days} days ahead",
            &[("days", &MAX_SCHEDULE_DAYS.to_string())],
        ),
        ScheduleError::Unsupported => gettext("Your homeserver does not keep messages for later"),
        _ => gettext("Could not schedule the message"),
    }
}

/// Present the messages the homeserver is holding for the account, in
/// every room, each with a way to send it now or to drop it.
pub(super) fn present_scheduled_messages(session: &Session, parent: &impl IsA<gtk::Widget>) {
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
        .icon_name("document-open-recent-symbolic")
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

    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_child(Some(&stack));
    let toolbar_view = adw::ToolbarView::builder().content(&toast_overlay).build();
    toolbar_view.add_top_bar(&adw::HeaderBar::new());

    let dialog = adw::Dialog::builder()
        .title(gettext("Scheduled Messages"))
        .content_width(500)
        .content_height(420)
        .child(&toolbar_view)
        .build();
    dialog.present(Some(parent));

    spawn!(clone!(
        #[weak]
        session,
        #[weak]
        stack,
        #[weak]
        status,
        #[weak]
        list,
        async move {
            fill(&session, &stack, &status, &list).await;
        }
    ));
}

/// Ask the homeserver what is waiting and write it into the list.
async fn fill(
    session: &Session,
    stack: &gtk::Stack,
    status: &adw::StatusPage,
    list: &gtk::ListBox,
) {
    let client = session.client();
    match scheduled_messages(&client).await {
        Ok(messages) if messages.is_empty() => {
            status.set_title(&gettext("Nothing Is Scheduled"));
            status.set_description(Some(&gettext(
                "Choose Send Later in the composer’s menu to have a message sent at a time you pick.",
            )));
            stack.set_visible_child_name("status");
        }
        Ok(messages) => {
            list.remove_all();
            for message in messages {
                list.append(&message_row(session, message, stack, status, list));
            }
            stack.set_visible_child_name("list");
        }
        Err(error) => {
            tracing::error!("Could not list the scheduled messages: {error}");
            status.set_icon_name(Some("dialog-error-symbolic"));
            status.set_title(&gettext("Could Not Load the Scheduled Messages"));
            stack.set_visible_child_name("status");
        }
    }
}

/// The row of one waiting message: where and when, what it says, and the
/// two things that can be done with it.
fn message_row(
    session: &Session,
    message: ScheduledMessage,
    stack: &gtk::Stack,
    status: &adw::StatusPage,
    list: &gtk::ListBox,
) -> gtk::ListBoxRow {
    let room_name = session
        .room_list()
        .get(&message.room_id)
        .map_or_else(|| message.room_id.to_string(), |room| room.display_name());
    let time = i64::try_from(message.send_at_ms / 1000)
        .ok()
        .and_then(|secs| glib::DateTime::from_unix_local(secs).ok())
        .and_then(|time| {
            // The day as the locale writes it, the time by the system's
            // clock setting, as the timeline does.
            let clock_format = Application::default().system_settings().clock_format();
            let format = if clock_format == ClockFormat::TwelveHours {
                "%a %x · %I:%M %p"
            } else {
                "%a %x · %R"
            };
            time.format(format).ok()
        })
        .map(String::from)
        .unwrap_or_default();

    let caption = gtk::Label::builder()
        .label(format!("{room_name} · {time}"))
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    caption.add_css_class("caption");
    caption.add_css_class("dim-label");

    let body = gtk::Label::builder()
        .label(
            message
                .body
                .clone()
                .unwrap_or_else(|| gettext("An encrypted message scheduled from another device")),
        )
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .lines(4)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    if message.body.is_none() {
        body.add_css_class("dim-label");
    }

    let send_now = gtk::Button::with_label(&gettext("Send Now"));
    let cancel = gtk::Button::with_label(&gettext("Cancel Message"));
    cancel.add_css_class("destructive-action");
    let buttons = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::End)
        .build();
    buttons.append(&send_now);
    buttons.append(&cancel);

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
    content.append(&buttons);

    for (button, now) in [(send_now, true), (cancel, false)] {
        let delay_id = message.delay_id.clone();
        button.connect_clicked(clone!(
            #[weak]
            session,
            #[weak]
            stack,
            #[weak]
            status,
            #[weak]
            list,
            move |button| {
                button.set_sensitive(false);
                let delay_id = delay_id.clone();
                spawn!(clone!(
                    #[weak]
                    button,
                    async move {
                        let client = session.client();
                        let result = if now {
                            send_scheduled_now(&client, delay_id).await
                        } else {
                            cancel_scheduled(&client, delay_id).await
                        };
                        if let Err(error) = result {
                            tracing::error!("Could not change the scheduled message: {error}");
                            toast!(
                                button,
                                if now {
                                    gettext("Could not send the message")
                                } else {
                                    gettext("Could not cancel the message")
                                }
                            );
                        }
                        fill(&session, &stack, &status, &list).await;
                    }
                ));
            }
        ));
    }

    gtk::ListBoxRow::builder()
        .activatable(false)
        .child(&content)
        .build()
}
