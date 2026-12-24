package fr.ngas.itsanas

import android.app.Activity
import android.app.Instrumentation
import android.content.Context
import android.content.Intent
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.lifecycle.Lifecycle
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/** The application's own update, against a release server on the phone itself. */
@RunWith(AndroidJUnit4::class)
class UpdaterTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val context: Context get() = E2e.context
    private val apk = ByteArray(300_000) { (it * 31 % 251).toByte() }
    private val folder get() = File(context.cacheDir, "update")

    /** Serves the release as GitHub would; [cuts] answers of the APK stop after [piece] bytes. */
    private inner class Server : AutoCloseable {
        private val socket = ServerSocket(0, 20, InetAddress.getByName("127.0.0.1"))
        val url = "http://127.0.0.1:${socket.localPort}"
        val asked = CopyOnWriteArrayList<String>()
        @Volatile var cuts = 0
        @Volatile var piece = 100_000

        init {
            thread(isDaemon = true) {
                while (!socket.isClosed) {
                    val client = runCatching { socket.accept() }.getOrNull() ?: break
                    thread(isDaemon = true) { runCatching { client.use { answer(it) } } }
                }
            }
        }

        private fun answer(client: java.net.Socket) {
            val lines = client.getInputStream().bufferedReader().let { reader -> generateSequence { reader.readLine() }.takeWhile { it.isNotEmpty() }.toList() }
            val path = lines.first().split(" ")[1]
            val from = lines.firstNotNullOfOrNull { Regex("(?i)range: bytes=(\\d+)-").find(it) }?.groupValues?.get(1)?.toInt() ?: 0
            asked += "$path@$from"
            val whole = if (path.endsWith("/app.apk")) apk else "text".toByteArray()
            val head = if (from > 0) "206 Partial Content" else "200 OK"
            val out = client.getOutputStream()
            out.write("HTTP/1.1 $head\r\nContent-Length: ${whole.size - from}\r\nConnection: close\r\n\r\n".toByteArray())
            val cut = path.endsWith("/app.apk") && cuts > 0
            if (cut) cuts -= 1
            out.write(whole, from, if (cut) minOf(piece, whole.size - from) else whole.size - from)
            out.flush()
        }

        override fun close() = socket.close()
    }

    private lateinit var server: Server

    @Before fun before() {
        server = Server()
        folder.deleteRecursively()
        context.getSharedPreferences("updates", Context.MODE_PRIVATE).edit().clear().commit()
        Updater.sources = listOf(server.url)
        Updater.checkUpdate = { _, _ -> """{"update":true,"version":"99.0.0","name":"app.apk","size":${apk.size}}""" }
        Updater.checkApk = { _, _, path -> check(File(path).readBytes().contentEquals(apk)) { "not the release's" }; "ok" }
        Intents.init()
        intending(hasAction(Intent.ACTION_VIEW)).respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, null))
    }

    @After fun after() {
        Intents.release()
        server.close()
        folder.deleteRecursively()
        Updater.sources = Updater.SOURCES
        Updater.checkUpdate = { manifest, signature -> Native.checkUpdate(manifest, signature) }
        Updater.checkApk = { manifest, signature, path -> Native.checkApk(manifest, signature, path) }
        context.getSharedPreferences("updates", Context.MODE_PRIVATE).edit().clear().commit()
    }

    private fun installerOpened() = Intents.getIntents().count { it.action == Intent.ACTION_VIEW }

    /** A server that never stops. */
    private object Endless : InputStream() {
        override fun read(): Int = 0
        override fun read(into: ByteArray, from: Int, count: Int): Int = count
    }

    /** Sabotage: copy to the end, whatever `most` says. */
    @Test(timeout = 60_000)
    fun red_team_an_answer_with_no_end_is_refused_before_it_fills_the_phone() {
        val out = ByteArrayOutputStream()
        val refused = runCatching { Updater.copyAtMost(Endless, out, 64L * 1024) }.exceptionOrNull()
        assertTrue("an answer with no end was not refused: $refused", refused is IOException)
        assertTrue("more than the bound was kept: ${out.size()}", out.size() <= 64 * 1024)

        val whole = ByteArrayOutputStream()
        Updater.copyAtMost(ByteArray(1000).inputStream(), whole, 1000)
        assertEquals("a file of exactly the signed size was cut", 1000, whole.size())
    }

    /** Sabotage: start over at each cut; hand over a file the signature does not name. */
    @Test(timeout = 60_000)
    fun red_team_a_download_goes_on_from_a_cut_and_only_the_signed_file_is_handed_over() = runBlocking {
        val offer = checkNotNull(Updater.check())
        server.cuts = 2
        Updater.install(context, offer) {}
        val asked = server.asked.filter { it.startsWith("/app.apk") }
        assertEquals("what had arrived was asked for again", listOf("/app.apk@0", "/app.apk@100000", "/app.apk@200000"), asked)
        assertArrayEquals(apk, File(folder, "ITSaNAS-99.0.0.apk").readBytes())
        assertEquals(1, installerOpened())

        // Pressed again after the installer was closed: nothing to download.
        Updater.install(context, offer) {}
        assertEquals("downloaded twice", asked.size, server.asked.count { it.startsWith("/app.apk") })

        folder.deleteRecursively()
        Updater.checkApk = { _, _, _ -> error("another file") }
        val refused = runCatching { Updater.install(context, offer) {} }.exceptionOrNull()
        assertEquals(R.string.update_refused, Updater.reason(refused as Exception))
        assertEquals("a file nobody signed reached the installer", 2, installerOpened())
        assertTrue("the refused file stays to be handed over", folder.listFiles().orEmpty().isEmpty())
    }

    /**
     * Offline when the application opened, the offer is not lost for the day;
     * put off, it is; closed in Android's installer, it comes back at once.
     * Sabotage: note the day before the answer.
     */
    @Test(timeout = 90_000)
    fun red_team_an_offer_nobody_saw_is_made_again_and_one_put_off_waits_a_day() = runBlocking {
        Updater.sources = listOf("http://127.0.0.1:9")
        assertNull(Updater.dueOffer(context))
        Updater.sources = listOf(server.url)
        assertNotNull("a phone offline for a moment hears of it a day later", Updater.dueOffer(context))
        assertNotNull("closed before an answer, it is not offered again", Updater.dueOffer(context))
        Updater.putOff(context)
        assertNull("asked again within the day", Updater.dueOffer(context))
        Updater.install(context, checkNotNull(Updater.check())) {}
        assertNotNull("left in Android's installer, it waits a day", Updater.dueOffer(context))
    }

    /**
     * With the application closed, a version ready is said once, then offered
     * at the opening even when that day's look had found nothing; one already
     * put off is not said. Sabotage: say it at every look.
     */
    @Test(timeout = 90_000)
    fun red_team_a_version_ready_is_said_once_with_the_application_closed() = runBlocking {
        E2e.shell("pm grant ${context.packageName} android.permission.POST_NOTIFICATIONS")
        val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
        val manager = context.getSystemService(android.app.NotificationManager::class.java)
        fun said() = manager.activeNotifications.any { it.id == Notices.UPDATE }
        fun nextDay() = prefs.edit().remove("looked").commit()
        manager.cancel(Notices.UPDATE)

        Updater.putOff(context)
        Updater.tell(context)
        E2e.waitFor("a version ready is not said") { said() }
        assertNotNull("opened from the notification, nothing is offered", Updater.dueOffer(context))
        manager.cancel(Notices.UPDATE)
        E2e.waitFor("the notification stays") { !said() }
        nextDay()
        Updater.tell(context)
        assertTrue("the same version is said again", !said())

        prefs.edit().clear().commit()
        assertNotNull(Updater.dueOffer(context))
        Updater.putOff(context)
        Updater.tell(context)
        assertTrue("a version the person put off is said again", !said())
    }

    /** One button to the installer, a cut said in a sentence with "Try again", and
     *  the installer closed half way. Sabotage: leave the step as it was on a resume. */
    @Test(timeout = 120_000)
    fun an_update_takes_one_button_and_says_what_stopped_it() {
        val asked = mutableStateOf(0)
        compose.runOnUiThread { compose.activity.setContent { UpdateOffer(true, asked.value) } }
        E2e.waitFor("the version ready is not offered") { Flows.has(compose, "update-go") }
        assertTrue(Flows.textOf(compose, "update-text").contains("MB"))

        if (!Updater.allowed(context)) {
            // As a person would, on Android's own screen.
            Flows.click(compose, "update-go")
            Flows.waitTag(compose, "update-text", "nothing says what Android asks")
            assertEquals(Flows.string(R.string.update_allow_body), Flows.textOf(compose, "update-text"))
            assertEquals("the installer opened without the permission", 0, installerOpened())
            E2e.shell("appops set ${context.packageName} REQUEST_INSTALL_PACKAGES allow")
            server.cuts = 99
            server.piece = 0
            compose.activityRule.scenario.moveToState(Lifecycle.State.STARTED)
            compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        } else {
            server.cuts = 99
            server.piece = 0
            Flows.click(compose, "update-go")
        }
        E2e.waitFor("a line that gives nothing is not said", 60) {
            runCatching { Flows.textOf(compose, "update-text") }.getOrNull() == Flows.string(R.string.update_no_network)
        }
        server.cuts = 0
        Flows.click(compose, "update-go")
        E2e.waitFor("Try again did not reach Android's installer", 60) { installerOpened() == 1 }

        compose.activityRule.scenario.moveToState(Lifecycle.State.STARTED)
        compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        E2e.waitFor("back on the old version, nothing is said") {
            runCatching { Flows.textOf(compose, "update-text") }.getOrNull() == Flows.string(R.string.update_not_finished)
        }
        Flows.click(compose, "update-later")
        Flows.waitNoTag(compose, "update-go", "Later leaves the dialog")
    }

    /** What is new, once, then never by itself. Sabotage: never note that it was read. */
    @Test(timeout = 60_000)
    fun what_is_new_is_shown_once_after_an_update() {
        val home = Vault.home(context).also { it.mkdirs() }
        val note = File(home, "news-seen")
        val before = note.takeIf { it.exists() }?.readText()
        try {
            note.delete()
            val round = mutableStateOf(0)
            compose.runOnUiThread {
                compose.activity.setContent { androidx.compose.runtime.key(round.value) { WhatIsNew(true, "99.0.0") } }
            }
            Flows.waitTag(compose, "news-line", "an update brought nothing to read")
            assertTrue(compose.onAllNodesWithTag("news-line").fetchSemanticsNodes().size in 3..12)
            compose.onNodeWithTag("news-ok").performClick()
            Flows.waitNoTag(compose, "news-line", "Got it leaves the page")
            E2e.waitFor("nothing keeps that it was read") { note.exists() }
            compose.runOnUiThread { round.value += 1 }
            compose.waitForIdle()
            assertTrue("shown twice", News.unread(context, "99.0.0").isEmpty())
            assertTrue(!Flows.has(compose, "news-line"))
        } finally {
            if (before == null) note.delete() else note.writeText(before)
        }
    }
}
