mod audio;
mod audio_row;
mod event;
mod file;
mod file_row;
mod timeline;
mod visual_media;
mod visual_media_item;
mod visual_media_row_item;
mod visual_media_row_model;

use gtk::{glib, glib::clone, prelude::*};

pub(crate) use self::{
    audio::AudioHistoryViewer, file::FileHistoryViewer, timeline::HistoryViewerTimeline,
    visual_media::VisualMediaHistoryViewer,
};
use self::{
    audio_row::AudioRow,
    event::{HistoryViewerEvent, HistoryViewerEventType},
    file_row::FileRow,
    visual_media_item::VisualMediaItem,
    visual_media_row_item::{MAX_COLUMNS, VisualMediaRowItem, n_columns_for_width},
    visual_media_row_model::{MediaAge, VisualMediaRow, VisualMediaRowModel},
};

/// Keep the given list view on the first of its events when the first ones are
/// loaded.
///
/// A list view holds on to the item that it is scrolled to. The loading row is
/// there before any event, so that is the one it holds, and the events that are
/// inserted before it push the most recent ones out of the top of the view.
/// Once the first event is held instead, what is added after it does not move
/// the view, so this has to be done once, and the user is free to scroll while
/// the rest is loading.
///
/// This must be called after the model of the list view was set.
fn hold_first_event(list_view: &gtk::ListView) {
    let Some(model) = list_view.model() else {
        return;
    };

    model.connect_items_changed(clone!(
        #[weak]
        list_view,
        move |model, position, _, added| {
            if position != 0 || added == 0 || !first_item_is_event(model) {
                return;
            }

            // Wait until the list view has handled the change too.
            glib::idle_add_local_once(clone!(
                #[weak]
                list_view,
                move || {
                    if list_view
                        .model()
                        .is_some_and(|model| first_item_is_event(&model))
                    {
                        // The focus is held the same way, and moving it to the list
                        // later would scroll to it.
                        list_view.scroll_to(0, gtk::ListScrollFlags::FOCUS, None);
                    }
                }
            ));
        }
    ));
}

/// Whether the first item of the given model is an event, rather than the
/// loading row.
fn first_item_is_event(model: &gtk::SelectionModel) -> bool {
    model
        .item(0)
        .is_some_and(|item| item.is::<HistoryViewerEvent>())
}
