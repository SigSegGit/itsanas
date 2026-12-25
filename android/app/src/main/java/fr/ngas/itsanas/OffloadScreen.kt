package fr.ngas.itsanas

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Free the phone ([Offload]): how old, how many, how much room, then the person's word. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun OffloadScreen(onClose: () -> Unit, complain: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val freeing by Offload.freeing.collectAsState()
    var months by rememberSaveable { mutableIntStateOf(Offload.AGES.first()) }
    var found by remember { mutableStateOf<Offload.Candidates?>(null) }
    var locked by remember { mutableStateOf(emptyList<String>()) }
    var asks by remember { mutableStateOf(false) }

    fun close() {
        Offload.seen()
        onClose()
    }
    BackHandler(onBack = ::close)

    suspend fun load() = try {
        found = null
        found = Offload.candidates(months).also { locked = Offload.lockedFolders(context, it.photos) }
    } catch (left: CancellationException) {
        throw left
    } catch (error: Exception) {
        complain(error.message ?: "could not read the account")
    }
    LaunchedEffect(months, freeing.running) { if (!freeing.running) load() }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                PhoneFolder.choose(context, tree)
                load()
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: "could not read the folder")
            }
        }
    }

    Scaffold(
        Modifier.testTag("offload"),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.offload_title)) },
                navigationIcon = {
                    IconButton(::close, Modifier.testTag("offload-back")) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text(stringResource(R.string.offload_about), style = MaterialTheme.typography.bodyMedium)
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                if (freeing.running) {
                    Working(freeing)
                    return@Column
                }
                if (freeing.total > 0) Ended(freeing)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Offload.AGES.forEach { age ->
                        FilterChip(
                            selected = months == age,
                            onClick = { months = age },
                            label = { Text(ageName(age)) },
                            modifier = Modifier.testTag("offload-age-$age"),
                        )
                    }
                }
                val candidates = found
                if (candidates == null) {
                    CircularProgressIndicator()
                    return@Column
                }
                val size = Formatter.formatShortFileSize(context, candidates.bytes)
                if (candidates.photos.isEmpty()) {
                    Text(stringResource(R.string.offload_none), Modifier.testTag("offload-none"))
                } else {
                    Text(
                        pluralStringResource(R.plurals.offload_found, candidates.photos.size, candidates.photos.size, size),
                        Modifier.testTag("offload-found"),
                        style = MaterialTheme.typography.titleMedium,
                    )
                }
                if (candidates.waiting > 0) {
                    Text(
                        stringResource(R.string.offload_waiting, candidates.waiting),
                        Modifier.testTag("offload-waiting"),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (candidates.photos.isEmpty()) return@Column
                if (locked.isNotEmpty()) {
                    Text(stringResource(R.string.offload_locked, locked.joinToString()), style = MaterialTheme.typography.bodyMedium)
                    OutlinedButton({ picker.launch(null) }, Modifier.testTag("offload-folder")) {
                        Text(stringResource(R.string.offload_choose))
                    }
                } else {
                    Button({ asks = true }, Modifier.testTag("offload-start")) {
                        Text(stringResource(R.string.offload_start, size))
                    }
                }
            }
            HorizontalDivider()
            ByItself { picker.launch(null) }
        }
    }

    val candidates = found
    if (asks && candidates != null) {
        AlertDialog(
            onDismissRequest = { asks = false },
            title = { Text(pluralStringResource(R.plurals.offload_ask, candidates.photos.size, candidates.photos.size)) },
            text = { Text(stringResource(R.string.offload_ask_body)) },
            confirmButton = {
                TextButton(
                    {
                        asks = false
                        Offload.start(context, candidates.photos)
                    },
                    Modifier.testTag("offload-confirm"),
                ) { Text(stringResource(R.string.offload_confirm)) }
            },
            dismissButton = { TextButton({ asks = false }) { Text(stringResource(R.string.delete_keep)) } },
        )
    }
}

/** The room this phone keeps by itself ([Offload.byItself]): off until asked for, and off at one touch. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ByItself(chooseFolder: () -> Unit) {
    val context = LocalContext.current
    var room by remember { mutableIntStateOf(Offload.room(context)) }
    var asked by rememberSaveable { mutableIntStateOf(0) }
    fun name(gigabytes: Int) = Formatter.formatShortFileSize(context, gigabytes * 1_000_000_000L)
    fun set(gigabytes: Int) {
        Offload.keepRoom(context, gigabytes)
        room = gigabytes
    }

    Text(stringResource(R.string.offload_auto), style = MaterialTheme.typography.titleMedium)
    Text(stringResource(R.string.offload_auto_about), style = MaterialTheme.typography.bodyMedium)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Offload.ROOMS.forEach { gigabytes ->
            FilterChip(
                selected = room == gigabytes,
                // Said once, when it is turned on.
                onClick = { if (gigabytes == 0 || room > 0) set(gigabytes) else asked = gigabytes },
                label = { Text(if (gigabytes == 0) stringResource(R.string.offload_auto_off) else stringResource(R.string.offload_auto_under, name(gigabytes))) },
                modifier = Modifier.testTag("offload-room-$gigabytes"),
            )
        }
    }
    val locked = if (room == 0) emptyList() else PhoneFolder.folders(context).filter { !PhoneFolder.writable(context, it.tree) }
    if (locked.isNotEmpty()) {
        Text(stringResource(R.string.offload_locked, locked.joinToString { it.name }), Modifier.testTag("offload-auto-locked"))
        OutlinedButton(chooseFolder) { Text(stringResource(R.string.offload_choose)) }
    }
    if (asked > 0) {
        AlertDialog(
            onDismissRequest = { asked = 0 },
            title = { Text(stringResource(R.string.offload_auto_ask, name(asked))) },
            text = { Text(stringResource(R.string.offload_ask_body)) },
            confirmButton = {
                TextButton(
                    {
                        set(asked)
                        asked = 0
                    },
                    Modifier.testTag("offload-auto-confirm"),
                ) { Text(stringResource(R.string.offload_confirm)) }
            },
            dismissButton = { TextButton({ asked = 0 }) { Text(stringResource(R.string.delete_keep)) } },
        )
    }
}

@Composable
private fun ageName(months: Int): String = when (months) {
    0 -> stringResource(R.string.offload_age_any)
    1 -> stringResource(R.string.offload_age_month)
    12 -> stringResource(R.string.offload_age_year)
    else -> stringResource(R.string.offload_age_months, months)
}

@Composable
private fun Working(freeing: Offload.Freeing) {
    LinearProgressIndicator({ freeing.done.toFloat() / freeing.total.coerceAtLeast(1) }, Modifier.fillMaxWidth())
    Text(
        stringResource(
            R.string.offload_working,
            freeing.done,
            freeing.total,
            Formatter.formatShortFileSize(LocalContext.current, freeing.bytes),
        ),
        Modifier.testTag("offload-working"),
    )
    OutlinedButton(Offload::stop) { Text(stringResource(R.string.offload_stop)) }
}

@Composable
private fun Ended(freeing: Offload.Freeing) {
    val freed = Formatter.formatShortFileSize(LocalContext.current, freeing.bytes)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            stringResource(R.string.offload_ended, freeing.freed, freed),
            Modifier.testTag("offload-ended"),
            style = MaterialTheme.typography.titleMedium,
        )
        if (freeing.kept > 0) {
            val why = if (freeing.unreached) R.string.offload_unreached else R.string.offload_kept
            Text(stringResource(why, freeing.kept), Modifier.testTag("offload-kept"))
        }
        freeing.failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}
