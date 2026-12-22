package org.chorus.android

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.core.graphics.scale

/** Covers small enough to hand to the system (they go through a 1 MB parcel). Asked on the main thread only. */
object Pictures {
  /** The longest side, in pixels. */
  private const val EDGE = 320

  private var drawn: Pair<String, Bitmap>? = null

  fun small(path: String?): Bitmap? {
    if (path == null) return null
    drawn?.let { if (it.first == path) return it.second }
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, size)
    val options = BitmapFactory.Options()
    options.inSampleSize = Integer.highestOneBit(maxOf(1, maxOf(size.outWidth, size.outHeight) / EDGE))
    val whole = BitmapFactory.decodeFile(path, options) ?: return null
    val edge = maxOf(whole.width, whole.height)
    val bitmap = if (edge <= EDGE) whole else whole.scale(maxOf(1, whole.width * EDGE / edge), maxOf(1, whole.height * EDGE / edge))
    drawn = path to bitmap
    return bitmap
  }
}
