package fr.ngas.itsanas

import android.content.Context
import android.content.Intent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat

/** What a long press on the application's icon offers. Each waits for the account to be open. */
internal object Shortcuts {
    enum class Ask(val words: Int, val icon: Int) {
        SEARCH(R.string.shortcut_search, R.drawable.ic_shortcut_search),
        ADD(R.string.files_add, R.drawable.ic_shortcut_add),
        PHOTOS(R.string.photos_title, R.drawable.ic_shortcut_photos),
    }

    private const val ACTION = "fr.ngas.itsanas.ask."

    /** Asked for and not done yet. */
    var asked by mutableStateOf<Ask?>(null)
        private set

    /** The screen was opened with [intent]; one the recent applications give again asks nothing. */
    fun take(intent: Intent?) {
        val word = intent?.action?.takeIf { it.startsWith(ACTION) }?.removePrefix(ACTION) ?: return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        asked = Ask.entries.firstOrNull { it.name == word }
    }

    fun done() {
        asked = null
    }

    /** Offered once there is an account, in the words of the phone's language now. */
    fun offer(context: Context) {
        val offered = Ask.entries.map { ask ->
            ShortcutInfoCompat.Builder(context, ask.name)
                .setShortLabel(context.getString(ask.words))
                .setIcon(IconCompat.createWithResource(context, ask.icon))
                .setRank(ask.ordinal)
                .setIntent(
                    Intent(context, MainActivity::class.java)
                        .setAction(ACTION + ask.name)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
                )
                .build()
        }
        runCatching { ShortcutManagerCompat.setDynamicShortcuts(context, offered) }
    }

    fun forget(context: Context) {
        runCatching { ShortcutManagerCompat.removeAllDynamicShortcuts(context) }
    }
}
