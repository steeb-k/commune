//! The widget that lays out a table in a message.

use gtk::{gdk, glib, glib::clone, graphene, gsk, pango, prelude::*, subclass::prelude::*};

/// The narrowest a column is made while its content would still be wider,
/// in characters.
///
/// This is what keeps a word whole: below it the table scrolls sideways
/// rather than breaking every cell into a column of letters.
const COLUMN_FLOOR_CHARS: i32 = 12;

/// The widest a column asks to be, in characters. A cell that says more
/// than this wraps.
const COLUMN_CAP_CHARS: i32 = 48;

/// About how many lines the text of a cell may wrap into before the table
/// is made wider than its place instead.
const MAX_WRAPPED_LINES: i32 = 4;

/// The sizes the columns of a table ask for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ColumnRequests {
    /// The narrowest each column may be.
    pub(super) min: Vec<i32>,
    /// The width each column would like.
    pub(super) nat: Vec<i32>,
}

impl ColumnRequests {
    /// The sum of the narrowest widths.
    pub(super) fn min_width(&self) -> i32 {
        self.min.iter().sum()
    }

    /// The sum of the widths the columns would like.
    pub(super) fn nat_width(&self) -> i32 {
        self.nat.iter().sum()
    }

    /// Add the request of a cell of the given column.
    ///
    /// A cell is never asked to be narrower than `floor` unless all of it
    /// fits in less, nor so narrow that it would wrap into more than about
    /// [`MAX_WRAPPED_LINES`] lines, and never asks for more than `cap`
    /// unless it cannot be narrower.
    pub(super) fn add_cell(
        &mut self,
        column: usize,
        cell_min: i32,
        cell_nat: i32,
        floor: i32,
        cap: i32,
    ) {
        if self.min.len() <= column {
            self.min.resize(column + 1, 0);
            self.nat.resize(column + 1, 0);
        }

        // The narrowest that still reads: a short cell whole, a long one
        // in a few lines rather than in a tower of them.
        let readable = floor.max((cell_nat / MAX_WRAPPED_LINES).min(cap));
        let min = cell_min.max(cell_nat.min(readable));
        let nat = cell_nat.min(cap).max(min);

        self.min[column] = self.min[column].max(min);
        self.nat[column] = self.nat[column].max(nat);
    }

