package fr.ngas.itsanas

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** An album or a folder another account offers. */
data class Offer(val id: String, val name: String, val folder: String)

/** What this account shares with other members, and what they offer (`phone/sharing.rs`). */
object Members {
    private suspend fun ask(what: String, vararg fields: Pair<String, Any>): List<Offer> = withContext(Dispatchers.IO) {
        val asked = JSONObject().put("do", what)
        fields.forEach { (name, value) -> asked.put(name, value) }
        offers(JSONObject(Native.shared(asked.toString())).getJSONArray("offers"))
    }

    internal fun offers(rows: JSONArray): List<Offer> =
        (0 until rows.length()).map(rows::getJSONObject).map { Offer(it.getString("id"), it.getString("name"), it.getString("folder")) }

    /** What waits for an answer. */
    suspend fun offers(): List<Offer> = ask("list")

    suspend fun album(id: String, name: String, canAdd: Boolean) = ask("album", "album" to id, "name" to name, "can_add" to canAdd)

    suspend fun files(paths: Collection<String>, name: String) = ask("files", "paths" to JSONArray(paths), "name" to name)

    suspend fun answer(offer: Offer, accept: Boolean) = ask(if (accept) "accept" else "refuse", "id" to offer.id)

    suspend fun stop(share: String) = ask("stop", "id" to share)
}

/** Who an album is shared with, a line for each. */
@Composable
internal fun withWhom(shelf: Shelf): String = shelf.with.map {
    val line = when {
        it.gives && it.mayEdit -> R.string.album_with_add
        it.gives -> R.string.album_with
        it.mayEdit -> R.string.album_from_add
        else -> R.string.album_from
    }
    stringResource(line, it.name)
}.joinToString("\n")

/**
 * Who it is for, by the name of their account, and what giving it means. [ofAlbum] asks
 * whether they may add to it too.
 */
@Composable
internal fun GiveDialog(title: String, ofAlbum: Boolean, onGive: (String, Boolean) -> Unit, onClose: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var canAdd by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    name,
                    { name = it },
                    Modifier.fillMaxWidth().testTag("give-name"),
                    label = { Text(stringResource(R.string.give_name)) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                )
                if (ofAlbum) {
                    Row(
                        Modifier.fillMaxWidth().toggleable(canAdd, role = Role.Checkbox) { canAdd = it }.testTag("give-add"),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(canAdd, null, Modifier.padding(end = 8.dp))
                        Text(stringResource(R.string.give_add))
                    }
                }
                Text(stringResource(R.string.give_note), style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = {
            TextButton({ onGive(name.trim(), canAdd) }, Modifier.testTag("give-yes"), name.isNotBlank()) {
                Text(stringResource(R.string.give_yes))
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

/**
 * What others offer, accepted or refused in one tap. Read again when [seen] changes; an
 * account that cannot be read is said by the screen under it.
 */
@Composable
internal fun Offers(seen: Any?, tell: (String) -> Unit, complain: (String) -> Unit, onAccepted: suspend () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var offers by remember { mutableStateOf(emptyList<Offer>()) }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(seen) { runCatching { Members.offers() }.onSuccess { offers = it } }

    fun answer(offer: Offer, accept: Boolean) {
        busy = true
        scope.launch {
            try {
                orSay(complain, "could not answer") {
                    offers = Members.answer(offer, accept)
                    tell(context.getString(if (accept) R.string.offer_accepted else R.string.offer_refused))
                    if (accept) onAccepted()
                }
            } finally {
                busy = false
            }
        }
    }
    offers.forEach { offer ->
        Surface(color = MaterialTheme.colorScheme.secondaryContainer) {
            Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 12.dp).testTag("offer")) {
                Text(stringResource(R.string.offer_line, offer.name, offer.folder))
                Row(Modifier.align(Alignment.End)) {
                    TextButton({ answer(offer, false) }, Modifier.testTag("offer-refuse"), !busy) {
                        Text(stringResource(R.string.offer_refuse))
                    }
                    TextButton({ answer(offer, true) }, Modifier.testTag("offer-accept"), !busy) {
                        Text(stringResource(R.string.offer_accept))
                    }
                }
            }
        }
    }
}
