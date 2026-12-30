package fr.ngas.itsanas

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.withResumed
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume

/**
 * Unlocking with a fingerprint or a face instead of the passphrase.
 *
 * Opt-in, offered once after the passphrase is typed. The passphrase is then
 * kept only encrypted, under a key in the phone's Keystore that is usable only
 * right after a strong biometric check, and that Android destroys when a new
 * fingerprint or face is enrolled -- so somebody who adds their own finger to
 * the phone gets the passphrase screen, not the account. On any failure the
 * passphrase screen is the way in, and the 24 words remain the recovery.
 */
object Biometric {
    private const val KEY = "itsanas.biometric"
    private const val PREFS = "itsanas.biometric"
    private const val CIPHERTEXT = "ciphertext"
    private const val IV = "iv"
    private const val FAILED = "failed"
    private const val LOST = "lost"

    private const val ASKED = "asked"

    /** Openings the Keystore refuses in a row before what is kept is taken for lost. */
    private const val MOST_FAILED = 5

    /** Times the question is asked when the system takes it away, and the wait between two. */
    private const val MOST_ASKED = 4
    private const val AGAIN_MS = 400L

    /** Whether this run of the application counted a refusal already. */
    private var counted = false

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** Whether this phone has a strong biometric enrolled and usable. */
    fun available(context: Context): Boolean =
        BiometricManager.from(context).canAuthenticate(BIOMETRIC_STRONG) ==
            BiometricManager.BIOMETRIC_SUCCESS

    /** Whether the passphrase is kept behind the biometric check. */
    fun enabled(context: Context): Boolean = prefs(context).contains(CIPHERTEXT)

    /** Whether to offer it now: available, not enabled, never answered. */
    fun shouldOffer(context: Context): Boolean =
        available(context) && !enabled(context) && !prefs(context).getBoolean(ASKED, false)

    /** The person answered the offer; it is not asked again. */
    fun answered(context: Context) {
        prefs(context).edit().putBoolean(ASKED, true).apply()
    }

    /** Turn it off: the key and the encrypted passphrase go. */
    fun disable(context: Context) {
        prefs(context).edit().remove(CIPHERTEXT).remove(IV).remove(LOST).apply()
        runCatching { keyStore().deleteEntry(KEY) }
    }

    /** What is kept opens nothing any more, which nobody chose: turned off, and offered again. */
    fun lost(context: Context) {
        disable(context)
        prefs(context).edit().remove(ASKED).remove(FAILED).putBoolean(LOST, true).apply()
    }

    /**
     * Whether the passphrase is to be typed before the account shows: the fingerprint went
     * with nobody asking, as when somebody who knows the phone's code adds a finger of
     * theirs. The copy the background keeps does not stand in for it.
     */
    fun wantsPassphrase(context: Context): Boolean = prefs(context).getBoolean(LOST, false)

    /** The passphrase was typed, and opened the account. */
    fun typed(context: Context) = prefs(context).edit().remove(LOST).apply()

    /**
     * Ask for a fingerprint or face, then keep [passphrase] encrypted under it
     * and forget the background's copy if the person keeps none. [done] says
     * whether it is now enabled.
     */
    fun enable(activity: FragmentActivity, passphrase: String, done: (Boolean) -> Unit) {
        val cipher = sealing() ?: return done(false)
        prompt(activity, cipher, activity.getString(R.string.biometric_prompt_enrol), { unlocked ->
            val sealed = unlocked.doFinal(passphrase.toByteArray(Charsets.UTF_8))
            prefs(activity).edit()
                .putString(CIPHERTEXT, Base64.encodeToString(sealed, Base64.NO_WRAP))
                .putString(IV, Base64.encodeToString(unlocked.iv, Base64.NO_WRAP))
                .apply()
            // The background keeps its own copy unless the person said no.
            if (!Vault.keepsForBackground(activity)) Vault.forget(activity)
            Outside.guard(activity)
            done(true)
        }, {
            // A cancelled prompt leaves no key behind, so a later enrolment
            // has nothing to invalidate.
            if (!enabled(activity)) runCatching { keyStore().deleteEntry(KEY) }
            done(false)
        })
    }

