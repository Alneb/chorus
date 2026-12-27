package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.RuleDraft
import uniffi.chorus.RuleFields
import uniffi.chorus.RuleRow
import uniffi.chorus.RuleWords
import uniffi.chorus.Trouble
import uniffi.chorus.blankRule
import uniffi.chorus.ruleLine
import uniffi.chorus.ruleWords

/** What fills a smart playlist. */
@Composable
fun RulesScreen(playlist: String) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  var changed by remember { mutableStateOf(false) }
  val leave = { menus.ask(Question.Sure("Leave without saving?", "The rules stay as they were.", "Leave") { nav.back() }) }
  BackHandler(changed, leave)
  Column(Modifier.fillMaxSize()) {
    Top("Rules") { if (changed) leave() else nav.back() }
    Answered({ model.core.playlistRules(playlist) }, "Reading its rules…") { rules, _ -> Rules(playlist, rules) { changed = it } }
  }
}

@Composable
private fun Rules(playlist: String, start: RuleDraft, changes: (Boolean) -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  val words = remember { ruleWords() }
  var draft by remember { mutableStateOf(start) }
  /** The rule being written, and its place: past the last for a new one. */
  var open by remember { mutableStateOf<Pair<Int, RuleRow>?>(null) }
  val found = found(draft)
  LaunchedEffect(draft) { changes(draft != start) }
  fun rows(to: List<RuleRow>) { draft = draft.copy(rows = to) }
  Column(Modifier.fillMaxSize().imePadding()) {
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
      Column(Modifier.padding(horizontal = GUTTER)) {
        Pick("Songs that meet", listOf("all of these", "any of these"), if (draft.any) 1 else 0) { draft = draft.copy(any = it == 1) }
      }
      draft.rows.forEachIndexed { i, row ->
        Line(ruleLine(row).orEmpty(), "", { open = i to row }, whole = true, end = {
          if (draft.rows.size > 1) Press(Glyph.CLOSE, "Remove this rule", { rows(draft.rows.filterIndexed { at, _ -> at != i }) })
        })
      }
      Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(10.dp)) {
        Quiet("Add a rule") { menus.about(words) { open = draft.rows.size to blankRule(it.toUInt()) } }
        Pick("Sorted by", words.orders, draft.order.toInt()) { draft = draft.copy(order = it.toUInt()) }
        Number("At most this many songs", draft.limit, "all") { draft = draft.copy(limit = it) }
      }
    }
    // Always in sight, however many rules there are.
    Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
      Text(found ?: "Looking…", Modifier.weight(1f), color = LocalColours.current.soft)
      Fill("Save") { model.then({ model.core.changeRules(playlist, draft) }) { nav.back() } }
    }
  }
  open?.let { (at, row) ->
    RuleDialog(words, row, { open = null }) { done -> rows(if (at < draft.rows.size) draft.rows.mapIndexed { i, r -> if (i == at) done else r } else draft.rows + done) }
  }
}

/** What the rules hold now, asked once the typing rests; nothing until the answer is here. */
@Composable
private fun found(draft: RuleDraft): String? {
  val core = LocalModel.current.core
  var text by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(draft) {
    text = null
    delay(400)
    text = try { core.previewRules(draft) } catch (e: Trouble) { e.said() }
  }
  return text
}

private fun MenuHost.about(words: RuleWords, chosen: (Int) -> Unit) =
  open("A rule about", "", null, words.abouts.mapIndexed { i, a -> Choice(Glyph.PLUS, a.name) { chosen(i) } })

@Composable
private fun RuleDialog(words: RuleWords, start: RuleRow, close: () -> Unit, done: (RuleRow) -> Unit) {
  var row by remember { mutableStateOf(start) }
  val about = words.abouts[row.about.toInt()]
  AlertDialog(
    close,
    confirmButton = { TextButton({ close(); done(row) }, enabled = ruleLine(row) != null) { Text("Done") } },
    dismissButton = { TextButton(close) { Text("Cancel") } },
    title = { Text(about.name, style = Type.heading) },
    text = {
      Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
        when (val fields = about.fields) {
          RuleFields.Text -> {
            Pick("", words.hows, row.how.toInt()) { row = row.copy(how = it.toUInt()) }
            OutlinedTextField(row.text, { row = row.copy(text = it) }, Modifier.leaves(), label = { Text(about.name) }, singleLine = true)
          }
          RuleFields.Range -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Number("From", row.from, "any", Modifier.weight(1f)) { row = row.copy(from = it) }
            Number("To", row.to, "any", Modifier.weight(1f)) { row = row.copy(to = it) }
          }
          is RuleFields.Either -> YesNo(fields.yes, fields.no, row) { row = it }
          is RuleFields.Days -> {
            YesNo(fields.yes, fields.no, row) { row = it }
            Number("Days", row.days, "") { row = row.copy(days = it) }
          }
        }
      }
    },
  )
}

@Composable
private fun YesNo(yes: String, no: String, row: RuleRow, change: (RuleRow) -> Unit) =
  Pick("", listOf(yes, no), if (row.yes) 0 else 1) { change(row.copy(yes = it == 0)) }

@Composable
private fun Number(label: String, now: String, empty: String, modifier: Modifier = Modifier, change: (String) -> Unit) = OutlinedTextField(
  now, change, modifier.leaves(),
  label = { Text(label) },
  placeholder = { Text(empty) },
  singleLine = true,
  keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
)
