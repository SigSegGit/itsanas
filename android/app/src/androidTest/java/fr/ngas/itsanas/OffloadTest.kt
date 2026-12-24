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
