package fr.ngas.itsanas

import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/**
 * What another application writes into the account ([Documents]). It writes a file of ours,
 * which goes into the account once it is closed: a save cut short changes nothing there.
 *
 * Closed, it is this phone's to keep: the other application believes it saved. So it waits
 * beside the account, until the account has it; a process ended, an account full or closed
 * only put it off, and the person is told. Each save is `ID.part`, what is written, and a
 * note that says the path it is for, whose ending says where it is:
 * [OPEN] while the application writes, [CLOSED] once it is to go in, [LOOSE] when nobody
 * says whether the application is done.
 */
internal object Saving {
    private const val CONTENT = ".part"
    private const val OPEN = ".open"
    private const val CLOSED = ".path"
    private const val LOOSE = ".loose"
    private const val TOLD = ".told"

    /** How long a file nobody closed is left still before it goes in as it is, and looked at after. */
    private const val CLOSING_NANOS = 1_000_000_000L
    private const val STILL_MS = 30_000L
    private const val LOOKS = 20

    /** A save still waiting after this long may be older than what the account has now. */
    private const val OLD_MS = 60_000L

    /** One at a time, a rename and a delete too: each must find the others whole. */
    private val turn = Mutex()

    /** Paths given to an application that has not written there yet, and when. */
    private val promised = ConcurrentHashMap<String, Long>()

    /** The saves of this process, by their id: what others left is taken up by [resume]. */
    private val mine: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /** Held while notes change hands: a file closed as it is renamed must have one name. */
    private val notes = Any()

    private val closing by lazy { Handler(HandlerThread("saving").apply { start() }.looper) }

    /** In the account's own folder, so that it goes with it. */
    fun dir(context: Context) = File(Vault.home(context), "saving")

    /**
     * One save: its [note], what it is for, the date the account's file had when it was begun, and
     * the date of the content up to which the account has it already, 0 for nothing.
     */
    private class Item(val note: File, val path: String, val base: Long, val had: Long) {
        val content = File(note.path.substringBeforeLast('.') + CONTENT)
        val at: Long = note.lastModified()
    }

    private fun item(note: File): Item? {
        val said = runCatching { note.readText() }.getOrNull().orEmpty()
        val path = said.substringAfter('\n', "")
        val dates = said.substringBefore('\n').split(' ').map { it.toLongOrNull() ?: 0 }
        return if (path.isEmpty()) null else Item(note, path, dates[0], dates.getOrElse(1) { 0 })
    }

    private fun items(context: Context, vararg states: String): List<Item> = dir(context).listFiles().orEmpty()
        .filter { note -> states.any { note.name.endsWith(it) } }
        .mapNotNull(::item)
        .filter { it.content.exists() }
        .sortedBy { it.at }

    private fun fresh(context: Context): String {
        val name = UUID.randomUUID().toString()
        mine += name
        return File(dir(context).also { it.mkdirs() }, name).path
    }

    /** Written whole and to the disk, then under its name: half a note would lose what it speaks of. */
    private fun write(note: File, path: String, base: Long, had: Long = 0) {
        val whole = File(note.path + ".new")
        FileOutputStream(whole).use {
            it.write("$base $had\n$path".toByteArray())
            it.fd.sync()
        }
        if (!whole.renameTo(note)) throw IOException(note.name)
    }

    /** What waits to be the file [path], the last closed. */
    fun waiting(context: Context, path: String): File? = items(context, CLOSED).lastOrNull { it.path == path }?.content

    /**
     * What waits to be the file [path], once a writer that has just closed it was heard: the word of
     * it comes a moment after the close, and an application reads back what it saved at once.
     */
    fun justClosed(context: Context, path: String): File? {
        val until = System.nanoTime() + CLOSING_NANOS
        while (items(context, OPEN).any { it.path == path } && System.nanoTime() < until) Thread.sleep(20)
        return waiting(context, path)
    }

    /** When [path] was given to an application that writes there next. */
    fun promised(path: String): Long? = promised[path]

