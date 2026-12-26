package fr.ngas.itsanas

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.TimeZone

/** Photos that look alike: the phone looks at each small picture, `phone/alike.rs` compares. */
object Alike {
    /** Looks are kept by this many: the screen may be left in the middle of thousands. */
    private const val BATCH = 100

    /** The squares a small picture is read as, on a side, and one more to compare the last with. */
    private const val SIDE = 8

    /** What two squares differ by at least, of 255: a sky's own noise says nothing. */
    private const val SOME = 3

    /** The groups, the photo to keep first in each, and those yet to be looked at. */
    class Found(val groups: List<List<Photo>>, val unseen: List<Photo>)

    suspend fun find(): Found = withContext(Dispatchers.IO) {
        val answer = JSONObject(Native.alike(TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L))
        val groups = answer.getJSONArray("groups")
        val moving = answer.getJSONObject("moving")
        Found(
            (0 until groups.length()).map { at ->
                Photos.rows(groups.getJSONArray(at)).map { photo ->
                    val film = moving.optJSONArray(photo.path) ?: return@map photo
                    photo.with(Known(film.getString(0), film.getLong(1), 0, film.getInt(2) == 1, null))
                }
            },
            Photos.rows(answer.getJSONArray("unseen")),
        )
    }

    /** Look at each of [photos], saying how many are done. */
    suspend fun look(context: Context, photos: List<Photo>, told: (Int) -> Unit) = withContext(Dispatchers.IO) {
        var done = 0
        for (batch in photos.chunked(BATCH)) {
            val looks = JSONObject()
            for (photo in batch) {
                ensureActive()
                // One that cannot be drawn is noted too, or it is tried at every visit.
                looks.put(photo.key, Thumbs.of(context, photo)?.let(::look).orEmpty())
                told(++done)
            }
            Native.alikeLooked(looks.toString())
        }
    }

    suspend fun keep(group: List<Photo>) = withContext(Dispatchers.IO) {
        Native.alikeKeep(JSONArray(group.map { it.key }).toString())
    }

    /**
     * 128 bits of [picture], in 32 hexadecimal digits: of its squares, which are lighter than
     * the one on their right, then than the one below. The same picture smaller, or saved
     * again, has nearly the same.
     */
    fun look(picture: Bitmap): String {
        val squares = SIDE + 1
        val light = Array(squares) { IntArray(squares) }
        val line = IntArray(picture.width)
        for (row in 0 until squares) {
            val sums = LongArray(squares)
            val rows = picture.height * row / squares until (picture.height * (row + 1) / squares).coerceAtLeast(1)
            var lines = 0
            for (y in rows) {
                picture.getPixels(line, 0, picture.width, 0, y, picture.width, 1)
                for (x in line.indices) sums[x * squares / picture.width] += grey(line[x])
                lines++
            }
            for (column in 0 until squares) {
                val pixels = lines * (0 until picture.width).count { it * squares / picture.width == column }
                light[row][column] = (sums[column] / pixels.coerceAtLeast(1)).toInt()
            }
        }
        val bits = StringBuilder()
        for (row in 0 until SIDE) for (column in 0 until SIDE) bits.append(if (light[row][column] > light[row][column + 1] + SOME) '1' else '0')
        for (row in 0 until SIDE) for (column in 0 until SIDE) bits.append(if (light[row][column] > light[row + 1][column] + SOME) '1' else '0')
        return bits.chunked(4).joinToString("") { it.toInt(2).toString(16) }
    }

    private fun grey(color: Int): Long =
        (Color.red(color) * 299L + Color.green(color) * 587L + Color.blue(color) * 114L) / 1000
}
