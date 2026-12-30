package fr.ngas.itsanas

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberCoroutineScope

/** The photo [first] of the list [files] on the whole screen, the others of the list a swipe away. */
@Composable
internal fun FilesViewer(
    files: List<Known>,
    first: String,
    onChanged: suspend () -> Unit,
    complain: (String) -> Unit,
    onClose: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    // Those of the list when it opened, as they are now.
    val seen = remember { files.mapNotNull { it.photo()?.path } }
    var stars by remember { mutableStateOf(emptySet<String>()) }
    suspend fun readStars() {
        runCatching { stars = Photos.library().favourites }
    }
    LaunchedEffect(Unit) { readStars() }
    PhotoView(
        photos = remember(files) {
            val now = files.associateBy { it.path }
            seen.mapNotNull { now[it]?.photo() }
        },
        first = remember { seen.indexOf(first).coerceAtLeast(0) },
        favourites = stars,
        onChanged = {
            onChanged()
            readStars()
        },
        onClose = { changed ->
            onClose()
            if (changed) scope.launch { onChanged() }
        },
        complain = complain,
    )
}
