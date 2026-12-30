package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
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
import java.io.File

/** What a person does to folders and photos from the Files screen, and from the application's icon. */
@RunWith(AndroidJUnit4::class)
class FolderGesturesTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val context get() = E2e.context

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        runCatching { Intents.release() }
        Shortcuts.done()
        E2e.end()
    }

    private fun put(path: String, words: String) {
        val file = File(context.cacheDir, "e2e-words").apply { writeText(words) }
        Native.put(path, file.absolutePath)
    }

    private fun picture(file: File) = file.outputStream().use {
        Bitmap.createBitmap(640, 480, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.JPEG, 85, it)
    }

    private fun folderMenu(tag: String) {
        Flows.waitTag(compose, "folder-more", "the folder is not listed, or has no menu")
        Flows.click(compose, "folder-more")
        Flows.waitTag(compose, tag, "the menu of a folder does not offer $tag", 10)
        Flows.click(compose, tag)
    }

    private fun into(name: String) {
        Flows.waitTag(compose, "move-new", "no folder was asked for", 10)
        Flows.type(compose, "move-new", name)
        Flows.click(compose, "move-confirm")
    }

    /** What was put in behind the screen is on it. */
    private fun reopened() {
        E2e.reopen()
        Flows.waitTag(compose, "files-add", "the files are not shown again", 60)
    }

    private fun has(path: String) = Answers.files(Native.list()).any { it.path == path }

    /** Copied, moved and saved, with the folders inside it; nothing of the first is changed. */
    @Test
    fun a_folder_is_copied_moved_and_saved_with_what_is_below_it() {
        Flows.createAccount(compose, Flows.freshName())
        put("Trip/ticket.txt", "one")
        put("Trip/day 1/map.txt", "two")
        reopened()

        folderMenu("folder-copy")
        into("Copies")
        E2e.waitFor("the folder was not copied whole") { has("Copies/Trip/day 1/map.txt") && has("Copies/Trip/ticket.txt") }
        assertTrue("the first left its place", has("Trip/ticket.txt") && has("Trip/day 1/map.txt"))
        Native.trashPutFolder("Copies")
        reopened()

        val out = File(context.cacheDir, "e2e-tree/out").apply { deleteRecursively(); mkdirs() }
        Intents.init()
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT_TREE)).respondWith(
            Instrumentation.ActivityResult(
                Activity.RESULT_OK,
                Intent().setData(android.provider.DocumentsContract.buildTreeDocumentUri("${context.packageName}.e2edocs", "out")),
            ),
        )
        Flows.waitQuiet(compose)
        E2e.waitFor("the copy deleted is still listed") {
            compose.onAllNodesWithTag("folder-row").fetchSemanticsNodes().size == 1
        }
        folderMenu("folder-save")
        E2e.waitFor("the folder was not saved with its folders") { File(out, "Trip/day 1/map.txt").exists() }
        assertEquals("one", File(out, "Trip/ticket.txt").readText())

        folderMenu("folder-move")
        into("Old")
        E2e.waitFor("the folder was not moved whole") { has("Old/Trip/day 1/map.txt") && !has("Trip/ticket.txt") }
    }

    /** A folder goes anywhere but inside itself; its copy may. */
    @Test
    fun red_team_a_folder_is_not_offered_to_go_inside_itself() {
        val move = Placing(listOf("a/trip"), folder = "trip")
        assertFalse(move.canGoTo("a/trip") || move.canGoTo("a/trip/day"))
        assertTrue(move.canGoTo("a") && move.canGoTo("a/trip 2"))
        assertTrue(Placing(listOf("a/trip"), folder = "trip", copy = true).canGoTo("a/trip"))
        assertTrue(Placing(listOf("a/trip")).canGoTo("a/trip"))
    }

    /** The photo just taken is in the account, and a camera left without one adds nothing. */
    @Test
    fun a_photo_taken_from_the_files_goes_into_the_account() {
        Flows.createAccount(compose, Flows.freshName())
        Intents.init()
        intending(hasAction(MediaStore.ACTION_IMAGE_CAPTURE)).respondWith(Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null))
        Flows.click(compose, "files-photo")
        E2e.waitFor("the empty photo stays") { Camera.dir(context).listFiles().orEmpty().none { it.name.endsWith(".jpg") } }
        assertEquals(0, Answers.files(Native.list()).size)

        intending(hasAction(MediaStore.ACTION_IMAGE_CAPTURE)).respondWithFunction { asked ->
            @Suppress("DEPRECATION")
            val target = asked.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
            val drawn = File(context.cacheDir, "e2e-photo.jpg").also(::picture)
            context.contentResolver.openOutputStream(target)!!.use { out -> drawn.inputStream().use { it.copyTo(out) } }
            Instrumentation.ActivityResult(Activity.RESULT_OK, null)
        }
        Flows.click(compose, "files-photo")
        E2e.waitFor("the photo taken is not in the account") {
            Answers.files(Native.list()).singleOrNull()?.name?.matches(Regex("Photo [0-9 -]+\\.jpg")) == true
        }
        E2e.waitFor("the photo taken stays in clear") { Camera.dir(context).listFiles().orEmpty().none { it.name.endsWith(".jpg") } }
    }

    /** A photo refused by the account waits on the phone, and is not lost. */
    @Test
    fun red_team_a_photo_the_account_refuses_is_kept() {
        Flows.createAccount(compose, Flows.freshName())
        val taken = File(Camera.dir(context).apply { mkdirs() }, "Photo 1.jpg").also(::picture)
        kotlinx.coroutines.runBlocking {
            Account.close(context)
            assertEquals("a closed account took it", 0, runCatching { Saving.take(context, listOf(taken), "") }.getOrDefault(0))
        }
        val waits = File(Vault.home(context), "saving").listFiles().orEmpty().any { it.length() > 1000 }
        assertTrue("the only copy of a photo is gone", waits || taken.length() > 1000)
    }

    /** A photo no screen came back for goes where it was meant to; removed with the account, into no other. */
    @Test
    fun red_team_a_photo_left_by_the_camera_goes_in_or_goes_with_the_account() {
        Flows.createAccount(compose, Flows.freshName())
        val left = Camera.next(context, "Trip").also(::picture)
        kotlinx.coroutines.runBlocking {
            Saving.leftByCamera(context)
            assertTrue("one the camera may still write was taken", left.exists())
            left.setLastModified(System.currentTimeMillis() - 120_000)
            Saving.leftByCamera(context)
        }
        assertTrue("the photo left is not in the account", has("Trip/${left.name}"))
        Camera.next(context, "Trip").also(::picture)
        Saving.forget(context)
        assertEquals("it would go into the next account", 0, Camera.taken(context).size)
    }

    /** A folder freed leaves what is always here, and says how many went. */
    @Test
    fun a_folder_freed_leaves_what_is_always_here() {
        Flows.createAccount(compose, Flows.freshName())
        put("Trip/a.txt", "one")
        put("Trip/kept.txt", "two")
        Native.always("Trip/kept.txt", true)
        reopened()
        folderMenu("folder-free")
        // No other machine holds them here: nothing goes, and nothing fails.
        E2e.waitFor("nothing says what was freed") {
            compose.onAllNodesWithText(context.getString(R.string.files_freed, 0, 1)).fetchSemanticsNodes().isNotEmpty()
        }
        assertTrue(Answers.files(Native.list()).all { it.here })
    }

    /** A tap shows the photo here, with the others of the folder. */
    @Test
    fun a_photo_of_a_folder_opens_on_the_whole_screen() {
        Flows.createAccount(compose, Flows.freshName())
        val drawn = File(context.cacheDir, "e2e-photo.jpg").also(::picture)
        Native.put("one.jpg", drawn.absolutePath)
        Native.put("two.jpg", drawn.absolutePath)
        reopened()
        Flows.waitTag(compose, "file-row", "the photos are not listed", 60)
        compose.onAllNodesWithTag("file-row")[0].performSemanticsAction(SemanticsActions.OnClick)
        Flows.waitTag(compose, "photo-view", "a photo does not open here")
        assertEquals("one.jpg", Flows.textOf(compose, "photo-name"))
        androidx.test.espresso.Espresso.pressBack()
        Flows.waitNoTag(compose, "photo-view", "back does not close the photo")
        Flows.waitTag(compose, "files-add", "back from a photo left the files")
    }

    /** What the icon offers waits for the files, and is done once. */
    @Test
    fun the_icon_opens_the_search_and_an_old_request_asks_nothing() {
        Flows.createAccount(compose, Flows.freshName())
        put("ticket.txt", "one")
        reopened()
        Flows.waitTag(compose, "files-search", "there is nothing to search in", 60)
        val asked = Intent("fr.ngas.itsanas.ask.SEARCH")
        E2e.scenario?.onActivity { Shortcuts.take(Intent(asked).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)) }
        assertNull("the recent applications ask again", Shortcuts.asked)
        E2e.scenario?.onActivity { Shortcuts.take(Intent("fr.ngas.itsanas.ask.NOTHING")) }
        assertNull(Shortcuts.asked)
        E2e.scenario?.onActivity { Shortcuts.take(asked) }
        E2e.waitFor("the search is not ready to be typed in") {
            runCatching { compose.onNodeWithTag("files-search").assertIsFocused() }.isSuccess
        }
        assertNull("it would be asked again on the next screen", Shortcuts.asked)
    }

    /** Five pieces of fifty thousand short of a copy are not the whole account. */
    @Test
    fun a_part_short_of_a_copy_is_said_as_a_part() {
        Flows.createAccount(compose, Flows.freshName())
        val json = org.json.JSONObject(Native.status())
        fun said(only: Int, left: Long, short: Long): String {
            json.put("onlyHere", only).put("leftBytes", left).put("shortBytes", short)
            json.put("bytesOnDisk", 3_000_000_000L).put("copiesElsewhere", 1).put("copiesWanted", 2)
            return notSafeLine(context, Answers.status(json.toString()))
        }
        assertEquals(context.getString(R.string.not_safe_short, humanSize(300_000), 2), said(0, 0, 300_000))
        assertEquals(context.getString(R.string.not_safe_part, humanSize(200_000)), said(3, 200_000, 300_000))
        assertEquals("all of it is short", context.getString(R.string.not_safe_yet, 1, 2), said(0, 0, 3_000_000_000L))
        assertEquals("some is on this phone alone", context.getString(R.string.not_safe_yet, 1, 2), said(3, 0, 300_000))
    }
}
