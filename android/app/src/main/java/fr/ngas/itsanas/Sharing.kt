package fr.ngas.itsanas

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import kotlinx.coroutines.CancellationException

/** The name a picked document has, or something usable if it will not say. */
internal fun nameOf(context: android.content.Context, uri: Uri): String {
    context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
        val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        if (column >= 0 && cursor.moveToFirst()) {
            val name = cursor.getString(column)
            if (!name.isNullOrBlank()) return Account.oneName(name)
        }
    }
    return Account.oneName(uri.lastPathSegment ?: "file")
}

/**
 * Files picked with +, into [folder]; those that did not go in, with why. One there already is
 * written again, a new version of it; two of one name picked together are two files.
 */
internal suspend fun addPicked(
    context: android.content.Context,
    uris: List<Uri>,
    folder: String,
    each: (Int) -> Unit,
): List<String> {
    val names = mutableSetOf<String>()
    val refused = mutableListOf<String>()
    uris.forEachIndexed { index, uri ->
        each(index + 1)
        val picked = nameOf(context, uri)
        try {
            val name = if (names.add(picked.lowercase())) picked else Account.freeName(picked, folder).also { names.add(it.lowercase()) }
            Account.add(context, uri, name, folder)
        } catch (left: CancellationException) {
            throw left
        } catch (error: Exception) {
            refused += "$picked: ${error.message}"
        }
    }
    return refused
}

/** One file shared in, added to the top of the account; whether it went in, said if not. */
internal suspend fun addShared(context: android.content.Context, uri: Uri, complain: (String) -> Unit): Boolean =
    try {
        // Beside a file of the same name: it was picked nowhere near it.
        Account.add(context, uri, Account.freeName(nameOf(context, uri)), folder = "")
        // Shared words, written in clear to be added: only those are a file of ours. Refused,
        // they stay: nothing else of them is left to try again with.
        if (uri.scheme == "file") uri.path?.let { java.io.File(it).delete() }
        true
    } catch (error: Throwable) {
        if (error is CancellationException) throw error
        complain(error.message ?: "could not add that file")
        false
    }

/**
 * Hand a downloaded file to whatever the person wants to do with it.
 *
 * Viewing first, sharing as the fallback. A great many of the things people
 * keep have no viewer installed — an archive, a `.bin`, somebody's export —
 * and "No apps can perform this action" is a dead end for a file the person
 * can plainly see. Sharing always has somewhere to go: another application, a
 * messaging app, or the file manager's save.
 */
internal fun share(context: android.content.Context, file: java.io.File) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val type = context.contentResolver.getType(uri) ?: "application/octet-stream"

    val view = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, type)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    val intent = if (view.resolveActivity(context.packageManager) != null) view else sending(context, file)

    context.startActivity(Intent.createChooser(intent, file.name))
}

/**
 * An address that is not the page's: the browser's, and a point on the map
 * (`geo:`) any application's that takes one, asked each time. A phone with none
 * has the way there on the web.
 */
internal fun outside(context: android.content.Context, target: Uri): Intent {
    val view = Intent(Intent.ACTION_VIEW, target)
    if (target.scheme != "geo") return view
    if (view.resolveActivity(context.packageManager) != null) return Intent.createChooser(view, null)
    val point = target.schemeSpecificPart.substringBefore('?')
    return Intent(Intent.ACTION_VIEW, Uri.parse("https://www.google.com/maps/dir/?api=1&destination=$point"))
}

/** Send a file elsewhere -- messaging, mail, Bluetooth -- as any app on the phone does. */
internal fun send(context: android.content.Context, file: java.io.File) {
    context.startActivity(Intent.createChooser(sending(context, file), file.name))
}

/**
 * Several files at once to one person or app, as the gallery sends several photos:
 * one share sheet, every file readable by whoever receives them.
 */
internal fun sendAll(context: android.content.Context, files: List<java.io.File>) {
    if (files.size == 1) return send(context, files[0])
    val uris = files.map { FileProvider.getUriForFile(context, "${context.packageName}.files", it) }
    val types = uris.map { context.contentResolver.getType(it) ?: "application/octet-stream" }.toSet()
    val family = types.map { it.substringBefore('/') }.toSet().singleOrNull()
    val intent = Intent(Intent.ACTION_SEND_MULTIPLE).apply {
        putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
        setType(types.singleOrNull() ?: family?.let { "$it/*" } ?: "*/*")
        // The grant reaches every file only through the clip; EXTRA_STREAM alone carries the first.
        clipData = android.content.ClipData.newRawUri(null, uris[0]).apply {
            uris.drop(1).forEach { addItem(android.content.ClipData.Item(it)) }
        }
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    context.startActivity(Intent.createChooser(intent, context.getString(R.string.files_chosen, files.size)))
}

/** Words to send, an invitation: the person picks to whom in the system's own sheet. */
internal fun sendText(context: android.content.Context, text: String) {
    val intent = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    runCatching {
        context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

/** The system's "send this file" intent: one person or app at a time, never a public link. */
private fun sending(context: android.content.Context, file: java.io.File): Intent {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    return Intent(Intent.ACTION_SEND).apply {
        putExtra(Intent.EXTRA_STREAM, uri)
        setType(context.contentResolver.getType(uri) ?: "application/octet-stream")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
}
