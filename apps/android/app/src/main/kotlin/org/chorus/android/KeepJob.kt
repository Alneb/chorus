package org.chorus.android

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import uniffi.chorus.Reached
import uniffi.chorus.Status

/**
 * Holds the process while music that was asked to be kept arrives, also with the app closed: on any network, and
 * again when there is one. The core downloads; this only asks Android for the time, and says how far it is.
 */
class KeepJob : JobService() {
  private var following: CoroutineScope? = null

  /** The core has said that songs are missing. A process started for this doesn't know it at first. */
  private var seen = false

  override fun onStartJob(params: JobParameters): Boolean {
    runs = true
    seen = false
    show(params, ChorusApp.model.status.value)
    following = MainScope().also { scope ->
      scope.launch {
        ChorusApp.model.status.collectLatest { status ->
          seen = seen || status.left > 0u
          show(params, status)
          if (status.left == 0u) {
            // A process started for this has to read first what is missing.
            delay(if (seen) 2_000 else 20_000)
            end(params, again = false)
          } else if (status.waits() != null) {
            delay(AWAY_AT_MOST_MS)
            end(params, again = true)
          } else {
            delay(STUCK_AT_MOST_MS)
            end(params, again = true)
          }
        }
      }
    }
    return true
  }

  /** Android wants its time back, or the network went: it goes on later. */
  override fun onStopJob(params: JobParameters): Boolean {
    leave()
    return !seen || ChorusApp.model.status.value.left > 0u
  }

  override fun onDestroy() {
    leave()
    super.onDestroy()
  }

  private fun end(params: JobParameters, again: Boolean) {
    jobFinished(params, again)
    leave()
  }

  private fun leave() {
    runs = false
    following?.cancel()
    following = null
    hideWork(NOTIFICATION)
  }

  private fun show(params: JobParameters, status: Status) {
    val (left, wanted) = status.left.toInt() to status.wanted.toInt()
    val how = status.waits() ?: if (wanted == 0) null else "${wanted - left} of $wanted songs"
    showWork(params, NOTIFICATION, "Keeping music on this $DEVICE", how, wanted - left, wanted)
  }

  companion object {
    private const val NOTIFICATION = 2
    private const val JOB = 1
    /** Without the server, or room on the phone, for this long, Android is asked to try again later. */
    private const val AWAY_AT_MOST_MS = 60_000L
    /** So long without one more song (a full phone, a file the server can't read): the phone may sleep meanwhile. */
    private const val STUCK_AT_MOST_MS = 10 * 60_000L

    @Volatile private var runs = false

    /**
     * Songs have to arrive. One that runs does for these too. One that only waits for its next time, by now perhaps
     * half an hour away, is asked for again when the app is `open`: it holds the process once the app is left.
     */
    fun ask(context: Context, open: Boolean) {
      val jobs = context.getSystemService(JobScheduler::class.java)
      if (runs || (!open && jobs.getPendingJob(JOB) != null)) return
      // Each wait is a minute longer than the last. Android's own doubles, up to five hours: after a night without the
      // server, music would come hours after the server did.
      fun job() = JobInfo.Builder(JOB, ComponentName(context, KeepJob::class.java))
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
        .setBackoffCriteria(AWAY_AT_MOST_MS, JobInfo.BACKOFF_POLICY_LINEAR)
      // Without a time limit; Android allows it only to an app that is looked at.
      if (Build.VERSION.SDK_INT >= 34 && jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS) return
      jobs.schedule(job().build())
    }
  }
}

/** What downloads wait for; `null`: nothing. */
fun Status.waits(): String? = when (reached) {
  Reached.HERE -> if (full) "Waiting for room on this $DEVICE" else null
  Reached.CHOSEN -> "Waiting: offline mode is on"
  Reached.NO_NETWORK -> "Waiting for a network"
  Reached.NO_ANSWER -> "Waiting for your server"
  Reached.LOGIN_PAGE -> "Waiting: a login page is in the way"
}
