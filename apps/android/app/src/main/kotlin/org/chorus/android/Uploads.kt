package org.chorus.android

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.chorus.Chorus
import uniffi.chorus.Trouble
import uniffi.chorus.Uploaded
import uniffi.chorus.uploadPiece

/** A file of this phone, as another app lends it. */
data class Handed(val uri: Uri, val name: String, val size: Long)

enum class Way { WAITS, GOES, ADDED, BEFORE, FAILED }

/** A song on its way into the library. */
data class Sending(val id: Int, val song: Handed, val beside: List<Handed>, val at: Long = 0, val way: Way = Way.WAITS, val why: String? = null) {
  val going get() = way == Way.WAITS || way == Way.GOES
}

private val COMPANIONS = setOf("lrc", "elrc", "srt", "ttml", "txt", "cue", "log")

/** The songs among files called this, each with those that go beside it: they have its name. By their places. */
fun songsAmong(names: List<String>): List<Pair<Int, List<Int>>> {
  fun stem(name: String) = name.substringBeforeLast('.').lowercase()
  val (beside, songs) = names.indices.partition { names[it].substringAfterLast('.', "").lowercase() in COMPANIONS }
  return songs.sortedBy { names[it] }.map { s -> s to beside.filter { stem(names[it]) == stem(names[s]) } }
}

/** This phone's own music, sent one after another while the process lives; [UploadJob] keeps it alive. */
class Uploads(private val context: Context, private val scope: CoroutineScope, private val core: Chorus, private val say: (String) -> Unit) {
  private val _all = MutableStateFlow(emptyList<Sending>())
  /** Every song handed over since the list was cleared. */
  val all: StateFlow<List<Sending>> = _all
  private var last = 0
  private var work: Job? = null

  /** Send these files, chosen here or shared by another app. */
  fun add(uris: List<Uri>) {
    scope.launch(Dispatchers.IO) {
      val files = uris.mapNotNull { context.contentResolver.handed(it) }
      val songs = songsAmong(files.map { it.name })
      if (songs.isEmpty()) return@launch say("Nothing in there is a song.")
      synchronized(this@Uploads) {
        _all.update { old ->
          val left = if (old.any { it.going }) old else emptyList()
          left + songs.map { (song, beside) -> Sending(++last, files[song], beside.map { files[it] }) }
        }
      }
      say(if (songs.size == 1) "Uploading ${files[songs[0].first].name}" else "Uploading ${songs.size} songs")
      start()
    }
  }

  fun again() {
    _all.update { all -> all.map { if (it.way == Way.FAILED) it.copy(at = 0, way = Way.WAITS, why = null) else it } }
    start()
  }

  /** Stop those on their way. What is in the library stays. */
  fun stop() = _all.update { all -> all.filter { !it.going } }

  fun clear() = _all.update { all -> all.filter { it.going } }

  private fun start(): Unit = synchronized(this) {
    UploadJob.ask(context)
    if (work?.isActive == true) return@synchronized
    work = scope.launch(Dispatchers.IO) {
      try {
        core.resume()
      } catch (e: Trouble) {
        note("not ready to upload: ${e.said()}")
      }
      while (true) {
        val next = _all.value.find { it.way == Way.WAITS } ?: break
        change(next.id) { it.copy(way = Way.GOES) }
        send(next)
      }
    }.also { job -> job.invokeOnCompletion { if (_all.value.any { it.way == Way.WAITS }) start() } }
  }

  private fun change(id: Int, to: (Sending) -> Sending) = _all.update { all -> all.map { if (it.id == id) to(it) else it } }

  private suspend fun send(s: Sending) {
    val end = try {
      whole(s.song, null) { at ->
        change(s.id) { it.copy(at = at) }
        _all.value.any { it.id == s.id }
      }
    } catch (e: Trouble) {
      Uploaded.No(e.said())
    }
    when (end) {
      is Uploaded.Done -> {
        for (file in s.beside) try {
          whole(file, end.id) { true }
        } catch (e: Trouble) {
          // The song is there, which counts.
          note("${file.name} didn't come along: ${e.said()}")
        }
        change(s.id) { it.copy(at = s.song.size, way = if (end.before) Way.BEFORE else Way.ADDED) }
      }
      is Uploaded.No -> change(s.id) { it.copy(way = Way.FAILED, why = end.why) }
      // Stopped by the person.
      else -> Unit
    }
  }

  /** Send a file to its end; `null`: `goes`, told how far it is, said no. */
  private suspend fun whole(file: Handed, beside: Long?, goes: (Long) -> Boolean): Uploaded? {
    var begun = 0
    while (begun++ < BEGINS) {
      val end = try {
        val first = patient { core.beginUpload(file.name, file.size.toULong(), beside) }
        context.contentResolver.openInputStream(file.uri)?.use { pieces(it, first, goes) } ?: return LOST
      } catch (_: IOException) {
        return LOST
      } catch (_: SecurityException) {
        return LOST
      }
      if (end != Uploaded.Gone) return end.takeIf { it !is Uploaded.Going }
    }
    return Uploaded.No("The server forgot it again and again.")
  }

  private suspend fun pieces(from: InputStream, first: Uploaded, goes: (Long) -> Boolean): Uploaded {
    var now = first
    val piece = ByteArray(uploadPiece().toInt())
    while (true) {
      val on = now as? Uploaded.Going ?: return now
      if (!goes(on.at.toLong())) {
        try {
          core.giveUpUpload(on.id)
        } catch (e: Trouble) {
          note("an upload wasn't given up: ${e.said()}")
        }
        return on
      }
      val n = from.fill(piece)
      // Shorter than its owner said: it would never be whole.
      if (n == 0) return LOST
      val bytes = piece.copyOf(n)
      now = patient { core.sendUpload(on.id, on.at, bytes) }
    }
  }

  /** Ask again while the server can't be reached. */
  private suspend fun patient(ask: suspend () -> Uploaded): Uploaded {
    for (wait in WAITS) {
      try {
        return ask()
      } catch (e: Trouble) {
        note("an upload waits: ${e.said()}")
        delay(wait * 1000L)
      }
    }
    return ask()
  }

  private companion object {
    val WAITS = listOf(1, 2, 5, 10, 20, 30) + List(15) { 60 }
    const val BEGINS = 3
    val LOST = Uploaded.No("This phone can’t read the file any more.")
  }
}

/** As much as fits, unless the file ends; streams give less at once than they are asked for. */
private fun InputStream.fill(piece: ByteArray): Int {
  var n = 0
  while (n < piece.size) {
    val more = read(piece, n, piece.size - n)
    if (more < 0) break
    n += more
  }
  return n
}

/** What a file is called and how large it is; `null` when its app doesn't say. */
private fun ContentResolver.handed(uri: Uri): Handed? = try {
  val told = query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
    if (c.moveToFirst()) c.getString(0) to (if (c.isNull(1)) null else c.getLong(1)) else null
  }
  val name = told?.first ?: uri.lastPathSegment.orEmpty()
  val size = told?.second ?: openAssetFileDescriptor(uri, "r")?.use { it.length } ?: 0
  // Some apps leave the ending out, which says how a file is read.
  val ending = if ('.' in name) null else MimeTypeMap.getSingleton().getExtensionFromMimeType(getType(uri))
  if (size > 0) Handed(uri, if (ending == null) name else "$name.$ending", size) else null
} catch (e: IOException) {
  note("a file can't be read: $e")
  null
} catch (e: SecurityException) {
  note("a file isn't lent any more: $e")
  null
}
