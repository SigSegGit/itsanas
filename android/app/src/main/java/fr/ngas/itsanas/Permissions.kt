package fr.ngas.itsanas

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.location.LocationManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.location.LocationManagerCompat
import org.json.JSONObject

/**
 * What the phone's system allows, asked each time the Settings page is drawn:
 * a person changes it outside the app. Refused, the part that needs it stops
 * and says so there, with a button to the phone's own settings (Android does
 * not ask again after two refusals); nothing else of the app depends on it.
 */
object Permissions {
    private fun granted(context: Context, permission: String) =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    /** `denied`, `off` (the phone's own switch), `open` (while the app is) or `always`. */
    private fun place(context: Context): String {
        val manager = context.getSystemService(LocationManager::class.java)
        return when {
            !Whereabouts.allowed(context) -> "denied"
            manager == null || !LocationManagerCompat.isLocationEnabled(manager) -> "off"
            Build.VERSION.SDK_INT < Build.VERSION_CODES.Q ||
                granted(context, Manifest.permission.ACCESS_BACKGROUND_LOCATION) -> "always"
            else -> "open"
        }
    }

    /** For the page, as `app/places.js` reads it. */
    fun json(context: Context): String = JSONObject()
        .put("place", place(context))
        .put("precise", granted(context, Manifest.permission.ACCESS_FINE_LOCATION))
        .put("notify", NotificationManagerCompat.from(context).areNotificationsEnabled())
        .put("install", !BuildConfig.STORE && context.packageManager.canRequestPackageInstalls())
        .put("store", BuildConfig.STORE)
        .toString()

    /** The phone's own settings, at the page where [which] is changed. */
    fun change(context: Context, which: String) {
        val app = Uri.parse("package:" + context.packageName)
        val intent = when (which) {
            "notify" -> Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            "install" -> Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, app)
            else ->
                if (place(context) == "off") {
                    Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS)
                } else {
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, app)
                }
        }
        runCatching { context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
}
