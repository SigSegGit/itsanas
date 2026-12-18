package fr.ngas.itsanas

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.annotation.VisibleForTesting
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Everything left, sent because the person tapped "Send now" beside what is
 * left: on Android 14 and later a transfer job they started ([BackupJob]),
 * which outlives a pass's ten minutes and shows a notification only while it
 * runs; before, one more pass under WorkManager.
 */
object SendNow {
    /** Above the job numbers WorkManager takes ([ItsanasApp]), so neither replaces the other. */
    const val ID = 1_900_000_000

    /** Held by a test, the job waits here with the turn taken, as long as a large backlog would. */
    @VisibleForTesting
    internal val gate = Mutex()

    /** The button. Must be called while the app is on the screen, which the job asks. */
    suspend fun start(context: Context) {
        val app = context.applicationContext
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE || !schedule(app)) Background.now(app)
    }

    /** Whether the system took the job. */
    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private suspend fun schedule(context: Context): Boolean {
        // On a link the policy keeps photos off, the job waits for one it does not.
        val plan = runCatching { Vault.plan(context, foreground = false) }.getOrNull()
        val left = runCatching { Account.status().leftBytes }.getOrDefault(JobInfo.NETWORK_BYTES_UNKNOWN.toLong())
        val job = JobInfo.Builder(ID, ComponentName(context, BackupJob::class.java))
            .setUserInitiated(true)
            .setRequiredNetworkType(if (plan?.movesContent != false) JobInfo.NETWORK_TYPE_ANY else JobInfo.NETWORK_TYPE_UNMETERED)
            .setEstimatedNetworkBytes(0, left)
            .build()
        val scheduler = context.getSystemService(JobScheduler::class.java) ?: return false
        return runCatching { scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS }.getOrDefault(false)
    }

    /** The account left this phone, or was closed: nothing more is sent. */
    fun cancel(context: Context) {
        context.getSystemService(JobScheduler::class.java)?.cancel(ID)
    }
}

/**
 * The transfer itself: the phone's folders, then a round, again while files
 * leave, under the one turn the passes and the screen take. It sends and
 * nothing else: answering the other machines is not what the person asked for.
 */
@RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
class BackupJob : JobService() {
    @Volatile
    private var work: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val app = applicationContext
        show(params, null)
        work = Passes.outliving.launch {
            try {
                carry(app, params)
            } catch (stopped: CancellationException) {
                // onStopJob said what follows.
                throw stopped
            } catch (error: Throwable) {
                android.util.Log.w("itsanas", "send now: ${error.message}")
            }
            jobFinished(params, false)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        // What the folders had not walked is taken up by the next pass.
        PhoneFolder.owe(applicationContext)
        // Stopped by the person, it stays stopped; by the system, it comes back.
        return params.stopReason != JobParameters.STOP_REASON_USER
    }

    private suspend fun carry(context: Context, params: JobParameters) {
        if (Passes.opened(context) != null) return
        Passes.exclusive(Passes.ASKED) {
            SendNow.gate.withLock {}
            val first = runCatching { Account.status().leftBytes }.getOrDefault(0L)
            while (turn(context, params, first)) Unit
        }
    }

    /** One turn: the folders, a round, what is left said; whether another follows. */
    private suspend fun turn(context: Context, params: JobParameters, first: Long): Boolean {
        val plan = Vault.plan(context, foreground = false)
        if (!Vault.connected(context) || !plan.connects) return false
        val took = if (plan.movesContent) quietly { PhoneFolder.sync(context) } ?: 0 else 0
        Whereabouts.takeOwed() // this round carries it
        val answer = quietly { Account.syncNow(metadataOnly = !plan.movesContent, sendSeconds = Front.ROUND_SECONDS) }
        answer?.let { Vault.noteRound(context, Vault.reached(it)) }
        quietly { Account.status() }?.let { left ->
            updateTransferredNetworkBytes(params, 0, (first - left.leftBytes).coerceAtLeast(0))
            show(params, leftLine(context, left.leftBytes, left.leftSeconds))
        }
        // A round that sent nothing ends it: a machine never reached keeps no phone awake.
        return Front.cut(answer) || took > 0 && PhoneFolder.owes(context)
    }

    /** The notification Android asks of the job, at once; it leaves with the job. */
    private fun show(params: JobParameters, left: String?) {
        setNotification(params, Notices.TRANSFER_ID, Notices.transfer(this, left), JOB_END_NOTIFICATION_POLICY_REMOVE)
    }

    private suspend fun <T> quietly(work: suspend () -> T): T? = try {
        work()
    } catch (error: Throwable) {
        if (error is CancellationException) throw error
        null
    }
}
