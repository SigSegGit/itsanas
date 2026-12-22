package fr.ngas.itsanas

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL

/**
 * The application's own updates, outside Play (2026-10-31).
 *
 * The phone is installed by hand from a GitHub release, so nothing else ever
 * tells it a newer one exists. This reads the latest release's signed
 * manifest and leaves every trust decision to the native core
 * ([Native.checkUpdate], [Native.checkApk]): the signature is checked with the
 * release key compiled into this build, the downloaded APK against the size
 * and hashes that signature covers -- the checks a desktop node makes before
 * it replaces its own binary. Android then installs it only if it is signed
 * with the same key as the installed application, and asks the person first.
 *
 * Two sources, GitHub first, then the same files on the coordinator's host
 * for a network that cannot reach GitHub (a phone in China). Neither is
 * trusted: the signature decides. The desktop asks the same two, in the same
 * order (update.rs, `the_phone_asks_github_then_the_same_mirror_as_the_desktop`).
 */
object Updater {
    private val SOURCES = listOf(
        "https://github.com/SigSegGit/itsanas/releases/latest/download",
        "https://itsanas.ngas.fr/releases/latest/download",
    )

    /** The longest manifest read, the desktop's own bound (update.rs, `MANIFEST_MAX`). */
    private const val MANIFEST_MAX = 64L * 1024

    /** How many checks the person asked for have finished: what a test can see of a toast. */
    @Volatile
    var askedChecks = 0

    /** A newer release the signed manifest offers. */
    data class Offer(
        val version: String,
        /** The APK's file in the release, as the signed manifest names it. */
        val name: String,
        val size: Long,
        val manifest: String,
        val signature: String,
        /** Where the manifest came from: the APK is asked there first. */
        val source: String,
    )

    /**
     * The offer, or null when this is the latest release, from the first
     * source that answers. Throws on a bad signature, or when none answers.
     */
    suspend fun check(): Offer? = withContext(Dispatchers.IO) {
        var failure: java.io.IOException? = null
        for (source in SOURCES) {
            val manifest: String
            val signature: String
            try {
                manifest = text("$source/manifest.txt")
                signature = text("$source/manifest.txt.sig")
            } catch (e: java.io.IOException) {
                failure = e
                continue
            }
            val answer = JSONObject(Native.checkUpdate(manifest, signature))
            return@withContext if (!answer.getBoolean("update")) {
                null
            } else {
                Offer(answer.getString("version"), answer.getString("name"), answer.getLong("size"), manifest, signature, source)
            }
        }
        throw failure ?: java.io.IOException("no release source")
    }

    /**
     * The offer to show when the application opens, at most once a day: null
     * when it already asked today, when this is the latest release, or when
     * the check failed (offline, no source answering). A bad signature is
     * a failure too here; Settings -> Updates shows it in words.
     */
    suspend fun dueOffer(context: Context): Offer? {
        // A store updates what it installed, and forbids anything else to.
        if (BuildConfig.STORE) return null
        val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
        val now = System.currentTimeMillis()
        if (now - prefs.getLong("asked", 0L) < 24 * 60 * 60 * 1000L) return null
        prefs.edit().putLong("asked", now).apply()
        return try { check() } catch (e: Exception) { null }
    }

    /**
     * Download the offered APK, check it, and hand it to Android's installer.
     * Returns false when the person must first allow ITSaNAS to install apps:
     * the settings page for that has then been opened.
     */
    suspend fun install(context: Context, offer: Offer): Boolean {
        if (!context.packageManager.canRequestPackageInstalls()) {
            context.startActivity(
                Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${context.packageName}"),
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            return false
        }
        val apk = withContext(Dispatchers.IO) {
            val dir = File(context.cacheDir, "update").apply { mkdirs() }
            dir.listFiles()?.forEach { it.delete() }
            val file = File(dir, "ITSaNAS-${offer.version}.apk")
            var failure: Exception? = null
            val order = listOf(offer.source) + SOURCES.filter { it != offer.source }
            val checked = order.any { source ->
                try {
                    file.outputStream().use { fetch("$source/${offer.name}", offer.size, it) }
                    // Throws unless this is byte for byte the APK the signature names.
                    Native.checkApk(offer.manifest, offer.signature, file.path)
                    true
                } catch (e: Exception) {
                    failure = e
                    file.delete()
                    false
                }
            }
            if (!checked) throw failure ?: java.io.IOException("no release source")
            file
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", apk)
        context.startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        return true
    }

    /** A manifest or its signature. */
    private fun text(url: String): String =
        ByteArrayOutputStream().also { fetch(url, MANIFEST_MAX, it) }.toByteArray().decodeToString()

    /** What [url] answers, written to [out] as it comes: never past [most] bytes. */
    private fun fetch(url: String, most: Long, out: OutputStream) {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = true
        connection.connectTimeout = 15_000
        connection.readTimeout = 60_000
        try {
            val code = connection.responseCode
            if (code !in 200..299) {
                throw java.io.IOException("$url answered $code")
            }
            connection.inputStream.use { copyAtMost(it, out, most) }
        } finally {
            connection.disconnect()
        }
    }

    /**
     * Neither source is trusted, and nothing is checked before it is read: an
     * answer with no end filled the memory and took the application down.
     */
    internal fun copyAtMost(input: InputStream, out: OutputStream, most: Long) {
        val buffer = ByteArray(64 * 1024)
        var left = most
        while (true) {
            val read = input.read(buffer)
            if (read < 0) return
            left -= read
            if (left < 0) throw java.io.IOException("the answer is longer than a release's $most bytes")
            out.write(buffer, 0, read)
        }
    }
}
