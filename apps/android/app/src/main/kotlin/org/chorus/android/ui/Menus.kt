package org.chorus.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.chorus.android.DEVICE
import kotlinx.coroutines.launch
import org.chorus.android.Model
import uniffi.chorus.Chorus
import uniffi.chorus.Own
import uniffi.chorus.Place
import uniffi.chorus.Song
import uniffi.chorus.To

/** The parts of a thing's menu, the same everywhere and as on the web (web/src/lib/actions/model.ts): the usual ones
 *  as icons on top, then what is done often. What is done seldom waits behind one line each (when there are `from` of
 *  them), and what can't be taken back is last. */
enum class Group(val says: String = "", val glyph: Glyph = Glyph.MORE, val from: Int = Int.MAX_VALUE) {
  QUICK, MAIN, NEVER, MORE("More", Glyph.MORE, 3), LAST
}

data class Choice(
  val glyph: Glyph,
  val says: String,
  val fill: Boolean = false,
  val swatch: Colours? = null,
  /** What it does or where it leads, under its words. */
  val note: String = "",
  /** `false`: it only says something. */
  val on: Boolean = true,
  /** None in a plain list of choices. */
  val group: Group? = null,
  /** One of several: whether it is the one in use, for who can’t see its mark. */
  val chosen: Boolean? = null,
  /** Drawn in place of its line, such as stars; what it is given closes the menu. */
  val draws: (@Composable (close: () -> Unit) -> Unit)? = null,
  val act: () -> Unit,
)

private data class Menu(val title: String, val under: String, val cover: String?, val choices: List<Choice>)

class MenuHost(val ask: (Question) -> Unit, private val show: (title: String, under: String, cover: String?, choices: List<Choice>) -> Unit, private val choicesOf: (Song) -> List<Choice>) {
  fun open(title: String, under: String, cover: String?, choices: List<Choice>) = show(title, under, cover, choices)
  /** A song, an album, an artist or a playlist, from a list or from its own page. */
  fun place(place: Place, model: Model, nav: Nav, picking: Picking, arrange: (() -> Unit)? = null) {
    if (place is Place.Song) return model.core.song(place.id)?.let { song(it) } ?: Unit
    val page = model.core.page(place) ?: return
    show(page.title, page.by, page.covers.firstOrNull(), acts(place, page, model, nav, this, picking, arrange))
  }
  /** One of several: the chosen one is marked. */
  fun pick(title: String, all: List<String>, now: Int, choose: (Int) -> Unit, under: String = "") =
    show(title, under, null, all.mapIndexed { i, says -> Choice(if (i == now) Glyph.GOT else Glyph.RING, says, chosen = i == now) { if (i != now) choose(i) } })
  fun themes(now: Theme, dark: Boolean, choose: (Theme) -> Unit) =
    show("Theme", "", null, Theme.entries.map { t -> Choice(Glyph.CHECK, t.says, fill = t == now, swatch = if (dark) t.night else t.day, chosen = t == now) { choose(t) } })
  /** `more`: what else can be done with it where it is. */
  /** `says`: what its list has to say of it, under its name. */
  fun song(song: Song, more: List<Choice> = emptyList(), says: String = "") = show(song.title, if (says == "") song.artist else "${song.artist} · $says", song.cover, choicesOf(song) + more.map { if (it.group == null) it.copy(group = Group.MAIN) else it })
}

val LocalMenus = staticCompositionLocalOf<MenuHost> { error("no Menus") }

