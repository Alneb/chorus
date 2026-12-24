package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.MutableStateFlow

private const val KEPT = 8

private val LINK = Regex("https?://\\S+")

private val PLACE = Regex("(https?://|spotify:\\w+:\\S).*")

/** A web address or `spotify:track:…` in place of words: the server says what it leads to. */
fun isLink(words: String): Boolean = PLACE.matches(words.trim())

/** What to search for of a text another app shares: the link in it, or all of it on one line. */
fun shared(text: String): String = LINK.find(text)?.value ?: text.trim().replace(Regex("\\s+"), " ")

/** `words` put first in `list`; the same words written another way are there once, and a link says nothing to a reader.
 *  The web keeps them the same way. */
fun remembered(list: List<String>, words: String): List<String> {
  val now = words.trim()
  return if (now == "" || isLink(now)) list else (listOf(now) + list.filter { !it.equals(now, ignoreCase = true) }).take(KEPT)
}

/** What was searched for lately on this phone: only searches of which something was opened or played. Signing out forgets them. */
object Searched {
  private const val STORE = "searched"
  val words = MutableStateFlow(emptyList<String>())

  private fun store(context: Context) = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

  fun read(context: Context) {
    words.value = store(context).getString("words", null).orEmpty().split("\n").filter { it != "" }
  }

  fun keep(context: Context, search: String) = put(context, remembered(words.value, search))

  fun forget(context: Context) = put(context, emptyList())

  private fun put(context: Context, list: List<String>) {
    words.value = list
    store(context).edit { putString("words", list.joinToString("\n")) }
  }
}

/** The last searches, to do them again with one tap. */
@Composable
fun SearchedLately(search: (String) -> Unit) {
  val context = LocalContext.current
  val words by Searched.words.collectAsStateWithLifecycle()
  if (words.isEmpty()) return
  Column {
    Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
      Text("Searched lately", Modifier.weight(1f).semantics { heading() }, style = Type.heading)
      Press(Glyph.CLOSE, "Forget these searches", { Searched.forget(context) }, size = 18.dp, tint = LocalColours.current.soft)
    }
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = GUTTER), Arrangement.spacedBy(8.dp)) {
      for (w in words) Quiet(w) { search(w) }
    }
  }
}
