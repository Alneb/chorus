package org.chorus.android

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document

private val ASKED = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_SIZE, Document.COLUMN_MIME_TYPE)

/**
 * The files in a folder the person chose and in those within it, by folder. Hidden and empty ones are left out, and so is
 * `not`, a folder within it by its path in the phone's own storage.
 */
fun ContentResolver.folders(tree: Uri, not: String?): List<List<Handed>> {
  val leftOut = not?.takeIf { tree.authority == "com.android.externalstorage.documents" }?.let { "primary:$it" }
  val left = ArrayDeque(listOf(DocumentsContract.getTreeDocumentId(tree)))
  val all = mutableListOf<List<Handed>>()
  while (true) {
    val folder = left.removeFirstOrNull() ?: return all
    val files = mutableListOf<Handed>()
    query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, folder), ASKED, null, null, null)?.use { c ->
      while (c.moveToNext()) {
        val (id, name) = c.getString(0) to c.getString(1).orEmpty()
        val size = if (c.isNull(2)) 0 else c.getLong(2)
        if (name.startsWith(".") || id == leftOut) continue
        if (c.getString(3) == Document.MIME_TYPE_DIR) left += id
        else if (size > 0) files += Handed(DocumentsContract.buildDocumentUriUsingTree(tree, id), name, size)
      }
    }
    if (files.isNotEmpty()) all += files
  }
}
