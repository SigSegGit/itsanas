package fr.ngas.itsanas

import android.content.Context
import android.content.res.AssetFileDescriptor
import android.database.Cursor
import android.database.MatrixCursor
import android.graphics.Bitmap
import android.graphics.Point
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.ProxyFileDescriptorCallback
import android.os.storage.StorageManager
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.system.ErrnoException
import android.system.OsConstants
import android.webkit.MimeTypeMap
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.FileNotFoundException
import kotlin.math.max
import kotlin.math.min

/**
 * The account in the system's file picker: any application opens, saves and attaches
 * a file of ITSaNAS without this one being opened first. An application reaches what the
 * person picked for it and nothing else, which the system sees to: only it may call here.
 *
 * What is read is given a part at a time from the sealed store, with no copy in clear on
 * the disk. What is written goes through [Saving]. A delete goes to the trash or is refused.
 */
class Documents : DocumentsProvider() {
    private val app: Context get() = requireNotNull(context)

    override fun onCreate() = true

    override fun queryRoots(projection: Array<out String>?): Cursor {
        val rows = MatrixCursor(projection ?: ROOT)
        rows.setNotificationUri(app.contentResolver, Outside.roots(app))
        if (!Outside.allowed(app) || Vault.closedByPerson(app) || !Native.exists(Vault.home(app).absolutePath)) return rows
        rows.newRow()
            .add(Root.COLUMN_ROOT_ID, "account")
            .add(Root.COLUMN_DOCUMENT_ID, Place.TOP.id)
            .add(Root.COLUMN_TITLE, app.getString(R.string.app_name))
            .add(Root.COLUMN_ICON, R.mipmap.ic_launcher)
            .add(
                Root.COLUMN_FLAGS,
                Root.FLAG_SUPPORTS_CREATE or Root.FLAG_SUPPORTS_IS_CHILD or Root.FLAG_SUPPORTS_SEARCH or Root.FLAG_SUPPORTS_RECENTS,
            )
        return rows
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String): Boolean =
        runCatching { Place.of(documentId).isIn(Place.of(parentDocumentId)) }.getOrDefault(false)

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor {
        val place = Place.of(documentId)
        if (!Outside.allowed(app)) throw FileNotFoundException(app.getString(R.string.outside_off))
        val rows = MatrixCursor(projection ?: DOCUMENT)
        when {
            // Asked before the account is open: the picker shows it and says why it is empty.
            place == Place.TOP -> folder(rows, place)
            place.folder -> { open(); level(place.path); folder(rows, place) }
            else -> { open(); file(rows, known(place)) }
        }
        return rows
    }

    override fun queryChildDocuments(parentDocumentId: String, projection: Array<out String>?, sortOrder: String?): Cursor {
        val place = Place.of(parentDocumentId)
        return listed(projection) { rows ->
            val level = level(place.path)
            level.folders.forEach { folder(rows, Place(it.path, folder = true)) }
            level.files.forEach { file(rows, it) }
            rows.setNotificationUri(app.contentResolver, Outside.children(app, place.path))
        }
    }

    override fun queryRecentDocuments(rootId: String, projection: Array<out String>?): Cursor =
        listed(projection) { rows -> Answers.files(Native.recent()).take(MOST_RECENT).forEach { file(rows, it) } }

    override fun querySearchDocuments(rootId: String, query: String, projection: Array<out String>?): Cursor =
        listed(projection) { rows ->
            try {
                Answers.files(Native.find(query, true)).forEach { file(rows, it) }
            } finally {
                Native.findOver()
            }
        }

    /** What [fill] lists; nothing and why when the account cannot be read. */
    private fun listed(projection: Array<out String>?, fill: (MatrixCursor) -> Unit): Cursor {
        val rows = MatrixCursor(projection ?: DOCUMENT)
        try {
            open()
            fill(rows)
        } catch (error: Exception) {
            rows.extras = Bundle().apply { putString(DocumentsContract.EXTRA_ERROR, error.message) }
        }
        return rows
    }

