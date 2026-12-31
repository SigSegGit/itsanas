package fr.ngas.itsanas

import org.json.JSONArray
import org.json.JSONObject

/**
 * Everything this application is allowed to ask the core.
 *
 * One object, one library load, and every call answers with a JSON string or
 * throws [NativeException]. The shape is deliberate: each crossing into Rust
 * allocates and can throw, so the calls are whole operations rather than field
 * getters. Listing a thousand files is one crossing.
 *
 * Every one of these blocks. Nothing here may be called on the main thread —
 * the operations touch a disk or a socket, and `Files` runs them through
 * `withContext(Dispatchers.IO)`.
 */
object Native {
    init {
        System.loadLibrary("itsanas_android")
    }

    external fun exists(home: String): Boolean

    /** {"min":6,"max":128}: the rule the screens state and check as you type. */
    external fun passphraseRule(): String

    external fun open(home: String, passphrase: String): String

    /**
     * Debug builds and instrumented tests only: every node this process creates,
     * restores or opens is pinned to this coordinator instead of the official one.
     * Kotlin never calls it outside androidTest. [device] may be empty (no pin). A
     * release build throws.
     */
    external fun useCoordinatorForTests(address: String, device: String): String

    external fun close(): String

    /**
     * Bring the hosting loop in line with the shared policy. It is the daemon's
     * own: this says what the phone can see and draws nothing. Returns JSON
     * with `running` and `because`.
     */
    external fun hostTick(
        metered: Boolean,
        charging: Boolean,
        percent: Int,
        contentOnMetered: Boolean,
        meteredUsed: Long,
    ): String

    /** Whether the phone is worth asking where it is (Whereabouts). */
    external fun placeDue(): Boolean

    /** Whether another machine of the account asked where the phone is now, and it answers. */
    external fun placeAsked(): Boolean

    /** Whether the phone answers when asked: its background job then hears the account every pass. */
    external fun placeListens(): Boolean

    /** The system says the phone was at this point, [at] in unix seconds. */
    external fun placeRead(latitude: Double, longitude: Double, accuracy: Double, at: Long): String

    /** Stop the hosting loop, and wait for it. */
    external fun hostStop(): String

    /** The battery level at or below which the owner asked for the background to stop. */
    external fun batteryFloor(): Int

    /**
     * Serve the setup engine's page on 127.0.0.1 and answer its address (the
     * key is in the fragment). [mode] is "setup" or "settings". Secrets are
     * asked through [Host]; the first call finds that class, so it must come
     * from a Java thread.
     */
    external fun pageStart(home: String, mode: String, biometric: Boolean): String

    /** The person left the page: the engine stops. */
    external fun pageStop(): String

    /** Recover the passphrase from the 24 words, on the app's own screens. */
    external fun forgot(home: String): String

    /** {"ok":bool,"wordIndex":n|null,"count":n}: the words as they are typed. */
    external fun checkWords(phrase: String): String

    external fun status(): String

    /**
     * What to notify now, each said once by this answer and not again: `alert`, "unwritable",
     * "short", "lowdisk" or null; `silent`, the names of machines just gone quiet; `offers`,
     * what other accounts just offered (`phone/alerts.rs`).
     */
    external fun alertDue(): String

    /** JSON: whether the signed release offers a newer APK (see [Updater]). */
    external fun checkUpdate(manifest: String, signature: String): String

    /** "ok" when the file at [path] is the APK the signed release names. */
    external fun checkApk(manifest: String, signature: String, path: String): String

    /**
     * `{"fresh", "versions": [{"version", "en", "fr", "zh"}]}`: what the version
     * [running] brought the node at [home]; [read] keeps that it was read.
     */
    external fun news(home: String, running: String, read: Boolean): String

    external fun list(): String

    external fun listAt(folder: String): String

    /**
     * Every photo and film of the account, the newest first, on a clock [utcOffset] seconds
     * ahead of UTC: `{"photos":[[path,size,taken,where,film,key,onPhone?],...],"months":[[202612,n],...],"complete":true}`.
     * [Photos] reads it.
     */
    external fun photos(utcOffset: Long): String

    /**
     * The files whose name or folders hold every word of [asked]: `{"files":[...],"found":n}`.
     * The account is listed when [again] says so: at each letter it would be waited for.
     */
    external fun find(asked: String, again: Boolean): String

