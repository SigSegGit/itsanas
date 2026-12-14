package fr.ngas.itsanas

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.Worker
import androidx.work.WorkerParameters

/**
 * One pass of the background ([Passes]), under a job of the system. Its name
 * stays: the job an older version left in place asks for it.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result {
        val kind = inputData.getString(KIND_KEY)?.let { name -> Passes.Kind.entries.firstOrNull { it.name == name } }
        Passes.run(applicationContext, kind ?: Passes.Kind.PERIODIC, inputData.getLong(WINDOW_KEY, Passes.WINDOW_MS))
        // What did not work waits for the next pass: a retry of this job would
        // push it further away each time.
        return Result.success()
    }

    companion object {
        const val KIND_KEY = "kind"

        /** A shorter pass, for a test that runs the worker itself. */
        const val WINDOW_KEY = "window_ms"
    }
}

/** The phone's library changed ([Background.libraryChanged]). */
class LibraryWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
    override fun doWork(): Result {
        Background.libraryChanged(applicationContext)
        return Result.success()
    }
}
