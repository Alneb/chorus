package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.WhatsNew

private const val TOLD = "news told"

/** What is new, once after an update; for who sees chorus for the first time, what it is. It waits until the server has
 *  said who this is, so nobody is told of what they can't use. */
@Composable
fun NewsOnce() {
  val model = LocalModel.current
  val who by model.who.collectAsStateWithLifecycle()
  val kept = LocalContext.current.getSharedPreferences("alerts", Context.MODE_PRIVATE)
  var news by remember { mutableStateOf<WhatsNew?>(null) }
  LaunchedEffect(who) { news = who?.let { model.core.whatsNew(kept.getString(TOLD, null), it.adds) } }
  news?.let { told ->
    NewsSheet(told) {
      kept.edit { putString(TOLD, told.version) }
      news = null
    }
  }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewsSheet(news: WhatsNew, close: () -> Unit) =
  ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = LocalColours.current.panel, contentColor = LocalColours.current.ink) {
    val text = rememberScrollState()
    Column(Modifier.navigationBarsPadding().padding(start = GUTTER, end = GUTTER, bottom = 16.dp), Arrangement.spacedBy(16.dp)) {
      Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Mark(30.dp)
        Text(news.title, style = Type.heading)
      }
      Column(Modifier.weight(1f, fill = false).verticalScroll(text), Arrangement.spacedBy(if (LocalTv.current) 10.dp else 16.dp)) {
        Text(news.lead, color = LocalColours.current.soft)
        for (item in news.items) Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
          Drawn(Glyph.entries.find { it.name.equals(item.icon, ignoreCase = true) } ?: Glyph.MIX, null, size = 22.dp, tint = LocalColours.current.accent)
          Column(Modifier.weight(1f)) {
            Text(item.title, style = Type.strong)
            Text(item.text, style = Type.small, color = LocalColours.current.soft)
          }
        }
      }
      // In sight however long the text is.
      Box(Modifier.moves(text).begins()) { Fill("Start listening", Modifier.fillMaxWidth(), onClick = close) }
    }
  }
