package fr.ngas.itsanas

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.fragment.app.FragmentActivity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The phone's thin host. Everything an account is or does -- first run,
 * recovery, settings, devices, space -- is the page the engine serves, the same
 * as on a PC; this draws only what a page cannot: the screens that ask for a
 * secret, Unlock, the files, the update offer.
 */
// A FragmentActivity because the biometric prompt is a fragment.
class MainActivity : FragmentActivity() {
    /** The name of the note the words shared into this screen are in ([sharedText]). */
    private var note: String? = null

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("note", note)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        Appearance.load(this)
        Appearance.phoneDark = isNight(resources.configuration)
        super.onCreate(savedInstanceState)
        note = savedInstanceState?.getString("note")
        if (savedInstanceState == null) Shortcuts.take(intent)
        Host.attach(applicationContext)
        // The Recents card would show a file list, or the words.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(false)
        }
        setContent {
            // Older systems have no such switch: with the fingerprint on, no picture at all.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU && Biometric.enabled(this)) SecureScreen()
            ITSaNASTheme { App { taken -> incoming(intent, taken) } }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        Appearance.phoneDark = isNight(newConfig)
    }

    private fun isNight(config: Configuration) =
        config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    /**
     * Files another application shared into this one, if any, past the [taken]
     * first ones: Android hands a screen it makes again the intent it had.
     *
     * Two spellings because the typed accessors arrived in Android 13 and the
     * older ones are deprecated but not gone. Using only the new pair would
     * refuse to run below 33; using only the old pair warns and will one day
     * stop working. Both, chosen at runtime.
     */
    @Suppress("DEPRECATION")
    private fun incoming(intent: Intent?, taken: Int): List<Uri> = when (intent?.action) {
        Intent.ACTION_SEND -> if (taken > 0) emptyList() else {
            val stream = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                intent.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
            }
            if (stream != null) listOf(stream).filter(::foreign) else listOfNotNull(sharedText(intent))
        }

        Intent.ACTION_SEND_MULTIPLE ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
            }.orEmpty().filter(::foreign).drop(taken)

        else -> emptyList()
    }

    /**
     * A shared stream another application serves: `content://`, and not this
     * application's own provider. A `file://` stream, or one of our own URIs,
     * would have had this application read its own private files into the
     * account at another application's request.
     */
    private fun foreign(uri: Uri): Boolean {
        // "0@fr.example.files" names the same provider, for a given user.
        val served = uri.authority?.substringAfterLast('@') ?: return false
        return uri.scheme == android.content.ContentResolver.SCHEME_CONTENT &&
            served != packageName && !served.startsWith("$packageName.")
    }

    /**
     * A share that carries words and no file -- a link from the browser, a
     * passage of text -- kept as a note, as a storage app does. Without this
     * the app opened and nothing came in, with nothing said.
     *
     * In clear in the cache until the account takes it: the same one when the
     * screen is made again meanwhile, over the unlock, and not one more.
     */
    private fun sharedText(intent: Intent): Uri? {
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.takeIf { it.isNotBlank() }
            ?: return null
        val dir = java.io.File(cacheDir, "shared-text").also { it.mkdirs() }
        val name = note ?: run {
            val stamp = java.text.SimpleDateFormat("yyyy-MM-dd HH-mm-ss", java.util.Locale.ROOT)
            "Note ${stamp.format(java.util.Date())}.txt".also { note = it }
        }
        val words = java.io.File(dir, name)
        words.writeText(text)
        return Uri.fromFile(words)
    }
}

private sealed interface Screen {
    data object Opening : Screen
    data object Locked : Screen
    data object Biometric : Screen

    /** The engine's page: `setup` (first run) or `settings`. */
    data class Page(val url: String, val mode: String) : Screen
    data object Ready : Screen
}

