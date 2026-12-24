package fr.ngas.itsanas

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.core.content.FileProvider
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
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
    internal val SOURCES = listOf(
        "https://github.com/SigSegGit/itsanas/releases/latest/download",
        "https://itsanas.ngas.fr/releases/latest/download",
    )

    /** Where a test's own server stands, and what stands for the core that checks. */
    internal var sources = SOURCES
    internal var checkUpdate: (String, String) -> String = { manifest, signature -> Native.checkUpdate(manifest, signature) }
    internal var checkApk: (String, String, String) -> String =
        { manifest, signature, path -> Native.checkApk(manifest, signature, path) }

    /** Cuts in a row with nothing more received before a source is given up. */
    private const val TRIES = 4

    private const val DAY_MS = 24 * 60 * 60 * 1000L

    /** The phone has no room for the update. */
    class NoRoom : java.io.IOException("no room for the update")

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
        for (source in sources) {
            val manifest: String
            val signature: String
            try {
                manifest = text("$source/manifest.txt")
                signature = text("$source/manifest.txt.sig")
            } catch (e: java.io.IOException) {
                failure = e
                continue
            }
            val answer = JSONObject(checkUpdate(manifest, signature))
            return@withContext if (!answer.getBoolean("update")) {
                null
            } else {
                Offer(answer.getString("version"), answer.getString("name"), answer.getLong("size"), manifest, signature, source)
            }
        }
        throw failure ?: java.io.IOException("no release source")
    }

    /**
     * The offer to show when the application comes to the front, asked for at
     * most once a day once it was answered: null when it was put off or found
     * nothing within the day, when this is the latest release, or when the
     * check failed (offline, no source answering), which is not news worth a
     * dialog and is tried again at the next opening. An update handed to
     * Android's installer that this is not is offered again at once.
     */
    suspend fun dueOffer(context: Context): Offer? {
        // A store updates what it installed, and forbids anything else to.
        if (BuildConfig.STORE) return null
        val prefs = prefs(context)
        val handed = prefs.getString("handed", null)
        if (handed == BuildConfig.VERSION_NAME) {
            // It is in place: what brought it takes no more room.
            withContext(Dispatchers.IO) { folder(context).deleteRecursively() }
            prefs.edit().remove("handed").apply()
        }
        val unfinished = handed != null && handed != BuildConfig.VERSION_NAME
        val since = System.currentTimeMillis() - prefs.getLong("asked", 0L)
        // A clock set back is not a day still running.
        if (!unfinished && since in 0 until DAY_MS) return null
        return try {
            check().also { if (it == null) putOff(context) else told(context, it.version) }
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            null
        }
    }

    /**
     * Say once, with the application closed, that a version is ready: an
     * application rarely opened stayed behind the account's other machines.
     * Asked for once a day; a version already offered or said is not said again.
     */
    suspend fun tell(context: Context) {
        if (BuildConfig.STORE) return
        val prefs = prefs(context)
        if (System.currentTimeMillis() - prefs.getLong("looked", 0L) in 0 until DAY_MS) return
        val offer = try {
            check()
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            return
        }
        prefs.edit().putLong("looked", System.currentTimeMillis()).apply()
        if (offer == null || offer.version == prefs.getString("told", null)) return
        if (Notices.update(context, offer.version)) {
            told(context, offer.version)
            // Opened from there, the application offers it, whatever it was answered today.
            prefs.edit().remove("asked").apply()
        }
    }

    private fun told(context: Context, version: String) {
        prefs(context).edit().putString("told", version).apply()
    }

    /** Not offered again before a day: the person said later, or there is none. */
    fun putOff(context: Context) {
        prefs(context).edit().putLong("asked", System.currentTimeMillis()).remove("handed").apply()
    }

    private fun prefs(context: Context) = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

    private fun folder(context: Context) = File(context.cacheDir, "update")

    /** Whether Android lets this application hand it an update. */
    fun allowed(context: Context): Boolean = context.packageManager.canRequestPackageInstalls()

    /** Android's own screen for that, at this application. */
    fun askPermission(context: Context) {
        val here = Uri.parse("package:${context.packageName}")
        try {
            context.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, here).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        } catch (none: ActivityNotFoundException) {
            // Some makers' phones have the list only.
            context.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }

    /** The sentence for what stopped an update. */
    fun reason(error: Exception): Int = when (error) {
        is NoRoom -> R.string.update_no_room
        is Refused -> R.string.update_refused
        is java.io.IOException -> R.string.update_no_network
        else -> R.string.update_refused
    }

    /**
     * Download the offered APK, check it, and hand it to Android's installer,
     * saying how much is here as it comes. What a cut left is gone on from,
     * and a file already whole is not downloaded again.
     */
    suspend fun install(context: Context, offer: Offer, progress: (Int) -> Unit) {
        val apk = withContext(Dispatchers.IO) {
            val dir = folder(context).apply { mkdirs() }
            val file = File(dir, "ITSaNAS-${offer.version}.apk")
            dir.listFiles()?.filter { it != file }?.forEach { it.delete() }
            if (!genuine(offer, file)) download(offer, dir, file, progress)
            file
        }
        prefs(context).edit().putString("handed", offer.version).apply()
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", apk)
        context.startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }

    private fun genuine(offer: Offer, file: File): Boolean = file.length() == offer.size && try {
        checkApk(offer.manifest, offer.signature, file.path)
        true
    } catch (e: Exception) {
        false
    }

    /** [file], whole and checked, from the first source that gives it. */
    private suspend fun download(offer: Offer, dir: File, file: File, progress: (Int) -> Unit) {
        // Android keeps a second copy while it installs.
        if (dir.usableSpace + file.length() < 2 * offer.size + ROOM) throw NoRoom()
        var failure: Exception? = null
        for (source in listOf(offer.source) + sources.filter { it != offer.source }) {
            try {
                resume("$source/${offer.name}", offer.size, file) { here -> progress((here * 100 / offer.size).toInt()) }
                // Throws unless this is byte for byte the APK the signature names.
                checkApk(offer.manifest, offer.signature, file.path)
                return
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // A whole file refused is not gone on from; a part of one is.
                if (file.length() >= offer.size) file.delete()
                failure = e
            }
        }
        throw failure ?: java.io.IOException("no release source")
    }

    /** [url] into [file] to [size] bytes, each try going on from what the last left. */
    private suspend fun resume(url: String, size: Long, file: File, progress: (Long) -> Unit) {
        if (file.length() >= size) file.delete()
        var tries = 0
        while (true) {
            val had = file.length()
            try {
                fetch(url, size, had, { again -> FileOutputStream(file, again) }, progress)
                if (file.length() >= size) return
                throw java.io.IOException("$url ended at ${file.length()} of $size bytes")
            } catch (e: Refused) {
                throw e
            } catch (e: java.io.IOException) {
                tries = if (file.length() > had) 1 else tries + 1
                if (tries >= TRIES) throw e
                delay(1000L shl tries)
            }
        }
    }

    private const val ROOM = 20_000_000L

    /** The server answered, and not with the file: no other try will do. */
    private class Refused(said: String) : java.io.IOException(said)

    /** A manifest or its signature. */
    private suspend fun text(url: String): String =
        ByteArrayOutputStream().also { out -> fetch(url, MANIFEST_MAX, 0, { out }) {} }.toByteArray().decodeToString()

    /**
     * What [url] answers after the first [from] bytes, written as it comes to
     * what [to] opens (true: after what is there): never past [most] bytes in
     * all. A server that does not go on from there gives it from the start.
     */
    private suspend fun fetch(url: String, most: Long, from: Long, to: (Boolean) -> OutputStream, progress: (Long) -> Unit) {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = true
        connection.connectTimeout = 15_000
        connection.readTimeout = 60_000
        if (from > 0) connection.setRequestProperty("Range", "bytes=$from-")
        try {
            val code = connection.responseCode
            if (code !in 200..299) throw Refused("$url answered $code")
            val again = code == HttpURLConnection.HTTP_PARTIAL
            val had = if (again) from else 0
            val job = currentCoroutineContext()
            to(again).use { out ->
                connection.inputStream.use {
                    copyAtMost(it, out, most - had) { copied ->
                        job.ensureActive()
                        progress(had + copied)
                    }
                }
            }
        } finally {
            connection.disconnect()
        }
    }

    /**
     * Neither source is trusted, and nothing is checked before it is read: an
     * answer with no end filled the memory and took the application down.
     */
    internal fun copyAtMost(input: InputStream, out: OutputStream, most: Long, copied: (Long) -> Unit = {}) {
        val buffer = ByteArray(64 * 1024)
        var left = most
        while (true) {
            val read = input.read(buffer)
            if (read < 0) return
            left -= read
            if (left < 0) throw java.io.IOException("the answer is longer than a release's $most bytes")
            out.write(buffer, 0, read)
            copied(most - left)
        }
    }
}
