package org.chorus.android

import android.content.BroadcastReceiver
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.database.Cursor
import android.media.MediaDescription
import android.media.browse.MediaBrowser.MediaItem
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.Process
import android.view.KeyEvent
import androidx.core.content.IntentCompat
import kotlinx.coroutines.runBlocking
import uniffi.chorus.CarRow
import java.io.File
import java.io.FileNotFoundException

/** A row of the core's (core/src/car.rs) as Android's media browsers take it; `readers`, by package, may read its cover. */
fun item(context: Context, row: CarRow, readers: Set<String>): MediaItem {
  val description = MediaDescription.Builder().setMediaId(row.key).setTitle(row.title)
  if (row.sub.isNotEmpty()) description.setSubtitle(row.sub)
  row.cover?.let { name ->
    val cover = CoverFiles.of(context, name)
    for (reader in readers) context.grantUriPermission(reader, cover, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    description.setIconUri(cover)
  }
  return MediaItem(description.build(), if (row.opens) MediaItem.FLAG_BROWSABLE else MediaItem.FLAG_PLAYABLE)
}

/** Who may look through the library: this app, and what came with the phone (its lock screen, Android Auto, Bluetooth). */
fun mayBrowse(context: Context, name: String, uid: Int): Boolean {
  if (uid == Process.myUid() || uid == Process.SYSTEM_UID) return true
  val packages = context.packageManager
  if (packages.getPackagesForUid(uid)?.contains(name) != true) return false
  return try {
    packages.getApplicationInfo(name, 0).flags and ApplicationInfo.FLAG_SYSTEM != 0
  } catch (_: PackageManager.NameNotFoundException) {
    false
  }
}

/** Covers for those who were shown a row with one: each address is granted to them, nobody else can read it. */
class CoverFiles : ContentProvider() {
  override fun onCreate() = true

  override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
    val name = uri.lastPathSegment.orEmpty()
    // Addresses are for the app's own screens.
    if (mode != "r" || name.startsWith("/") || name.startsWith("http")) throw FileNotFoundException(uri.toString())
    // On one of the binder's threads, which may wait.
    val path = runBlocking {
      ChorusApp.model.ready()
      ChorusApp.model.core.cover(name, EDGE)
    } ?: throw FileNotFoundException(uri.toString())
    return ParcelFileDescriptor.open(File(path), ParcelFileDescriptor.MODE_READ_ONLY)
  }

  override fun getType(uri: Uri) = "image/*"
  override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?): Cursor? = null
  override fun insert(uri: Uri, values: ContentValues?): Uri? = null
  override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0
  override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0

  companion object {
    private const val EDGE = 256u

    /** An artist's name for a cover has a slash of its own: it stays one segment. */
    fun of(context: Context, name: String): Uri =
      Uri.Builder().scheme("content").authority("${context.packageName}.covers").appendPath(name).build()
  }
}

/** Play on a headset or in a car, after the app has gone: Android remembers who played last. */
class ButtonReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action != Intent.ACTION_MEDIA_BUTTON) return
    val key = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_KEY_EVENT, KeyEvent::class.java) ?: return
    if (key.action == KeyEvent.ACTION_DOWN && key.keyCode in PLAY) PlaybackService.carryOn(context)
  }

  private companion object {
    val PLAY = setOf(KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK)
  }
}
