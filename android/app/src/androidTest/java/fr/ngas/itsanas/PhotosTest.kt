package fr.ngas.itsanas

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import android.media.ExifInterface
import android.os.ParcelFileDescriptor
import androidx.activity.compose.setContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipeLeft
import androidx.test.espresso.Espresso.closeSoftKeyboard
import androidx.test.espresso.Espresso.pressBack
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** The Photos screen, one photo on the whole screen, and the search of the Files screen. */
@RunWith(AndroidJUnit4::class)
class PhotosTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val context get() = E2e.context
    private val thumbs get() = File(Vault.home(context), "thumbs")

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /** A picture that looks like one: a sky over a ground, and a sun. */
    private fun jpeg(seed: Int, width: Int = 1600, height: Int = 1200): File {
        val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val hue = seed * 47 % 360f
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        fun color(shift: Float, value: Float) = android.graphics.Color.HSVToColor(floatArrayOf((hue + shift) % 360, 0.45f, value))
        val canvas = Canvas(picture)
        paint.shader = LinearGradient(0f, 0f, 0f, height * 0.7f, color(0f, 0.55f), color(40f, 0.98f), Shader.TileMode.CLAMP)
        canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), paint)
        paint.shader = null
        paint.color = color(60f, 1f)
        canvas.drawCircle(width * (0.2f + seed % 6 * 0.12f), height * 0.45f, height * 0.12f, paint)
        paint.color = color(180f, 0.35f)
        canvas.drawOval(-width * 0.3f, height * 0.6f, width * 1.4f, height * 1.6f, paint)
        return File(context.cacheDir, "e2e-photo.jpg").apply {
            outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 85, it) }
        }
    }

    private fun put(path: String, file: File) = Native.put(path, file.absolutePath)

    private fun text(name: String) = File(context.cacheDir, "e2e-words").apply { writeText(name) }

    /** A film of this very screen: the emulator makes a real one. */
    private fun film(): File {
        val shell = InstrumentationRegistry.getInstrumentation().uiAutomation
        val recording = shell.executeShellCommand("screenrecord --time-limit 4 --size 720x1280 /data/local/tmp/e2e-film.mp4")
        // A screen that does not move is a film of one frame, without a length.
        for (night in listOf("yes", "no", "yes", "no")) {
            E2e.pause(700)
            E2e.shell("cmd uimode night $night")
        }
        ParcelFileDescriptor.AutoCloseInputStream(recording).use { it.readBytes() }
        val fd = shell.executeShellCommand("cat /data/local/tmp/e2e-film.mp4")
        return File(context.cacheDir, "e2e-film.mp4").apply {
            ParcelFileDescriptor.AutoCloseInputStream(fd).use { input -> outputStream().use { input.copyTo(it) } }
        }
    }

    private fun count(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().size

    /** Seen, not only there: the pager also holds the photo after this one, off the screen. */
    private fun onScreen(text: String): Boolean {
        val nodes = compose.onAllNodesWithText(text)
        return nodes.fetchSemanticsNodes().indices.any { nodes[it].isDisplayed() }
    }

    private fun name() = Flows.textOf(compose, "photo-name")

    /** A library a person knows: the account's photos by month, one tap from the whole screen. */
    @Test
    fun the_photos_are_shown_by_month_opened_and_their_thumbnails_go_with_the_account() {
        Flows.createAccount(compose, Flows.freshName())
        for (n in 1..23) {
            val month = if (n > 14) "202605" else if (n > 6) "202604" else "202512"
            put("Phone/Camera/IMG_$month${"%02d".format(n)}_1015${"%02d".format(n)}.jpg", jpeg(n, if (n % 5 == 0) 900 else 1600))
        }
        val whole = jpeg(40).readBytes()
        val cut = File(context.cacheDir, "e2e-cut.jpg").apply { writeBytes(whole.copyOf(whole.size / 3)) }
        put("Phone/Camera/IMG_20260529_101500.jpg", cut)
        put("Phone/Camera/IMG_20260528_101500.jpg", text("no picture at all"))
        put("Phone/Camera/VID_20260530_101500.mp4", film())
        put("Phone/notes.txt", text("not a photo"))

        Flows.click(compose, "view-photos")
        // As many as the screen shows: a small one has twelve, and the end is a scroll away.
        fun allDrawn() = count("photo-drawn") >= 9 && count("photo-drawn") + count("photo-undrawn") == count("photo-cell")
        E2e.waitFor("the photos of the account are not drawn") { allDrawn() }
        assertEquals("26 photos and videos", Flows.textOf(compose, "photos-count"))
        E2e.waitFor("a photo that cannot be drawn has no placeholder, or took the others with it") { count("photo-undrawn") == 2 }
        val film = Photos.read(Native.photos(0)).photos.first()
        assertTrue("the film is not told from a photo", film.film)
        E2e.waitFor("the film shows no frame") { Thumbs.ready(film) != null }
        assertTrue("the months are not named", compose.onAllNodesWithText("May 2026").fetchSemanticsNodes().isNotEmpty())
        // Three months and 26 photos: the last is the 29th, after the days of other years when there are any.
        val shelves = if (Photos.read(Native.photos(0)).shelf.isEmpty()) 0 else 1
        compose.onNodeWithTag("photos-grid").performScrollToIndex(28 + shelves)
        E2e.waitFor("the oldest photos are not drawn") { allDrawn() }
        assertTrue("the oldest month is not named", compose.onAllNodesWithText("December 2025").fetchSemanticsNodes().isNotEmpty())
        compose.onNodeWithTag("photos-grid").performScrollToIndex(0)
        E2e.waitFor("the newest photos are not drawn again") { allDrawn() && count("photo-undrawn") == 2 }
        assertTrue("no thumbnail is kept", thumbs.list()!!.size >= 15)
        assertTrue("a thumbnail is kept in clear", thumbs.listFiles()!!.none { BitmapFactory.decodeFile(it.path) != null })
        assertEquals("a photo was left in clear in the cache", 0, File(context.cacheDir, "opened").list()?.size ?: 0)
        E2e.shotPhotos("60-photos")

        compose.onAllNodesWithTag("photo-cell")[0].performClick()
        E2e.waitFor("the film has no way to be played") { count("photo-play") == 1 && count("photo-whole") >= 1 }
        E2e.pause(500)
        compose.onNodeWithTag("photo-play").assertIsDisplayed()
        E2e.shot("61-film")
        compose.onNodeWithTag("photo-view").performTouchInput { swipeLeft() }
        E2e.waitFor("a photo cut short is not said to be one") {
            compose.onAllNodesWithText(Flows.string(R.string.photo_undrawable)).fetchSemanticsNodes().isNotEmpty()
        }
        E2e.pause(500)
        assertTrue("a photo that cannot be shown is a black screen", onScreen(Flows.string(R.string.photo_undrawable)))
        E2e.shot("61-photo-undrawable")
        Flows.click(compose, "photo-back")
        Flows.waitNoTag(compose, "photo-view", "the arrow does not leave the photo")

        // The first is the film, the two after cannot be drawn: the fourth.
        compose.onAllNodesWithTag("photo-cell")[3].performClick()
        E2e.waitFor("a photo tapped is not shown whole") { count("photo-whole") >= 1 }
        E2e.pause(500)
        assertEquals("IMG_20260523_101523.jpg", name())
        E2e.shot("61-photo-whole")
        compose.onNodeWithTag("photo-view").performTouchInput { swipeLeft() }
        E2e.waitFor("a swipe did not go to the next photo") { name() == "IMG_20260522_101522.jpg" && count("photo-whole") >= 1 }

        compose.onAllNodesWithTag("photo-zoom").onFirst().performTouchInput {
            val (near, far) = Offset(width * 0.08f, 0f) to Offset(width * 0.4f, 0f)
            pinch(center - near, center - far, center + near, center + far)
        }
        E2e.pause(500)
        E2e.shot("62-photo-zoomed")
        compose.onNodeWithTag("photo-view").performTouchInput { swipeLeft() }
        E2e.pause(1000)
        assertEquals("a finger that moves a photo seen closer went to the next one", "IMG_20260522_101522.jpg", name())
        compose.onAllNodesWithTag("photo-zoom").onFirst().performTouchInput { doubleClick() }
        E2e.pause(500)

        Flows.click(compose, "photo-details")
        Flows.waitTag(compose, "photo-details-body", "Details says nothing")
        E2e.shotPhotos("63-photo-details")
        compose.onAllNodesWithText(Flows.string(R.string.close)).onFirst().performClick()
        Flows.click(compose, "photo-delete")
        Flows.waitTag(compose, "delete-confirm", "Delete asked nothing")
        Flows.click(compose, "delete-confirm")
        E2e.waitFor("the photo deleted is still shown") { name() == "IMG_20260521_101521.jpg" }
        assertTrue("the delete did not go to the trash", Native.trashList().contains("IMG_20260522_101522.jpg"))
        Flows.click(compose, "photo-back")
        E2e.waitFor("the deleted photo is still counted") { Flows.textOf(compose, "photos-count").startsWith("25 ") }

        Flows.click(compose, "view-files")
        Flows.waitTag(compose, "files-add", "Files did not come back")
        Flows.lock(compose)
        E2e.waitFor("signing out left the thumbnails of the account on the phone") { !thumbs.exists() }
    }

    /** Who has photos sees them on opening; who chose the files sees the files. */
    @Test
    fun the_application_opens_on_the_photos_until_told_otherwise() {
        Flows.createAccount(compose, Flows.freshName())
        put("IMG_20260504_101500.jpg", jpeg(3))
        // Where the screen draws: written from the test's thread, the frame came
        // on it too, and the screen's back button refused it (2026-12-24, once).
        val forget = { E2e.instrumentation.runOnMainSync { HomeView.now = null } }
        forget()
        E2e.reopen()
        Flows.waitTag(compose, "photos-grid", "an account with photos opens on a list of names", 60)
        Flows.click(compose, "view-files")
        Flows.waitTag(compose, "files-add", "Files did not open")
        forget()
        E2e.reopen()
        Flows.waitTag(compose, "files-add", "the view the person chose was forgotten", 60)
    }

    /** Photos other machines have: seen as such, and said in plain words when none answers. */
    @Test
    fun a_photo_that_is_elsewhere_says_so_and_asks_again() {
        Flows.createAccount(compose, Flows.freshName())
        for (n in 1..9) put("Phone/Camera/IMG_202605${10 + n}_101500.jpg", jpeg(n))
        val here = Photos.read(Native.photos(0))
        val mixed = here.photos.mapIndexed { n, photo ->
            if (n % 3 != 1) photo else photo.copy(path = "laptop/${photo.name}", where = Photo.Where.ELSEWHERE, key = "%024x".format(n))
        }
        E2e.scenario!!.onActivity { activity ->
            activity.setContent {
                ITSaNASTheme {
                    PhotosScreen(Library(mixed, here.months, false), {}, androidx.compose.foundation.lazy.grid.rememberLazyGridState(), {}, {}) {}
                }
            }
        }
        E2e.waitFor("the photos that are elsewhere are not told from the others") {
            count("photo-elsewhere") == 3 && count("photo-drawn") == 6
        }
        E2e.shotPhotos("64-photos-elsewhere")
        compose.onAllNodesWithTag("photo-cell")[1].performClick()
        val expected = Flows.string(R.string.photo_unreached)
        E2e.waitFor("a photo no machine serves is not said in plain words") {
            compose.onAllNodesWithText(expected).fetchSemanticsNodes().isNotEmpty()
        }
        E2e.pause(500)
        assertTrue("a photo no machine serves is a black screen", onScreen(expected))
        E2e.shot("65-photo-unreached")
        assertTrue("no way to try again", Flows.enabled(compose, "photo-fetch"))
        // The next one is here, and drawn as if nothing had happened.
        compose.onNodeWithTag("photo-view").performTouchInput { swipeLeft() }
        E2e.waitFor("the photo after one that is elsewhere is not drawn") { count("photo-whole") >= 1 }
        pressBack()
        Flows.waitNoTag(compose, "photo-view", "Back does not leave the photo")
    }

    /** The film of a Live Photo is said before the photos are: a gallery with one never opened. */
    @Test
    fun a_live_photo_is_one_photo_with_its_film() {
        Flows.createAccount(compose, Flows.freshName())
        Native.put("Phone/Camera/IMG_0001.jpg", jpeg(3).absolutePath)
        Native.put("Phone/Camera/IMG_0001.MOV", jpeg(4).absolutePath)
        val photo = Photos.read(Native.photos(0)).photos.single()
        assertEquals(listOf("Phone/Camera/IMG_0001.jpg", "Phone/Camera/IMG_0001.MOV"), photo.paths)
    }

    /** Twenty thousand photos: read at once, and the last one as near as the first. */
    @Test
    fun a_library_of_twenty_thousand_photos_is_read_and_scrolled_to_its_end() {
        val rows = (0 until 20_000).joinToString(",") { n ->
            """["Phone/Camera/IMG_${100_000 - n}.jpg",3145728,${1_780_000_000L - n * 7200L},0,0,"${"%024x".format(n)}"]"""
        }
        val months = (0 until 200).joinToString(",") { n -> "[${(2026 - n / 12) * 100 + 12 - n % 12},100]" }
        val answer = """{"photos":[$rows],"months":[$months],"complete":true}"""
        val start = System.nanoTime()
        val library = Photos.read(answer)
        android.util.Log.i("e2e", "20000 photos: ${answer.length} characters read in ${(System.nanoTime() - start) / 1_000_000} ms")
        assertEquals(20_000, library.photos.size)
        assertEquals(Month(201005, 19_900, 100), library.months.last())
        E2e.scenario!!.onActivity { activity ->
            activity.setContent {
                ITSaNASTheme {
                    PhotosScreen(library, {}, androidx.compose.foundation.lazy.grid.rememberLazyGridState(), {}, {}) {}
                }
            }
        }
        Flows.waitTag(compose, "photos-grid", "a large library is not shown")
        compose.onNodeWithTag("photos-grid").performScrollToIndex(20_199)
        E2e.waitFor("the end of a large library cannot be reached") {
            compose.onAllNodesWithTag("photo-cell").fetchSemanticsNodes().any { node ->
                node.config.any { it.value.toString().contains("IMG_80001.jpg") }
            }
        }
    }

    /** A photo whose sealed copy went stays in the phone's own library: read there, nothing fetched. */
    @Test
    fun a_photo_the_account_let_go_of_is_drawn_from_the_phones_own_library() {
        Flows.createAccount(compose, Flows.freshName())
        val trip = File(context.cacheDir, "e2e-tree/Camera/trip").apply { deleteRecursively(); mkdirs() }
        jpeg(5).copyTo(File(trip, "a.jpg"))
        val tree = android.provider.DocumentsContract.buildTreeDocumentUri("${context.packageName}.e2edocs", "Camera")
        kotlinx.coroutines.runBlocking {
            PhoneFolder.choose(context, tree)
            // Not in the account at all: whatever is drawn comes from the folder.
            val photo = Photo("Phone/Camera/trip/a.jpg", 1, 0, Photo.Where.LIBRARY, false, "0".repeat(24), "Camera/trip/a.jpg")
            assertEquals(256, Pictures.square(context, photo, 256).width)
            assertEquals(1600, Pictures.whole(context, photo, 4096).width)
            assertEquals(File(trip, "a.jpg").length(), Account.openable(context, photo.known).length())
            assertEquals("a folder this phone does not send was read", null, photo.copy(onPhone = "Other/a.jpg").original(context))
        }
    }

    /** A phone held upright writes a photo lying down, and how it was held beside it. */
    @Test
    fun a_photo_is_drawn_the_way_the_phone_was_held() {
        Flows.createAccount(compose, Flows.freshName())
        val lying = jpeg(4)
        ExifInterface(lying.path).apply {
            setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
            saveAttributes()
        }
        put("upright.jpg", lying)
        val photo = Photos.read(Native.photos(0)).photos.single()
        val whole = Pictures.whole(context, photo, 800)
        assertEquals("the photo lies on its side", 600 to 800, whole.width to whole.height)
        val square = Pictures.square(context, photo, 256)
        assertEquals(256 to 256, square.width to square.height)
        // The ground is at the left of a picture turned a quarter, the sky at its right.
        fun light(x: Int) = android.graphics.Color.luminance(square.getPixel(x, 128))
        assertTrue("the square is not the photo upright", light(4) < light(200))
    }

    /** One field: accents and case ignored, words in any order, the row like any file's. */
    @Test
    fun a_file_is_found_by_its_words_whatever_its_accents() {
        Flows.createAccount(compose, Flows.freshName())
        for (path in listOf("Vacances/Été à la mer.txt", "Vacances/hiver.txt", "rapport d'activité.pdf")) put(path, text(path))
        Flows.click(compose, "view-photos")
        Flows.waitTag(compose, "photos-empty", "an account with no photo says nothing")
        E2e.shotPhotos("66-photos-empty")
        Flows.click(compose, "view-files")
        Flows.waitTag(compose, "files-search", "there is no search")
        E2e.shotPhotos("67-files-with-search")
        compose.onNodeWithTag("files-search").performTextInput("MER ete")
        E2e.waitFor("a name with accents is not found without them") {
            compose.onAllNodesWithText("Été à la mer.txt").fetchSemanticsNodes().size == 1 && count("file-row") == 1
        }
        assertEquals("1 found", Flows.textOf(compose, "search-said"))
        E2e.shotPhotos("68-search")
        compose.onNodeWithTag("files-search").performTextClearance()
        compose.onNodeWithTag("files-search").performTextInput("neige")
        E2e.waitFor("a search that finds nothing says nothing") {
            Flows.has(compose, "search-said") && Flows.textOf(compose, "search-said") == Flows.string(R.string.search_none)
        }
        Flows.click(compose, "search-clear")
        // The keyboard is still open, over the last rows of a small screen.
        closeSoftKeyboard()
        E2e.waitFor("clearing the search did not bring the folder back") { count("folder-row") == 1 && count("file-row") == 1 }
    }
}
