package fr.ngas.itsanas

import androidx.activity.compose.setContent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** A file whose row is drawn again under the finger, as a sync does, is still chosen or opened. */
@RunWith(AndroidJUnit4::class)
class RowPressTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    @Test
    fun a_file_that_changes_under_the_finger_is_chosen_and_opened_all_the_same() {
        var file by mutableStateOf(Known("plan.txt", 3, 1_700_000_000, true))
        val done = mutableListOf<String>()
        E2e.scenario!!.onActivity {
            it.setContent {
                FileRow(
                    file, chosen = false, selecting = false,
                    onChoose = { done += "chosen" }, onOpen = { done += "opened ${file.size}" },
                    onShare = {}, onSave = {}, onDetails = {}, onFree = {}, onRename = {}, onPrivate = {}, onDelete = {},
                )
            }
        }
        val row = compose.onNodeWithTag("file-row")

        row.performTouchInput { down(percentOffset(0.1f, 0.5f)) }
        compose.runOnIdle { file = file.copy(size = 4) }
        compose.waitForIdle()
        row.performTouchInput { advanceEventTime(1500); move() }
        Thread.sleep(1500)
        row.performTouchInput { up() }
        compose.runOnIdle { assertEquals("held", listOf("chosen"), done.toList()) }

        done.clear()
        row.performTouchInput { down(percentOffset(0.1f, 0.5f)) }
        compose.runOnIdle { file = file.copy(size = 5) }
        compose.waitForIdle()
        row.performTouchInput { up() }
        compose.runOnIdle { assertEquals("tapped", listOf("opened 5"), done.toList()) }
    }
}
