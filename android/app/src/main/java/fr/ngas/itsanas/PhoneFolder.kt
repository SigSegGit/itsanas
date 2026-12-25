package fr.ngas.itsanas

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.webkit.MimeTypeMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException

/**
 * The folders this phone sends to the account. Only the walk is here, because only the
 * application holds the system's permission: which files are new is the library's
 * (`phone_folder.rs`).
 */
object PhoneFolder {
    private const val PREFERENCES = "phone-folder"

    /** The one folder of 0.1.24 and before. */
    private const val TREE = "tree"
    private const val FOLDERS = "folders"
    private const val LINE = "line"

    /** One segment per batch, not per photo (issue 93), and a bounded cache meanwhile. */
    private const val BATCH_FILES = 64
    private const val BATCH_BYTES = 256L * 1024 * 1024

    /** This many unread in a row is the folder that does not answer, not a file. */
    private const val UNREAD_IN_A_ROW = 16

    /** This many batches in a row with nothing taken is an account without room. */
    private const val REFUSED_IN_A_ROW = 2

    /** Two rounds at once would both copy the files that are new. */
    private val turn = Mutex()

    /**
     * Where the copy of the folders stands, for a screen to show: a large folder takes
     * minutes, and the screen that asked for it stayed frozen until the last file
     * (field report 2026-12-06). [failure] is the last run's, once it is over.
     */
    data class Importing(val done: Int = 0, val total: Int = 0, val running: Boolean = false, val failure: String? = null)

    private val state = MutableStateFlow(Importing())
    val importing: StateFlow<Importing> = state

    /** Outlives the screen that asked: leaving it does not stop the copy. */
    private val background = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** [sync] off the screen; [importing] says how far it is and how it ended. */
    fun syncInBackground(context: Context) {
        val app = context.applicationContext
        background.launch {
            // Its failure is in [importing] already.
            runCatching { Passes.outlast { sync(app, asked = true) } }
        }
    }

    private const val OWED = "owed"

    /**
     * The folders are to be walked at the next pass that may move files: the
     * library changed, or the last walk did not end, or left something.
     */
    fun owe(context: Context) {
        again = true
        noteOwed(context, true)
    }

    /** Something asked for another walk since the one under way began. */
    @Volatile
    private var again = false

    private fun noteOwed(context: Context, owed: Boolean) {
        preferences(context).edit().putBoolean(OWED, owed).apply()
    }

    /** Some of the folders' files went in, [took] of them, and not all: what goes in still leaves now. */
    class Partly(val took: Int, cause: Exception) : IOException(cause.message, cause)

    /** [sync] for a pass, which goes on whatever happened to one file: how many went in. */
    suspend fun taken(context: Context, late: () -> Boolean = { false }): Int = try {
        sync(context, late = late)
    } catch (left: kotlinx.coroutines.CancellationException) {
        throw left
    } catch (partly: Partly) {
        partly.took
    } catch (_: Exception) {
        0
    }

    fun owes(context: Context): Boolean = preferences(context).getBoolean(OWED, false)

    /** The folders the last round could not read: what Settings says beside them. */
    private const val UNREAD = "unread"

    private fun unread(context: Context): Set<String> =
        preferences(context).getStringSet(UNREAD, null).orEmpty()

    /** The files the last copy could not read, or the account refused. */
    private const val STUMBLED = "stumbled"
    private const val STUMBLED_KEPT = 500

    /**
     * The files being copied now, on disk before they are: one that takes the process with
     * it leaves its name here, and the next copy takes it for one that failed.
     */
    private const val IN_HAND = "in-hand"

    private fun inHand(context: Context, paths: Collection<String>) {
        preferences(context).edit().putStringSet(IN_HAND, paths.toSet()).commit()
    }

    private fun stumbled(context: Context): Set<String> = preferences(context).let {
        it.getStringSet(STUMBLED, null).orEmpty() + it.getStringSet(IN_HAND, null).orEmpty()
    }