    /** A path for a new file, which nothing has nor was promised: two saved at once are two files. */
    fun free(context: Context, folder: String, name: String): String = synchronized(promised) {
        val taken = items(context, OPEN, CLOSED, LOOSE).map { it.path.lowercase() } + promised.keys.map { it.lowercase() }
        val dot = name.lastIndexOf('.').takeIf { it > 0 } ?: name.length
        val names = sequenceOf(name) + generateSequence(2) { it + 1 }.map { "${name.substring(0, dot)} ($it)${name.substring(dot)}" }
        names.map { Native.freePath(folder, it) }.first { it.lowercase() !in taken }
            .also { promised[it] = System.currentTimeMillis() }
    }

    private fun inAccount(path: String): Known? = Answers.files(Native.fileAt(path)).firstOrNull()

    /** A descriptor to write [path] with, its content there first unless [mode] begins it again. */
    fun begin(context: Context, path: String, mode: String): ParcelFileDescriptor {
        val id = fresh(context)
        val content = File(id + CONTENT)
        val note = File(id + OPEN)
        try {
            val now = inAccount(path)
            content.createNewFile()
            // Before a byte is written: on a full disk it is refused here, and not once it was believed
            // saved. Before the content is fetched too: deleted or renamed meanwhile, the note says so.
            write(note, path, now?.modifiedUnix ?: 0)
            if ('t' !in mode && mode != "w") {
                val waits = waiting(context, path)
                val whole = File("$id.new")
                if (waits != null) waits.copyTo(whole, overwrite = true) else if (now != null) Native.get(path, whole.absolutePath)
                if (whole.exists() && !whole.renameTo(content)) throw IOException(path)
                synchronized(notes) {
                    val item = item(note) ?: throw IOException(context.getString(R.string.outside_not_there))
                    // The account's own content: left as it is, it is no save.
                    write(note, item.path, item.base, content.lastModified())
                }
            }
            val before = stamp(content)
            return ParcelFileDescriptor.open(content, ParcelFileDescriptor.parseMode(mode), closing) { error ->
                when {
                    error is ParcelFileDescriptor.FileDescriptorDetachedException -> watch(context, note)
                    // The other application ended while it wrote: half a file is none.
                    error != null -> drop(note)
                    // Opened to be changed and only read.
                    mode.startsWith("rw") && now != null && before == stamp(content) -> drop(note)
                    else -> close(context, note)
                }
            }
        } catch (error: Exception) {
            drop(note)
            if (error is IOException) throw IllegalStateException(error.message)
            throw error
        }
    }

    /**
     * [files] of ours, with no other copy, into [folder]: how many the account has now. One that
     * could not go in waits here as any other save, and is said.
     */
    suspend fun take(context: Context, files: List<File>, folder: String): Int = withContext(Dispatchers.IO) {
        val given = files.mapNotNull { file ->
            val path = free(context, folder, file.name)
            try {
                path.takeIf { hold(context, file, path) }
            } finally {
                promised.remove(path)
            }
        }
        Passes.outlast { carryNow(context) }
        given.count { waiting(context, it) == null }
    }

    /** [file] waits here to be [path]; false when another took it meanwhile. */
    private fun hold(context: Context, file: File, path: String): Boolean = synchronized(notes) {
        if (!file.exists()) return false
        FileInputStream(file).use { it.fd.sync() }
        val id = fresh(context)
        val note = File(id + CLOSED)
        // The note first: a full disk refuses it while the photo is still where it was, and
        // content with no note is what a crash left, which goes.
        write(note, path, 0)
        if (!file.renameTo(File(id + CONTENT))) {
            note.delete()
            throw IOException(file.name)
        }
        true
    }

    private fun stamp(content: File) = content.lastModified() to content.length()

    private fun drop(note: File) {
        val id = note.path.substringBeforeLast('.')
        // The note first: content with no note is what a crash left, and is not taken for a save.
        listOf(OPEN, CLOSED, LOOSE, TOLD, CONTENT).forEach { File(id + it).delete() }
    }

    /** [note]'s save is whole. Its note is gone when the file was deleted, or the account, meanwhile. */
    private fun close(context: Context, note: File) = synchronized(notes) {
        val item = item(note) ?: return@synchronized drop(note)
        runCatching { FileInputStream(item.content).use { it.fd.sync() } }
        note.setLastModified(System.currentTimeMillis())
        // Fails when it went in the instant before. Nothing is written here, so a full disk does not refuse it.
        if (!note.renameTo(File(note.path.removeSuffix(OPEN) + CLOSED))) return@synchronized
        promised.remove(item.path)
        Outside.changed(context, Place(item.path, folder = false).parent)
        Passes.outliving.launch { carry(context) }
        Unit
    }

