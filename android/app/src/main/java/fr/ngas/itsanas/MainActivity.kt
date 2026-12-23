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
        Host.attach(applicationContext)
        // The Recents card would show a file list, or the words.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(false)
        }
        setContent { ITSaNASTheme { App { taken -> incoming(intent, taken) } } }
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
    private fun foreign(uri: Uri): Boolean =
        uri.scheme == android.content.ContentResolver.SCHEME_CONTENT && uri.authority != "$packageName.files"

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
    var offered by remember { mutableStateOf<Updater.Offer?>(null) }
    var offerAsked by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    suspend fun page(mode: String): Screen = withContext(Dispatchers.IO) {
        val home = Vault.home(context).also { it.mkdirs() }
        Screen.Page(Native.pageStart(home.absolutePath, mode, Biometric.available(context)), mode)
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

    // A newer release, asked at most once a day when the application opens:
    // installed by hand, it hears of one from nothing else (Updater). Quiet
    // when offline or when GitHub does not answer: a failure here is not news
    // worth a dialog at every launch.
    LaunchedEffect(Unit) {
        offered = Updater.dueOffer(context)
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
            complaint = error.message
            Screen.Locked
        }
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
                    "update" -> scope.launch {
                        try {
                            val offer = Updater.check()
                            if (offer == null) {
                                val latest = context.getString(R.string.update_none, BuildConfig.VERSION_NAME)
                                Toast.makeText(context, latest, Toast.LENGTH_LONG).show()
                            }
                            offerAsked = offer != null
                            offered = offer
                        } catch (e: Exception) {
                            complaint = context.getString(R.string.update_failed, e.message ?: "")
                        } finally {
                            Updater.askedChecks += 1
                        }
                    }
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
                    val activity = context as FragmentActivity
                    Biometric.unlock(activity, { passphrase ->
                        scope.launch {
                            screen = try {
                                // Opened by the background already: the check was the point,
                                // but what it holds must be what opened the node.
                                if (Account.open) {
                                    val kept = Vault.current(context)
                                    check(kept == null || kept == passphrase) { context.getString(R.string.biometric_stale) }
                                    Vault.keep(context, passphrase)
                                } else {
                                    Account.unlock(context, passphrase)
                                }
                                Background.opened(context)
                                Screen.Ready
                            } catch (error: Throwable) {
                                // What the fingerprint holds opened nothing: the passphrase
                                // was changed since. Typing it works; asking again never would.
                                Biometric.disable(context)
                                complaint = error.message
                                Screen.Locked
                            }
                        }
                    }, { screen = Screen.Locked })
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
                complain = { complaint = it },
            )
            Screen.Ready -> {
                Files(
                    incoming,
                    onTaken = { taken += 1; incoming = incoming.drop(1) },
                    onSettings = {
                        scope.launch {
                            try {
                                screen = page("settings")
                            } catch (error: Throwable) {
                                complaint = error.message
                            }
                        }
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
    offered?.takeIf { screen == Screen.Ready || (offerAsked && screen is Screen.Page) }?.let { offer ->
        AlertDialog(
            onDismissRequest = { offered = null },
            title = { Text(stringResource(R.string.update_title, offer.version)) },
            text = { Text(stringResource(R.string.update_body, BuildConfig.VERSION_NAME)) },
            confirmButton = {
                TextButton({
                    // Without the permission, Android's settings open and this stays
                    // for the person coming back: the offer is made once a day.
                    if (context.packageManager.canRequestPackageInstalls()) offered = null
                    scope.launch {
                        try {
                            Updater.install(context, offer)
                        } catch (e: Exception) {
                            complaint = context.getString(R.string.update_failed, e.message ?: "")
                        }
                    }
                }) { Text(stringResource(R.string.update_install)) }
            },
            dismissButton = {
                TextButton({ offered = null }) { Text(stringResource(R.string.update_later)) }
            },
        )
    }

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
