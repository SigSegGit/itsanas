package fr.ngas.itsanas

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.CloudUpload
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.OpenInNew
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.SaveAlt
import androidx.compose.material.icons.filled.SelectAll
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun FolderRow(
    folder: KnownFolder,
    onAlways: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onMove: () -> Unit,
    onCopy: () -> Unit,
    onPrivate: () -> Unit,
    onSave: () -> Unit,
    onFree: () -> Unit,
    onOpen: () -> Unit,
) {
    Card(
        onOpen,
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .testTag("folder-row"),
    ) {
        Row(
            Modifier.padding(12.dp).fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Default.Folder, null, Modifier.padding(end = 12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    folder.name,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    buildString {
                        append(
                            if (folder.files == 1L) {
                                stringResource(R.string.tree_one_file, humanSize(folder.size))
                            } else {
                                stringResource(R.string.tree_files, folder.files, humanSize(folder.size))
                            },
                        )
                        if (folder.notHere > 0) {
                            append(" · ${stringResource(R.string.tree_not_here, folder.notHere)}")
                        }
                        if (folder.always != null) append(" · ${stringResource(R.string.always_here)}")
                    },
                    style = MaterialTheme.typography.labelSmall,
                )
            }
            FolderMenu(folder, onAlways) { line ->
                line("folder-rename", R.string.files_rename_chosen, Icons.Default.Edit, onRename)
                line("folder-move", R.string.move_chosen, Icons.Default.Folder, onMove)
                line("folder-copy", R.string.copy_chosen, Icons.Default.ContentCopy, onCopy)
                if (folder.files > 0) line("folder-private", R.string.private_move, Icons.Default.Lock, onPrivate)
                if (folder.files > 0) line("folder-save", R.string.file_save, Icons.Default.SaveAlt, onSave)
                if (folder.files > folder.notHere) line("folder-free", R.string.file_free, Icons.Default.CloudUpload, onFree)
                line("folder-delete", R.string.file_delete, Icons.Default.Delete, onDelete)
            }
        }
    }
}

/** What a folder is asked, with all that is below it. */
@Composable
private fun FolderMenu(
    folder: KnownFolder,
    onAlways: () -> Unit,
    rest: @Composable (line: @Composable (String, Int, ImageVector, () -> Unit) -> Unit) -> Unit,
) {
    var open by remember { mutableStateOf(false) }

    @Composable
    fun line(tag: String, words: Int, icon: ImageVector, act: () -> Unit) =
        MenuLine(tag, words, icon) { open = false; act() }
    IconButton({ open = true }, Modifier.testTag("folder-more")) {
        Icon(Icons.Default.MoreVert, stringResource(R.string.files_more_chosen))
        DropdownMenu(open, { open = false }) {
            // In a folder that is always here, it is changed on that one.
            if (folder.always == null || folder.always == folder.path) {
                line("folder-always", if (folder.always == null) R.string.always_on else R.string.always_off, Icons.Default.PushPin, onAlways)
            }
            rest { tag, words, icon, act -> line(tag, words, icon, act) }
        }
    }
}

@Composable
private fun MenuLine(tag: String, words: Int, icon: ImageVector, act: () -> Unit) =
    DropdownMenuItem({ Text(stringResource(words)) }, act, Modifier.testTag(tag), { Icon(icon, null) })

@Composable
internal fun FileRow(
    file: Known,
    chosen: Boolean,
    selecting: Boolean,
    onChoose: () -> Unit,
    onOpen: () -> Unit,
    onShare: () -> Unit,
    onSave: () -> Unit,
    onDetails: () -> Unit,
    onFree: () -> Unit,
    onRename: () -> Unit,
    onPrivate: () -> Unit,
    onDelete: () -> Unit,
    /** Where it is, for a list that is not one folder's. */
    folder: String = "",
    /** What a tap does instead of opening it in another application. */
    onLook: (() -> Unit)? = null,
) {
    val tapped = onLook ?: onOpen
    val pressed by rememberUpdatedState(onChoose)
    val tap by rememberUpdatedState(if (selecting) onChoose else tapped)
    val choose = stringResource(R.string.photo_pick)
    val opening = stringResource(if (file.within) R.string.file_open else R.string.file_fetch)
    val context = LocalContext.current
    Card(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .testTag("file-row")
            // A tap opens the file, a long press chooses it; once one is chosen, a tap chooses or drops another.
            // Kept through a change of the file under the finger: started again, it lost the press.
            .pointerInput(file.path) {
                detectTapGestures(onLongPress = { pressed() }, onTap = { tap() })
            }
            // The same without a finger: TalkBack does only what a row says it can.
            .semantics(mergeDescendants = true) {
                onLongClick(choose) { onChoose(); true }
                if (selecting) {
                    selected = chosen
                    onClick(choose) { onChoose(); true }
                } else {
                    onClick(opening) { tapped(); true }
                }
            },
        colors = if (chosen) {
            CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer)
        } else {
            CardDefaults.cardColors()
        },
    ) {
        Row(
            Modifier.padding(12.dp).fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (chosen) {
                Icon(
                    Icons.Default.CheckCircle,
                    // The row says it is selected.
                    null,
                    Modifier.padding(end = 8.dp),
                )
            } else {
                FileFace(file)
            }
            Column(Modifier.weight(1f)) {
                Text(
                    file.name,
                    style = MaterialTheme.typography.bodyLarge,
                    // Whole, but for the longest: files of one folder often differ by their last letters.
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    buildString {
                        append(humanSize(file.size))
                        // The recent files say it as "an hour ago", with the machine.
                        if (file.by == null) changedOn(context, file.modifiedUnix)?.let { append(" · $it") }
                        if (!file.within) append(" · ${stringResource(R.string.file_not_here)}")
                        if (file.always != null) append(" · ${stringResource(R.string.always_here)}")
                        if (folder.isNotEmpty()) append(" · $folder")
                        file.by?.let {
                            append(" · $it, ${android.text.format.DateUtils.getRelativeTimeSpanString(file.at * 1000)}")
                        }
                    },
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!selecting) FileMenu(file, onOpen, onShare, onSave, onDetails, onFree, onRename, onPrivate, onDelete)
        }
    }
}

