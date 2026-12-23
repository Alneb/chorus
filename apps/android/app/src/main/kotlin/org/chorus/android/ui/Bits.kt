package org.chorus.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Change
import uniffi.chorus.Trouble

/** A page's name, and the way back. `back`: what it does first. */
@Composable
fun Top(title: String, back: () -> Unit = LocalNav.current::back) {
  Row(Modifier.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Press(Glyph.BACK, "Back", back)
    Text(title, style = Type.title)
  }
}

/** One soft line where a list would be: that it is empty, or what it waits for. */
@Composable
fun Soft(says: String) = Text(says, Modifier.padding(GUTTER), color = LocalColours.current.soft)

/** Something the page is about, asked of the server: the page itself once it came, else why not. Kept under the name
 *  `keep`, it is there at once the next time. */
@Composable
fun <T : Any> Answered(ask: suspend () -> T, wait: String, keep: String? = null, page: @Composable (T, again: () -> Unit) -> Unit) {
  val answers = LocalModel.current.answers
  var got by remember { mutableStateOf<T?>(keep?.let { answers.of<T>(it) }) }
  var why by remember { mutableStateOf<String?>(null) }
  var turn by remember { mutableIntStateOf(0) }
  LaunchedEffect(turn) {
    try {
      why = null
      val answer = ask()
      got = answer
      if (keep != null) answers.keep(keep, answer)
    } catch (e: Trouble) {
      why = e.said()
    }
  }
  val shown = got
  val problem = why
  when {
    shown != null -> page(shown) { turn++ }
    problem != null -> Message("The server didn’t answer", problem, "Try again") { turn++ }
    else -> Soft(wait)
  }
}

/** Asked of the server once a page: until (or unless) it answers, `nothing`; or what it said the last time, kept under
 *  the name `keep`. */
@Composable
fun <T> asked(key: Any?, nothing: T, keep: String? = null, ask: suspend () -> T): T {
  val answers = LocalModel.current.answers
  val before = remember { keep?.let { answers.of<T>(it) } ?: nothing }
  val got by produceState(before, key) {
    try {
      val answer = ask()
      value = answer
      if (keep != null) answers.keep(keep, answer.takeIf { it != nothing })
    } catch (e: Trouble) {
      note("not told: ${e.said()}")
    }
  }
  return got
}

/** A setting of several choices: what it is now, and a tap away the others. */
@Composable
fun Choose(title: String, all: List<String>, now: Int, choose: (Int) -> Unit) {
  val menus = LocalMenus.current
  Entry(title, all.getOrElse(now) { "" }, { menus.pick(title, all, now, choose) })
}

/** The way to another page. */
@Composable
fun Goes(title: String, note: String = "", go: () -> Unit) =
  Entry(title, note, go) { Drawn(Glyph.FORTH, null, size = 18.dp, tint = LocalColours.current.soft) }

@Composable
private fun Entry(title: String, note: String, act: () -> Unit, end: @Composable () -> Unit = {}) {
  Row(
    Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = act).heightIn(min = 48.dp).padding(vertical = 8.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f)) {
      Text(title, style = Type.strong)
      if (note != "") Text(note, style = Type.small, color = LocalColours.current.soft)
    }
    end()
  }
}

/** A choice of one, all of them in sight: for a few short ones. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Pick(title: String, all: List<String>, now: Int, choose: (Int) -> Unit) {
  Column(Modifier.padding(top = 10.dp), Arrangement.spacedBy(8.dp)) {
    if (title != "") Text(title, style = Type.strong)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      all.forEachIndexed { i, says -> Quiet(says, on = i == now) { if (i != now) choose(i) } }
    }
  }
}

@Composable
fun Toggle(title: String, note: String, on: Boolean, flip: (Boolean) -> Unit) {
  Row(
    Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = flip).padding(vertical = 8.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f)) {
      Text(title, style = Type.strong)
      if (note != "") Text(note, style = Type.small, color = LocalColours.current.soft)
    }
    Switch(on, null)
  }
}

/** A change that was made, and the way to take it back. */
@Composable
fun ChangeLine(change: Change, undo: () -> Unit) {
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = 8.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
      Text(change.text, color = if (change.stands) LocalColours.current.ink else LocalColours.current.soft)
      Text(ago(System.currentTimeMillis() - change.atMs), style = Type.small, color = LocalColours.current.soft)
    }
    if (change.stands) Text("Undo", Modifier.clickable(role = Role.Button, onClick = undo).padding(12.dp), style = Type.strong, color = LocalColours.current.accent)
  }
}
