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
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch

/** Holds the process while [Uploads] sends this phone's music, also with the app closed, and says how far it is. */
class UploadJob : JobService() {
  private var following: CoroutineScope? = null

  override fun onStartJob(params: JobParameters): Boolean {
    showWork(params, NOTIFICATION, "Uploading music", null, 0, 0)
    runs = true
    // Android may have ended the process and begun it again for this.
    val uploads = ChorusApp.model.uploads
    uploads.goOn()
    following = MainScope().also { scope ->
      scope.launch {
        val (left, _) = combine(uploads.all, uploads.resting, ::Pair).onEach { (all, _) ->
          val done = all.count { !it.going }
          showWork(params, NOTIFICATION, "Uploading music", "$done of ${all.size} songs", done, all.size)
        }.first { (all, rests) -> rests || all.none { it.going } }
        // With songs left, Android begins it again after a while, once there is a network.
        jobFinished(params, left.any { it.going })
        leave()
      }
    }
    return true
  }

  /** Android wants its time back, or the network went. */
  override fun onStopJob(params: JobParameters): Boolean {
    leave()
    return ChorusApp.model.uploads.all.value.any { it.going }
  }

  override fun onDestroy() {
    leave()
    super.onDestroy()
  }

  private fun leave() {
    runs = false
    following?.cancel()
    following = null
    hideWork(NOTIFICATION)
  }

  companion object {
    private const val NOTIFICATION = 3
    private const val JOB = 2
    private const val AGAIN_MS = 60_000L
    @Volatile private var runs = false

    fun ask(context: Context) {
      // One that only waits for its next time is asked for again, so that it holds the process now.
      if (runs) return
      val jobs = context.getSystemService(JobScheduler::class.java)
      fun job() = JobInfo.Builder(JOB, ComponentName(context, UploadJob::class.java))
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
        .setBackoffCriteria(AGAIN_MS, JobInfo.BACKOFF_POLICY_LINEAR)
      if (Build.VERSION.SDK_INT >= 34 && jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS) return
      jobs.schedule(job().build())
    }
  }
}
