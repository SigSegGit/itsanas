package fr.ngas.itsanas

import android.app.NotificationManager
import android.app.job.JobScheduler
import android.os.Build
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.espresso.intent.Intents
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.work.ListenableWorker
import androidx.work.WorkManager
import androidx.work.testing.TestListenableWorkerBuilder
import androidx.work.workDataOf
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * "Send now" beside what is left: a transfer job the person started, which
 * shows a notification only while it runs, takes the one turn the passes take,
 * and stays stopped when the person stops it. Android 14 and later.
 */
@RunWith(AndroidJUnit4::class)
class SendNowJobTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() {
        assumeTrue("a transfer job the person starts needs Android 14", Build.VERSION.SDK_INT >= 34)
        // Denied, the job still runs but its notification may never reach the shade.
        // Granted for the rest of the run: this class sorts after PermissionsTest,
        // which needs every permission still refused (taking one back ends the process).
        E2e.shell("pm grant ${E2e.context.packageName} android.permission.POST_NOTIFICATIONS")
        E2e.begin(compose)
    }

    @After fun after() {
        if (SendNow.gate.isLocked) SendNow.gate.unlock()
        if (Build.VERSION.SDK_INT >= 34) {
            SendNow.cancel(E2e.context)
            E2e.end()
        }
    }

    private val scheduler get() = E2e.context.getSystemService(JobScheduler::class.java)

    private fun job() = scheduler.getPendingJob(SendNow.ID)

    private fun transferShown() = E2e.context.getSystemService(NotificationManager::class.java)
        .activeNotifications.any { it.id == Notices.TRANSFER_ID }

    /** A file left to send, the job held at its gate with the turn taken, as a large backlog holds it. */
    private fun sendNowHeld() {
        Flows.createAccount(compose, Flows.freshName())
        Flows.addFile(compose)
        Intents.release()
        Flows.waitTag(compose, "send-now", "nothing offers to send what is left now", 60)
        runBlocking { SendNow.gate.lock() }
        Flows.click(compose, "send-now")
        E2e.waitFor("the tap scheduled no job", 30) { job() != null }
        E2e.waitFor("the job runs without the notification Android asks of it", 60) { transferShown() }
    }

    @Test
    fun red_team_send_now_runs_a_user_initiated_job_whose_notification_ends_with_it() {
        sendNowHeld()
        assertTrue("the job is an ordinary one, cut at ten minutes", job()!!.isUserInitiated)
        SendNow.gate.unlock()
        E2e.waitFor("the job never ended", 120) { job() == null }
        E2e.waitFor("the notification outlived the sending", 30) { !transferShown() }
    }

    @Test
    fun red_team_a_backup_job_the_person_stops_leaves_the_rest_owed_and_is_not_rescheduled() {
        sendNowHeld()
        // Stop reason 13: STOP_REASON_USER, as the system's Task Manager says it.
        E2e.shell("cmd jobscheduler stop -s 13 ${E2e.context.packageName} ${SendNow.ID}")
        E2e.waitFor("the notification stayed once the person stopped the sending", 30) { !transferShown() }
        assertTrue("what the stopped job had not walked is not owed to the next pass", PhoneFolder.owes(E2e.context))
        E2e.pause(2_000)
        assertNull("a sending the person stopped came back by itself", job())
        val periodic = WorkManager.getInstance(E2e.context).getWorkInfosForUniqueWork("itsanas-background").get()
            .filterNot { it.state.isFinished }
        assertEquals("nothing takes up what is left once the person stopped the sending", 1, periodic.size)
        assertTrue("stopping the sending closed the account", Account.open)
    }

    @Test
    fun red_team_a_backup_job_and_a_pass_never_run_a_round_at_once() {
        sendNowHeld()
        E2e.shell("input keyevent KEYCODE_HOME")
        E2e.waitFor("the app does not know it was left", 30) { !Front.shown }
        // A pass the screen's leaving asks for, run here as WorkManager runs it.
        val outcome = runBlocking {
            withTimeoutOrNull(60_000) {
                TestListenableWorkerBuilder<SyncWorker>(E2e.context)
                    .setInputData(workDataOf(SyncWorker.KIND_KEY to Passes.Kind.NOW.name, SyncWorker.WINDOW_KEY to 1_000L))
                    .build()
                    .doWork()
            }
        }
        assertEquals("the pass waited behind the sending instead of leaving it the rounds", ListenableWorker.Result.success(), outcome)
        assertEquals("a pass ran a round beside the sending", "busy", Passes.json(E2e.context).getString("outcome"))
        assertFalse("the sending ended before the pass was asked", job() == null)
    }
}
