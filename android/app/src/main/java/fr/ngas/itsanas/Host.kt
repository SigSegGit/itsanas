package fr.ngas.itsanas

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.flow.MutableSharedFlow
import java.util.concurrent.CompletableFuture

/** A secret the engine is waiting for, drawn by a Compose screen over the page. */
sealed interface Ask {
    /** Null: the person went Back, and the engine stops as a closed PC window does. */
    val answer: CompletableFuture<String?>

    class NewPassphrase(override val answer: CompletableFuture<String?>) : Ask
    class Passphrase(val purpose: String, override val answer: CompletableFuture<String?>) : Ask
    class Recovery(override val answer: CompletableFuture<String?>) : Ask

    /** The words, then three of them typed back: [positions] count from 1. */
    class Confirm(
        val phrase: String,
        val positions: List<Int>,
        override val answer: CompletableFuture<String?>,
    ) : Ask

    /** The words, read; Done answers anything. */
    class Words(val phrase: String, override val answer: CompletableFuture<String?>) : Ask
}

/**
 * What the Rust engine calls from its own thread (`host.rs`). Each question
 * parks that thread on a future while a screen is on top of the web view.
 * `@JvmStatic` because Rust looks the methods up on the class.
 */
object Host {
    @Volatile
    private var context: Context? = null

    /** The screen on top of the page, if the engine is waiting for a secret. */
    var current by mutableStateOf<Ask?>(null)
        private set

    /** What the page changed that the shell also draws or keeps: name, value. */
    val events = MutableSharedFlow<Pair<String, String>>(extraBufferCapacity = 32)

    fun attach(application: Context) {
        context = application.applicationContext
    }

    private fun ask(make: (CompletableFuture<String?>) -> Ask): String? {
        val future = CompletableFuture<String?>()
        val ask = make(future)
        current = ask
        return try {
            future.get()
        } catch (_: Exception) {
            null
        } finally {
            if (current === ask) current = null
        }
    }

    /** The page is leaving: a question nobody can answer any more is answered null. */
    fun cancelAll() {
        current?.answer?.complete(null)
    }

    @JvmStatic fun askNewPassphrase(): String? = ask { Ask.NewPassphrase(it) }

    @JvmStatic fun askPassphrase(purpose: String): String? = ask { Ask.Passphrase(purpose, it) }

    @JvmStatic fun askRecoveryPhrase(): String? = ask { Ask.Recovery(it) }

    @JvmStatic
    fun showAndConfirm(phrase: String, a: Int, b: Int, c: Int): String? =
        ask { Ask.Confirm(phrase, listOf(a, b, c), it) }

    @JvmStatic
    fun showWords(phrase: String) {
        ask { Ask.Words(phrase, it) }
    }

    /** The remembered copy; null when the person keeps none for the background. */
    @JvmStatic
    fun storedPassphrase(): String? = context?.let { Vault.rememberedPassphrase(it) }

    @JvmStatic
    fun storePassphrase(p: String) {
        val c = context ?: return
        // A new passphrase: what the fingerprint holds would open nothing, and
        // once the node is open it would be taken for the good one. With
        // nothing known here there is no telling, so it goes too.
        if (Vault.current(c) != p) Biometric.disable(c)
        Vault.keep(c, p)
    }

    @JvmStatic
    fun forgetPassphrase() {
        context?.let { Vault.forget(it) }
    }

    @JvmStatic
    fun serviceStart() {
        val c = context ?: return
        Background.opened(c)
    }

    /**
     * Not `Account.close`: the engine may hold the node while it asks, and
     * closing waits for the same lock. The router closes it when it hears
     * `signedOut`, `removed` or `closed`.
     */
    @JvmStatic
    fun serviceStop() {
        val c = context ?: return
        Account.markClosed()
        Background.disarm(c)
    }

    @JvmStatic
    fun event(name: String, value: String) {
        val c = context
        if (c != null) {
            when (name) {
                "theme" -> Appearance.follow(c, value)
                "metered" -> Vault.setContentOnMetered(c, value == "on")
                "background-key" -> Vault.setKeepsForBackground(c, value == "on")
                "upkeep" -> Upkeep.open(c, value)
                "upkeep-done" -> Upkeep.done(c, value)
                "permission" -> Permissions.change(c, value)
                "outside" -> Outside.allow(c, value == "on")
                "folder-line" -> PhoneFolder.setLine(c, value == "on")
                "folder-stop" -> PhoneFolder.stop(c, value)
                "pace" -> Front.wake()
                "invitation" -> Invited.answered()
                "share" -> sendText(c, value)
                // Here, not on a screen: it must be done whatever is drawn.
                "signedOut" -> {
                    Thumbs.forget(c)
                    // Kept: another application believes it saved, and the same account opens again.
                    Saving.warn(c, c.getString(R.string.outside_locked))
                }
                "removed", "account_removed" -> {
                    Thumbs.forget(c)
                    Saving.forget(c)
                    Outside.forget(c)
                    HomeView.forget(c)
                    Background.disarm(c)
                    PhoneFolder.forget(c)
                    PhoneMedia.forget(c)
                    Passes.forget(c)
                    Offload.forget(c)
                }
            }
        }
        events.tryEmit(name to value)
    }

    /** What the shell holds for the page's settings; null when it does not say. */
    @JvmStatic
    fun value(name: String): String? {
        val c = context ?: return null
        return when (name) {
            "biometric" -> if (Biometric.enabled(c)) "on" else "off"
            "metered" -> if (Vault.contentOnMetered(c)) "on" else "off"
            "background-key" -> if (Vault.keepsForBackground(c)) "on" else "off"
            "upkeep" -> Upkeep.json(c)
            "theme" -> Appearance.word()
            "permissions" -> Permissions.json(c)
            "updates" -> if (BuildConfig.STORE) "off" else "on"
            "folders" -> PhoneFolder.json(c)
            "media" -> PhoneMedia.json(c)
            "folder-line" -> if (PhoneFolder.lineOn(c)) "on" else "off"
            "outside" -> if (Outside.allowed(c)) "on" else "off"
            "invitation" -> Invited.link
            else -> null
        }
    }
}
