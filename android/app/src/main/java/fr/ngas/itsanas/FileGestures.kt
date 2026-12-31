package fr.ngas.itsanas

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.FolderZip
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.InsertDriveFile
import androidx.compose.material.icons.filled.Movie
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.filled.PictureAsPdf
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** What a file is before its name is read: its own small picture when this phone can draw one, else its kind. */
@Composable
internal fun FileFace(file: Known) {
    val context = LocalContext.current
    val photo = remember(file.look, file.within) { file.takeIf { it.within }?.photo() }
    var picture by remember(photo) { mutableStateOf(photo?.let(Thumbs::ready)) }
    LaunchedEffect(photo) {
        if (photo != null && picture == null) picture = Thumbs.of(context, photo)
    }
    Box(Modifier.padding(end = 12.dp).size(40.dp), contentAlignment = Alignment.Center) {
        val drawn = picture
        if (drawn != null) {
            Image(
                drawn.asImageBitmap(),
                null,
                Modifier.size(40.dp).clip(RoundedCornerShape(6.dp)).testTag("file-picture"),
                contentScale = ContentScale.Crop,
            )
        } else {
            Icon(face(file.mime), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

private fun face(mime: String) = when {
    mime.startsWith("image/") -> Icons.Default.Image
    mime.startsWith("video/") -> Icons.Default.Movie
    mime.startsWith("audio/") -> Icons.Default.MusicNote
    mime == "application/pdf" -> Icons.Default.PictureAsPdf
    listOf("zip", "compressed", "tar", "rar", "7z").any { it in mime } -> Icons.Default.FolderZip
    mime.startsWith("text/") || listOf("document", "word", "sheet", "excel").any { it in mime } -> Icons.Default.Description
    else -> Icons.Default.InsertDriveFile
}

/** The name of a new folder in the one shown. */
@Composable
internal fun NewFolderDialog(onClose: () -> Unit, onMake: (String) -> Unit) {
    var name by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.folder_new)) },
        text = {
            OutlinedTextField(
                name,
                { name = it },
                Modifier.fillMaxWidth().testTag("folder-name"),
                singleLine = true,
                supportingText = { Text(stringResource(R.string.folder_new_help)) },
            )
        },
        confirmButton = {
            TextButton(
                { onMake(name.trim().trim('/')) },
                Modifier.testTag("folder-make"),
                enabled = name.trim().trim('/').isNotEmpty(),
            ) { Text(stringResource(R.string.folder_make)) }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

/**
 * Files just sent to the trash, and the way back while it is said. True when the person
 * took it. [paths] are those of the trash alone: what was deleted for good does not come back.
 */
internal suspend fun offerBack(context: Context, snackbar: SnackbarHostState, paths: List<String>): Boolean {
    if (paths.isEmpty()) return false
    val said = snackbar.showSnackbar(
        context.getString(R.string.trash_went, paths.size),
        context.getString(R.string.undo),
        duration = SnackbarDuration.Long,
    )
    if (said != SnackbarResult.ActionPerformed) return false
    withContext(Dispatchers.IO) {
        val home = Vault.home(context).absolutePath
        paths.forEach { Native.trashRestore(home, it) }
    }
    return true
}

/** Files of the account written out where the person picked, for the other applications to have. */
internal object SaveOut {
    /** [file] written over [target], a document just made; it goes again when the file could not be written whole. */
    suspend fun one(context: Context, file: Known?, target: Uri) = withContext(Dispatchers.IO) {
        // A document that was there before is the person's: gone only if we began to write over it.
        var ours = isEmpty(context, target)
        try {
            // Deleted meanwhile, on this machine or another.
            if (file == null) throw IOException(context.getString(R.string.outside_not_there))
            val original = file.onPhone?.let { PhoneFolder.original(context, it) }
                ?.let { runCatching { context.contentResolver.openInputStream(it) }.getOrNull() }
            val copy = if (original == null) File.createTempFile("save", null, File(context.cacheDir, "staged").also { it.mkdirs() }) else null
            try {
                // In clear for the time of the copy only: `get` proves the whole of it.
                copy?.let { Native.get(file.path, it.absolutePath) }
                val written = (original ?: copy!!.inputStream()).use { input ->
                    context.contentResolver.openOutputStream(target, "wt")!!.use {
                        ours = true
                        input.copyTo(it)
                    }
                }
                if (written != file.size) throw IOException("${file.name}: $written / ${file.size}")
            } finally {
                copy?.delete()
            }
        } catch (error: Exception) {
            if (ours) runCatching { DocumentsContract.deleteDocument(context.contentResolver, target) }
            throw error
        }
    }

    private fun chosen(context: Context) = File(Vault.home(context), "save-out")

    /**
     * What the person chose, kept while they say where: the picker may outlive the screen that opened
     * it, and the paths of a whole folder are more than Android lets a screen remember.
     */
    fun choose(context: Context, paths: List<String>, from: String? = null) =
        chosen(context).writeText((listOf(from.orEmpty()) + paths).joinToString("\n"))

    /** What was chosen, as the account has it now, and the folder saved whole; chosen no more. */
    suspend fun take(context: Context): Pair<List<Known>, String?> = withContext(Dispatchers.IO) {
        val lines = chosen(context).takeIf { it.exists() }?.readLines().orEmpty()
        forget(context)
        val paths = lines.drop(1).filter { it.isNotEmpty() }
        // The account is listed once for many, not asked for each.
        val files = if (paths.size == 1) {
            Answers.files(Native.fileAt(paths[0]))
        } else {
            val known = Answers.files(Native.list()).associateBy { it.path }
            paths.mapNotNull(known::get)
        }
        Pair(files, lines.firstOrNull()?.ifEmpty { null })
    }

    fun forget(context: Context) {
        chosen(context).delete()
    }

    private fun isEmpty(context: Context, target: Uri): Boolean =
        runCatching { context.contentResolver.openInputStream(target)!!.use { it.read() < 0 } }.getOrDefault(false)

    /**
     * Each of [files] into the folder [tree]; those that could not be, with why. When the folder
     * [from] is saved whole, it is made there, and those below it.
     */
    suspend fun many(context: Context, files: List<Known>, tree: Uri, from: String?, each: (Int) -> Unit): List<String> {
        val folder = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        val refused = mutableListOf<String>()
        val made = mutableMapOf("" to folder)
        fun place(path: String): Uri = made.getOrPut(path) {
            val parent = place(path.substringBeforeLast('/', ""))
            val name = path.substringAfterLast('/')
            DocumentsContract.createDocument(context.contentResolver, parent, DocumentsContract.Document.MIME_TYPE_DIR, name)
                ?: throw IOException(name)
        }
        val above = from?.substringBeforeLast('/', "")?.let { if (it.isEmpty()) it else "$it/" }
        files.forEachIndexed { index, file ->
            each(index + 1)
            try {
                val target = withContext(Dispatchers.IO) {
                    // One of that name is there: the provider gives the new one another.
                    val at = if (above == null) "" else file.path.removePrefix(above).substringBeforeLast('/', "")
                    DocumentsContract.createDocument(context.contentResolver, place(at), file.mime, file.name)
                } ?: throw IOException(file.name)
                one(context, file, target)
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                refused += "${file.name}: ${error.message}"
            }
        }
        return refused
    }
}