    /**
     * A descriptor the application took for itself: nobody says when it is done with it. What it
     * wrote goes in, a copy of it, each time it has been still a while, and it is let go of
     * once it has been still for long.
     */
    private fun watch(context: Context, open: File) {
        val note = File(open.path.substringBeforeLast('.') + LOOSE)
        if (open != note && !open.renameTo(note)) return drop(open)
        Passes.outliving.launch {
            val content = File(note.path.removeSuffix(LOOSE) + CONTENT)
            var seen = stamp(content)
            // The account's own content, or what went in already: only what is written next is a save.
            var put = seen.takeIf { it.first <= (item(note)?.had ?: 0) }
            var looks = 0
            while (looks < LOOKS && note.exists()) {
                delay(STILL_MS)
                val now = stamp(content)
                if (now != seen) looks = 0 else looks++
                if (now == seen && now != put && runCatching { copyIn(context, note) }.isSuccess) put = now
                seen = now
            }
            if (put == seen) drop(note)
        }
    }

    private fun copyIn(context: Context, note: File) {
        val content = item(note)?.content ?: return
        val id = fresh(context)
        val copy = File(id + OPEN)
        // Read before the copy: what is written during it is not in it.
        val had = content.lastModified()
        try {
            content.copyTo(File(id + CONTENT))
            synchronized(notes) {
                // Renamed or deleted while it was copied, so is the copy.
                val item = item(note) ?: return drop(copy)
                write(copy, item.path, item.base)
                write(note, item.path, item.base, had)
                close(context, copy)
            }
        } catch (full: Exception) {
            drop(copy)
            throw full
        }
    }

    /** Put what waits into the account, and have it leave at once. */
    suspend fun carry(context: Context) = Passes.outlast {
        if (carryNow(context) > 0) Background.now(context)
    }

    /** Put what waits into the account; how many went in. Each is said once when it does not, and tried again. */
    suspend fun carryNow(context: Context): Int = turn.withLock { carried(context) }

    private suspend fun carried(context: Context): Int {
        val waiting = items(context, CLOSED)
        if (waiting.isEmpty()) return 0
        if (Passes.opened(context) != null) {
            refused(context, waiting, context.getString(R.string.outside_locked))
            return 0
        }
        var went = 0
        // Of several saves of one file, the last is what the person has.
        for ((_, saves) in waiting.groupBy { it.path }) {
            val item = saves.last()
            var place = item.path
            try {
                place = place(context, item, saves.minOf { it.base })
                Native.put(place, item.content.absolutePath)
                saves.forEach { drop(it.note) }
                Outside.changed(context, Place(item.path, folder = false).parent)
                went++
            } catch (error: NativeException) {
                refused(context, listOf(item), error.message.orEmpty())
            } finally {
                if (place != item.path) promised.remove(place)
            }
        }
        return went
    }

    /** Where [item] goes: beside what the account has there, when that came while a save was put off. */
    private fun place(context: Context, item: Item, base: Long): String {
        if (System.currentTimeMillis() - item.at < OLD_MS) return item.path
        val now = inAccount(item.path) ?: return item.path
        val place = Place(item.path, folder = false)
        return if (now.modifiedUnix != base) free(context, place.parent, place.name) else item.path
    }

    private fun refused(context: Context, items: List<Item>, why: String) {
        for (item in items) {
            val told = File(item.note.path.substringBeforeLast('.') + TOLD)
            if (!told.exists() && Notices.unsaved(context, item.path.substringAfterLast('/'), why)) runCatching { told.createNewFile() }
        }
    }

    /** Say what waits, as the account is closed on it. */
    fun warn(context: Context, why: String) = refused(context, items(context, CLOSED), why)

    /**
     * What a process that ended left. A save closed goes in. One that was not may still be written
     * by its application, or be half of a file: it is watched as [LOOSE], and goes beside
     * what the account has, never over it.
     */
    fun resume(context: Context) {
        Passes.outliving.launch {
            takeUp(context)
            runCatching { leftByCamera(context) }
            carry(context)
        }
    }

