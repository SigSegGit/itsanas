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
    /** The three seconds around it, of a Live Photo: a film of its own in the account. */
    val moving: Known? = null,
    /** The copies shared albums hold of it, at other paths. */
    val also: List<String> = emptyList(),
) {
    /** Where a photo can be read from now. */
    enum class Where { ELSEWHERE, STORE, LIBRARY }

    val name: String get() = path.substringAfterLast('/')

    val known: Known get() = Known(path, size, taken, where == Where.STORE, onPhone)

    /** Every file it is made of: what deleting it deletes. */
    val paths: List<String> get() = listOfNotNull(path, moving?.path) + also

    /** The same photo with [film] as its moving part, which has its date. */
    fun with(film: Known) = copy(moving = film.copy(modifiedUnix = taken))

    /** The original in the phone's own library, when it is there and its folder still answers. */
    fun original(context: Context): Uri? = onPhone?.let { PhoneFolder.original(context, it) }
}

/** The photos of one month, `202612`, from [first] on in [Library.photos]. */
data class Month(val id: Int, val first: Int, val count: Int)

/** Every photo of the account, the newest first, and what the person looks at them by. */
class Library(
    val photos: List<Photo>,
    val months: List<Month>,
    val complete: Boolean,
    val shelf: List<Shelf> = emptyList(),
) {
    val favourites: Set<String> =
        shelf.firstOrNull { it.id == Albums.FAVOURITES }?.photos?.mapTo(HashSet()) { photos[it].path } ?: emptySet()

    /** The photos of [shelf] alone, by month too. */
    fun of(shelf: Shelf): Library {
        val chosen = shelf.photos.map { photos[it] }
        val utc = java.util.GregorianCalendar(TimeZone.getTimeZone("UTC"))
        val months = chosen.groupingBy {
            utc.timeInMillis = it.taken * 1000
            utc.get(java.util.Calendar.YEAR) * 100 + utc.get(java.util.Calendar.MONTH) + 1
        }.eachCount()
        var first = 0
        val named = months.map { (id, count) -> Month(id, first, count).also { first += count } }
        return Library(chosen, named, complete)
    }
}

object Photos {
    /** The whole library, read from the answer as it goes: it is a few megabytes for a large one. */
    suspend fun library(): Library = withContext(Dispatchers.IO) {
        val offset = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L
        read(Native.photos(offset))
    }

    /** Photos given without their library. */
    internal fun rows(rows: org.json.JSONArray): List<Photo> = read("{\"photos\":$rows}").photos

    internal fun read(answer: String): Library {
        val photos = ArrayList<Photo>()
        val months = ArrayList<Month>()
        val memories = ArrayList<Shelf>()
        val albums = ArrayList<Shelf>()
        // By the photo's place, which may be read before the photos.
        val moving = ArrayList<Pair<Int, Known>>()
        val also = ArrayList<Pair<Int, List<String>>>()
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
                    "memories" -> each(json) {
                        json.beginArray()
                        val years = json.nextInt()
                        memories.add(Shelf(Shelf.YEARS + years, "", years, places(json)))
                        json.endArray()
                    }
                    "albums" -> each(json) {
                        json.beginArray()
                        val album = Shelf(json.nextString(), json.nextString(), 0, places(json))
                        albums.add(if (json.hasNext()) shared(album, json) else album)
                        json.endArray()
                    }
                    "moving" -> each(json) {
                        json.beginArray()
                        moving.add(json.nextInt() to Known(json.nextString(), json.nextLong(), 0, json.nextInt() == 1, null))
                        json.endArray()
                    }
                    "also" -> each(json) {
                        json.beginArray()
                        val at = json.nextInt()
                        val paths = ArrayList<String>()
                        each(json) { paths.add(json.nextString()) }
                        also.add(at to paths)
                        json.endArray()
                    }
                    "complete" -> complete = json.nextBoolean()
                    else -> json.skipValue()
                }
            }
            json.endObject()
        }
        for ((at, film) in moving) photos[at] = photos[at].with(film)
        for ((at, paths) in also) photos[at] = photos[at].copy(also = paths)
        return Library(photos, months, complete, memories + albums)
    }

    private fun each(json: JsonReader, row: () -> Unit) {
        json.beginArray()
        while (json.hasNext()) row()
        json.endArray()
    }

    /** [album] with who it is shared with: `{"with":[{...}],"add":true}`. */
    private fun shared(album: Shelf, json: JsonReader): Shelf {
        val with = ArrayList<Shelf.With>()
        var add = true
        json.beginObject()
        while (json.hasNext()) when (json.nextName()) {
            "with" -> each(json) {
                var one = Shelf.With("", "", gives = true, mayEdit = false)
                json.beginObject()
                while (json.hasNext()) when (json.nextName()) {
                    "id" -> one = one.copy(id = json.nextString())
                    "name" -> one = one.copy(name = json.nextString())
                    "gives" -> one = one.copy(gives = json.nextBoolean())
                    "may_edit" -> one = one.copy(mayEdit = json.nextBoolean())
                    else -> json.skipValue()
                }
                json.endObject()
                with.add(one)
            }
            "add" -> add = json.nextBoolean()
            else -> json.skipValue()
        }
        json.endObject()
        return album.copy(with = with, add = add)
    }

    private fun places(json: JsonReader): List<Int> {
        val places = ArrayList<Int>()
        each(json) { places.add(json.nextInt()) }
        return places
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
}