    /**
     * What was typed in a search that opens hidden private folders:
     * `{"private","found":[{"id","title"}],"wait"}`. It tries a password, which takes a moment.
     */
    external fun privateLook(typed: String): String

    /** What the search is for, `{"private","keep"}`: files again when [files]. */
    external fun privateSearch(files: Boolean): String

    /** Files, and folders ending in `/`, for the page of the private folders to move in. */
    external fun privateChoose(pathsJson: String): String

    /** The search is over: what it kept in memory goes. */
    external fun findOver()

    /** Have a file on this phone, fetched from another machine when it is not. */
    external fun bringHere(path: String): String

    /** At most [most] bytes of a file from [offset] on, from this phone only; empty past its end. */
    external fun readPart(path: String, offset: Long, most: Int): ByteArray

    /**
     * The photos this phone could free, taken before [before] on the person's clock: as
     * [photos] answers, and `waiting`, how many no two other machines hold yet.
     */
    external fun offloadCandidates(utcOffset: Long, before: Long): String

    /** Read one original of the account's file [path], for the next [offloadProve]. */
    external fun offloadRead(path: String, original: java.io.InputStream): String

    /** Those read that two machines prove they hold now: `{"proved":[path,...],"machines":n}`. */
    external fun offloadProve(): String

    /** These, a JSON list of paths, just left the phone's folders. */
    external fun offloadDone(paths: String): String

    /** One row of a listing, just written back into its folder: not a new file. */
    external fun folderHas(file: String): String

    /**
     * What the person does to an album, as JSON (`phone/albums.rs`); answers
     * `{"id":"...","changed":2}`.
     */
    external fun album(asked: String): String

    /**
     * What the person does with what accounts share, as JSON (`phone/sharing.rs`); answers
     * every share and offer, and what was `said`.
     */
    external fun shared(asked: String): String

    /**
     * The photos that look alike: `{"groups":[[row,...],...],"unseen":[row,...]}`, rows as
     * [photos] gives them, `unseen` those whose look [alikeLooked] has not said.
     */
    external fun alike(utcOffset: Long): String

    /** The looks just taken, a JSON object by [Photo.key]. */
    external fun alikeLooked(looks: String): String

    /** Every photo of this group stays, a JSON list of [Photo.key]. */
    external fun alikeKeep(keys: String): String

    /** The small picture kept under [key], or null when it is to be made ([Thumbs]). */
    external fun thumb(key: String): ByteArray?

    external fun keepThumb(key: String, picture: ByteArray): String

    external fun get(path: String, destination: String): String

    /** Let this phone's copy go once other machines prove they hold it: `{"freed","said"}`. */
    external fun release(path: String): String

    /** [release] for many files, the machines asked once: `{"freed"}`, how many went. */
    external fun releaseMany(pathsJson: String): String

    /** Have a file or a folder always on this phone, whatever its limit; [on] false, no longer. */
    external fun always(path: String, on: Boolean): String

    /** The files that came or changed last, the newest first, each with `by` and `at`. */
    external fun recent(): String

    external fun put(path: String, source: String): String

    /** Make a folder, empty until a file is in it: `{"path"}`. */
    external fun newFolder(path: String): String

    /** Where something new called [name] goes in [folder]: a path nothing has, that every machine can hold. */
    external fun freePath(folder: String, name: String): String

    /** The file [path] alone, as [listAt] says it: `{"files": [row]}`, none when there is none. */
    external fun fileAt(path: String): String

    /** Open a file that is on this phone, as it is now: `{"id","size"}`. */
    external fun readOpen(path: String): String

    /** At most [most] bytes from [offset] on of the file opened as [id]. */
    external fun readOpened(id: Long, offset: Long, most: Int): ByteArray

    external fun readClose(id: Long)

    /** A delete another application asks for: refused where it would be for good. */
    external fun trashPutFromOutside(path: String, folder: Boolean): String

    /** A new name for a file, or a new place for a folder, on every machine: {"moved": n}. */
    external fun rename(from: String, to: String): String

    /** Every version of a file, newest first: {"versions": [{modified, size, current, here, mine, id}]}. */
    external fun versions(path: String): String

    /** The version named [id] (its id in [versions]) made the file again, on every machine. */
    external fun bringBack(path: String, id: String): String

    external fun trashList(): String

    external fun trashRecord(home: String): String

    external fun trashRestore(home: String, path: String): String

    external fun trashKeep(home: String, path: String): String