    /// The widths of the columns in a table of the given width.
    ///
    /// Every column gets what it would like when there is room for that.
    /// With less, what there is beyond the narrowest widths is shared out
    /// in proportion to how much more each column wanted, so the column
    /// with the long text gets the room and the column of numbers stays
    /// narrow. With less than the narrowest widths the columns keep those:
    /// the table is then wider than its place and scrolls.
    pub(super) fn widths_for(&self, width: i32) -> Vec<i32> {
        let min_width = self.min_width();
        let nat_width = self.nat_width();

        if width >= nat_width {
            return self.nat.clone();
        }
        if width <= min_width {
            return self.min.clone();
        }

        let extra = i64::from(width - min_width);
        let wanted = i64::from(nat_width - min_width);

        let mut widths = self
            .min
            .iter()
            .zip(&self.nat)
            .map(|(min, nat)| {
                let share = extra * i64::from(nat - min) / wanted;
                min + i32::try_from(share).unwrap_or(0)
            })
            .collect::<Vec<_>>();

        // The pixels the division left over go to the columns that can
        // still take one, from the first.
        let mut left = width - widths.iter().sum::<i32>();
        for (width, nat) in widths.iter_mut().zip(&self.nat) {
            if left <= 0 {
                break;
            }
            if *width < *nat {
                *width += 1;
                left -= 1;
            }
        }

        widths
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Debug, Default)]
    pub struct MessageTable {
        /// The number of columns.
        pub(super) columns: Cell<usize>,
        /// The cells, a row after the other.
        pub(super) cells: RefCell<Vec<gtk::Widget>>,
        /// The position of the table when it is wider than its place.
        adjustment: gtk::Adjustment,
        /// The scrollbar shown when the table is wider than its place.
        scrollbar: RefCell<Option<gtk::Scrollbar>>,
        /// Whether the table is wider than its place.
        scrolls: Cell<bool>,
        /// Whether the children are being given their place right now.
        allocating: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MessageTable {
        const NAME: &'static str = "ContentMessageTable";
        type Type = super::MessageTable;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for MessageTable {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            obj.add_css_class("message-table");
            obj.set_halign(gtk::Align::Start);
            obj.set_overflow(gtk::Overflow::Hidden);

            let scrollbar =
                gtk::Scrollbar::new(gtk::Orientation::Horizontal, Some(&self.adjustment));
            scrollbar.set_parent(&*obj);
            scrollbar.set_child_visible(false);
            self.scrollbar.replace(Some(scrollbar));

            self.adjustment.connect_value_changed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    if !imp.allocating.get() {
                        imp.obj().queue_allocate();
                    }
                }
            ));

            // A sideways scroll, or a scroll with Shift held, moves the
            // table; anything else is the room's.
            let scroll =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            scroll.connect_scroll(clone!(
                #[weak(rename_to = imp)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, dx, dy| imp.scrolled(controller, dx, dy)
            ));
            obj.add_controller(scroll);
        }

        fn dispose(&self) {
            for cell in self.cells.take() {
                cell.unparent();
            }
            if let Some(scrollbar) = self.scrollbar.take() {
                scrollbar.unparent();
            }
        }
    }

    impl WidgetImpl for MessageTable {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let requests = self.column_requests();

            if orientation == gtk::Orientation::Horizontal {
                // The table can be put in less than its columns need, since
                // it scrolls then; it does not ask the message to be wide.
                let (floor, _) = self.column_limits();
                let min = requests.min_width().min(floor * 2);
                return (min, requests.nat_width().max(min), -1, -1);
            }

            // Without a width, the height is the one at the natural width,
            // which is the least the table is ever high: a narrower table
            // only wraps more.
            let (widths, scrolls) = if for_size < 0 {
                (requests.nat.clone(), false)
            } else {
                (
                    requests.widths_for(for_size),
                    for_size < requests.min_width(),
                )
            };

            let mut height = self.row_heights(&widths).iter().sum::<i32>();
            if scrolls {
                height += self.scrollbar_height();
            }

            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let requests = self.column_requests();
            let scrolls = width < requests.min_width();
            let widths = requests.widths_for(width);
            let content_width = widths.iter().sum::<i32>();
            let heights = self.row_heights(&widths);
            let content_height = heights.iter().sum::<i32>();

            self.allocating.set(true);
            self.scrolls.set(scrolls);
            let upper = f64::from(content_width.max(width));
            let page = f64::from(width);
            let value = self.adjustment.value().clamp(0.0, upper - page);
            self.adjustment
                .configure(value, 0.0, upper, page * 0.1, page * 0.9, page);
            self.allocating.set(false);

            // Whole pixels, or the text of every cell is drawn blurred.
            #[allow(clippy::cast_possible_truncation)]
            let offset = if scrolls { value.round() as i32 } else { 0 };

            let columns = self.columns.get().max(1);
            let mut y = 0;
            for (row, cells) in self.cells.borrow().chunks(columns).enumerate() {
                let row_height = heights.get(row).copied().unwrap_or(0);
                let mut x = -offset;

                for (cell, cell_width) in cells.iter().zip(&widths) {
                    #[allow(clippy::cast_precision_loss)]
                    let transform =
                        gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
                    cell.allocate(*cell_width, row_height, -1, Some(transform));
                    x += cell_width;
                }

                y += row_height;
            }

            if let Some(scrollbar) = self.scrollbar.borrow().as_ref() {
                scrollbar.set_child_visible(scrolls);

                if scrolls {
                    let scrollbar_height = self.scrollbar_height();
                    #[allow(clippy::cast_precision_loss)]
                    let transform = gsk::Transform::new()
                        .translate(&graphene::Point::new(0.0, content_height as f32));
                    scrollbar.allocate(width, scrollbar_height, -1, Some(transform));
                }
            }
        }
    }

    impl MessageTable {
        /// The narrowest a column with more to say is made and the widest a
        /// column asks to be, in pixels.
        fn column_limits(&self) -> (i32, i32) {
            let metrics = self.obj().pango_context().metrics(None, None);
            let char_width = (metrics.approximate_char_width() / pango::SCALE).max(1);

            (
                char_width * COLUMN_FLOOR_CHARS,
                char_width * COLUMN_CAP_CHARS,
            )
        }

        /// What the columns ask for.
        fn column_requests(&self) -> ColumnRequests {
            let (floor, cap) = self.column_limits();
            let columns = self.columns.get().max(1);
            let mut requests = ColumnRequests::default();

            for (index, cell) in self.cells.borrow().iter().enumerate() {
                let (min, nat, ..) = cell.measure(gtk::Orientation::Horizontal, -1);
                requests.add_cell(index % columns, min, nat, floor, cap);
            }

            requests
        }

        /// The height of each row when the columns have the given widths.
        fn row_heights(&self, widths: &[i32]) -> Vec<i32> {
            let columns = self.columns.get().max(1);

            self.cells
                .borrow()
                .chunks(columns)
                .map(|cells| {
                    cells
                        .iter()
                        .zip(widths)
                        .map(|(cell, width)| cell.measure(gtk::Orientation::Vertical, *width).0)
                        .max()
                        .unwrap_or(0)
                })
                .collect()
        }

        /// The height the scrollbar takes.
        fn scrollbar_height(&self) -> i32 {
            self.scrollbar.borrow().as_ref().map_or(0, |scrollbar| {
                scrollbar.measure(gtk::Orientation::Vertical, -1).1
            })
        }

        /// Handle a scroll over the table.
        fn scrolled(
            &self,
            controller: &gtk::EventControllerScroll,
            dx: f64,
            dy: f64,
        ) -> glib::Propagation {
            if !self.scrolls.get() {
                return glib::Propagation::Proceed;
            }

            let shift = controller
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let delta = if dx.abs() > dy.abs() {
                dx
            } else if shift && dy != 0.0 {
                dy
            } else {
                return glib::Propagation::Proceed;
            };

            let delta = if controller.unit() == gdk::ScrollUnit::Wheel {
                delta * self.adjustment.step_increment()
            } else {
                delta
            };
            self.adjustment.set_value(self.adjustment.value() + delta);

            glib::Propagation::Stop
        }
    }
}

