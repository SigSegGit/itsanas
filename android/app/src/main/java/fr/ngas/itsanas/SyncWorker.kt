package fr.ngas.itsanas

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/**
 * The background once the app is closed. The system gives it about ten minutes,
 * every fifteen or so: the policy decides what runs in them, the same one as
 * while the app is open, and at its pace: a round once a day on mobile data is
 * once a day, not each time the system wakes this. Hosting is looked at every
 * time. Nothing here reopens what the person closed.
 *
 * A phone that answers when another machine asks where it is
 * (`Native.placeListens`) hears the account at every pass, in a round of
 * metadata, whatever its pace: an ask waits for no daily round. An answer
 * read then leaves in one more round of metadata at once.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result {
        val context = applicationContext
        if (SyncService.running) return Result.success()
        if (!Native.exists(Vault.home(context).absolutePath)) return Result.success()
        if (!Account.open) {
            if (Vault.closedByPerson(context)) return Result.success()
            val passphrase = Vault.rememberedPassphrase(context)
            if (passphrase == null) {
                SyncService.sayLocked(context)
                return Result.success()
            }
            try {
                Account.reopen(context, passphrase)
            } catch (error: Exception) {
                return Result.retry()
            }
        }
        // What the trash has held long enough leaves here, with the app closed too.
        runCatching { Native.trashList() }
        val plan = Vault.plan(context, foreground = false)
        if (!plan.connects) return Result.success()
        val hosting = Vault.hostTick(context).first
        val due = Vault.roundDue(context, plan.everySeconds)
        if (plan.movesContent && (hosting || due)) runCatching { PhoneFolder.sync(context) }
        if (hosting) {
            delay(inputData.getLong(WINDOW_KEY, WINDOW_MS))
            if (!SyncService.running) runCatching { Native.hostStop() }
        } else if (due) {
            Whereabouts.takeOwed() // this round carries what hostTick read
            // Stamped only when it ran: a round that failed is still due.
            runCatching { Account.syncNow(metadataOnly = !plan.movesContent) }
                .onSuccess { Vault.noteRound(context) }
        } else if (Native.placeListens()) {
            Whereabouts.takeOwed()
            runCatching { Account.syncNow(metadataOnly = true) }
        }
        // An ask met in that round is answered now, and the answer leaves now.
        withContext(Dispatchers.IO) { Whereabouts.tell(context) }
        if (Whereabouts.takeOwed()) runCatching { Account.syncNow(metadataOnly = true) }
        return Result.success()
    }

    companion object {
        private const val NAME = "itsanas-background"
        private const val WINDOW_MS = 9 * 60 * 1000L

        /** A shorter hosting window, for a test that runs the worker itself. */
        const val WINDOW_KEY = "window_ms"

        fun schedule(context: Context) {
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(
                NAME,
                ExistingPeriodicWorkPolicy.KEEP,
                PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES).build(),
            )
        }
    }
}
