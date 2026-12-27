package org.chorus.android

import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.memory.MemoryCache
import coil3.request.crossfade
import org.chorus.android.ui.CoverFetcher
import org.chorus.android.ui.CoverKeyer
import org.chorus.android.ui.Looks
import org.chorus.android.ui.Searched
import org.chorus.android.ui.Shelves
import org.chorus.android.ui.onTv

/** The process: the core and what the screens follow live as long as it does. */
class ChorusApp : Application(), SingletonImageLoader.Factory {
  override fun onCreate() {
    super.onCreate()
    if (onTv(this)) DEVICE = "TV"
    Vm.ready(this)
    Looks.read(this)
    Shelves.read(this)
    Searched.read(this)
    model = Model(this)
    watchForCrashes(this, model.core) { model.failed("chorus stopped by itself the last time.") }
  }

  override fun newImageLoader(context: PlatformContext): ImageLoader =
    ImageLoader.Builder(context)
      .components {
        add(CoverKeyer)
        add(CoverFetcher.Factory)
      }
      .memoryCache { MemoryCache.Builder().maxSizePercent(context, 0.2).build() }
      // The core keeps the files.
      .diskCache(null)
      .crossfade(120)
      .build()

  companion object {
    @SuppressLint("StaticFieldLeak") // It holds the application, which lives as long.
    lateinit var model: Model
      private set
  }
}

/** The Rust library, loaded before UniFFI's Kotlin asks for it. */
object Vm {
  init {
    System.loadLibrary("chorus_android")
  }

  /** Once: the sound output asks Android's audio settings through this context (core/src/vm.rs). */
  @JvmStatic external fun ready(context: Context)
}
