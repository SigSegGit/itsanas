package fr.ngas.itsanas

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Files(
    shared: List<Uri>,
    onTaken: () -> Unit,
    onSettings: () -> Unit,
    bottomBar: @Composable () -> Unit,
    complain: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }

    // The folder on screen. The account answers with the nearest one still there.
    var level by remember { mutableStateOf(Level("", emptyList(), emptyList())) }
    var status by remember { mutableStateOf<Status?>(null) }
    var busy by remember { mutableStateOf(false) }
    // How many files a delete is taking, while it runs.
    var deleting by remember { mutableStateOf(0) }
    // The files a delete asks about: one from its row, or every chosen one.
    var confirmDelete by remember { mutableStateOf(emptyList<Known>()) }
    var renaming by remember { mutableStateOf<Known?>(null) }
    var versionsOf by remember { mutableStateOf<Known?>(null) }
    var deletingFolder by remember { mutableStateOf<KnownFolder?>(null) }
    var moving by remember { mutableStateOf(emptyList<String>()) }
    var newFolder by remember { mutableStateOf(false) }
    // The files to write out, once the person says where.
    var saving by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    // How far adding or writing out several is.
    var done by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    var trashOpen by remember { mutableStateOf(false) }
    // The files to send to another member, once their account is named.
    var giving by remember { mutableStateOf(emptyList<String>()) }
    // Counted up when the offers of others may have changed.
    var looked by remember { mutableStateOf(0) }
    // The words searched, and what they found: shown in the place of the folder.
    var asked by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<Found?>(null) }
    val searching = asked.isNotBlank()
    // The files that came or changed last, in the place of the folder too.
    var recent by remember { mutableStateOf<List<Known>?>(null) }
    var order by remember { mutableStateOf(Order.kept(context)) }
    val shown = remember(level, order) { order.of(level) }
    val files = if (searching) found?.files.orEmpty() else recent ?: shown.files
    // The file whose details are on the screen.
    var detailed by remember { mutableStateOf<Known?>(null) }
    // Files chosen by a long press, to share together. Only files on the screen.
    var chosen by remember { mutableStateOf(emptySet<String>()) }

    // The folder on screen again, or the [folder] the person opens.
    suspend fun refresh(folder: String? = null) {
        val here = level.at
        val read = Account.level(folder ?: here)
        level = if (folder == null) level.readAgain(here, read) else read
        if (asked.isNotBlank()) found = Account.find(asked, again = true)
        if (folder != null) recent = null
        if (recent != null) recent = Account.recent()
        val listed = if (asked.isNotBlank()) found?.files.orEmpty() else recent ?: level.files
        chosen = chosen.filter { path -> listed.any { it.path == path } }.toSet()
        status = Account.status()
        looked++
        // What a delete does here, before the person deletes anything.
        runCatching { Trash.readRules() }
    }

    // A round now, as the button does: in the background the next one can be two
    // hours away, and a person who adds a file and leaves believes it has left too.
    // A round nobody asked for says why it failed without stopping them: the first
    // file on a first device has no machine to reach, and it was added all the same.
    suspend fun syncOnce(asked: Boolean = false) {
        // Its own coroutine: awaited, a line still showing when the person leaves is
        // cancelled inside these catches, and escapes to callers that catch everything.
        fun tell(line: String) {
            scope.launch { snackbar.showSnackbar(line) }
        }
        try {
            val (answer, plan) = round(context)
            refresh()
            tell(roundLine(context, answer, plan))
        } catch (left: CancellationException) {
            // The person left this screen mid-round. That is no failure, and the
            // callers catching everything would put it in a dialog over the next one.
        } catch (error: Throwable) {
            val why = error.message ?: "the round failed"
            if (asked) complain(why) else tell(why)
        }
    }

    // What the person asked for; [bar]: the line under the title moves meanwhile.
    fun act(otherwise: String, bar: Boolean = false, what: suspend () -> Unit) {
        scope.launch {
            if (bar) busy = true
            try {
                orSay(complain, otherwise, what)
            } finally {
                if (bar) busy = false
            }
        }
    }

    fun open(folder: String) = act("could not read the account") { refresh(folder) }

    // Back climbs the folders before it leaves the application.
    BackHandler(level.at.isNotEmpty() && !searching) { open(level.at.substringBeforeLast('/', "")) }
    BackHandler(searching) { asked = "" }

    BackHandler(recent != null && !searching) { recent = null }

    // One goes back to the limit, or stays whatever it says and comes at once.
    fun always(paths: List<String>, on: Boolean) = act("could not change it", bar = true) {
        paths.forEach { Account.always(it, on) }
        chosen = emptySet()
        refresh()
        scope.launch { snackbar.showSnackbar(context.getString(if (on) R.string.always_said else R.string.always_over)) }
        if (on) syncOnce()
    }

    // As the person types: the last letters only, once they pause.
    LaunchedEffect(asked) {
        chosen = emptySet()
        if (asked.isBlank()) {
            found = null
            withContext(Dispatchers.IO) { Native.findOver() }
        } else {
            delay(TYPING_MS)
            try {
                // The account is listed at the first letter, and read again from memory after it.
                found = Account.find(asked, again = found == null)
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: "could not read the account")
            }
        }
    }

    LaunchedEffect(Unit) {
        orSay(complain, "could not read the account") {
            refresh()
            // Anything shared into the application on this launch goes in
            // straight away: the person already chose, and asking again is a
            // second decision for the same intention.
            val added = shared.count { uri ->
                // Taken first, and seen through if the person leaves meanwhile:
                // this screen drawn again goes on with the next one.
                currentCoroutineContext().ensureActive()
                withContext(NonCancellable) {
                    // Words are offered again until they are in: this app has the only copy.
                    val words = uri.scheme == "file"
                    if (!words) onTaken()
                    addShared(context, uri, complain).also { went -> if (words && went) onTaken() }
                }
            }
            if (added > 0) {
                refresh()
                snackbar.showSnackbar(context.getString(R.string.files_added, added))
                syncOnce()
            }
        }
    }

    // What is left goes down while somebody looks at it.
    LaunchedEffect(status?.let { it.leftBytes > 0 }) {
        while (status?.let { it.leftBytes > 0 } == true) {
            delay(LEFT_LOOK_MS)
            runCatching { status = Account.status() }
        }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        act("could not add that file", bar = true) {
            val refused = addPicked(context, uris, level.at) { done = it to uris.size }
            done = null
            refresh()
            if (refused.isNotEmpty()) complain(refused.joinToString("\n"))
            if (uris.size > 1) scope.launch { snackbar.showSnackbar(context.getString(R.string.files_added, uris.size - refused.size)) }
            syncOnce()
        }
    }

    // Written out for the other applications: one under a name the person sees, several into a folder.
    fun saved(what: suspend (List<Known>) -> List<String>) {
        val paths = saving
        saving = arrayListOf()
        act("could not save it", bar = true) {
            val files = SaveOut.now(paths)
            val refused = try {
                what(files)
            } finally {
                done = null
            }
            chosen = emptySet()
            refresh()
            if (refused.isNotEmpty()) complain(refused.joinToString("\n"))
            else snackbar.showSnackbar(context.getString(R.string.files_saved, files.size))
        }
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { target ->
        if (target != null) saved { SaveOut.one(context, it.singleOrNull(), target); emptyList() }
    }
    val saveFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) saved { files -> SaveOut.many(context, files, tree) { done = it to files.size } }
    }
    fun save(files: List<Known>) {
        saving = ArrayList(files.map { it.path })
        if (files.size == 1) saver.launch(files[0].name) else saveFolder.launch(null)
    }

    // Said with the way back, and not waited for by what follows.
    fun wentToTrash(paths: List<String>) = act("the trash did not answer") {
        if (offerBack(context, snackbar, paths)) refresh()
    }

    var folderLine by remember { mutableStateOf(PhoneFolder.line(context)) }
    // A folder copies in the background: the screen stays usable, says how far it
    // is, and shows the new files once it is done.
    val importing by PhoneFolder.importing.collectAsState()
    var wasImporting by remember { mutableStateOf(false) }
    LaunchedEffect(importing.running) {
        if (wasImporting && !importing.running) {
            importing.failure?.let { complain(it) }
            try {
                refresh()
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                complain(error.message ?: "could not read the account")
            }
            syncOnce()
        }
        wasImporting = importing.running
    }
    val folderPicker = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree()
    ) { tree ->
        if (tree == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            try {
                val name = PhoneFolder.choose(context, tree)
                Background.arm(context)
                folderLine = PhoneFolder.line(context)
                // Said once, and gone: the list of the folders is in Settings.
                scope.launch { snackbar.showSnackbar(context.getString(R.string.phone_folder_on, name)) }
                PhoneFolder.syncInBackground(context)
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                complain(error.message ?: "could not read the account")
            } finally {
                busy = false
            }
        }
    }

    Scaffold(
        bottomBar = bottomBar,
        snackbarHost = { SnackbarHost(snackbar) { Snackbar(it, Modifier.testTag("files-told")) } },
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        // One line: with three buttons beside it, a long name wrapped
                        // and the line under it was cut in half (seen on a screenshot).
                        Text(
                            status?.username ?: "ITSaNAS",
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        status?.let {
                            Text(
                                stringResource(R.string.files_summary, it.here, it.notHere, humanSize(it.bytesOnDisk)),
                                style = MaterialTheme.typography.labelSmall,
                            )
                        }
                    }
                },
                actions = {
                    IconButton({ trashOpen = true }, Modifier.testTag("trash-open")) {
                        Icon(Icons.Default.Delete, stringResource(R.string.trash_title))
                    }
                    IconButton(
                        { folderPicker.launch(null) },
                        Modifier.testTag("phone-folder"),
                    ) {
                        Icon(Icons.Default.Folder, stringResource(R.string.phone_folder_choose))
                    }
                    IconButton({ act("the round failed", bar = true) { syncOnce(asked = true) } }) { Icon(Icons.Default.Refresh, stringResource(R.string.files_sync)) }
                    IconButton(onSettings, Modifier.testTag("files-settings")) {
                        Icon(Icons.Default.Settings, stringResource(R.string.files_settings))
                    }
                },
            )
        },
        floatingActionButton = {
            FloatingActionButton({ picker.launch(arrayOf("*/*")) }, Modifier.testTag("files-add")) {
                Icon(Icons.Default.Add, stringResource(R.string.files_add))
            }
        },
    ) { padding ->
        Column(Modifier.padding(padding).consumeWindowInsets(padding).imePadding().fillMaxSize()) {
            if (searching || level.folders.isNotEmpty() || level.files.isNotEmpty()) {
                SearchField(asked, { act("could not read the account") { recent = Account.recent() } }) { asked = it }
            }
            // The keyboard is open: what was found has the room.
            if (!searching) {
                Offers(looked, { scope.launch { snackbar.showSnackbar(it) } }, complain) { syncOnce() }
                status?.let { Notices(it, folderLine, importing) }
            }
            // Over what follows, and with no room of its own: a row that moves as a
            // finger comes down is another, and a small screen shows one less.
            Box(Modifier.fillMaxWidth().zIndex(1f).height(0.dp).wrapContentHeight(Alignment.Top, unbounded = true)) {
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            done?.takeIf { it.second > 1 }?.let { (at, of) ->
                Text(stringResource(R.string.files_done, at, of), Modifier.padding(horizontal = 16.dp).testTag("files-done"))
            }
            if (deleting > 0) {
                Text(
                    stringResource(R.string.deleting_n, deleting),
                    Modifier.padding(horizontal = 16.dp).testTag("deleting"),
                )
            }

            found?.takeIf { searching }?.let {
                Text(
                    when {
                        it.count == 0 -> stringResource(R.string.search_none)
                        it.count > it.files.size -> stringResource(R.string.search_first, it.files.size, it.count)
                        else -> stringResource(R.string.search_found, it.count)
                    },
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp).testTag("search-said"),
                    style = MaterialTheme.typography.labelSmall,
                )
            }

            if (recent != null && !searching) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton({ recent = null }, Modifier.testTag("recent-close")) {
                        Icon(Icons.Default.Close, stringResource(R.string.recent_close))
                    }
                    Text(stringResource(R.string.recent_title), Modifier.testTag("recent-at"), style = MaterialTheme.typography.titleSmall)
                }
            }
            if (!searching && recent == null && (level.at.isNotEmpty() || level.folders.isNotEmpty() || level.files.isNotEmpty())) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (level.at.isEmpty()) {
                        Spacer(Modifier.weight(1f))
                    } else {
                        IconButton(
                            { open(level.at.substringBeforeLast('/', "")) },
                            Modifier.testTag("tree-up"),
                        ) {
                            Icon(Icons.Default.ArrowUpward, stringResource(R.string.tree_up))
                        }
                        Text(
                            level.at,
                            Modifier.weight(1f).testTag("tree-at"),
                            style = MaterialTheme.typography.titleSmall,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    IconButton({ newFolder = true }, Modifier.testTag("files-new-folder")) {
                        Icon(Icons.Default.CreateNewFolder, stringResource(R.string.folder_new))
                    }
                    SortButton(order) {
                        order = it
                        it.keep(context)
                    }
                }
            }

            if (!searching && recent == null && level.folders.isEmpty() && level.files.isEmpty()) {
                Centred {
                    Text(
                        stringResource(if (level.at.isEmpty()) R.string.files_empty else R.string.folder_empty),
                        Modifier.padding(32.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }

            if (chosen.isNotEmpty()) {
                ChosenBar(
                    chosen.size,
                    onNone = { chosen = emptySet() },
                    onFree = {
                        val picked = files.filter { it.path in chosen && it.here }
                        act("could not free them") {
                            // One at a time, as the row's button: each kept while no other machine holds it.
                            val freed = withContext(Dispatchers.IO) {
                                picked.count { org.json.JSONObject(Native.release(it.path)).optBoolean("freed") }
                            }
                            chosen = emptySet()
                            refresh()
                            snackbar.showSnackbar(context.getString(R.string.files_freed, freed, picked.size - freed))
                        }
                    },
                    onDelete = { confirmDelete = files.filter { it.path in chosen } },
                    onRename = files.singleOrNull { it.path in chosen }?.let { one -> { renaming = one } },
                    onVersions = files.singleOrNull { it.path in chosen }?.let { one -> { versionsOf = one } },
                    onAll = { chosen = files.map { it.path }.toSet() },
                    onSave = { save(files.filter { it.path in chosen }) },
                    onSend = { giving = files.map { it.path }.filter { it in chosen } },
                    onMove = { moving = files.map { it.path }.filter { it in chosen } },
                    always = files.any { it.path in chosen && it.always == null },
                    onAlways = {
                        val picked = files.filter { it.path in chosen }
                        val on = picked.any { it.always == null }
                        always(picked.filter { !on || it.always == null }.map { it.path }, on)
                    },
                ) {
                    val picked = files.filter { it.path in chosen }
                    act("could not share them", bar = true) {
                        sendAll(context, picked.map { Account.openable(context, it) })
                        chosen = emptySet()
                        refresh()
                    }
                }
            }

            LazyColumn(Modifier.fillMaxSize()) {
                items(if (searching || recent != null) emptyList() else shown.folders, key = { "folder:${it.path}" }) { folder ->
                    FolderRow(
                        folder,
                        onAlways = { always(listOf(folder.path), folder.always == null) },
                        onRename = { renaming = Known(folder.path, folder.size, 0, here = false) },
                        onDelete = { deletingFolder = folder },
                    ) { open(folder.path) }
                }
                items(files, key = { "file:${it.path}" }) { file ->
                    FileRow(
                        file = file,
                        chosen = file.path in chosen,
                        selecting = chosen.isNotEmpty(),
                        onChoose = { chosen = if (file.path in chosen) chosen - file.path else chosen + file.path },
                        onOpen = {
                            act("could not open it", bar = true) {
                                share(context, Account.openable(context, file))
                                refresh()
                            }
                        },
                        onShare = {
                            act("could not share it", bar = true) {
                                send(context, Account.openable(context, file))
                                refresh()
                            }
                        },
                        onSave = { save(listOf(file)) },
                        onDetails = { detailed = file },
                        onRename = { renaming = file },
                        onDelete = { confirmDelete = listOf(file) },
                        onFree = {
                            act("could not free it") {
                                val answer = withContext(Dispatchers.IO) { org.json.JSONObject(Native.release(file.path)) }
                                refresh()
                                snackbar.showSnackbar(answer.getString("said"))
                            }
                        },
                        folder = if (searching || recent != null) file.path.substringBeforeLast('/', "") else "",
                    )
                }
            }
        }
    }

    if (newFolder) {
        NewFolderDialog({ newFolder = false }) { name ->
            newFolder = false
            val path = if (level.at.isEmpty()) name else "${level.at}/$name"
            act("could not make it") { refresh(Account.newFolder(path)) }
        }
    }

    detailed?.let { FileDetails(it) { detailed = null } }

    if (trashOpen) {
        TrashDialog({ trashOpen = false }, { refresh() }, { complain(it) })
    }

    if (giving.isNotEmpty()) {
        GiveDialog(
            stringResource(R.string.member_send),
            ofAlbum = false,
            onGive = { name, _ ->
                val paths = giving
                giving = emptyList()
                act("could not send them", bar = true) {
                    Members.files(paths, name)
                    chosen = emptySet()
                    refresh()
                    snackbar.showSnackbar(context.getString(R.string.give_offered, name))
                }
            },
            onClose = { giving = emptyList() },
        )
    }

    if (moving.isNotEmpty()) {
        MoveDialog(moving.size, if (searching || recent != null) "" else level.at, { moving = emptyList() }) { folder ->
            val paths = moving
            moving = emptyList()
            act("could not move them", bar = true) {
                withContext(Dispatchers.IO) { Native.moveInto(org.json.JSONArray(paths).toString(), folder) }
                chosen = emptySet()
                refresh()
            }
        }
    }

    deletingFolder?.let { folder ->
        DeleteDialog(
            emptyList(),
            { deletingFolder = null },
            title = stringResource(R.string.delete_title_folder, folder.name, folder.files),
        ) {
            deletingFolder = null
            act("could not delete it", bar = true) {
                val became = Trash.putFolder(folder.path)
                if ("waiting" in became.values) complain(context.getString(R.string.delete_waiting))
                refresh()
                wentToTrash(Trash.went(became))
            }
        }
    }

    versionsOf?.let { file ->
        VersionsDialog(
            file,
            onClose = { versionsOf = null },
            onBack = { id ->
                versionsOf = null
                act("could not bring it back") {
                    withContext(Dispatchers.IO) { Native.bringBack(file.path, id) }
                    chosen = emptySet()
                    refresh()
                }
            },
        )
    }

    renaming?.let { file ->
        var name by remember(file.path) { mutableStateOf(file.path) }
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text(stringResource(R.string.rename_title, file.name)) },
            text = {
                OutlinedTextField(
                    name,
                    { name = it },
                    Modifier.fillMaxWidth().testTag("rename-name"),
                    singleLine = true,
                    supportingText = { Text(stringResource(R.string.rename_help)) },
                )
            },
            confirmButton = {
                TextButton(
                    modifier = Modifier.testTag("rename-confirm"),
                    enabled = name.isNotBlank() && name.trim() != file.path,
                    onClick = {
                        val to = name.trim()
                        renaming = null
                        act("could not rename it") {
                            withContext(Dispatchers.IO) { Native.rename(file.path, to) }
                            chosen = emptySet()
                            refresh()
                        }
                    },
                ) { Text(stringResource(R.string.rename_confirm)) }
            },
            dismissButton = { TextButton({ renaming = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }

    confirmDelete.takeIf { it.isNotEmpty() }?.let { doomed ->
        DeleteDialog(doomed, { confirmDelete = emptyList() }) {
            confirmDelete = emptyList()
            act("could not delete it") {
                // Every file goes in one call, then one word if any waits.
                deleting = doomed.size
                val became = try {
                    Trash.putMany(doomed.map { it.path })
                } finally {
                    deleting = 0
                }
                chosen = chosen - doomed.map { it.path }.toSet()
                if ("waiting" in became) complain(context.getString(R.string.delete_waiting))
                refresh()
                wentToTrash(Trash.went(doomed.map { it.path }.zip(became).toMap()))
            }
        }
    }
}

/**
 * [what], and why it failed. A screen left ends it the same way, often once the work
 * itself is done: that one is not said, over the next screen, as a failure.
 */
internal suspend fun orSay(complain: (String) -> Unit, otherwise: String, what: suspend () -> Unit) {
    try {
        what()
    } catch (left: CancellationException) {
        throw left
    } catch (error: Throwable) {
        complain(error.message ?: otherwise)
    }
}

/** A round now: what it brought, and what the policy said of it. */
internal suspend fun round(context: android.content.Context): Pair<org.json.JSONObject, Plan> {
    val plan = Vault.plan(context, foreground = true)
    val round = Account.syncNow(metadataOnly = !plan.movesContent, sendSeconds = Front.ROUND_SECONDS / 2)
    // The rest goes on by itself, not under the button.
    if (Front.cut(round)) Front.wake()
    return Pair(org.json.JSONObject(round), plan)
}

/** Why a round with the application open moved what it did: the policy says it in English. */
private fun why(context: android.content.Context, plan: Plan): String = when (plan.because) {
    "no network" -> R.string.why_no_network
    "open, on an unmetered connection" -> R.string.why_unmetered
    "open, but this connection is metered — tap a file to download it" -> R.string.why_metered
    "open, and you have allowed downloads over metered connections" -> R.string.why_allowed
    else -> null
}?.let(context::getString) ?: plan.because

/** What a round says. One that met no machine of the account is not "up to date". */
internal fun roundLine(context: android.content.Context, answer: org.json.JSONObject, plan: Plan): String =
    changesLine(context, answer)
        ?: if (answer.optInt("reached", 1) == 0) context.getString(R.string.round_met_none) else why(context, plan)

/** Between two letters, a person still typing. */
private const val TYPING_MS = 150L

/** One field for the whole account: names, and the folders they are in. */
@Composable
private fun SearchField(asked: String, onRecent: () -> Unit, onAsked: (String) -> Unit) {
    val keyboard = LocalSoftwareKeyboardController.current
    OutlinedTextField(
        asked,
        onAsked,
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp).testTag("files-search"),
        placeholder = { Text(stringResource(R.string.search_hint)) },
        leadingIcon = { Icon(Icons.Default.Search, null) },
        trailingIcon = {
            if (asked.isNotEmpty()) {
                IconButton({ onAsked("") }, Modifier.testTag("search-clear")) {
                    Icon(Icons.Default.Close, stringResource(R.string.search_clear))
                }
            } else {
                IconButton(onRecent, Modifier.testTag("files-recent")) {
                    Icon(Icons.Default.History, stringResource(R.string.recent_title))
                }
            }
        },
        singleLine = true,
        shape = MaterialTheme.shapes.extraLarge,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { keyboard?.hide() }),
    )
}

