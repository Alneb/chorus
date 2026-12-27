package org.chorus.android.ui

import android.webkit.CookieManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import org.chorus.android.said
import uniffi.chorus.Bandcamp
import uniffi.chorus.ShopAlbum
import uniffi.chorus.Trouble
import uniffi.chorus.signedInAtBandcamp

/** While albums are on their way the page asks again so often. */
private const val AGAIN_MS = 5000L
private const val SITE = "https://bandcamp.com"

/** The app's own browser forgets who signed in there. */
fun signOutOfBandcamp() = CookieManager.getInstance().setCookie(SITE, "identity=; Max-Age=0; Domain=.bandcamp.com; Path=/")

/** The way to the account, and whether one is connected. */
@Composable
fun ToBandcamp() {
  val model = LocalModel.current
  val nav = LocalNav.current
  val says = asked(Unit, "", "bandcamp says") { stands(model.core.bandcamp()) }
  Goes("Bandcamp", says) { nav.go(Screen.Aside(Side.BANDCAMP)) }
}

fun stands(mine: Bandcamp?): String = when {
  mine == null -> "Your purchases, in your library"
  mine.trouble != null -> "Connected as ${mine.name}, but nothing new comes now"
  else -> "Connected as ${mine.name}"
}

/** The answer, also when none is connected. */
private class Account(val mine: Bandcamp?)

/** The account at Bandcamp: signing in there, and what may be chosen about it. */
@Composable
fun BandcampScreen() {
  val model = LocalModel.current
  val menus = LocalMenus.current
  var signIn by remember { mutableStateOf(false) }
  if (signIn) return SignIn { signIn = false }
  Column(Modifier.fillMaxSize()) {
    Top("Bandcamp")
    Answered({ Account(model.core.bandcamp()) }, "Asking the server…") { account, again ->
      val adds = model.core.adds()
      val how = "The albums you bought there appear in your library, and stream right away." +
        if (adds) " You can download them to the server from their menu." else ""
      LaunchedEffect(account.mine == null) {
        model.atBandcamp.value = account.mine != null
        if (account.mine == null) model.bought.value = emptySet()
      }
      val mine = account.mine ?: return@Answered Message("Bandcamp isn’t connected", how, "Sign in at Bandcamp") { signIn = true }
      LaunchedEffect(mine.albums) { model.bought.value = mine.albums.toSet() }
      LaunchedEffect(mine.busy) {
        while (mine.busy) {
          delay(AGAIN_MS)
          again()
        }
      }
      Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(12.dp)) {
        Text("Connected as ${mine.name}", style = Type.strong)
        Text(mine.says, color = LocalColours.current.soft)
        mine.trouble?.let { Text(it) }
        if (mine.ended) Fill("Sign in again") { signIn = true }
        if (adds) Toggle("Download what I buy", "To the server, from now on", mine.automatic) { on -> model.then({ model.core.setBandcamp(on) }, again) }
        for (p in mine.failed) Line(p.title, "Couldn’t be downloaded: ${p.why}", null, whole = true) {
          Quiet("Try again") { model.then({ model.core.fetchPurchase(p.id) }, again) }
        }
        Quiet("Disconnect") {
          menus.ask(Question.Sure("Disconnect Bandcamp?", "chorus forgets ${mine.name}’s sign-in. The albums stay in your library until you take their heart away.", "Disconnect") {
            signOutOfBandcamp()
            model.then({ model.core.disconnectBandcamp() }, again)
          })
        }
      }
    }
  }
}

/** What is new there, wished for and bought, as the web's list of albums shows it under "Bandcamp". */
@Composable
fun WishesScreen() {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Bandcamp")
    Answered({ model.core.bandcampAlbums() }, "Reading your lists at Bandcamp…", keep = "wishes") { all, _ ->
      if (all.bought.isEmpty() && all.wished.isEmpty() && all.news.isEmpty()) return@Answered Message("Nothing here yet", "What you buy at Bandcamp and what you put on your wishlist there appears here.", null) {}
      LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
        if (all.news.isNotEmpty()) item("news") { Section("New from artists you follow") }
        items(all.news) { Wish(it) }
        if (all.wished.isNotEmpty()) item("wished") { Section("Wishlist") }
        items(all.wished) { Wish(it) }
        if (all.bought.isNotEmpty()) item("bought") { Section("Bought") }
        items(all.bought) { Wish(it) }
      }
    }
  }
}

@Composable
private fun Wish(a: ShopAlbum) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val pages = LocalUriHandler.current
  Line(a.title, a.by, {
    when (val to = a.to) {
      // A song alone has no page here.
      null -> runCatching { pages.openUri(a.page) }.onFailure { model.said.value = "No browser opened." }
      else -> nav.follow(to)
    }
  }, lead = { Cover(a.cover, a.title, 52.dp) })
}

/** Bandcamp's own login page; it closes by itself once somebody is signed in there. */
@Composable
private fun SignIn(done: () -> Unit) {
  val model = LocalModel.current
  val arrived = remember { Channel<Unit>(Channel.CONFLATED) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(Unit) {
    for (one in arrived) {
      val cookies = CookieManager.getInstance().getCookie(SITE).orEmpty()
      if (!signedInAtBandcamp(cookies)) continue
      try {
        model.core.connectBandcamp(cookies)
        model.said.value = "Bandcamp is connected. Your albums appear in your library."
        done()
      } catch (e: Trouble) {
        problem = e.said()
      }
    }
  }
  WebPage("Sign in at Bandcamp", problem ?: "On Bandcamp’s own page. This closes by itself.", "$SITE/login", done) { arrived.trySend(Unit) }
}