glib::wrapper! {
    /// A table in a message: rows of cells in columns as wide as what they
    /// hold.
    ///
    /// This is its own layout rather than a `GtkGrid` because of what a
    /// table has to do in a narrow message. A grid shares the width out
    /// until every column is a letter wide, and a `GtkScrolledWindow` around
    /// one asks for the grid's height without saying how wide it will be, so
    /// the cells that then wrap are cut off. Here a column is never narrower
    /// than a dozen characters while it has more to say, the width beyond
    /// that goes to the columns that wanted it, and a table that still does
    /// not fit scrolls sideways in place, under a scrollbar of its own.
    pub struct MessageTable(ObjectSubclass<imp::MessageTable>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MessageTable {
    /// Construct a table with the given number of columns.
    pub(super) fn new(columns: usize) -> Self {
        let obj = glib::Object::new::<Self>();
        obj.imp().columns.set(columns);
        obj
    }

    /// Add the given cell at the end of the table. A row is full after as
    /// many cells as there are columns.
    pub(super) fn append_cell(&self, cell: &impl IsA<gtk::Widget>) {
        let cell = cell.upcast_ref();
        cell.set_parent(self);
        self.imp().cells.borrow_mut().push(cell.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::ColumnRequests;

    fn requests(cells: &[(i32, i32)]) -> ColumnRequests {
        let mut requests = ColumnRequests::default();
        for (column, (min, nat)) in cells.iter().enumerate() {
            requests.add_cell(column, *min, *nat, 100, 400);
        }
        requests
    }

    #[test]
    fn a_short_cell_is_never_squeezed() {
        // All of "yes" fits in 30: that is the narrowest it gets, although
        // the label itself could wrap down to a letter.
        let requests = requests(&[(8, 30), (8, 900)]);

        assert_eq!(requests.min, [30, 225]);
        assert_eq!(requests.nat, [30, 400]);
    }

    #[test]
    fn a_long_cell_is_not_made_a_tower() {
        // A quarter of what it would like, up to the cap; never under the
        // floor.
        assert_eq!(requests(&[(8, 300)]).min, [100]);
        assert_eq!(requests(&[(8, 1000)]).min, [250]);
        assert_eq!(requests(&[(8, 5000)]).min, [400]);
    }

    #[test]
    fn a_cell_that_cannot_wrap_keeps_its_width() {
        let requests = requests(&[(500, 500)]);

        assert_eq!(requests.min, [500]);
        assert_eq!(requests.nat, [500]);
    }

    #[test]
    fn the_widest_request_of_a_column_wins() {
        let mut requests = ColumnRequests::default();
        requests.add_cell(0, 8, 40, 100, 400);
        requests.add_cell(0, 8, 250, 100, 400);

        assert_eq!(requests.min, [100]);
        assert_eq!(requests.nat, [250]);
    }

    #[test]
    fn room_is_shared_by_how_much_more_was_wanted() {
        let requests = requests(&[(8, 30), (8, 900), (8, 200)]);
        assert_eq!(requests.min, [30, 225, 100]);
        assert_eq!(requests.min_width(), 355);
        assert_eq!(requests.nat_width(), 630);

        // Enough for everything, and more.
        assert_eq!(requests.widths_for(630), [30, 400, 200]);
        assert_eq!(requests.widths_for(2000), [30, 400, 200]);

        // Too little: the narrowest widths, wider than the place given.
        assert_eq!(requests.widths_for(355), [30, 225, 100]);
        assert_eq!(requests.widths_for(50), [30, 225, 100]);

        // In between: 75 to share, by how much more each wanted, and the
        // pixel the division leaves goes to the first that can take it.
        assert_eq!(requests.widths_for(430), [30, 273, 127]);

        // Whatever the width, all of it is used.
        for width in 355..=630 {
            assert_eq!(requests.widths_for(width).iter().sum::<i32>(), width);
        }
    }
}
