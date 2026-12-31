package fr.ngas.itsanas

import android.view.inputmethod.EditorInfo
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The private folders: their page, and a hidden one opened by its password typed in the search. */
@RunWith(AndroidJUnit4::class)
class PrivateFoldersTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        runCatching { Intents.release() }
        E2e.end()
    }

    private fun folderShown(title: String) =
        E2e.pageHas("!document.getElementById('one').hidden && document.getElementById('one-title').textContent.indexOf('$title') >= 0")

    @Test
    fun the_page_is_asked_at_its_own_address() {
        val url = "http://127.0.0.1:4000/#t=key"
        assertNull("a section of Settings", PrivateFolders.page(url, "machines"))
        assertEquals("http://127.0.0.1:4000/private#t=key", PrivateFolders.page(url, "private"))
        assertEquals("http://127.0.0.1:4000/private#t=key&folder=0a", PrivateFolders.page(url, PrivateFolders.section("0a")))
        assertTrue(PrivateFolders.shownAt("http://127.0.0.1:4000/private"))
        assertFalse(PrivateFolders.shownAt("http://127.0.0.1:4000/"))
        val info = EditorInfo().apply { imeOptions = EditorInfo.IME_ACTION_SEARCH }
        info.unlearnt()
        assertEquals(EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING, info.imeOptions)
    }

    @Test
    fun a_file_goes_into_a_hidden_folder_that_its_password_typed_in_the_search_opens() {
        Flows.createAccount(compose, Flows.freshName())
        val name = Flows.addFile(compose)
        Flows.waitQuiet(compose)
        Flows.fileMenu(compose, "file-private")
        E2e.waitFor("the private folders never opened") { E2e.visible("#new") }

        E2e.tapId("new")
        E2e.waitFor("a new folder asks for no title") { E2e.visible("#making-name") }
        E2e.typeInto("making-name", "Papers")
        E2e.tapId("making-hidden")
        E2e.tapId("making-yes")
        // Asked twice: what is mistyped once is lost for ever.
        repeat(2) { time ->
            E2e.waitFor("the folder asked for no password") {
                (Host.current as? Ask.Passphrase)?.purpose == "private:${if (time == 0) "new" else "again"}:Papers"
            }
            Flows.type(compose, "ask-pass", SECRET)
            Flows.click(compose, "secret-continue")
        }
        E2e.waitFor("the new folder is not listed while it is open") { E2e.pageHas("document.querySelectorAll('#folders li').length === 1") }
        E2e.tap("#folders .name")
        E2e.waitFor("the file chosen is not offered to move in") { E2e.visible("#ask-yes") }
        E2e.tapId("ask-yes")
        E2e.waitFor("the file is not in the folder") { E2e.textOf("#files").contains(name) }
        E2e.tapId("shut")
        E2e.waitFor("closed, a hidden folder is still listed") { E2e.pageHas("document.querySelectorAll('#folders li').length === 0") }
        androidx.test.espresso.Espresso.pressBack()

        Flows.waitTag(compose, "files-new-folder", "Files did not come back")
        compose.waitUntil(60_000) { compose.onAllNodesWithTag("file-row").fetchSemanticsNodes().isEmpty() }
        Intents.release()
        Flows.addFile(compose, "other.txt")
        // A search for files: its password is words like others.
        Flows.type(compose, "files-search", SECRET)
        E2e.pause(3_000)
        assertFalse("a search for files opens it", Flows.has(compose, "hidden-folder"))
        Flows.click(compose, "search-clear")

        Flows.click(compose, "files-settings")
        E2e.waitFor("Settings says nothing of the search") { E2e.visible("input[name=search-for][value=private]") }
        E2e.tap("input[name=search-for][value=private]")
        E2e.waitFor("Private is not chosen") { E2e.visible("#st-search-keep-line") }
        androidx.test.espresso.Espresso.pressBack()
        Flows.waitTag(compose, "private-search", "the search still finds files")
        Flows.type(compose, "private-search", "not its word")
        E2e.pause(3_000)
        assertFalse("another word opens it", Flows.has(compose, "hidden-folder"))
        Flows.click(compose, "private-search-close")
        Flows.waitTag(compose, "files-search", "no way back to the search of files")
        Native.privateSearch(false).let { assertFalse(org.json.JSONObject(it).getBoolean("private")) }

        Flows.click(compose, "files-settings")
        E2e.waitFor("Settings says nothing of the search") { E2e.visible("input[name=search-for][value=private]") }
        E2e.tap("input[name=search-for][value=private]")
        E2e.waitFor("Private is not chosen") { E2e.visible("#st-search-keep-line") }
        androidx.test.espresso.Espresso.pressBack()
        Flows.waitTag(compose, "private-search", "the search still finds files")
        Flows.type(compose, "private-search", SECRET)
        Flows.waitTag(compose, "hidden-folder", "its password typed in the search shows no way in")
        Flows.click(compose, "hidden-folder")
        E2e.waitFor("the folder did not open") { folderShown("Papers") && E2e.textOf("#files").contains(name) }
    }

    private companion object {
        const val SECRET = "olive kite nine"
    }
}