/** What can be done with a song, wherever it stands. */
private fun songChoices(song: Song, model: Model, nav: Nav, picking: Picking, ask: (Question) -> Unit, open: (List<Choice>) -> Unit): List<Choice> {
  val place = Place.Song(song.id)
  return listOfNotNull(
    Choice(Glyph.HEART, if (song.loved) "Loved" else "Love", fill = song.loved, group = Group.QUICK) { model.love(song) },
    Choice(Glyph.QUEUE, "Play next", group = Group.QUICK) { model.enqueue(place, true, song.title) },
    Choice(Glyph.LIST, "Add to queue", group = Group.QUICK) { model.enqueue(place, false, song.title) },
    Choice(Glyph.PLUS, "Add to a playlist", group = Group.QUICK) { ask(Question.Which(song.title, place)) },
    starsChoice(song.stars.toInt()) { model.rate(place, it) },
    Choice(Glyph.MIX, "Start radio", group = Group.MAIN) { model.radio(place) },
    Choice(Glyph.SONGS, "About this song", group = Group.MAIN) { nav.go(Screen.Aside(Side.DETAILS, song.id)) },
    albumOf(song)?.let { to -> Choice(Glyph.ALBUMS, "Go to the album", note = song.album, group = Group.MAIN) { nav.go(to) } },
    toArtist(song, model, nav, open),
    keepChoice(song, model),
    ownChoice(listOf(song)) { model.own(place) },
    Choice(Glyph.SHARE, "Share", group = Group.MORE) { model.tell(song.id) },
    Choice(Glyph.GOT, "Pick several", group = Group.MORE) { if (!picking.has(place)) picking.toggle(song) },
    awayChoice("this song", Away.IT, song.hidden) { model.turnAway(place, !song.hidden, song.title) },
    artistChoice(song, model, open),
    // One star hates a song; here it is only taken back.
    if (song.hated) Choice(Glyph.HATE, "No longer hated", fill = true, group = Group.MORE) { model.hate(song) } else null,
    linkChoice(To.Here(place), model),
    if (model.corrects.value) Choice(Glyph.EDIT, "Correct it", note = "Names, genres, picture, wrong matches", group = Group.MORE) { nav.correct(place) } else null,
  )
}

/** What a line turns away: a song or an album, an artist, or a guest on the song it stands at. */
enum class Away(val note: String = "") {
  IT, THEM,
  // A song goes with its main artist only (docs/design/SHUFFLE.md).
  GUEST("Not this one: they are a guest on it"),
}

/** Never again unless it is picked, or that taken back; what it does is said once it is done, with Undo. The same words as on the web (web/src/lib/actions/model.ts
 *  `awayWords`). `what`: "this song", an artist's name. */
fun awayChoice(what: String, of: Away, away: Boolean, act: () -> Unit) = Choice(
  if (of == Away.IT) Glyph.MINUS else Glyph.NO_ARTIST,
  if (away) "Play $what again" else "Never play $what again",
  fill = away,
  note = if (away) "" else of.note,
  group = Group.NEVER,
  act = act,
)

/** The page of a song's album: the library's, else the server's. */
fun albumOf(song: Song): Screen? = song.albumId?.let { Screen.Open(Place.Album(it)) } ?: song.farAlbum?.let { Screen.Far(true, it) }

/** The page of who a song is by, in the same way. */
fun artistOf(song: Song, core: Chorus): Screen? = core.artistOf(song.id)?.let { Screen.Open(Place.Artist(it)) } ?: song.farArtist?.let { Screen.Far(false, it) }

/** To the artist of a song by one; of a song by several, the line that asks which one. */
private fun toArtist(song: Song, model: Model, nav: Nav, open: (List<Choice>) -> Unit): Choice? {
  val all = model.core.credited(song.id)
  if (all.size < 2) return artistOf(song, model.core)?.let { to -> Choice(Glyph.ARTISTS, "Go to the artist", note = song.artist, group = Group.MAIN) { nav.go(to) } }
  // A guest on the song may have no page here: then the server's.
  fun go(id: String) = if (model.core.page(Place.Artist(id)) != null) nav.open(Place.Artist(id)) else nav.go(Screen.Far(false, "chorus:$id"))
  val lines = all.map { a -> Choice(Glyph.ARTISTS, a.name, group = Group.MAIN) { go(a.id) } }
  return Choice(Glyph.ARTISTS, "Go to one of its artists…", note = all.joinToString(", ") { it.name }, group = Group.MAIN) { open(lines) }
}

/** The line of a song's artist; of a song by several, the line that asks which one. */
private fun artistChoice(song: Song, model: Model, open: (List<Choice>) -> Unit): Choice? {
  val all = model.core.credited(song.id)
  val lines = all.map { a -> awayChoice(a.name, if (a.main) Away.THEM else Away.GUEST, a.away) { model.turnAway(Place.Artist(a.id), !a.away, a.name) } }
  if (lines.size < 2) return lines.firstOrNull()
  return Choice(Glyph.NO_ARTIST, "Never play one of its artists again…", note = all.joinToString(", ") { it.name }, group = Group.NEVER) { open(lines) }
}

