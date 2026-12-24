package fr.ngas.itsanas

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.espresso.Espresso.closeSoftKeyboard
import androidx.test.espresso.Espresso.pressBack
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

/** Photos chosen together, albums, favourites, and these days in other years. */
@RunWith(AndroidJUnit4::class)
class AlbumsTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    private fun photo(shade: Int, yearsAgo: Int, daysAgo: Int) {
        val day = Calendar.getInstance().apply {
            add(Calendar.YEAR, -yearsAgo)
            add(Calendar.DAY_OF_YEAR, -daysAgo)
        }
        val name = SimpleDateFormat("yyyyMMdd", Locale.ROOT).format(day.time)
        val picture = Bitmap.createBitmap(400, 400, Bitmap.Config.ARGB_8888)
        picture.eraseColor(Color.HSVToColor(floatArrayOf(shade * 60f, 0.5f, 0.8f)))
        val file = File(E2e.context.cacheDir, "e2e-album.jpg")
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        Native.put("Phone/Camera/IMG_${name}_12000$shade.jpg", file.absolutePath)
    }

    private fun count(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().size

    private fun shelves() = runBlocking { Photos.library() }.shelf.map { (it.name.ifEmpty { it.id }) to it.photos.size }

    @Test
    fun photos_chosen_go_into_an_album_and_the_same_days_of_last_year_are_shown() {
        Flows.createAccount(compose, Flows.freshName())
        photo(0, 0, 40)
        photo(1, 0, 41)
        photo(2, 0, 42)
        photo(3, 1, 0)
        Flows.click(compose, "view-photos")
        E2e.waitFor("the photos are not shown") { count("photo-cell") == 4 }
        assertEquals(listOf("years:1" to 1), shelves())
        E2e.waitFor("last year is not shown") { count("photos-shelf") == 1 }

        compose.onAllNodesWithTag("photo-cell")[0].performTouchInput { longClick() }
        Flows.waitTag(compose, "picked-count", "a long press chooses nothing")
        compose.onAllNodesWithTag("photo-cell")[1].performClick()
        E2e.waitFor("a second photo is not chosen") { Flows.textOf(compose, "picked-count") == "2" }
        E2e.shotPhotos("53-photos-picked")
        Flows.click(compose, "picked-album")
        compose.onNodeWithTag("album-name").performTextInput("Lisbon")
        closeSoftKeyboard()
        Flows.click(compose, "album-create")
        E2e.waitFor("the album is not on the shelf") { count("photos-shelf") == 2 }
        assertEquals(listOf("years:1" to 1, "Lisbon" to 2), shelves())

        // One of its photos among the favourites, from the whole screen.
        compose.onAllNodesWithTag("photo-cell")[0].performClick()
        Flows.click(compose, "photo-star")
        Flows.waitTag(compose, "photo-unstar", "the photo is not a favourite")
        pressBack()
        E2e.waitFor("the favourites are not on the shelf") { count("photos-shelf") == 3 }
        E2e.shotPhotos("54-albums")

        compose.onAllNodesWithTag("photos-shelf")[2].performClick()
        E2e.waitFor("the album does not show its two photos alone") { count("photo-cell") == 2 }
        assertEquals("Lisbon", Flows.textOf(compose, "shelf-name"))
        E2e.shotPhotos("55-album")
        compose.onAllNodesWithTag("photo-cell")[1].performTouchInput { longClick() }
        Flows.click(compose, "picked-out")
        E2e.waitFor("the photo is still in the album") { count("photo-cell") == 1 }

        Flows.click(compose, "album-menu")
        Flows.click(compose, "album-delete")
        E2e.waitFor("the album is still on the shelf, or took its photos with it") {
            count("photos-shelf") == 2 && count("photo-cell") == 4
        }
        assertEquals(listOf("years:1" to 1, "favourites" to 1), shelves())
    }
}
