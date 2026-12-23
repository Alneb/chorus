package org.chorus.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.SystemClock
import android.util.Log
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.chorus.android.ui.Searched
import uniffi.chorus.Account
import uniffi.chorus.Album
import uniffi.chorus.Artist
import uniffi.chorus.At
import uniffi.chorus.Beside
import uniffi.chorus.Browsed
import uniffi.chorus.Button
import uniffi.chorus.Chorus
import uniffi.chorus.Copying
import uniffi.chorus.Far
import uniffi.chorus.Folder
import uniffi.chorus.Found
import uniffi.chorus.KeepChoice
import uniffi.chorus.Listed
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
import uniffi.chorus.Trouble
import uniffi.chorus.Where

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
data class Past(val listens: List<Listen> = emptyList(), val read: Boolean = false, val end: Boolean = false, val problem: String? = null)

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
  shuffled = false, again = uniffi.chorus.Again.OFF, devices = emptyList(), beside = emptyList(), on = null, movingTo = null,
  connected = false, from = "", problems = emptyList(),
)

private const val LINES = "albums as lines"
private const val WHERE = "part of the library"
private const val GUEST = "guest account"

/** Holds the core, and turns its news into what the screens follow. Nothing here waits on the main thread. */
class Model(private val context: Context) : Listener {
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
  val core = Chorus(context.filesDir.path, "device", this)

  private val _entry = MutableStateFlow<Entry>(Entry.Starting)
  val entry: StateFlow<Entry> = _entry
  private val _player = MutableStateFlow(Heard(QUIET, 0))
  val player: StateFlow<Heard> = _player
  private val _status = MutableStateFlow(Status(Copying.STARTING, Reached.HERE, 0u, 0u, "", 0u, 0u))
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

  /** Only what the person loves is listed. */
  val onlyLoved = MutableStateFlow(false)

  /** The account is a guest's, as the server said last. */
  val guest = MutableStateFlow(kept.getBoolean(GUEST, false))

  private suspend fun readGuest() {
    try {
      guest.value = core.guest()
      kept.edit { putBoolean(GUEST, guest.value) }
    } catch (e: Trouble) {
      note("which account it is: ${e.said()}")
    }
  }

  /** Which part of the library is listed, as it was left. */
  private val chosen = MutableStateFlow(Where.entries.find { it.name == kept.getString(WHERE, null) } ?: Where.ALL)

  /** What is on this phone, as long as the server is away; `null` once another part was chosen meanwhile, and for a
   *  guest, whose phone keeps nothing. */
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

  val past = MutableStateFlow(Past())
  val offer = MutableStateFlow(Offer())
  @Volatile var sought = Sought()
  val answers = Answers()

  /** Moves when pages should be read again. */
  val turn = MutableStateFlow(0)
  val queueTurn = MutableStateFlow(0)

  /** Moves when the server's list of downloads should be read again. */
  val fetchTurn = MutableStateFlow(0)

  /** A line for the bottom of the screen, once. */
  val said = MutableStateFlow<String?>(null)
  /** What can be done about the line that is said; it goes with the line. */
  val remedy = MutableStateFlow<Remedy?>(null)

  /** What is loaded here is counted: the server sends music as set for mobile data. */
  @Volatile private var metered = false

  /** The phone has a network at all. */
  @Volatile private var online = true

