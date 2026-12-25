package fr.ngas.itsanas

import android.app.NotificationManager
import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.os.Build
import android.provider.DocumentsContract
import android.provider.MediaStore
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.work.ListenableWorker
import androidx.work.WorkManager
import androidx.work.testing.TestListenableWorkerBuilder
import androidx.work.workDataOf
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * The background once the app is left: a pass run as WorkManager runs it, with
 * no screen and no open account. It reopens what the system closed, never what
 * the person closed, and shows no notification.
 */
@RunWith(AndroidJUnit4::class)
class WorkerTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Before fun before() = E2e.begin(compose)

    @After fun after() {
        Vault.noteClosedByPerson(E2e.context, false)
        E2e.end()
    }

    /** Home: the person goes elsewhere, the process stays. */
    private fun leave() {
        E2e.shell("input keyevent KEYCODE_HOME")
        E2e.waitFor("the app does not know it was left, so every pass stands aside", 30) { !Front.shown }
    }

    private fun runTheWorker(): ListenableWorker.Result = runBlocking {
        TestListenableWorkerBuilder<SyncWorker>(E2e.context)
            .setInputData(workDataOf(SyncWorker.WINDOW_KEY to WINDOW_MS))
            .build()
            .doWork()
    }

    private fun outcome() = Passes.json(E2e.context).getString("outcome")

    private fun jobs(name: String) = WorkManager.getInstance(E2e.context).getWorkInfosForUniqueWork(name).get()
        .filterNot { it.state.isFinished }

    /** A service in front, or one notification of ours while nothing is wrong. */
    private fun shows(): Boolean {
        val manager = E2e.context.getSystemService(NotificationManager::class.java)
        return manager.activeNotifications.isNotEmpty() ||
            E2e.shell("dumpsys activity services ${E2e.context.packageName}").contains("isForeground=true")
    }

    @Test
    fun an_account_the_system_closed_is_reopened_by_the_background_worker() {
        Flows.createAccount(compose, Flows.freshName())
        assertNotNull(
            "no passphrase kept for the background, so a killed app never syncs again until opened",
            Vault.rememberedPassphrase(E2e.context),
        )
        leave()
        // The pass that leaving asks for ends first: it would hold the turn.
        E2e.waitFor("leaving the app asked for no pass", 60) { Passes.sinceRan(E2e.context) != null }
        // What a killed process leaves: the node closed, the person never asked.
        runBlocking { Account.close() }
        val opened = File(E2e.context.cacheDir, "opened/two-days").apply { mkdirs() }
        File(opened, "will.pdf").writeText("in clear")
        opened.setLastModified(System.currentTimeMillis() - 2 * Account.OPENED_KEPT_MS)

        assertEquals(ListenableWorker.Result.success(), runTheWorker())
        assertFalse("a file opened once stays in clear on the phone for months", opened.exists())
        assertTrue(
            "the worker left the account closed (${outcome()}): with the app killed, nothing syncs in the background",
            Account.open,
        )
        assertEquals("a pass that worked is not counted as one", "ran", outcome())
    }

    @Test
    fun an_account_the_person_closed_stays_closed_in_the_background() {
        Flows.createAccount(compose, Flows.freshName())
        leave()
        runBlocking { Account.close(E2e.context) }

        assertEquals(ListenableWorker.Result.success(), runTheWorker())
        assertFalse("the worker opened an account its owner closed, behind their back", Account.open)
        assertEquals("closed", outcome())
        // The phone starts again, and the app is updated: still closed.
        Background.arm(E2e.context)
        Background.now(E2e.context)
        assertTrue("a restarted phone works on a closed account", jobs("itsanas-background").isEmpty() && jobs("itsanas-now").isEmpty())
    }

    /** The whole of what Nicolas asked: left, the app works on and shows nothing. */
    @Test
    fun the_app_left_goes_on_under_a_job_and_shows_no_notification() {
        Flows.createAccount(compose, Flows.freshName())
        assertFalse("a notification shows with the app open", shows())
        assertEquals("no job is set for the app closed", 1, jobs("itsanas-background").size)
        leave()
        var shown = false
        E2e.waitFor("leaving the app asked for no pass: what was under way is frozen with it", 60) {
            shown = shown || shows()
            Passes.sinceRan(E2e.context) != null
        }
        assertFalse("the background keeps a notification", shown || shows())
        assertEquals("ran", outcome())
        assertTrue(
            "the alarm is not set: nothing wakes a phone that holds the jobs back",
            E2e.shell("dumpsys alarm").contains("${E2e.context.packageName}/${Wake::class.java.name}"),
        )
    }

    /**
     * What the phone is for: a photo taken with the app closed goes into the
     * account by itself. The library's change comes from the system, as a
     * camera's does; nothing here runs the worker.
     */
    @Test
    fun a_photo_taken_with_the_app_closed_goes_by_itself() {
        Flows.createAccount(compose, Flows.freshName())
        val camera = File(E2e.context.cacheDir, "e2e-tree/Roll").apply { deleteRecursively(); mkdirs() }
        File(camera, "before.jpg").writeText("before")
        runBlocking {
            PhoneFolder.choose(
                E2e.context,
                DocumentsContract.buildTreeDocumentUri("${E2e.context.packageName}.e2edocs", "Roll"),
            )
        }
        Background.arm(E2e.context)
        leave()
        E2e.waitFor("leaving the app did not send the folder", 90) { Native.list().contains("Phone/Roll/before.jpg") }
        assertEquals("nothing waits for the next photo", 1, jobs("itsanas-library").size)

        File(camera, "after.jpg").writeText("after")
        val row = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, "itsanas-e2e-${System.nanoTime()}.jpg")
            put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
        }
        val resolver = E2e.context.contentResolver
        val photo = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, row)!!
        try {
            resolver.openOutputStream(photo)!!.use { it.write(1) }
            E2e.waitFor("a photo taken with the app closed stays on the phone alone", 180) {
                Native.list().contains("Phone/Roll/after.jpg")
            }
        } finally {
            resolver.delete(photo, null, null)
        }
        E2e.waitFor("after one photo nothing waits for the next", 30) { jobs("itsanas-library").isNotEmpty() }
    }

    /** The passphrase was changed on another machine: not a try every quarter of an hour for ever. */
    @Test
    fun a_passphrase_that_opens_nothing_is_tried_once_and_said() {
        Flows.createAccount(compose, Flows.freshName())
        leave()
        E2e.waitFor("leaving the app asked for no pass", 60) { Passes.sinceRan(E2e.context) != null }
        runBlocking { Account.close() }
        Vault.remember(E2e.context, "another passphrase than the account's, long enough")
        runTheWorker()
        assertEquals("locked", outcome())
        assertTrue("the wrong passphrase is tried again at every pass", Vault.unreadable(E2e.context))
        Background.opened(E2e.context)
        assertFalse("opening the account again does not let the background try", Vault.unreadable(E2e.context))
    }

    /**
     * Whether WorkManager asked the system to run each job [name] first. WorkInfo
     * does not say it; WorkManager's own table keeps it as `run_in_foreground`.
     */
    private fun expedited(name: String): List<Boolean> {
        val ids = WorkManager.getInstance(E2e.context).getWorkInfosForUniqueWork(name).get().map { it.id.toString() }
        // WorkManager keeps it among the files no backup takes, not with the databases.
        val path = File(E2e.context.noBackupFilesDir, "androidx.work.workdb").path
        return SQLiteDatabase.openDatabase(path, null, SQLiteDatabase.OPEN_READONLY).use { table ->
            ids.mapNotNull { id ->
                table.rawQuery("SELECT run_in_foreground FROM WorkSpec WHERE id = ?", arrayOf(id)).use { row ->
                    if (row.moveToFirst()) row.getInt(0) != 0 else null
                }
            }
        }
    }

    /** Left, the app asks the system for its pass first, not after the others' jobs. */
    @Test
    fun the_app_left_asks_an_expedited_pass() {
        assumeTrue("expedited jobs need Android 12", Build.VERSION.SDK_INT >= 31)
        Flows.createAccount(compose, Flows.freshName())
        // An earlier pass kept by KEEP would answer for this one.
        androidx.work.WorkManager.getInstance(E2e.context).cancelUniqueWork("itsanas-now").result.get()
        leave()
        E2e.waitFor("leaving the app asked for no pass", 30) { expedited("itsanas-now").isNotEmpty() }
        assertTrue("the pass asked on leaving waits behind every other job", expedited("itsanas-now").all { it })
    }

    /** WorkManager refuses an expedited job with a delay: a second photo within the quarter crashed the app. */
    @Test
    fun red_team_a_delayed_photo_pass_is_never_expedited() {
        Flows.createAccount(compose, Flows.freshName())
        File(E2e.context.cacheDir, "e2e-tree/Roll").apply { deleteRecursively(); mkdirs() }
        runBlocking {
            PhoneFolder.choose(
                E2e.context,
                DocumentsContract.buildTreeDocumentUri("${E2e.context.packageName}.e2edocs", "Roll"),
            )
        }
        // A photo pass just ran: the next waits out the rest of its quarter.
        E2e.context.getSharedPreferences("passes", Context.MODE_PRIVATE).edit()
            .putLong("photo", System.currentTimeMillis()).commit()
        WorkManager.getInstance(E2e.context).cancelUniqueWork("itsanas-photo").result.get()
        Background.libraryChanged(E2e.context)
        assertEquals("a change of the library asked for no photo pass", 1, jobs("itsanas-photo").size)
        assertFalse("a delayed photo pass is asked to run first", expedited("itsanas-photo").any { it })
    }

    private companion object {
        const val WINDOW_MS = 1_000L
    }
}
