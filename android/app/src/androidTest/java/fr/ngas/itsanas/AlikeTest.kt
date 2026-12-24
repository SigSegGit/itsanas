package fr.ngas.itsanas

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.math.BigInteger
import java.util.Random

/** Photos that look alike: the look the phone takes, and the screen that sorts them. */
@RunWith(AndroidJUnit4::class)
class AlikeTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val context get() = E2e.context

    @Before fun before() = E2e.begin(compose)

    @After fun after() = E2e.end()

    /** A scene of its own for each [seed], moved by [shift] pixels. */
    private fun scene(seed: Long, shift: Float = 0f): Bitmap {
        val random = Random(seed)
        val picture = Bitmap.createBitmap(1200, 1200, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(picture)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        fun color() = Color.rgb(random.nextInt(256), random.nextInt(256), random.nextInt(256))
        canvas.drawColor(color())
        repeat(24) {
            paint.color = color()
            canvas.drawCircle(random.nextFloat() * 1200 + shift, random.nextFloat() * 1200, 80 + random.nextFloat() * 220, paint)
        }
        return picture
    }

    private fun jpeg(picture: Bitmap, quality: Int): File = File(context.cacheDir, "e2e-alike.jpg").apply {
        outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, quality, it) }
    }

    private fun apart(a: String, b: String) = BigInteger(a, 16).xor(BigInteger(b, 16)).bitCount()

    @Test
    fun one_picture_saved_smaller_keeps_its_look_and_two_scenes_do_not_share_one() {
        for (seed in 1L..6L) {
            val picture = scene(seed)
            val look = Alike.look(picture)
            assertEquals(32, look.length)
            val file = jpeg(Bitmap.createScaledBitmap(picture, 300, 300, true), 40)
            val again = Alike.look(BitmapFactory.decodeFile(file.path))
            assertTrue("the same picture saved again is ${apart(look, again)} bits away", apart(look, again) <= 6)
            val other = apart(look, Alike.look(scene(seed + 100)))
            assertTrue("two scenes are only $other bits apart", other > 16)
        }
        val black = Alike.look(Bitmap.createBitmap(256, 256, Bitmap.Config.ARGB_8888))
        assertEquals("a black picture has a look", 0, BigInteger(black, 16).bitCount())
    }

    @Test
    fun photos_alike_are_shown_together_and_the_ones_let_go_reach_the_trash() {
        Flows.createAccount(compose, Flows.freshName())
        fun put(name: String, file: File) = Native.put("Phone/Camera/$name", file.absolutePath)
        put("IMG_20260101_120000.jpg", jpeg(scene(1), 95))
        put("IMG_20260101_120030.jpg", jpeg(scene(1, shift = 6f), 80))
        put("IMG_20260301_120000.jpg", jpeg(scene(2), 95))
        put("IMG_20260501_120000.jpg", jpeg(scene(2), 30))
        put("IMG_20260601_120000.jpg", jpeg(scene(3), 90))

        fun count(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().size
        fun open() {
            Flows.click(compose, "view-photos")
            Flows.click(compose, "photos-menu")
            Flows.click(compose, "photos-alike")
        }
        open()
        E2e.waitFor("the photos alike are not shown in two groups") { count("alike-group") == 2 && count("alike-looking") == 0 }
        assertEquals("a photo like no other is shown", 4, count("alike-photo"))
        E2e.shotBoth("52-alike")

        compose.onAllNodesWithTag("alike-keep")[0].performClick()
        E2e.waitFor("a group kept whole is still shown") { count("alike-group") == 1 }
        Flows.click(compose, "alike-delete")
        Flows.click(compose, "delete-confirm")
        Flows.waitTag(compose, "alike-none", "the group sorted is still shown", 60)
        val left = kotlinx.coroutines.runBlocking { Photos.library() }.photos.map { it.name }
        assertEquals("one photo and one only had to go: $left", 4, left.size)

        Flows.click(compose, "alike-back")
        open()
        Flows.waitTag(compose, "alike-none", "a group kept whole came back")
    }
}