    /** One that went in since is not asked for again, so an old name here changes nothing. */
    private fun noteStumbled(context: Context, failing: Set<String>) {
        if (failing.isEmpty() && preferences(context).getStringSet(IN_HAND, null).isNullOrEmpty()) return
        val now = (failing + stumbled(context)).take(STUMBLED_KEPT).toSet()
        preferences(context).edit().putStringSet(STUMBLED, now).remove(IN_HAND).apply()
    }

    /** Whether the last round could not read one of the folders this phone sends. */
    fun fails(context: Context): Boolean = unread(context).let { kept -> folders(context).any { it.tree.toString() in kept } }

    /**
     * A folder and its name under `Phone/`, which no other folder has. A stopped one keeps
     * its name: chosen again, it goes on where it was instead of being copied twice.
     */
    class Chosen(val tree: Uri, val name: String, val on: Boolean)

    private fun preferences(context: Context) =
        context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    @Synchronized
    private fun known(context: Context): List<Chosen> {
        val kept = preferences(context)
        kept.getString(FOLDERS, null)?.let { text ->
            val rows = JSONArray(text)
            return (0 until rows.length()).map {
                val row = rows.getJSONObject(it)
                Chosen(Uri.parse(row.getString("tree")), row.getString("name"), row.getBoolean("on"))
            }
        }
        val before = kept.getString(TREE, null)?.let(Uri::parse) ?: return emptyList()
        // The name its files already went under. Kept only once its provider has said it:
        // a guess made while a card is out would send them all again under another.
        val said = runCatching { displayName(context, before) ?: "Folder" }
        val one = listOf(Chosen(before, distinct(said.getOrElse { guessed(before) }, emptyList()), true))
        if (said.isSuccess) keep(context, one)
        return one
    }

    @Synchronized
    private fun keep(context: Context, folders: List<Chosen>) {
        val rows = JSONArray()
        folders.forEach {
            rows.put(JSONObject().put("tree", it.tree.toString()).put("name", it.name).put("on", it.on))
        }
        preferences(context).edit().putString(FOLDERS, rows.toString()).remove(TREE).apply()
    }

    /** A folder's name from its address, for when its provider does not answer. */
    private fun guessed(tree: Uri): String =
        tree.lastPathSegment?.substringAfterLast(':')?.substringAfterLast('/')?.ifEmpty { null } ?: "Folder"

    /** [name] as one part of an account path, unlike every name of [taken], on Windows too. */
    internal fun distinct(name: String, taken: Collection<String>): String {
        val plain = name.replace(Regex("[/\\\\\\p{Cntrl}]"), "_").trimStart('.').ifBlank { "Folder" }
        fun free(candidate: String) = taken.none { it.equals(candidate, ignoreCase = true) }
        return generateSequence(1) { it + 1 }
            .map { if (it == 1) plain else "$plain ($it)" }
            .first(::free)
    }

    fun folders(context: Context): List<Chosen> = known(context).filter { it.on }

    /** The folders for the Settings page, which has no other way to know them. */
    fun json(context: Context): String {
        val rows = JSONArray()
        val failed = unread(context)
        folders(context).forEach {
            rows.put(
                JSONObject()
                    .put("id", it.tree.toString())
                    .put("name", it.name)
                    .put("unread", it.tree.toString() in failed),
            )
        }
        return rows.toString()
    }

    /** Whether the Files screen names the folders at its top: off until asked for. */
    fun lineOn(context: Context): Boolean = preferences(context).getBoolean(LINE, false)

    fun setLine(context: Context, on: Boolean) {
        preferences(context).edit().putBoolean(LINE, on).apply()
    }

    /** What that line names; null when there is none to show. */
    fun line(context: Context): String? =
        if (lineOn(context)) folders(context).joinToString { it.name }.ifEmpty { null } else null

    /**
     * One folder more; its name in the account. Keeps the system's permission across
     * restarts, which a picker's answer does not. Writing too, so the trash can put back
     * a file that left the folder; read alone when a provider grants no more, and the
     * folder still syncs. Off the main thread: the provider is asked the folder's name,
     * and one on a network takes its time.
     */
    suspend fun choose(context: Context, tree: Uri): String = withContext(Dispatchers.IO) {
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        runCatching { context.contentResolver.takePersistableUriPermission(tree, both) }
            .recoverCatching {
                context.contentResolver.takePersistableUriPermission(
                    tree,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION,
                )
            }
        val called = runCatching { displayName(context, tree) }.getOrNull() ?: guessed(tree)
        add(context, tree, unlikeOthers(context, tree, distinct(called, emptyList())))
    }

