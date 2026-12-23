package fr.ngas.itsanas

import android.content.Context
import android.net.Uri
import android.util.JsonReader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.StringReader
import java.util.TimeZone

/**
 * One photo or film of the account. Which files are, their order and their dates are
 * the library's (`gallery.rs`, `phone/photos.rs`); this is its answer, a row each.
 */
data class Photo(
    val path: String,
    val size: Long,
    /** Seconds since 1970 on the person's own clock: shown as UTC, it reads as it was there. */
    val taken: Long,
    val where: Where,
    val film: Boolean,
    /** The name of its thumbnail: of its content, so an edited photo has another. */
    val key: String,
    /** Where it is in the folders this phone sends, when [where] is [Where.LIBRARY]. */
    val onPhone: String?,
) {
    /** Where a photo can be read from now. */
    enum class Where { ELSEWHERE, STORE, LIBRARY }

    val name: String get() = path.substringAfterLast('/')

    val known: Known get() = Known(path, size, taken, where == Where.STORE)

    /** The original in the phone's own library, when it is there and its folder still answers. */
    fun original(context: Context): Uri? = onPhone?.let { PhoneFolder.original(context, it) }
}

/** The photos of one month, `202612`, from [first] on in [Library.photos]. */
data class Month(val id: Int, val first: Int, val count: Int)

/** Every photo of the account, the newest first. */
class Library(val photos: List<Photo>, val months: List<Month>, val complete: Boolean)

object Photos {
    /** The whole library, read from the answer as it goes: it is a few megabytes for a large one. */
    suspend fun library(): Library = withContext(Dispatchers.IO) {
        val offset = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L
        read(Native.photos(offset))
    }

    internal fun read(answer: String): Library {
        val photos = ArrayList<Photo>()
        val months = ArrayList<Month>()
        var complete = true
        JsonReader(StringReader(answer)).use { json ->
            json.beginObject()
            while (json.hasNext()) {
                when (json.nextName()) {
                    "photos" -> each(json) { photos.add(photo(json)) }
                    "months" -> each(json) {
                        json.beginArray()
                        val id = json.nextInt()
                        val first = months.lastOrNull()?.let { it.first + it.count } ?: 0
                        months.add(Month(id, first, json.nextInt()))
                        json.endArray()
                    }
                    "complete" -> complete = json.nextBoolean()
                    else -> json.skipValue()
                }
            }
            json.endObject()
        }
        return Library(photos, months, complete)
    }

    private fun each(json: JsonReader, row: () -> Unit) {
        json.beginArray()
        while (json.hasNext()) row()
        json.endArray()
    }

    private fun photo(json: JsonReader): Photo {
        json.beginArray()
        val photo = Photo(
            path = json.nextString(),
            size = json.nextLong(),
            taken = json.nextLong(),
            where = when (json.nextInt()) {
                1 -> Photo.Where.STORE
                2 -> Photo.Where.LIBRARY
                else -> Photo.Where.ELSEWHERE
            },
            film = json.nextInt() == 1,
            key = json.nextString(),
            onPhone = if (json.hasNext()) json.nextString() else null,
        )
        json.endArray()
        return photo
    }

    /** Have [photo] on this phone, from another machine: the answer is the photo as it then is. */
    suspend fun fetch(photo: Photo): Photo = withContext(fetching) {
        Native.bringHere(photo.path)
        photo.copy(where = Photo.Where.STORE)
    }

    /** A person swiping through what is elsewhere asks for one after another. */
    private val fetching = Dispatchers.IO.limitedParallelism(2)

    /** [photo] as a file another application can open: the original's copy, or the account's. */
    suspend fun openable(context: Context, photo: Photo): File = withContext(Dispatchers.IO) {
        photo.original(context)?.let { original ->
            Account.clearOpened(context, olderThanMillis = 24 * 60 * 60 * 1000L)
            val copy = File(File(context.cacheDir, "opened").also { it.mkdirs() }, photo.name)
            val copied = runCatching {
                context.contentResolver.openInputStream(original)!!.use { input ->
                    copy.outputStream().use { input.copyTo(it) }
                }
            }
            if (copied.isSuccess) return@withContext copy
            copy.delete()
        }
        Account.openable(context, photo.known)
    }
}
