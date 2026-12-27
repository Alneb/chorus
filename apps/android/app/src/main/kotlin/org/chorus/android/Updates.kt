package org.chorus.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import androidx.core.app.PendingIntentCompat
import androidx.core.content.IntentCompat
import androidx.core.content.edit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import uniffi.chorus.newerThan

private const val RELEASES = "https://github.com/Alneb/chorus/releases"
private const val APK = "chorus-kotlin.apk"

private const val LATEST = "latest release"
private const val LOOKED = "looked for a release"
private const val DAY_MS = 24 * 60 * 60 * 1000L

/** A release newer than this app. `there`: the server has it already. */
data class Newer(val version: String, val there: Boolean)

/** Newer releases of the app: GitHub is asked once a day which is the latest. Android lets in only an app signed with
 *  the same key as this one. */
class Updates(private val context: Context) {
  private val kept = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

  val newer = MutableStateFlow<Newer?>(null)

  /** Look for a release newer than this app. `server`: the server's, when that is newer. GitHub away changes nothing. */
  suspend fun look(server: String?) {
    val now = System.currentTimeMillis()
    // A clock set back would keep it from asking for ever.
    if (now - kept.getLong(LOOKED, 0) !in 0 until DAY_MS) {
      try {
        val version = withContext(Dispatchers.IO) { latest() }
        kept.edit { putString(LATEST, version).putLong(LOOKED, now) }
      } catch (_: IOException) {
        // The next time the server is asked too.
      }
    }
    val published = kept.getString(LATEST, null)?.let { newerThan(it, BuildConfig.VERSION_NAME) }
    val version = if (server == null || published == null) published ?: server else newerThan(published, server) ?: server
    newer.value = version?.let { Newer(it, it == server) }
  }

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
      "This $DEVICE doesn’t let chorus install its update."
    } finally {
      here.value = null
    }
  }

  /** Releases are tagged `1.0.0`; those before had a v. */
  private fun fetch(version: String) = try {
    fetchFrom("$RELEASES/download/$version")
  } catch (_: NotOut) {
    fetchFrom("$RELEASES/download/v$version")
  }

  private fun fetchFrom(release: String) {
    val sums = ask("$release/SHA256SUMS") { it.inputStream.reader().readText() }
    val sum = sumOf(sums, APK) ?: throw NotOut()
    ask("$release/$APK") { install(it, sum) }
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

/** The version of the latest release: its address says where that one is. */
private fun latest(): String = ask("$RELEASES/latest", HttpURLConnection.HTTP_MOVED_TEMP) {
  versionAt(it.getHeaderField("Location").orEmpty()) ?: throw IOException("GitHub names no release")
}

/** The version in a release's address, tagged with a v or without. */
internal fun versionAt(address: String): String? =
  address.substringAfter("/releases/tag/", "").removePrefix("v").takeIf { Regex("""\d+(\.\d+)+""").matches(it) }

private fun <T> ask(url: String, good: Int = HttpURLConnection.HTTP_OK, read: (HttpURLConnection) -> T): T {
  val line = URL(url).openConnection() as HttpURLConnection
  line.instanceFollowRedirects = good == HttpURLConnection.HTTP_OK
  line.connectTimeout = 15_000
  line.readTimeout = 30_000
  // Otherwise it names the phone's model.
  line.setRequestProperty("User-Agent", "chorus")
  try {
    val code = line.responseCode
    if (code == HttpURLConnection.HTTP_NOT_FOUND) throw NotOut()
    if (code != good) throw IOException("GitHub answered $code")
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
