package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.net.Uri
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.click
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Sharing, both ways, as any storage app on the phone: a file of the account
 * goes out through the system's share sheet (messaging, mail, Bluetooth), and
 * what another app shares comes into the account. Never a public link.
 */
@RunWith(AndroidJUnit4::class)
class ShareTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        runCatching { Intents.release() }
        E2e.end()
    }

    @Test
    fun a_file_goes_out_through_the_systems_share_sheet_with_its_content() {
        Flows.createAccount(compose, Flows.freshName())
        val name = Flows.addFile(compose, "to-send.txt")
        intending(hasAction(Intent.ACTION_CHOOSER)).respondWith(
            Instrumentation.ActivityResult(Activity.RESULT_OK, null),
        )
        Flows.fileMenu(compose, "file-share")
        compose.waitUntil(30_000) { Intents.getIntents().any { it.action == Intent.ACTION_CHOOSER } }
        val chooser = Intents.getIntents().last { it.action == Intent.ACTION_CHOOSER }

        @Suppress("DEPRECATION")
        val sent = chooser.getParcelableExtra(Intent.EXTRA_INTENT) as? Intent
        assertEquals(
            "Share opened something other than the system's send: the file cannot reach a message or a mail",
            Intent.ACTION_SEND,
            sent?.action,
        )

        @Suppress("DEPRECATION")
        val stream = sent?.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
        assertTrue(
            "the app receiving the file is not allowed to read it, so it arrives empty",
            (sent?.flags ?: 0) and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0,
        )
        val text = stream?.let { uri ->
            E2e.context.contentResolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
        }
        assertEquals("the file shared is not $name as the account holds it", "hello from the protocol", text)
    }

    @Test
    fun several_chosen_files_go_out_together_through_one_share_sheet() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.addFile(compose, "first.txt")
        Intents.release()
        Flows.addFile(compose, "second.txt")
        compose.waitUntil(90_000) { compose.onAllNodesWithTag("file-row").fetchSemanticsNodes().size == 2 }
        intending(hasAction(Intent.ACTION_CHOOSER)).respondWith(
            Instrumentation.ActivityResult(Activity.RESULT_OK, null),
        )
        // On the name, left of the row's buttons.
        val rows = compose.onAllNodesWithTag("file-row")
        rows[0].performTouchInput { longClick(percentOffset(0.1f, 0.5f)) }
        compose.waitUntil(10_000) { compose.onAllNodesWithTag("files-share-chosen").fetchSemanticsNodes().isNotEmpty() }
        // The narrowest phone (this emulator) shows every button whole: 40 drawn, in 48 to touch.
        compose.onNodeWithTag("files-delete-chosen").assertWidthIsAtLeast(40.dp)
        rows[1].performTouchInput { click(percentOffset(0.1f, 0.5f)) }
        compose.waitUntil(10_000) { Flows.rowsChosen(compose) == 2 }
        Flows.click(compose, "files-share-chosen")
        compose.waitUntil(30_000) { Intents.getIntents().any { it.action == Intent.ACTION_CHOOSER } }
        val chooser = Intents.getIntents().last { it.action == Intent.ACTION_CHOOSER }

        @Suppress("DEPRECATION")
        val sent = chooser.getParcelableExtra(Intent.EXTRA_INTENT) as? Intent
        assertEquals(
            "two chosen files did not leave together: the person shares them one by one",
            Intent.ACTION_SEND_MULTIPLE,
            sent?.action,
        )
        assertTrue(
            "the app receiving the files is not allowed to read them, so they arrive empty",
            (sent?.flags ?: 0) and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0,
        )
        assertEquals("the grant does not cover every file sent", 2, sent?.clipData?.itemCount)

        @Suppress("DEPRECATION")
        val streams = sent?.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        val texts = streams.map { uri ->
            E2e.context.contentResolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
        }
        assertEquals(
            "the files shared are not the two the person chose, as the account holds them",
            listOf("hello from the protocol", "hello from the protocol"),
            texts,
        )
    }

    @Test
    fun words_another_app_shares_are_kept_in_the_account_as_a_note() {
        Flows.createAccount(compose, Flows.freshName())
        val before = Native.list()
        val link = "https://example.org/an-article-to-keep"
        val share = Intent(E2e.context, MainActivity::class.java)
            .setAction(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, link)
        E2e.reopenWith(share)
        compose.waitUntil(90_000) { Native.list() != before && Native.list().contains("Note ") }
        val note = Regex("Note [0-9 -]+\\.txt").find(Native.list())?.value
        assertTrue("a link shared from the browser left no note in the account", note != null)
        val out = java.io.File(E2e.context.cacheDir, "e2e-note-back.txt")
        Native.get(note!!, out.absolutePath)
        assertEquals("the note does not hold the words shared", link, out.readText())
        // The note is listed a moment before its clear copy goes: wait for that.
        val clear = java.io.File(E2e.context.cacheDir, "shared-text")
        runCatching { compose.waitUntil(15_000) { clear.listFiles().orEmpty().isEmpty() } }
        assertEquals("the words shared stayed in clear in the cache", 0, clear.listFiles().orEmpty().size)
    }

    /**
     * Shared into a locked application whose screen is made again (turned, left
     * for a while), the words were written in clear once each time, and only the
     * last copy went once the account took them. Sabotage: name the note anew.
     */
    @Test
    fun red_team_words_shared_while_locked_are_in_clear_once_and_then_not_at_all() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.lock(compose)
        val share = Intent(E2e.context, MainActivity::class.java)
            .setAction(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, "shared while locked")
        E2e.reopenWith(share)
        val clear = java.io.File(E2e.context.cacheDir, "shared-text")
        repeat(3) {
            Flows.waitTag(compose, "unlock-pass", "the locked app did not ask for the passphrase")
            assertEquals("copies in clear, screen made $it more time(s)", 1, clear.listFiles().orEmpty().size)
            // A second later, or the note of the next one has the same name.
            E2e.pause(1_100)
            E2e.recreate()
        }
        Flows.waitTag(compose, "unlock-pass", "the screen made again does not ask for the passphrase")
        Flows.unlock(compose, Flows.PASSPHRASE)
        compose.waitUntil(90_000) { runCatching { Native.list().contains("Note ") }.getOrDefault(false) }
        runCatching { compose.waitUntil(15_000) { clear.listFiles().orEmpty().isEmpty() } }
        assertEquals("the words shared stayed in clear in the cache", 0, clear.listFiles().orEmpty().size)
        assertEquals("the words went in more than once", 1, Regex("Note [0-9 -]+\\.txt").findAll(Native.list()).count())
    }

    /**
     * The files screen is drawn anew on the way back from Settings, and what was
     * shared went in again: a file deleted since came back. Sabotage: hand the
     * screen the whole share each time.
     */
    @Test
    fun red_team_what_was_shared_goes_in_once_whatever_screen_follows() {
        Flows.createAccount(compose, Flows.freshName())
        val share = Intent(E2e.context, MainActivity::class.java)
            .setAction(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT, "shared once")
        E2e.reopenWith(share)
        compose.waitUntil(90_000) { Native.list().contains("Note ") }
        val note = Regex("Note [0-9 -]+\\.txt").find(Native.list())!!.value
        Native.trashPutMany(org.json.JSONArray(listOf(note)).toString())
        Flows.waitTag(compose, "files-settings", "the files screen is not there")
        Flows.openSettings(compose)
        androidx.test.espresso.Espresso.pressBack()
        Flows.waitTag(compose, "files-add", "Back did not leave Settings", 60)
        E2e.pause(5_000)
        E2e.recreate()
        Flows.waitTag(compose, "files-add", "the screen made again did not reach the files", 60)
        E2e.pause(5_000)
        assertTrue("the shared words, deleted, went in again: ${Native.list()}", !Native.list().contains("Note "))
    }

    /**
     * Two files another app shares may have one name, and the second took the place of the
     * first on every machine; words refused were deleted, the only copy. Sabotage: `freeName`
     * gives the name back as it is, `addShared` deletes whatever became of them.
     */
    @Test
    fun red_team_nothing_shared_replaces_a_file_or_is_lost_when_refused() {
        Flows.createAccount(compose, Flows.freshName())
        val dir = java.io.File(E2e.context.cacheDir, "e2e-shared")
        fun add(folder: String, name: String, text: String): Pair<java.io.File, Boolean> {
            val file = java.io.File(dir, "$folder/$name").apply { parentFile!!.mkdirs(); writeText(text) }
            return file to kotlinx.coroutines.runBlocking { addShared(E2e.context, Uri.fromFile(file)) {} }
        }
        assertTrue(add("one", "image.jpg", "the first").second)
        assertTrue(add("two", "Image.jpg", "the second").second)
        val listed = Native.list()
        assertTrue("one of two shared files is gone: $listed", listed.contains("\"image.jpg\"") && listed.contains("Image (2).jpg"))

        kotlinx.coroutines.runBlocking { Account.close() }
        val (words, went) = add("three", "note.txt", "only here")
        assertTrue("words that did not go in are deleted", !went && words.readText() == "only here")
    }
}