    /** Enough of a folder to tell it from another phone's of the same name. */
    private const val SAMPLE = 2_000

    /**
     * [called], or the name the library gives it when another phone of the account sends a
     * folder called the same. The folder is read only then: one sent before from this phone,
     * the application set up anew, is told by its files and goes on under its name.
     */
    private fun unlikeOthers(context: Context, tree: Uri, called: String): String {
        val all = known(context)
        if (all.any { it.tree == tree }) return called
        fun named(files: Map<String, Listed>): String {
            val asked = JSONObject()
                .put("called", called)
                .put("taken", JSONArray(all.map { it.name }))
                .put("files", JSONArray().also { rows -> files.forEach { (path, file) -> rows.put(file.json(path.substringAfter('/'))) } })
            return JSONObject(Native.folderName(asked.toString())).getString("name")
        }
        // With no account open the folder keeps its own name: nothing is refused for it.
        return runCatching {
            val alone = named(emptyMap())
            if (alone == called) return@runCatching called
            val files = HashMap<String, Listed>()
            val read = runCatching { walk(context, tree, DocumentsContract.getTreeDocumentId(tree), called, files, SAMPLE) }
            // Nothing to tell them apart by: under another name, the folder of an
            // application set up anew would be in the account twice.
            if (read.isFailure && files.isEmpty()) called else named(files)
        }.getOrDefault(called)
    }

    @Synchronized
    private fun add(context: Context, tree: Uri, called: String): String {
        val all = known(context)
        val others = all.filter { it.tree != tree }
        val name = all.firstOrNull { it.tree == tree }?.name ?: distinct(called, others.map { it.name })
        keep(context, others + Chosen(tree, name, true))
        return name
    }

