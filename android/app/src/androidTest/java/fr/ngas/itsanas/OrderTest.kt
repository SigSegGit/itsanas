package fr.ngas.itsanas

import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The order a folder is listed in: by name, date, size or kind, either way, and kept. */
@RunWith(AndroidJUnit4::class)
class OrderTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() {
        E2e.begin(compose)
        Order().keep(E2e.context)
    }

    @After fun after() {
        runCatching { Intents.release() }
        Order().keep(E2e.context)
        E2e.end()
    }

    private fun file(path: String, size: Long, at: Long) = Known(path, size, at, here = true)

    @Test
    fun a_folder_is_put_in_the_order_asked_and_turned_round_when_asked_again() {
        val level = Level(
            "in",
            listOf(KnownFolder("small", "in/small", 1, 1, 0), KnownFolder("Big", "in/Big", 1, 9, 0)),
            listOf(file("in/b.txt", 5, 30), file("in/A.zip", 9, 10), file("in/c.jpg", 1, 20)),
        )
        fun names(order: Order) = order.of(level).files.map { it.name }
        assertEquals(listOf("A.zip", "b.txt", "c.jpg"), names(Order()))
        assertEquals("the newest first", listOf("b.txt", "c.jpg", "A.zip"), names(Order(SortBy.DATE)))
        assertEquals("the largest first", listOf("A.zip", "b.txt", "c.jpg"), names(Order(SortBy.SIZE)))
        assertEquals("by kind", listOf("c.jpg", "b.txt", "A.zip"), names(Order(SortBy.KIND)))
        assertEquals("the oldest first", listOf("A.zip", "c.jpg", "b.txt"), names(Order(SortBy.DATE).choose(SortBy.DATE)))
        assertEquals(listOf("Big", "small"), Order(SortBy.SIZE).of(level).folders.map { it.name })
        assertEquals(listOf("small", "Big"), Order().choose(SortBy.NAME).of(level).folders.map { it.name })
    }

    @Test
    fun the_order_chosen_on_the_screen_is_the_one_listed_and_kept() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.addFile(compose, "a-first.txt")
        Intents.release()
        Flows.addFile(compose, "b-second.txt")
        compose.waitUntil(90_000) { compose.onAllNodesWithTag("file-row").fetchSemanticsNodes().size == 2 }
        fun top(name: String) = compose.onNodeWithText(name).fetchSemanticsNode().positionInRoot.y
        E2e.waitFor("the files are not listed by name") { top("a-first.txt") < top("b-second.txt") }

        Flows.waitQuiet(compose)
        Flows.click(compose, "files-sort")
        Flows.waitTag(compose, "sort-name", "the orders were never offered", 10)
        Flows.click(compose, "sort-name")
        E2e.waitFor("the same order chosen again did not turn the list round") {
            top("a-first.txt") > top("b-second.txt")
        }
        assertEquals("the order chosen is forgotten", Order(SortBy.NAME, true), Order.kept(E2e.context))
    }
}
