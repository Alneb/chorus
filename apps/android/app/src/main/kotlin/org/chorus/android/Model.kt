package org.chorus.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.webkit.CookieManager
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.chorus.android.ui.Born
import org.chorus.android.ui.Searched
import org.chorus.android.ui.downloadsFolder
import org.chorus.android.ui.signOutOfBandcamp
import uniffi.chorus.Account
import uniffi.chorus.Album
import uniffi.chorus.Artist
import uniffi.chorus.At
import uniffi.chorus.Beside
import uniffi.chorus.Browsed
import uniffi.chorus.Button
import uniffi.chorus.Chorus
import uniffi.chorus.Copying
import uniffi.chorus.Folder
import uniffi.chorus.Found
import uniffi.chorus.Listen
import uniffi.chorus.Listener
import uniffi.chorus.News
import uniffi.chorus.Now
import uniffi.chorus.Place
import uniffi.chorus.Player
import uniffi.chorus.Playlist
import uniffi.chorus.Reached
import uniffi.chorus.Song
import uniffi.chorus.Sorting
import uniffi.chorus.Status
import uniffi.chorus.Streams
import uniffi.chorus.Suggested
import uniffi.chorus.To
import uniffi.chorus.Trouble
import uniffi.chorus.Where
import uniffi.chorus.Who

/** What the whole app stands on. */
sealed interface Entry {
  data object Starting : Entry
  data object SignedOut : Entry
  data class In(val account: Account) : Entry
  /** The login is there, the core didn't start. */
  data class Failed(val why: String) : Entry
}

/** The lists of the library's tabs, ready before they are opened. */
data class Lists(
  val albums: List<Album> = emptyList(),
  val artists: List<Artist> = emptyList(),
  val playlists: List<Playlist> = emptyList(),
  val songs: List<Song> = emptyList(),
  val folders: List<Folder> = emptyList(),
  val read: Boolean = false,
) {
  /** The library was read, and holds nothing. */
  val empty get() = read && albums.isEmpty() && playlists.isEmpty()
}

/** The lists of one part of the library, and which part that is. */
data class Portion(val at: Where, val lists: Lists)

/** The history as far as it was read, newest first. */
data class Past(val listens: List<Listen> = emptyList(), val read: Boolean = false, val end: Boolean = false, val problem: String? = null) {
  /** Its first page read again: what was read further down stays under it. */
  fun under(newest: Past): Past {
    if (newest.problem != null && listens.isNotEmpty()) return copy(problem = newest.problem)
    val last = newest.listens.lastOrNull()?.atMs ?: return newest
    val again = newest.listens.map { it.id }.toSet()
    val older = listens.filter { it.atMs <= last && it.id !in again }
    return if (older.isEmpty()) newest else copy(listens = newest.listens + older, read = true, problem = null)
  }
}

/** What Discover offers, and the artists sent away since. */
data class Offer(val shelves: List<Suggested> = emptyList(), val read: Boolean = false, val at: Long = 0, val problem: String? = null, val gone: Set<String> = emptySet())

/** The last search and what came of it: back from a page it led to, it is there as it was left. */
data class Sought(val words: String = "", val found: Found? = null, val streams: Streams? = null) {
  /** What is known of these words; nothing yet, when they are others. */
  fun of(words: String) = if (words.trim() == this.words) this else Sought(words.trim())
}

/** The player's last word, and when it came: while it plays, time moves the position on. */
data class Heard(val player: Player, val at: Long) {
  fun position(now: Long = SystemClock.elapsedRealtime()): Long =
    player.positionMs.toLong() + if (player.playing) (now - at) * player.speed.toLong() / 100 else 0
}

private val QUIET = Player(
  song = null, remembered = false, playing = false, waiting = false, positionMs = 0u, speed = 100u, volume = 100u,
  shuffled = false, again = uniffi.chorus.Again.OFF, devices = emptyList(), beside = emptyList(), ready = emptyList(), on = null, movingTo = null,
  connected = false, from = "", problems = emptyList(),
)

private const val LINES = "albums as lines"
private const val IN_FOLDERS = "playlists in folders"
private const val WHERE = "part of the library"
private const val ONLY_OURS = "only albums that are here"
private const val WHO_EVERY = 6 * 60 * 60 * 1000L

