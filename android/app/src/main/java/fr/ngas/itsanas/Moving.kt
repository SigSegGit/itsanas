package fr.ngas.itsanas

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** What goes to another folder, itself or a copy of it: files, or one [folder] by its name. */
internal class Placing(val paths: List<String>, val folder: String? = null, val copy: Boolean = false) {
    /** Do it; how many files were copied. */
    suspend fun into(at: String): Int = withContext(Dispatchers.IO) {
        when {
            copy -> JSONObject(Native.copyInto(JSONArray(paths).toString(), at)).getInt("copied")
            folder != null -> {
                val to = if (at.isEmpty()) folder else "$at/$folder"
                if (to != paths[0]) Native.rename(paths[0], to)
                0
            }
            else -> {
                Native.moveInto(JSONArray(paths).toString(), at)
                0
            }
        }
    }

    /** A folder does not go inside itself; its copy may. */
    fun canGoTo(at: String): Boolean = copy || folder == null || (at != paths[0] && !at.startsWith(paths[0] + "/"))
}

/**
 * Where files go: the account's folders, one level at a time, and a new one in the folder
 * shown. A folder exists once a file is in it, so its name is asked with the move.
 */
@Composable
internal fun MoveDialog(what: Placing, from: String, onClose: () -> Unit, onMove: (String) -> Unit) {
    var asked by remember { mutableStateOf(from) }
    var level by remember { mutableStateOf<Level?>(null) }
    var new by remember { mutableStateOf("") }
    LaunchedEffect(asked) { runCatching { level = Account.level(asked) } }
    val at = level?.at.orEmpty()
    AlertDialog(
        onDismissRequest = onClose,
        title = {
            Text(
                when {
                    what.folder != null -> stringResource(if (what.copy) R.string.copy_folder_title else R.string.move_folder_title, what.folder)
                    what.copy -> stringResource(R.string.copy_title, what.paths.size)
                    else -> stringResource(R.string.move_title, what.paths.size)
                },
            )
        },
        text = {
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (at.isNotEmpty()) {
                        IconButton({ asked = at.substringBeforeLast('/', "") }, Modifier.testTag("move-up")) {
                            Icon(Icons.Default.ArrowUpward, stringResource(R.string.tree_up))
                        }
                    }
                    Text(at.ifEmpty { stringResource(R.string.move_top) }, Modifier.testTag("move-at"))
                }
                LazyColumn(Modifier.heightIn(max = 220.dp)) {
                    items(level?.folders.orEmpty().filter { what.canGoTo(it.path) }, key = { it.path }) { folder ->
                        Row(
                            Modifier.fillMaxWidth().clickable { asked = folder.path }.padding(vertical = 12.dp).testTag("move-folder"),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Default.Folder, null, Modifier.padding(end = 12.dp))
                            Text(folder.name)
                        }
                    }
                }
                OutlinedTextField(
                    new,
                    { new = it },
                    Modifier.fillMaxWidth().testTag("move-new"),
                    label = { Text(stringResource(R.string.move_new)) },
                    singleLine = true,
                )
            }
        },
        confirmButton = {
            TextButton(
                { onMove(listOf(at, new.trim().trim('/')).filter { it.isNotEmpty() }.joinToString("/")) },
                Modifier.testTag("move-confirm"),
                enabled = level != null,
            ) { Text(stringResource(if (what.copy) R.string.copy_confirm else R.string.move_confirm)) }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}
