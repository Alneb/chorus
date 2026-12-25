package org.chorus.android

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.view.View
import android.widget.RemoteViews
import androidx.compose.ui.graphics.toArgb
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.chorus.android.ui.Hours
import org.chorus.android.ui.Looks
import uniffi.chorus.Now
import uniffi.chorus.State

/**
 * What plays, on the home screen, with its buttons: they reach the playback service, which starts the app when it
 * is gone. In the app's own colours; the picture is the one the notification has.
 */
class Widget : AppWidgetProvider() {
  /** A new one, or the phone was restarted: what plays, else what the queue would go on with. */
  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
    val waits = goAsync()
    CoroutineScope(Dispatchers.Main).launch {
      try {
        draw(context, PlaybackService.latest)
      } finally {
        waits.finish()
      }
    }
  }

  companion object {
    private const val EDGE = 256u
    private const val COVER_WAIT = 6_000L

    private fun there(context: Context): Boolean =
      AppWidgetManager.getInstance(context)?.getAppWidgetIds(ComponentName(context, Widget::class.java))?.isNotEmpty() == true

    /** What plays has changed. On the main thread. */
    fun tell(context: Context, now: Now) {
      if (there(context)) CoroutineScope(Dispatchers.Main).launch { draw(context, now) }
    }

    /** Draw them all: `now`, or when nothing is on, the song the queue goes on with. */
    private suspend fun draw(context: Context, now: Now) {
      if (now.artist != "" || now.on != null) return show(context, now)
      val core = ChorusApp.model.run { ready(); core }
      val last = core.carLast()
      val shown = if (last == null) now else now.copy(title = last.title, artist = last.sub)
      if (PlaybackService.latest === now) show(context, shown)
      // Its names don't wait for the cover, and Android doesn't wait long for either.
      val cover = withTimeoutOrNull(COVER_WAIT) { last?.cover?.let { core.cover(it, EDGE) } }
      if (cover != null && PlaybackService.latest === now) show(context, shown.copy(cover = cover))
    }

    private fun show(context: Context, now: Now) =
      AppWidgetManager.getInstance(context).updateAppWidget(ComponentName(context, Widget::class.java), drawn(context, now))

    private fun drawn(context: Context, now: Now): RemoteViews {
      val looks = Looks.chosen.value
      val dark = when (looks.hours) {
        Hours.SYSTEM -> context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        Hours.DARK -> true
        Hours.LIGHT -> false
      }
      val colours = if (dark) looks.theme.night else looks.theme.day
      val playing = now.state == State.PLAYING
      return RemoteViews(context.packageName, R.layout.widget).apply {
        setInt(R.id.ground, "setColorFilter", colours.panel.toArgb())
        setTextViewText(R.id.title, now.title)
        setTextColor(R.id.title, colours.ink.toArgb())
        setTextViewText(R.id.artist, listOfNotNull(now.artist.ifEmpty { null }, now.on?.let { "on $it" }).joinToString(" · "))
        setTextColor(R.id.artist, colours.soft.toArgb())
        val cover = Pictures.small(now.cover)
        setViewVisibility(R.id.cover, if (cover == null) View.GONE else View.VISIBLE)
        if (cover != null) setImageViewBitmap(R.id.cover, cover)
        setImageViewResource(R.id.toggle, if (playing) R.drawable.widget_pause else R.drawable.widget_play)
        setContentDescription(R.id.toggle, context.getString(if (playing) R.string.pause else R.string.play))
        for ((button, action) in BUTTONS) {
          setInt(button, "setColorFilter", colours.ink.toArgb())
          setOnClickPendingIntent(button, PlaybackService.asks(context, action))
        }
        setOnClickPendingIntent(R.id.whole, PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
      }
    }

    private val BUTTONS = listOf(R.id.previous to PlaybackService.PREVIOUS, R.id.toggle to PlaybackService.TOGGLE, R.id.next to PlaybackService.NEXT)
  }
}
