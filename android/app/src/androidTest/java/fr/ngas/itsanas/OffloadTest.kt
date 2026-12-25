package fr.ngas.itsanas

import android.graphics.Bitmap
import android.provider.DocumentsContract
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Freeing the phone: what other machines prove is in `phone/offload.rs`, what is deleted is here. */
@RunWith(AndroidJUnit4::class)
class OffloadTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val context get() = E2e.context
    private val folder get() = File(context.cacheDir, "e2e-tree/Camera")

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /** An account with one photo of 2020 in a chosen folder, sent to it. */
    private fun onePhoto(): File {
        Flows.createAccount(compose, Flows.freshName())
        folder.deleteRecursively()
        folder.mkdirs()
        val photo = File(folder, "IMG_20200101_101500.jpg")
        photo.outputStream().use {
            Bitmap.createBitmap(64, 48, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.JPEG, 90, it)
        }
        val tree = DocumentsContract.buildTreeDocumentUri("${context.packageName}.e2edocs", "Camera")
        runBlocking { PhoneFolder.choose(context, tree) }
        PhoneFolder.syncInBackground(context)
        E2e.waitFor("the photo did not reach the account") { Native.list().contains(photo.name) }
        return photo
    }

    private fun listed() = runBlocking { Photos.library() }.photos.single()

    @Test
    fun a_photo_no_two_machines_prove_stays_on_the_phone_and_the_screen_says_so() {
        val photo = onePhoto()
        Flows.click(compose, "view-photos")
        Flows.click(compose, "photos-menu")
        Flows.click(compose, "photos-offload")
        Flows.waitTag(compose, "offload-waiting", "nothing says the photo is on no other machine yet")
        assertTrue("a photo only this phone holds is offered", Flows.has(compose, "offload-none"))
        E2e.shotBoth("50-offload")

        // Asked for all the same: read whole through the system, and nobody proves it.
        val asked = listed().copy(onPhone = "Camera/${photo.name}")
        Offload.start(context, listOf(asked))
        E2e.waitFor("freeing never ended") { !Offload.freeing.value.running && Offload.freeing.value.total == 1 }
        val ended = Offload.freeing.value
        assertEquals("${ended.failure}", 1, ended.kept)
        assertTrue("a photo no other machine holds was deleted from the phone", ended.freed == 0 && photo.exists())
        Flows.waitTag(compose, "offload-kept", "the screen does not say that the photo stayed")
        E2e.shotBoth("51-offload-kept")
    }

    @Test
    fun red_team_a_phone_that_frees_itself_takes_the_oldest_alone_and_only_as_asked() {
        fun photo(name: String) = Photo("Phone/Camera/$name", 200_000_000, 0, Photo.Where.LIBRARY, false, name, "Camera/$name")
        val oldestFirst = listOf("a", "b", "c").map(::photo)
        assertEquals("a phone with room enough is freed", 0L, Offload.lacking(5_000_000_000, 5))
        assertEquals("never is not never", 0L, Offload.lacking(0, 0))
        assertEquals(1_000_000_000L, Offload.lacking(4_500_000_000, 5))
        fun batch(lacking: Long) = Offload.batch(oldestFirst, lacking).map { it.name }
        assertEquals("more goes than makes the room", listOf("a"), batch(200_000_000))
        assertEquals("too much is read for one question", listOf("a", "b"), batch(Long.MAX_VALUE))
        // Those nobody proves would be tried first for ever, and the others never.
        assertEquals(listOf("b", "c", "a"), Offload.turn(oldestFirst, "Phone/Camera/a").map { it.name })
        assertEquals(oldestFirst, Offload.turn(oldestFirst, null))
        assertEquals(oldestFirst, Offload.turn(oldestFirst, "Phone/Camera/c"))

        val photo = onePhoto()
        Flows.click(compose, "view-photos")
        Flows.click(compose, "photos-menu")
        Flows.click(compose, "photos-offload")
        assertEquals("a phone frees itself before anybody asked", 0, Offload.room(context))
        Flows.click(compose, "offload-room-5")
        assertEquals("one touch is enough to turn it on", 0, Offload.room(context))
        Flows.click(compose, "offload-auto-confirm")
        E2e.waitFor("the room asked for is not kept") { Offload.room(context) == 5 }
        E2e.shotBoth("52-offload-by-itself")
        assertEquals("a photo no other machine holds went", 0, runBlocking { Offload.byItself(context, free = 0) { false } })
        assertTrue(photo.exists())
        Flows.click(compose, "offload-room-0")
        E2e.waitFor("it is not turned off at one touch") { Offload.room(context) == 0 }
    }

    @Test
    fun a_photo_put_back_is_whole_under_its_name_or_not_there() {
        folder.deleteRecursively()
        folder.mkdirs()
        val tree = DocumentsContract.buildTreeDocumentUri("${context.packageName}.e2edocs", "Camera")
        val top = DocumentsContract.buildDocumentUriUsingTree(tree, "Camera")
        val source = File(context.cacheDir, "e2e-back").apply { writeBytes(ByteArray(300_000) { it.toByte() }) }
        val place = { runCatching { PhoneFolder.place(context, tree, top, "a.jpg", source) } }

        File(folder, ".full").createNewFile()
        assertTrue("a phone that is full took a photo", place().isFailure)
        assertEquals("a cut photo is left for the next walk", listOf(".full"), folder.list()!!.toList())
        File(folder, ".full").delete()
        // The application was killed while it wrote.
        File(folder, ".a.jpg.part").writeText("cut")
        place().getOrThrow()
        assertEquals("what a killed run left is still there", listOf("a.jpg"), folder.list()!!.toList())
        assertTrue("the photo put back is not the one sent", File(folder, "a.jpg").readBytes().contentEquals(source.readBytes()))
        runBlocking { PhoneFolder.place(context, tree, top, "notes.", source) }
        assertEquals("a last dot is lost", setOf("a.jpg", "notes."), folder.list()!!.toSet())
    }

    @Test
    fun two_photos_of_one_name_are_shared_as_two() {
        Flows.createAccount(compose, Flows.freshName())
        val files = listOf("Camera", "Camera (2)").map { from ->
            val file = File(context.cacheDir, "e2e-one").apply { writeText(from) }
            Native.put("Phone/$from/IMG_0001.jpg", file.absolutePath)
            Known("Phone/$from/IMG_0001.jpg", file.length(), 0, true, null)
        }
        val shared = runBlocking { files.map { Account.openable(context, it) } }
        assertEquals("one photo is sent twice, and the other never", listOf("Camera", "Camera (2)"), shared.map { it.readText() })
        assertEquals(listOf("IMG_0001.jpg", "IMG_0001.jpg"), shared.map { it.name })
    }

    @Test
    fun a_photo_changed_since_it_was_read_is_not_deleted_and_the_previews_go_with_the_account() {
        val photo = onePhoto()
        val asked = listed().copy(onPhone = "Camera/${photo.name}")
        val uri = requireNotNull(asked.original(context))
        val stamp = requireNotNull(PhoneFolder.stamp(context, uri))
        photo.appendText("edited")
        assertFalse("a photo edited since it was proved was deleted", Offload.remove(context, asked, stamp))
        assertTrue(photo.exists())
        val now = requireNotNull(PhoneFolder.stamp(context, uri))
        assertTrue("a photo proved and unchanged stayed", Offload.remove(context, asked, now))
        assertFalse(photo.exists())

        val previews = File(Vault.home(context), "previews").apply { mkdirs() }
        File(previews, "small").writeText("picture")
        Thumbs.forget(context)
        assertFalse("the previews outlive the session", previews.exists())
    }
}
