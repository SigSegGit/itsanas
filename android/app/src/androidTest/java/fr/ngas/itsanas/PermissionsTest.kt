package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.provider.Settings
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.anyIntent
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/**
 * What the phone's system allows this app, refused then granted: in that
 * order, since taking a permission back ends the process the tests run in.
 */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class PermissionsTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /**
     * Every permission refused, as a person does who refuses them all: the page
     * says what stops and how to change it, nothing covers it, and the account
     * goes on as before.
     */
    @Test
    fun a_phone_that_refuses_every_permission_still_works_and_says_what_stops() {
        Flows.createAccount(compose, Flows.freshName())
        val before = round()
        val allowed = JSONObject(Permissions.json(E2e.context))
        assertEquals("the phone refuses this from the start", "denied", allowed.getString("place"))
        Flows.openSettings(compose)
        E2e.reveal("st-g-machine")
        E2e.waitFor("refused notifications are not said") { E2e.visible("#st-permission-notify") }
        E2e.waitFor("the phone does not say what its background needs") {
            E2e.visible("#st-upkeep-go") && E2e.textOf("#st-upkeep-next").startsWith("No folder of this phone")
        }
        E2e.reveal("st-g-places")
        E2e.waitFor("the page does not list this phone") { places().contains("no position") }
        assertFalse("a permission is said to be missing that nothing asks for yet", E2e.visible("#st-permission-place"))
        E2e.js("document.getElementById('st-places-choice').value = 'exact'")
        E2e.tapId("st-places-save")
        // The system's question, answered by Back: refused.
        E2e.waitFor("Android was not asked for the position") { asking() }
        E2e.shell("input keyevent KEYCODE_BACK")
        E2e.waitFor("the refusal is not said where it was asked") { E2e.visible("#st-permission-place") }
        assertFalse("a refusal covers the page with an error", Flows.has(compose, "complaint"))
        E2e.shotBoth("45-refused")

        Intents.init()
        try {
            intending(hasAction(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)).respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, null))
            E2e.tapId("st-permission-place-go")
            E2e.waitFor("the button opened no settings of the phone") {
                Intents.getIntents().any { it.action == Settings.ACTION_APPLICATION_DETAILS_SETTINGS }
            }
        } finally {
            Intents.release()
        }
        assertEquals("a round goes another way once the permissions are refused", before, round())
        assertTrue("the refusal closed the account", Account.open)
    }

    /**
     * Where the phone is, for the account's other machines: nothing is taken
     * with the choice off, and once chosen in Settings the page shows the
     * position the system gave, with a link a map application opens.
     */
    @Test
    fun the_phone_says_where_it_is_only_once_chosen_in_settings() {
        Flows.createAccount(compose, Flows.freshName())
        assertFalse("the phone is asked where it is with the choice off", Native.placeDue())
        assertEquals("a position was taken with the choice off", "false", Native.placeRead(45.764, 4.836, 20.0, now()))

        // Given here as the person would, so that no system question covers the page.
        for (permission in listOf("ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION", "ACCESS_BACKGROUND_LOCATION")) {
            E2e.shell("pm grant ${E2e.context.packageName} android.permission.$permission")
        }
        Flows.openSettings(compose)
        E2e.reveal("st-g-places")
        E2e.waitFor("the page does not list this phone") { places().contains("no position") }
        E2e.js("document.getElementById('st-places-choice').value = 'approximate'")
        E2e.tapId("st-places-save")
        E2e.waitFor("the choice was not kept") { E2e.visible("#st-places-hand") }
        E2e.typeInto("st-places-lat", "45.764")
        E2e.typeInto("st-places-lon", "4.836")
        E2e.tapId("st-places-write")
        // Rounded before it is kept: the exact point is nowhere.
        E2e.waitFor("the page does not show the position: ${places()}") {
            E2e.js("(document.querySelector('#st-places a') || {}).title").orEmpty().contains("45.80000, 4.80000")
        }
        assertTrue(
            "no map application is offered the point",
            E2e.js("document.querySelector('#st-places a').href").orEmpty().contains("geo:45.8"),
        )
        assertTrue("ten kilometres off, and the way there does not say it: ${places()}", places().contains("to within 10 km"))
        assertTrue("no route is offered", E2e.visible("#st-places-route"))
        E2e.js("document.getElementById('st-places-card').scrollIntoView()")
        E2e.shotBoth("44-places")
        Intents.init()
        try {
            intending(anyIntent()).respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, null))
            E2e.touch("#st-places a")
            E2e.waitFor("nothing was asked for the way there") { Intents.getIntents().any { opens(it) != null } }
            val opened = Intents.getIntents().firstNotNullOf { opens(it) }
            assertTrue("the way goes elsewhere: $opened", opened.contains("45.800000,4.800000"))
        } finally {
            Intents.release()
        }
        assertFalse("a position written by hand is asked of the system again", Native.placeDue())
    }

    /** The way there an intent opens: in an application chosen from a list, or on the web. */
    private fun opens(intent: Intent): String? {
        @Suppress("DEPRECATION")
        val chosen = if (intent.action == Intent.ACTION_CHOOSER) intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) else intent
        return chosen?.dataString?.takeIf { it.startsWith("geo:") || it.contains("/maps/dir/") }
    }

    /** What a round says: this account has one machine, so it names that, each time. */
    private fun round() = runCatching { Native.sync(false, 0, sendSeconds = 0) }.fold({ it }, { it.message })

    /** The system's permission dialog has the window. */
    private fun asking() = E2e.shell("dumpsys window displays").lineSequence()
        .any { it.contains("mCurrentFocus") && it.contains("GrantPermissions") }

    private fun now() = System.currentTimeMillis() / 1000

    private fun places() = E2e.js("document.getElementById('st-places').textContent").orEmpty()
}