/** What a file is asked: in one menu, since four buttons beside a name left it a few letters. */
@Composable
private fun FileMenu(
    file: Known,
    onOpen: () -> Unit,
    onShare: () -> Unit,
    onSave: () -> Unit,
    onDetails: () -> Unit,
    onFree: () -> Unit,
    onRename: () -> Unit,
    onPrivate: () -> Unit,
    onDelete: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }

    @Composable
    fun line(tag: String, words: Int, icon: ImageVector, act: () -> Unit) =
        MenuLine(tag, words, icon) { open = false; act() }
    IconButton({ open = true }, Modifier.testTag("file-more")) {
        Icon(Icons.Default.MoreVert, stringResource(R.string.files_more_chosen))
        DropdownMenu(open, { open = false }) {
            if (file.within) {
                line("file-open", R.string.file_open, Icons.Default.OpenInNew, onOpen)
            } else {
                line("file-open", R.string.file_fetch, Icons.Default.CloudDownload, onOpen)
            }
            line("file-share", R.string.file_share, Icons.Default.Share, onShare)
            line("file-save", R.string.file_save, Icons.Default.SaveAlt, onSave)
            line("file-details", R.string.photo_details, Icons.Default.Info, onDetails)
            if (file.here && file.always == null) {
                line("file-free", R.string.file_free, Icons.Default.CloudUpload, onFree)
            }
            line("file-rename", R.string.files_rename_chosen, Icons.Default.Edit, onRename)
            line("file-private", R.string.private_move, Icons.Default.Lock, onPrivate)
            line("file-delete", R.string.file_delete, Icons.Default.Delete, onDelete)
        }
    }
}

/** What a delete asks, in the words of this phone's rules: one file named, several counted. */
@Composable
internal fun DeleteDialog(
    files: List<Known>,
    onKeep: () -> Unit,
    shared: Boolean = false,
    /** For a folder, whose files are not listed here. */
    title: String? = null,
    onDelete: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onKeep,
        title = {
            Text(
                title ?: if (files.size == 1) {
                    stringResource(R.string.delete_title, files[0].name)
                } else {
                    stringResource(R.string.delete_title_many, files.size)
                },
            )
        },
        text = {
            val rules = Trash.rules
            Text(
                (if (shared) stringResource(R.string.delete_shared) + "\n\n" else "") + when (rules.mode) {
                    "direct" -> stringResource(R.string.delete_body_direct)
                    "local" -> stringResource(R.string.delete_body_local)
                    else -> stringResource(R.string.delete_body, rules.days)
                },
            )
        },
        confirmButton = {
            TextButton(onDelete, Modifier.testTag("delete-confirm")) { Text(stringResource(R.string.delete_everywhere)) }
        },
        dismissButton = { TextButton(onKeep) { Text(stringResource(R.string.delete_keep)) } },
    )
}

