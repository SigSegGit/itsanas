package fr.ngas.itsanas

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/**
 * Some of the library under one name: an album, the favourites, or these days [years]
 * ago. [photos] are places in [Library.photos].
 */
data class Shelf(
    val id: String,
    val name: String,
    val years: Int,
    val photos: List<Int>,
    /** Who an album is shared with, or comes from. */
    val with: List<With> = emptyList(),
    /** Whether photos may be put in it, and taken out. */
    val add: Boolean = true,
) {
    /** One share: with whom, whether this account [gives] it, whether the other side may add. */
    data class With(val id: String, val name: String, val gives: Boolean, val mayEdit: Boolean)

    /** Made and named by the person. */
    val album: Boolean get() = years == 0 && id != Albums.FAVOURITES

    /** An album that came from somebody else is theirs to give. */
    val mine: Boolean get() = with.all { it.gives }

    companion object {
        const val YEARS = "years:"
    }
}

/** The account's albums (`itsanas_store::albums`): the same on every device. */
object Albums {
    const val FAVOURITES = "favourites"

    private suspend fun ask(what: String, vararg fields: Pair<String, Any>): String = withContext(Dispatchers.IO) {
        val asked = JSONObject().put("do", what)
        fields.forEach { (name, value) -> asked.put(name, value) }
        JSONObject(Native.album(asked.toString())).getString("id")
    }

    suspend fun create(name: String, paths: Collection<String>) = ask("create", "name" to name, "paths" to JSONArray(paths))

    suspend fun rename(id: String, name: String) = ask("rename", "id" to id, "name" to name)

    /** The album, never its photos. */
    suspend fun delete(id: String) = ask("delete", "id" to id)

    suspend fun add(id: String, paths: Collection<String>) = ask("add", "id" to id, "paths" to JSONArray(paths))

    suspend fun remove(id: String, paths: Collection<String>) = ask("remove", "id" to id, "paths" to JSONArray(paths))
}

@Composable
internal fun shelfName(shelf: Shelf): String = when {
    shelf.years > 0 -> pluralStringResource(R.plurals.photos_years_ago, shelf.years, shelf.years)
    shelf.id == Albums.FAVOURITES -> stringResource(R.string.photos_favourites)
    else -> shelf.name
}

/** What is above the months: these days in other years, the favourites, the albums. */
@Composable
internal fun Shelves(library: Library, onOpen: (Shelf) -> Unit) {
    LazyRow(
        Modifier.fillMaxWidth().testTag("photos-shelves"),
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(library.shelf, key = { it.id }) { shelf ->
            Column(Modifier.width(120.dp).clickable { onOpen(shelf) }.testTag("photos-shelf")) {
                Cover(shelf.photos.firstOrNull()?.let { library.photos[it] }, shelf)
                Text(
                    shelfName(shelf),
                    Modifier.padding(top = 6.dp),
                    style = MaterialTheme.typography.labelLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    pluralStringResource(R.plurals.photos_count, shelf.photos.size, shelf.photos.size) +
                        if (shelf.with.isEmpty()) "" else " ⇄",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun Cover(photo: Photo?, shelf: Shelf) {
    val context = LocalContext.current
    var picture by remember(photo?.key) { mutableStateOf(photo?.let { Thumbs.ready(it) }) }
    LaunchedEffect(photo?.key, photo?.where) {
        if (picture == null && photo != null) picture = Thumbs.of(context, photo)
    }
    Box(
        Modifier
            .size(120.dp)
            .clip(MaterialTheme.shapes.medium)
            .background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        val drawn = picture
        if (drawn != null) {
            Image(remember(drawn) { drawn.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            val icon = when {
                shelf.years > 0 -> Icons.Default.History
                shelf.album -> Icons.Default.PhotoLibrary
                else -> Icons.Default.Star
            }
            Icon(icon, null, Modifier.size(32.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** Which album the photos chosen go to: one there is, or one made for them. */
@Composable
internal fun AlbumDialog(albums: List<Shelf>, onAlbum: (String) -> Unit, onNew: (String) -> Unit, onClose: () -> Unit) {
    var name by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.album_add)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                NameField(name, R.string.album_new) { name = it }
                LazyColumn(Modifier.heightIn(max = 280.dp)) {
                    items(albums, key = { it.id }) { album ->
                        ListItem(
                            { Text(album.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            Modifier.clickable { onAlbum(album.id) }.testTag("album-one"),
                            leadingContent = { Icon(Icons.Default.PhotoLibrary, null) },
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton({ onNew(name) }, Modifier.testTag("album-create"), name.isNotBlank()) {
                Text(stringResource(R.string.album_create))
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
internal fun RenameAlbum(album: Shelf, onName: (String) -> Unit, onClose: () -> Unit) {
    var name by remember { mutableStateOf(album.name) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.album_rename)) },
        text = { NameField(name, R.string.album_name) { name = it } },
        confirmButton = {
            TextButton({ onName(name) }, Modifier.testTag("album-renamed"), name.isNotBlank()) {
                Text(stringResource(R.string.album_rename))
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun NameField(name: String, label: Int, onName: (String) -> Unit) {
    OutlinedTextField(
        name,
        { onName(it.take(60)) },
        Modifier.fillMaxWidth().testTag("album-name"),
        label = { Text(stringResource(label)) },
        singleLine = true,
    )
}