/** A look at what is left reads the whole ledger: not each second. */
private const val LEFT_LOOK_MS = 30_000L

/** "Still to send: 12 GiB, about 3 h", without a time when no recent pace says one. */
fun leftLine(context: android.content.Context, bytes: Long, seconds: Long?): String {
    val size = humanSize(bytes)
    return when {
        seconds == null -> context.getString(R.string.left_to_send, size)
        seconds < 90 * 60 -> context.getString(R.string.left_to_send_minutes, size, (seconds + 59) / 60)
        seconds < 48 * 3600 -> context.getString(R.string.left_to_send_hours, size, (seconds + 1800) / 3600)
        else -> context.getString(R.string.left_to_send_days, size, (seconds + 43_200) / 86_400)
    }
}

/** What a round brought, named: "2 new: a, b · 1 changed: c", or null when nothing. */
private fun changesLine(context: android.content.Context, answer: org.json.JSONObject): String? {
    val parts = listOf(
        "new" to R.string.round_new,
        "changed" to R.string.round_changed,
        "gone" to R.string.round_gone,
    ).mapNotNull { (key, label) ->
        val part = answer.optJSONObject(key) ?: return@mapNotNull null
        val count = part.optInt("count")
        if (count == 0) return@mapNotNull null
        val names = part.optJSONArray("names") ?: org.json.JSONArray()
        val listed = List(names.length()) { names.getString(it).substringAfterLast('/') }.joinToString(", ")
        context.getString(label, count) + ": " + listed + if (count > names.length()) ", …" else ""
    }
    return parts.takeIf { it.isNotEmpty() }?.joinToString(" · ")
}

