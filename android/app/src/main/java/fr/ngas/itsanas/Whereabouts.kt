package fr.ngas.itsanas

import android.Manifest
import android.annotation.SuppressLint
import android.app.ActivityManager
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.os.Build
import android.os.CancellationSignal
import android.os.SystemClock
import androidx.core.content.ContextCompat
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/**
 * Where this phone is, as its system knows it, for the account's other
 * machines (`itsanas_node::places`): told when a round is due anyway, so less
 * often on a low battery or mobile data, and only while the choice is on.
 *
 * What another application already had is enough when it is recent. A new
 * position is asked of the system only while the phone charges, this app is
 * in front, or the person allowed the position at all times; at most every
 * half hour, and never of the GPS alone.
 *
 * Asked by another machine of the account where it is now, and allowed to
 * answer (`Native.placeAsked`), it asks the system once past the hour and the
 * half hour, within the same permissions and above the battery floor; else
 * the last known position, with its own date, is the answer. The round that
 * carries it runs at once ([takeOwed]).
 */
object Whereabouts {
    private const val RECENT_MS = 60 * 60 * 1000L
    internal const val BETWEEN_MS = 30 * 60 * 1000L
    private const val PATIENCE_S = 10L

    @Volatile
    private var askedAt = Long.MIN_VALUE

    /** When an ask last skipped the half hour: once per half hour at most. */
    @Volatile
    private var pressedAt = Long.MIN_VALUE

    @Volatile
    private var owed = false

    /** Whether an answer to an ask was read since the last call: a round should carry it now. */
    fun takeOwed(): Boolean {
        val was = owed
        owed = false
        return was
    }

    fun allowed(context: Context): Boolean =
        listOf(Manifest.permission.ACCESS_COARSE_LOCATION, Manifest.permission.ACCESS_FINE_LOCATION)
            .any { ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED }

    /** What to ask the person for: no finer than what they chose to say. */
    fun wanted(choice: String): Array<String> =
        if (choice == "exact") {
            arrayOf(Manifest.permission.ACCESS_COARSE_LOCATION, Manifest.permission.ACCESS_FINE_LOCATION)
        } else {
            arrayOf(Manifest.permission.ACCESS_COARSE_LOCATION)
        }

    /** Off the main thread. A phone that does not know where it is says nothing. */
    fun tell(context: Context) {
        runCatching {
            if (!allowed(context) || !Native.placeDue()) return
            val asked = Native.placeAsked()
            val pressed = asked && !Vault.batteryLow(context)
            val known = latest(context)
            val background = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.ACCESS_BACKGROUND_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED
            val ask = asks(inFront(), Vault.charging(context), background, known?.let(::age), pressed)
            val place = if (ask) current(context, pressed) ?: known else known
            if (place != null) {
                Native.placeRead(place.latitude, place.longitude, place.accuracy.toDouble(), place.time / 1000)
                if (asked) owed = true
            }
        }
    }

    /**
     * Whether to ask the system for a new position: only when none is known
     * ([ageMs] null), the one known is over an hour old or another machine
     * asked ([pressed]), and only in front, on the charger, or with the
     * position allowed at all times.
     */
    fun asks(inFront: Boolean, charging: Boolean, background: Boolean, ageMs: Long?, pressed: Boolean = false): Boolean =
        (inFront || charging || background) && (pressed || ageMs == null || ageMs > RECENT_MS)

    /**
     * Whether the system may be asked for a position at [now] (its clock since
     * start): half an hour after the last request ([askedAt]); asked by another
     * machine ([pressed]), sooner, but that skip at most once per half hour
     * ([pressedAt]). An ask that no fix answers must not become a request to
     * the system every minute.
     */
    fun mayAsk(now: Long, askedAt: Long, pressedAt: Long, pressed: Boolean): Boolean {
        fun past(at: Long) = at == Long.MIN_VALUE || now - at >= BETWEEN_MS
        return past(askedAt) || (pressed && past(pressedAt))
    }

    private fun inFront(): Boolean {
        val state = ActivityManager.RunningAppProcessInfo()
        ActivityManager.getMyMemoryState(state)
        return state.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
    }

    /** By the clock that runs since the phone started: nobody sets that one. */
    private fun age(place: Location) = (SystemClock.elapsedRealtimeNanos() - place.elapsedRealtimeNanos) / 1_000_000

    @SuppressLint("MissingPermission")
    private fun latest(context: Context): Location? {
        val manager = context.getSystemService(LocationManager::class.java) ?: return null
        return manager.allProviders
            .mapNotNull { runCatching { manager.getLastKnownLocation(it) }.getOrNull() }
            .minByOrNull(::age)
    }

    @SuppressLint("MissingPermission")
    private fun current(context: Context, pressed: Boolean): Location? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
        val now = SystemClock.elapsedRealtime()
        if (!mayAsk(now, askedAt, pressedAt, pressed)) return null
        val manager = context.getSystemService(LocationManager::class.java) ?: return null
        val fused = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) listOf(LocationManager.FUSED_PROVIDER) else emptyList()
        val provider = (fused + LocationManager.NETWORK_PROVIDER).firstOrNull { manager.isProviderEnabled(it) } ?: return null
        askedAt = now
        if (pressed) pressedAt = now
        val stop = CancellationSignal()
        val answer = CompletableFuture<Location?>()
        manager.getCurrentLocation(provider, stop, Runnable::run) { answer.complete(it) }
        return try {
            answer.get(PATIENCE_S, TimeUnit.SECONDS)
        } catch (_: Exception) {
            stop.cancel()
            null
        }
    }
}
