package org.chorus.android

import android.app.Activity
import android.content.ComponentName
import android.media.browse.MediaBrowser
import android.media.session.MediaController
import android.os.Bundle
import android.widget.ArrayAdapter
import android.widget.ListView

/** What a car sees of the library, over the same connection a car uses: plain rows for walk/walk.py. */
class CarActivity : Activity() {
  private lateinit var browser: MediaBrowser
  private lateinit var list: ListView
  private var open: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    list = ListView(this).apply { fitsSystemWindows = true }
    setContentView(list)
    val service = ComponentName(this, PlaybackService::class.java)
    browser = MediaBrowser(this, service, object : MediaBrowser.ConnectionCallback() {
      override fun onConnected() = show(browser.root)
    }, null)
    browser.connect()
  }

  private fun show(key: String) {
    open?.let(browser::unsubscribe)
    open = key
    browser.subscribe(key, object : MediaBrowser.SubscriptionCallback() {
      override fun onChildrenLoaded(parentId: String, children: List<MediaBrowser.MediaItem>) {
        list.adapter = ArrayAdapter(this@CarActivity, android.R.layout.simple_list_item_1, children.map { it.description.title })
        list.setOnItemClickListener { _, _, at, _ ->
          val id = children[at].mediaId ?: return@setOnItemClickListener
          if (children[at].isBrowsable) show(id) else MediaController(this@CarActivity, browser.sessionToken).transportControls.playFromMediaId(id, null)
        }
      }
    })
  }

  override fun onDestroy() {
    browser.disconnect()
    super.onDestroy()
  }
}
