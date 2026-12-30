package fr.ngas.itsanas

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.text.Collator

/** What a folder's files are put in order by; [falling]: which way it starts. */
internal enum class SortBy(val words: Int, val falling: Boolean) {
    NAME(R.string.sort_name, false),
    DATE(R.string.sort_date, true),
    SIZE(R.string.sort_size, true),
    KIND(R.string.sort_kind, false),
}

/** The order of the Files screen, kept from one folder and one launch to the next. */
internal data class Order(val by: SortBy = SortBy.NAME, val falling: Boolean = by.falling) {
    /** [next] chosen: the other way round when it is the one there is. */
    fun choose(next: SortBy) = if (next == by) copy(falling = !falling) else Order(next)

    fun of(level: Level): Level {
        val words = Collator.getInstance()
        val name = Comparator<Known> { a, b -> words.compare(a.name, b.name) }
        val files: Comparator<Known> = when (by) {
            SortBy.NAME -> name
            SortBy.DATE -> compareBy { it.modifiedUnix }
            SortBy.SIZE -> compareBy { it.size }
            SortBy.KIND -> compareBy { it.name.substringAfterLast('.', "").lowercase() }
        }
        val folderName = Comparator<KnownFolder> { a, b -> words.compare(a.name, b.name) }
        // A folder has no date and no kind: it stays by name there.
        val folders = when (by) {
            SortBy.NAME -> folderName.turned()
            SortBy.SIZE -> compareBy<KnownFolder> { it.size }.turned().then(folderName)
            else -> folderName
        }
        return level.copy(
            folders = level.folders.sortedWith(folders),
            files = level.files.sortedWith(files.turned().then(name)),
        )
    }

    private fun <T> Comparator<T>.turned(): Comparator<T> = if (falling) reversed() else this

    fun keep(context: Context) =
        prefs(context).edit().putString("by", by.name).putBoolean("falling", falling).apply()

    companion object {
        private fun prefs(context: Context) = context.getSharedPreferences("files-order", Context.MODE_PRIVATE)

        fun kept(context: Context): Order {
            val by = SortBy.entries.find { it.name == prefs(context).getString("by", null) } ?: SortBy.NAME
            return Order(by, prefs(context).getBoolean("falling", by.falling))
        }
    }
}

/** The order there is, and the others in its menu. */
@Composable
internal fun SortButton(order: Order, onOrder: (Order) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val arrow = if (order.falling) Icons.Default.ArrowDownward else Icons.Default.ArrowUpward
    val way = stringResource(if (order.falling) R.string.sort_falling else R.string.sort_rising)
    TextButton({ open = true }, Modifier.testTag("files-sort")) {
        Text(stringResource(R.string.sort_by, stringResource(order.by.words)))
        Icon(arrow, way)
        DropdownMenu(open, { open = false }) {
            SortBy.entries.forEach { by ->
                DropdownMenuItem(
                    { Text(stringResource(by.words)) },
                    { open = false; onOrder(order.choose(by)) },
                    Modifier.testTag("sort-${by.name.lowercase()}"),
                    trailingIcon = { if (by == order.by) Icon(arrow, way) },
                )
            }
        }
    }
}

/** When a file last changed, as a person writes it; nothing when the account does not know. */
internal fun changedOn(context: Context, seconds: Long): String? = seconds.takeIf { it > 0 }?.let {
    DateUtils.formatDateTime(
        context,
        it * 1000,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH,
    )
}

/** All that is known of a file, its whole name first: a row may cut it. */
@Composable
internal fun FileDetails(file: Known, onClose: () -> Unit) {
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = onClose,
        title = { SelectionContainer { Text(file.name, style = MaterialTheme.typography.titleMedium) } },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()).testTag("file-details-body"),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(stringResource(R.string.details_size, humanSize(file.size)))
                changedOn(context, file.modifiedUnix)?.let { Text(stringResource(R.string.details_changed, it)) }
                file.path.substringBeforeLast('/', "").takeIf { it.isNotEmpty() }?.let {
                    Text(stringResource(R.string.photo_folder, it))
                }
                Text(
                    stringResource(
                        when {
                            file.here -> R.string.photo_in_store
                            file.within -> R.string.details_original
                            else -> R.string.photo_elsewhere
                        },
                    ),
                )
                if (file.always != null) Text(stringResource(R.string.always_here))
            }
        },
        confirmButton = {
            TextButton(onClose, Modifier.testTag("file-details-close")) { Text(stringResource(R.string.close)) }
        },
    )
}

/**
 * What no other machine holds, when it is a part of the account: the copies counted are
 * those of its least copied piece, and "0 of 2" was said of thousands of files for the last one added.
 */
internal fun notSafeLine(context: Context, status: Status): String =
    if (status.leftBytes in 1 until status.bytesOnDisk) {
        context.getString(R.string.not_safe_part, humanSize(status.leftBytes))
    } else if (isShortOnly(status)) {
        context.getString(R.string.not_safe_short, humanSize(status.shortBytes), status.copiesWanted)
    } else {
        context.getString(R.string.not_safe_yet, status.copiesElsewhere, status.copiesWanted)
    }

/** Whether all of it is on another machine, and only a part short of one more. */
internal fun isShortOnly(status: Status): Boolean =
    status.onlyHere == 0 && status.leftBytes == 0L && status.shortBytes in 1 until status.bytesOnDisk