    /**
     * A cipher that seals under the key, or null. A key a new enrolment
     * invalidated is replaced once: it threw out of the click handler, or
     * showed the Locked screen over an open account every time after.
     */
    private fun sealing(): Cipher? {
        fun attempt() = Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, key()) }
        return try {
            attempt()
        } catch (e: KeyPermanentlyInvalidatedException) {
            runCatching { keyStore().deleteEntry(KEY) }
            runCatching { attempt() }.getOrNull()
        } catch (e: Exception) {
            null
        }
    }

    /**
     * Ask for a fingerprint or face, the one way to open with them: the passphrase
     * kept, or null when the person wants to type it or nothing opens what is kept.
     *
     * Asked once the application is on the screen, and again when it is the system
     * that took the question away and not the person: right after an update, opened
     * from the installer, it was, and the passphrase was asked for (field report,
     * 2026-12-30).
     */
    suspend fun ask(activity: FragmentActivity): String? {
        repeat(MOST_ASKED) { asked ->
            if (asked > 0) delay(AGAIN_MS)
            activity.lifecycle.withResumed { }
            // Once for each time the application runs: a finger tried again and again is not a loss.
            val cipher = opening(activity, counted = !counted, last = asked == MOST_ASKED - 1)
            counted = true
            val sealed = prefs(activity).getString(CIPHERTEXT, null) ?: return null
            if (cipher != null) {
                val answer = suspendCancellableCoroutine { waiting ->
                    prompt(activity, cipher, activity.getString(R.string.biometric_prompt_unlock), { unlocked ->
                        val opened = String(unlocked.doFinal(Base64.decode(sealed, Base64.NO_WRAP)), Charsets.UTF_8)
                        if (waiting.isActive) waiting.resume(Answer(opened, bySystem = false))
                    }, { error -> if (waiting.isActive) waiting.resume(Answer(null, isBySystem(error))) })
                }
                if (!answer.bySystem) return answer.passphrase
            }
        }
        return null
    }

    private class Answer(val passphrase: String?, val bySystem: Boolean)

    /** Whether the question went without the person having refused it, or failed it. */
    internal fun isBySystem(error: Int?): Boolean = error in setOf(
        BiometricPrompt.ERROR_CANCELED,
        BiometricPrompt.ERROR_HW_UNAVAILABLE,
        BiometricPrompt.ERROR_UNABLE_TO_PROCESS,
        BiometricPrompt.ERROR_VENDOR,
    )

    /**
     * The cipher that opens the passphrase kept, once the person is checked; null
     * when there is none now. A key that is gone, for a new enrolment, a restored
     * phone or a keystore that was cleared, is [lost]. Any other refusal is the
     * Keystore's own, busy as it can be right after an update: it was taken
     * for a lost key, and the fingerprint turned off for good. What is kept stays for the next opening, unless it refuses at [MOST_FAILED] openings of the application in a row ([counted]).
     */
    internal fun opening(context: Context, counted: Boolean = true, last: Boolean = true): Cipher? {
        val stored = prefs(context)
        val iv = stored.getString(IV, null)
        if (iv == null || !stored.contains(CIPHERTEXT)) return null
        return try {
            val store = keyStore()
            // Not told by the refusal: a Keystore that is busy says "unrecoverable" too, and may
            // say that there is no key. Believed only when it is still so a while later.
            if (!store.containsAlias(KEY)) {
                if (last) lost(context)
                return null
            }
            val key = store.getKey(KEY, null) as? SecretKey ?: throw UnrecoverableKeyException("no key")
            Cipher.getInstance(TRANSFORMATION).apply {
                init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP)))
            }.also { stored.edit().remove(FAILED).apply() }
        } catch (e: Exception) {
            val failed = stored.getInt(FAILED, 0) + if (counted) 1 else 0
            if (isGone(e) || failed >= MOST_FAILED) lost(context) else stored.edit().putInt(FAILED, failed).apply()
            null
        }
    }

    /** Whether [refusal] says the key is no more, and not that the Keystore did not answer. */
    internal fun isGone(refusal: Exception): Boolean = refusal is KeyPermanentlyInvalidatedException

    private fun prompt(
        activity: FragmentActivity,
        cipher: Cipher,
        title: String,
        success: (Cipher) -> Unit,
        failure: (Int?) -> Unit,
    ) {
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle(title)
            .setNegativeButtonText(activity.getString(R.string.unlock_use_passphrase))
            .setAllowedAuthenticators(BIOMETRIC_STRONG)
            .build()
        BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                val unlocked = result.cryptoObject?.cipher ?: return failure(null)
                try {
                    success(unlocked)
                } catch (e: Exception) {
                    failure(null)
                }
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = failure(errorCode)
        }).authenticate(info, BiometricPrompt.CryptoObject(cipher))
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun key(): SecretKey {
        (keyStore().getKey(KEY, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setUserAuthenticationRequired(true)
            .setInvalidatedByBiometricEnrollment(true)
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
                } else {
                    @Suppress("DEPRECATION")
                    setUserAuthenticationValidityDurationSeconds(-1)
                }
            }
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply { init(spec) }
            .generateKey()
    }

    private const val TRANSFORMATION = "AES/GCM/NoPadding"
}
