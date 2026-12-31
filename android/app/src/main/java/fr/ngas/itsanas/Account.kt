package fr.ngas.itsanas

import android.content.Context
import android.net.Uri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.security.MessageDigest

/**
 * The account, as the screens see it.
 *
 * Everything here runs off the main thread and turns the core's JSON into
 * ordinary Kotlin values. No screen calls [Native] directly: the rule keeps the
 * "must not run on the main thread" promise in one place instead of in every
 * button handler.
 */
object Account {

    @Volatile
    var open: Boolean = false
        private set

    /** The engine is taking the node away: no pass may open it meanwhile. */
    @Volatile
    private var held = false

    /** One at a time: a pass opening the node, and the person closing it. */
    private val door = Mutex()

    /** The engine stopped the background; the node is closed by the router. */
    fun markClosed() {
        held = true
        open = false
    }

    /** The account is the person's again: a pass may open it. */
    fun release() {
        held = false
    }

    /** Whether [error] says the passphrase is not the one that opens this account. */
    fun refusedPassphrase(error: Throwable): Boolean =
        error.message.orEmpty().contains("wrong passphrase", ignoreCase = true)

    suspend fun exists(context: Context): Boolean = withContext(Dispatchers.IO) {
        Native.exists(Vault.home(context).absolutePath)
    }

    /** Unlock the node already on this phone. */
    suspend fun unlock(context: Context, passphrase: String) = withContext(Dispatchers.IO) {
        // Not beside a pass that opens or closes it, as one does right after an update.
        door.withLock {
            Native.open(Vault.home(context).absolutePath, passphrase)
            open = true
        }
        Vault.keep(context, passphrase)
    }

    suspend fun close(context: Context? = null) = withContext(Dispatchers.IO) {
        // Said first: a pass waiting at the door then finds it closed.
        context?.let {
            Vault.noteClosedByPerson(it, true)
            Background.disarm(it)
        }
        door.withLock {
            Native.close()
            Native.findOver()
            open = false
        }
        context?.let {
            clearOpened(it, olderThanMillis = 0L)
            Thumbs.forget(it)
        }
    }

    /**
     * Open again what the person left open, for background work after the
     * process died; false when they closed it.
     */
    suspend fun reopen(context: Context, passphrase: String): Boolean = withContext(Dispatchers.IO) {
        door.withLock {
            if (held || Vault.closedByPerson(context)) {
                false
            } else {
                Native.open(Vault.home(context).absolutePath, passphrase)
                open = true
                true
            }
        }
    }

    /**
     * The plaintext copies made to open a file. They sit in the cache, outside
     * the vault, so they are not kept: emptied when older than a day at each open,
     * start and pass, and at Lock and logout altogether.
     */
    const val OPENED_KEPT_MS = 24 * 60 * 60 * 1000L

    fun clearOpened(context: Context, olderThanMillis: Long) {
        val cutoff = System.currentTimeMillis() - olderThanMillis
        File(context.cacheDir, "opened").listFiles()?.forEach {
            if (it.lastModified() <= cutoff) it.deleteRecursively()
        }
    }

    suspend fun level(folder: String): Level = withContext(Dispatchers.IO) {
        Answers.level(Native.listAt(folder))
    }

    /** Every file in [folder] and below it. */
    suspend fun below(folder: String): List<Known> = withContext(Dispatchers.IO) {
        Answers.files(Native.list()).filter { it.path.startsWith("$folder/") }
    }

    suspend fun find(asked: String, again: Boolean): Found = withContext(Dispatchers.IO) {
        val answer = Native.find(asked, again)
        Found(Answers.files(answer), org.json.JSONObject(answer).getInt("found"))
    }

    suspend fun recent(): List<Known> = withContext(Dispatchers.IO) { Answers.files(Native.recent()) }

    /** Make the folder [path], empty until a file is in it; the path it has. */
    suspend fun newFolder(path: String): String = withContext(Dispatchers.IO) {
        org.json.JSONObject(Native.newFolder(path)).getString("path")
    }

