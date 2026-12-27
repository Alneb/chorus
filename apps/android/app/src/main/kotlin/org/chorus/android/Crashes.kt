package org.chorus.android

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import androidx.core.content.edit
import uniffi.chorus.Chorus

private const val TRACE_LINES = 120
private const val TOLD = "ends told until"
private const val FELL = "fell"

/** Every crash is put down for the server, which gets it when the app runs again; `fell`: the last run ended in one. */
fun watchForCrashes(context: Context, core: Chorus, fell: () -> Unit) {
  val kept = context.getSharedPreferences("reports", Context.MODE_PRIVATE)
  if (kept.getBoolean(FELL, false)) {
    kept.edit { remove(FELL) }
    fell()
  }
  val before = Thread.getDefaultUncaughtExceptionHandler()
  Thread.setDefaultUncaughtExceptionHandler { thread, e ->
    runCatching { core.crashed("The app crashed: $e", e.stackTraceToString()) }
    // The process ends at once: written before that.
    runCatching { kept.edit(commit = true) { putBoolean(FELL, true) } }
    before?.uncaughtException(thread, e)
  }
  if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) Thread { runCatching { tellEnds(context, core) } }.start()
}

/** What ended the app without its noticing: it hung, or crashed below Kotlin. Android remembers. */
@androidx.annotation.RequiresApi(Build.VERSION_CODES.R)
private fun tellEnds(context: Context, core: Chorus) {
  val kept = context.getSharedPreferences("reports", Context.MODE_PRIVATE)
  val since = kept.getLong(TOLD, 0)
  val ends = context.getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(null, 0, 10).filter { it.timestamp > since }
  for (end in ends) {
    val what = when (end.reason) {
      ApplicationExitInfo.REASON_ANR -> "The app hung"
      ApplicationExitInfo.REASON_CRASH_NATIVE -> "The app crashed below Kotlin"
      else -> continue
    }
    // Of a native crash the trace is no text.
    val trace = if (end.reason == ApplicationExitInfo.REASON_ANR) end.traceInputStream?.bufferedReader()?.use { r -> r.lineSequence().take(TRACE_LINES).joinToString("\n") } else null
    core.crashed("$what: ${end.description ?: "no reason given"}", trace.orEmpty())
  }
  ends.maxOfOrNull { it.timestamp }?.let { newest -> kept.edit { putLong(TOLD, newest) } }
}
