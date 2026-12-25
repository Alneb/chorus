package org.chorus.android

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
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

private val SONGS = setOf("flac", "mp3", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "aif", "aiff", "wv", "ape", "mpc", "spx")
private val COMPANIONS = setOf("lrc", "elrc", "srt", "ttml", "txt", "cue", "log")
private val PICTURES = setOf("jpg", "jpeg", "png")
/** What a cover is called, the best first. */
private val COVERS = listOf("cover", "folder", "front", "album")

enum class Kind { SONG, COMPANION, PICTURE }

private fun stem(name: String) = name.substringBeforeLast('.').lowercase()

private fun endingOf(name: String) = name.substringAfterLast('.', "").lowercase()

/** What a file is by its ending; `null`: nothing a library takes. */
fun kindOf(name: String): Kind? = when (endingOf(name)) {
  in SONGS -> Kind.SONG
  in COMPANIONS -> Kind.COMPANION
  in PICTURES -> Kind.PICTURE
  else -> null
}

/** The songs among files called this, each with those that go beside it: they have its name. By their places. */
fun songsAmong(names: List<String>): List<Pair<Int, List<Int>>> {
  val (beside, songs) = names.indices.partition { kindOf(names[it]) == Kind.COMPANION }
  return songs.sortedBy { names[it] }.map { s -> s to beside.filter { stem(names[it]) == stem(names[s]) } }
}

/** The same for a folder, which is one album: its first song also takes the rip's log and the cover. */
fun albumAmong(names: List<String>): List<Pair<Int, List<Int>>> {
  val pictures = names.indices.filter { kindOf(names[it]) == Kind.PICTURE }
  val cover = COVERS.firstNotNullOfOrNull { c -> pictures.find { stem(names[it]) == c } } ?: pictures.singleOrNull()
  val rest = names.indices - pictures.toSet()
  val songs = songsAmong(rest.map { names[it] }).map { (song, beside) -> rest[song] to beside.map { rest[it] } }
  val (first, own) = songs.firstOrNull() ?: return emptyList()
  val logs = rest.filter { endingOf(names[it]) == "log" && it !in songs.flatMap { s -> s.second } }
  return listOf(first to own + logs + listOfNotNull(cover)) + songs.drop(1)
}

/** The songs of one folder, each with what goes beside it. What is of no use to a library is left out. */
private fun albumOf(folder: List<Handed>): List<Pair<Handed, List<Handed>>> {
  val files = folder.filter { kindOf(it.name) != null }
  return albumAmong(files.map { it.name }).map { (song, beside) -> files[song] to beside.map { files[it] } }
}

/** This phone's own music, sent one after another while the process lives; [UploadJob] keeps it alive. */
class Uploads(private val context: Context, private val scope: CoroutineScope, private val core: Chorus, private val say: (String) -> Unit) {
  private val _all = MutableStateFlow(emptyList<Sending>())
  /** Every song handed over since the list was cleared. */
  val all: StateFlow<List<Sending>> = _all
  private var last = 0
  /** Where archives are unpacked, each in a folder of its own until its songs are sent. */
  private val unpacked = File(context.cacheDir, "uploads")
  /** Those just being unpacked. */
  private val opening = mutableSetOf<File>()
  private var work: Job? = null

  /** Send these files, chosen here or shared by another app. */
  fun add(uris: List<Uri>) {
    scope.launch(Dispatchers.IO) {
      val (archives, files) = uris.mapNotNull { context.contentResolver.handed(it) }.partition { endingOf(it.name) == "zip" }
      if (files.isNotEmpty() || archives.isEmpty()) put(songsAmong(files.map { it.name }).map { (song, beside) -> files[song] to beside.map { files[it] } })
      for (archive in archives) open(archive)
    }
  }

  /** Send the music of a folder chosen here, with all the folders in it: each is an album. */
  fun addFolder(tree: Uri) {
    scope.launch(Dispatchers.IO) {
      say("Reading the folder…")
      val folders = try {
        context.contentResolver.folders(tree)
      } catch (e: RuntimeException) {
        // A provider of files is another app, which throws what it likes.
        note("a folder can't be read: $e")
        return@launch say("This phone can’t read that folder.")
      }
      val (archives, files) = folders.flatten().partition { endingOf(it.name) == "zip" }
      if (files.isNotEmpty() || archives.isEmpty()) put(folders.flatMap { albumOf(it) })
      for (archive in archives) open(archive)
    }
  }

  private fun put(songs: List<Pair<Handed, List<Handed>>>) {
    if (songs.isEmpty()) return say("Nothing in there is a song.")
    synchronized(this) {
      _all.update { old ->
        val left = if (old.any { it.going }) old else emptyList()
        left + songs.map { (song, beside) -> Sending(++last, song, beside) }
      }
    }
    say(if (songs.size == 1) "Uploading ${songs[0].first.name}" else "Uploading ${songs.size} songs")
    start()
  }

  /** Unpack an archive and send what is in it. */
  private fun open(archive: Handed) {
    val folder = File(unpacked, System.nanoTime().toString())
    synchronized(opening) { opening += folder }
    say("Opening ${archive.name}…")
    try {
      val from = context.contentResolver.openInputStream(archive.uri) ?: return say("This phone can’t read ${archive.name}.")
      val albums = unzipped(from, folder).filter { it.file.length() > 0 }.groupBy { it.folder }.values
      put(albums.flatMap { files -> albumOf(files.map { Handed(Uri.fromFile(it.file), it.name, it.file.length()) }) })
    } catch (_: NoRoom) {
      say("There is no room on this phone to unpack ${archive.name}.")
    } catch (e: IOException) {
      note("an archive can't be read: $e")
      say("${archive.name} is damaged or can’t be read.")
    } catch (e: SecurityException) {
      note("an archive isn't lent any more: $e")
      say("This phone can’t read ${archive.name}.")
    } finally {
      synchronized(opening) { opening -= folder }
      tidy()
    }
  }

  /** Remove what was unpacked and is sent, or was left by a process that ended. A song that failed may be sent again. */
  private fun tidy() = synchronized(opening) {
    val needed = _all.value.filter { it.going || it.way == Way.FAILED }.mapNotNull { it.song.uri.path?.let { path -> File(path) }?.parentFile }
    for (folder in unpacked.listFiles().orEmpty()) if (folder !in needed && folder !in opening) folder.deleteRecursively()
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
      tidy()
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
