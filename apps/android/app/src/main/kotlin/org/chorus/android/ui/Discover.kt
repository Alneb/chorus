package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Cards
import uniffi.chorus.Reached
import uniffi.chorus.Suggested

/** What to hear next, from what this person plays: the search page before anything is typed. */
@Composable
fun Suggestions() {
  val model = LocalModel.current
  val offer by model.offer.collectAsStateWithLifecycle()
  val playing = playingSong()
  val status by model.status.collectAsStateWithLifecycle()
  val away = status.reached != Reached.HERE
  // Asked again by itself when the server is back.
  LaunchedEffect(away) { model.readOffer() }
  val why = offer.problem
  if (offer.shelves.isEmpty()) {
    return when {
      // The box above still finds what is in the library.
      why != null && away -> Message("Search your library", "Suggestions come back with the connection.", null) {}
      why != null -> Message("Nothing to suggest right now", why, "Try again") { model.attempt { model.readOffer() } }
      offer.read -> Message("Nothing to suggest yet", "Play some music and come back: this page follows what you play.", null) {}
      else -> Soft("Looking for something new…")
    }
  }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val (_, tile) = tiles(maxWidth)
    LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 20.dp)) {
      for (shelf in offer.shelves) when (shelf) {
        is Suggested.Things -> item(shelf.cards.title) { Things(shelf.cards, tile, offer.gone) }
        is Suggested.Songs -> {
          item(shelf.title) { SongsHead(shelf) }
          itemsIndexed(shelf.songs, { i, _ -> "${shelf.title} $i" }) { i, s -> ListedLine(s, playing, under = listOfNotNull(s.artist, s.why).joinToString(" · ")) { model.playListed(listOf(s), 0, false) } }
        }
      }
    }
  }
}

@Composable
private fun SongsHead(shelf: Suggested.Songs) {
  val model = LocalModel.current
  Section(shelf.title)
  Row(Modifier.fillMaxWidth().padding(start = GUTTER, end = GUTTER, bottom = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Text(shelf.note, Modifier.weight(1f), style = Type.small, color = LocalColours.current.soft)
    if (shelf.songs.isNotEmpty()) Quiet("Play all") { model.playListed(shelf.songs, null, false) }
  }
}

/** Artists have a way out: held down, they can be sent away. */
@Composable
private fun Things(shelf: Cards, tile: Dp, gone: Set<String>) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val menus = LocalMenus.current
  Column {
    Section(shelf.title)
    // Nothing else shows that they can be sent away.
    if (shelf.cards.any { it.suggested != null }) Text("Hold one to stop seeing it here.", Modifier.padding(start = GUTTER, end = GUTTER, bottom = 10.dp), style = Type.small, color = LocalColours.current.soft)
    LazyRow(contentPadding = PaddingValues(horizontal = GUTTER), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
      items(shelf.cards) { card ->
        val artist = card.suggested
        val away = artist != null && artist in gone
        CardTile(
          card, tile, shelf.round, gone = away,
          onHold = if (away) null else ({
            val dismiss = artist?.let { Choice(Glyph.NO_ARTIST, "Don’t suggest this artist", group = Group.LAST) { model.dismiss(it, true) } }
            menus.open(card.title, card.note, card.cover, farChoices(card.to, card.title, model, menus, null) + listOfNotNull(dismiss))
          }),
        ) { if (artist != null && away) model.dismiss(artist, false) else nav.follow(card.to) }
      }
    }
  }
}
