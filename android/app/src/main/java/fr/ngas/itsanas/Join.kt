package fr.ngas.itsanas

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * The link of an invitation this app was opened with. Anybody can write one, and
 * any web page can open it: it is kept to be shown, and the page asks before
 * anything is done (`inviting.rs` reads it and checks who invites). In memory
 * alone, for it holds a secret.
 */
object Invited {
    /** An invitation is under 500 letters. */
    private const val LONGEST = 4096

    @Volatile
    var link: String? = null
        private set

    /** Not shown yet: Settings opens on it, once. */
    var isNew by mutableStateOf(false)
        private set

    fun take(from: Uri?) {
        if (from?.scheme != "itsanas" || from.host != "join") return
        val text = from.toString()
        if (text.length > LONGEST || from.fragment.isNullOrEmpty()) return
        link = text
        isNew = true
    }

    fun shown() {
        isNew = false
    }

    /** Said yes or no to. */
    fun answered() {
        link = null
        isNew = false
    }
}

/**
 * Opens the app on an invitation. Not MainActivity itself: a second one would
 * be made over the first, and stop the page the first one shows.
 */
class Join : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Invited.take(intent?.data)
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
        )
        finish()
    }
}
