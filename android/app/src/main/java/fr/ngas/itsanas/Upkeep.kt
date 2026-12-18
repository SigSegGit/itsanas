package fr.ngas.itsanas

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.AppOpsManager
import android.app.usage.UsageStatsManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.annotation.RequiresApi
import androidx.core.content.IntentCompat
import org.json.JSONArray
import org.json.JSONObject

/**
 * What this phone must allow for the background to go on, one row at a time on
 * the Settings page. Android says whether some of it is done; a maker's own
 * screens say nothing, so the person says it of those.
 */
object Upkeep {
    private const val ON = "on"
    private const val OFF = "off"
    private const val UNKNOWN = "unknown"

    private const val XIAOMI_AUTOSTART = 10008

    private fun maker(): String = Build.MANUFACTURER.lowercase()

    private fun xiaomi() = maker() in setOf("xiaomi", "redmi", "poco")

    /** Those whose own screens stop an app whatever Android's say. */
    private fun autostarts() =
        xiaomi() || maker() in setOf("oppo", "realme", "oneplus", "vivo", "iqoo", "honor", "huawei")

    private fun strict() = autostarts() || maker() == "samsung"

    private fun prefs(context: Context) = context.getSharedPreferences("upkeep", Context.MODE_PRIVATE)

    /** The person says that [row] is done. */
    fun done(context: Context, row: String) {
        prefs(context).edit().putBoolean(row, true).apply()
    }

    private fun said(context: Context, row: String) = if (prefs(context).getBoolean(row, false)) ON else UNKNOWN

    private fun rows(context: Context): List<Pair<String, String>> = buildList {
        // Nothing to send, or nothing read of it: the rest would change nothing.
        add("folder" to if (PhoneFolder.folders(context).isEmpty()) OFF else ON)
        if (PhoneFolder.fails(context)) add("unread" to OFF)
        // Without it nothing below matters once the process is gone.
        add("unlock" to if (Vault.rememberedPassphrase(context) != null) ON else OFF)
        add("battery" to if (Battery.unlimited(context)) ON else OFF)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            // The battery setting "Restricted": no job, no alarm, whatever the rest says.
            val activity = context.getSystemService(ActivityManager::class.java)
            add("restricted" to if (activity?.isBackgroundRestricted == true) OFF else ON)
            // An app seldom opened is let run about once a day.
            add("bucket" to bucketState(bucket(context)))
        }
        if (autostarts()) add("autostart" to (autostart(context) ?: said(context, "autostart")))
        if (strict()) add("maker" to said(context, "maker"))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            add("unused" to if (context.packageManager.isAutoRevokeWhitelisted) ON else OFF)
        }
        if (strict()) add("recents" to said(context, "recents"))
    }

    /** Android's standby bucket for this app: the lower, the more often its jobs run. */
    @RequiresApi(Build.VERSION_CODES.P)
    private fun bucket(context: Context): Int =
        context.getSystemService(UsageStatsManager::class.java)?.appStandbyBucket ?: UsageStatsManager.STANDBY_BUCKET_ACTIVE

    /** Off from "rare" on: Android lets the jobs run about once a day there. */
    fun bucketState(bucket: Int): String = if (bucket >= UsageStatsManager.STANDBY_BUCKET_RARE) OFF else ON

    /** Its name, as `adb shell am get-standby-bucket` says it. */
    fun bucketName(bucket: Int): String = when {
        bucket < UsageStatsManager.STANDBY_BUCKET_ACTIVE -> "exempted"
        bucket <= UsageStatsManager.STANDBY_BUCKET_ACTIVE -> "active"
        bucket <= UsageStatsManager.STANDBY_BUCKET_WORKING_SET -> "working_set"
        bucket <= UsageStatsManager.STANDBY_BUCKET_FREQUENT -> "frequent"
        bucket <= UsageStatsManager.STANDBY_BUCKET_RARE -> "rare"
        else -> "restricted"
    }

    /** For the page, as `app/upkeep.js` reads it. */
    fun json(context: Context): String {
        val rows = JSONArray()
        rows(context).forEach { (id, state) ->
            val row = JSONObject()
                .put("id", id)
                .put("state", state)
                .put("go", id !in setOf("unlock", "unread", "recents", "bucket"))
            if (id == "bucket" && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) row.put("bucket", bucketName(bucket(context)))
            rows.put(row)
        }
        return JSONObject().put("rows", rows).put("passes", Passes.json(context)).toString()
    }

    /**
     * Xiaomi's Autostart, which Android keeps under a number of its own that no
     * name reaches: null where it cannot be read, and the person says it.
     */
    @SuppressLint("DiscouragedPrivateApi")
    private fun autostart(context: Context): String? {
        if (!xiaomi() || BuildConfig.STORE) return null
        return runCatching {
            val int = Int::class.javaPrimitiveType
            val check = AppOpsManager::class.java.getMethod("checkOpNoThrow", int, int, String::class.java)
            val manager = context.getSystemService(AppOpsManager::class.java)
            val mode = check.invoke(manager, XIAOMI_AUTOSTART, context.applicationInfo.uid, context.packageName) as Int
            if (mode == AppOpsManager.MODE_ALLOWED) ON else OFF
        }.getOrNull()
    }

    private fun screen(pkg: String, cls: String) = Intent().setComponent(ComponentName(pkg, cls))

    /** The phone's own page where [row] is changed; the first one it has, the app's own at worst. */
    fun open(context: Context, row: String) {
        val asked = when (row) {
            "battery" -> return Battery.ask(context, true)
            "autostart" -> listOf(
                screen("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity"),
                Intent("miui.intent.action.OP_AUTO_START").addCategory(Intent.CATEGORY_DEFAULT),
                screen("com.coloros.safecenter", "com.coloros.safecenter.startupapp.StartupAppListActivity"),
                screen("com.vivo.permissionmanager", "com.vivo.permissionmanager.activity.BgStartUpManagerActivity"),
                screen("com.hihonor.systemmanager", "com.hihonor.systemmanager.startupmgr.ui.StartupNormalAppListActivity"),
                screen("com.huawei.systemmanager", "com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity"),
            )
            "maker" -> listOf(
                screen("com.miui.powerkeeper", "com.miui.powerkeeper.ui.HiddenAppsConfigActivity")
                    .putExtra("package_name", context.packageName)
                    .putExtra("package_label", context.getString(R.string.app_name)),
                Intent("com.samsung.android.sm.ACTION_OPEN_CHECKABLE_LISTACTIVITY")
                    .setPackage("com.samsung.android.lool")
                    .putExtra("activity_type", 2),
            )
            "unused" -> listOf(IntentCompat.createManageUnusedAppRestrictionsIntent(context, context.packageName))
            else -> emptyList()
        }
        val own = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + context.packageName))
        for (intent in asked + own) {
            if (runCatching { context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess) return
        }
    }
}
