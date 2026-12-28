package fr.ngas.itsanas

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch

/**
 * The phone's pacing decisions, as pure functions: when the background
 * worker's round is due, how long a pass hosts and whether another follows,
 * what counts as silence, and when the system may be asked for a position.
 */
@RunWith(AndroidJUnit4::class)
class PaceTest {
    private val hour = 60 * 60 * 1000L

    /**
     * A screen left while its work goes on in the core: the work ends, the screen's
     * coroutine with it, and nothing is said over the next screen. A failure is.
     */
    @Test
    fun red_team_a_screen_left_during_a_delete_says_no_failure() = runBlocking {
        val said = mutableListOf<String>()
        val begun = CompletableDeferred<Unit>()
        val held = CountDownLatch(1)
        val screen = launch(Dispatchers.Default) {
            orSay({ said += it }, "could not delete it") {
                withContext(Dispatchers.IO) { begun.complete(Unit); held.await() }
            }
        }
        begun.await()
        screen.cancel()
        held.countDown()
        screen.join()
        assertEquals("a delete that worked is said to have failed", emptyList<String>(), said)
        orSay({ said += it }, "could not delete it") { error("no account is open") }
        assertEquals(listOf("no account is open"), said)
    }

    /** A last round in the future (the clock set back) is due, not days away. */
    @Test
    fun a_round_stamped_in_the_future_is_due_now() {
        val now = 1_800_000_000_000L
        assertTrue("a clock set back held the rounds", Vault.roundDueAt(now, now + 48 * hour, 15 * 60L))
        assertFalse(Vault.roundDueAt(now, now - 5 * 60_000L, 15 * 60L))
        assertTrue(Vault.roundDueAt(now, now - 15 * 60_000L, 15 * 60L))
        assertTrue(Vault.roundDueAt(now, now, null))
    }

    /** On battery a phone hosts a little every two hours; on the charger, all it can. */
    @Test
    fun a_pass_hosts_long_only_on_the_charger() {
        val left = 9 * 60_000L
        val every = 2 * hour
        assertEquals(left, Passes.window(charging = true, metered = false, sinceLastMs = 0, everyMs = every, longestMs = left))
        assertEquals(
            "a phone on battery is kept awake at every pass",
            0L,
            Passes.window(charging = false, metered = false, sinceLastMs = hour, everyMs = every, longestMs = left),
        )
        assertEquals(
            Passes.BATTERY_WINDOW_MS,
            Passes.window(charging = false, metered = false, sinceLastMs = every, everyMs = every, longestMs = left),
        )
        assertEquals(0L, Passes.window(charging = true, metered = false, sinceLastMs = null, everyMs = every, longestMs = 0))
    }

    /** What is cut short goes on at once, and not for ever on battery. */
    @Test
    fun a_pass_follows_another_only_for_what_is_left() {
        assertTrue(Passes.follows(cut = true, hosted = false, charging = false, metered = false, streak = 0))
        assertFalse(
            "a file never read keeps a phone on battery awake for ever",
            Passes.follows(cut = true, hosted = false, charging = false, metered = false, streak = Passes.STREAK),
        )
        assertFalse(Passes.follows(cut = false, hosted = true, charging = false, metered = false, streak = 0))
        assertTrue(Passes.follows(cut = false, hosted = true, charging = true, metered = false, streak = 99))
    }

    /** A backlog goes on at once; a round that sent nothing waits, or a machine that is off keeps the app dialling. */
    @Test
    fun a_round_follows_at_once_only_while_files_leave() {
        assertTrue(Front.cut("""{"cut":true,"sent":5000}"""))
        assertFalse("a machine that answers nobody is dialled without a pause", Front.cut("""{"cut":true,"sent":0}"""))
        assertFalse(Front.cut("""{"cut":false,"sent":5000}"""))
        assertFalse(Front.cut(null))
    }

    /** Four days are not "96 h", nor two minutes "0 h"; no recent pace, no time. */
    @Test
    fun what_is_left_to_send_is_said_in_units_a_person_reads() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val size = humanSize(3L shl 30)
        fun said(seconds: Long?) = leftLine(context, 3L shl 30, seconds)
        assertEquals(context.getString(R.string.left_to_send, size), said(null))
        assertEquals(context.getString(R.string.left_to_send_minutes, size, 2L), said(61))
        assertEquals(context.getString(R.string.left_to_send_hours, size, 3L), said(3 * 3600L + 60))
        assertEquals(context.getString(R.string.left_to_send_days, size, 4L), said(4 * 86_400L))
    }

    /** "Up to date" was said with files on this phone alone and no machine that answered (seen on a phone, 2026-12-27). */
    @Test
    fun a_round_that_met_no_machine_is_not_said_up_to_date() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val plan = Plan("everything", null, "open, on an unmetered connection", 0, 0)
        fun said(answer: String) = roundLine(context, org.json.JSONObject(answer), plan)
        assertEquals(context.getString(R.string.round_met_none), said("""{"reached":0}"""))
        assertEquals(context.getString(R.string.why_unmetered), said("""{"reached":1}"""))
    }

    /** A phone switched off for a week was held back by nobody. */
    @Test
    fun silence_counts_only_the_time_the_phone_was_on() {
        assertEquals(null, Passes.silence(40 * hour, 3, null, 0))
        assertEquals(31 * hour, Passes.silence(40 * hour, 3, 9 * hour, 3))
        assertEquals("a phone just started says it was held back", 60_000L, Passes.silence(60_000L, 4, 9 * hour, 3))
        assertTrue("the alarm asks for nothing though no pass ever ran", Background.late(null))
        assertFalse(Background.late(10 * 60_000L))
        assertTrue(Background.late(hour))
    }

    /** An ask nobody answers skips the half hour once, not on every pass. */
    @Test
    fun an_unanswered_ask_asks_the_system_once_per_half_hour() {
        val never = Long.MIN_VALUE
        val start = 10 * hour
        assertTrue(Whereabouts.mayAsk(start, never, never, pressed = false))
        assertFalse(Whereabouts.mayAsk(start + 60_000L, start, never, pressed = false))
        assertTrue("an ask did not skip the half hour", Whereabouts.mayAsk(start + 60_000L, start, never, pressed = true))
        assertFalse(
            "an unanswered ask asked the system again a minute later",
            Whereabouts.mayAsk(start + 120_000L, start + 60_000L, start + 60_000L, pressed = true),
        )
        val later = start + 60_000L + Whereabouts.BETWEEN_MS
        assertTrue(Whereabouts.mayAsk(later, start + 60_000L, start + 60_000L, pressed = true))
    }

    @Test
    fun a_folder_read_again_never_takes_the_person_back_to_the_one_they_left() {
        fun folder(at: String, vararg inside: String) = Level(at, inside.map { KnownFolder(it, "$at/$it", 1, 1, 0) }, emptyList())
        val (before, after) = folder("Phone/Camera", "trip") to folder("Phone/Camera", "trip", "walk")
        assertEquals("a folder still on screen does not show what came in", after, before.readAgain("Phone/Camera", after))
        val left = folder("Phone", "Camera")
        assertEquals("the person went up, and was taken back down", left, left.readAgain("Phone/Camera", after))
    }
}
