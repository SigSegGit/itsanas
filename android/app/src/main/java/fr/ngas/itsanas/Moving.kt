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

/**
 * Where files go: the account's folders, one level at a time, and a new one in the folder
 * shown. A folder exists once a file is in it, so its name is asked with the move.
 */
@Composable
internal fun MoveDialog(count: Int, from: String, onClose: () -> Unit, onMove: (String) -> Unit) {
    var asked by remember { mutableStateOf(from) }
    var level by remember { mutableStateOf<Level?>(null) }
    var new by remember { mutableStateOf("") }
    LaunchedEffect(asked) { runCatching { level = Account.level(asked) } }
    val at = level?.at.orEmpty()
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.move_title, count)) },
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
                    items(level?.folders.orEmpty(), key = { it.path }) { folder ->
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
            ) { Text(stringResource(R.string.move_confirm)) }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}
