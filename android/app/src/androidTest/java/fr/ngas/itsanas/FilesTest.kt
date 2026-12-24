package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.net.Uri
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.espresso.intent.Intents.intending
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Scenario 6: Files. + opens the system's picker, and the file chosen is listed: the crash of 0.1.14. */
@RunWith(AndroidJUnit4::class)
class FilesTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        runCatching { Intents.release() }
        E2e.end()
    }

    /** A real file for the stubbed picker to hand back. */
    private fun pickable(name: String, text: String): Uri {
        val dir = File(E2e.context.cacheDir, "e2e-pick").apply { mkdirs() }
        val file = File(dir, name)
        file.writeText(text)
        return Uri.fromFile(file)
    }

    /** The real walk, against a real provider (`E2eDocuments`, debug builds only). */
    @Test
    fun a_chosen_folder_reaches_the_account_without_its_hidden_files() {
        Flows.createAccount(compose, Flows.freshName())
        val top = File(E2e.context.cacheDir, "e2e-tree/Camera").apply { deleteRecursively() }
        File(top, "trip").mkdirs()
        File(top, "a.jpg").writeText("first photo")
        File(top, "trip/b.jpg").writeText("second photo")
        File(top, ".pending-c.jpg").writeText("a photo still being taken")

        Intents.init()
        pickFolder("Camera")
        Flows.click(compose, "phone-folder")
        compose.waitUntil(60_000) {
            val listed = Native.list()
            listed.contains("Phone/Camera/a.jpg") && listed.contains("Phone/Camera/trip/b.jpg")
        }
        assertTrue(
            "a photo still being taken reached the account, and from there every machine",
            !Native.list().contains("pending"),
        )
        // On the screen too: the account having them proves nothing a person sees.
        fun rows(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().size
        compose.waitUntil(60_000) { rows("folder-row") == 1 }
        assertTrue("a chosen folder's files lie loose at the top of the account", rows("file-row") == 0)
        E2e.shotBoth("22-files-folder")

        // Down: the account's folders are the folder's own, one tap each.
        Flows.waitQuiet(compose)
        Flows.click(compose, "folder-row")
        Flows.waitTag(compose, "tree-at", "tapping a folder did not open it")
        compose.waitUntil(30_000) { rows("folder-row") == 1 }
        Flows.click(compose, "folder-row")
        compose.waitUntil(30_000) { rows("file-row") == 1 && rows("folder-row") == 1 }
        E2e.shotBoth("23-files-in-folder")

        // What + adds lands in the folder on screen, not at the top of the account.
        val note = "added-here.txt"
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT)).respondWith(
            Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(pickable(note, "in this folder"))),
        )
        Flows.click(compose, "files-add")
        compose.waitUntil(60_000) { rows("file-row") == 2 }
        assertTrue(
            "+ inside a folder put the file somewhere else in the account",
            Native.list().contains("Phone/Camera/$note"),
        )

        // Up, as far as there is to go, and no further. The round after an added
        // file says how it went, over the arrow.
        Flows.waitTag(compose, "files-told", "no round ran after adding a file in a folder", 90)
        Flows.waitQuiet(compose)
        Flows.click(compose, "tree-up")
        E2e.waitFor("one step up from the folder a file was just added to does not hold") {
            rows("file-row") == 0 && rows("tree-at") == 1
        }
        Flows.click(compose, "tree-up")
        Flows.waitNoTag(compose, "tree-at", "two steps up from two folders down is not the top of the account")
        assertTrue("the Files screen names the folders before anybody asked", !Flows.has(compose, "phone-folder-line"))
    }

    private fun tree(id: String): Uri =
        android.provider.DocumentsContract.buildTreeDocumentUri("${E2e.context.packageName}.e2edocs", id)

    /** The system's picker answers this folder of `E2eDocuments`. */
    private fun pickFolder(id: String) = intending(hasAction(Intent.ACTION_OPEN_DOCUMENT_TREE)).respondWith(
        Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(tree(id))),
    )

    private fun folder(id: String, file: String) {
        val dir = File(E2e.context.cacheDir, "e2e-tree/$id").apply { deleteRecursively() }
        dir.mkdirs()
        File(dir, file).writeText("in $id")
    }

    private fun listed() = E2e.js("document.getElementById('st-phone-folders').textContent").orEmpty()

    /** Settings: a second folder beside the first, each stopped by itself, and the line when asked for. */
    @Test
    fun folders_are_added_and_stopped_one_by_one_in_settings() {
        Flows.createAccount(compose, Flows.freshName())
        folder("Camera", "a.jpg")
        folder("Other/Camera", "a.jpg")
        Intents.init()
        pickFolder("Camera")
        Flows.openSettings(compose)
        E2e.tapId("st-phone-folder-add")
        compose.waitUntil(60_000) { Native.list().contains("Phone/Camera/a.jpg") }
        pickFolder("Other/Camera")
        E2e.tapId("st-phone-folder-add")
        compose.waitUntil(60_000) { Native.list().contains("Phone/Camera (2)/a.jpg") }
        E2e.waitFor("Settings does not list the two folders") { listed().contains("Camera (2)") }
        E2e.shotBoth("43-phone-folders")

        E2e.tapId("st-folder-line")
        E2e.waitFor("the choice to name the folders was not kept") { PhoneFolder.lineOn(E2e.context) }
        E2e.tap("#st-phone-folders li:first-child button")
        E2e.waitFor("Stop did not stop the first folder alone") {
            PhoneFolder.folders(E2e.context).map { it.name } == listOf("Camera (2)")
        }
        androidx.test.espresso.Espresso.pressBack()
        Flows.waitTag(compose, "phone-folder-line", "the folders are not named on the Files screen, though asked for")
        assertTrue(
            "stopping a folder took its files out of the account",
            Native.list().contains("Phone/Camera/a.jpg"),
        )
    }

    /**
     * The phone's library, counted once allowed: its folders are offered in Settings with
     * their size, and Add opens the system's picker there. One that is sent is offered no more.
     */
    @Test
    fun the_folders_of_the_library_are_offered_and_add_opens_the_picker_there() {
        val context = E2e.context
        assertEquals("primary:DCIM/Camera", PhoneMedia.folder("external_primary", "DCIM/Camera/"))
        assertEquals("primary:DCIM/Camera", PhoneMedia.folder("/storage/emulated/0/DCIM/Camera/a.jpg"))
        assertEquals("12AB-34CD:DCIM/x", PhoneMedia.folder("/storage/12AB-34CD/DCIM/x/a.jpg"))
        assertTrue(PhoneMedia.within("primary:DCIM/Camera", "primary:DCIM") && PhoneMedia.within("primary:DCIM", "primary:"))
        assertTrue("a folder whose name begins the same", !PhoneMedia.within("primary:DCIM/Camera2", "primary:DCIM/Camera"))

        val values = android.content.ContentValues().apply {
            put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, "offered.jpg")
            put(android.provider.MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
            put(android.provider.MediaStore.MediaColumns.RELATIVE_PATH, "DCIM/E2eOffered/")
        }
        val photo = requireNotNull(
            context.contentResolver.insert(android.provider.MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values),
        )
        try {
            context.contentResolver.openOutputStream(photo)!!.use { it.write(ByteArray(1000)) }
            fun asked() = org.json.JSONObject(PhoneMedia.json(context)).getBoolean("ask")
            PhoneMedia.forget(context)
            PhoneMedia.answered(context, emptyMap()) { true }
            PhoneMedia.answered(context, PhoneMedia.wanted().associateWith { false }) { false }
            assertTrue("a dialog closed without an answer is kept as a refusal", asked())
            PhoneMedia.answered(context, PhoneMedia.wanted().associateWith { false }) { true }
            assertTrue("a refusal is asked about again", !asked())
            PhoneMedia.forget(context)
            PhoneMedia.wanted().forEach { E2e.shell("pm grant ${context.packageName} $it") }
            PhoneMedia.answered(context, PhoneMedia.wanted().associateWith { true }) { false }
            Flows.createAccount(compose, Flows.freshName())
            Intents.init()
            intending(hasAction(Intent.ACTION_OPEN_DOCUMENT_TREE))
                .respondWith(Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null))
            Flows.openSettings(compose)
            E2e.reveal("st-g-trash")
            val button = "#st-media-list button[aria-label=\"Add DCIM/E2eOffered\"]"
            E2e.waitFor("the library's folder is not offered") { E2e.visible(button) }
            E2e.js("document.getElementById('st-media').scrollIntoView()")
            E2e.shotBoth("46-phone-media")
            E2e.tap(button)
            E2e.waitFor("the picker did not open at the folder") {
                Intents.getIntents().any {
                    @Suppress("DEPRECATION")
                    val at = it.getParcelableExtra<android.net.Uri>(android.provider.DocumentsContract.EXTRA_INITIAL_URI)
                    at?.lastPathSegment == "primary:DCIM/E2eOffered"
                }
            }
        } finally {
            context.contentResolver.delete(photo, null, null)
        }
    }

    /**
     * Another phone of the account already sends a `Camera`: this one's has its own name, and
     * the same folder sent before from here, the application set up again, keeps its own.
     */
    @Test
    fun a_folder_called_as_another_phones_gets_a_name_of_its_own() {
        Flows.createAccount(compose, Flows.freshName())
        val context = E2e.context
        val theirs = File(context.cacheDir, "theirs.jpg").apply { writeText("taken by the other phone") }
        Native.put("Phone/Camera/a.jpg", theirs.absolutePath)
        Native.put("Phone/Again/a.jpg", File(context.cacheDir, "again.jpg").apply { writeText("in Again") }.absolutePath)
        folder("Camera", "a.jpg")
        folder("Again", "a.jpg")
        runBlocking {
            assertEquals("two phones write the same paths", "Camera (2)", PhoneFolder.choose(context, tree("Camera")))
            assertEquals("the same library is in the account twice", "Again", PhoneFolder.choose(context, tree("Again")))
            PhoneFolder.sync(context)
        }
        E2e.waitFor("the folder never reached the account") { Native.list().contains("Phone/Camera (2)/a.jpg") }
        PhoneFolder.folders(context).forEach { PhoneFolder.stop(context, it.tree.toString()) }
    }

    /** What the list must keep whatever the screens do. */
    @Test
    fun a_folder_chosen_before_there_was_a_list_goes_on_and_one_that_fails_stops_no_other() {
        Flows.createAccount(compose, Flows.freshName())
        val context = E2e.context
        fun choose(context: android.content.Context, tree: Uri) = runBlocking { PhoneFolder.choose(context, tree) }
        fun names() = PhoneFolder.folders(context).map { it.name }
        folder("Camera", "a.jpg")
        folder("Other/camera", "b.jpg")
        context.getSharedPreferences("phone-folder", android.content.Context.MODE_PRIVATE)
            .edit().putString("tree", tree("Camera").toString()).commit()
        assertEquals("the folder of the version before is forgotten by the update", listOf("Camera"), names())

        choose(context, tree("Camera"))
        assertEquals("the same folder twice is two", listOf("Camera"), names())
        choose(context, tree("Other/camera"))
        assertEquals("two folders would be one on Windows", listOf("Camera", "camera (2)"), names())

        // Still loading from a network: not a folder whose files were erased.
        folder("Cloud", "c.jpg")
        choose(context, tree("Cloud"))
        runBlocking { PhoneFolder.sync(context) }
        assertTrue("the folder never reached the account", Native.list().contains("Phone/Cloud/c.jpg"))
        val told = PhoneFolder.importing.value
        // Not how many: the app on the screen walks the folders too, and may have
        // copied a.jpg or all three before this walk. A walk with nothing left to
        // copy keeps what the one before it said.
        assertTrue("the copy did not say how far it went: $told", !told.running && told.total > 0 && told.done == told.total)
        runBlocking { PhoneFolder.sync(context) }
        assertEquals("a walk that found nothing to copy wiped how the last one ended", told, PhoneFolder.importing.value)

        // Chosen from a screen: copied off it, the screen free meanwhile.
        folder("Late", "d.jpg")
        choose(context, tree("Late"))
        PhoneFolder.syncInBackground(context)
        E2e.waitFor("a folder copied in the background never reached the account") {
            !PhoneFolder.importing.value.running && Native.list().contains("Phone/Late/d.jpg")
        }
        PhoneFolder.stop(context, tree("Late").toString())
        File(E2e.context.cacheDir, "e2e-tree/Cloud/.loading").writeText("")
        assertTrue(
            "half a listing was taken for the whole folder",
            runCatching { runBlocking { PhoneFolder.sync(context) } }.exceptionOrNull()?.message.orEmpty().startsWith("Cloud: "),
        )
        PhoneFolder.stop(context, tree("Cloud").toString())

        // Names Android allows and Windows does not, and a file that cannot be read.
        val camera = File(E2e.context.cacheDir, "e2e-tree/Camera")
        listOf("invoice.", "z.jpg", "zz.jpg", ".unread-z.jpg").forEach { File(camera, it).writeText(it) }
        val partly = runCatching { runBlocking { PhoneFolder.sync(context) } }.exceptionOrNull()
        assertTrue("a file that could not be read went unsaid: $partly", partly?.message.orEmpty().contains("Camera/z.jpg"))
        assertTrue(
            "what did go in is not counted: a photo waits a day on this phone beside one it cannot read ($partly)",
            (partly as? PhoneFolder.Partly)?.let { it.took >= 0 } == true,
        )
        File(camera, "again.jpg").writeText("again")
        assertTrue("a pass heard nothing of the file that went in", runBlocking { PhoneFolder.taken(context) } == 1)
        assertTrue("a file whose name ends with a dot is not in the account", Native.list().contains("Phone/Camera/invoice ("))
        assertTrue("one unread file kept the others out of the account", Native.list().contains("Phone/Camera/zz.jpg"))
        File(camera, ".unread-z.jpg").delete()

        // One whose provider is gone, as a card taken out is.
        choose(context, android.provider.DocumentsContract.buildTreeDocumentUri("no.such.provider", "x"))
        val failed = runCatching { runBlocking { PhoneFolder.sync(context) } }.exceptionOrNull()
        assertTrue("a folder that cannot be read said nothing: $failed", failed?.message.orEmpty().startsWith("x: "))
        assertTrue("Settings does not say which folder failed", PhoneFolder.json(context).contains("\"unread\":true"))
        assertTrue(
            "one folder that cannot be read kept the others out of the account",
            Native.list().contains("Phone/Camera/a.jpg") && Native.list().contains("Phone/camera (2)/b.jpg"),
        )

        PhoneFolder.stop(context, tree("Other/camera").toString())
        assertEquals("stopped, it must keep its name for when it is chosen again", "camera (2)", choose(context, tree("Other/camera")))

        Host.event("account_removed", "")
        assertEquals("the next account on this phone would receive these folders", emptyList<String>(), names())
    }

    @Test
    fun plus_adds_a_real_file_and_it_is_listed() {
        Flows.createAccount(compose, Flows.freshName())
        E2e.shotBoth("20-files-empty")
        Flows.waitNoTag(compose, "not-safe", "an empty account is told its files are not safe")

        Intents.init()
        val name = "e2e-note.txt"
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT)).respondWith(
            Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(pickable(name, "hello from the protocol"))),
        )
        Flows.click(compose, "files-add")
        Flows.waitTag(compose, "file-row", "the file chosen with + was never listed, so adding a file does nothing", 90)
        Flows.waitTag(compose, "not-safe", "a file on this phone alone and no warning: losing the phone loses it, unwarned")
        Flows.waitTag(
            compose,
            "files-told",
            "no round ran after adding a file: it stays on this phone alone for up to two hours, and the person has left",
            90,
        )
        E2e.shotBoth("21-files-listed")
        val rows = compose.onAllNodesWithTag("file-row").fetchSemanticsNodes().size
        assertTrue("expected exactly one row, saw $rows", rows == 1)
        // The row carries the file's name.
        assertTrue(
            "the row does not name the file, so the person cannot tell what was added",
            compose.onAllNodesWithText(name, substring = true).fetchSemanticsNodes().isNotEmpty(),
        )
    }
}