/** What the person should know of the account before its files: only what is so now. */
@Composable
private fun Notices(status: Status, folderLine: String?, importing: PhoneFolder.Importing) {
    val context = LocalContext.current
    status.takeIf { !it.safe && !it.settling }?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                notSafeLine(context, it),
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp).testTag("not-safe"),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
    status.takeIf { it.leftBytes > 0 }?.let {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                leftLine(context, it.leftBytes, it.leftSeconds),
                Modifier.weight(1f).padding(vertical = 4.dp).testTag("left-to-send"),
                style = MaterialTheme.typography.labelSmall,
            )
            // All of it, and on once the app is left, without waiting for the passes.
            TextButton({ Passes.outliving.launch { runCatching { SendNow.start(context) } } }, Modifier.testTag("send-now")) {
                Text(stringResource(R.string.send_now))
            }
        }
    }
    folderLine?.let {
        Text(
            stringResource(R.string.phone_folder_line, it),
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("phone-folder-line"),
            style = MaterialTheme.typography.labelSmall,
        )
    }
    if (importing.running) {
        Text(
            if (importing.total > 0) {
                stringResource(R.string.phone_folder_adding, importing.done, importing.total)
            } else {
                stringResource(R.string.phone_folder_reading)
            },
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("phone-folder-adding"),
            style = MaterialTheme.typography.labelSmall,
        )
        if (importing.total > 0) {
            LinearProgressIndicator(
                progress = { importing.done.toFloat() / importing.total },
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            )
        }
    }
    status.silentFor?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                if (it < 48 * 3600) {
                    stringResource(R.string.not_synced_hours, it / 3600)
                } else {
                    stringResource(R.string.not_synced_days, it / 86400)
                },
                Modifier.fillMaxWidth().padding(16.dp).testTag("not-synced"),
            )
        }
    }
    status.unseen.forEach { (machine, seconds) ->
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                if (seconds < 48 * 3600) {
                    stringResource(R.string.unseen_hours, machine, seconds / 3600)
                } else {
                    stringResource(R.string.unseen_days, machine, seconds / 86400)
                },
                Modifier.fillMaxWidth().padding(16.dp).testTag("unseen"),
            )
        }
    }
    status.takeIf { it.unread > 0 }?.let {
        Text(
            stringResource(R.string.unread_parts, it.unread),
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("unread"),
            style = MaterialTheme.typography.labelSmall,
        )
    }
    status.takeIf { it.resting.isNotEmpty() }?.let {
        Text(
            stringResource(R.string.resting, it.resting.joinToString(", ")),
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("resting"),
            style = MaterialTheme.typography.labelSmall,
        )
    }
    status.takeIf { it.failing > 0 }?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                stringResource(R.string.machines_failing, it.failing),
                Modifier.fillMaxWidth().padding(16.dp).testTag("machines-failing"),
            )
        }
    }
    status.takeIf { it.pledgeShort && !it.vaultRefuses }?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                stringResource(R.string.pledge_short),
                Modifier.fillMaxWidth().padding(16.dp).testTag("pledge-short"),
            )
        }
    }
    status.takeIf { it.vaultRefuses }?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                stringResource(R.string.vault_refuses),
                Modifier.fillMaxWidth().padding(16.dp).testTag("vault-refuses"),
            )
        }
    }
    status.lowDisk?.let {
        Surface(color = MaterialTheme.colorScheme.tertiaryContainer) {
            Text(
                stringResource(R.string.low_disk, humanSize(it)),
                Modifier.fillMaxWidth().padding(16.dp).testTag("low-disk"),
            )
        }
    }
}
