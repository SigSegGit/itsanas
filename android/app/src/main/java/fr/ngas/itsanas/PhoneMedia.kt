package fr.ngas.itsanas

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.MediaStore
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject

/**
 * What the phone's library holds, folder by folder, for the Settings page to offer the
 * ones not sent yet. Which to offer is the library's (`phone_media.rs`); the system's
 * picker then opens at the folder, so that the person's tap is what lets the app read it.
 */
object PhoneMedia {
    /** The provider whose folders the picker shows for the phone's own storage and its cards. */
    private const val STORAGE = "com.android.externalstorage.documents"

    /** Where every phone's camera writes: offered uncounted to who did not let the library be read. */
    private const val CAMERA = "primary:DCIM/Camera"

    /** The page asks every two seconds, and a library is a hundred thousand rows. */
    private const val KEPT_MS = 10 * 60 * 1000L

    private class Counted(val at: Long, val folders: Map<String, Pair<Long, Long>>)

    @Volatile
    private var counted: Counted? = null

    /** What reads the whole library: photos alone, or a few chosen ones, would count wrong. */
    private fun whole(): List<String> = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        listOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO)
    } else {
        listOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    }

    /**
     * Since Android 14 the dialog offers a few chosen photos. Asked by its name, that answer
     * is told from the whole library; unnamed, Android says the library was granted.
     */
    fun wanted(): Array<String> = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        (whole() + Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED).toTypedArray()
    } else {
        whole().toTypedArray()
    }

    private fun allowed(context: Context) = whole().all {
        ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
    }

    private fun preferences(context: Context) = context.getSharedPreferences("phone-media", Context.MODE_PRIVATE)

    /**
     * Android does not ask again after a refusal or two: nor does the page. A dialog closed
     * without an answer is none, which Android tells by having no [reason] to explain.
     */
    fun answered(context: Context, answer: Map<String, Boolean>, reason: (String) -> Boolean) {
        val refused = answer.isNotEmpty() && !allowed(context) &&
            (answer.values.any { it } || whole().any(reason))
        if (refused || allowed(context)) preferences(context).edit().putBoolean("refused", refused).apply()
        counted = null
    }

    /** The account left this phone: the next one is asked afresh. */
    fun forget(context: Context) {
        preferences(context).edit().clear().apply()
        counted = null
    }

    /** Where the picker opens for the folder [id]; null for wherever it was last. */
    fun address(id: String): Uri? =
        id.ifEmpty { null }?.let { DocumentsContract.buildDocumentUri(STORAGE, it) }

    /** For the page: whether there is a permission to ask for, and the folders not sent yet. */
    fun json(context: Context): String {
        val allowed = allowed(context)
        val folders = mapOf(CAMERA to Pair(0L, 0L)) + if (allowed) count(context) else emptyMap()
        val sent = PhoneFolder.folders(context).mapNotNull { chosen ->
            runCatching { DocumentsContract.getTreeDocumentId(chosen.tree) }.getOrNull()
                ?.takeIf { chosen.tree.authority == STORAGE }
        }
        val rows = JSONArray()
        folders.filterKeys { id -> sent.none { within(id, it) } }.forEach { (id, size) ->
            rows.put(JSONObject().put("id", id).put("files", size.first).put("bytes", size.second))
        }
        return JSONObject()
            .put("ask", !allowed && !BuildConfig.STORE && !preferences(context).getBoolean("refused", false))
            .put("folders", rows)
            .toString()
    }

    /** Whether the folder [id] is [chosen], or inside it. */
    internal fun within(id: String, chosen: String): Boolean =
        id == chosen || id.startsWith(if (chosen.endsWith(':')) chosen else "$chosen/")

    @Synchronized
    private fun count(context: Context): Map<String, Pair<Long, Long>> {
        val now = SystemClock.elapsedRealtime()
        counted?.let { if (now - it.at < KEPT_MS) return it.folders }
        val found = runCatching { read(context) }
            .onFailure { android.util.Log.w("itsanas", "the library could not be counted: ${it.message}") }
            .getOrDefault(emptyMap())
        counted = Counted(now, found)
        return found
    }

    /** Files and bytes by folder, named as the picker's provider names it: `volume:path`. */
    private fun read(context: Context): Map<String, Pair<Long, Long>> {
        val named = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
        @Suppress("DEPRECATION")
        val columns = if (named) {
            arrayOf(MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.RELATIVE_PATH, MediaStore.MediaColumns.VOLUME_NAME)
        } else {
            arrayOf(MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.DATA)
        }
        val kind = MediaStore.Files.FileColumns.MEDIA_TYPE
        val media = "$kind IN (${MediaStore.Files.FileColumns.MEDIA_TYPE_IMAGE}, ${MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO})"
        val found = HashMap<String, Pair<Long, Long>>()
        context.contentResolver.query(MediaStore.Files.getContentUri("external"), columns, media, null, null)?.use { rows ->
            while (rows.moveToNext()) {
                val id = (if (named) folder(rows.getString(2), rows.getString(1)) else folder(rows.getString(1))) ?: continue
                val (files, bytes) = found[id] ?: Pair(0L, 0L)
                found[id] = Pair(files + 1, bytes + rows.getLong(0).coerceAtLeast(0))
            }
        }
        return found
    }

    /** `external_primary` and `DCIM/Camera/`, as Android says it since 10. */
    internal fun folder(volume: String?, path: String?): String? {
        val within = path?.trim('/')?.ifEmpty { null } ?: return null
        val name = if (volume == null || volume == "external_primary") "primary" else volume.uppercase()
        return "$name:$within"
    }

    /** The same from a file's whole path, before that: `/storage/emulated/0/DCIM/Camera/a.jpg`. */
    internal fun folder(file: String?): String? {
        val parts = file?.substringBeforeLast('/', "")?.removePrefix("/storage/")?.split('/') ?: return null
        val (volume, within) = if (parts[0] == "emulated") Pair("external_primary", parts.drop(2)) else Pair(parts[0], parts.drop(1))
        return folder(volume, within.joinToString("/"))
    }
}
