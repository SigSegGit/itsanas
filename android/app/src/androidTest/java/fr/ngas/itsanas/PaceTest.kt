package fr.ngas.itsanas

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The phone's pacing decisions, as pure functions: when the background
 * worker's round is due, and when the system may be asked for a position.
 */
@RunWith(AndroidJUnit4::class)
class PaceTest {
    private val hour = 60 * 60 * 1000L

    /** A last round in the future (the clock set back) is due, not days away. */
    @Test
    fun a_round_stamped_in_the_future_is_due_now() {
        val now = 1_800_000_000_000L
        assertTrue("a clock set back held the rounds", Vault.roundDueAt(now, now + 48 * hour, 15 * 60L))
        assertFalse(Vault.roundDueAt(now, now - 5 * 60_000L, 15 * 60L))
        assertTrue(Vault.roundDueAt(now, now - 15 * 60_000L, 15 * 60L))
        assertTrue(Vault.roundDueAt(now, now, null))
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
}