    /**
     * The size and date of [file] as its provider gives them now: asked before
     * and after a copy, the same question each time. The listing may round a
     * date the file's own answer does not.
     */
    internal fun stamp(context: Context, file: Uri): Pair<Long, Long>? {
        val columns = arrayOf(DocumentsContract.Document.COLUMN_SIZE, DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        return context.contentResolver.query(file, columns, null, null, null)?.use {
            if (it.moveToFirst()) Pair(it.getLong(0), it.getLong(1)) else null
        }
    }

    /** Whether a folder may be written to: a choice made before 0.1.20 may not. */
    internal fun writable(context: Context, tree: Uri): Boolean =
        context.contentResolver.persistedUriPermissions.any { it.uri == tree && it.isWritePermission }

    /**
     * Write a file of the account back where it was in the chosen folder: Restore,
     * for a file that left it. `onPhone` is `<folder>/...`, where it was: the account may
     * hold it under another name.
     */
    suspend fun restore(context: Context, accountPath: String, onPhone: String) = withContext(Dispatchers.IO) {
        val parts = onPhone.split('/')
        require(parts.size >= 2) { "$onPhone is not a file of a chosen folder" }
        val tree = folders(context).firstOrNull { it.name == parts[0] }?.tree
            ?: error("${parts[0]} is not a folder this phone sends")
        if (!writable(context, tree)) throw SecurityException("not writable")
        var parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        for (name in parts.subList(1, parts.size - 1)) {
            parent = child(context, tree, parent, name)
                ?: DocumentsContract.createDocument(
                    context.contentResolver,
                    parent,
                    DocumentsContract.Document.MIME_TYPE_DIR,
                    name,
                )
                ?: error("$name could not be made in the folder")
        }
        val name = parts.last()
        // One made there since, which no walk has read yet: it is not this file.
        check(child(context, tree, parent, name) == null) { "$name is in that folder already" }
        val staged = File.createTempFile("restore", null, context.cacheDir)
        try {
            Native.get(accountPath, staged.absolutePath)
            val target = place(context, tree, parent, name, staged)
            // The same bytes under a new date: read in again, they would be a new version.
            stamp(context, target)?.takeIf { it.first == staged.length() }?.let { (size, modified) ->
                Native.folderHas(Listed(target, size, modified).json(onPhone).toString())
            }
        } finally {
            staged.delete()
        }
    }

    /**
     * [source] in [parent] as [name], whole or not at all: under its own name, one cut by a
     * phone that is full, or stopped there, would go to the account as the photo's next version.
     * Until it is whole it has a name no walk takes ([make] keeps it as it is).
     */
    internal fun place(context: Context, tree: Uri, parent: Uri, name: String, source: File): Uri {
        val resolver = context.contentResolver
        val part = ".$name.part"
        child(context, tree, parent, part)?.let { left -> runCatching { DocumentsContract.deleteDocument(resolver, left) } }
        val written = write(context, make(context, parent, part), name, source)
        // Renamed, a last dot is lost, and nothing can say to keep it as [make] does.
        val named = if (name.endsWith('.')) {
            null
        } else {
            runCatching { DocumentsContract.renameDocument(resolver, written, name) }.getOrNull()
        }
        if (named != null) return named
        // That, or a provider that renames nothing.
        runCatching { DocumentsContract.deleteDocument(resolver, written) }
        return write(context, make(context, parent, name), name, source)
    }

    /** [source] into [target], which goes if it cannot all be written. */
    private fun write(context: Context, target: Uri, name: String, source: File): Uri {
        try {
            context.contentResolver.openOutputStream(target).use { output ->
                requireNotNull(output) { "$name could not be written" }
                source.inputStream().use { it.copyTo(output) }
            }
            return target
        } catch (error: Exception) {
            runCatching { DocumentsContract.deleteDocument(context.contentResolver, target) }
            throw error
        }
    }

    /**
     * An empty file called [name], to the last character. The system's storage writes what it
     * takes for the extension itself, and drops a last dot with an empty one: a type it does
     * not know has it keep the name whole.
     */
    internal fun make(context: Context, parent: Uri, name: String): Uri {
        val mime = if (name.endsWith('.')) {
            "application/x-itsanas"
        } else {
            MimeTypeMap.getSingleton()
                .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
                ?: "application/octet-stream"
        }
        return DocumentsContract.createDocument(context.contentResolver, parent, mime, name)
            ?: error("$name could not be made in the folder")
    }

    /**
     * A file this phone sent, where it is in its folder: `<folder>/...`, as the library knows
     * it. Null when no folder has that name, or its provider does not name a file by its
     * path, as the phone's own storage and its cards do.
     */
    fun original(context: Context, onPhone: String): Uri? {
        val tree = folders(context).firstOrNull { it.name == onPhone.substringBefore('/') }?.tree ?: return null
        val top = runCatching { DocumentsContract.getTreeDocumentId(tree) }.getOrNull() ?: return null
        val within = onPhone.substringAfter('/')
        return DocumentsContract.buildDocumentUriUsingTree(tree, if (top.endsWith(':')) "$top$within" else "$top/$within")
    }

    /** The child of `parent` called `name`, if there is one. */
    private fun child(context: Context, tree: Uri, parent: Uri, name: String): Uri? {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(
            tree,
            DocumentsContract.getDocumentId(parent),
        )
        val columns = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        )
        context.contentResolver.query(children, columns, null, null, null)?.use { rows ->
            while (rows.moveToNext()) {
                if (rows.getString(1) == name) {
                    return DocumentsContract.buildDocumentUriUsingTree(tree, rows.getString(0))
                }
            }
        }
        return null
    }

    /** Run [work] with no walk of the folders beside it. */
    internal suspend fun <T> alone(work: suspend () -> T): T = turn.withLock { work() }

    /** Files already in the account stay there: stopping is not deleting. */
    @Synchronized
    fun stop(context: Context, id: String) {
        val all = known(context)
        val folder = all.firstOrNull { it.on && it.tree.toString() == id } ?: return
        release(context, folder.tree)
        keep(context, all.map { if (it === folder) Chosen(it.tree, it.name, false) else it })
    }