/** Every version of one file, newest first; one held here and not current can come back. */
@Composable
internal fun VersionsDialog(file: Known, onClose: () -> Unit, onBack: (String) -> Unit) {
    var listed by remember(file.path) { mutableStateOf<org.json.JSONArray?>(null) }
    LaunchedEffect(file.path) {
        val read = withContext(Dispatchers.IO) {
            runCatching { org.json.JSONObject(Native.versions(file.path)).getJSONArray("versions") }
                .getOrDefault(org.json.JSONArray())
        }
        // Written on the main thread and read below, outside the dialog: a list read
        // only inside the dialog's own window, written from the reading thread before
        // that window watched it, stayed "Reading the account…" for good once the
        // core answered at once (PR 491, VersionsTest).
        withContext(Dispatchers.Main) { listed = read }
    }
    val versions = listed
    val format = remember { java.text.DateFormat.getDateTimeInstance(java.text.DateFormat.MEDIUM, java.text.DateFormat.SHORT) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.versions_title, file.name)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (versions == null) {
                    Text(stringResource(R.string.versions_reading))
                } else {
                    for (at in 0 until versions.length()) {
                        val version = versions.getJSONObject(at)
                        Row(Modifier.fillMaxWidth().testTag("version-row"), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(format.format(java.util.Date(version.getLong("modified") * 1000)))
                                Text(
                                    buildString {
                                        append(humanSize(version.getLong("size")))
                                        if (version.getBoolean("current")) append(" · ${stringResource(R.string.versions_current)}")
                                        if (!version.getBoolean("here")) append(" · ${stringResource(R.string.file_not_here)}")
                                    },
                                    style = MaterialTheme.typography.labelSmall,
                                )
                            }
                            if (version.getBoolean("here") && !version.getBoolean("current")) {
                                TextButton({ onBack(version.getString("id")) }, Modifier.testTag("version-back-$at")) {
                                    Text(stringResource(R.string.versions_back))
                                }
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

/**
 * The bar over the list while files are chosen: how many, drop them all, then what to
 * do with them. Five buttons at most: a phone can be 320 dp wide, and with seven the
 * count had no room, broke at each letter and pushed the files off the screen.
 */
@Composable
internal fun ChosenBar(
    count: Int,
    onNone: () -> Unit,
    onFree: () -> Unit,
    onDelete: () -> Unit,
    onRename: (() -> Unit)?,
    onVersions: (() -> Unit)?,
    onAll: () -> Unit,
    onSave: () -> Unit,
    onSend: () -> Unit,
    onMove: () -> Unit,
    onCopy: () -> Unit,
    onPrivate: () -> Unit,
    /** Whether the files chosen are to be always here from now on, or no longer. */
    always: Boolean,
    onAlways: () -> Unit,
    onShare: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onNone, Modifier.testTag("files-choose-none")) {
            Icon(Icons.Default.Close, stringResource(R.string.files_choose_none))
        }
        Text(
            stringResource(R.string.files_chosen, count),
            Modifier.weight(1f).testTag("files-chosen"),
            style = MaterialTheme.typography.titleSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        IconButton(onShare, Modifier.testTag("files-share-chosen")) {
            Icon(Icons.Default.Share, stringResource(R.string.files_share_chosen))
        }
        IconButton(onFree, Modifier.testTag("files-free-chosen")) {
            Icon(Icons.Default.CloudUpload, stringResource(R.string.files_free_chosen))
        }
        IconButton(onDelete, Modifier.testTag("files-delete-chosen")) {
            Icon(Icons.Default.Delete, stringResource(R.string.files_delete_chosen))
        }
        ChosenMenu(onAll, onSave, onSend, onMove, onCopy, onPrivate, onRename, onVersions, always, onAlways)
    }
}

/** What is done less often with the files chosen. A new name, which moves a file too, and versions are for one alone. */
@Composable
private fun ChosenMenu(
    onAll: () -> Unit,
    onSave: () -> Unit,
    onSend: () -> Unit,
    onMove: () -> Unit,
    onCopy: () -> Unit,
    onPrivate: () -> Unit,
    onRename: (() -> Unit)?,
    onVersions: (() -> Unit)?,
    always: Boolean,
    onAlways: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }

    @Composable
    fun line(tag: String, words: Int, icon: ImageVector, act: () -> Unit) =
        MenuLine(tag, words, icon) { open = false; act() }
    IconButton({ open = true }, Modifier.testTag("files-more-chosen")) {
        Icon(Icons.Default.MoreVert, stringResource(R.string.files_more_chosen))
        DropdownMenu(open, { open = false }) {
            line("files-choose-all", R.string.files_choose_all, Icons.Default.SelectAll, onAll)
            line("files-save-chosen", R.string.file_save, Icons.Default.SaveAlt, onSave)
            line("files-send-chosen", R.string.member_send, Icons.Default.PersonAdd, onSend)
            line("files-move-chosen", R.string.move_chosen, Icons.Default.Folder, onMove)
            line("files-copy-chosen", R.string.copy_chosen, Icons.Default.ContentCopy, onCopy)
            line("files-private-chosen", R.string.private_move, Icons.Default.Lock, onPrivate)
            line("files-always-chosen", if (always) R.string.always_on else R.string.always_off, Icons.Default.PushPin, onAlways)
            onRename?.let { line("files-rename-chosen", R.string.files_rename_chosen, Icons.Default.Edit, it) }
            onVersions?.let { line("files-versions-chosen", R.string.files_versions_chosen, Icons.Default.History, it) }
        }
    }
}
