package fr.ngas.itsanas

import android.content.Intent
import android.net.Uri
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * An invitation's link opened on the phone, from a message or by the camera on
 * a QR code: shown by the page, and nothing done before the person says yes.
 */
@RunWith(AndroidJUnit4::class)
class InvitationTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    private fun open(link: String) = E2e.context.startActivity(
        Intent(Intent.ACTION_VIEW, Uri.parse(link))
            .setPackage(E2e.context.packageName)
            .addCategory(Intent.CATEGORY_BROWSABLE)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )

    @Test
    fun a_link_opens_the_app_on_what_it_says_and_no_leaves_it() {
        E2e.waitFor("the first page is not there") { E2e.onSection("welcome") }
        open("itsanas://join#0123")
        E2e.waitFor("the link opened the app, which says nothing of it") {
            E2e.textOf("#invited-said").startsWith("Part of this invitation is missing")
        }
        assertEquals("a damaged invitation can be said yes to", false, E2e.visible("#invited-yes"))
        assertEquals("the page is left for another", true, E2e.onSection("welcome"))
    }

    /** Sabotage: `Invited.take` keeps whatever comes. */
    @Test
    fun red_team_a_link_that_is_no_invitation_is_not_kept() {
        for (link in listOf(
            "https://example.org/join#ABC",
            "itsanas://pay#ABC",
            "itsanas://join",
            "itsanas://join#" + "A".repeat(5000),
        )) {
            Invited.take(Uri.parse(link))
            assertNull("kept: ${link.take(40)}", Host.value("invitation"))
        }
        Invited.take(Uri.parse("itsanas://join#ABC"))
        assertEquals("itsanas://join#ABC", Host.value("invitation"))
        assertTrue("it is not shown", Invited.isNew)
        Host.event("invitation", "answered")
        assertNull("it is offered for ever", Host.value("invitation"))
    }
}
