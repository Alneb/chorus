package org.chorus.android

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobParameters
import android.app.job.JobService
import android.content.Intent
import android.os.Build

private const val CHANNEL = "downloads"

/** Say how far a job is, `done` of `all`; without a number while `all` is 0. */
@SuppressLint("NotificationPermission") // Asked for in the app; without it the job is done all the same.
internal fun JobService.showWork(params: JobParameters, id: Int, title: String, how: String?, done: Int, all: Int) {
  val notes = getSystemService(NotificationManager::class.java)
  notes.createNotificationChannel(NotificationChannel(CHANNEL, "Downloads and uploads", NotificationManager.IMPORTANCE_LOW))
  val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
  val note = Notification.Builder(this, CHANNEL)
    .setSmallIcon(R.drawable.ic_stat_chorus)
    .setContentTitle(title)
    .setContentText(how)
    .setProgress(all, done, all == 0)
    .setContentIntent(open)
    .setOnlyAlertOnce(true)
    .setOngoing(true)
    .build()
  if (Build.VERSION.SDK_INT >= 34 && params.isUserInitiatedJob) setNotification(params, id, note, JobService.JOB_END_NOTIFICATION_POLICY_REMOVE)
  else notes.notify(id, note)
}

internal fun JobService.hideWork(id: Int) = getSystemService(NotificationManager::class.java).cancel(id)
