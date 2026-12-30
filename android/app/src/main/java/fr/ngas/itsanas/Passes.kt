package fr.ngas.itsanas

import android.content.Context
import android.os.SystemClock
import android.provider.Settings
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicInteger

/**
 * One stretch of background work, under a job of the system: what it does is
 * here, when it runs is [Background]'s. Nothing of it needs a notification.
 *
 * The system ends a job at ten minutes and freezes the process soon after, its
 * connections closed. So a pass begins nothing after [WORK_MS], hosts for
 * [WINDOW_MS] at most, and what it leaves is taken up by the next.
 */
object Passes {
    /** Why a pass runs, which says what it may do. */
    enum class Kind {
        /** Every quarter of an hour or so, when the system lets it. */
        PERIODIC,

        /** The screen was left, the phone started, or no pass ran for long. */
        NOW,

        /** A file appeared in a folder the phone sends. */
        PHOTO,

        /** The pass before was cut short, or hosts on the charger. */
        NEXT,
    }

    /** No machine, and no batch of files, is begun past this. */
    private const val WORK_MS = 4 * 60 * 1000L
    internal const val WINDOW_MS = 9 * 60 * 1000L

    /** What a round has at least: no machine is begun after it. */
    private const val ONE_MACHINE_MS = 60 * 1000L

    /** On battery a phone answers the others for this long, every two hours. */
    internal const val BATTERY_WINDOW_MS = 3 * 60 * 1000L

    /** The passes that follow one another off the charger; then the periodic one goes on. */
    internal const val STREAK = 6

    /** How long the loop lives on between two passes that follow one another. */
    private const val LEASE_MS = 30_000L
    private const val LOOK_MS = 60_000L
    private const val DAY_MS = 24 * 60 * 60 * 1000L
    private const val KEPT = 200

    /** One pass at a time, the screen's rounds, and a sending the person asked for. */
    private val turn = Mutex()

    /** Who holds [turn] for the sending the person asked for ([BackupJob]). */
    internal val ASKED = Any()

    /** Run [work] alone among the passes, the screen's rounds and the sending asked for. */
    suspend fun <T> exclusive(owner: Any? = null, work: suspend () -> T): T = turn.withLock(owner) { work() }

    /** Whether one of them runs now. */
    fun busy(): Boolean = turn.isLocked

    /** A copy, a restore or a round the person began, which a job must outlast. */
    private val begun = AtomicInteger()

    /** Work the screen starts and that goes on once it is left. */
    val outliving = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Counted up at each hosting pass: the loop of a pass that is over stops only if none followed. */
    private val hostings = AtomicInteger()

    /** Count [work] as begun by the person: a pass waits for it, so a job covers it. */
    suspend fun <T> outlast(work: suspend () -> T): T {
        begun.incrementAndGet()
        return try {
            work()
        } finally {
            begun.decrementAndGet()
        }
    }

    private fun prefs(context: Context) = context.getSharedPreferences("passes", Context.MODE_PRIVATE)

    /**
     * Run one, and keep what became of it: `ran`, `busy`, `closed`, `locked`,
     * `offline`, `waits` (the policy says not now) or `failed`.
     */
    suspend fun run(context: Context, kind: Kind, windowMs: Long = WINDOW_MS): String {
        val started = SystemClock.elapsedRealtime()
        val outcome = try {
            pass(context, kind, started, windowMs)
        } catch (stopped: CancellationException) {
            throw stopped
        } catch (error: Throwable) {
            android.util.Log.w("itsanas", "background pass: ${error.message}")
            "failed"
        }
        // One that worked is counted once its work is done, not its hosting.
        if (outcome != "ran") note(context, outcome)
        return outcome
    }

