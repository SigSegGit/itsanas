package fr.ngas.itsanas

import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The private folders: their screens are the engine's page `/private`; this is the way there. */
internal object PrivateFolders {
    /** What the Files screen asks for in the place of a section of Settings. */
    const val SECTION = "private"

    fun section(id: String) = "$SECTION:$id"

    /** The address of [section] at the page served at [url], or null for one of Settings. */
    fun page(url: String, section: String): String? {
        if (section.substringBefore(':') != SECTION) return null
        val id = section.substringAfter(':', "")
        return url.replaceFirst("/#", "/private#") + if (id.isEmpty()) "" else "&folder=$id"
    }

    /** Whether the search opens hidden folders, as Settings says. */
    suspend fun searchedFor(): Boolean =
        withContext(Dispatchers.IO) { org.json.JSONObject(Native.privateSearch(false)).getBoolean("private") }

    /** Whether the page at [url] shows them: no picture of it is to be taken. */
    fun shownAt(url: String?): Boolean = url != null && android.net.Uri.parse(url).path == "/private"
}

/** Once nobody types: a password is whole then, and each look tries one. */
private const val LOOK_MS = 900L

/** No password is shorter. */
private const val SHORTEST = 4

/** What a try answered: the folders open, by id and title, or the seconds to wait first. */
private class Looked(val found: List<Pair<String, String>>, val wait: Long)

/** [typed] tried on the hidden folders; null when the search is for files again. */
private fun look(typed: String): Looked? {
    val said = org.json.JSONObject(Native.privateLook(typed))
    if (!said.getBoolean("private")) return null
    val rows = said.getJSONArray("found")
    val found = (0 until rows.length()).map { rows.getJSONObject(it) }.map { it.getString("id") to it.getString("title") }
    return Looked(found, said.getLong("wait"))
}

/**
 * The search as Settings can have it: its field takes the password of a hidden
 * private folder, whose way in appears with no need of Enter. [onFiles]: the
 * search is for files again.
 */
@Composable
internal fun HiddenSearch(complain: (String) -> Unit, onFiles: () -> Unit, onOpen: (id: String) -> Unit) {
    var typed by remember { mutableStateOf("") }
    var looked by remember { mutableStateOf<Looked?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(typed) {
        looked = null
        if (typed.length < SHORTEST) return@LaunchedEffect
        delay(LOOK_MS)
        orSay(complain, "could not read the account") {
            val said = withContext(Dispatchers.IO) { look(typed) }
            if (said == null) onFiles() else looked = said
        }
    }
    Unlearnt {
        OutlinedTextField(
            typed,
            { typed = it },
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp).testTag("private-search"),
            placeholder = { Text(stringResource(R.string.private_search_hint)) },
            leadingIcon = { Icon(Icons.Default.Lock, null) },
            trailingIcon = {
                IconButton({
                    scope.launch {
                        orSay(complain, "could not read the account") {
                            withContext(Dispatchers.IO) { Native.privateSearch(true) }
                            onFiles()
                        }
                    }
                }, Modifier.testTag("private-search-close")) {
                    Icon(Icons.Default.Close, stringResource(R.string.private_search_close))
                }
            },
            singleLine = true,
            shape = MaterialTheme.shapes.extraLarge,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
        )
    }
    val wait = looked?.wait ?: 0
    Text(
        when {
            wait == 0L -> stringResource(R.string.private_search_said)
            wait < 60 -> stringResource(R.string.private_search_wait_s, wait)
            else -> stringResource(R.string.private_search_wait_min, (wait + 59) / 60)
        },
        Modifier.padding(horizontal = 16.dp, vertical = 4.dp).testTag("private-search-said"),
        style = MaterialTheme.typography.labelSmall,
    )
    looked?.found?.forEach { (id, title) ->
        TextButton({ onOpen(id) }, Modifier.fillMaxWidth().padding(horizontal = 12.dp).testTag("hidden-folder")) {
            Icon(Icons.Default.Lock, null, Modifier.padding(end = 8.dp))
            Text(stringResource(R.string.private_open, title))
        }
    }
}

/**
 * The keyboard learns nothing of what is typed in [content]: a password typed in a
 * search would be suggested in the next message.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun Unlearnt(content: @Composable () -> Unit) {
    InterceptPlatformTextInput(
        interceptor = { request, next ->
            next.startInputMethod(
                PlatformTextInputMethodRequest { info ->
                    request.createInputConnection(info).also { info.unlearnt() }
                },
            )
        },
        content = content,
    )
}

/** See [Unlearnt]. */
internal fun EditorInfo.unlearnt() {
    imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
}
