package fr.ngas.itsanas

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.MediaStore
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.util.concurrent.TimeUnit

/**
 * What wakes this phone with the app closed, without a notification: a job
 * every quarter of an hour, a job when the phone's library changes, and an
 * alarm every two hours for when the jobs were held back. What a pass then does
 * is [Passes]'s.
 */
object Background {
    private const val PERIODIC = "itsanas-background"
    private const val NOW = "itsanas-now"
    private const val NEXT = "itsanas-next"
    private const val PHOTO = "itsanas-photo"
    private const val LIBRARY = "itsanas-library"

    private const val ALARM_MS = 2 * 60 * 60 * 1000L

    /** No pass for this long, and the alarm asks for one. */
    private const val LATE_MS = 45 * 60 * 1000L

    /** A file just written is left alone this long, and a burst of photos makes one pass. */
    private const val SETTLE_MS = 15_000L
    private const val BETWEEN_CHARGING_MS = 5 * 60 * 1000L
    private const val BETWEEN_MS = 15 * 60 * 1000L

    /** The person opened the account: the background may work again. */
    fun opened(context: Context) {
        Vault.noteClosedByPerson(context, false)
        Vault.noteUnreadable(context, false)
        Account.release()
        Front.wake()
        arm(context)
        Outside.rootsChanged(context)
        Saving.resume(context)
    }

    private fun works(context: Context) =
        Native.exists(Vault.home(context).absolutePath) && !Vault.closedByPerson(context)

    /** Set everything that wakes this phone. Never opens what the person closed. */
    fun arm(context: Context) {
        if (!works(context)) return
        WorkManager.getInstance(context).enqueueUniquePeriodicWork(
            PERIODIC,
            ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES).build(),
        )
        if (PhoneFolder.folders(context).isNotEmpty()) watch(context, ExistingWorkPolicy.KEEP)
        alarm(context)
    }

    /** Nothing wakes this phone any more: the account was closed, or is gone. */
    fun disarm(context: Context) {
        val jobs = WorkManager.getInstance(context)
        listOf(PERIODIC, NOW, NEXT, PHOTO, LIBRARY).forEach(jobs::cancelUniqueWork)
        SendNow.cancel(context)
        context.getSystemService(AlarmManager::class.java)?.cancel(wake(context))
        Outside.rootsChanged(context)
    }

    /** A pass now, under a job of its own, which the system runs first while its quota lasts. */
    fun now(context: Context) {
        if (works(context)) {
            one(context, NOW, Passes.Kind.NOW, ExistingWorkPolicy.KEEP, connected = false, expedited = true)
        }
    }

    /** One more pass once the one of [kind] ends. */
    fun follow(context: Context, kind: Passes.Kind) {
        val policy = if (kind == Passes.Kind.NEXT) ExistingWorkPolicy.APPEND_OR_REPLACE else ExistingWorkPolicy.KEEP
        one(context, NEXT, Passes.Kind.NEXT, policy, connected = true)
    }

    private fun one(
        context: Context,
        name: String,
        kind: Passes.Kind,
        policy: ExistingWorkPolicy,
        connected: Boolean,
        delayMs: Long = 0,
        expedited: Boolean = false,
    ) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setInputData(workDataOf(SyncWorker.KIND_KEY to kind.name))
            .setInitialDelay(delayMs, TimeUnit.MILLISECONDS)
        if (connected) {
            request.setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
        }
        // Not before Android 12, where WorkManager would want a notification for
        // it; never delayed, which it refuses; past the quota, an ordinary pass.
        if (expedited && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            request.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
        }
        WorkManager.getInstance(context).enqueueUniqueWork(name, policy, request.build())
    }

    /**
     * Wake when the phone's library changes. Only a hint: which file it was is
     * not asked, the chosen folders are walked. Every address of the library
     * rather than one, since each kind of media changes under its own.
     */
    private fun watch(context: Context, policy: ExistingWorkPolicy) {
        val changed = Constraints.Builder()
            .addContentUriTrigger(Uri.parse("content://${MediaStore.AUTHORITY}/"), true)
            .setTriggerContentUpdateDelay(SETTLE_MS, TimeUnit.MILLISECONDS)
            .setTriggerContentMaxDelay(4 * SETTLE_MS, TimeUnit.MILLISECONDS)
            .build()
        WorkManager.getInstance(context).enqueueUniqueWork(
            LIBRARY,
            policy,
            OneTimeWorkRequestBuilder<LibraryWorker>().setConstraints(changed).build(),
        )
    }

    /**
     * The library changed: the folders are owed a walk, a pass is asked for,
     * and the next change is waited for. The walk comes after, so a change
     * between two watches is in it.
     */
    fun libraryChanged(context: Context) {
        if (!works(context) || PhoneFolder.folders(context).isEmpty()) return
        PhoneFolder.owe(context)
        val between = if (Vault.charging(context)) BETWEEN_CHARGING_MS else BETWEEN_MS
        val delay = (between - (Passes.sincePhoto(context) ?: between)).coerceIn(0, between)
        val expedited = delay == 0L
        one(context, PHOTO, Passes.Kind.PHOTO, ExistingWorkPolicy.KEEP, connected = true, delayMs = delay, expedited = expedited)
        watch(context, ExistingWorkPolicy.APPEND_OR_REPLACE)
    }

    private fun wake(context: Context): PendingIntent = PendingIntent.getBroadcast(
        context,
        0,
        Intent(context, Wake::class.java),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** Inexact, so that no permission is needed; let through while the phone sleeps. */
    private fun alarm(context: Context) {
        context.getSystemService(AlarmManager::class.java)?.setAndAllowWhileIdle(
            AlarmManager.ELAPSED_REALTIME_WAKEUP,
            SystemClock.elapsedRealtime() + ALARM_MS,
            wake(context),
        )
    }

    /** Whether the alarm asks for a pass: none ran for [sinceMs], or ever. */
    internal fun late(sinceMs: Long?): Boolean = sinceMs == null || sinceMs < 0 || sinceMs > LATE_MS
}

/** The alarm, the phone's start (which empties it), and an update of the app. */
class Wake : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val pending = goAsync()
        Passes.outliving.launch {
            try {
                Background.arm(app)
                if (intent.action != null || Background.late(Passes.sinceRan(app))) {
                    // Said here too: the jobs may be what the phone holds back.
                    Passes.gap(app)
                    Background.now(app)
                }
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                android.util.Log.w("itsanas", "wake: ${error.message}")
            } finally {
                pending.finish()
            }
        }
    }
}