/** Holds the core, and turns its news into what the screens follow. Nothing here waits on the main thread. */
class Model(private val context: Context) : Listener {
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
  val core = Chorus(context.filesDir.path, downloadsFolder(), "device", this).also { it.describe("Android ${BuildConfig.VERSION_NAME}, ${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}") }
  /** This phone's own music on its way into the library. */
  val uploads = Uploads(context, scope, core) { said.value = it }

  private val _entry = MutableStateFlow<Entry>(Entry.Starting)
  val entry: StateFlow<Entry> = _entry
  private val _player = MutableStateFlow(Heard(QUIET, 0))
  val player: StateFlow<Heard> = _player
  private val _status = MutableStateFlow(Status(Copying.STARTING, Reached.HERE, 0u, 0u, "", 0u, 0u, 0u, false))
  val status: StateFlow<Status> = _status
  private val _lists = MutableStateFlow(Lists())
  /** The whole library, as "All" lists it. */
  val lists: StateFlow<Lists> = _lists

  private val _part = MutableStateFlow(Portion(Where.ALL, Lists()))
  /** What the Library shows of it: the same lists, or those of [where]. */
  val part: StateFlow<Portion> = _part

  /** How each list is looked at, as it was left. */
  private val kept = context.getSharedPreferences("lists", Context.MODE_PRIVATE)
  val ways = Browsed.entries.associateWith { core.sortWays(it) }
  val sorting = MutableStateFlow(
    ways.mapValues { (list, ways) -> Sorting(kept.getString(list.name, null) ?: ways.first().by, kept.getBoolean("${list.name} turned", false)) },
  )
  val playlistWays = core.playlistWays()
  val asLines = MutableStateFlow(kept.getBoolean(LINES, false))
  /** Playlists in their folders; usually they are one list. */
  val inFolders = MutableStateFlow(kept.getBoolean(IN_FOLDERS, false))

  /** An artist's albums without those that aren't in the library. */
  val onlyOurs = MutableStateFlow(kept.getBoolean(ONLY_OURS, false))

  /** Only what the person loves is listed. */
  val onlyLoved = MutableStateFlow(false)

  /** A newer release of this app. */
  val updates = Updates(context)

  /** The person may correct the library; not before the server said so. */
  val corrects = MutableStateFlow(false)
  /** As the server said last; `null`: not yet. */
  val who = MutableStateFlow<Who?>(null)

  /** The albums that stream from the person's account at Bandcamp. */
  val bought = MutableStateFlow<Set<String>>(emptySet())

  /** An account is connected there. */
  val atBandcamp = MutableStateFlow(false)

  private suspend fun readBought() {
    try {
      val mine = core.bandcamp()
      atBandcamp.value = mine != null
      bought.value = mine?.albums.orEmpty().toSet()
    } catch (e: Trouble) {
      note("what was bought at Bandcamp: ${e.said()}")
    }
  }

  /** When the server said last who this is, by the phone's clock since it was started; 0: not yet. */
  @Volatile private var askedWho = 0L

  private suspend fun readWho() {
    try {
      val who = core.who(BuildConfig.VERSION_NAME)
      this.who.value = who
      askedWho = SystemClock.elapsedRealtime()
      corrects.value = who.corrects
      if (status.value.reached != Reached.CHOSEN) updates.look(who.newer)
    } catch (e: Trouble) {
      note("which release the server is: ${e.said()}")
    }
  }

  /** Which part of the library is listed, as it was left. */
  private val chosen = MutableStateFlow(Where.entries.find { it.name == kept.getString(WHERE, null) } ?: Where.ALL)

  /** What is on this phone, as long as the server is away; `null` once another part was chosen meanwhile. */
  private var away: Where? = null
  val where = MutableStateFlow(chosen.value)

  fun show(at: Where) {
    if (away == null) {
      chosen.value = at
      kept.edit { putString(WHERE, at.name) }
    } else away = at
    where.value = at
    scope.launch { readPart() }
  }

  /** All songs of the part of the library that is listed, for “shuffle everything”; without the server, what can be heard. */
  fun everything(): Place {
    val at = where.value
    return when {
      status.value.reached != Reached.HERE || at == Where.PHONE -> Place.Here
      at == Where.SERVER -> Place.Picked(core.songs(sorted(Browsed.SONGS), at).map { it.id })
      else -> Place.Songs
    }
  }

  val past = MutableStateFlow(Past())
  val offer = MutableStateFlow(Offer())
  @Volatile var sought = Sought()
  /** What another app shared with this one, until the search takes it; "": the search was asked for. */
  val shared = MutableStateFlow<String?>(null)
  val answers = Answers()

