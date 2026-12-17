package org.chorus.android

import android.media.session.MediaController
import android.os.Bundle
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
    lifecycleScope.launch {
      repeatOnLifecycle(Lifecycle.State.STARTED) {
        model.core.awake()
        // While another device plays, the volume buttons are its own here too.
        PlaybackService.token.collect { token -> mediaController = token?.let { MediaController(this@MainActivity, it) } }
      }
    }
  }
}
