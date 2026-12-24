// Where the day dividers of a timeline go.
package io.github.steeb_k.commune.ui

import io.github.steeb_k.commune.core.FfiTimelineItem
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/// The items with a divider wherever the day changes in the time zone the
/// phone is in now, and nowhere else.
///
/// The core's items come with dividers already, placed by the SDK as each
/// event was added, in the time zone of that moment. A room's timeline is
/// kept for as long as the process lives, so after a flight the messages
/// said the new time of day under the days of the old zone. A divider that
/// is right stays the item it was, and with it the place the list holds.
internal fun dividedByLocalDay(
    items: List<FfiTimelineItem>,
    zone: ZoneId = ZoneId.systemDefault(),
): List<FfiTimelineItem> {
    fun day(millis: ULong): LocalDate =
        Instant.ofEpochMilli(millis.toLong()).atZone(zone).toLocalDate()

    val divided = ArrayList<FfiTimelineItem>(items.size + 1)
    // The divider no message has followed yet, by where it is in the list.
    var open = -1
    var lastDay: LocalDate? = null

    for (item in items) {
        when (item) {
            is FfiTimelineItem.DateDivider -> {
                if (open >= 0) divided.removeAt(open)
                open = divided.size
                divided += item
            }
            is FfiTimelineItem.Event -> {
                val today = day(item.timestamp)
                val divider = divided.getOrNull(open) as? FfiTimelineItem.DateDivider
                when {
                    today == lastDay -> if (divider != null) divided.removeAt(open)
                    divider == null -> divided += FfiTimelineItem.DateDivider(item.timestamp)
                    day(divider.timestamp) != today ->
                        divided[open] = FfiTimelineItem.DateDivider(item.timestamp)
                }
                open = -1
                lastDay = today
                divided += item
            }
            else -> divided += item
        }
    }
    if (open >= 0) divided.removeAt(open)

    return divided
}