  /** Moves when pages should be read again. */
  val turn = MutableStateFlow(0)
  val queueTurn = MutableStateFlow(0)

  /** Moves when the server's list of downloads should be read again. */
  val fetchTurn = MutableStateFlow(0)
  /** Moves when the folder with the phone's own music says something else. */
  val ownTurn = MutableStateFlow(0)

  /** A line for the bottom of the screen, once. */
  val said = MutableStateFlow<String?>(null)
  /** What was asked for on this phone and is on its way, none or several under one name: how that ended is said once. */
  @Volatile internal var awaited: String? = null

  /** What can be done about the line that is said; it goes with the line. */
  val remedy = MutableStateFlow<Remedy?>(null)

  /** What the person is to be asked about, to report it; empty: nothing in particular. */
  val reporting = MutableStateFlow<String?>(null)
  private val suggesting = Suggesting()

  /** Say what failed, and offer to report it unless they were asked lately. */
  fun failed(text: String) {
    if (suggesting.may(text, SystemClock.elapsedRealtime())) remedy.value = Remedy(text, "Report it") { reporting.value = text }
    said.value = text
  }

  /** What is loaded here is counted: the server sends music as set for mobile data. */
  @Volatile private var metered = false

  /** The phone has a network at all. */
  @Volatile private var online = true

  /** The one it uses: on another one its address is another too. */
  @Volatile private var current: Network? = null

  /** The history is read and changed in turn: what was asked for earlier must not put back what went since. */
  internal val pages = Mutex()

  private val readings = Readings { core.latin(it) }

  /** The lists are read and corrected in turn: one read before the core's news must not be put down after it. */
  private val listing = Any()

  init {
    resume()
    scope.launch { said.collect { text -> text?.let { core.step("said: $it") } } }
    val networks = context.getSystemService(ConnectivityManager::class.java)
    // Without one the callback stays silent.
    current = networks.activeNetwork
    online = current != null
    networks.registerDefaultNetworkCallback(
      object : ConnectivityManager.NetworkCallback() {
        // Another network: don't wait for the next try. The one there was at the start is told too, and is no news.
        override fun onAvailable(network: Network) {
          if (network == current) return
          current = network
          online(true)
        }

        // Known now, not when a request has waited long enough.
        override fun onLost(network: Network) {
          current = null
          online(false)
        }

        override fun onCapabilitiesChanged(network: Network, can: NetworkCapabilities) {
          metered = !can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
          core.metered(metered)
        }
      },
    )
  }

  private fun online(on: Boolean) {
    online = on
    core.online(on)
    if (on) uploads.goOn()
  }

  /** What the phone said of its network before there was a core to hear it. */
  private fun network() {
    core.metered(metered)
    if (!online) core.online(false)
  }

  fun resume() {
    _entry.value = Entry.Starting
    scope.launch {
      _entry.value = try {
        core.resume()?.let { Entry.In(it) } ?: Entry.SignedOut
      } catch (e: Trouble) {
        Entry.Failed(e.said())
      }
      if (_entry.value is Entry.In) {
        network()
        uploads.goOn()
        read()
        readWho()
        launch { readBought() }
      }
    }
  }

  /** The stored login runs, whoever started the app; without one there is nothing to show or play. */
  suspend fun ready() {
    try {
      core.resume()
    } catch (e: Trouble) {
      note("not ready: ${e.said()}")
    }
  }

  /** After a sign-in. */
  fun signedIn() {
    // Left on by who was here before: a new phone needs its library first.
    offlineMode(false)
    network()
    scope.launch {
      core.account()?.let { _entry.value = Entry.In(it) }
      launch { readWho() }
      launch { readBought() }
      read()
    }
  }

  fun signOut() = attempt {
    // Whoever signs in next isn't let in at a login page as this person.
    if ("cookie" in core.gate()) CookieManager.getInstance().removeAllCookies(null)
    signOutOfBandcamp()
    core.signOut()
    uploads.forget()
    readings.clear()
    _lists.value = Lists()
    _part.value = Portion(Where.ALL, Lists())
    pages.withLock { past.value = Past() }
    offer.value = Offer()
    sought = Sought()
    answers.forget()
    Searched.forget(context)
    Born.keep(context, null)
    updates.newer.value = null
    corrects.value = false
    who.value = null
    bought.value = emptySet()
    atBandcamp.value = false
    askedWho = 0
    _player.value = Heard(QUIET, 0)
    _entry.value = Entry.SignedOut
  }

