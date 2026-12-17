package org.chorus.app

import android.Manifest
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Android 15 draws every app under the status and navigation bars: light icons on the page's dark wall.
    enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
    // Back on the first page leaves the app as it is, like the home button, instead of taking its page down.
    // Added before the framework's own, which is asked first and goes back through the pages.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        moveTaskToBack(true)
      }
    })
    super.onCreate(savedInstanceState)
    window.decorView.setBackgroundColor(WALL)
    keepClearOfBars(findViewById(android.R.id.content))
    Native.context = applicationContext
    Native.ready()
    Native.followNetwork(applicationContext)
    // Without it the music plays all the same; only the notification is hidden.
    if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
  }

  /** The page between the bars, the notch and the keyboard (owner, 2026-12-14: "the web is displayed under the notification bar"). */
  private fun keepClearOfBars(content: View) {
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
      view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, keyboard.bottom))
      WindowInsetsCompat.CONSUMED
    }
  }

  companion object {
    /** The web's dark `--wall` (web/src/styles/tokens.css), shown behind the bars. */
    private val WALL = Color.rgb(0x0c, 0x07, 0x04)
  }
}
