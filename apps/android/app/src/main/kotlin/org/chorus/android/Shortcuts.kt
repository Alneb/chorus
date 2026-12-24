package org.chorus.android

import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.chorus.Place
import uniffi.chorus.Reached

/** What the app's icon offers when it is held. */
enum class Shortcut(val says: String, val icon: Int) {
  SEARCH("Search", R.drawable.shortcut_search),
  SHUFFLE("Shuffle everything", R.drawable.shortcut_shuffle);

  val action = "org.chorus.android.$name"
}

/** Made here and not in a file: a file would have to name the package, and the test build has another. */
fun offerShortcuts(context: Context) {
  val manager = context.getSystemService(ShortcutManager::class.java) ?: return
  manager.dynamicShortcuts = Shortcut.entries.map {
    ShortcutInfo.Builder(context, it.name)
      .setShortLabel(it.says)
      .setIcon(Icon.createWithResource(context, it.icon))
      .setIntent(Intent(it.action).setClass(context, MainActivity::class.java))
      .setRank(it.ordinal)
      .build()
  }
}

fun Model.take(shortcut: Shortcut) {
  when (shortcut) {
    // No words yet: the search opens empty, with the keyboard.
    Shortcut.SEARCH -> shared.value = ""
    Shortcut.SHUFFLE -> attempt {
      ready()
      // An app that was just started has not reached its server yet.
      val here = withTimeoutOrNull(REACHING_MS) { status.first { it.reached == Reached.HERE } }
      play(if (here == null) Place.Here else Place.Songs, null, true)
    }
  }
}

private const val REACHING_MS = 4_000L
