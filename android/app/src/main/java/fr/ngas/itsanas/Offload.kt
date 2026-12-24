package fr.ngas.itsanas

import android.content.Context
import android.provider.DocumentsContract
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.TimeZone

/**
 * Free the phone: photos leave its own folders once two other machines prove, at that
 * moment, that they hold them whole (`phone/offload.rs`). Only the reading and the delete
 * are here, because only the application holds the system's permission.
 */
object Offload {
    /** What one question to the other machines is about: so few that little is asked twice. */
    private const val BATCH_FILES = 32
    private const val BATCH_BYTES = 512L * 1024 * 1024

    /** How old a photo has to be to go, in months; 0 is any. */
    val AGES = listOf(12, 6, 1, 0)

    /** The photos that may go, and those that will once other machines hold them. */
    class Candidates(val photos: List<Photo>, val waiting: Int) {
        val bytes: Long = photos.sumOf { it.size }
    }

    /**
     * Where the work stands. [kept] could not go: [unreached] when too few machines
     * answered, else changed, or not proved whole by two of them.
     */
    data class Freeing(
        val running: Boolean = false,
        val done: Int = 0,
        val total: Int = 0,
        val freed: Int = 0,
        val bytes: Long = 0,
        val kept: Int = 0,
        val unreached: Boolean = false,
        val failure: String? = null,
    )

    private val state = MutableStateFlow(Freeing())
    val freeing: StateFlow<Freeing> = state

    @Volatile
    private var stopped = false

    fun stop() {
        stopped = true
    }

    /** The end was read: the screen starts over. */
    fun seen() {
        if (!state.value.running) state.value = Freeing()
    }

    suspend fun candidates(months: Int): Candidates = withContext(Dispatchers.IO) {
        val offset = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L
        val before = java.util.Calendar.getInstance().apply { add(java.util.Calendar.MONTH, -months) }
        val answer = Native.offloadCandidates(offset, before.timeInMillis / 1000 + offset)
        Candidates(Photos.read(answer).photos, JSONObject(answer).getInt("waiting"))
    }

    /** The folders of [photos] the system lets this application read and not write. */
    fun lockedFolders(context: Context, photos: List<Photo>): List<String> {
        val named = photos.mapNotNull { it.onPhone?.substringBefore('/') }.toSet()
        return PhoneFolder.folders(context).filter { it.name in named && !PhoneFolder.writable(context, it.tree) }.map { it.name }
    }

    /**
     * Where [photo] goes back in the folder of this phone it came from; null when it came from
     * none, or is there. The account's own copy says nothing of that: one looked at is fetched.
     */
    fun home(context: Context, photo: Photo): String? {
        val path = photo.path.removePrefix("Phone/")
        if (path == photo.path || photo.where == Photo.Where.LIBRARY) return null
        if (PhoneFolder.folders(context).none { it.name == path.substringBefore('/') }) return null
        val there = runCatching { PhoneFolder.original(context, path)?.let { PhoneFolder.stamp(context, it) } }.getOrNull()
        return path.takeIf { there == null }
    }

    /** Outlives the screen that asked; [freeing] says how far it is and how it ended. */
    fun start(context: Context, photos: List<Photo>) {
        val app = context.applicationContext
        if (state.value.running) return
        stopped = false
        state.value = Freeing(running = true, total = photos.size)
        Passes.outliving.launch {
            val failure = runCatching { Passes.outlast { free(app, photos) } }.exceptionOrNull()
            state.value = state.value.copy(running = false, failure = failure?.let { it.message ?: it.toString() })
        }
    }

    private suspend fun free(context: Context, photos: List<Photo>) {
        val left = ArrayDeque(photos)
        while (left.isNotEmpty() && !stopped) {
            val batch = ArrayList<Photo>()
            var bytes = 0L
            while (left.isNotEmpty() && batch.size < BATCH_FILES && (batch.isEmpty() || bytes + left.first().size <= BATCH_BYTES)) {
                bytes += left.first().size
                batch.add(left.removeFirst())
            }
            // Not beside a copy of the folders: it would list what goes.
            val machines = PhoneFolder.alone { freeBatch(context, batch) }
            // Nobody to ask: the next ones would each wait for the same machines.
            if (machines == 0) {
                state.value = state.value.let { it.copy(kept = it.kept + left.size, done = it.total) }
                break
            }
        }
    }

    /** Free what can be of [batch]; how many machines answered, null when none had to be asked. */
    private suspend fun freeBatch(context: Context, batch: List<Photo>): Int? {
        val read = HashMap<String, Pair<Photo, Pair<Long, Long>>>()
        for (photo in batch) {
            if (stopped) break
            // Its small picture first: nothing here could make it afterwards.
            runCatching { Thumbs.of(context, photo) }
            readWhole(context, photo)?.let { read[photo.path] = photo to it }
        }
        // What was read is dropped: the next run reads it again.
        if (stopped) return null
        val answer = JSONObject(Native.offloadProve())
        val proved = answer.getJSONArray("proved")
        val machines = if (answer.isNull("machines")) null else answer.getInt("machines")
        val gone = JSONArray()
        var bytes = 0L
        try {
            for (index in 0 until proved.length()) {
                if (stopped) break
                val (photo, stamp) = read[proved.getString(index)] ?: continue
                if (remove(context, photo, stamp)) {
                    gone.put(photo.path)
                    bytes += photo.size
                }
            }
        } finally {
            if (gone.length() > 0) Native.offloadDone(gone.toString())
        }
        state.value = state.value.let {
            it.copy(
                done = it.done + batch.size,
                freed = it.freed + gone.length(),
                bytes = it.bytes + bytes,
                // Stopped, nothing kept the others here but the person.
                kept = it.kept + if (stopped) 0 else batch.size - gone.length(),
                unreached = it.unreached || (machines != null && machines < 2),
            )
        }
        return machines
    }

    /** Have the library read the original; its stamp, or null when it is not to go. */
    private fun readWhole(context: Context, photo: Photo): Pair<Long, Long>? = try {
        val uri = photo.original(context) ?: throw IOException("${photo.name} is in no folder")
        val before = PhoneFolder.stamp(context, uri)
        context.contentResolver.openInputStream(uri).use { Native.offloadRead(photo.path, requireNotNull(it)) }
        before?.takeIf { it.first == photo.size && PhoneFolder.stamp(context, uri) == it }
    } catch (error: Exception) {
        null
    }

    /** Take [photo] out of its folder, unless it changed since it was read as [stamp]. */
    internal fun remove(context: Context, photo: Photo, stamp: Pair<Long, Long>): Boolean = try {
        val uri = photo.original(context)
        uri != null && PhoneFolder.stamp(context, uri) == stamp &&
            DocumentsContract.deleteDocument(context.contentResolver, uri)
    } catch (error: Exception) {
        false
    }
}
