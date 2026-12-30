package fr.ngas.itsanas

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** A file chosen goes into a new folder; the folder, deleted, takes it to the trash. */
@RunWith(AndroidJUnit4::class)
class MoveTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    // `Flows.addFile` stubs the document picker through Intents.
    @After fun after() {
        runCatching { Intents.release() }
        E2e.end()
    }

    @Test
    fun a_file_moves_into_a_new_folder_and_goes_with_it() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.addFile(compose, "ticket.txt")
        compose.onAllNodesWithTag("file-row")[0].performSemanticsAction(SemanticsActions.OnLongClick)
        Flows.waitTag(compose, "files-more-chosen", "one file chosen offers no menu", 10)
        Flows.click(compose, "files-more-chosen")
        Flows.waitTag(compose, "files-move-chosen", "the files chosen cannot be moved", 10)
        Flows.click(compose, "files-move-chosen")
        Flows.waitTag(compose, "move-new", "Move asked for no folder", 10)
        Flows.type(compose, "move-new", "Trip")
        Flows.click(compose, "move-confirm")
        E2e.waitFor("the file never went into the folder") { Native.list().contains("Trip/ticket.txt") }

        Flows.waitTag(compose, "folder-more", "the new folder is not listed, or has no menu")
        Flows.click(compose, "folder-more")
        Flows.waitTag(compose, "folder-delete", "a folder cannot be deleted", 10)
        Flows.click(compose, "folder-delete")
        Flows.waitTag(compose, "delete-confirm", "a folder is deleted without a question", 10)
        Flows.click(compose, "delete-confirm")
        Flows.waitNoTag(compose, "folder-more", "the folder deleted is still listed")
        E2e.waitFor("what was in the folder is not in the trash") { Native.trashList().contains("Trip/ticket.txt") }
    }
}