    /** The account left this phone: another one set up here must not receive its folders. */
    @Synchronized
    fun forget(context: Context) {
        folders(context).forEach { release(context, it.tree) }
        preferences(context).edit().clear().apply()
    }

    private fun release(context: Context, tree: Uri) {
        runCatching {
            val granted = context.contentResolver.persistedUriPermissions.firstOrNull { it.uri == tree }
            var flags = Intent.FLAG_GRANT_READ_URI_PERMISSION
            if (granted?.isWritePermission == true) flags = flags or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            context.contentResolver.releasePersistableUriPermission(tree, flags)
        }
    }

    /**
     * Copy what the library asks for; how many came in. A folder that fails does not stop
     * the others: the first failure is thrown once they are done. What could not be walked
     * whole is not listed at all, so none of its files reads as gone from the phone.
     * Once [late] says so no other file is begun, and the rest is owed.
     *
     * [importing] moves for a walk the person [asked] for, or one that finds files to
     * copy: an empty walk of the background wiped how the one before it ended.
     */
    suspend fun sync(context: Context, asked: Boolean = false, late: () -> Boolean = { false }): Int = withContext(Dispatchers.IO) {
        turn.withLock {
            if (asked) state.value = Importing(running = true)
            try {
                syncLocked(context, late).also { state.value = state.value.copy(running = false) }
            } catch (error: Exception) {
                // Set with the end, so a screen that sees it end reads why.
                state.value = state.value.copy(running = false, failure = error.message ?: error.toString())
                throw error
            }
        }
    }

    private fun syncLocked(context: Context, late: () -> Boolean): Int {
        // Owed until the end: a process killed on the way walks again.
        noteOwed(context, true)
        again = false
        var failure: Exception? = null
        val failed = HashSet<Uri>()
        fun <T> each(folder: Chosen, work: () -> T): T? = try {
            work()
        } catch (error: Exception) {
            // Stopped meanwhile: its permission is gone, which is what was asked.
            if (folders(context).any { it.tree == folder.tree }) {
                failed.add(folder.tree)
                if (failure == null) failure = IOException("${folder.name}: ${error.message ?: error}", error)
            }
            null
        }
        val walked = folders(context).mapNotNull { folder ->
            each(folder) {
                val files = HashMap<String, Listed>()
                walk(context, folder.tree, DocumentsContract.getTreeDocumentId(folder.tree), folder.name, files)
                folder to files
            }
        }
        var count = 0
        if (walked.isNotEmpty()) {
            val listing = JSONArray()
            walked.forEach { (_, files) -> files.forEach { (path, file) -> listing.put(file.json(path)) } }
            val asked = JSONObject(Native.folderWanted(listing.toString()))
            val rows = asked.getJSONArray("wanted")
            // Left out for want of room, and not copied to find it out again.
            if (!asked.isNull("refused")) failure = IOException(asked.getString("refused"))
            val wanted = (0 until rows.length()).map { rows.getJSONObject(it).getString("path") }
            if (wanted.isNotEmpty()) state.value = Importing(total = wanted.size, running = true)
            walked.forEach { (folder, files) ->
                each(folder) {
                    copy(context, wanted.filter { it in files }, files, late) {
                        count += it
                        state.value = state.value.copy(done = count)
                    }
                }
            }
        }
        preferences(context).edit().putStringSet(UNREAD, failed.map(Uri::toString).toSet()).apply()
        noteOwed(context, again || failure != null)
        failure?.let { throw Partly(count, it) }
        return count
    }

