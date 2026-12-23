package io.github.bebhuvan.yawp.ui.components

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin

/*
 * The shape of yawp's squiggle: a pen near the right edge writes loops, and what it wrote slides
 * away to the left (DECISIONS.md D55). Louder speech makes bigger loops; quiet leaves a ripple;
 * stopping lays the line flat. One loop on its own, the knot, is the app's mark.
 *
 * Only arithmetic lives here; VoiceLine.kt draws it. The computer has the same rules in
 * linux/src/ui/squiggle.rs, with the same tests: change both together.
 */

private const val TAU = 2.0 * PI

/** Loops written each second. */
private const val LOOPS = 1.55

/** Loudness readings kept each second. */
private const val READINGS = 22.0

/** Enough readings for the widest screen. */
private const val KEPT = 900

/** How far each loop leans forward, as a share of its height. */
private const val LEAN = 0.24

/** How far a loop reaches back and forth, as a share of the gap between loops. */
private const val REACH = 0.36

/** Points drawn for each loop. */
private const val DETAIL = 48.0

/** Silence for this long, in seconds, and yawp says it is still here. */
internal const val PATIENCE = 4.0

/** Below this the voice counts as silent. */
private const val SILENT = 0.16

internal fun ease(t: Double): Double {
    val x = t.coerceIn(0.0, 1.0)
    return x * x * (3.0 - 2.0 * x)
}

/** Room noise is nothing, and quiet speech still loops. */
private fun lift(loudness: Double): Double =
    (max(0.0, loudness.coerceIn(0.0, 1.0) - 0.05) / 0.95).pow(0.6)

/** What has been heard, as one steady reading after another. */
internal class Voice {
    private val readings = DoubleArray(KEPT)

    /** Seconds listened. */
    var clock = 0.0
        private set

    /** How many readings have been taken, including those since written over. */
    private var taken = 0L

    /** The newest reading, 0 to 1. */
    val now: Double get() = reading(0)

    /** Listens for [seconds] more, during which [loudness] (0 to 1) was heard. */
    fun listen(seconds: Double, loudness: Double) {
        clock += seconds
        while (taken < clock * READINGS) {
            val before = now
            val heard = lift(loudness)
            // Quick to rise and slow to fall, so a loop is never cut short between two syllables.
            val follow = if (heard > before) 0.24 else 0.12
            readings[(taken % KEPT).toInt()] = before + (heard - before) * follow
            taken++
        }
    }

    /** How loud it was at [moment], in seconds since listening began; before that, silent. */
    fun at(moment: Double): Double {
        val back = max(0.0, taken - 1 - moment * READINGS)
        val whole = floor(back)
        val near = reading(whole.toLong())
        return near + (reading(whole.toLong() + 1) - near) * (back - whole)
    }

    private fun reading(back: Long): Double {
        val index = taken - 1 - back
        return if (index < 0 || back >= KEPT) 0.0 else readings[(index % KEPT).toInt()]
    }
}

/** Where the line is drawn, in pixels, and how. */
internal data class Page(
    val width: Double,
    val height: Double,
    /** Thickness of the pen. */
    val nib: Double,
    /** The line runs off the left edge; otherwise it starts within the page. */
    val bleeds: Boolean,
) {
    /** Distance between two loops. */
    val gap get() = height * 0.4

    /** Width of the lone loop. */
    val knotWidth get() = height * 0.78
    val start get() = if (bleeds) -gap else nib

    /** Where the pen is, with room to its right for the widest loop. */
    val pen: Double
        get() {
            val furthest = width - nib - height * 0.28
            return if (bleeds) min(furthest, width * 0.9) else furthest
        }
}

/** The lone loop: where its middle is, and how much of it is there (0 to 1). */
internal data class Knot(val middle: Double, val amount: Double)

/** A run of points as x, y, x, y, kept between frames so drawing allocates nothing. */
internal class Points {
    var xy = FloatArray(1024)
        private set
    var count = 0
        private set

    fun clear() {
        count = 0
    }

    fun add(x: Double, y: Double) {
        if (count * 2 + 2 > xy.size) xy = xy.copyOf(xy.size * 2)
        xy[count * 2] = x.toFloat()
        xy[count * 2 + 1] = y.toFloat()
        count++
    }

    fun x(index: Int): Double = xy[index * 2].toDouble()
    fun y(index: Int): Double = xy[index * 2 + 1].toDouble()
}

/**
 * The centre of the line from left to right, into [out]. [heard] is how much of the written voice
 * shows: 1 while listening, 0 once the line has gone flat.
 */