  /** Get the newer release of this app. */
  fun update() {
    val version = updates.newer.value?.version ?: return
    scope.launch { updates.get(version)?.let { said.value = it } }
  }

  /** What the person says went wrong, for whoever runs the server. */
  fun report(what: String) = attempt {
    core.report(what)
    said.value = "Thank you. Whoever runs the server can read it."
  }

  /** Something that may fail: the person hears why. */
  fun attempt(work: suspend () -> Unit) {
    scope.launch {
      try {
        work()
      } catch (e: Trouble) {
        said.value = e.said()
      }
    }
  }

  /** Something the server may take a moment for: after a blink of silence `waits` is said, until it is done. */
  fun slowly(waits: String = "Asking the server…", work: suspend () -> Unit) = attempt {
    val says = scope.launch {
      delay(300)
      said.value = waits
    }
    try {
      work()
    } finally {
      says.cancel()
      said.compareAndSet(waits, null)
    }
  }

  /** Try again what couldn't be downloaded to this phone. */
  fun retryDownloads() {
    awaited = awaited ?: SEVERAL
    core.retryDownloads()
    said.value = "Trying again…"
  }

  fun offlineMode(on: Boolean) = attempt { core.offlineMode(on) }

  fun emptyCache() {
    core.emptyCache()
    said.value = "The cache is emptied. What you downloaded stays."
  }

  /** Something that may fail, and what follows on the screen when it didn't. */
  fun then(work: suspend () -> Unit, done: () -> Unit) = slowly {
    work()
    withContext(Dispatchers.Main) { done() }
  }