/** Five stars in the menu itself. The one given now takes them all back. */
fun starsChoice(now: Int, give: (Int) -> Unit) = Choice(
  Glyph.STAR, "Rate", group = Group.MAIN,
  draws = { close ->
    val colours = LocalColours.current
    // The first stands under the icons of the other lines.
    Row(Modifier.padding(start = 7.dp)) {
      for (n in 1..5) {
        val says = if (n == 1) "1 star" else "$n stars"
        Press(Glyph.STAR, if (n == now) "Take back $says" else says, { give(if (n == now) 0 else n); close() }, fill = n <= now, size = 22.dp, tint = if (n <= now) colours.accent else colours.ink)
      }
    }
  },
) {}

/** Keeping a song on this phone, also one that is here only because it was played; what keeps it, when something else does. */
fun keepChoice(song: Song, model: Model): Choice {
  val place = Place.Song(song.id)
  val with = song.keptWith
  return when {
    song.missed && (song.pinned || with != null) -> Choice(Glyph.KEEP, "Try the download again", group = Group.MAIN) { model.retryDownloads() }
    song.pinned -> Choice(Glyph.KEEP, if (song.here) "Remove from this $DEVICE" else "Downloading to this $DEVICE: stop", fill = true, group = Group.MAIN) { model.keep(place, false, song.title) }
    with != null -> Choice(Glyph.KEPT, if (song.here) "On this $DEVICE with “$with”" else "Comes to this $DEVICE with “$with”", on = false, group = Group.MAIN) {}
    else -> Choice(Glyph.KEEP, "Download to this $DEVICE", group = Group.MAIN) { model.keep(place, true, song.title, here = song.here) }
  }
}

/** The server can be asked for its file, also after it failed once. */
val Song.asks: Boolean get() = own == Own.CAN || own == Own.FAILED

/** "Download to the server" for those of `songs` that only stream, how many when others are files already; that they
 *  are on their way, when all of them are; nothing when there is nothing to ask for. */
fun ownChoice(songs: List<Song>, own: () -> Unit): Choice? {
  val missing = songs.filter { it.asks }.distinctBy { it.id }.size
  val coming = songs.any { it.own == Own.COMING }
  return when {
    missing > 0 -> Choice(
      Glyph.GET,
      if (missing == songs.size) "Download to the server" else "Download ${if (missing == 1) "1 missing song" else "$missing missing songs"} to the server",
      group = Group.MAIN,
      act = own,
    )
    coming -> Choice(Glyph.GET, "Downloading to the server", on = false, group = Group.MAIN) {}
    else -> null
  }
}

@Composable
fun Menus(content: @Composable () -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val picking = LocalPicking.current
  var menu by remember { mutableStateOf<Menu?>(null) }
  var question by remember { mutableStateOf<Question?>(null) }
  val host = remember(model, nav, picking) {
    val ask: (Question) -> Unit = { question = it }
    MenuHost(ask, { title, under, cover, choices -> menu = Menu(title, under, cover, choices) }) { song ->
      songChoices(song, model, nav, picking, ask) { which -> menu = Menu(song.title, song.artist, song.cover, which) }
    }
  }
  CompositionLocalProvider(LocalMenus provides host, content = content)
  question?.let { q -> Asked(q, { question = it }) { question = null } }
  // A choice may open another menu: that one is a sheet of its own, and this one's end leaves it alone.
  menu?.let { now -> key(now) { MenuSheet(now) { if (menu === now) menu = null } } }
}

