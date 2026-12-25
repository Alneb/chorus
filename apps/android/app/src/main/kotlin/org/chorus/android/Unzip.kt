package org.chorus.android

import android.annotation.SuppressLint
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipInputStream

/** A file taken out of an archive. It lies under a number: what the archive calls it is only told. */
data class Unpacked(val folder: String, val name: String, val file: File)

/** The disk keeps this much for everything else. */
private const val SPARE = 500L * 1024 * 1024

/** What is free as it is. What Android could free besides are caches, and what is unpacked lies in one. */
@SuppressLint("UsableSpace")
private fun free(folder: File) = folder.usableSpace - SPARE

/** The files of a ZIP archive that may be sent, put into the folder [into]. Throws when it can't be read or doesn't fit. */
fun unzipped(from: InputStream, into: File, room: () -> Long = { free(into) }): List<Unpacked> {
  if (!into.isDirectory && !into.mkdirs()) throw IOException("no folder for an archive")
  val all = mutableListOf<Unpacked>()
  ZipInputStream(from.buffered()).use { zip ->
    while (true) {
      val entry = zip.nextEntry ?: break
      val path = entry.name.split('/', '\\')
      val name = path.last()
      val hidden = path[0] == "__MACOSX" || path.any { it.startsWith(".") }
      if (name.isEmpty() || hidden || kindOf(name) == null) continue
      val file = File(into, all.size.toString())
      file.outputStream().use { zip.pour(it, room) }
      all += Unpacked(path.dropLast(1).joinToString("/"), name, file)
    }
  }
  return all
}

/** An archive may hold far more than it is large, so the room is looked at while it is written. */
private fun InputStream.pour(to: OutputStream, room: () -> Long) {
  val some = ByteArray(1024 * 1024)
  while (true) {
    val n = read(some)
    if (n < 0) return
    if (room() < n) throw NoRoom()
    to.write(some, 0, n)
  }
}

class NoRoom : IOException("no room to unpack an archive")
