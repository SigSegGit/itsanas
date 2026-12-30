package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.system.Os
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.FileNotFoundException
import java.nio.ByteBuffer
import kotlin.random.Random

/**
 * ITSaNAS in the file picker of the other applications, called as the system calls it,
 * and what a person does with files on the Files screen.
 */
@RunWith(AndroidJUnit4::class)
class DocumentsTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val resolver get() = E2e.context.contentResolver

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        runCatching { Intents.release() }
        Outside.forget(E2e.context)
        E2e.end()
    }

    private fun uri(id: String): Uri = DocumentsContract.buildDocumentUri(Outside.authority(E2e.context), id)

    private fun names(uri: Uri): List<String> =
        resolver.query(uri, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)!!.use { rows ->
            generateSequence { if (rows.moveToNext()) rows.getString(0) else null }.toList()
        }

    private fun put(path: String, bytes: ByteArray) {
        val source = File(E2e.context.cacheDir, "e2e-put").apply { writeBytes(bytes) }
        Native.put(path, source.absolutePath)
    }

    private fun read(id: String): ByteArray = resolver.openInputStream(uri(id))!!.use { it.readBytes() }

    /** Sabotage: `readOpened` from the offset of the stretch and not of the byte asked. */
    @Test
    fun another_application_reads_a_file_whole_and_anywhere_in_it() {
        Flows.createAccount(compose, Flows.freshName())
        val film = Random(7).nextBytes(9 * 1024 * 1024 + 13)
        put("Trip/film.bin", film)
        assertEquals(listOf("Trip"), names(Outside.children(E2e.context, "")))
        assertEquals(listOf("film.bin"), names(Outside.children(E2e.context, "Trip")))
        assertArrayEquals("read whole, it is another file", film, read("f:Trip/film.bin"))
        resolver.openFileDescriptor(uri("f:Trip/film.bin"), "r")!!.use { file ->
            assertEquals(film.size.toLong(), file.statSize)
            for (at in listOf(8_000_000, 3, 2 * 1024 * 1024 - 5, film.size - 10)) {
                val part = ByteBuffer.allocate(4096)
                val given = Os.pread(file.fileDescriptor, part, at.toLong())
                assertArrayEquals("at $at", film.copyOfRange(at, at + given), part.array().copyOf(given))
            }
        }
        // As the system's picker asks: what is looked for is in the words that go with the question.
        val search = DocumentsContract.buildSearchDocumentsUri(Outside.authority(E2e.context), "account", "FILM")
        val asked = Bundle().apply { putString(DocumentsContract.QUERY_ARG_DISPLAY_NAME, "FILM") }
        resolver.query(search, arrayOf(Document.COLUMN_DISPLAY_NAME), asked, null)!!.use { rows ->
            assertTrue("the search finds nothing", rows.moveToFirst())
            assertEquals(1, rows.count)
            assertEquals("film.bin", rows.getString(0))
        }
    }

    /** Sabotage: put what is written under the name given, free or not; or put it before it is closed. */
    @Test
    fun what_another_application_saves_is_in_the_account_once_it_is_closed() {
        Flows.createAccount(compose, Flows.freshName())
        fun save(text: String): Uri {
            val made = DocumentsContract.createDocument(resolver, uri("d:"), "text/plain", "letter")!!
            resolver.openOutputStream(made, "w")!!.use {
                it.write(text.toByteArray())
                it.flush()
                assertFalse("half a letter is in the account", Native.list().contains(text.length.toString() + ",\"letter"))
            }
            return made
        }
        val first = save("one")
        assertEquals("f:letter.txt", DocumentsContract.getDocumentId(first))
        // Read back at once, as an application that saved does, before the account has it or after.
        assertEquals("one", String(read("f:letter.txt")))
        assertEquals("f:letter (2).txt", DocumentsContract.getDocumentId(save("two")))
        E2e.waitFor("what was saved never reached the account") { Native.list().contains("letter (2).txt") && saved().isEmpty() }
        resolver.openOutputStream(first, "wa")!!.use { it.write(" more".toByteArray()) }
        E2e.waitFor("what was added never reached the account") { saved().isEmpty() }
        assertEquals("one more", String(read("f:letter.txt")))
        assertTrue("something written stays in clear", saved().isEmpty())
    }

    private fun saved() = File(Vault.home(E2e.context), "saving").listFiles().orEmpty().toList()

    /**
     * A save closed while the account is locked is this phone's to keep: the application
     * believes it saved. Sabotage: drop what was refused; or do not carry it at the opening.
     */
    @Test
    fun a_save_closed_after_the_account_was_locked_goes_in_when_it_opens() {
        Flows.createAccount(compose, Flows.freshName())
        val letter = DocumentsContract.createDocument(resolver, uri("d:"), "text/plain", "late.txt")!!
        val output = resolver.openOutputStream(letter, "w")!!
        output.write("written late".toByteArray())
        // Locked by the person: the application is not signed out of.
        Vault.noteClosedByPerson(E2e.context, true)
        Native.close()
        Account.markClosed()
        output.close()
        E2e.pause(1500)
        assertTrue("the save is lost", saved().any { it.name.endsWith(".path") })
        Vault.noteClosedByPerson(E2e.context, false)
        kotlinx.coroutines.runBlocking { Account.unlock(E2e.context, Flows.PASSPHRASE) }
        Background.opened(E2e.context)
        E2e.waitFor("the save never went in") { saved().isEmpty() }
        assertEquals("written late", String(read("f:late.txt")))
    }

    private fun write(uri: Uri, text: String) = resolver.openOutputStream(uri, "wt")!!.use { it.write(text.toByteArray()) }

    private fun new(name: String): Uri = DocumentsContract.createDocument(resolver, uri("d:"), "text/plain", name)!!

    /** The account closed, whatever is saved waits: [work] meanwhile. */
    private fun whileClosed(work: () -> Unit) {
        Vault.noteClosedByPerson(E2e.context, true)
        Native.close()
        Account.markClosed()
        work()
        E2e.pause(500)
        Vault.noteClosedByPerson(E2e.context, false)
        kotlinx.coroutines.runBlocking { Account.unlock(E2e.context, Flows.PASSPHRASE) }
    }

    private fun carried() = kotlinx.coroutines.runBlocking { Saving.carryNow(E2e.context) }

    /** As an application saves to be safe: a new file, then its name. Sabotage: leave the notes as they were. */
    @Test
    fun red_team_a_file_renamed_or_deleted_as_it_is_saved_is_not_the_old_one() {
        Flows.createAccount(compose, Flows.freshName())
        val draft = new("draft.txt")
        write(draft, "the new words")
        DocumentsContract.renameDocument(resolver, draft, "book.txt")
        E2e.waitFor("the save never went in") { saved().isEmpty() }
        assertEquals("the new words", String(read("f:book.txt")))
        assertFalse("the first name came back", Native.list().contains("draft.txt"))
        // Renamed while it is written, then closed.
        val other = new("one.txt")
        resolver.openOutputStream(other, "w")!!.use {
            it.write("written".toByteArray())
            DocumentsContract.renameDocument(resolver, other, "two.txt")
        }
        E2e.waitFor("the save never went in") { saved().isEmpty() }
        assertEquals("written", String(read("f:two.txt")))
        // Deleted while it is written, then closed: it does not come back.
        resolver.openOutputStream(uri("f:two.txt"), "wt")!!.use {
            it.write("again".toByteArray())
            DocumentsContract.deleteDocument(resolver, uri("f:two.txt"))
        }
        E2e.pause(1500)
        assertFalse("a file deleted came back", Native.list().contains("two.txt"))
        assertTrue(saved().isEmpty())
    }

    /** Sabotage: put each save in turn; or compare dates with when it was closed. */
    @Test
    fun red_team_of_two_saves_put_off_the_last_is_the_file_and_an_edit_from_elsewhere_stays() {
        Flows.createAccount(compose, Flows.freshName())
        put("doc.txt", "first".toByteArray())
        put("theirs.txt", "first".toByteArray())
        val writers = listOf("f:doc.txt", "f:doc.txt", "f:theirs.txt").map { resolver.openOutputStream(uri(it), "wt")!! }
        E2e.pause(1100)
        // While theirs is open here, another machine's edit comes.
        put("theirs.txt", "from elsewhere".toByteArray())
        whileClosed {
            writers.zip(listOf("second", "third", "from here")).forEach { (writer, text) ->
                writer.use { it.write(text.toByteArray()) }
                E2e.pause(300)
            }
            val old = System.currentTimeMillis() - 120_000
            saved().filter { it.name.endsWith(".path") }.sortedBy { it.lastModified() }.forEachIndexed { at, note -> note.setLastModified(old + at * 1000L) }
        }
        carried()
        assertEquals("the older save has the name", "third", String(read("f:doc.txt")))
        assertEquals("another machine's edit was written over", "from elsewhere", String(read("f:theirs.txt")))
        assertEquals("from here", String(read("f:theirs (2).txt")))
    }

    /** Sabotage: delete content whose application was not seen to finish. */
    @Test
    fun red_team_what_a_process_that_ended_left_goes_beside_and_never_over() {
        Flows.createAccount(compose, Flows.freshName())
        put("doc.txt", "whole".toByteArray())
        val dir = File(Vault.home(E2e.context), "saving").apply { mkdirs() }
        File(dir, "left.part").writeText("cut short")
        File(dir, "left.open").writeText("0\ndoc.txt")
        // Whole and waiting, and half of the same: the half is beside it.
        File(dir, "half.part").writeText("clo")
        File(dir, "half.open").writeText("0\nshut.txt")
        File(dir, "shut.part").writeText("closed")
        File(dir, "shut.path").writeText("0\nshut.txt")
        File(dir, "none.part").writeText("")
        File(dir, "none.open").writeText("0\nnone.txt")
        kotlinx.coroutines.runBlocking { Saving.takeUp(E2e.context) }
        // This process ends in its turn before anything of it went in, and another takes it up.
        dir.listFiles().orEmpty().filter { it.name.startsWith("left.") }
            .forEach { it.renameTo(File(dir, "again" + it.name.removePrefix("left"))) }
        kotlinx.coroutines.runBlocking { Saving.takeUp(E2e.context) }
        carried()
        assertEquals("closed", String(read("f:shut.txt")))
        E2e.waitFor("what was left never went in", 90) { Native.list().contains("doc (2).txt") }
        assertEquals("cut short", String(read("f:doc (2).txt")))
        assertEquals("half a file is over the whole one", "whole", String(read("f:doc.txt")))
        E2e.waitFor("the half never went in", 90) { Native.list().contains("shut (2).txt") }
        assertEquals("closed", String(read("f:shut.txt")))
        assertFalse(Native.list().contains("none.txt"))
    }

    /** An account removed under a file still open: closing it stops nothing. Sabotage: take the note for granted. */
    @Test
    fun red_team_a_file_closed_after_the_account_was_removed_is_dropped() {
        Flows.createAccount(compose, Flows.freshName())
        val writer = resolver.openOutputStream(new("late.txt"), "w")!!
        writer.write("late".toByteArray())
        Saving.forget(E2e.context)
        writer.close()
        E2e.pause(1500)
        assertTrue("something of a removed account stays", saved().isEmpty())
        assertFalse(Native.list().contains("late.txt"))
    }

    /** Sabotage: take any id for a place; leave the setting out of `open`. */
    @Test
    fun red_team_another_application_climbs_nowhere_and_nothing_is_shown_when_told_so() {
        Flows.createAccount(compose, Flows.freshName())
        put("Trip/a.txt", "a".toByteArray())
        for (id in listOf("f:../a.txt", "f:Trip/../../a", "d:Trip//x", "x:Trip/a.txt", "f:", "", "d:.")) {
            assertThrows("$id was taken for a place", FileNotFoundException::class.java) { Place.of(id) }
        }
        assertFalse(Place.of("f:Trip-old/a").isIn(Place.of("d:Trip")))
        assertTrue(Place.of("f:Trip/day/a").isIn(Place.of("d:Trip")))
        assertThrows(Exception::class.java) { DocumentsContract.deleteDocument(resolver, uri("d:")) }
        val roots = Outside.roots(E2e.context)
        fun shown() = resolver.query(roots, null, null, null, null)!!.use { it.count }
        assertEquals(1, shown())
        Outside.allow(E2e.context, false)
        assertEquals("shown to every application when the person said no", 0, shown())
        assertThrows(FileNotFoundException::class.java) { read("f:Trip/a.txt") }
        assertTrue(names(Outside.children(E2e.context, "Trip")).isEmpty())
    }

    /** Sabotage: delete what another application deletes for good; forget the folder made. */
    @Test
    fun a_folder_made_renamed_and_deleted_from_another_application_goes_to_the_trash() {
        Flows.createAccount(compose, Flows.freshName())
        val folder = DocumentsContract.createDocument(resolver, uri("d:"), Document.MIME_TYPE_DIR, "Rome")!!
        assertEquals(listOf("Rome"), names(Outside.children(E2e.context, "")))
        put("Rome/a.txt", "a".toByteArray())
        val renamed = DocumentsContract.renameDocument(resolver, folder, "Oslo")!!
        assertEquals("d:Oslo", DocumentsContract.getDocumentId(renamed))
        val moved = DocumentsContract.moveDocument(resolver, uri("f:Oslo/a.txt"), renamed, uri("d:"))!!
        assertEquals("a", String(resolver.openInputStream(moved)!!.use { it.readBytes() }))
        assertTrue(DocumentsContract.deleteDocument(resolver, moved))
        assertFalse(Native.list().contains("a.txt"))
        assertTrue("deleted for good from another application", Native.trashList().contains("a.txt"))
        assertTrue(DocumentsContract.deleteDocument(resolver, renamed))
        assertTrue(names(Outside.children(E2e.context, "")).isEmpty())
    }

    private fun rows(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().size

    private fun picked(folder: String, name: String, text: String): Uri {
        val dir = File(E2e.context.cacheDir, "e2e-pick/$folder").apply { mkdirs() }
        return Uri.fromFile(File(dir, name).apply { writeText(text) })
    }

    /**
     * What a person does first: a folder, several files into it at once, two of one name
     * among them, all chosen, deleted, and brought back. Sabotage: put two of one name at
     * one path; bring back only the first.
     */
    @Test
    fun several_files_go_into_a_new_folder_and_a_delete_is_undone() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.click(compose, "files-new-folder")
        Flows.waitTag(compose, "folder-name", "no name is asked for the folder", 10)
        Flows.type(compose, "folder-name", "Trip")
        Flows.click(compose, "folder-make")
        E2e.waitFor("the folder made was not opened") { Native.listAt("Trip").contains("\"at\":\"Trip\"") }

        val clip = ClipData.newRawUri(null, picked("one", "a.jpg", "first"))
        clip.addItem(ClipData.Item(picked("two", "a.jpg", "second")))
        clip.addItem(ClipData.Item(picked("two", "b.pdf", "third")))
        Intents.init()
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT)).respondWith(
            Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().apply { clipData = clip }),
        )
        Flows.click(compose, "files-add")
        compose.waitUntil(90_000) { rows("file-row") == 3 }
        assertEquals("first", String(read("f:Trip/a.jpg")))
        assertEquals("one of two of the same name is lost", "second", String(read("f:Trip/a (2).jpg")))

        compose.onAllNodesWithTag("file-row")[0].performSemanticsAction(SemanticsActions.OnLongClick)
        Flows.waitTag(compose, "files-more-chosen", "one file chosen offers no menu", 10)
        Flows.click(compose, "files-more-chosen")
        Flows.waitTag(compose, "files-choose-all", "there is no way to choose them all", 10)
        Flows.click(compose, "files-choose-all")
        compose.waitUntil(10_000) { Flows.rowsChosen(compose) == 3 }
        Flows.click(compose, "files-delete-chosen")
        Flows.waitTag(compose, "delete-confirm", "nothing asks to be sure", 10)
        Flows.click(compose, "delete-confirm")
        compose.waitUntil(60_000) { rows("file-row") == 0 }
        val undo = Flows.string(R.string.undo)
        compose.waitUntil(10_000) { runCatching { compose.onNodeWithText(undo).assertExists() }.isSuccess }
        compose.onNodeWithText(undo).performClick()
        compose.waitUntil(60_000) { rows("file-row") == 3 }
        assertEquals("first", String(read("f:Trip/a.jpg")))
    }

    /** Sabotage: delete the document whatever failed. */
    @Test
    fun a_file_saved_on_the_phone_is_whole_or_not_there() {
        Flows.createAccount(compose, Flows.freshName())
        put("note.txt", "to keep".toByteArray())
        val target = picked("out", "note.txt", "what was there before, longer")
        val note = Answers.level(Native.listAt("")).files.single()
        kotlinx.coroutines.runBlocking { SaveOut.one(E2e.context, note, target) }
        assertEquals("to keep", File(target.path!!).readText())
        assertThrows(Exception::class.java) {
            kotlinx.coroutines.runBlocking { SaveOut.one(E2e.context, note.copy(path = "gone.txt"), target) }
        }
        assertEquals("a save that failed took the file that was there", "to keep", File(target.path!!).readText())
        assertTrue(File(E2e.context.cacheDir, "staged").listFiles().orEmpty().isEmpty())
    }
}
