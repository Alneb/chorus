package org.chorus.android

import java.io.File
import java.io.IOException
import java.net.URLDecoder
import java.net.URLEncoder

/** A file that waits to be sent, as it is written down: where it is, what it is called, its bytes. */
data class Noted(val uri: String, val name: String, val size: Long)

private fun code(text: String) = URLEncoder.encode(text, "UTF-8")

/** A line for each song: the song, then what goes beside it. */
fun written(songs: List<List<Noted>>) = songs.joinToString("\n") { files ->
  files.joinToString(" ") { "${code(it.uri)} ${code(it.name)} ${it.size}" }
}

/** What [written] wrote; a line that was cut off is left out. */
fun readBack(text: String): List<List<Noted>> = text.lines().mapNotNull { line ->
  val files = line.split(' ').chunked(3).map { part ->
    val size = part.getOrNull(2)?.toLongOrNull() ?: return@mapNotNull null
    Noted(URLDecoder.decode(part[0], "UTF-8"), URLDecoder.decode(part[1], "UTF-8"), size)
  }
  files.ifEmpty { null }
}

/** The songs still to be sent, so that they go on after Android ended the app. */
class Waiting(private val file: File) {
  fun read(): List<List<Noted>> = try {
    if (file.exists()) readBack(file.readText()) else emptyList()
  } catch (e: IOException) {
    note("the uploads that waited can't be read: $e")
    emptyList()
  } catch (e: IllegalArgumentException) {
    note("the uploads that waited make no sense: $e")
    emptyList()
  }

  fun write(songs: List<List<Noted>>) = try {
    // Whole or not at all.
    val new = File(file.path + ".new")
    new.writeText(written(songs))
    if (!new.renameTo(file)) note("the uploads that wait can't be kept")
    Unit
  } catch (e: IOException) {
    note("the uploads that wait can't be kept: $e")
  }
}