    /** Delete many at once, one segment for all; [pathsJson] is a JSON list: `{"became":[word,...]}`. */
    external fun trashPutMany(pathsJson: String): String

    /** Every file below [folder], as [trashPutMany], and their `paths`. */
    external fun trashPutFolder(folder: String): String

    /** Copy files and folders into a folder, each beside what is there: `{"copied"}`. */
    external fun copyInto(pathsJson: String, folder: String): String

    /** All of these files into [folder], the top of the account when it is empty; or none, and why. */
    external fun moveInto(pathsJson: String, folder: String): String

    /** Delete many files of the trash for good at once; [pathsJson] is a JSON list. */
    external fun trashDeleteMany(pathsJson: String): String

    /** Which files of the chosen folder to copy: `{"wanted":[...]}`. */
    external fun folderWanted(listing: String): String

    /**
     * The name in the account of a folder just chosen, which no other phone's has:
     * `{"called":"Camera","taken":[...],"files":[...]}` answers `{"name":"Camera (2)"}`.
     */
    external fun folderName(asked: String): String
    /**
     * Put copied files of the folder into the account, in one segment, and record
     * them: `[{"file":{...},"source":"..."}]`. Answers `{"imported":n,"refused":...}`,
     * the first file left out or null.
     */
    external fun folderImport(batch: String): String

    external fun sync(metadataOnly: Boolean, limitSeconds: Long, sendSeconds: Long): String

    external fun plan(
        home: String,
        metered: Boolean,
        charging: Boolean,
        batteryLow: Boolean,
        foreground: Boolean,
        contentOnMetered: Boolean,
    ): String
}

/**
 * What the core refused, in the same words the command line would print.
 *
 * Thrown from Rust rather than returned as a code, because a shell that has to
 * remember to check a return value eventually forgets, and the one it forgets
 * is "the passphrase was wrong".
 */
class NativeException(message: String) : Exception(message)

/** One file in the account, whether or not this phone holds it. */
data class Known(
    val path: String,
    val size: Long,
    val modifiedUnix: Long,
    /** Whether the account's store on this phone holds it. */
    val here: Boolean,
    /** Where it is in the folders this phone sends, when only they have it. */
    val onPhone: String? = null,
    /** What keeps it always on this phone: itself, or a folder it is in. */
    val always: String? = null,
    /** The machine that wrote it last, in the list of the recent files alone. */
    val by: String? = null,
    val at: Long = 0,
    /** The name of its small picture ([Thumbs]), when it is a photo or a film. */
    val look: String? = null,
) {
    val name: String get() = path.substringAfterLast('/')

    /** What the other applications tell it by. */
    val mime: String
        get() = android.webkit.MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    /** As the photos have it, to be drawn; null when it is none. */
    fun photo(): Photo? = look?.let {
        val where = if (here) Photo.Where.STORE else if (onPhone != null) Photo.Where.LIBRARY else Photo.Where.ELSEWHERE
        Photo(path, size, modifiedUnix, where, mime.startsWith("video/"), it, onPhone)
    }

    /** Whether it opens without another machine. */
    val within: Boolean get() = here || onPhone != null
}

/** A folder inside the one on screen, with everything below it counted. */
data class KnownFolder(val name: String, val path: String, val files: Long, val size: Long, val notHere: Long, val always: String? = null)

/** What a search found: the first files, and how many there are. */
data class Found(val files: List<Known>, val count: Int)

/** One folder of the account. */
data class Level(val at: String, val folders: List<KnownFolder>, val files: List<Known>) {
    /**
     * What to show once [read], the folder [asked] read again, is there: the person may
     * have opened another one meanwhile, and is not taken back to the one they left.
     */
    fun readAgain(asked: String, read: Level): Level = if (at == asked) read else this
}

/** What the node is and what it holds. */
data class Status(
    val username: String,
    val deviceId: String,
    val here: Long,
    val notHere: Int,
    val bytesOnDisk: Long,
    val vaultBytes: Long,
    val keepBytes: Long?,
    val pledgeBytes: Long,
    val peers: List<String>,
    val copiesElsewhere: Int,
    val onlyHere: Int,
    val liveChunks: Int,
    val copiesWanted: Int,
    /** What no other machine holds yet, and how long sending it takes when a recent pace says so. */
    val leftBytes: Long,
    val leftSeconds: Long?,
    /** About what has fewer copies elsewhere than wanted, that part included. */
    val shortBytes: Long,
    val safe: Boolean,
    /** Not safe for a moment only: a file just added is on its way. */
    val settling: Boolean,
    val failing: Int,
    val vaultRefuses: Boolean,
    val pledgeShort: Boolean,
    val lowDisk: Long?,
    val silentFor: Long?,
    /** The account's machines nobody has heard for over a day, each with for how long. */
    val unseen: List<Pair<String, Long>>,
    /** Those unheard for over a week: no trouble, a machine that rests. */
    val resting: List<String>,
    /** Parts of the account's history still to come to this phone. */
    val unread: Long,
)