internal fun centre(page: Page, voice: Voice, heard: Double, knot: Knot, out: Points) {
    out.clear()
    val start = page.start
    val pen = page.pen
    val gap = page.gap
    val room = page.height * 0.8 - page.nib
    // The line sits low while it writes, and in the middle once it is flat.
    val base = page.height * (0.64 + 0.16 * heard)
    val step = gap / DETAIL
    var x = start
    while (x < pen + step) {
        val along = min(x, pen)
        var across = 0.0
        var up = 0.0
        if (heard > 0.0) {
            val turns = voice.clock * LOOPS - (pen - along) / gap
            // One loudness and one height for a whole loop, or it would come out blotted. They
            // change only between loops, where the line touches its base.
            val loop = floor(turns)
            // A whisper of movement even in silence, so it never looks frozen.
            val loud = max(voice.at((loop + 0.55) / LOOPS), if (turns > 0.0) 0.05 else 0.0)
            val looped = ease((loud - 0.2) / 0.1)
            // No two loops are the same height, as in handwriting.
            val tall = 0.74 + 0.2 * sin(loop * 2.1) + 0.12 * sin(loop * 3.7 + 1.0)
            val ripple = 0.16 * min(1.0, loud * 4.0)
            val half = min(page.height * 0.35 * tall * (ripple + 0.97 * looped * loud), room / 2.0)
            // A line that starts within the page starts flat.
            val grown = if (page.bleeds) heard else heard * ease((along - start) / gap)
            val turn = turns * TAU
            up += half * (1.0 - cos(turn)) * grown
            across += gap * REACH * looped * sin(turn) * grown
        }
        val fromKnot = (along - knot.middle) / page.knotWidth + 0.5
        if (knot.amount > 0.0 && fromKnot >= 0.0 && fromKnot < 1.0) {
            val turn = fromKnot * TAU
            up += page.height * 0.23 * (1.0 - cos(turn)) * knot.amount
            across += page.knotWidth * REACH * sin(turn) * knot.amount
        }
        out.add(along + across + up * LEAN, base - up)
        x += step
    }
}

/**
 * The two edges of the inked line along [centre]: a little heavier going down and lighter going
 * up, as a pen writes.
 */
internal fun edges(centre: Points, nib: Double, above: Points, below: Points) {
    above.clear()
    below.clear()
    val last = centre.count - 1
    var weight = Double.NaN
    for (index in 0..last) {
        val before = max(index - 1, 0)
        val after = min(index + 1, last)
        val dx = centre.x(after) - centre.x(before)
        val dy = centre.y(after) - centre.y(before)
        val length = max(hypot(dx, dy), 1e-9)
        val wanted = nib * (0.85 + 0.25 * dy / length)
        weight = if (weight.isNaN()) wanted else weight + (wanted - weight) * 0.2
        val across = dy / length * weight / 2.0
        val down = dx / length * weight / 2.0
        above.add(centre.x(index) - across, centre.y(index) + down)
        below.add(centre.x(index) + across, centre.y(index) - down)
    }
}

/** The moving line: what mode it is in and how far it has got. Knows nothing about drawing. */
internal class Squiggle {
    var mode = VoiceMode.RESTING
        private set

    /** The voice being drawn: a new recording starts on a clean line. */
    var voice = Voice()
        private set

    /** 1 while the written voice shows, easing to 0 as it goes flat. */
    var heard = 0.0
        private set

    /** How much of the lone loop is there. */
    private var knotAmount = 1.0
    private var since = 0.0
    private var silence = 0.0

    /** Nothing left to move: the picture stays as it is until the mode changes. */
    var still = false
        private set

    /** The speaker has said nothing for a while. */
    val quiet get() = mode == VoiceMode.LISTENING && silence >= PATIENCE

    fun setMode(next: VoiceMode) {
        if (mode == next) return
        if (next == VoiceMode.LISTENING) {
            voice = Voice()
            silence = 0.0
        }
        mode = next
        since = 0.0
        still = false
    }

    /** Moves on by [passed] seconds, hearing [loudness]. With [animated] off nothing glides. */
    fun advance(passed: Double, loudness: Double, animated: Boolean) {
        if (still) return
        since += passed
        if (mode == VoiceMode.LISTENING) {
            voice.listen(passed, loudness)
            silence = if (voice.now < SILENT) silence + passed else 0.0
        }
        val wantHeard = if (mode == VoiceMode.LISTENING && animated) 1.0 else 0.0
        val wantKnot = when (mode) {
            VoiceMode.RESTING, VoiceMode.WRITING, VoiceMode.DONE -> 1.0
            VoiceMode.LISTENING -> if (animated) 0.0 else 1.0
            VoiceMode.OFF -> 0.0
        }
        val follow = if (animated) 1.0 - exp(-passed * 9.0) else 1.0
        heard += (wantHeard - heard) * follow
        knotAmount += (wantKnot - knotAmount) * follow
        val settled = abs(wantHeard - heard) < 0.002 && abs(wantKnot - knotAmount) < 0.002
        if (settled) {
            heard = wantHeard
            knotAmount = wantKnot
        }
        val ongoing = mode == VoiceMode.LISTENING || (mode == VoiceMode.WRITING && animated)
        still = settled && !ongoing
    }

    /** Where the lone loop is, and how much of it. While writing it runs along the line. */
    fun knot(page: Page, animated: Boolean): Knot {
        val half = page.knotWidth / 2.0
        if (mode != VoiceMode.WRITING || !animated) {
            return Knot(if (page.bleeds) page.width / 2.0 else (page.start + page.pen) / 2.0, knotAmount)
        }
        val length = max(1.0, page.pen - page.start - half * 2.0)
        val speed = max(page.height * 2.6, length / 2.4)
        val along = (since * speed) % length
        return Knot(
            middle = page.start + half + along,
            amount = knotAmount * ease(along / half) * ease((length - along) / half),
        )
    }
}