    private suspend fun pass(context: Context, kind: Kind, started: Long, windowMs: Long): String {
        // The screen does its own rounds, and its own hosting.
        if (Front.shown) return "busy"
        // A sending the person asked for carries the rounds until it ends.
        if (turn.holdsLock(ASKED)) return "busy"
        if (kind == Kind.NOW) {
            // What the person began goes on under this job, not in a process
            // the system is about to freeze.
            while (begun.get() > 0 && SystemClock.elapsedRealtime() - started < windowMs) delay(250)
        }
        if (kind == Kind.PERIODIC && turn.isLocked) return "busy"
        val opened = opened(context)
        if (opened != null) return opened
        gap(context)
        val plan = Vault.plan(context, foreground = false)
        if (!Vault.connected(context)) return "offline"
        if (!plan.connects) return "waits"
        // A job the person started may take the turn a moment after the check
        // above: a pass that waited behind it would spend its window waiting.
        if (kind != Kind.NOW && !turn.tryLock()) return "busy"
        val cut = try {
            if (kind == Kind.NOW) turn.withLock { work(context, kind, plan, started) } else work(context, kind, plan, started)
        } finally {
            if (kind != Kind.NOW) turn.unlock()
        }
        note(context, "ran")
        if (kind != Kind.PHOTO && plan.movesContent) {
            withContext(Dispatchers.IO) {
                runCatching { Offload.byItself(context) { SystemClock.elapsedRealtime() - started > WORK_MS } }
                    .onFailure { if (it is CancellationException) throw it }
            }
        }
        Notices.alert(context)
        Updater.tell(context)
        val metered = Vault.metered(context)
        val window = if (kind == Kind.PHOTO) 0L else window(
            charging = Vault.charging(context),
            metered = metered,
            sinceLastMs = since(context, "window"),
            everyMs = plan.hostEverySeconds * 1000,
            longestMs = windowMs - (SystemClock.elapsedRealtime() - started),
        )
        val hosted = window > 0 && host(context, window)
        // The screen took over, or the person closed it: nothing follows.
        if (Front.shown || Vault.closedByPerson(context)) return "ran"
        val streak = prefs(context).getInt("streak", 0)
        val charging = Vault.charging(context)
        if (follows(cut && plan.movesContent, hosted, charging, Vault.metered(context), streak)) {
            prefs(context).edit().putInt("streak", streak + 1).apply()
            Background.follow(context, kind)
        } else {
            prefs(context).edit().putInt("streak", 0).apply()
        }
        return "ran"
    }

    /** Null once the account is open; else why this pass can do nothing. */
    internal suspend fun opened(context: Context): String? {
        if (!Native.exists(Vault.home(context).absolutePath) || Vault.closedByPerson(context)) return "closed"
        if (Account.open) return null
        if (Vault.unreadable(context)) return "locked"
        val passphrase = runCatching { Vault.rememberedPassphrase(context) }.getOrNull()
        if (passphrase == null) {
            Notices.locked(context)
            return "locked"
        }
        return try {
            if (Account.reopen(context, passphrase)) null else "closed"
        } catch (error: NativeException) {
            // Changed on another machine, or a store still held: the second passes.
            if (Account.refusedPassphrase(error)) {
                Vault.noteUnreadable(context, true)
                Notices.locked(context)
                "locked"
            } else {
                "failed"
            }
        }
    }