  init {
    resume()
    val networks = context.getSystemService(ConnectivityManager::class.java)
    // Without one the callback stays silent.
    online = networks.activeNetwork != null
    networks.registerDefaultNetworkCallback(
      object : ConnectivityManager.NetworkCallback() {
        // Another network: don't wait for the next try.
        override fun onAvailable(network: Network) = online(true)

        // Known now, not when a request has waited long enough.
        override fun onLost(network: Network) = online(false)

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
        read()
        readGuest()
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
    network()
    scope.launch {
      // First, so a guest doesn't see tabs that go again.
      withTimeoutOrNull(3_000) { readGuest() }
      core.account()?.let { _entry.value = Entry.In(it) }
      read()
    }
  }

  fun signOut() = attempt {
    core.signOut()
    readings.clear()
    _lists.value = Lists()
    _part.value = Portion(Where.ALL, Lists())
    pages.withLock { past.value = Past() }
    offer.value = Offer()
    sought = Sought()
    answers.forget()
    Searched.forget(context)
    guest.value = false
    kept.edit { remove(GUEST) }
    _player.value = Heard(QUIET, 0)
    _entry.value = Entry.SignedOut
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

  /** Something that may fail, and what follows on the screen when it didn't. */
  fun then(work: suspend () -> Unit, done: () -> Unit) = attempt {
    work()
    withContext(Dispatchers.Main) { done() }
  }

  /** Another order; the same one again turns round. */
  fun sort(list: Browsed, by: String) {
    val now = sorting.value.getValue(list)
    val new = Sorting(by, by == now.by && !now.reversed)
    sorting.update { it + (list to new) }
    kept.edit { putString(list.name, new.by).putBoolean("${list.name} turned", new.reversed) }
    scope.launch { read() }
  }

  fun asLines(on: Boolean) {
    asLines.value = on
    kept.edit { putBoolean(LINES, on) }
  }

  fun steer(app: Beside, button: Button) = attempt { core.steerApp(app.device, button) }
  fun love(song: Song) = attempt { core.love(song.id, !song.loved) }
  fun loveAll(songs: List<String>) = attempt {
    val had = lists.value.songs.filter { it.loved }.map { it.id }.toSet()
    for (id in songs) core.love(id, true)
    backTaking("Loved ${if (songs.size == 1) "1 song" else "${songs.size} songs"}") { attempt { for (id in songs - had) core.love(id, false) } }
  }
  /** `within`: the folder it goes into; it is made all the same when it can't be put there. */
  fun makePlaylist(name: String, with: Place?, within: Folder? = null, made: (String) -> Unit = {}) = attempt {
    val id = core.makePlaylist(name, with)
    said.value = within?.let { putIn(id, name, it) } ?: "Made $name"
    withContext(Dispatchers.Main) { made(id) }
  }
  fun makeSmartPlaylist(name: String, within: Folder? = null, made: (String) -> Unit) = attempt {
    val id = core.makeSmartPlaylist(name)
    within?.let { said.value = putIn(id, name, it) }
    withContext(Dispatchers.Main) { made(id) }
  }
  /** A playlist just made goes into its folder; what to say of it. */
  private suspend fun putIn(id: String, name: String, folder: Folder): String = try {
    core.putInFolder(id, folder.id)
    "Made $name in ${folder.name}"
  } catch (e: Trouble) {
    "Made $name, but not in ${folder.name}: ${e.said()}"
  }

  fun addTo(playlist: Playlist, place: Place) = attempt {
    val added = core.addToPlaylist(playlist.id, place)
    backTaking("Added to ${playlist.name}") { attempt { core.takeOut(playlist.id, added) } }
  }
  /** Not twice by mistake; twice when asked. */
  fun hasAlready(playlist: Playlist, name: String, place: Place) {
    val text = "${playlist.name} has $name already"
    remedy.value = Remedy(text, "Add again") { addTo(playlist, place) }
    said.value = text
  }
  /** The server knows where it stood: without it there is no way back to offer. */
  fun takeOut(playlist: String, entry: String, name: String) = attempt {
    core.takeOut(playlist, listOf(entry))
    val text = "Taken out: $name"
    if (status.value.reached == Reached.HERE) backTaking(text) { attempt { core.putBack(playlist) } } else said.value = text
  }
  /** On failure the page is read again, so the row goes back where the server has it. */
  fun moveInPlaylist(id: String, entry: String, before: String?) = attempt {
    try {
      core.moveInPlaylist(id, entry, before)
    } finally {
      turn.update { it + 1 }
    }
  }
  /** Look at a playlist in another order; the same one again turns round. It plays in the order shown. */
  fun sortPlaylist(id: String, by: String) = attempt { core.sortPlaylist(id, by) }

  /** The order on the screen becomes the playlist's own. */
  fun saveOrder(id: String) = attempt {
    core.saveOrder(id)
    said.value = "Saved. “Changes” in the playlist’s menu takes it back."
  }
  fun renamePlaylist(id: String, name: String) = attempt { core.renamePlaylist(id, name) }
  fun deletePlaylist(id: String, gone: () -> Unit) = attempt {
    core.deletePlaylist(id)
    backTaking("Deleted. For 30 days it can also come back at the end of your playlists.") { attempt { core.restorePlaylist(id, true) } }
    withContext(Dispatchers.Main) { gone() }
  }
  fun copyPlaylist(id: String, name: String, made: (String) -> Unit) = attempt {
    val copy = core.copyPlaylist(id, name)
    withContext(Dispatchers.Main) { made(copy) }
  }
  fun lovePlaylist(id: String) = attempt { said.value = core.lovePlaylist(id) }
  fun hate(song: Song) = attempt {
    core.hate(song.id, !song.hated)
    backTaking("${if (song.hated) "No longer hated" else "Hated"}: ${song.title}") {
      attempt { if (song.loved) core.love(song.id, true) else core.hate(song.id, song.hated) }
    }
  }
  fun rate(place: Place, stars: Int) = attempt { core.rate(place, stars.toUByte()) }
  fun star(place: Place, on: Boolean) = attempt { core.star(place, on) }
  fun refuse(artist: String, name: String, on: Boolean) = attempt {
    core.refuse(artist, on)
    said.value = if (on) "$name is never suggested, shuffled or put in a mix again." else "$name is back in suggestions, shuffles and mixes."
  }
  fun hide(place: Place, on: Boolean, name: String) = attempt {
    core.hide(place, on)
    backTaking("${if (on) "Kept out of shuffle" else "Back in shuffle"}: $name") { attempt { core.hide(place, !on) } }
  }
  fun changeKeeping(to: KeepChoice) = attempt { core.changeKeeping(to) }
  fun keep(place: Place, on: Boolean) = attempt { core.keep(place, on) }

  /** What was played, for the home screen. Without the server it stays as it was. */
  suspend fun readHeard() {
    try {
      core.readHeard()
    } catch (e: Trouble) {
      note("what was played: ${e.said()}")
    }
  }

  /** The newest listens, before those already read. */
  suspend fun readPast() = reading { past ->
    val new = core.history("", null)
    // The two meet, or what was read before is too old to follow on.
    val rest = past.listens.dropWhile { it.id != new.lastOrNull()?.id }.drop(1)
    Past(new + rest, read = true, end = if (rest.isEmpty()) new.isEmpty() else past.end)
  }

  suspend fun readOlder() = reading { past ->
    val older = core.history("", past.listens.lastOrNull()?.atMs)
    past.copy(listens = past.listens + older, end = older.isEmpty(), problem = null)
  }

  /** The next page of what was played that has these words. */
  suspend fun seekPast(words: String, found: Past): Past = try {
    val older = core.history(words, found.listens.lastOrNull()?.atMs)
    Past(found.listens + older, read = true, end = older.isEmpty())
  } catch (e: Trouble) {
    found.copy(read = true, problem = e.said())
  }

  /** Listens taken out of the history since the app opened: a list that was read before leaves them out. */
  val forgotten = MutableStateFlow<Set<String>>(emptySet())

  /** The history is read and changed in turn: what was asked for earlier must not put back what went since. */
  private val pages = Mutex()

  private suspend fun reading(next: suspend (Past) -> Past) = pages.withLock {
    try {
      past.value = next(past.value)
    } catch (e: Trouble) {
      past.update { it.copy(read = true, problem = e.said()) }
    }
  }

  fun forget(listen: Listen) = attempt {
    core.forgetListen(listen.id)
    pages.withLock { past.update { p -> p.copy(listens = p.listens.filter { it.id != listen.id }) } }
    forgotten.update { it + listen.id }
    said.value = "Taken out of your history"
  }

  /** Play a place, from the row tapped if one was. What can't play now is said. */
  fun play(place: Place, at: At? = null, shuffle: Boolean = false) {
    core.play(place, at, shuffle)?.let { said.value = it }
  }

  /** Go to a row of the queue. */
  fun jump(entry: ULong) {
    core.jump(entry)?.let { said.value = it }
  }

  /** Play a listen, looking for its song first when only its name is known. */
  fun play(listen: Listen) {
    val song = listen.song
    if (song != null) return play(Place.Song(song.id))
    said.value = "Looking for ${listen.title}…"
    attempt {
      val found = core.findListen(listen.key)
      val problem = found?.let { core.play(Place.Song(it.song), null, false) }
      said.value = when {
        problem != null -> problem
        found == null -> "“${listen.title}” wasn’t found on the streaming services."
        found.sure -> null
        else -> "Playing the best guess: “${found.title}” by ${found.artist}."
      }
    }
  }

  private val readings = Readings { core.latin(it) }

  /** A name of another script in Latin letters, once it is known. */
  fun latin(text: String): String? = readings.of(text, scope)

  /** Discover's shelves: they stay for a while, so that coming back finds them as they were. */
  suspend fun readOffer() {
    val had = offer.value
    val now = SystemClock.elapsedRealtime()
    if (had.shelves.isNotEmpty() && now - had.at < 30 * 60_000) return
    try {
      offer.value = Offer(core.discover(), read = true, at = now)
    } catch (e: Trouble) {
      offer.update { it.copy(problem = e.said()) }
    }
  }

  fun dismiss(artist: String, on: Boolean) = attempt {
    core.dismiss(artist, on)
    offer.update { it.copy(gone = if (on) it.gone + artist else it.gone - artist) }
  }

  /** Play a list whose songs may not be here. `from`: the song tapped. */
  fun playListed(songs: List<Listed>, from: Int?, shuffle: Boolean, place: Place? = null) {
    val first = songs.getOrNull(from ?: 0) ?: return
    if (first.play.startsWith("find ")) said.value = "Looking for ${first.title}…"
    attempt { core.playListed(songs.map { it.play }, from?.toUInt(), shuffle, place)?.let { said.value = it } }
  }

  /** Give a listed song its place here, then go on with it. */
  fun place(listed: Listed, then: (Song) -> Unit) = attempt {
    val song = core.placeListed(listed.play)
    withContext(Dispatchers.Main) { then(song) }
  }

  /** All of them that can be had, for the queue or a playlist. */
  fun placeAll(songs: List<Listed>, then: (Place) -> Unit) = attempt {
    val far = songs.count { it.song == null }
    if (far > 0) said.value = "Looking for ${if (far == 1) "1 song" else "$far songs"}…"
    var why: Trouble? = null
    val ids = songs.mapNotNull { s ->
      s.song?.id ?: try {
        core.placeListed(s.play).id
      } catch (e: Trouble) {
        why = e
        null
      }
    }
    if (ids.isEmpty()) why?.let { throw it } ?: return@attempt
    val left = songs.size - ids.size
    withContext(Dispatchers.Main) { then(Place.Picked(ids)) }
    if (left > 0) said.value = if (left == 1) "1 song of it couldn’t be found." else "$left songs of it couldn’t be found."
  }

  fun save(album: Far, then: () -> Unit) = attempt {
    said.value = "Saving ${album.title}…"
    said.value = core.saveFar(album.at)
    withContext(Dispatchers.Main) { then() }
  }

  /** Play a mix around this song, album or artist. */
  fun mix(place: Place) = attempt { if (!core.mix(place)) said.value = "Nothing like it is in your library." }

  /** Into the queue, and a word that it is. */
  fun enqueue(place: Place, next: Boolean, name: String) {
    core.enqueue(place, next)
    backTaking(if (next) "Plays next: $name" else "In the queue: $name")
  }

  /** Out of the queue, and a word with the way back. */
  fun unqueue(entry: ULong, name: String) {
    core.unqueue(entry)
    backTaking("Out of the queue: $name")
  }

  fun clearQueued() {
    core.clearQueued()
    backTaking("What you queued is cleared")
  }

  /** Say what was done, and offer to take it back: `undo`, to the queue when nothing else is said. */
  private fun backTaking(text: String, undo: () -> Unit = core::takeBack) {
    remedy.value = Remedy(text, "Undo", undo)
    said.value = text
  }

  fun keepAll(places: List<Place>) = attempt { core.keepAll(places) }

  /** Albums in full, also the songs of them nobody played yet; of the rest what is known. */
  fun ownAll(places: List<Place>) = attempt {
    val (albums, rest) = places.partition { it is Place.Album }
    var n = 0
    if (rest.isNotEmpty()) n += core.own(Place.Picked(core.songsOf(rest))).toInt()
    if (albums.isNotEmpty()) {
      // Those already known answer the press; the rest of each album is looked for after them.
      n += core.own(Place.Picked(core.songsOf(albums))).toInt()
      said.value = "The server is downloading $n of these songs, and looks for the rest of ${if (albums.size == 1) "the album" else "the albums"}."
      for (a in albums) core.ownAlbum((a as Place.Album).id)
    } else said.value = if (n == 0) "There is nothing to download." else "The server is downloading ${if (n == 1) "1 song" else "$n songs"}."
  }

  /** Have the server fetch the files of what only streams. */
  fun own(place: Place) = attempt {
    val n = core.own(place).toInt()
    said.value = if (n == 0) "There is nothing to download." else "The server is downloading ${if (n == 1) "1 song" else "$n songs"}."
  }

  /** The whole of an album: what is known of it at once, then the songs nobody played yet. */
  fun ownAlbum(id: String) = attempt {
    val known = core.own(Place.Album(id)).toInt()
    if (known > 0) said.value = "The server is downloading ${if (known == 1) "1 song" else "$known songs"}, and looks for the rest of the album."
    val rest = core.ownAlbum(id)
    if (known == 0) said.value = rest
  }

  /** The lists are read and corrected in turn: one read before the core's news must not be put down after it. */
  private val listing = Any()

  private fun sorted(list: Browsed) = sorting.value.getValue(list)
  private fun listed(at: Where) = Lists(
    core.albums(sorted(Browsed.ALBUMS), at), core.artists(sorted(Browsed.ARTISTS), at), core.playlists(sorted(Browsed.PLAYLISTS), at),
    core.songs(sorted(Browsed.SONGS), at), core.folders(), read = true,
  )

  private fun readPart() = synchronized(listing) {
    val at = where.value
    _part.value = Portion(at, if (at == Where.ALL) _lists.value else listed(at))
  }

  private fun read() = synchronized(listing) {
    _lists.value = listed(Where.ALL)
    readPart()
    turn.update { it + 1 }
  }

  // ---- the core's news, from its own threads ----

  override fun player(player: Player) {
    player.problems.firstOrNull { it !in _player.value.player.problems }?.let { said.value = it }
    _player.value = Heard(player, SystemClock.elapsedRealtime())
  }

  override fun status(status: Status) {
    val before = _status.value
    _status.value = status
    if ((before.reached == Reached.HERE) != (status.reached == Reached.HERE)) {
      away = Where.PHONE.takeIf { status.reached != Reached.HERE && !guest.value }
      where.value = away ?: chosen.value
      scope.launch { readPart() }
    }
    if (before.left == 0u && status.left > 0u) KeepJob.ask(context)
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
          it.copy(albums = core.albums(sorted(Browsed.ALBUMS), at), artists = core.artists(sorted(Browsed.ARTISTS), at), playlists = core.playlists(sorted(Browsed.PLAYLISTS), at))
        }
        // A song that came or went may change which rows a part has.
        readPart()
        turn.update { it + 1 }
        queueTurn.update { it + 1 }
      }
      News.Queue -> queueTurn.update { it + 1 }
      News.Fetches -> fetchTurn.update { it + 1 }
    }
  }

  override fun now(now: Now) = PlaybackService.hear(context, now)
}

/** A button beside the line `about`. */
class Remedy(val about: String, val does: String, val act: () -> Unit)

/** What a person reads. */
fun Trouble.said(): String = when (this) {
  is Trouble.Gated -> "A login page answers in front of this server."
  is Trouble.Failed -> why
}

internal fun note(text: String) {
  Log.i("chorus", text)
}