    // ----------------------------------------------------------------- read

    override fun openDocument(documentId: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor {
        val place = Place.of(documentId)
        if (place.folder) throw FileNotFoundException(documentId)
        open()
        if (mode != "r") return refusable { Saving.begin(app, place.path, mode) }
        // Written a moment ago and not in the account yet: as it was left.
        Saving.justClosed(app, place.path)?.let { return ParcelFileDescriptor.open(it, ParcelFileDescriptor.MODE_READ_ONLY) }
        val file = known(place)
        file.onPhone?.let { PhoneFolder.original(app, it) }?.let { original ->
            runCatching { app.contentResolver.openFileDescriptor(original, "r") }.getOrNull()?.let { return it }
        }
        return refusable {
            if (!file.here) Native.bringHere(file.path)
            val opened = JSONObject(Native.readOpen(file.path))
            val part = Part(opened.getLong("id"), opened.getLong("size"))
            app.getSystemService(StorageManager::class.java)
                .openProxyFileDescriptor(ParcelFileDescriptor.MODE_READ_ONLY, part, reading)
        }
    }

    /** One file read by another application, as it was when opened. */
    private class Part(private val id: Long, private val size: Long) : ProxyFileDescriptorCallback() {
        /** The last stretch read: the system asks for far less at once than a chunk holds. */
        private var from = 0L
        private var held = ByteArray(0)

        override fun onGetSize(): Long = size

        override fun onRead(offset: Long, size: Int, data: ByteArray): Int {
            var given = 0
            while (given < size && offset + given < this.size) {
                val at = offset + given
                if (at < from || at >= from + held.size) {
                    held = try {
                        Native.readOpened(id, at, STRETCH)
                    } catch (gone: Exception) {
                        throw ErrnoException("read", OsConstants.EIO, gone)
                    }
                    from = at
                    if (held.isEmpty()) throw ErrnoException("read", OsConstants.EIO)
                }
                val skipped = (at - from).toInt()
                val some = min(size - given, held.size - skipped)
                held.copyInto(data, given, skipped, skipped + some)
                given += some
            }
            return given
        }

        override fun onRelease() = Native.readClose(id)
    }

    override fun openDocumentThumbnail(documentId: String, sizeHint: Point, signal: CancellationSignal?): AssetFileDescriptor {
        open()
        val photo = known(Place.of(documentId)).takeIf { it.within }?.photo() ?: throw FileNotFoundException(documentId)
        val picture = try {
            Pictures.whole(app, photo, max(sizeHint.x, sizeHint.y).coerceIn(64, 512))
        } catch (error: Exception) {
            throw FileNotFoundException(error.message)
        }
        val drawn = ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, 80, it) }.toByteArray()
        val uri = DocumentsContract.buildDocumentUri(Outside.authority(app), documentId)
        val pipe = openPipeHelper(uri, "image/jpeg", null, drawn) { output, _, _, _, bytes ->
            // Scrolled past, the reader is gone.
            runCatching { ParcelFileDescriptor.AutoCloseOutputStream(output).use { it.write(bytes) } }
        }
        return AssetFileDescriptor(pipe, 0, AssetFileDescriptor.UNKNOWN_LENGTH)
    }

    // --------------------------------------------------------------- change

    override fun createDocument(parentDocumentId: String, mimeType: String, displayName: String): String {
        val parent = Place.of(parentDocumentId)
        open()
        return refusable {
            val name = Account.oneName(displayName)
            if (mimeType == Document.MIME_TYPE_DIR) {
                val made = JSONObject(Native.newFolder(Native.freePath(parent.path, name))).getString("path")
                Outside.changed(app, parent.path)
                Place(made, folder = true).id
            } else {
                Place(Saving.free(app, parent.path, named(name, mimeType)), folder = false).id
            }
        }
    }

    /** With an ending, which other machines tell a file by; the picker gives a name without one. */
    private fun named(name: String, mimeType: String): String {
        val known = MimeTypeMap.getSingleton()
        if (name.contains('.') && known.hasExtension(name.substringAfterLast('.').lowercase())) return name
        return known.getExtensionFromMimeType(mimeType)?.takeIf { it != "bin" }?.let { "$name.$it" } ?: name
    }

    override fun renameDocument(documentId: String, displayName: String): String {
        val place = Place.of(documentId)
        return moved(place, Place(joined(place.parent, Account.oneName(displayName)), place.folder))
    }

    override fun moveDocument(sourceDocumentId: String, sourceParentDocumentId: String?, targetParentDocumentId: String): String {
        val place = Place.of(sourceDocumentId)
        val target = Place.of(targetParentDocumentId)
        return moved(place, Place(joined(target.path, place.name), place.folder))
    }

    private fun moved(from: Place, to: Place): String {
        open()
        return refusable {
            check(from != Place.TOP && to.folder == from.folder && !Place(to.path, folder = true).isIn(from.asFolder())) {
                app.getString(R.string.outside_not_there)
            }
            runBlocking { Saving.rename(app, from, to) }
            Outside.changed(app, from.parent, to.parent)
            to.id
        }
    }

    override fun deleteDocument(documentId: String) {
        val place = Place.of(documentId)
        open()
        refusable {
            check(place != Place.TOP) { app.getString(R.string.outside_not_there) }
            runBlocking { Saving.delete(app, place) }
            Outside.changed(app, place.parent)
        }
    }

    // ------------------------------------------------------------ the account

    /** Open the account when the background has not: the picker may be the first to ask after a restart. */
    private fun open() {
        if (!Outside.allowed(app)) throw FileNotFoundException(app.getString(R.string.outside_off))
        if (runBlocking { Passes.opened(app) } != null) throw FileNotFoundException(app.getString(R.string.outside_locked))
    }

    /** A refusal of the core's as one that reaches the other application, which knows none of our classes. */
    private inline fun <T> refusable(work: () -> T): T = try {
        work()
    } catch (refused: NativeException) {
        throw IllegalStateException(refused.message)
    }

    private fun level(folder: String): Level = Answers.level(Native.listAt(folder)).also {
        if (it.at != folder) throw FileNotFoundException(folder)
    }

    private fun known(place: Place): Known =
        Saving.waiting(app, place.path)?.let { Known(place.path, it.length(), it.lastModified() / 1000, here = true) }
            ?: Answers.files(Native.fileAt(place.path)).firstOrNull()
            ?: Saving.promised(place.path)?.let { Known(place.path, 0, it / 1000, here = true) }
            ?: throw FileNotFoundException(place.path)

    private fun folder(rows: MatrixCursor, place: Place) {
        val changes = Document.FLAG_SUPPORTS_DELETE or Document.FLAG_SUPPORTS_RENAME or Document.FLAG_SUPPORTS_MOVE
        rows.newRow()
            .add(Document.COLUMN_DOCUMENT_ID, place.id)
            .add(Document.COLUMN_DISPLAY_NAME, place.name.ifEmpty { app.getString(R.string.app_name) })
            .add(Document.COLUMN_MIME_TYPE, Document.MIME_TYPE_DIR)
            .add(Document.COLUMN_FLAGS, Document.FLAG_DIR_SUPPORTS_CREATE or if (place == Place.TOP) 0 else changes)
    }

    private fun file(rows: MatrixCursor, file: Known) {
        val drawn = if (file.look != null && file.within) Document.FLAG_SUPPORTS_THUMBNAIL else 0
        rows.newRow()
            .add(Document.COLUMN_DOCUMENT_ID, Place(file.path, folder = false).id)
            .add(Document.COLUMN_DISPLAY_NAME, file.name)
            .add(Document.COLUMN_MIME_TYPE, file.mime)
            .add(Document.COLUMN_SIZE, file.size)
            .add(Document.COLUMN_LAST_MODIFIED, file.modifiedUnix.takeIf { it > 0 }?.times(1000))
            .add(
                Document.COLUMN_FLAGS,
                Document.FLAG_SUPPORTS_WRITE or Document.FLAG_SUPPORTS_DELETE or Document.FLAG_SUPPORTS_RENAME or
                    Document.FLAG_SUPPORTS_MOVE or drawn,
            )
    }

    private companion object {
        /** Read at once for an application that reads on: about a chunk. */
        const val STRETCH = 2 * 1024 * 1024
        const val MOST_RECENT = 64

        val ROOT = arrayOf(Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE, Root.COLUMN_ICON, Root.COLUMN_FLAGS)
        val DOCUMENT = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
        )

        /** Where the parts are read, off every thread that draws or answers. */
        val reading by lazy { Handler(HandlerThread("documents").apply { start() }.looper) }

        fun joined(folder: String, name: String) = if (folder.isEmpty()) name else "$folder/$name"
    }
}

