package fr.ngas.itsanas

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Rect
import android.media.ExifInterface
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.Build
import android.util.Size
import java.io.ByteArrayInputStream
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min

/**
 * A photo, or a frame of a film, drawn from what is on this phone and never at its full
 * size: the system's decoders are told the size wanted before they begin. Whatever a file
 * holds, the answer is a picture or an exception. No copy in clear is written.
 */
object Pictures {
    /** What the library hands over at once (`phone/photos.rs`, `MOST_READ`). */
    private const val MOST_BYTES = 64L * 1024 * 1024

    /** Past it a picture is no camera's: the decoders would take the phone's memory for it. */
    private const val MOST_PIXELS = 400_000_000L

    /** No longer than [side] on its longest side. */
    fun whole(context: Context, photo: Photo, side: Int): Bitmap = draw(context, photo, side, square = false)

    /** The middle of it, [side] by [side], held in the application's own memory. */
    fun square(context: Context, photo: Photo, side: Int): Bitmap = draw(context, photo, side, square = true)

    private fun draw(context: Context, photo: Photo, side: Int, square: Boolean): Bitmap {
        val original = photo.original(context)
        return when {
            photo.film -> frame(context, photo, original, side).let {
                if (square) ThumbnailUtils.extractThumbnail(it, side, side) else it
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.P -> decoded(
                if (original != null) {
                    ImageDecoder.createSource(context.contentResolver, original)
                } else {
                    ImageDecoder.createSource(ByteBuffer.wrap(bytes(photo)))
                },
                side,
                square,
            )
            else -> before28(original?.let { read(context, it) } ?: bytes(photo), side, square)
        }
    }

    private fun bytes(photo: Photo): ByteArray {
        if (photo.size > MOST_BYTES) throw IOException("${photo.name} is too large to draw")
        return Native.readPart(photo.path, 0, photo.size.toInt())
    }

    private fun read(context: Context, original: Uri): ByteArray =
        context.contentResolver.openInputStream(original)!!.use { input ->
            val out = java.io.ByteArrayOutputStream()
            val part = ByteArray(64 * 1024)
            while (true) {
                val got = input.read(part)
                if (got < 0) break
                out.write(part, 0, got)
                if (out.size() > MOST_BYTES) throw IOException("that photo is too large to draw")
            }
            out.toByteArray()
        }

    @androidx.annotation.RequiresApi(Build.VERSION_CODES.P)
    private fun decoded(source: ImageDecoder.Source, side: Int, square: Boolean): Bitmap =
        ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val size: Size = info.size
            if (size.width.toLong() * size.height > MOST_PIXELS) throw IOException("that photo is too large to draw")
            val (width, height) = fitted(size.width, size.height, side, square)
            decoder.setTargetSize(width, height)
            if (square) {
                val edge = min(side, min(width, height))
                val left = (width - edge) / 2
                val top = (height - edge) / 2
                decoder.crop = Rect(left, top, left + edge, top + edge)
                // It is compressed next, which a picture in the screen's memory cannot be.
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
        }

    /** The size a picture is drawn at: its short side [side] for a square, else its long one; never larger than it is. */
    internal fun fitted(width: Int, height: Int, side: Int, square: Boolean): Pair<Int, Int> {
        val from = if (square) min(width, height) else max(width, height)
        val scale = min(1.0, side.toDouble() / from.coerceAtLeast(1))
        return Pair(max(1, (width * scale).toInt()), max(1, (height * scale).toInt()))
    }

    /** Android 8, which has no [ImageDecoder] and does not turn a photo the way it was held. */
    @Suppress("DEPRECATION")
    private fun before28(bytes: ByteArray, side: Int, square: Boolean): Bitmap {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
        if (options.outWidth <= 0 || options.outHeight <= 0) throw IOException("that is no picture")
        val (width, height) = fitted(options.outWidth, options.outHeight, side, square)
        options.inJustDecodeBounds = false
        options.inSampleSize = max(1, min(options.outWidth / width, options.outHeight / height))
        val drawn = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: throw IOException("that is no picture")
        val held = runCatching {
            ExifInterface(ByteArrayInputStream(bytes)).getAttributeInt(ExifInterface.TAG_ORIENTATION, 0)
        }.getOrDefault(0)
        val turned = when (held) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> 0f
        }
        val upright = if (turned == 0f) {
            drawn
        } else {
            Bitmap.createBitmap(drawn, 0, 0, drawn.width, drawn.height, Matrix().apply { postRotate(turned) }, true)
        }
        return if (square) ThumbnailUtils.extractThumbnail(upright, side, side) else upright
    }

    /** A film held in the account, read a part at a time: a frame does not need the rest. */
    private class Held(private val photo: Photo) : MediaDataSource() {
        override fun getSize(): Long = photo.size

        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position >= photo.size || size == 0) return if (size == 0) 0 else -1
            // The decoder is another thread's: a refusal of ours must reach it as its own.
            val part = try {
                Native.readPart(photo.path, position, size)
            } catch (gone: Exception) {
                throw IOException(gone)
            }
            part.copyInto(buffer, offset)
            return if (part.isEmpty()) -1 else part.size
        }

        override fun close() = Unit
    }

    private fun frame(context: Context, photo: Photo, original: Uri?, side: Int): Bitmap {
        val film = MediaMetadataRetriever()
        try {
            if (original != null) film.setDataSource(context, original) else film.setDataSource(Held(photo))
            val frame = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
                film.getScaledFrameAtTime(-1, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, side * 2, side * 2)
            } else {
                film.frameAtTime
            }
            return frame ?: throw IOException("no frame of ${photo.name} could be drawn")
        } finally {
            film.release()
        }
    }
}