    /** The folders, then a round when one is due; whether time ran out on either. */
    private suspend fun work(context: Context, kind: Kind, plan: Plan, started: Long): Boolean {
        fun late() = SystemClock.elapsedRealtime() - started > WORK_MS
        // What the trash has held long enough leaves here, with the app closed too.
        withContext(Dispatchers.IO) {
            runCatching { Native.trashList() }
            Account.clearOpened(context, Account.OPENED_KEPT_MS)
        }
        var cut = false
        if (kind == Kind.PHOTO) stamp(context, "photo")
        val due = Vault.roundDue(context, plan.everySeconds)
        // What another application saved while the account was closed or full.
        var took = Saving.carryNow(context)
        if (plan.movesContent && (kind != Kind.PERIODIC || due || PhoneFolder.owes(context))) {
            took += PhoneFolder.taken(context, ::late)
            // Late with nothing left is not cut short.
            cut = late() && PhoneFolder.owes(context)
        }
        val places = kind != Kind.PHOTO
        if (places) withContext(Dispatchers.IO) { Whereabouts.tell(context) }
        // A file just taken in leaves now: at the policy's pace it would wait
        // for hours on this phone alone.
        if (due || took > 0 || cut || kind == Kind.NEXT && prefs(context).getInt("streak", 0) > 0) {
            Whereabouts.takeOwed() // this round carries it
            // What the folders took of the time is not the round's; one machine at least.
            val left = (WORK_MS - (SystemClock.elapsedRealtime() - started)).coerceAtLeast(ONE_MACHINE_MS)
            cut = round(context, !plan.movesContent, left) || cut
        } else if (places && Native.placeListens() && Vault.askDue(context)) {
            Whereabouts.takeOwed()
            round(context, metadataOnly = true)
        }
        // An ask met in that round is answered now, and the answer leaves now.
        if (places) {
            withContext(Dispatchers.IO) { Whereabouts.tell(context) }
            if (Whereabouts.takeOwed()) round(context, metadataOnly = true)
        }
        return cut
    }

    /** One round, its end noted; whether its time ran out. */
    private suspend fun round(context: Context, metadataOnly: Boolean, limitMs: Long = ONE_MACHINE_MS): Boolean {
        val began = SystemClock.elapsedRealtime()
        val report = runCatching { Account.syncNow(metadataOnly, limitMs / 1000) }
            .onFailure { if (it is CancellationException) throw it }
            .getOrNull()
        Vault.noteRound(context, reached = report != null && Vault.reached(report))
        // A session that met its own bound says no more than how long it took.
        return (report != null && JSONObject(report).optBoolean("cut")) || SystemClock.elapsedRealtime() - began >= WORK_MS
    }

    /** Answer the account's other machines, and other members', for [ms]; whether the policy had it host. */
    private suspend fun host(context: Context, ms: Long): Boolean {
        val mine = hostings.incrementAndGet()
        if (!Vault.hostTick(context).first) return false
        stamp(context, "window")
        val until = SystemClock.elapsedRealtime() + ms
        var look = SystemClock.elapsedRealtime() + LOOK_MS
        try {
            while (SystemClock.elapsedRealtime() < until) {
                delay(1_000)
                // The screen takes the loop over as it is.
                if (Front.shown) return false
                if (Vault.closedByPerson(context) || !Account.open) return false
                // Unplugged, off the Wi-Fi: the policy is asked again each minute.
                if (SystemClock.elapsedRealtime() >= look) {
                    if (!Vault.hostTick(context).first) return false
                    look = SystemClock.elapsedRealtime() + LOOK_MS
                }
            }
            return true
        } finally {
            // Stopped by the system too, which is why this is not in the pass.
            letGo(context, mine)
        }
    }

    /**
     * Hosting by the pass [mine], or by the screen, is over: the loop stops,
     * unless the next one takes it up. On the charger one follows at once.
     */
    fun letGo(context: Context, mine: Int = hostings.get()) {
        outliving.launch {
            if (Vault.charging(context)) delay(LEASE_MS)
            if (hostings.get() == mine && !Front.shown) runCatching { Native.hostStop() }
        }
    }

    /**
     * How long this pass hosts: all it has left on the charger; on battery a
     * short while every [everyMs], the pace the policy gives hosting there. Not
     * longer, since a phone's maker ends an app that keeps it awake.
     */
    internal fun window(charging: Boolean, metered: Boolean, sinceLastMs: Long?, everyMs: Long, longestMs: Long): Long = when {
        longestMs < 1_000 -> 0
        charging && !metered -> longestMs
        sinceLastMs == null || sinceLastMs < 0 || sinceLastMs >= everyMs -> minOf(BATTERY_WINDOW_MS, longestMs)
        else -> 0
    }

