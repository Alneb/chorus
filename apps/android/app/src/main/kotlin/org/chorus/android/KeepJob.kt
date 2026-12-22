package org.chorus.android

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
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

  override fun onStartJob(params: JobParameters): Boolean {
    val channel = NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW)
    getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    show(params, ChorusApp.model.status.value)
    following = MainScope().also { scope ->
      scope.launch {
        var seen = false
        ChorusApp.model.status.collectLatest { status ->
          seen = seen || status.left > 0u
          show(params, status)
          if (status.left == 0u) {
            // A process started for this has to read first what is missing.
            delay(if (seen) 2_000 else 20_000)
            end(params, again = false)
          } else if (status.reached != Reached.HERE) {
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
    return ChorusApp.model.status.value.left > 0u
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
    following?.cancel()
    following = null
    getSystemService(NotificationManager::class.java).cancel(NOTIFICATION)
  }

  @SuppressLint("NotificationPermission") // Asked for in the app; without it the music arrives all the same.
  private fun show(params: JobParameters, status: Status) {
    val notification = notification(status)
    if (Build.VERSION.SDK_INT >= 34 && params.isUserInitiatedJob) {
      setNotification(params, NOTIFICATION, notification, JOB_END_NOTIFICATION_POLICY_REMOVE)
    } else {
      getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification)
    }
  }

  private fun notification(status: Status): Notification {
    val (left, wanted) = status.left.toInt() to status.wanted.toInt()
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    return Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_chorus)
      .setContentTitle("Keeping music on this phone")
      .setContentText(status.waits() ?: if (wanted == 0) null else "${wanted - left} of $wanted songs")
      .setProgress(wanted, wanted - left, wanted == 0)
      .setContentIntent(open)
      .setOnlyAlertOnce(true)
      .setOngoing(true)
      .build()
  }

  companion object {
    private const val CHANNEL = "downloads"
    private const val NOTIFICATION = 2
    private const val JOB = 1
    /** Without the server for this long, Android is asked to try again later. */
    private const val AWAY_AT_MOST_MS = 60_000L
    /** So long without one more song (a full phone, a file the server can't read): the phone may sleep meanwhile. */
    private const val STUCK_AT_MOST_MS = 10 * 60_000L

    /** Songs have to arrive. One that waits or runs already does for these too. */
    fun ask(context: Context) {
      val jobs = context.getSystemService(JobScheduler::class.java)
      if (jobs.getPendingJob(JOB) != null) return
      fun job() = JobInfo.Builder(JOB, ComponentName(context, KeepJob::class.java)).setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
      // Without a time limit; Android allows it only to an app that is looked at.
      if (Build.VERSION.SDK_INT >= 34 && jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS) return
      jobs.schedule(job().build())
    }
  }
}

/** What downloads wait for; `null`: nothing. */
fun Status.waits(): String? = when (reached) {
  Reached.HERE -> null
  Reached.NO_NETWORK -> "Waiting for a network"
  Reached.NO_ANSWER -> "Waiting for your server"
  Reached.LOGIN_PAGE -> "Waiting: a login page is in the way"
}
