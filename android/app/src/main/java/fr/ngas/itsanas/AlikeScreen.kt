package fr.ngas.itsanas

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * The photos that look alike, group by group ([Alike]): a tap says which to keep, the largest
 * to begin with, and the others go to the trash once the person confirms.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AlikeScreen(onClose: () -> Unit, complain: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var groups by remember { mutableStateOf<List<List<Photo>>?>(null) }
    var looked by remember { mutableIntStateOf(0) }
    var toLook by remember { mutableIntStateOf(0) }
    var doomed by remember { mutableStateOf(emptyList<Photo>()) }
    // Whether a photo is kept, for those the person touched: else the first of its group is.
    val said = remember { mutableStateMapOf<String, Boolean>() }
    BackHandler(onBack = onClose)

    fun kept(group: List<Photo>, photo: Photo) = said[photo.path] ?: (photo === group.first())
    fun act(what: suspend () -> Unit) {
        scope.launch {
            try {
                what()
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: "could not read the account")
            }
        }
    }

    LaunchedEffect(Unit) {
        try {
            val found = Alike.find()
            groups = found.groups
            if (found.unseen.isNotEmpty()) {
                toLook = found.unseen.size
                Alike.look(context, found.unseen) { looked = it }
                toLook = 0
                groups = Alike.find().groups
            }
        } catch (left: CancellationException) {
            throw left
        } catch (error: Exception) {
            toLook = 0
            complain(error.message ?: "could not read the account")
        }
    }

    Scaffold(
        Modifier.testTag("alike"),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.alike_title)) },
                navigationIcon = {
                    IconButton(onClose, Modifier.testTag("alike-back")) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            if (toLook > 0) {
                LinearProgressIndicator({ looked.toFloat() / toLook }, Modifier.fillMaxWidth())
                Text(stringResource(R.string.alike_looking, looked, toLook), Modifier.padding(16.dp).testTag("alike-looking"))
            }
            val shown = groups
            when {
                shown == null -> Centred { androidx.compose.material3.CircularProgressIndicator() }
                shown.isEmpty() && toLook == 0 -> Centred {
                    Text(stringResource(R.string.alike_none), Modifier.padding(32.dp).testTag("alike-none"))
                }
                else -> LazyColumn(
                    Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    if (shown.isNotEmpty()) {
                        item("about") {
                            Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                                Text(stringResource(R.string.alike_about), style = MaterialTheme.typography.bodyMedium)
                                val all = shown.map { group -> group to group.filterNot { kept(group, it) } }
                                    .filter { (group, going) -> going.size < group.size }
                                    .flatMap { it.second }
                                if (shown.size > 1 && all.isNotEmpty()) {
                                    OutlinedButton({ doomed = all }, Modifier.testTag("alike-all")) {
                                        Text(deleteLabel(all))
                                    }
                                }
                            }
                        }
                    }
                    items(shown, key = { it.first().path }) { group ->
                        Group(
                            group,
                            kept = { kept(group, it) },
                            onTap = { said[it.path] = !kept(group, it) },
                            onKeep = {
                                act {
                                    Alike.keep(group)
                                    groups = groups?.filterNot { it === group }
                                }
                            },
                            onDelete = { doomed = it },
                        )
                    }
                }
            }
        }
    }

    doomed.takeIf { it.isNotEmpty() }?.let { photos ->
        DeleteDialog(photos.map { it.known }, { doomed = emptyList() }) {
            doomed = emptyList()
            act {
                if ("waiting" in Trash.putMany(photos.flatMap { it.paths })) complain(context.getString(R.string.delete_waiting))
                groups = Alike.find().groups
            }
        }
    }
    LaunchedEffect(Unit) { runCatching { Trash.readRules() } }
}

@Composable
private fun deleteLabel(photos: List<Photo>): String = stringResource(
    R.string.alike_delete,
    photos.size,
    Formatter.formatShortFileSize(LocalContext.current, photos.sumOf { it.size }),
)

@Composable
private fun Group(
    group: List<Photo>,
    kept: (Photo) -> Boolean,
    onTap: (Photo) -> Unit,
    onKeep: () -> Unit,
    onDelete: (List<Photo>) -> Unit,
) {
    val going = group.filterNot(kept)
    Column(Modifier.testTag("alike-group"), Arrangement.spacedBy(4.dp)) {
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(group, key = { it.path }) { photo -> One(photo, kept(photo)) { onTap(photo) } }
        }
        Row(Modifier.padding(horizontal = 8.dp)) {
            // Never the whole group: a photo deleted with all those like it is lost, not sorted.
            if (going.isNotEmpty() && going.size < group.size) {
                TextButton({ onDelete(going) }, Modifier.testTag("alike-delete")) { Text(deleteLabel(going)) }
            }
            TextButton(onKeep, Modifier.testTag("alike-keep")) { Text(stringResource(R.string.alike_keep)) }
        }
    }
}

@Composable
private fun One(photo: Photo, kept: Boolean, onTap: () -> Unit) {
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0]
    var picture by remember(photo.key) { mutableStateOf(Thumbs.ready(photo)) }
    LaunchedEffect(photo.key) { if (picture == null) picture = Thumbs.of(context, photo) }
    val green = MaterialTheme.colorScheme.primary
    Column(Modifier.clickable(onClick = onTap).testTag("alike-photo"), Arrangement.spacedBy(2.dp)) {
        Box(
            Modifier
                .size(132.dp)
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .then(if (kept) Modifier.border(3.dp, green) else Modifier)
                .semantics {
                    contentDescription = photo.name
                    selected = kept
                },
        ) {
            picture?.let {
                Image(it.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, alpha = if (kept) 1f else 0.55f)
            }
            if (kept) Icon(Icons.Default.CheckCircle, null, Modifier.align(Alignment.TopEnd).padding(6.dp), green)
        }
        Text(takenOn(photo.taken, locale), style = MaterialTheme.typography.labelSmall)
        Text(
            Formatter.formatShortFileSize(context, photo.size) + " · " +
                stringResource(if (kept) R.string.alike_kept else R.string.alike_goes),
            style = MaterialTheme.typography.labelSmall,
        )
    }
}
