package fr.ngas.itsanas

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** A file kept always on the phone says so and is no longer offered to be freed; the last files changed are one tap away. */
@RunWith(AndroidJUnit4::class)
class AlwaysTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    // `Flows.addFile` stubs the document picker through Intents.
    @After fun after() {
        runCatching { Intents.release() }
        E2e.end()
    }

    @Test
    fun a_file_always_on_the_phone_says_so_and_is_among_the_recent_ones() {
        Flows.createAccount(compose, Flows.freshName())
        val name = Flows.addFile(compose)
        // A small phone: the camera opened for a finger on the menu of a file.
        val photo = compose.onNodeWithTag("files-photo").fetchSemanticsNode().boundsInRoot
        val menu = compose.onAllNodesWithTag("file-more")[0].fetchSemanticsNode().boundsInRoot
        assertTrue("the photo button lies over the menus of the files", photo.right <= menu.left)
        change()
        E2e.waitFor("a file kept always here does not say so") {
            compose.onAllNodesWithText(Flows.string(R.string.always_here), substring = true)
                .fetchSemanticsNodes().isNotEmpty()
        }
        Flows.menu(compose, "file-more", "file-details", "the menu of a file does not offer its details")
        assertTrue("a file kept always here is still offered to be freed", !Flows.has(compose, "file-free"))
        Flows.click(compose, "file-details")
        Flows.waitTag(compose, "file-details-body", "the details of a file never opened", 10)
        Flows.click(compose, "file-details-close")
        Flows.waitNoTag(compose, "file-details-body", "the details of a file never closed")

        Flows.click(compose, "files-recent")
        Flows.waitTag(compose, "recent-at", "the recent files never opened")
        E2e.waitFor("a file just added is not among the recent ones") {
            compose.onAllNodesWithText(name).fetchSemanticsNodes().isNotEmpty()
        }
        Flows.click(compose, "recent-close")
        Flows.waitNoTag(compose, "recent-at", "the recent files never closed")

        change()
        Flows.menu(compose, "file-more", "file-free", "a file no longer always here cannot be freed")
    }

    /** The other way from what it is, from the menu of the file chosen. */
    private fun change() {
        compose.onAllNodesWithTag("file-row")[0].performSemanticsAction(SemanticsActions.OnLongClick)
        Flows.waitTag(compose, "files-more-chosen", "one file chosen offers no menu", 10)
        Flows.menu(compose, "files-more-chosen", "files-always-chosen", "the menu cannot keep a file always here")
        Flows.click(compose, "files-always-chosen")
        Flows.waitNoTag(compose, "files-more-chosen", "the file stayed chosen")
    }
}
