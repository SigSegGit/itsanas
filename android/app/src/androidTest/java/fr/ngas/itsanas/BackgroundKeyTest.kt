package fr.ngas.itsanas

import androidx.activity.compose.setContent
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Whether the phone keeps its passphrase for the work it does locked: on by
 * default, the copy sealed by the keystore; off, nothing is kept, and the page
 * hears the choice.
 */
@RunWith(AndroidJUnit4::class)
class BackgroundKeyTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /**
     * Audit, 2026-12-23: a fingerprint whose key the phone lost closed the app
     * at each opening. Sabotage: catch `KeyPermanentlyInvalidatedException` alone.
     */
    @Test
    fun red_team_a_fingerprint_whose_key_is_gone_leads_to_the_passphrase() {
        val kept = E2e.context.getSharedPreferences("itsanas.biometric", android.content.Context.MODE_PRIVATE)
        for (iv in listOf("AAAAAAAAAAAAAAAA", "not base64 !")) {
            kept.edit().putString("ciphertext", "c2VhbGVk").putString("iv", iv).putBoolean("asked", true).commit()
            assertNull(Biometric.opening(E2e.context, last = false))
            assertTrue("a Keystore that found no key once cost the fingerprint", Biometric.enabled(E2e.context))
            assertNull("a key that is not there opened something", Biometric.opening(E2e.context))
            assertFalse("every opening asks for a finger that opens nothing", Biometric.enabled(E2e.context))
            assertFalse("it is never offered again", kept.contains("asked"))
        }
    }

    /**
     * A Keystore that does not answer was taken for a key that is gone. Sabotage: take any refusal
     * for a lost key.
     */
    @Test
    fun a_keystore_that_does_not_answer_is_not_a_key_that_is_gone() {
        assertFalse("busy after an update, it costs the fingerprint", Biometric.isGone(java.security.ProviderException("busy")))
        assertFalse(Biometric.isGone(java.security.KeyStoreException("busy")))
        assertTrue(Biometric.isGone(android.security.keystore.KeyPermanentlyInvalidatedException()))
        // What a Keystore that is busy says too, on Android 12 and later.
        assertFalse(Biometric.isGone(java.security.UnrecoverableKeyException("busy")))
    }

    /** Sabotage: ask again whatever ended the question; or never. */
    @Test
    fun the_question_the_system_takes_away_is_asked_again_and_a_refusal_is_not() {
        val prompt = androidx.biometric.BiometricPrompt.ERROR_CANCELED
        assertTrue("taken away after an update, it asks for the passphrase", Biometric.isBySystem(prompt))
        for (persons in listOf(
            null,
            androidx.biometric.BiometricPrompt.ERROR_NEGATIVE_BUTTON,
            androidx.biometric.BiometricPrompt.ERROR_USER_CANCELED,
            androidx.biometric.BiometricPrompt.ERROR_LOCKOUT,
        )) assertFalse("a person who refused is asked again: $persons", Biometric.isBySystem(persons))
    }

    /**
     * A finger added by somebody who knows the phone's code costs the application's key: the
     * account must then ask for its passphrase, and show itself nowhere else.
     * Sabotage: read whether the picker shows it from the fingerprint, each time.
     */
    @Test
    fun red_team_a_fingerprint_lost_opens_nothing_and_shows_the_account_to_no_application() {
        val context = E2e.context
        Outside.forget(context)
        val kept = context.getSharedPreferences("itsanas.biometric", android.content.Context.MODE_PRIVATE)
        kept.edit().putString("ciphertext", "AA==").putString("iv", "AAAAAAAAAAAAAAAA").commit()
        assertFalse("shown to all while a fingerprint guards it", Outside.allowed(context))
        assertNull(Biometric.opening(context))
        assertFalse(Biometric.enabled(context))
        assertFalse("the fingerprint lost showed the account", Outside.allowed(context))
        assertTrue("the copy kept for the background opened it", Biometric.wantsPassphrase(context))
        Biometric.typed(context)
        assertFalse(Biometric.wantsPassphrase(context))
        Outside.forget(context)
        assertTrue(Outside.allowed(context))
        Outside.guard(context)
        assertFalse("a fingerprint turned on leaves it shown", Outside.allowed(context))
        Outside.allow(context, true)
        Outside.guard(context)
        assertTrue("the person chose", Outside.allowed(context))
    }

    /** The check put off once is asked again from the passphrase's screen. Sabotage: do not offer it there. */
    @Test
    fun the_passphrase_screen_leads_back_to_the_fingerprint_while_there_is_one() {
        var again = false
        E2e.scenario!!.onActivity { it.setContent { Unlock({}, { again = true }) {} } }
        Flows.waitTag(compose, "unlock-finger", "the fingerprint is not offered again", 10)
        Flows.click(compose, "unlock-finger")
        assertTrue("the fingerprint is offered and not asked", again)
    }

    /** Sabotage: `keepsForBackground` false by default, or `keep` that keeps whatever is said. */
    @Test
    fun red_team_the_background_keeps_the_passphrase_only_while_the_person_lets_it() {
        Flows.createAccount(compose, Flows.freshName())
        assertEquals("a new account leaves the background nothing to open with", Flows.PASSPHRASE, Vault.rememberedPassphrase(E2e.context))
        assertEquals("the page is told another choice", "on", Host.value("background-key"))

        Host.event("background-key", "off")
        assertNull("the copy outlived the person turning it off", Vault.rememberedPassphrase(E2e.context))
        assertEquals("the page is told another choice", "off", Host.value("background-key"))
        runBlocking { Account.close(E2e.context); Account.unlock(E2e.context, Flows.PASSPHRASE) }
        assertNull("an unlock kept what the person said not to keep", Vault.rememberedPassphrase(E2e.context))

        Host.event("background-key", "on")
        runBlocking { Account.close(E2e.context); Account.unlock(E2e.context, Flows.PASSPHRASE) }
        assertEquals("the next unlock kept nothing for the background", Flows.PASSPHRASE, Vault.rememberedPassphrase(E2e.context))
    }

    /**
     * Red team, 2026-12-18: with nothing kept, the fingerprint could not be
     * turned on, unsaid; and after a change of passphrase the fingerprint's old
     * copy was taken for the good one. Sabotage: `keep` that forgets what was
     * typed; or `storePassphrase` that leaves the fingerprint on.
     */
    @Test
    fun red_team_nothing_kept_still_enrols_and_a_new_passphrase_ends_the_fingerprint() {
        Flows.createAccount(compose, Flows.freshName())
        Host.event("background-key", "off")
        runBlocking { Account.close(E2e.context); Account.unlock(E2e.context, Flows.PASSPHRASE) }
        assertEquals("nothing is left for a fingerprint to enrol", Flows.PASSPHRASE, Vault.typed)

        Host.event("background-key", "on")
        runBlocking { Account.close(E2e.context); Account.unlock(E2e.context, Flows.PASSPHRASE) }
        // As Biometric.enable leaves it, without a finger the emulator does not have.
        E2e.context.getSharedPreferences("itsanas.biometric", android.content.Context.MODE_PRIVATE)
            .edit().putString("ciphertext", "sealed").commit()
        assertTrue("the fingerprint did not take", Biometric.enabled(E2e.context))
        Host.storePassphrase(Flows.OTHER_PASSPHRASE)
        assertFalse("the fingerprint outlived a new passphrase, holding the old", Biometric.enabled(E2e.context))
        assertEquals("the background kept the old passphrase", Flows.OTHER_PASSPHRASE, Vault.rememberedPassphrase(E2e.context))

        // The same with nothing kept for the background: there was no copy to
        // compare, and the fingerprint kept the old one.
        Host.event("background-key", "off")
        E2e.context.getSharedPreferences("itsanas.biometric", android.content.Context.MODE_PRIVATE)
            .edit().putString("ciphertext", "sealed").commit()
        Host.storePassphrase(Flows.PASSPHRASE)
        assertFalse("with nothing kept, the fingerprint outlived a new passphrase", Biometric.enabled(E2e.context))
        assertNull("a new passphrase was kept against the person's choice", Vault.rememberedPassphrase(E2e.context))
    }
}
