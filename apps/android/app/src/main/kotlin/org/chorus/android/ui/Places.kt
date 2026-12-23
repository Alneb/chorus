package org.chorus.android.ui

import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * The place in a list whose parts come one after another, some of them from the server. Come back to while a part is
 * missing, a plain list takes the row that stands at the old number then, or its end, and stays there; this one goes
 * back to its place once it is as long as it was, unless a finger has moved it meanwhile.
 */
@Composable
fun rememberPlace(): LazyListState {
  val list = rememberLazyListState()
  // The row, how far it was scrolled, and how many there were.
  val left = rememberSaveable(saver = Saver<List<Int>, List<Int>>(
    save = { listOf(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset, list.layoutInfo.totalItemsCount) },
    restore = { it },
  )) { emptyList() }
  LaunchedEffect(list) {
    if (left.size < 3 || left[0] == 0) return@LaunchedEffect
    coroutineScope {
      val back = launch {
        // Whole from the start, it stands right already.
        if (snapshotFlow { list.layoutInfo.totalItemsCount }.first { it > 0 } >= left[2]) return@launch
        snapshotFlow { list.layoutInfo.totalItemsCount }.first { it >= left[2] }
        list.scrollToItem(left[0], left[1])
      }
      list.interactionSource.interactions.first { it is DragInteraction.Start }
      back.cancel()
    }
  }
  return list
}
