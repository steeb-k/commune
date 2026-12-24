//! How the media are spread over the rows, without the GTK objects, so that it
//! can be tested without a display.

use super::MediaAge;

/// Which items of the source model a row presents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowLayout {
    /// The position of the first item of the row in the source model.
    pub(super) start: u32,
    /// The number of items of the row.
    pub(super) n_items: u32,
    /// The number of items that fit on the row.
    pub(super) n_columns: u32,
    /// The age of the section that the row belongs to.
    pub(super) age: Option<MediaAge>,
    /// Whether the row presents the loading item.
    pub(super) is_loading: bool,
}

impl RowLayout {
    /// The position after the last item of this row in the source model.
    pub(super) fn end(&self) -> u32 {
        self.start + self.n_items
    }

    /// Whether another item would fit on this row.
    ///
    /// The loading item has its row to itself, so there is never room beside
    /// it.
    fn has_room(&self) -> bool {
        !self.is_loading && self.n_items < self.n_columns
    }
}

/// The index of the first row that a change at the given position of the source
/// model can alter.
///
/// The rows before it can be kept. This is the number of rows when they can all
/// be.
pub(super) fn first_affected_row(rows: &[RowLayout], position: u32) -> usize {
    // The rows cover the source model without a gap, so the first row that ends
    // after the change is the one that contains it.
    let index = rows
        .iter()
        .position(|row| row.end() > position)
        .unwrap_or(rows.len());

    // When the change is at the very start of that row, the items that come there
    // now can belong to the row above. That is what happens every time events are
    // loaded: they are inserted between the last media and the loading item.
    match index.checked_sub(1) {
        Some(previous) if rows[previous].end() == position && rows[previous].has_room() => previous,
        _ => index,
    }
}

/// Spread items over rows.
///
/// The first item is at the position `start` of the source model, and
/// `previous_age` is the age of the row before it. The items are given as their
/// age, or `None` for the loading item.
pub(super) fn layout_rows(
    items: impl IntoIterator<Item = Option<MediaAge>>,
    start: u32,
    previous_age: Option<MediaAge>,
    n_columns: u32,
) -> Vec<RowLayout> {
    let mut rows = Vec::<RowLayout>::new();
    let mut age = previous_age;

    for (position, item_age) in (start..).zip(items) {
        let Some(item_age) = item_age else {
            // The loading item is presented on a row of its own, at the end of the
            // last section.
            rows.push(RowLayout {
                start: position,
                n_items: 1,
                n_columns: 1,
                age,
                is_loading: true,
            });
            continue;
        };

        // The events are paginated backwards but their timestamps are not guaranteed
        // to decrease, while the sections must stay in order, so an item is never
        // presented as more recent than the one before it.
        let item_age = age.map_or(item_age, |age| item_age.max(age));
        age = Some(item_age);

        // A row never spans two sections, so it can end before it is full.
        if let Some(row) = rows
            .last_mut()
            .filter(|row| row.has_room() && row.age == age)
        {
            row.n_items += 1;
        } else {
            rows.push(RowLayout {
                start: position,
                n_items: 1,
                n_columns,
                age,
                is_loading: false,
            });
        }
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: Option<MediaAge> = Some(MediaAge::ThisWeek);
    const MONTH: Option<MediaAge> = Some(MediaAge::EarlierThisMonth);
    const LOADING: Option<MediaAge> = None;

    /// Apply a change to the items, and to the rows the way the model does.
    fn splice(
        items: &mut Vec<Option<MediaAge>>,
        rows: &mut Vec<RowLayout>,
        position: usize,
        removed: usize,
        added: &[Option<MediaAge>],
        n_columns: u32,
    ) {
        items.splice(position..position + removed, added.iter().copied());

        let index = first_affected_row(rows, position as u32);
        rows.truncate(index);

        let start = rows.last().map_or(0, RowLayout::end);
        let age = rows.last().and_then(|row| row.age);
        rows.extend(layout_rows(
            items[start as usize..].iter().copied(),
            start,
            age,
            n_columns,
        ));
    }

    /// The number of items on each row.
    fn widths(rows: &[RowLayout]) -> Vec<u32> {
        rows.iter().map(|row| row.n_items).collect()
    }

    #[test]
    fn small_batches_before_the_loading_item_fill_the_rows() {
        let mut items = Vec::new();
        let mut rows = Vec::new();
        splice(&mut items, &mut rows, 0, 0, &[LOADING], 5);

        // An encrypted room is loaded twenty events at a time, of which only a few
        // are media.
        for batch in [5, 1, 3, 2, 3, 3, 1, 1, 4] {
            let position = items.len() - 1;
            splice(&mut items, &mut rows, position, 0, &vec![WEEK; batch], 5);
        }

        assert_eq!(widths(&rows), [5, 5, 5, 5, 3, 1]);
        assert!(rows.last().is_some_and(|row| row.is_loading));

        // Nothing is left to repair when the loading item goes.
        let position = items.len() - 1;
        splice(&mut items, &mut rows, position, 1, &[], 5);
        assert_eq!(widths(&rows), [5, 5, 5, 5, 3]);
    }

    #[test]
    fn many_small_changes_give_the_rows_of_a_single_one() {
        for n_columns in 1..=5 {
            for batch in 1..=7 {
                let mut items = vec![LOADING];
                let mut rows = layout_rows(items.clone(), 0, None, n_columns);

                for step in 0..40_usize {
                    let age = if step < 17 { WEEK } else { MONTH };
                    let position = items.len() - 1;
                    splice(
                        &mut items,
                        &mut rows,
                        position,
                        0,
                        &vec![age; batch],
                        n_columns,
                    );
                    assert_eq!(rows, layout_rows(items.clone(), 0, None, n_columns));
                }

                // Media can go too, when they are redacted.
                while items.len() > 1 {
                    let position = (items.len() * 7 / 11).min(items.len() - 1);
                    splice(&mut items, &mut rows, position, 1, &[], n_columns);
                    assert_eq!(rows, layout_rows(items.clone(), 0, None, n_columns));
                }
            }
        }
    }

    #[test]
    fn rows_that_cannot_change_are_kept() {
        let rows = layout_rows([WEEK, WEEK, WEEK, WEEK, LOADING], 0, None, 2);
        assert_eq!(widths(&rows), [2, 2, 1]);

        // The row above the loading item is full.
        assert_eq!(first_affected_row(&rows, 4), 2);
        // In the middle and at the start of a row.
        assert_eq!(first_affected_row(&rows, 3), 1);
        assert_eq!(first_affected_row(&rows, 2), 1);
        // After everything.
        assert_eq!(first_affected_row(&rows, 5), 3);
        assert_eq!(first_affected_row(&[], 0), 0);

        // The row above the loading item has room.
        let rows = layout_rows([WEEK, WEEK, WEEK, LOADING], 0, None, 2);
        assert_eq!(first_affected_row(&rows, 3), 1);
    }
}