/** Parsing, kept next to the calls it belongs to rather than spread about. */
object Answers {
    fun files(json: String): List<Known> {
        val array = JSONObject(json).getJSONArray("files")
        return (0 until array.length()).map { index ->
            val file = array.getJSONObject(index)
            Known(
                path = file.getString("path"),
                size = file.getLong("size"),
                modifiedUnix = file.getLong("modified"),
                here = file.getBoolean("here"),
                onPhone = if (file.isNull("onPhone")) null else file.getString("onPhone"),
                always = if (file.isNull("always")) null else file.getString("always"),
                by = if (file.isNull("by")) null else file.getString("by"),
                at = file.optLong("at"),
                look = if (file.isNull("look")) null else file.getString("look"),
            )
        }
    }

    fun level(json: String): Level {
        val o = JSONObject(json)
        val folders = o.getJSONArray("folders")
        return Level(
            at = o.getString("at"),
            folders = (0 until folders.length()).map { index ->
                val folder = folders.getJSONObject(index)
                KnownFolder(
                    name = folder.getString("name"),
                    path = folder.getString("path"),
                    files = folder.getLong("files"),
                    size = folder.getLong("size"),
                    notHere = folder.getLong("notHere"),
                    always = if (folder.isNull("always")) null else folder.getString("always"),
                )
            },
            files = files(json),
        )
    }

    fun status(json: String): Status {
        val o = JSONObject(json)
        return Status(
            username = o.getString("username"),
            deviceId = o.getString("deviceId"),
            here = o.getLong("files"),
            notHere = o.getInt("notHere"),
            bytesOnDisk = o.getLong("bytesOnDisk"),
            vaultBytes = o.getLong("vaultBytes"),
            keepBytes = if (o.isNull("keepBytes")) null else o.getLong("keepBytes"),
            pledgeBytes = o.getLong("pledgeBytes"),
            peers = strings(o.getJSONArray("peers")),
            copiesElsewhere = o.getInt("copiesElsewhere"),
            onlyHere = o.getInt("onlyHere"),
            liveChunks = o.getInt("liveChunks"),
            copiesWanted = o.getInt("copiesWanted"),
            leftBytes = o.optLong("leftBytes"),
            leftSeconds = if (o.isNull("leftSeconds")) null else o.getLong("leftSeconds"),
            shortBytes = o.optLong("shortBytes"),
            safe = o.getBoolean("safe"),
            settling = o.optBoolean("settling"),
            failing = o.getInt("failing"),
            vaultRefuses = o.getBoolean("vaultRefuses"),
            pledgeShort = o.optBoolean("pledgeShort"),
            lowDisk = if (o.isNull("lowDisk")) null else o.getLong("lowDisk"),
            silentFor = if (o.isNull("silentFor")) null else o.getLong("silentFor"),
            unseen = pairs(o.optJSONArray("unseen") ?: JSONArray()),
            resting = strings(o.optJSONArray("resting") ?: JSONArray()),
            unread = o.optLong("unread"),
        )
    }

    private fun pairs(array: JSONArray): List<Pair<String, Long>> =
        (0 until array.length()).map { array.getJSONArray(it) }.map { it.getString(0) to it.getLong(1) }

    fun strings(array: JSONArray): List<String> =
        (0 until array.length()).map { array.getString(it) }
}

/** Sizes a person reads, not bytes a machine counts. */
fun humanSize(bytes: Long): String {
    if (bytes < 1024) return "$bytes B"
    val units = listOf("KiB", "MiB", "GiB", "TiB")
    var value = bytes.toDouble() / 1024
    var unit = 0
    while (value >= 1024 && unit < units.size - 1) {
        value /= 1024
        unit++
    }
    return if (value >= 100) {
        "${value.toInt()} ${units[unit]}"
    } else {
        String.format("%.1f %s", value, units[unit])
    }
}
