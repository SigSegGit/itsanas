package fr.ngas.itsanas

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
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
        change()
        E2e.waitFor("a file kept always here does not say so") {
            compose.onAllNodesWithText(Flows.string(R.string.always_here), substring = true)
                .fetchSemanticsNodes().isNotEmpty()
        }
        Flows.waitNoTag(compose, "file-free", "a file kept always here is still offered to be freed")

        Flows.click(compose, "files-recent")
        Flows.waitTag(compose, "recent-at", "the recent files never opened")
        E2e.waitFor("a file just added is not among the recent ones") {
            compose.onAllNodesWithText(name).fetchSemanticsNodes().isNotEmpty()
        }
        Flows.click(compose, "recent-close")
        Flows.waitNoTag(compose, "recent-at", "the recent files never closed")

        change()
        Flows.waitTag(compose, "file-free", "a file no longer always here cannot be freed")
    }

    /** The other way from what it is, from the menu of the file chosen. */
    private fun change() {
        compose.onAllNodesWithTag("file-row")[0].performSemanticsAction(SemanticsActions.OnLongClick)
        Flows.waitTag(compose, "files-more-chosen", "one file chosen offers no menu", 10)
        Flows.click(compose, "files-more-chosen")
        Flows.waitTag(compose, "files-always-chosen", "the menu cannot keep a file always here", 10)
        Flows.click(compose, "files-always-chosen")
        Flows.waitNoTag(compose, "files-more-chosen", "the file stayed chosen")
    }
}
