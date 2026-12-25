package io.github.bebhuvan.yawp.ui.theme

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.bebhuvan.yawp.data.PageEntry
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlin.math.roundToLong

object Formatters {
    /** Whether the phone is set to a 24-hour clock. What is on the screen follows it at once. */
    var twentyFourHour by mutableStateOf(true)

    private val clock24Fmt = DateTimeFormatter.ofPattern("HH:mm", Locale.getDefault())
    private val clock12Fmt = DateTimeFormatter.ofPattern("h:mm a", Locale.getDefault())
    private val fullTimeFmt = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm", Locale.getDefault())
    private val dayNameDateFmt = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.getDefault())
    private val dayNameFullDateFmt = DateTimeFormatter.ofPattern("EEEE d MMMM yyyy", Locale.getDefault())
    private val weekdayFmt = DateTimeFormatter.ofPattern("EEEE", Locale.getDefault())
    private val dayMonthFmt = DateTimeFormatter.ofPattern("d MMMM", Locale.getDefault())
    private val weekdayDayMonthFmt = DateTimeFormatter.ofPattern("EEEE, d MMMM", Locale.getDefault())
    private val fullDateFmt = DateTimeFormatter.ofPattern("d MMMM yyyy", Locale.getDefault())

    fun clock(epochSeconds: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        Instant.ofEpochSecond(epochSeconds).atZone(zone).format(if (twentyFourHour) clock24Fmt else clock12Fmt)

    /** For exported files, which read the same on every phone and on Linux. */
    fun fullTime(epochSeconds: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        Instant.ofEpochSecond(epochSeconds).atZone(zone).format(fullTimeFmt)

    fun unfinishedTime(epochSeconds: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        "${Instant.ofEpochSecond(epochSeconds).atZone(zone).format(dayMonthFmt)}, ${clock(epochSeconds, zone)}"

    fun dayKey(epochSeconds: Long, zone: ZoneId = ZoneId.systemDefault()): LocalDate =
        Instant.ofEpochSecond(epochSeconds).atZone(zone).toLocalDate()

    /**
     * Matches `day_heading` in `linux/src/ui/window.rs`:
     * ("Today", "Sunday 13 December"), ("Yesterday", ...), weekday within 6 days, or full date.
     */
    fun dayHeading(
        epochSeconds: Long,
        nowEpochSeconds: Long = System.currentTimeMillis() / 1000L,
        zone: ZoneId = ZoneId.systemDefault(),
    ): Pair<String, String> {
        val dt = Instant.ofEpochSecond(epochSeconds).atZone(zone)
        val today = Instant.ofEpochSecond(nowEpochSeconds).atZone(zone).toLocalDate()
        val date = dt.toLocalDate()
        val full = dt.format(dayNameDateFmt)
        return when {
            date == today -> "Today" to full
            date == today.minusDays(1) -> "Yesterday" to full
            ChronoUnit.DAYS.between(date, today) in 0..5 -> dt.format(weekdayFmt) to dt.format(dayMonthFmt)
            date.year == today.year -> dt.format(weekdayDayMonthFmt) to ""
            else -> dt.format(fullDateFmt) to ""
        }
    }

    /** What [page] is called in lists: a journal entry by its day in words, as on Linux. */
    fun pageName(page: PageEntry, today: LocalDate = LocalDate.now()): String {
        val day = page.journalDay ?: return page.title
        return day.format(if (day.year == today.year) dayNameDateFmt else dayNameFullDateFmt)
    }

    fun duration(seconds: Float): String {
        val total = seconds.coerceAtLeast(0f).roundToLong()
        return when {
            total < 60L -> "$total s"
            total < 3600L -> "${total / 60L} min ${total % 60L} s"
            else -> "${total / 3600L} h ${(total % 3600L) / 60L} min"
        }
    }

    fun size(bytes: Long): String {
        val megabytes = bytes.toDouble() / 1_000_000.0
        return if (megabytes >= 1000.0) {
            String.format(Locale.US, "%.1f GB", megabytes / 1000.0)
        } else {
            String.format(Locale.US, "%.0f MB", megabytes)
        }
    }

    fun plural(count: Int, noun: String): String =
        if (count == 1) "1 $noun" else "$count ${noun}s"
}
