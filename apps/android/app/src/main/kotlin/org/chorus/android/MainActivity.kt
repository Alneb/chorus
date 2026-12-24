package org.chorus.android

import android.app.SearchManager
import android.content.Intent
import android.media.session.MediaController
import android.os.Bundle
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.launch
import org.chorus.android.ui.App

class MainActivity : ComponentActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    val model = ChorusApp.model
    setContent { App(model) }
    if (savedInstanceState == null) asked(intent)
    lifecycleScope.launch {
      repeatOnLifecycle(Lifecycle.State.STARTED) {
        model.core.awake()
        // While another device plays, the volume buttons are its own here too.
        PlaybackService.token.collect { token -> mediaController = token?.let { MediaController(this@MainActivity, it) } }
      }
    }
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    asked(intent)
  }

  /** "Play … on chorus", said to the phone. */
  private fun asked(intent: Intent) {
    // Back from the browser with the way past a login page (ui/Gate.kt).
    intent.data?.takeIf { it.scheme == "chorus" }?.let { back ->
      back.getQueryParameter("sealed")?.let(ChorusApp.model::passCame)
      return
    }
    if (intent.action != MediaStore.INTENT_ACTION_MEDIA_PLAY_FROM_SEARCH) return
    val model = ChorusApp.model
    model.attempt {
      model.ready()
      model.core.playWords(intent.getStringExtra(SearchManager.QUERY).orEmpty())
    }
  }
}
