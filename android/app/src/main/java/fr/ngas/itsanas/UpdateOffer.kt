package fr.ngas.itsanas

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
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
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Where the update a person sees stands. */
sealed interface UpdateStep {
    /** A newer version, with one button. */
    data class Offered(val offer: Updater.Offer) : UpdateStep

    /** Android wants its own permission first: said before its screen opens. */
    data class Allow(val offer: Updater.Offer) : UpdateStep

    data class Downloading(val offer: Updater.Offer, val percent: Int) : UpdateStep

    /** Android's installer is in front; back here on the old version, it did not end. */
    data class Handed(val offer: Updater.Offer) : UpdateStep

    /** [offer] is null when the look for a version failed. */
    data class Stopped(val offer: Updater.Offer?, val why: Int) : UpdateStep
}

/**
 * The update, from the offer to Android's installer: one button, what Android
 * asks said before it asks, and every way it can stop said in a sentence with
 * "Try again". [shown] is whether a dialog may be over the screen now, and
 * [asked] counts the presses of "Check for updates".
 */
@Composable
fun UpdateOffer(shown: Boolean, asked: Int) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var step by remember { mutableStateOf<UpdateStep?>(null) }
    var work by remember { mutableStateOf<Job?>(null) }

    fun look() {
        scope.launch {
            try {
                val offer = Updater.check()
                if (offer == null) {
                    val latest = context.getString(R.string.update_none, BuildConfig.VERSION_NAME)
                    Toast.makeText(context, latest, Toast.LENGTH_LONG).show()
                }
                step = offer?.let(UpdateStep::Offered)
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                step = UpdateStep.Stopped(null, Updater.reason(e))
            } finally {
                Updater.askedChecks += 1
            }
        }
    }

    fun install(offer: Updater.Offer) {
        if (!Updater.allowed(context)) {
            step = UpdateStep.Allow(offer)
            return
        }
        step = UpdateStep.Downloading(offer, 0)
        work = scope.launch {
            step = try {
                Updater.install(context, offer) { percent -> step = UpdateStep.Downloading(offer, percent) }
                UpdateStep.Handed(offer)
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("itsanas", "update: $e")
                UpdateStep.Stopped(offer, Updater.reason(e))
            }
        }
    }

    // Each time the application comes to the front, not only when it starts:
    // one left open for weeks heard of nothing. At most once a day all the same.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        when (val now = step) {
            is UpdateStep.Allow -> if (Updater.allowed(context)) install(now.offer)
            is UpdateStep.Handed -> step = UpdateStep.Stopped(now.offer, R.string.update_not_finished)
            null -> scope.launch { Updater.dueOffer(context)?.let { if (step == null) step = UpdateStep.Offered(it) } }
            else -> {}
        }
    }
    LaunchedEffect(asked) { if (asked > 0) look() }

    fun later() {
        work?.cancel()
        Updater.putOff(context)
        step = null
    }
    if (shown) step?.let { UpdateDialog(it, { offer -> if (offer == null) look() else install(offer) }, ::later) }
}

@Composable
private fun UpdateDialog(step: UpdateStep, go: (Updater.Offer?) -> Unit, later: () -> Unit) {
    val context = LocalContext.current
    // Shown over the installer for a moment: nothing to press.
    if (step is UpdateStep.Handed) return
    val (title, text, button) = when (step) {
        is UpdateStep.Offered -> Triple(
            stringResource(R.string.update_title, step.offer.version),
            stringResource(R.string.update_body, step.offer.size / 1_000_000 + 1),
            R.string.update_install,
        )
        is UpdateStep.Allow ->
            Triple(stringResource(R.string.update_allow_title), stringResource(R.string.update_allow_body), R.string.update_allow_go)
        is UpdateStep.Downloading ->
            Triple(stringResource(R.string.update_coming_title), stringResource(R.string.update_coming_body), null)
        is UpdateStep.Stopped ->
            Triple(stringResource(R.string.update_stopped_title), stringResource(step.why), R.string.retry)
        is UpdateStep.Handed -> return
    }
    AlertDialog(
        // A tap beside it does not stop a download.
        onDismissRequest = { if (step !is UpdateStep.Downloading) later() },
        title = { Text(title) },
        text = {
            Column {
                Text(text, Modifier.testTag("update-text"))
                if (step is UpdateStep.Downloading) {
                    LinearProgressIndicator({ step.percent / 100f }, Modifier.fillMaxWidth().padding(top = 16.dp))
                }
            }
        },
        confirmButton = {
            if (button != null) {
                TextButton({
                    when (step) {
                        is UpdateStep.Offered -> go(step.offer)
                        is UpdateStep.Allow -> Updater.askPermission(context)
                        is UpdateStep.Stopped -> go(step.offer)
                        else -> {}
                    }
                }, Modifier.testTag("update-go")) { Text(stringResource(button)) }
            }
        },
        dismissButton = {
            TextButton(later, Modifier.testTag("update-later")) {
                Text(stringResource(if (step is UpdateStep.Downloading) R.string.update_stop else R.string.update_later))
            }
        },
    )
}

/** What a version brought, once after its update; Settings shows it again on request. */
object News {
    /** The lines not read yet, in the phone's language, for the version [running]. */
    fun unread(context: Context, running: String = BuildConfig.VERSION_NAME): List<String> {
        val news = JSONObject(Native.news(Vault.home(context).absolutePath, running, false))
        if (!news.getBoolean("fresh")) return emptyList()
        val language = context.resources.configuration.locales[0].language.takeIf { it in listOf("fr", "zh") } ?: "en"
        val versions = news.getJSONArray("versions")
        return (0 until versions.length()).flatMap { at ->
            val lines = versions.getJSONObject(at).getJSONArray(language)
            (0 until lines.length()).map(lines::getString)
        }
    }

    fun read(context: Context, running: String = BuildConfig.VERSION_NAME) {
        Native.news(Vault.home(context).absolutePath, running, true)
    }
}

/** [News], over the files, until it is read. */
@Composable
fun WhatIsNew(shown: Boolean, running: String = BuildConfig.VERSION_NAME) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var lines by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(shown) {
        if (shown) lines = withContext(Dispatchers.IO) { runCatching { News.unread(context, running) }.getOrDefault(emptyList()) }
    }
    if (!shown || lines.isEmpty()) return
    fun read() {
        lines = emptyList()
        scope.launch(Dispatchers.IO) { runCatching { News.read(context, running) } }
    }
    AlertDialog(
        onDismissRequest = ::read,
        title = { Text(stringResource(R.string.news_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                lines.forEach { Text("\u2022 $it", Modifier.padding(bottom = 8.dp).testTag("news-line")) }
            }
        },
        confirmButton = {
            TextButton(::read, Modifier.testTag("news-ok")) { Text(stringResource(R.string.news_ok)) }
        },
    )
}
