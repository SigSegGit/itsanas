package fr.ngas.itsanas

import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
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

    /** Whether the page at [url] shows them: no picture of it is to be taken. */
    fun shownAt(url: String?): Boolean = url != null && android.net.Uri.parse(url).path == "/private"
}

/** Once nobody types: a password is whole then, and each look tries one. */
private const val LOOK_MS = 900L

/** No password is shorter. */
private const val SHORTEST = 12

/**
 * A hidden private folder whose password is what was typed in the search: the way
 * in appears, with no need of Enter. Apart from the search, which never waits for it.
 */
@Composable
internal fun HiddenFolders(typed: String, onOpen: (id: String) -> Unit) {
    var found by remember { mutableStateOf(emptyList<Pair<String, String>>()) }
    LaunchedEffect(typed) {
        found = emptyList()
        if (typed.length < SHORTEST) return@LaunchedEffect
        delay(LOOK_MS)
        found = try {
            withContext(Dispatchers.IO) {
                val rows = org.json.JSONObject(Native.privateLook(typed)).getJSONArray("found")
                (0 until rows.length()).map { rows.getJSONObject(it) }.map { it.getString("id") to it.getString("title") }
            }
        } catch (left: CancellationException) {
            throw left
        } catch (_: Exception) {
            // The search beside it says what is wrong with the account.
            emptyList()
        }
    }
    found.forEach { (id, title) ->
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