    suspend fun always(path: String, on: Boolean) {
        withContext(Dispatchers.IO) { Native.always(path, on) }
    }

    suspend fun status(): Status = withContext(Dispatchers.IO) {
        Answers.status(Native.status())
    }

    /**
     * A round now. Past [limitSeconds], above zero, no machine is begun; past
     * [sendSeconds], nothing more is sent. `cut` in the answer says some is left.
     */
    suspend fun syncNow(metadataOnly: Boolean, limitSeconds: Long = 0, sendSeconds: Long = limitSeconds): String =
        withContext(Dispatchers.IO) { Native.sync(metadataOnly, limitSeconds, sendSeconds) }

    /**
     * Fetch a file and hand back something another application can open.
     *
     * Written into `cache/opened`, not into the node's own directory: this copy
     * is for the viewer the person is about to pick, it is theirs to keep for
     * as long as the system lets it, and losing it costs one download rather
     * than anything from the account.
     */
    suspend fun openable(context: Context, file: Known): File = withContext(Dispatchers.IO) {
        clearOpened(context, OPENED_KEPT_MS)
        // A folder for each path: two photos shared together may have one name.
        val apart = MessageDigest.getInstance("SHA-256").digest(file.path.toByteArray()).take(8)
        val out = File(context.cacheDir, "opened/" + apart.joinToString("") { "%02x".format(it) })
        out.mkdirs()
        out.setLastModified(System.currentTimeMillis())
        val destination = File(out, file.name)
        // The phone's own original first: nothing to fetch, and it opens with no machine up.
        file.onPhone?.let { PhoneFolder.original(context, it) }?.let { original ->
            val copied = runCatching {
                context.contentResolver.openInputStream(original)!!.use { input ->
                    destination.outputStream().use { input.copyTo(it) }
                }
            }
            if (copied.isSuccess) return@withContext destination
            destination.delete()
        }
        Native.get(file.path, destination.absolutePath)
        destination
    }

    /** What a copy leaves free: a phone with none left stops more than this application. */
    private const val ROOM_LEFT = 200L * 1024 * 1024

    /**
     * Put a document the person picked into the account.
     *
     * Copied through the cache first because the core reads a path and a
     * `content://` URI is not one. The copy is deleted straight after: a phone
     * short of room should not end up holding every file twice because of how
     * this application talks to itself.
     */
    suspend fun add(context: Context, uri: Uri, name: String, folder: String) =
        withContext(Dispatchers.IO) {
            val single = oneName(name)
            val path = if (folder.isBlank()) single else "$folder/$single"
            // Of its own: two files of one name, shared and picked at once, are two copies.
            val copy = File.createTempFile("add", null, File(context.cacheDir, "staged").also { it.mkdirs() })
            try {
                context.contentResolver.openInputStream(uri).use { input ->
                    requireNotNull(input) { "that file could not be read" }
                    // What another application gives may have no end.
                    val most = copy.usableSpace - ROOM_LEFT
                    copy.outputStream().use { out -> Updater.copyAtMost(input, out, most) }
                }
                // The app may be left meanwhile: the pass that follows waits for it.
                Passes.outlast { Native.put(path, copy.absolutePath) }
            } finally {
                copy.delete()
            }
        }

    /**
     * [name], or the first of "name (2)", "name (3)" nothing in [folder] has:
     * two photos shared together may both be `image.jpg`, and the second took the place of
     * the first, on every machine.
     */
    suspend fun freeName(name: String, folder: String = ""): String = withContext(Dispatchers.IO) {
        Native.freePath(folder, name).substringAfterLast('/')
    }

    /**
     * The last segment of a name another application gave, never a path: a
     * provider answering "../../shared_prefs/…" as a display name would have
     * had the copy written over this application's own files, then deleted.
     */
    fun oneName(name: String): String =
        name.substringAfterLast('/').substringAfterLast('\\').trim()
            .takeIf { it.isNotEmpty() && it != "." && it != ".." } ?: "file"

}
