package fr.ngas.itsanas

import android.app.Activity
import android.app.Application
import android.os.Bundle
import androidx.work.Configuration
import java.io.File

/** The process, whoever started it: a screen, a job of the system, an alarm, the phone's own start. */
class ItsanasApp : Application(), Application.ActivityLifecycleCallbacks, Configuration.Provider {
    private var started = 0

    /**
     * The job numbers WorkManager takes, below [SendNow.ID]: by default it takes
     * them all, and a job of its own would replace the transfer the person asked for.
     */
    override val workManagerConfiguration: Configuration
        get() = Configuration.Builder().setJobSchedulerJobIdRange(0, WORK_IDS).build()

    override fun onCreate() {
        super.onCreate()
        // Copies in clear that a killed process left on their way in or out:
        // nothing of this one has begun.
        File(cacheDir, "staged").deleteRecursively()
        File(cacheDir, "shared-text").deleteRecursively()
        cacheDir.listFiles { file -> file.name.startsWith("restore") }?.forEach { it.delete() }
        Notices.prepare(this)
        // Before anything can turn the fingerprint off: it decides what is written down here.
        Outside.allowed(this)
        Saving.resume(this)
        registerActivityLifecycleCallbacks(this)
        // Off the main thread: it reads the disk and asks the engine.
        Thread {
            Account.clearOpened(this, Account.OPENED_KEPT_MS)
            runCatching { Background.arm(this) }
        }.start()
    }

    override fun onActivityStarted(activity: Activity) {
        if (started++ == 0) Front.enter(this)
    }

    override fun onActivityStopped(activity: Activity) {
        if (--started == 0) Front.leave(this)
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) = Unit

    private companion object {
        /** Those an older version gave are below it, so none changes hands. */
        const val WORK_IDS = 1_000_000
    }
}