    /**
     * Whether another pass follows at once: on the charger, for what was cut
     * short or to go on hosting; on battery, for what was cut short alone and
     * [STREAK] times at most, so that a file never read or a machine never
     * reached does not keep the phone awake.
     */
    internal fun follows(cut: Boolean, hosted: Boolean, charging: Boolean, metered: Boolean, streak: Int): Boolean =
        if (charging && !metered) cut || hosted else cut && streak < STREAK

    // ------------------------------------------------------------- what is kept

    private fun stamp(context: Context, name: String) {
        prefs(context).edit().putLong(name, System.currentTimeMillis()).apply()
    }

    private fun since(context: Context, name: String): Long? =
        prefs(context).getLong(name, 0L).takeIf { it > 0 }?.let { System.currentTimeMillis() - it }

    private fun boot(context: Context): Int =
        Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)

    @Synchronized
    private fun note(context: Context, outcome: String) {
        val now = System.currentTimeMillis()
        val edit = prefs(context).edit().putString("outcome", outcome).putLong("at", now)
        if (outcome == "ran") {
            val kept = JSONArray()
            (ran(context) + now).filter { now - it in 0 until DAY_MS }.takeLast(KEPT).forEach(kept::put)
            edit.putString("ran", kept.toString())
                .putLong("ranAt", now)
                .putLong("ranClock", SystemClock.elapsedRealtime())
                .putInt("ranBoot", boot(context))
                .putBoolean("gapSaid", false)
        }
        edit.apply()
    }

    private fun ran(context: Context): List<Long> =
        runCatching { JSONArray(prefs(context).getString("ran", "[]")) }.getOrDefault(JSONArray())
            .let { rows -> (0 until rows.length()).map(rows::getLong) }

    /** Since when a pass really ran, in milliseconds: what the dead-man alarm looks at. */
    fun sinceRan(context: Context): Long? = since(context, "ranAt")

    /** Since when a change of the library was last taken up. */
    fun sincePhoto(context: Context): Long? = since(context, "photo")

    /**
     * For how long this phone was on and no pass ran. By the clock that runs
     * since the phone started: switched off for a week, a phone was held back by
     * nobody. Null before the first pass.
     */
    internal fun silence(nowClock: Long, nowBoot: Int, ranClock: Long?, ranBoot: Int): Long? = when {
        ranClock == null -> null
        nowBoot == ranBoot -> (nowClock - ranClock).coerceAtLeast(0)
        else -> nowClock
    }

    private fun silence(context: Context): Long? {
        val kept = prefs(context)
        return silence(
            SystemClock.elapsedRealtime(),
            boot(context),
            kept.getLong("ranClock", -1L).takeIf { it >= 0 },
            kept.getInt("ranBoot", 0),
        )
    }

    /** Say once that the phone let nothing run for longer than the others wait to say so themselves. */
    suspend fun gap(context: Context) {
        if (Vault.closedByPerson(context) || prefs(context).getBoolean("gapSaid", false)) return
        val silent = silence(context) ?: return
        val most = runCatching { Vault.plan(context, foreground = false).silentAfterSeconds * 1000 }.getOrNull() ?: return
        if (silent >= most && Notices.gap(context, silent / 3_600_000)) {
            prefs(context).edit().putBoolean("gapSaid", true).apply()
        }
    }

    /** What the page says of it: how many ran in a day, the last, what became of the latest try. */
    fun json(context: Context): JSONObject {
        val now = System.currentTimeMillis()
        val kept = prefs(context)
        return JSONObject()
            .put("day", ran(context).count { now - it in 0 until DAY_MS })
            .put("last", kept.getLong("ranAt", 0L) / 1000)
            .put("outcome", kept.getString("outcome", "") ?: "")
            .put("reached", Vault.lastReached(context) / 1000)
    }

    /** The account left this phone: another one starts with no past. */
    fun forget(context: Context) {
        prefs(context).edit().clear().apply()
    }
}
