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
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch

/** Holds the process while [Uploads] sends this phone's music, also with the app closed, and says how far it is. */
class UploadJob : JobService() {
  private var following: CoroutineScope? = null

  override fun onStartJob(params: JobParameters): Boolean {
    showWork(params, NOTIFICATION, "Uploading music", null, 0, 0)
    // Android may have ended the process and begun it again for this.
    ChorusApp.model.uploads.goOn()
    following = MainScope().also { scope ->
      scope.launch {
        ChorusApp.model.uploads.all.onEach { all ->
          val done = all.count { !it.going }
          showWork(params, NOTIFICATION, "Uploading music", "$done of ${all.size} songs", done, all.size)
        }.first { all -> all.none { it.going } }
        jobFinished(params, false)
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
    following?.cancel()
    following = null
    hideWork(NOTIFICATION)
  }

  companion object {
    private const val NOTIFICATION = 3
    private const val JOB = 2

    fun ask(context: Context) {
      val jobs = context.getSystemService(JobScheduler::class.java)
      if (jobs.getPendingJob(JOB) != null) return
      fun job() = JobInfo.Builder(JOB, ComponentName(context, UploadJob::class.java)).setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
      if (Build.VERSION.SDK_INT >= 34 && jobs.schedule(job().setUserInitiated(true).build()) == JobScheduler.RESULT_SUCCESS) return
      jobs.schedule(job().build())
    }
  }
}