/** A file or a folder of the account as the other applications name it: `f:Trip/a.jpg`, `d:Trip`, `d:` for the top. */
internal data class Place(val path: String, val folder: Boolean) {
    val id: String get() = (if (folder) "d:" else "f:") + path
    val name: String get() = path.substringAfterLast('/')
    val parent: String get() = path.substringBeforeLast('/', "")

    fun asFolder() = copy(folder = true)

    /** Below [other], at any depth. */
    fun isIn(other: Place): Boolean =
        other.folder && this != other && (other.path.isEmpty() || path == other.path || path.startsWith("${other.path}/"))

    companion object {
        val TOP = Place("", folder = true)

        /** An application may send any words here: a path that climbs is no place of the folder it was given. */
        fun of(id: String): Place {
            val place = Place(id.drop(2), id.startsWith("d:"))
            val whole = place.path.split('/').none { it.isEmpty() || it == "." || it == ".." }
            if (place == TOP || (whole && (place.folder || id.startsWith("f:")))) return place
            throw FileNotFoundException(id)
        }
    }
}

/** Whether the other applications may reach the account, and what they are told when it changes. */
internal object Outside {
    private fun prefs(context: Context) = context.getSharedPreferences("outside", Context.MODE_PRIVATE)

    /**
     * Until the person says, yes, unless a fingerprint opens this one: the picker would show
     * the account to whoever holds the phone unlocked, whom the fingerprint keeps out here.
     * Written down the first time it is read: a fingerprint lost later must not turn it on.
     */
    fun allowed(context: Context): Boolean {
        val said = prefs(context)
        if (!said.contains("allowed")) said.edit().putBoolean("allowed", !Biometric.enabled(context)).commit()
        return said.getBoolean("allowed", false)
    }

    fun allow(context: Context, allowed: Boolean) {
        prefs(context).edit().putBoolean("allowed", allowed).putBoolean("chosen", true).commit()
        rootsChanged(context)
    }

    /** A fingerprint now opens this application: off, unless the person chose. */
    fun guard(context: Context) {
        if (prefs(context).getBoolean("chosen", false)) return
        prefs(context).edit().putBoolean("allowed", false).commit()
        rootsChanged(context)
    }

    /** The account was removed: the next one is asked about afresh. */
    fun forget(context: Context) {
        prefs(context).edit().clear().commit()
        rootsChanged(context)
    }

    fun authority(context: Context) = "${context.packageName}.documents"

    fun roots(context: Context) = DocumentsContract.buildRootsUri(authority(context))

    fun children(context: Context, folder: String) =
        DocumentsContract.buildChildDocumentsUri(authority(context), Place(folder, folder = true).id)

    /** The account was opened, closed or removed, or the person changed their mind. */
    fun rootsChanged(context: Context) = context.contentResolver.notifyChange(roots(context), null)

    fun changed(context: Context, vararg folders: String) =
        folders.toSet().forEach { context.contentResolver.notifyChange(children(context, it), null) }
}
