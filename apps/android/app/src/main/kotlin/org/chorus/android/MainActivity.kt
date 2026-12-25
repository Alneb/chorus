package org.chorus.android

import android.app.SearchManager
import android.content.Intent
import android.media.session.MediaController
import android.net.Uri
import android.os.Bundle
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.core.content.IntentCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.chorus.android.ui.App
import org.chorus.android.ui.shared

/** The files another app shares. */
private fun lent(intent: Intent): List<Uri> = when (intent.action) {
  Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
  Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
  else -> emptyList()
}

class MainActivity : ComponentActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    val model = ChorusApp.model
    setContent { App(model) }
    if (savedInstanceState == null) {
      // Opened again from the recent apps, it still has what it was first opened with: that was done then.
      if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) asked(intent)
      lifecycleScope.launch(Dispatchers.IO) { offerShortcuts(applicationContext) }
    }
    lifecycleScope.launch {
      repeatOnLifecycle(Lifecycle.State.STARTED) {
        model.looked(at = true)
        try {
          // While another device plays, the volume buttons are its own here too.
          PlaybackService.token.collect { token -> mediaController = token?.let { MediaController(this@MainActivity, it) } }
        } finally {
          model.looked(at = false)
        }
      }
    }
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    asked(intent)
  }

  /** "Play … on chorus", said to the phone; a link shared from another app; or a shortcut of the icon. */
  private fun asked(intent: Intent) {
    val files = lent(intent)
    if (files.isNotEmpty()) return ChorusApp.model.uploads.add(files)
    if (intent.action == Intent.ACTION_SEND) {
      val text = shared(intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty())
      if (text != "") ChorusApp.model.shared.value = text
      return
    }
    Shortcut.entries.find { it.action == intent.action }?.let { return ChorusApp.model.take(it) }
    if (intent.action != MediaStore.INTENT_ACTION_MEDIA_PLAY_FROM_SEARCH) return
    val model = ChorusApp.model
    model.attempt {
      model.ready()
      model.core.playWords(intent.getStringExtra(SearchManager.QUERY).orEmpty())
    }
  }
}
