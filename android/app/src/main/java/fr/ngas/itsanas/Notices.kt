package fr.ngas.itsanas

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.text.format.Formatter
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

/**
 * What this phone tells the person with the app closed: only that something
 * needs them, or that a sending they asked for runs ([BackupJob]).
 */
object Notices {
    private const val ALERTS = "alerts"

    /** A sending the person asked for, while it runs: quiet, and never the old "sync". */
    private const val TRANSFER = "transfer"

    /** A version is ready: quiet too. */
    private const val UPDATES = "updates"

    /** Photos left this phone by themselves, as the person set: quiet. */
    private const val FREED = "freed"

    /** Up to 0.1.28: the notification shown while syncing, and its channel. */
    private const val SYNC = "sync"
    private const val SYNCING = 1
    private const val LOCKED = 2
    private const val ALERT = 3
    private const val GAP = 4
    const val TRANSFER_ID = 5
    internal const val UPDATE = 6
    private const val ROOM = 7

    fun prepare(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.cancel(SYNCING)
        manager.deleteNotificationChannel(SYNC)
        manager.createNotificationChannel(
            NotificationChannel(ALERTS, context.getString(R.string.alert_channel), NotificationManager.IMPORTANCE_HIGH),
        )
        manager.createNotificationChannel(
            NotificationChannel(TRANSFER, context.getString(R.string.transfer_channel), NotificationManager.IMPORTANCE_LOW),
        )
        manager.createNotificationChannel(
            NotificationChannel(UPDATES, context.getString(R.string.update_channel), NotificationManager.IMPORTANCE_LOW),
        )
        manager.createNotificationChannel(
            NotificationChannel(FREED, context.getString(R.string.freed_channel), NotificationManager.IMPORTANCE_LOW),
        )
    }

    private fun openApp(context: Context): PendingIntent = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java),
        PendingIntent.FLAG_IMMUTABLE,
    )

    /** What a sending the person asked for shows while it runs; [left] once a round said it. */
    fun transfer(context: Context, left: String?): Notification =
        NotificationCompat.Builder(context, TRANSFER)
            .setContentTitle(context.getString(R.string.transfer_title))
            .setContentText(left)
            .setSmallIcon(R.drawable.ic_stat_itsanas)
            .setContentIntent(openApp(context))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .build()

    /** Whether it was shown: what counts as said must have been. */
    private fun say(context: Context, id: Int, title: String, text: String, channel: String = ALERTS): Boolean {
        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return false
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        val open = openApp(context)
        manager.notify(
            id,
            NotificationCompat.Builder(context, channel)
                .setContentTitle(title)
                .setContentText(text)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .setSmallIcon(R.drawable.ic_stat_itsanas)
                .setContentIntent(open)
                .setAutoCancel(true)
                .build(),
        )
        return true
    }

    /**
     * A promise to others this phone no longer keeps: when it starts and every
     * 12 hours while it lasts (the core decides, `phone/alerts.rs`). The line
     * on the Files screen alone went unseen.
     */
    fun alert(context: Context) {
        // Asking the core counts as having said it.
        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return
        val kind = try {
            val answer = JSONObject(Native.alertDue())
            if (answer.isNull("alert")) return else answer.getString("alert")
        } catch (error: Throwable) {
            if (error is CancellationException) throw error
            return
        }
        val text = when (kind) {
            "unwritable" -> R.string.vault_refuses
            "short" -> R.string.pledge_short
            "lowdisk" -> R.string.alert_low_disk
            else -> return
        }
        say(context, ALERT, context.getString(R.string.alert_title), context.getString(text))
    }

    /** At most once a day: the process died with the passphrase out of reach. */
    fun locked(context: Context) {
        if (!Vault.lockedNoticeDue(context)) return
        val title = context.getString(R.string.sync_locked)
        if (say(context, LOCKED, title, context.getString(R.string.sync_locked_text))) Vault.noteLockedSaid(context)
    }

    /** [version] is ready; opening the application offers it. */
    fun update(context: Context, version: String): Boolean =
        say(context, UPDATE, context.getString(R.string.update_title, version), context.getString(R.string.update_notice), UPDATES)

    /** [photos] left this phone by themselves ([Offload.byItself]), which made [bytes] of room. */
    fun freed(context: Context, photos: Int, bytes: Long): Boolean {
        val size = Formatter.formatShortFileSize(context, bytes)
        return say(context, ROOM, context.getString(R.string.offload_ended, photos, size), context.getString(R.string.freed_text), FREED)
    }

    /** The phone let nothing run for [hours]. */
    fun gap(context: Context, hours: Long): Boolean =
        say(context, GAP, context.getString(R.string.alert_title), context.getString(R.string.gap_text, hours))
}