    /**
     * Copy [wanted] into the account, a batch at a time; [sent] hears how many each time.
     * A file that cannot be read or is refused does not stop the ones after it: the first
     * is thrown once they are done. Many in a row do stop it, so those [stumbled] on go last
     * the next time, or they would stand before the same files for ever.
     */
    private fun copy(context: Context, wanted: List<String>, files: Map<String, Listed>, late: () -> Boolean, sent: (Int) -> Unit) {
        val staged = File(context.cacheDir, "staged").also { it.mkdirs() }
        val copies = ArrayList<File>()
        var batch = JSONArray()
        var bytes = 0L
        var failure: Exception? = null
        var unread = 0
        var refusals = 0
        val failing = HashSet<String>()
        // Many refused at once, batch after batch, is an account without room, not files at fault.
        val together = HashSet<String>()
        val inBatch = ArrayList<String>()
        fun send() {
            try {
                if (batch.length() == 0) return
                val answer = JSONObject(Native.folderImport(batch.toString()))
                val taken = answer.getInt("imported")
                // Which of a batch was refused is not said: none in, all of them.
                if (taken == 0) (if (inBatch.size == 1) failing else together).addAll(inBatch)
                sent(taken)
                if (!answer.isNull("refused")) {
                    val refused = IOException(answer.getString("refused"))
                    refusals = if (taken == 0) refusals + 1 else 0
                    if (refusals == REFUSED_IN_A_ROW) {
                        together.clear()
                        throw refused
                    }
                    if (failure == null) failure = refused
                } else {
                    refusals = 0
                }
            } finally {
                copies.forEach { it.delete() }
                copies.clear()
                inBatch.clear()
                batch = JSONArray()
                bytes = 0
            }
        }
        try {
            // In the library's order (the last photos first), but for what failed before.
            val (again, first) = stumbled(context).let { before -> wanted.partition { it in before } }
            for (path in first + again.shuffled()) {
                if (late()) {
                    owe(context)
                    break
                }
                val file = files.getValue(path)
                inHand(context, inBatch + path)
                val copy = File.createTempFile("folder", null, staged)
                copies.add(copy)
                try {
                    val before = stamp(context, file.uri)
                    context.contentResolver.openInputStream(file.uri).use { input ->
                        requireNotNull(input) { "$path could not be read" }
                        copy.outputStream().use { input.copyTo(it) }
                    }
                    unread = 0
                    // Still being written by the app that makes it: next time, whole.
                    if (stamp(context, file.uri) != before) {
                        copy.delete()
                        owe(context)
                        continue
                    }
                } catch (error: Exception) {
                    copy.delete()
                    failing.add(path)
                    if (failure == null) failure = IOException("$path: ${error.message ?: error}", error)
                    if (++unread == UNREAD_IN_A_ROW) break
                    continue
                }
                batch.put(JSONObject().put("file", file.json(path)).put("source", copy.absolutePath))
                inBatch.add(path)
                bytes += copy.length()
                if (batch.length() >= BATCH_FILES || bytes >= BATCH_BYTES) send()
            }
            send()
        } finally {
            copies.forEach { it.delete() }
            noteStumbled(context, failing + together)
        }
        failure?.let { throw it }
    }

    private class Listed(val uri: Uri, val size: Long, val modified: Long) {
        fun json(path: String): JSONObject = JSONObject()
            .put("path", path)
            .put("size", size.coerceAtLeast(0))
            .put("modified", modified.coerceAtLeast(0))
    }

    private fun displayName(context: Context, tree: Uri): String? {
        val document = DocumentsContract.buildDocumentUriUsingTree(
            tree,
            DocumentsContract.getTreeDocumentId(tree),
        )
        val columns = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        return context.contentResolver.query(document, columns, null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    }

    private fun walk(
        context: Context,
        tree: Uri,
        parent: String,
        prefix: String,
        found: MutableMap<String, Listed>,
        most: Int = Int.MAX_VALUE,
    ) {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent)
        val columns = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        val cursor = context.contentResolver.query(children, columns, null, null, null)
            ?: throw IOException("$prefix could not be listed")
        cursor.use { rows ->
            // A provider on a network answers what it has and fetches the rest: read as
            // the whole folder, the files still to come would look erased from the phone.
            if (rows.extras?.getBoolean(DocumentsContract.EXTRA_LOADING) == true) {
                throw IOException("$prefix is still loading")
            }
            while (found.size < most && rows.moveToNext()) {
                val id = rows.getString(0)
                val path = "$prefix/${rows.getString(1)}"
                if (rows.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) {
                    walk(context, tree, id, path, found, most)
                } else {
                    found[path] = Listed(
                        DocumentsContract.buildDocumentUriUsingTree(tree, id),
                        rows.getLong(3),
                        rows.getLong(4),
                    )
                }
            }
        }
    }
}
