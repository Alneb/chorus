package org.chorus.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import androidx.core.app.PendingIntentCompat
import androidx.core.content.IntentCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

private const val PUBLISHED = "https://github.com/Alneb/chorus/releases/download"
private const val APK = "chorus-kotlin.apk"

/** The app of the server's release, got from where it is published. Nothing is asked there before the person wants
 *  it; Android lets in only an app signed with the same key as this one. */
class Updates(private val context: Context) {
  /** The version of the server, when this app is older. */
  val newer = MutableStateFlow<String?>(null)

  /** How much of it is here, in percent, while it is being got. */
  val here = MutableStateFlow<Int?>(null)

  /** Get it and hand it to Android, which asks the person; otherwise why not, in words. */
  suspend fun get(version: String): String? {
    if (!here.compareAndSet(null, 0)) return null
    return try {
      withContext(Dispatchers.IO) { fetch(version) }
      null
    } catch (_: NotOut) {
      "The app of $version isn’t published yet. Try again later."
    } catch (e: IOException) {
      "The update couldn’t be downloaded: ${e.message ?: "the connection broke"}"
    } catch (_: SecurityException) {
      "This phone doesn’t let chorus install its update."
    } finally {
      here.value = null
    }
  }

  private fun fetch(version: String) {
    val sums = ask("$PUBLISHED/v$version/SHA256SUMS") { it.inputStream.reader().readText() }
    val sum = sumOf(sums, APK) ?: throw NotOut()
    ask("$PUBLISHED/v$version/$APK") { install(it, sum) }
  }

  private fun install(from: HttpURLConnection, sum: String) {
    val installer = context.packageManager.packageInstaller
    val id = installer.createSession(SessionParams(SessionParams.MODE_FULL_INSTALL).apply { setAppPackageName(context.packageName) })
    var given = false
    try {
      installer.openSession(id).use { session ->
        if (written(from, session) != sum) throw IOException("what arrived isn’t what was published")
        val told = Intent(context, Installed::class.java)
        val tell = PendingIntentCompat.getBroadcast(context, id, told, PendingIntent.FLAG_UPDATE_CURRENT, true)
        session.commit(checkNotNull(tell).intentSender)
        given = true
      }
    } finally {
      if (!given) installer.abandonSession(id)
    }
  }

  /** Put it all into `session`: the checksum of what arrived. */
  private fun written(from: HttpURLConnection, session: PackageInstaller.Session): String {
    val all = from.contentLengthLong
    val digest = MessageDigest.getInstance("SHA-256")
    session.openWrite(APK, 0, all).use { out ->
      val part = ByteArray(64 * 1024)
      var done = 0L
      from.inputStream.use { input ->
        while (true) {
          val n = input.read(part)
          if (n < 0) break
          digest.update(part, 0, n)
          out.write(part, 0, n)
          done += n
          if (all > 0) here.value = (done * 100 / all).toInt()
        }
      }
      session.fsync(out)
    }
    return digest.digest().joinToString("") { "%02x".format(it) }
  }
}

/** This release has no such file, or there is no such release. */
private class NotOut : IOException()

private fun <T> ask(url: String, read: (HttpURLConnection) -> T): T {
  val line = URL(url).openConnection() as HttpURLConnection
  line.connectTimeout = 15_000
  line.readTimeout = 30_000
  // Otherwise it names the phone's model.
  line.setRequestProperty("User-Agent", "chorus")
  try {
    val code = line.responseCode
    if (code == HttpURLConnection.HTTP_NOT_FOUND) throw NotOut()
    if (code != HttpURLConnection.HTTP_OK) throw IOException("GitHub answered $code")
    return read(line)
  } finally {
    line.disconnect()
  }
}

/** The checksum of `file` in a list as `sha256sum` writes it. */
internal fun sumOf(sums: String, file: String): String? =
  sums.lines().firstOrNull { it.substringAfter("  ", "") == file }?.substringBefore("  ")

/** What Android says of the installation: first that it wants to ask the person, then how it went. */
class Installed : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
      PackageInstaller.STATUS_PENDING_USER_ACTION ->
        IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
          ?.let { context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
      // Installed, or the person said no.
      PackageInstaller.STATUS_SUCCESS, PackageInstaller.STATUS_FAILURE_ABORTED -> Unit
      else -> {
        val why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "Android gave no reason"
        ChorusApp.model.said.value = "The update wasn’t installed: $why"
      }
    }
  }
}