/** `gone`: the sheet is out of sight. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MenuSheet(menu: Menu, gone: () -> Unit) {
  val colours = LocalColours.current
  val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
  val scope = rememberCoroutineScope()
  ModalBottomSheet(gone, sheetState = state, containerColor = colours.panel, contentColor = colours.ink) {
    Column(Modifier.begins().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = 12.dp)) {
      Row(Modifier.padding(20.dp, 0.dp, 20.dp, 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        if (menu.cover != null) Cover(menu.cover, menu.title, 52.dp)
        Column {
          // A name the lists cut is read here.
          Text(menu.title, style = Type.strong, maxLines = 6, overflow = TextOverflow.Ellipsis)
          if (menu.under != "") Text(menu.under, style = Type.small, color = colours.soft, maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
      }
      var inside by remember { mutableStateOf<Group?>(null) }
      val close = { scope.launch { state.hide() }.invokeOnCompletion { gone() }; Unit }
      val quick = menu.choices.filter { it.group == Group.QUICK }
      val behind = inside
      if (behind != null) {
        BackHandler { inside = null }
        ChoiceLine(Choice(Glyph.BACK, behind.says) {}) { inside = null }
        for (choice in menu.choices.filter { it.group == behind }) ChoiceLine(choice) { choice.act(); close() }
        return@Column
      }
      if (quick.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, bottom = 6.dp).height(IntrinsicSize.Max), Arrangement.spacedBy(6.dp)) {
        for (choice in quick) QuickChoice(choice, Modifier.weight(1f).fillMaxHeight()) { choice.act(); close() }
      }
      for ((group, choices) in menu.choices.filter { it.group != Group.QUICK }.groupBy { it.group }.toList().sortedBy { it.first?.ordinal ?: -1 }) {
        if (group != null && choices.size >= group.from) {
          ChoiceLine(Choice(group.glyph, "${group.says}…", fill = choices.any { it.fill }) {}, opens = true) { inside = group }
          continue
        }
        if (group == Group.LAST) Box(Modifier.padding(horizontal = 20.dp, vertical = 6.dp).fillMaxWidth().height(1.dp).background(colours.line))
        for (choice in choices) if (choice.draws != null) choice.draws.invoke(close) else ChoiceLine(choice) { choice.act(); close() }
      }
    }
  }
}

/** One of the usual ones: an icon with its word under it. */
@Composable
private fun QuickChoice(choice: Choice, modifier: Modifier, act: () -> Unit) {
  val colours = LocalColours.current
  Column(
    modifier.clip(RoundedCornerShape(12.dp)).background(colours.hover).clickable(enabled = choice.on, role = Role.Button, onClick = act).padding(horizontal = 4.dp, vertical = 12.dp),
    Arrangement.spacedBy(6.dp),
    Alignment.CenterHorizontally,
  ) {
    Drawn(choice.glyph, null, fill = choice.fill, size = 24.dp, tint = if (choice.fill) colours.accent else colours.ink)
    Text(choice.says, style = Type.small, textAlign = TextAlign.Center, maxLines = 2)
  }
}

@Composable
private fun ChoiceLine(choice: Choice, opens: Boolean = false, act: () -> Unit) {
  Row(
    Modifier.fillMaxWidth().clickable(enabled = choice.on, role = Role.Button, onClick = act).semantics { choice.chosen?.let { selected = it } }.heightIn(min = 48.dp).padding(horizontal = 20.dp, vertical = 12.dp),
    Arrangement.spacedBy(18.dp),
    Alignment.CenterVertically,
  ) {
    if (choice.swatch == null) {
      val tint = if (choice.on) LocalColours.current.ink else LocalColours.current.soft
      Drawn(choice.glyph, null, fill = choice.fill, size = 22.dp, tint = tint)
      Column(Modifier.weight(1f)) {
        Text(choice.says, color = tint)
        if (choice.note != "") Text(choice.note, style = Type.small, color = LocalColours.current.soft, maxLines = 2, overflow = TextOverflow.Ellipsis)
      }
      if (opens) Drawn(Glyph.FORTH, null, size = 18.dp, tint = LocalColours.current.soft)
    } else {
      Swatch(choice.swatch)
      Text(choice.says, Modifier.weight(1f))
      if (choice.fill) Drawn(choice.glyph, null, size = 20.dp)
    }
  }
}

/** A theme, small: its wall, its page and its accent. */
@Composable
private fun Swatch(of: Colours) {
  Box(Modifier.size(38.dp).clip(CircleShape).background(of.wall), Alignment.Center) {
    Box(Modifier.size(22.dp).clip(CircleShape).background(of.panel), Alignment.Center) {
      Box(Modifier.size(11.dp).clip(CircleShape).background(of.fill))
    }
  }
}
