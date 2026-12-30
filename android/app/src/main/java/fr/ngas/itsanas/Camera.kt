package fr.ngas.itsanas

import android.content.ActivityNotFoundException
import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import kotlinx.coroutines.launch
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** A photo taken into the account, with the phone's own camera application. */
internal object Camera {
    /** Where the camera writes it: nothing else is there. */
    private fun dir(context: Context) = File(context.cacheDir, "camera")

    /** A file for the next photo; those never taken go. */
    fun next(context: Context): File {
        val dir = dir(context).also { it.mkdirs() }
        dir.listFiles().orEmpty().filter { it.length() == 0L }.forEach { it.delete() }
        return File(dir, "Photo ${SimpleDateFormat("yyyy-MM-dd HH-mm-ss", Locale.ROOT).format(Date())}.jpg")
    }

    /** Those taken, one an ended application left too. */
    fun taken(context: Context): List<File> =
        dir(context).listFiles().orEmpty().filter { it.length() > 0 }.sortedBy { it.name }
}

/**
 * Opens the camera; the photo goes into [folder], the one shown when it was opened. It is this
 * phone's to keep until the account has it ([Saving]): there is no other copy.
 */
@Composable
internal fun rememberCamera(folder: String, complain: (String) -> Unit, onAdded: suspend (Int) -> Unit): () -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // The application may be ended while the camera is in front.
    var into by rememberSaveable { mutableStateOf("") }
    var file by rememberSaveable { mutableStateOf("") }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { done ->
        if (!done && file.isNotEmpty()) File(file).delete()
        scope.launch {
            orSay(complain, "could not add that file") {
                val taken = Camera.taken(context)
                if (taken.isEmpty()) return@orSay
                val went = Saving.take(context, taken, into)
                if (went < taken.size) complain(context.getString(R.string.unsaved_title, taken.last().name))
                if (went > 0) onAdded(went)
            }
        }
    }
    return {
        val next = Camera.next(context)
        file = next.path
        into = folder
        try {
            camera.launch(FileProvider.getUriForFile(context, "${context.packageName}.files", next))
        } catch (none: ActivityNotFoundException) {
            complain(none.message ?: "no camera application")
        }
    }
}
