package fr.ngas.itsanas

import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

/**
 * Syncing while the app is on the screen, at the chosen pace, and hosting when
 * the policy says so. Off the screen the passes carry on ([Passes]): Android
 * freezes an app soon after it is left, and a service that prevents it must
 * keep a notification.
 *
 * Every look asks `itsanas-policy` what to do, through [Vault.plan]: the same
 * decision table as the desktop daemon's.
 */
object Front {
    private const val RETRY_MS = 5 * 60 * 1000L
    private const val JUST_MS = 2 * 60 * 1000L
    private const val HOST_LOOK_MS = 60 * 1000L

    /**
     * One round of a long sending: short, since a round the person asks for
     * waits for it, and the next one begins at once.
     */
    const val ROUND_SECONDS = 60L

    /** Whether a round sent files and left some: one that sends nothing waits for its pace. */
    fun cut(answer: String?): Boolean =
        answer != null && JSONObject(answer).let { it.optBoolean("cut") && it.optLong("sent") > 0 }

    /** Whether a screen of this app shows, so that the passes leave the work to it. */
    @Volatile
    var shown = false
        private set

    private var loop: Job? = null
    private val kicks = Channel<Unit>(Channel.CONFLATED)

    /** The account was opened, or the pace changed: look again now. */
    fun wake() {
        kicks.trySend(Unit)
    }

    fun enter(context: Context) {
        val app = context.applicationContext
        shown = true
        loop?.cancel()
        loop = Passes.outliving.launch { run(app) }
    }

    fun leave(context: Context) {
        val app = context.applicationContext
        shown = false
        loop?.cancel()
        loop = null
        Passes.letGo(app)
        // What is under way goes on under a job, before the process is frozen.
        Passes.outliving.launch { runCatching { Background.now(app) } }
    }

    private suspend fun waited(ms: Long): Boolean = withTimeoutOrNull(ms) { kicks.receive() } != null

    /** [work]'s answer, or null when it failed; being stopped is not a failure. */
    private suspend fun <T> quietly(work: suspend () -> T): T? = try {
        work()
    } catch (error: Throwable) {
        if (error is CancellationException) throw error
        null
    }

    private suspend fun run(context: Context) {
        // Left and come back to: not one more round each time.
        var fresh = Vault.triedWithin(context, JUST_MS)
        while (currentCoroutineContext().isActive) {
            val plan = if (Account.open) quietly { Vault.plan(context, foreground = false) } else null
            if (plan == null || !plan.connects) {
                waited(if (Account.open) RETRY_MS else HOST_LOOK_MS)
                continue
            }
            // A sending the person asked for carries the rounds: none beside it.
            if (Passes.busy()) {
                waited(HOST_LOOK_MS)
                continue
            }
            // The daemon's own loop, when the policy says this phone hosts: it
            // does this account's rounds too, so none is run beside it.
            val hosting = quietly { Vault.hostTick(context).first } ?: false
            val rounds = !hosting && !fresh
            val answer = Passes.exclusive {
                // Only when content may move, so a metered link pays for no photos.
                // A folder that fails stops nothing: the round still runs.
                if (plan.movesContent) quietly { PhoneFolder.sync(context) }
                if (rounds) {
                    Whereabouts.takeOwed() // this round carries what hostTick read
                    quietly { Account.syncNow(metadataOnly = !plan.movesContent, sendSeconds = ROUND_SECONDS) }
                        ?.also { Vault.noteRound(context, Vault.reached(it)) }
                } else {
                    null
                }
            }
            // A backlog is sent without a pause, not one round at each pace.
            if (rounds && plan.movesContent && cut(answer)) {
                quietly { Notices.alert(context) }
                continue
            }
            fresh = false
            quietly { Notices.alert(context) }
            pace(context, if (hosting) HOST_LOOK_MS else plan.everySeconds?.times(1000) ?: RETRY_MS)
        }
    }

    /** Wait out a round's pace, and end early once the policy says this phone hosts. */
    private suspend fun pace(context: Context, ms: Long) {
        var left = ms
        while (left > 0) {
            if (waited(minOf(left, HOST_LOOK_MS))) return
            left -= HOST_LOOK_MS
            if (left <= 0 || !Account.open) return
            if (quietly { Vault.hostTick(context).first } == true) return
            // Asked where it is: the answer just read leaves now, not at the
            // end of the pace.
            if (Whereabouts.takeOwed()) quietly { Account.syncNow(metadataOnly = true) }
        }
    }
}
