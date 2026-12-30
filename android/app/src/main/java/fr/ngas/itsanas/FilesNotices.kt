package fr.ngas.itsanas

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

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

/** What the person should know of the account before its files: only what is so now. */
@Composable
internal fun Notices(status: Status, folderLine: String?, importing: PhoneFolder.Importing, onMachines: () -> Unit) {
    val context = LocalContext.current
    status.takeIf { !it.safe && !it.settling }?.let {
        // A part short of its second copy is no alarm over the whole account.
        val calm = isShortOnly(it)
        Surface(color = if (calm) MaterialTheme.colorScheme.surfaceVariant else MaterialTheme.colorScheme.tertiaryContainer) {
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
            Modifier
                .fillMaxWidth()
                .clickable(onClickLabel = stringResource(R.string.files_settings), onClick = onMachines)
                .padding(horizontal = 16.dp, vertical = 4.dp)
                .testTag("resting"),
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