@Composable
private fun App(shared: (Int) -> List<Uri>) {
    val context = LocalContext.current
    // What was shared in, less what already went in: the files screen is drawn
    // anew after each Settings, and added it all again.
    var taken by rememberSaveable { mutableStateOf(0) }
    var incoming by remember { mutableStateOf(shared(taken)) }
    var screen by remember { mutableStateOf<Screen>(Screen.Opening) }
    var complaint by remember { mutableStateOf<String?>(null) }
    var updateAsked by remember { mutableStateOf(0) }
    val scope = rememberCoroutineScope()

    suspend fun page(mode: String, section: String = ""): Screen = withContext(Dispatchers.IO) {
        val home = Vault.home(context).also { it.mkdirs() }
        val url = Native.pageStart(home.absolutePath, mode, Biometric.available(context))
        Screen.Page(PrivateFolders.page(url, section) ?: if (section.isEmpty()) url else "$url&section=$section", mode)
    }

    // Leaving the page: the screen changes first, so the engine's late
    // "closed" is not read as a page that ended by itself.
    fun leave(next: Screen) {
        screen = next
        // Not on another thread: it does not wait for the engine, and a queued stop
        // could land after the next page opened, and stop that one.
        runCatching { Native.pageStop() }
        Host.cancelAll()
    }

    // Unlock without asking, when the passphrase was remembered. An application
    // that demands a long passphrase on every launch gets a short one.
    LaunchedEffect(Unit) {
        screen = try {
            if (!Account.exists(context)) {
                page("setup")
            } else if (Biometric.enabled(context)) {
                // The fingerprint or face check below decides, even over a node
                // the background opened with its own copy of the passphrase.
                Screen.Biometric
            } else if (Biometric.wantsPassphrase(context)) {
                Screen.Locked
            } else if (Account.open) {
                // The process lived on, and the node with it.
                Screen.Ready
            } else {
                val remembered = Vault.rememberedPassphrase(context)
                if (remembered == null) {
                    Screen.Locked
                } else {
                    Account.unlock(context, remembered)
                    Background.opened(context)
                    Screen.Ready
                }
            }
        } catch (error: Throwable) {
            if (error is CancellationException) throw error
            complaint = error.message
            Screen.Locked
        }
    }

    // A link somebody sent opens Settings on it, once the account is open. With
    // no account, the setup page reads it.
    LaunchedEffect(screen, Invited.isNew) {
        if (screen != Screen.Ready || !Invited.isNew) return@LaunchedEffect
        Invited.shown()
        orSay({ complaint = it }, "unknown failure") { screen = page("settings") }
    }

    // Asked for by the Settings page, which has no picker of its own.
    val folderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                PhoneFolder.choose(context, tree)
                Background.arm(context)
                PhoneFolder.syncInBackground(context)
            } catch (error: Exception) {
                if (error is CancellationException) throw error
                complaint = error.message
            }
        }
    }

    // Chosen in Settings: where this phone is, for the account's other
    // machines. In the background is a question of its own, asked second.
    val behindPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        scope.launch(Dispatchers.IO) { Whereabouts.tell(context) }
    }
    val placePermission = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        // Refused, the page says what stops and how to change it (Permissions.kt).
        if (!Whereabouts.allowed(context)) return@rememberLauncherForActivityResult
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && !BuildConfig.STORE) {
            behindPermission.launch(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
        } else {
            scope.launch(Dispatchers.IO) { Whereabouts.tell(context) }
        }
    }

    // To count the library's folders for the page. Refused, the camera's is
    // offered all the same, and any folder can be chosen.
    val mediaPermission = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { answer ->
        PhoneMedia.answered(context, answer) { name ->
            (context as? android.app.Activity)?.shouldShowRequestPermissionRationale(name) == true
        }
    }

    // What the page changed that this app also draws or keeps.
    LaunchedEffect(Unit) {
        Host.events.collect { (name, value) ->
            val current = screen
            try {
                when (name) {
                    "update" -> updateAsked += 1

                    "locate" -> if (value != "off") placePermission.launch(Whereabouts.wanted(value))

                    "media-ask" -> mediaPermission.launch(PhoneMedia.wanted())

                    "folder-add" -> try {
                        folderPicker.launch(PhoneMedia.address(value))
                    } catch (none: ActivityNotFoundException) {
                        complaint = none.message
                    }

                    "closed" -> if (current is Screen.Page) {
                        screen = if (value == "done") {
                            // The engine leaves the node closed: open it here, or
                            // Ready would stand on an empty slot.
                            val remembered = if (Account.open) null else Vault.current(context)
                            // Kept or typed, it does not stand in for the fingerprint.
                            if (remembered != null && Biometric.enabled(context)) {
                                Screen.Biometric
                            } else {
                                if (remembered != null) Account.unlock(context, remembered)
                                if (Account.open) {
                                    Background.opened(context)
                                    Screen.Ready
                                } else {
                                    Screen.Locked
                                }
                            }
                        } else {
                            // Nobody touched it for a while: a fresh page, a fresh key.
                            page(current.mode)
                        }
                    }

                    "signedOut" -> {
                        // Or a fingerprint would still open what was signed out of.
                        Biometric.disable(context)
                        Account.close(context)
                        leave(Screen.Locked)
                    }

                    "removed", "account_removed" -> {
                        Account.close(context)
                        Vault.forget(context)
                        Biometric.disable(context)
                        screen = page("setup")
                    }

                    "biometric" -> {
                        if (value == "on") {
                            val passphrase = Vault.current(context)
                            if (passphrase != null) {
                                Biometric.enable(context as FragmentActivity, passphrase) { on ->
                                    if (!on) complaint = context.getString(R.string.biometric_failed)
                                }
                            } else {
                                complaint = context.getString(R.string.biometric_failed)
                            }
                        } else {
                            Biometric.disable(context)
                        }
                    }
                }
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                complaint = error.message
                screen = Screen.Locked
            }
        }
    }

    Box(Modifier.fillMaxSize()) {
        when (val current = screen) {
            Screen.Opening -> Centred { CircularProgressIndicator() }
            Screen.Biometric -> {
                // Android can drop its prompt without a word, and a spinner alone
                // would then be a dead end.
                Centred {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        CircularProgressIndicator()
                        TextButton({ screen = Screen.Locked }) {
                            Text(stringResource(R.string.unlock_use_passphrase))
                        }
                    }
                }
                LaunchedEffect(Unit) {
                    val passphrase = Biometric.ask(context as FragmentActivity)
                    screen = if (passphrase == null) {
                        Screen.Locked
                    } else {
                        try {
                            // Opened by the background already: the check was the point,
                            // but what it holds must be what opened the node.
                            if (Account.open && Vault.current(context) == passphrase) {
                                Vault.keep(context, passphrase)
                            } else {
                                Account.unlock(context, passphrase)
                            }
                            Background.opened(context)
                            Screen.Ready
                        } catch (error: Throwable) {
                            if (error is CancellationException) throw error
                            // The passphrase was changed since: typing it works, asking again
                            // never would. Any other failure is not the fingerprint's, which stays.
                            val stale = Account.refusedPassphrase(error)
                            if (stale) Biometric.lost(context)
                            complaint = if (stale) context.getString(R.string.biometric_stale) else error.message
                            Screen.Locked
                        }
                    }
                }
            }
            is Screen.Page -> Page(
                url = current.url,
                onLeave = {
                    if (current.mode == "setup") {
                        // Back from the first step: out of the app, nothing was made.
                        leave(Screen.Opening)
                        (context as FragmentActivity).finish()
                    } else {
                        leave(Screen.Ready)
                    }
                },
                modifier = Modifier.fillMaxSize().safeDrawingPadding(),
            )
            Screen.Locked -> Unlock(
                onOpen = { Background.opened(context); screen = Screen.Ready },
                // The check was put off, or the system took it away: asked again, not lost.
                onFinger = if (Biometric.enabled(context)) ({ screen = Screen.Biometric }) else null,
                complain = { complaint = it },
            )
            Screen.Ready -> {
                Home(
                    incoming,
                    onTaken = { taken += 1; incoming = incoming.drop(1) },
                    onSettings = { section ->
                        scope.launch { orSay({ complaint = it }, "unknown failure") { screen = page("settings", section) } }
                    },
                ) { complaint = it }
                // Offered once, after the passphrase was typed and worked.
                var offer by remember { mutableStateOf(Biometric.shouldOffer(context)) }
                if (offer) {
                    AlertDialog(
                        onDismissRequest = { offer = false; Biometric.answered(context) },
                        title = { Text(stringResource(R.string.biometric_title)) },
                        text = { Text(stringResource(R.string.biometric_body)) },
                        confirmButton = {
                            TextButton({
                                offer = false
                                Biometric.answered(context)
                                val passphrase = Vault.current(context)
                                if (passphrase != null) {
                                    Biometric.enable(context as FragmentActivity, passphrase) { on ->
                                        if (!on) complaint = context.getString(R.string.biometric_failed)
                                    }
                                }
                            }) { Text(stringResource(R.string.biometric_on)) }
                        },
                        dismissButton = {
                            TextButton({ offer = false; Biometric.answered(context) }) {
                                Text(stringResource(R.string.biometric_not_now))
                            }
                        },
                    )
                }
            }
        }

        // A secret the engine is waiting for, over whatever is showing.
        Host.current?.let { AskOverlay(it) }
    }

    // Not over the fingerprint: answering one interrupted the other, on a real phone,
    // and the screen under them never came back. Settings asked for this one.
    UpdateOffer(screen == Screen.Ready || (updateAsked > 0 && screen is Screen.Page), updateAsked)
    WhatIsNew(screen == Screen.Ready)

    complaint?.let { message ->
        AlertDialog(
            onDismissRequest = { complaint = null },
            confirmButton = {
                TextButton({ complaint = null }, Modifier.testTag("complaint-close")) {
                    Text(stringResource(R.string.close))
                }
            },
            title = { Text(stringResource(R.string.did_not_work)) },
            text = { Text(message, Modifier.testTag("complaint")) },
        )
    }
}

@Composable
internal fun Centred(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { content() }
}
