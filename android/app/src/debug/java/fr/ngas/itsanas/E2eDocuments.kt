package fr.ngas.itsanas

import android.database.Cursor
import android.database.MatrixCursor
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import java.io.File
import java.io.FileNotFoundException

/**
 * A folder for the end-to-end test to choose, in debug builds only: the real walk of
 * `PhoneFolder` runs against a real provider, which no stub of the picker could prove.
 * A document's id is its path under `cache/e2e-tree`, and the top of it is "Camera".
 */
class E2eDocuments : DocumentsProvider() {
    private val base: File get() = File(requireNotNull(context).cacheDir, "e2e-tree")

    override fun onCreate() = true

    override fun queryRoots(projection: Array<out String>?): Cursor =
        MatrixCursor(projection ?: arrayOf(Root.COLUMN_ROOT_ID))

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor =
        cursor(projection).also {
            val file = File(base, documentId)
            if (!file.exists()) throw FileNotFoundException(documentId)
            row(it, documentId, file)
        }

    override fun queryChildDocuments(
        parentDocumentId: String,
        projection: Array<out String>?,
        sortOrder: String?,
    ): Cursor = cursor(projection).also { rows ->
        // A folder holding `.loading` answers as one on a network that is not all here yet.
        if (File(base, "$parentDocumentId/.loading").exists()) {
            rows.extras = Bundle().apply { putBoolean(DocumentsContract.EXTRA_LOADING, true) }
        }
        File(base, parentDocumentId).listFiles()?.forEach {
            row(rows, "$parentDocumentId/${it.name}", it)
        }
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String) =
        documentId.startsWith("$parentDocumentId/")

    override fun openDocument(
        documentId: String,
        mode: String,
        signal: CancellationSignal?,
    ): ParcelFileDescriptor {
        val file = File(base, documentId)
        // `.unread-a.jpg` beside `a.jpg`: one its provider lists and cannot open.
        if (File(file.parentFile, ".unread-${file.name}").exists()) throw FileNotFoundException(documentId)
        // `.full` in a folder: nothing more can be written there.
        val full = File(file.parentFile, ".full").exists()
        val access = if (full) ParcelFileDescriptor.MODE_READ_ONLY else ParcelFileDescriptor.parseMode(mode)
        return ParcelFileDescriptor.open(file, access)
    }

    override fun createDocument(parentDocumentId: String, mimeType: String, displayName: String): String {
        val made = File(base, "$parentDocumentId/$displayName")
        if (mimeType == Document.MIME_TYPE_DIR) made.mkdir() else made.createNewFile()
        return "$parentDocumentId/$displayName"
    }

    override fun renameDocument(documentId: String, displayName: String): String {
        // As the system's storage does: no last dot survives a rename.
        val named = "${documentId.substringBeforeLast('/')}/${displayName.trimEnd('.')}"
        if (!File(base, documentId).renameTo(File(base, named))) throw FileNotFoundException(documentId)
        return named
    }

    override fun deleteDocument(documentId: String) {
        if (!File(base, documentId).delete()) throw FileNotFoundException(documentId)
    }

    private fun cursor(projection: Array<out String>?) = MatrixCursor(
        projection ?: arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
        ),
    )

    private fun row(rows: MatrixCursor, id: String, file: File) {
        val line = rows.newRow()
        rows.columnNames.forEach { column ->
            line.add(
                when (column) {
                    Document.COLUMN_DOCUMENT_ID -> id
                    Document.COLUMN_DISPLAY_NAME -> file.name
                    Document.COLUMN_MIME_TYPE ->
                        if (file.isDirectory) Document.MIME_TYPE_DIR else "application/octet-stream"
                    Document.COLUMN_SIZE -> file.length()
                    Document.COLUMN_LAST_MODIFIED -> file.lastModified()
                    else -> null
                },
            )
        }
    }
}
