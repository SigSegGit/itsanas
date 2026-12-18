package fr.ngas.itsanas

import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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
}
