package fr.ngas.itsanas

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

@Composable
internal fun Unlock(onOpen: () -> Unit, onFinger: (() -> Unit)? = null, complain: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var passphrase by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }

    SecureScreen()
    Column(
        Modifier
            .fillMaxSize()
            .safeDrawingPadding()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(stringResource(R.string.unlock_title), style = MaterialTheme.typography.headlineMedium)
        PassphraseField(passphrase, { passphrase = it }, stringResource(R.string.passphrase_label), tag = "unlock-pass")
        Button(
            onClick = {
                busy = true
                scope.launch {
                    try {
                        orSay(complain, "unknown failure") {
                            Account.unlock(context, passphrase)
                            Biometric.typed(context)
                            onOpen()
                        }
                    } finally {
                        busy = false
                    }
                }
            },
            enabled = !busy && passphrase.isNotEmpty(),
            modifier = Modifier.fillMaxWidth().testTag("unlock-open"),
        ) { Text(stringResource(R.string.unlock_open)) }
        onFinger?.let {
            TextButton(it, Modifier.fillMaxWidth().testTag("unlock-finger"), enabled = !busy) {
                Text(stringResource(R.string.unlock_use_finger))
            }
        }
        TextButton(
            onClick = {
                busy = true
                scope.launch {
                    try {
                        orSay(complain, "unknown failure") {
                            // The 24 words and a new passphrase, asked on the app's own screens.
                            val done = withContext(Dispatchers.IO) {
                                JSONObject(Native.forgot(Vault.home(context).absolutePath))
                            }
                            // The old passphrase behind a fingerprint is stale now.
                            Biometric.disable(context)
                            // Typed and not kept, when the background may have no copy.
                            val chosen = Vault.current(context)
                            if (chosen != null) {
                                Account.unlock(context, chosen)
                                Biometric.typed(context)
                                onOpen()
                            }
                            onlyHere(context, done)?.let(complain)
                        }
                    } finally {
                        busy = false
                    }
                }
            },
            enabled = !busy,
            modifier = Modifier.fillMaxWidth().testTag("unlock-forgot"),
        ) { Text(stringResource(R.string.unlock_forgot)) }
    }
}

/** What became of the files that were on this phone alone when its keys were replaced; null when there were none. */
internal fun onlyHere(context: Context, done: JSONObject): String? {
    if (done.isNull("left")) return context.getString(R.string.forgot_unread)
    val brought = done.getInt("brought")
    val left = done.getInt("left")
    return listOfNotNull(
        brought.takeIf { it > 0 }?.let { context.resources.getQuantityString(R.plurals.forgot_brought, it, it) },
        left.takeIf { it > 0 }?.let { context.resources.getQuantityString(R.plurals.forgot_left, it, it) },
    ).joinToString("\n\n").ifEmpty { null }
}
