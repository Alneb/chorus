package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.MutableStateFlow
import sh.calvin.reorderable.ReorderableItem
import sh.calvin.reorderable.rememberReorderableLazyListState

/** What the home page can show. Its names are kept on the phone. */
enum class Shelf(val says: String) {
  RECENT("Played lately"),
  OFTEN("Most played this month"),
  WEEK("Your week"),
  MONTH("This month’s albums"),
  MISSED("Not heard for a while"),
  NEWEST("Newly added"),
  RANDOM("Picked at random"),
}

/** The home page's shelves in their order, and those put away. */
@Immutable
data class Shelves(val order: List<Shelf> = Shelf.entries, val away: Set<Shelf> = emptySet()) {
  fun shown(): List<Shelf> = order.filter { it !in away }

  /** "RECENT,-WEEK,…": a minus for one put away. */
  fun text(): String = order.joinToString(",") { if (it in away) "-${it.name}" else it.name }

  companion object {
    private const val STORE = "home"
    val chosen = MutableStateFlow(Shelves())

    /** A shelf the text doesn't know is newer than it: it goes last, in sight. */
    fun of(text: String): Shelves {
      val said = text.split(",").mapNotNull { word -> Shelf.entries.find { it.name == word.removePrefix("-") }?.let { it to word.startsWith("-") } }.distinctBy { it.first }
      return Shelves(said.map { it.first } + (Shelf.entries - said.map { it.first }.toSet()), said.filter { it.second }.map { it.first }.toSet())
    }

    fun read(context: Context) {
      chosen.value = of(context.getSharedPreferences(STORE, Context.MODE_PRIVATE).getString("shelves", null).orEmpty())
    }

    fun choose(context: Context, shelves: Shelves) {
      chosen.value = shelves
      context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit { putString("shelves", shelves.text()) }
    }
  }
}

/** The home page's shelves: dragged into another order by their handles, and put away by their switches. */
@Composable
fun ShelvesScreen() {
  val context = LocalContext.current
  val shelves by Shelves.chosen.collectAsStateWithLifecycle()
  val list = rememberLazyListState()
  val order = rememberReorderableLazyListState(list) { from, to ->
    // The page's name is the first row.
    val now = Shelves.chosen.value
    val place = (to.index - 1).coerceIn(now.order.indices)
    Shelves.choose(context, now.copy(order = now.order.toMutableList().apply { add(place, removeAt(from.index - 1)) }))
  }
  LazyColumn(Modifier.fillMaxSize(), list) {
    item("head") { Top("Home page") }
    items(shelves.order, { it.name }) { shelf ->
      ReorderableItem(order, shelf.name) {
        val on = shelf !in shelves.away
        fun step(by: Int): (() -> Unit)? = shelves.order.stepped(shelves.order.indexOf(shelf), by)?.let { { Shelves.choose(context, shelves.copy(order = it)) } }
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(end = GUTTER), verticalAlignment = Alignment.CenterVertically) {
          Box(Modifier.size(52.dp).draggableHandle(), Alignment.Center) { Drawn(Glyph.GRIP, "Drag to move ${shelf.says}", tint = LocalColours.current.soft) }
          Row(
            Modifier.weight(1f).moves(step(-1), step(1)).toggleable(on, role = Role.Switch) { Shelves.choose(context, shelves.copy(away = if (it) shelves.away - shelf else shelves.away + shelf)) },
            verticalAlignment = Alignment.CenterVertically,
          ) {
            Text(shelf.says, Modifier.weight(1f), style = Type.strong)
            Switch(on, null)
          }
        }
      }
    }
  }
}
