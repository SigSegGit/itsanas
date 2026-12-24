package fr.ngas.itsanas

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import android.util.LruCache
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * The small pictures of the Photos screen. Made from what is on this phone only: a photo
 * that is elsewhere has none until it is opened. Kept sealed in the account's own
 * directory and bounded there by the library (`phone/thumbs.rs`, 256 MiB).
 */
object Thumbs {
    /** Their side in pixels: a quarter of a phone's width. */
    private const val SIDE = 256

    /** Three at a time: more would take the processor from the scrolling itself. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val work = Dispatchers.IO.limitedParallelism(3)

    /** The ones on the screen and around it, drawn: about a hundred and twenty. */
    private val drawn = object : LruCache<String, Bitmap>(32 * 1024) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount / 1024
    }

    /** What could not be drawn, not tried again at each pass of the screen. */
    private val undrawable = LruCache<String, Boolean>(2_000)

    /** One at a time: a picture being kept, and the account being left. */
    private val keeping = Any()

    /** The one in memory, for the first frame. */
    fun ready(photo: Photo): Bitmap? = drawn.get(photo.key)

    /** Whether [photo] was tried and is no picture this phone can draw. */
    fun fails(photo: Photo): Boolean = undrawable.get(photo.key) == true

    /** The thumbnail of [photo], made now if it is on this phone; null when there is none to show. */
    suspend fun of(context: Context, photo: Photo): Bitmap? = drawn.get(photo.key) ?: withContext(work) {
        // Scrolled past while it waited its turn.
        ensureActive()
        val picture = drawn.get(photo.key) ?: kept(photo) ?: made(context, photo)
        if (picture != null) drawn.put(photo.key, picture)
        picture
    }

    private fun kept(photo: Photo): Bitmap? = runCatching {
        Native.thumb(photo.key)?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }
    }.getOrNull()

    private fun made(context: Context, photo: Photo): Bitmap? {
        if (photo.where == Photo.Where.ELSEWHERE || fails(photo)) return null
        val picture = try {
            Pictures.square(context, photo, SIDE)
        } catch (error: Exception) {
            undrawable.put(photo.key, true)
            return null
        } catch (memory: OutOfMemoryError) {
            undrawable.put(photo.key, true)
            return null
        }
        // A disk that is full costs making it again.
        runCatching { keep(photo.key, picture) }
        return picture
    }

    private fun keep(key: String, picture: Bitmap) {
        val out = ByteArrayOutputStream()
        @Suppress("DEPRECATION")
        val format = if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
        picture.compress(format, 75, out)
        synchronized(keeping) {
            if (Account.open) Native.keepThumb(key, out.toByteArray())
        }
    }

    /** The account is left, signed out or removed: none stays, on the disk or in memory. */
    fun forget(context: Context) {
        synchronized(keeping) {
            for (kept in listOf("thumbs", "previews", "looks")) File(Vault.home(context), kept).deleteRecursively()
        }
        drawn.evictAll()
        undrawable.evictAll()
    }
}
