package fr.ngas.itsanas

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream

/** What the updater reads before anything is checked. */
@RunWith(AndroidJUnit4::class)
class UpdaterTest {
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
}
