package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Change
import uniffi.chorus.Trouble

/** A page's name, and the way back. `back`: what it does first. */
@Composable
fun Top(title: String, back: () -> Unit = LocalNav.current::back) {
  val tv = LocalTv.current
  Row(Modifier.padding(start = if (tv) GUTTER else 4.dp, end = GUTTER, top = if (tv) 18.dp else 0.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    if (!tv) Press(Glyph.BACK, "Back", back)
    Text(title, Modifier.semantics { heading() }, style = Type.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
  }
}

/** One soft line where a list would be: that it is empty, or what it waits for. */
@Composable
fun Soft(says: String) = Text(says, Modifier.padding(GUTTER), color = LocalColours.current.soft)

/** Over numbers read earlier that can't be read again now: that they are old, and why. */
@Composable
fun Earlier(why: String, again: () -> Unit) = Row(
  Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
  Text("Read earlier. $why", Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
  Quiet("Try again", onClick = again)
}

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
    problem != null -> Message("This didn’t load", problem, "Try again") { turn++ }
    else -> Soft(wait)
  }
}

/** Asked of the server once a page: until (or unless) it answers, `nothing`; or what it said the last time, kept under
 *  the name `keep`. `silent` hears why there is no answer, and `null` once there is one. */
@Composable
fun <T> asked(key: Any?, nothing: T, keep: String? = null, silent: (String?) -> Unit = {}, ask: suspend () -> T): T {
  val answers = LocalModel.current.answers
  val before = remember { keep?.let { answers.of<T>(it) } ?: nothing }
  val got by produceState(before, key) {
    try {
      val answer = ask()
      value = answer
      silent(null)
      if (keep != null) answers.keep(keep, answer.takeIf { it != nothing })
    } catch (e: Trouble) {
      note("not told: ${e.said()}")
      silent(e.said())
    }
  }
  return got
}

/** What belongs together, under its name: one ground in the Sheet layout, under a line in Lines. */
@Composable
fun Subject(title: String, note: String = "", content: @Composable ColumnScope.() -> Unit) {
  val colours = LocalColours.current
  val lines = LocalLooks.current.frame == Frame.LINES
  Column(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, top = 24.dp)) {
    Text(title, Modifier.semantics { heading() }, style = Type.heading)
    if (note != "") Text(note, style = Type.small, color = colours.soft)
    if (lines) Box(Modifier.padding(top = 8.dp).fillMaxWidth().height(1.dp).background(colours.line))
    Column(
      if (lines) Modifier.fillMaxWidth()
      else Modifier.padding(top = 10.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colours.hover).padding(horizontal = 14.dp, vertical = 4.dp),
      content = content,
    )
  }
}

/** A setting of several choices: what it is now, and a tap away the others. */
@Composable
fun Choose(title: String, all: List<String>, now: Int, note: String = "", choose: (Int) -> Unit) {
  val menus = LocalMenus.current
  Entry(title, note, all.getOrElse(now) { "" }, { menus.pick(title, all, now, choose, note) })
}

/** The way to another page, or to more choices. `now`: how things stand there. */
@Composable
fun Goes(title: String, note: String = "", now: String = "", go: () -> Unit) =
  Entry(title, note, now, go) { Drawn(Glyph.FORTH, null, size = 18.dp, tint = LocalColours.current.soft) }

/** Something done here and now: no way to another page, so without the arrow. */
@Composable
fun Does(title: String, act: () -> Unit) = Entry(title, "", "", act)

/** A setting's name, under it what it means where the name isn't enough, and at the end what it is now. */
@Composable
private fun Entry(title: String, note: String, now: String, act: () -> Unit, end: @Composable () -> Unit = {}) {
  Row(
    Modifier.fillMaxWidth().clickable(null, wordsLook(), role = Role.Button, onClick = act).heightIn(min = 56.dp).padding(vertical = 10.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f)) {
      Text(title, style = Type.strong)
      if (note != "") Text(note, style = Type.small, color = LocalColours.current.soft)
    }
    if (now != "") Text(now, Modifier.widthIn(max = 170.dp), color = LocalColours.current.soft, textAlign = TextAlign.End)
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
    Modifier.fillMaxWidth().toggleable(on, null, wordsLook(), role = Role.Switch, onValueChange = flip).heightIn(min = 56.dp).padding(vertical = 10.dp),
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
    if (change.stands) Text("Undo", Modifier.presses(act = undo).padding(horizontal = 12.dp), style = Type.strong, color = LocalColours.current.accent)
  }
}
