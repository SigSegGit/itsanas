package fr.ngas.itsanas

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * The trash: which files, how long, and what a delete does are the library's
 * (`deletion.rs`), set per machine in Settings, Trash (HANDOVER §8 13).
 */
object Trash {
    private const val DAY = 24 * 60 * 60L

    /**
     * `kind`: shared (the account's trash), here, waiting (to confirm), protected.
     * `onPhone`: where a file that left its folder was, under its own name.
     */
    class Row(val path: String, val daysLeft: Long?, val kind: String = "here", val onPhone: String = "")

    /** This phone's rules, as the last answer said them; protective until then. */
    class Rules(val mode: String, val days: Long, val askAuth: Boolean, val confirm: Boolean)

    @Volatile
    var rules = Rules("trash", 30, askAuth = true, confirm = true)
        private set

    /** Delete many in one call, as this phone's rules say; what each became, in order. */
    suspend fun putMany(paths: List<String>): List<String> = withContext(Dispatchers.IO) {
        became(Native.trashPutMany(org.json.JSONArray(paths).toString()))
    }

    /** The same for every file below [folder]: each path, and what it became. */
    suspend fun putFolder(folder: String): Map<String, String> = withContext(Dispatchers.IO) {
        val answer = Native.trashPutFolder(folder)
        Answers.strings(JSONObject(answer).getJSONArray("paths")).zip(became(answer)).toMap()
    }

    /** Those of [became] that wait in the account's trash, and can come back. */
    fun went(became: Map<String, String>): List<String> = became.filterValues { it == "trashed" }.keys.toList()

    private fun became(answer: String): List<String> {
        val became = JSONObject(answer).optJSONArray("became") ?: org.json.JSONArray()
        return List(became.length()) { became.getString(it) }
    }

    /** Delete many files of the trash for good in one call. */
    suspend fun deleteMany(paths: List<String>) = withContext(Dispatchers.IO) {
        Native.trashDeleteMany(org.json.JSONArray(paths).toString())
    }

    /** At once, from the record. */
    suspend fun recorded(context: Context): List<Row> = withContext(Dispatchers.IO) {
        parse(Native.trashRecord(Vault.home(context).absolutePath))
    }

    /**
     * The same, on the calling thread: a small file, no node. The dialog's first
     * rows come from here, so it never opens on "empty" before the node answers.
     */
    fun recordedNow(context: Context): List<Row>? =
        runCatching { parse(Native.trashRecord(Vault.home(context).absolutePath)) }.getOrNull()

    /** With what left the folder too, once the node is free: a round may hold it for a while. */
    suspend fun rows(): List<Row> = withContext(Dispatchers.IO) { parse(Native.trashList()) }

    /** Read this phone's rules once the node answers (the record alone has none). */
    suspend fun readRules() = withContext(Dispatchers.IO) { parse(Native.trashList()) }

    private fun parse(text: String): List<Row> {
        val answer = JSONObject(text)
        if (answer.has("mode")) {
            rules = Rules(
                answer.getString("mode"),
                answer.optLong("days", 30),
                answer.optBoolean("ask_auth", true),
                answer.optBoolean("confirm", true),
            )
        }
        val now = answer.getLong("now")
        val trashed = answer.getJSONArray("trashed")
        val left = answer.getJSONArray("left")
        return List(trashed.length()) { index ->
            val row = trashed.getJSONObject(index)
            val kind = row.optString("kind", "here")
            Row(row.getString("path"), (row.getLong("due") - now + DAY - 1) / DAY, kind)
        } + List(left.length()) { index ->
            Row(left.getString(index), null, onPhone = answer.getJSONArray("left_on_phone").getString(index))
        }
    }
}