    /** Photos taken that no screen came back for. One just written is the camera's still. */
    internal suspend fun leftByCamera(context: Context) {
        val left = Camera.taken(context).filter { System.currentTimeMillis() - it.lastModified() > OLD_MS }
        if (left.isNotEmpty() && Passes.opened(context) == null) take(context, left, Camera.into(context))
    }

    internal suspend fun takeUp(context: Context) {
        val left = dir(context).listFiles().orEmpty().filter { it.name.substringBefore('.') !in mine }
        val noted = left.filter { it.name.endsWith(CONTENT).not() }.map { it.name.substringBeforeLast('.') }.toSet()
        for (file in left) {
            when {
                file.name.endsWith(".new") -> file.delete()
                file.name.endsWith(CLOSED) && !File(file.path.removeSuffix(CLOSED) + CONTENT).exists() -> file.delete()
                file.name.endsWith(CONTENT) && file.name.removeSuffix(CONTENT) !in noted -> file.delete()
                file.name.endsWith(OPEN) || file.name.endsWith(LOOSE) -> {
                    val content = File(file.path.substringBeforeLast('.') + CONTENT)
                    val isIn = content.lastModified() <= (item(file)?.had ?: 0)
                    if (isIn && file.name.endsWith(LOOSE)) {
                        // Whoever took the descriptor may hold it still.
                        mine += file.name.substringBefore('.')
                        watch(context, file)
                    } else if (content.length() == 0L || isIn) drop(file) else unfinished(context, file)
                }
            }
        }
    }

    /** [note]'s file, whose end nobody saw, under a name of its own once the account is open. */
    private suspend fun unfinished(context: Context, note: File) {
        if (Passes.opened(context) != null) return
        runCatching {
            val item = item(note) ?: return
            val place = Place(item.path, folder = false)
            val open = File(note.path.substringBeforeLast('.') + OPEN)
            // A whole save of that name may wait too: half a file takes no name another has.
            val isFree = inAccount(item.path) == null &&
                items(context, OPEN, CLOSED, LOOSE).none { it.path == item.path && it.content != item.content }
            write(open, if (isFree) item.path else free(context, place.parent, place.name), 0)
            if (note != open) note.delete()
            mine += note.name.substringBefore('.')
            watch(context, open)
        }
    }

    /** [from] takes the name [to], what waits to be there with it: a save is often a new file renamed over the old. */
    suspend fun rename(context: Context, from: Place, to: Place) = turn.withLock {
        carried(context)
        val held = items(context, OPEN, CLOSED, LOOSE).filter { isOf(it.path, from) }
        val given = promised.keys.filter { isOf(it, from) }
        if (from.folder || inAccount(from.path) != null || held.isEmpty() && given.isEmpty()) {
            Native.rename(from.path, to.path)
        } else if (inAccount(to.path) != null || waiting(context, to.path) != null) {
            throw IllegalStateException(context.getString(R.string.outside_not_there))
        }
        val named = { path: String -> to.path + path.removePrefix(from.path) }
        synchronized(notes) {
            items(context, OPEN, CLOSED, LOOSE).filter { isOf(it.path, from) }.forEach { save ->
                write(save.note, named(save.path), save.base, save.had)
                save.note.setLastModified(save.at)
            }
        }
        given.forEach { path -> promised.remove(path)?.let { promised[named(path)] = it } }
    }

    private fun isOf(path: String, place: Place) = path == place.path || Place(path, folder = false).isIn(place)

    /** [place] to the trash, and nothing still to be written brings it back. */
    suspend fun delete(context: Context, place: Place) = turn.withLock {
        val held = items(context, OPEN, CLOSED, LOOSE).filter { isOf(it.path, place) }
        val given = promised.keys.filter { isOf(it, place) }
        if (place.folder || inAccount(place.path) != null || held.isEmpty() && given.isEmpty()) {
            Native.trashPutFromOutside(place.path, place.folder)
        }
        given.forEach(promised::remove)
        synchronized(notes) {
            items(context, OPEN, CLOSED, LOOSE).filter { isOf(it.path, place) }.forEach { drop(it.note) }
        }
    }

    /** The account is removed: nothing of it stays in clear. */
    fun forget(context: Context) {
        promised.clear()
        dir(context).deleteRecursively()
    }
}
