package fr.ngas.itsanas

import android.app.NotificationManager
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Build
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.percentOffset
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.espresso.Espresso.closeSoftKeyboard
import androidx.test.espresso.Espresso.pressBack
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

/**
 * An album or a few files shared with another account, and what is said of a machine gone
 * quiet. Named to run after PermissionsTest, which needs notifications still refused.
 */
@RunWith(AndroidJUnit4::class)
class SharedAlbumTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /**
     * A photo of some weeks ago. A day written here comes back once a year among "these
     * days, a year ago", one shelf more than the test counts (CI, 2026-12-29).
     */
    private fun photo(shade: Int): String {
        val day = Calendar.getInstance().apply { add(Calendar.DAY_OF_YEAR, -40 - shade) }
        val name = "IMG_${SimpleDateFormat("yyyyMMdd", Locale.ROOT).format(day.time)}_120000.jpg"
        val picture = Bitmap.createBitmap(200, 200, Bitmap.Config.ARGB_8888)
        picture.eraseColor(Color.HSVToColor(floatArrayOf(shade * 60f, 0.5f, 0.8f)))
        val file = File(E2e.context.cacheDir, "e2e-member.jpg")
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        Native.put("Phone/Camera/$name", file.absolutePath)
        return name
    }

    private fun count(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().size

    private fun shares() = JSONObject(Native.shared("""{"do":"list"}""")).getJSONArray("shares")

    /**
     * The photos stay one each in the gallery though the shared album holds a second name of
     * them, and stopping leaves the album as it was.
     */
    @Test
    fun an_album_and_a_file_are_shared_with_another_account_by_its_name() {
        val friend = Flows.freshName()
        Flows.createAccount(compose, friend)
        E2e.relaunch()
        Flows.createAccount(compose, Flows.freshName())
        val shared = photo(1)
        photo(2)
        val paths = JSONArray(listOf("Phone/Camera/$shared"))
        Native.album(JSONObject().put("do", "create").put("name", "Lisbon").put("paths", paths).toString())

        Flows.click(compose, "view-photos")
        E2e.waitFor("the album is not on the shelf") { count("photos-shelf") == 1 }
        compose.onAllNodesWithTag("photos-shelf")[0].performClick()
        Flows.click(compose, "album-menu")
        Flows.click(compose, "album-share")
        Flows.type(compose, "give-name", friend)
        closeSoftKeyboard()
        Flows.click(compose, "give-add")
        E2e.shotPhotos("60-give-album")
        Flows.click(compose, "give-yes")
        Flows.waitTag(compose, "album-with", "the album does not say who it is shared with", 60)
        assertEquals("Shared with $friend, who can add photos.", Flows.textOf(compose, "album-with"))
        E2e.shotPhotos("61-album-shared")
        val seen = runBlocking { Photos.library() }
        assertEquals("a photo of a shared album is shown twice", 2, seen.photos.size)
        val copy = "Albums/Lisbon/$shared"
        assertTrue("deleting the photo leaves its copy in the album", copy in seen.photos.flatMap { it.paths })

        Flows.click(compose, "album-menu")
        Flows.click(compose, "album-stop")
        Flows.waitNoTag(compose, "album-with", "the album is still said to be shared")
        E2e.waitFor("the photos left the album with the share") { count("photo-cell") == 1 }
        pressBack()

        // A file chosen in the list, to the same person.
        val note = File(E2e.context.cacheDir, "e2e-paper.txt").apply { writeText("a paper") }
        Native.put("paper.txt", note.absolutePath)
        Flows.click(compose, "view-files")
        Flows.waitTag(compose, "file-row", "the file is not listed")
        compose.onAllNodesWithTag("file-row")[0].performTouchInput { longClick(percentOffset(0.1f, 0.5f)) }
        Flows.waitTag(compose, "files-more-chosen", "one file chosen offers no menu", 10)
        Flows.click(compose, "files-more-chosen")
        Flows.waitTag(compose, "files-send-chosen", "a file chosen cannot be sent to a member", 10)
        Flows.click(compose, "files-send-chosen")
        Flows.type(compose, "give-name", friend)
        closeSoftKeyboard()
        Flows.click(compose, "give-yes")
        E2e.waitFor("the file was not offered", 60) { shares().length() == 1 }
        assertEquals("Sent/$friend/paper", shares().getJSONObject(0).getString("folder"))
    }

    /** Quiet, one for each kind, and nothing at all when nothing is new. */
    @Test
    fun a_machine_gone_quiet_and_an_offer_are_each_a_quiet_notification() {
        if (Build.VERSION.SDK_INT >= 33) {
            E2e.shell("pm grant ${E2e.context.packageName} android.permission.POST_NOTIFICATIONS")
        }
        val manager = E2e.context.getSystemService(NotificationManager::class.java)
        fun shown() = manager.activeNotifications.map { it.id }.toSet()
        Notices.silent(E2e.context, emptyList())
        Notices.offered(E2e.context, emptyList())
        assertTrue("a notification with nothing to say", shown().none { it == Notices.SILENT || it == Notices.OFFERED })

        Notices.silent(E2e.context, listOf("pi"))
        Notices.offered(E2e.context, listOf(Offer("aa", "alice", "Lisbon")))
        E2e.waitFor("a machine gone quiet or an offer is not said") {
            shown().containsAll(setOf(Notices.SILENT, Notices.OFFERED))
        }
        for (one in manager.activeNotifications.filter { it.id in setOf(Notices.SILENT, Notices.OFFERED) }) {
            val channel = manager.getNotificationChannel(one.notification.channelId)
            assertEquals("it rings", NotificationManager.IMPORTANCE_LOW, channel.importance)
        }
    }

    /** The lines of the Files screen come from the same answer as a computer's. */
    @Test
    fun the_status_names_the_machines_gone_quiet_and_those_resting() {
        Flows.createAccount(compose, Flows.freshName())
        val status = JSONObject(Native.status())
        assertEquals("a new account has machines missing", 0, Answers.status(status.toString()).unseen.size)
        status.put("unseen", JSONArray("""[["pi",126000]]""")).put("resting", JSONArray("""["old"]""")).put("unread", 3)
        val read = Answers.status(status.toString())
        assertEquals(listOf("pi" to 126_000L), read.unseen)
        assertEquals(listOf("old"), read.resting)
        assertEquals(3L, read.unread)
        assertTrue("nothing is wrong, and the screen says so", !Flows.has(compose, "unseen") && !Flows.has(compose, "resting"))
    }
}
