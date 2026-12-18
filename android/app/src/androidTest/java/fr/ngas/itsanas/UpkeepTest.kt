package fr.ngas.itsanas

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * What Android itself holds back, said on the Settings page beside what the
 * person must allow: the battery setting "Restricted", and a standby bucket
 * that lets the jobs run about once a day.
 */
@RunWith(AndroidJUnit4::class)
class UpkeepTest {
    private val app get() = E2e.context.packageName

    @Before fun before() {
        assumeTrue("Android says neither before 9", Build.VERSION.SDK_INT >= 28)
        E2e.begin()
    }

    @After fun after() {
        if (Build.VERSION.SDK_INT >= 28) {
            E2e.shell("cmd appops set $app RUN_ANY_IN_BACKGROUND allow")
            E2e.shell("am set-standby-bucket $app active")
            E2e.end()
        }
    }

    private fun row(id: String): JSONObject? {
        val rows = JSONObject(Upkeep.json(E2e.context)).getJSONArray("rows")
        return (0 until rows.length()).map(rows::getJSONObject).firstOrNull { it.getString("id") == id }
    }

    private fun state(id: String) = row(id)?.getString("state")

    @Test
    fun a_phone_that_restricts_the_app_s_battery_says_so_in_upkeep() {
        E2e.shell("cmd appops set $app RUN_ANY_IN_BACKGROUND ignore")
        E2e.waitFor("a phone whose battery setting stops every job says nothing of it", 10) { state("restricted") == "off" }
        assertEquals("the page sends nobody to the setting", true, row("restricted")!!.getBoolean("go"))
        E2e.shell("cmd appops set $app RUN_ANY_IN_BACKGROUND allow")
        E2e.waitFor("the setting put back still reads as restricted", 10) { state("restricted") == "on" }
    }

    @Test
    fun a_rare_standby_bucket_is_said_in_upkeep() {
        // Away from the screen, or Android moves it back at once.
        E2e.shell("input keyevent KEYCODE_HOME")
        E2e.shell("am set-standby-bucket $app rare")
        E2e.waitFor("an app Android runs once a day says nothing of it", 10) { state("bucket") == "off" }
        assertEquals("the bucket is not named as Android names it", "rare", row("bucket")!!.getString("bucket"))
        E2e.shell("am set-standby-bucket $app active")
        E2e.waitFor("an active app still reads as rarely run", 10) { state("bucket") == "on" }
    }
}