  /** Offer a song's name, and its public address when it streams, to the phone's other apps. */
  fun tell(song: String) = attempt {
    val words = core.told(song)
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, words)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
  }

  /** The address of its page on the server, to paste somewhere. */
  fun copyLink(to: To) = attempt {
    val link = core.pageLink(to)
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("chorus", link))
    // Newer phones say it themselves.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) said.value = "Link copied"
  }

  /** Another order; the same one again turns round. */
  fun sort(list: Browsed, by: String) {
    val now = sorting.value.getValue(list)
    val new = Sorting(by, by == now.by && !now.reversed)
    sorting.update { it + (list to new) }
    kept.edit { putString(list.name, new.by).putBoolean("${list.name} turned", new.reversed) }
    scope.launch { read() }
  }

  fun inFolders(on: Boolean) {
    inFolders.value = on
    kept.edit { putBoolean(IN_FOLDERS, on) }
  }

  fun onlyOurs(on: Boolean) {
    onlyOurs.value = on
    kept.edit { putBoolean(ONLY_OURS, on) }
  }

  fun asLines(on: Boolean) {
    asLines.value = on
    kept.edit { putBoolean(LINES, on) }
  }

  fun steer(app: Beside, button: Button) = attempt { core.steerApp(app.device, button) }

  /** The queue goes on in another app, or what that plays goes on here. */
  fun handApp(device: String) = attempt { core.handApp(device) }

  fun takeApp(device: String) = attempt { core.takeApp(device) }

  /** Listens taken out of the history since the app opened: a list that was read before leaves them out. */
  val forgotten = MutableStateFlow<Set<String>>(emptySet())

  /** A person said which song some listens were: what is shown of the history changes with it. */
  val saidOf = MutableSharedFlow<(Listen) -> Listen>(extraBufferCapacity = 8)

  /** Play a place, from the row tapped if one was. What can't play now is said. */
  fun play(place: Place, at: At? = null, shuffle: Boolean = false) {
    core.play(place, at, shuffle)?.let { said.value = it }
  }

  /** A name of another script in Latin letters, once it is known. */
  fun latin(text: String): String? = readings.of(text, scope)

  /** Say what was done, and offer to take it back: `undo`, to the queue when nothing else is said. */
  fun backTaking(text: String, undo: () -> Unit = core::takeBack) {
    remedy.value = Remedy(text, "Undo", undo)
    said.value = text
  }

  private fun sorted(list: Browsed) = sorting.value.getValue(list)
  private fun listed(at: Where, songs: Boolean = true) = Lists(
    core.albums(sorted(Browsed.ALBUMS), at), core.artists(sorted(Browsed.ARTISTS), at), core.playlists(sorted(Browsed.PLAYLISTS)),
    if (songs) core.songs(sorted(Browsed.SONGS), at) else emptyList(), core.folders(), read = true,
  )

  private fun readPart() = synchronized(listing) {
    val at = where.value
    _part.value = Portion(at, if (at == Where.ALL) _lists.value else listed(at))
  }

  private fun read() = synchronized(listing) {
    // At the start the songs come after the rest: they are by far the most, and most screens don't list them.
    if (!_lists.value.read) _lists.value = listed(Where.ALL, songs = false)
    _lists.value = listed(Where.ALL)
    readPart()
    turn.update { it + 1 }
  }

  // ---- the core's news, from its own threads ----

  override fun player(player: Player) {
    player.problems.firstOrNull { it !in _player.value.player.problems }?.let {
      // Without the server nothing plays, and nobody has to look at it.
      if (status.value.reached == Reached.HERE) failed(it) else said.value = it
    }
    _player.value = Heard(player, SystemClock.elapsedRealtime())
  }

  /** The app is on the screen. */
  @Volatile private var open = false

  /** It came to the screen, or left it. */
  fun looked(at: Boolean) {
    open = at
    if (at) core.awake()
    // An app may run for weeks, and the server is updated meanwhile.
    if (at && askedWho > 0 && SystemClock.elapsedRealtime() - askedWho > WHO_EVERY) scope.launch { readWho() }
    if (at) PlaybackService.catchUp(context)
    if (at && status.value.left > 0u) KeepJob.ask(context, open = true)
  }

  override fun status(status: Status) {
    val before = _status.value
    _status.value = status
    if ((before.reached == Reached.HERE) != (status.reached == Reached.HERE)) {
      away = Where.PHONE.takeIf { status.reached != Reached.HERE }
      where.value = away ?: chosen.value
      scope.launch { readPart() }
    }
    if (before.left == 0u && status.left > 0u) KeepJob.ask(context, open)
    val what = awaited
    if (what != null && before.left > 0u && status.left == 0u) {
      awaited = null
      val text = arrivedSays(what, status.failed.toInt())
      if (status.failed > 0u) remedy.value = Remedy(text, "Try again", ::retryDownloads)
      said.value = text
    }
  }

  override fun news(news: News) {
    when (news) {
      News.Library -> {
        read()
        PlaybackService.changed(context)
      }
      is News.Songs -> synchronized(listing) {
        val new = news.songs.associateBy { it.id }
        if (new.isNotEmpty()) _lists.update { l -> l.copy(songs = l.songs.map { old -> new[old.id]?.copy(letter = old.letter) ?: old }) }
        if (news.here) _lists.update {
          val at = Where.ALL
          it.copy(albums = core.albums(sorted(Browsed.ALBUMS), at), artists = core.artists(sorted(Browsed.ARTISTS), at), playlists = core.playlists(sorted(Browsed.PLAYLISTS)))
        }
        // A song that came or went may change which rows a part has.
        readPart()
        turn.update { it + 1 }
        queueTurn.update { it + 1 }
      }
      News.Queue -> queueTurn.update { it + 1 }
      News.Fetches -> fetchTurn.update { it + 1 }
      News.OwnMusic -> ownTurn.update { it + 1 }
      is News.Said -> said.value = news.says
    }
  }

  override fun now(now: Now) = PlaybackService.hear(context, now)
}

/** A button beside the line `about`. */
class Remedy(val about: String, val does: String, val act: () -> Unit)

/** Stands for more than one thing that was asked for. */
internal const val SEVERAL = ""

/** What is said once the songs of `what` are here; `failed`: how many couldn't be. */
fun arrivedSays(what: String, failed: Int): String = when (failed) {
  0 -> if (what == SEVERAL) "What you downloaded is on this $DEVICE now." else "On this $DEVICE now: $what"
  1 -> "1 song couldn’t be downloaded. The others are on this $DEVICE."
  else -> "$failed songs couldn’t be downloaded. The others are on this $DEVICE."
}

/** What a person reads. */
fun Trouble.said(): String = when (this) {
  is Trouble.Gated -> "A login page answers in front of this server."
  is Trouble.Failed -> why.replaceFirstChar { it.uppercaseChar() }
  is Trouble.Refused -> why.replaceFirstChar { it.uppercaseChar() }
}

internal fun note(text: String) {
  Log.i("chorus", text)
}