@Composable
fun TrashDialog(onClose: () -> Unit, onChanged: suspend () -> Unit, complain: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // Null until read: "empty" said too soon reads as files lost.
    var rows by remember { mutableStateOf(Trash.recordedNow(context)) }
    // What a delete for good would delete: one row, or the whole trash.
    var doomed by remember { mutableStateOf<List<Trash.Row>?>(null) }
    var proving by remember { mutableStateOf<(suspend () -> Unit)?>(null) }
    // How many files a delete for good is taking, while it runs.
    var deleting by remember { mutableStateOf(0) }

    suspend fun reload() {
        rows = Trash.recorded(context)
        rows = Trash.rows()
        onChanged()
    }

    fun act(what: suspend () -> Unit) {
        scope.launch {
            try {
                what()
                reload()
            } catch (left: kotlinx.coroutines.CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: "the trash did not answer")
            }
        }
    }

    LaunchedEffect(Unit) { act { } }

    // Read here, not only inside the dialog's own window: that window may start
    // watching after a quick answer was written, and would keep the old rows.
    val shownRows = rows
    val shownDeleting = deleting

    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.trash_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(stringResource(R.string.trash_rules_where), style = MaterialTheme.typography.labelSmall)
                if (shownDeleting > 0) Text(stringResource(R.string.deleting_n, shownDeleting), Modifier.testTag("trash-deleting"))
                if (shownRows?.isEmpty() == true) Text(stringResource(R.string.trash_empty))
                val forGood = shownRows.orEmpty().filter { it.daysLeft != null }
                if (forGood.isNotEmpty()) {
                    TextButton({ doomed = forGood }, Modifier.testTag("trash-empty")) {
                        Text(stringResource(R.string.trash_empty_all))
                    }
                }
                shownRows.orEmpty().forEach { row ->
                    Text(row.path)
                    Text(
                        when {
                            row.daysLeft == null -> stringResource(R.string.trash_left_folder)
                            row.kind == "waiting" -> stringResource(R.string.trash_waiting)
                            row.kind == "protected" -> stringResource(R.string.trash_protected, row.daysLeft)
                            else -> stringResource(R.string.trash_left, row.daysLeft)
                        },
                        Modifier.testTag("trash-row"),
                        style = MaterialTheme.typography.labelSmall,
                    )
                    Row {
                        if (row.daysLeft != null) {
                            TextButton(
                                {
                                    act {
                                        withContext(Dispatchers.IO) {
                                            Native.trashRestore(Vault.home(context).absolutePath, row.path)
                                        }
                                    }
                                },
                                Modifier.testTag("trash-restore"),
                            ) { Text(stringResource(R.string.trash_restore)) }
                        } else {
                            TextButton(
                                {
                                    act {
                                        try {
                                            PhoneFolder.restore(context, row.path, row.onPhone)
                                        } catch (refused: SecurityException) {
                                            complain(context.getString(R.string.trash_folder_not_writable))
                                            return@act
                                        }
                                        // Back in the folder: not gone from it any more.
                                        withContext(Dispatchers.IO) {
                                            Native.trashKeep(Vault.home(context).absolutePath, row.path)
                                        }
                                    }
                                },
                                Modifier.testTag("trash-put-back"),
                            ) { Text(stringResource(R.string.trash_put_back)) }
                            TextButton(
                                {
                                    act {
                                        withContext(Dispatchers.IO) {
                                            Native.trashKeep(Vault.home(context).absolutePath, row.path)
                                        }
                                    }
                                },
                                Modifier.testTag("trash-keep"),
                            ) { Text(stringResource(R.string.trash_keep)) }
                        }
                        TextButton({ doomed = listOf(row) }, Modifier.testTag("trash-delete")) {
                            Text(stringResource(R.string.trash_delete))
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClose, Modifier.testTag("trash-close")) { Text(stringResource(R.string.close)) }
        },
    )

    // Deleted for good: after "are you sure" when the rules ask it, and after the
    // phone's own check when they ask that, once for the whole selection.
    fun deleteForGood(chosen: List<Trash.Row>) {
        val action: suspend () -> Unit = {
            act {
                deleting = chosen.size
                try {
                    Trash.deleteMany(chosen.map { it.path })
                } finally {
                    deleting = 0
                }
            }
        }
        if (Trash.rules.askAuth) proving = action else scope.launch { action() }
    }

    doomed?.let { chosen ->
        if (!Trash.rules.confirm) {
            doomed = null
            deleteForGood(chosen)
            return@let
        }
        AlertDialog(
            onDismissRequest = { doomed = null },
            title = {
                Text(
                    if (chosen.size == 1) stringResource(R.string.delete_title, chosen[0].path)
                    else stringResource(R.string.trash_empty_title, chosen.size),
                )
            },
            text = { Text(stringResource(R.string.trash_delete_body)) },
            confirmButton = {
                TextButton(
                    {
                        doomed = null
                        deleteForGood(chosen)
                    },
                    Modifier.testTag("trash-delete-confirm"),
                ) { Text(stringResource(R.string.trash_delete)) }
            },
            dismissButton = { TextButton({ doomed = null }) { Text(stringResource(R.string.delete_keep)) } },
        )
    }

    IdentityGate(proving != null) { proved ->
        val action = proving
        proving = null
        if (!proved) complain(context.getString(R.string.identity_refused))
        else if (action != null) scope.launch { action() }
    }
}
