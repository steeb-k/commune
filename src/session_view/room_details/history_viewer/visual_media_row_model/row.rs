use gtk::{glib, subclass::prelude::*};

use super::{MediaAge, RowLayout};

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Debug, Default)]
    pub struct VisualMediaRow {
        /// The items presented on this row.
        pub(super) items: RefCell<Vec<glib::Object>>,
        /// Where the row is in the source model, and what it is.
        pub(super) layout: Cell<Option<RowLayout>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VisualMediaRow {
        const NAME: &'static str = "VisualMediaRow";
        type Type = super::VisualMediaRow;
    }

    impl ObjectImpl for VisualMediaRow {}
}

glib::wrapper! {
    /// A row of the visual media history viewer.
    ///
    /// A row never spans two sections, so the last row of a section can have
    /// fewer items than the others.
    pub struct VisualMediaRow(ObjectSubclass<imp::VisualMediaRow>);
}

impl VisualMediaRow {
    /// Construct a row presenting the given items, which are the ones that the
    /// layout covers.
    pub(super) fn new(items: Vec<glib::Object>, layout: RowLayout) -> Self {
        let obj = glib::Object::new::<Self>();

        let imp = obj.imp();
        imp.items.replace(items);
        imp.layout.set(Some(layout));

        obj
    }

    /// Where this row is in the source model, and what it is.
    pub(super) fn layout(&self) -> RowLayout {
        self.imp()
            .layout
            .get()
            .expect("layout should be set at construction")
    }

    /// The items presented on this row.
    pub(crate) fn items(&self) -> Vec<glib::Object> {
        self.imp().items.borrow().clone()
    }

    /// The number of items that fit on a full row.
    ///
    /// This is always at least 1, and the number of items of the row is never
    /// larger than it.
    pub(crate) fn n_columns(&self) -> u32 {
        self.layout().n_columns
    }

    /// The age of the section that this row belongs to.
    ///
    /// This is `None` only for the loading item when there is no media before
    /// it.
    pub(crate) fn age(&self) -> Option<MediaAge> {
        self.layout().age
    }

    /// Whether this row presents the loading item.
    pub(crate) fn is_loading(&self) -> bool {
        self.layout().is_loading
    }
}
