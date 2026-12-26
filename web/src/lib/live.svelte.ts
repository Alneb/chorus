// The one socket to the server: what changed (sync) and the shared player (Connect, CONNECT.md).
import { api, type ClientMsg, type Push, type Schemas } from "./api/client";
import { inApp, onPush } from "./app";
import { apps } from "./apps.svelte";
import { changes } from "./changes.svelte";
import { curation } from "./curation.svelte";
import { must, type Changed } from "./data";
import { downloading } from "./downloading.svelte";
import { Owed } from "./owed";
import { libraryChange, merged } from "./staleness";
import { MARKS, marks, type Mark } from "./marks.svelte";
import { Meeting } from "./meeting";
import { Pulse } from "./pulse";
import { streaming } from "./streaming.svelte";
import { look } from "./upgrade";

export type Endpoint = Schemas["EndpointView"];
export type Shared = Extract<Push, { type: "player" }>;
export type Order = Extract<Push, { type: "command" }>["command"];

interface Player {
  /** The queue was edited, here or elsewhere. `restored`: the server began another history (a backup), so its queue
      counts though its number may be lower. */
  queueChanged: (restored?: boolean) => void;
  /** The queue as an edit just left it. The app's core sees to its own. */
  queueIs?: (queue: Schemas["QueueDto"]) => void;
  command: (order: Order) => void;
  shared: (view: Shared) => void;
  /** The socket is open again (or for the first time), and this device announced. */
  back: () => void;
  /** Whether it sounds here. */
  sounds?: () => boolean;
  /** Something asked of Connect failed. */
  refused: (why: string) => void;
}

/** "Firefox on Linux", for the device list. */
function browserName(): string {
  const ua = navigator.userAgent;
  const browser = ua.includes("Firefox") ? "Firefox" : ua.includes("Edg/") ? "Edge" : ua.includes("Chrome") ? "Chrome" : "Safari";
  const system = ua.includes("Android")
    ? "Android"
    : /iPhone|iPad/.test(ua)
      ? "iOS"
      : ua.includes("Mac")
        ? "Mac"
        : ua.includes("Windows")
          ? "Windows"
          : "Linux";
  return `${browser} on ${system}`;
}

/** After a read of the changes that failed. */
const READ_AGAIN = 5000;
/** A question a sleeping line swallowed is given up after this: while it waits, no other change is read. */
const ANSWERS_WITHIN = 30_000;
/** Tells the server that a new connection takes this one's place: this device hasn't left. */
const REPLACED = 4000;
/** How often the socket is looked at. */
const LOOK_EVERY = 10_000;

class Live {
  /** Whether the server can be reached. In the app the core says so, and nothing is wrong until it does. */
  connected = $state(inApp);
  /** Why it can't, when that is known. */
  trouble: string | undefined = $state();
  /** A login page answers for the server: the app can sign in there. */
  loginPage = $state(false);
  me: number | undefined = $state();
  endpoints: Endpoint[] = $state.raw([]);

  /** Names this page to the server when its socket breaks and comes back: still the same device. */
  readonly #instance = Array.from(crypto.getRandomValues(new Uint32Array(4)), (n) => n.toString(36)).join("-");
  #retry: ReturnType<typeof setTimeout> | undefined;
  #socket: WebSocket | undefined;
  readonly #pulse = new Pulse();
  /** While a new connection isn't known as this device yet. */
  #meeting: Meeting<Shared> | undefined;
  #player: Player | undefined;
  #cursor: number | undefined;
  /** What the server marked that cursor with: it tells its history from that of a restored backup. */
  #mark: number | undefined;
  /** The first connection of this page was made. */
  #greeted = false;
  readonly #marks = new Owed<Mark>((mark) => marks.load([mark]));
  #reading = false;
  #quiet: ReturnType<typeof setTimeout> | undefined;
  /** Library changes not yet told to the pages (see `#library`). */
  #pending: Changed | undefined;
  #again = false;
  #wait = 1000;

  start(player: Player): void {
    this.#player = player;
    for (const mark of MARKS) this.#marks.ask(mark);
    if (inApp) {
      // The core holds the socket and is this device on Connect; the page only hears it.
      onPush((push) => {
        this.#take(push);
      });
    } else {
      this.#open();
      // A tab nobody looks at is frozen after some minutes, and music sent here would wait for a click on it; one that
      // holds a lock isn't.
      if ("locks" in navigator) void navigator.locks.request(`chorus-${this.#instance}`, () => new Promise(() => undefined)).catch(() => undefined);
      // Closed cleanly, a page that goes isn't waited for.
      window.addEventListener("pagehide", () => this.#socket?.close(1000));
      window.addEventListener("online", this.#now);
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState === "visible" && (!this.connected || this.#pulse.isGone(Date.now()))) this.#now();
      });
      setInterval(() => {
        if (this.#pulse.isGone(Date.now())) this.#now();
      }, LOOK_EVERY);
    }
  }

  /** The app's core found out. Once the server is back, what came from this device meanwhile is asked again. */
  heard(connected: boolean, trouble: string | null, loginPage = false): void {
    const back = connected && !this.connected;
    this.connected = connected;
    this.trouble = trouble ?? undefined;
    this.loginPage = loginPage;
    if (!back) return;
    for (const kind of ["library", "playlists", "history"] as const) changes.heard(kind);
    for (const mark of MARKS) this.#marks.ask(mark);
  }

  /** Where the server's log was before anything of this page was asked for: what changes after that is news to it. */
  from(cursor: number, mark: number | undefined): void {
    if (this.#cursor !== undefined) return;
    this.#cursor = cursor;
    this.#mark = mark;
  }

  /** The browser's own messages; in the app the core speaks for the device. */
  send(message: ClientMsg): void {
    if (this.#socket?.readyState === WebSocket.OPEN) this.#socket.send(JSON.stringify(message));
  }

  /** Another network, or someone is looking: don't wait for the next try. */
  readonly #now = (): void => {
    if (this.#socket?.readyState === WebSocket.CONNECTING) return;
    this.#wait = 1000;
    this.#open();
  };

  #open(): void {
    clearTimeout(this.#retry);
    const before = this.#socket;
    const socket = new WebSocket(`${window.location.origin.replace(/^http/, "ws")}/api/events`);
    this.#socket = socket;
    this.#pulse.opened();
    before?.close(REPLACED);
    socket.addEventListener("open", () => {
      this.#wait = 1000;
      this.connected = true;
      this.#meeting = new Meeting();
      this.send({ type: "announce", name: browserName(), can_play: true, instance: this.#instance });
      this.#player?.back();
    });
    socket.addEventListener("message", (e: MessageEvent<string>) => {
      // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the server writes these from the same types
      const push: Push = JSON.parse(e.data);
      if (this.#socket === socket) this.#pulse.beat(Date.now(), push.type === "alive");
      this.#take(push);
    });
    socket.addEventListener("close", (e) => {
      if (this.#socket !== socket) return; // another one took its place
      this.connected = false;
      this.me = undefined;
      if (e.code === 4401) {
        // The session ended: the sign-in page takes over.
        window.location.reload();
        return;
      }
      this.#retry = setTimeout(() => {
        this.#open();
      }, this.#wait);
      this.#wait = Math.min(this.#wait * 2, 30_000);
    });
  }

  #take(push: Push): void {
    switch (push.type) {
      case "hello":
        // After a gap in the connection, everything since the last cursor is read.
        if (this.#cursor === undefined) this.#cursor = push.latest;
        else void this.#read();
        this.#marks.retry();
        if (this.#greeted && !inApp) void look(() => this.#player?.sounds?.() ?? false).catch(() => undefined);
        this.#greeted = true;
        // Anything moving now is told next; an empty board is not.
        downloading.connected();
        streaming.heard([]);
        apps.heard([]);
        // One that ended while nobody was told would else run on here for ever.
        curation.scanning(null);
        break;
      case "alive":
        break; // heard already
      case "changed":
        void this.#read();
        break;
      case "welcome":
        if (this.#meeting) this.#meeting.welcome(push.endpoint);
        else this.me = push.endpoint;
        break;
      case "devices":
        this.endpoints = push.endpoints;
        this.#met(this.#meeting?.devices(push.endpoints.map((e) => e.id)));
        break;
      case "queue":
        this.#player?.queueIs?.(push.queue);
        break;
      case "player":
        if (this.#meeting) this.#meeting.player(push);
        else this.#player?.shared(push);
        break;
      case "command":
        this.#player?.command(push.command);
        break;
      case "error":
        console.warn("chorus refused a message:", push.message);
        this.#player?.refused(push.message);
        break;
      case "failed":
        this.#player?.refused(failed(push.failure));
        break;
      case "reviews":
        curation.open = push.open;
        break;
      case "scan":
        curation.scanning(push.progress ?? null);
        break;
      case "downloads":
        downloading.heard(push);
        break;
      case "apps":
        apps.heard(push.apps, push.ready);
        break;
      case "streams":
        streaming.heard(push.items);
        break;
    }
  }

  /** The server knows this device again: what it said of the player counts now. */
  #met(known: ReturnType<Meeting<Shared>["devices"]>): void {
    if (known === undefined) return;
    this.#meeting = undefined;
    this.me = known.me;
    if (known.player !== undefined) this.#player?.shared(known.player);
  }

  /** Read the changes since the cursor, one reader at a time, and tell whoever shows them. */
  async #read(): Promise<void> {
    if (this.#reading) {
      this.#again = true;
      return;
    }
    this.#reading = true;
    try {
      do {
        this.#again = false;
        const mark = this.#mark === undefined ? {} : { mark: this.#mark };
        const page = must(
          await api.GET("/api/sync", { params: { query: { since: this.#cursor ?? 0, ...mark, limit: 500 } }, signal: AbortSignal.timeout(ANSWERS_WITHIN) }),
        );
        this.#cursor = page.cursor;
        this.#mark = page.mark ?? undefined;
        this.#spread(new Set(page.changes.map((c) => c.entity)), page.reset);
        const library = libraryChange(page.changes, page.reset);
        if (library !== undefined) this.#library(library);
        if (page.more) this.#again = true;
      } while (this.#again);
    } catch {
      // A new connection reads by itself; on this one nothing else might come for hours.
      setTimeout(() => {
        if (this.connected) void this.#read();
      }, READ_AGAIN);
    } finally {
      this.#reading = false;
    }
  }

  #spread(entities: Set<string>, all: boolean): void {
    const any = (...names: string[]): boolean => all || names.some((n) => entities.has(n));
    if (any("queue")) this.#player?.queueChanged(all);
    const theirs: readonly [Mark, boolean][] = [["like", any("like")], ["rating", any("rating")], ["star", any("album_star", "artist_star")], ["exclusion", any("exclusion")]];
    for (const [mark, changed] of theirs) {
      if (changed) this.#seen(mark, () => { this.#marks.ask(mark); });
    }
    if (any("alerts")) this.#seen("alerts", () => { changes.alerts++; });
    if (any("like")) this.#seen("likes", () => { changes.likes++; });
    if (any("listen")) this.#seen("history", () => { changes.heard("history"); });
    if (any("playlist")) this.#seen("playlists", () => { changes.heard("playlists"); });
  }

  /** What the pages were not told while nobody looked at them, by kind: once each when somebody does. */
  readonly #unseen = new Map<string, () => void>();

  #seen(kind: string, tell: () => void): void {
    if (document.visibilityState === "visible") {
      tell();
      return;
    }
    if (this.#unseen.size === 0) {
      const look = (): void => {
        if (document.visibilityState !== "visible") return;
        document.removeEventListener("visibilitychange", look);
        const waiting = [...this.#unseen.values()];
        this.#unseen.clear();
        for (const say of waiting) say();
      };
      document.addEventListener("visibilitychange", look);
    }
    this.#unseen.set(kind, tell);
  }

  /** Measuring loudness or fetching lyrics changes song after song for hours: tell the pages at
      once the first time, then at most every half minute, with every id changed meanwhile. */
  #library(changed: Changed): void {
    this.#pending = merged(this.#pending, changed);
    if (this.#quiet !== undefined) return;
    this.#seen("library", () => {
      const now = this.#pending;
      this.#pending = undefined;
      if (now !== undefined) changes.heard("library", now);
    });
    this.#quiet = setTimeout(() => {
      this.#quiet = undefined;
      if (this.#pending !== undefined) this.#library({ all: false, ids: new Set(), files: true });
    }, 30_000);
  }
}

/** Why a handoff or a player failed, in words (the server's `ConnectFailure`). */
function failed(failure: Schemas["ConnectFailure"]): string {
  switch (failure.kind) {
    case "no_answer":
      return `${failure.device} didn't answer, so the music stays where it was.`;
    case "player_lost":
      return `${failure.device} lost its connection.`;
    case "could_not_play": {
      const back = failure.back === null || failure.back === undefined ? "" : ` The music is back on ${failure.back}.`;
      return `${failure.device} couldn't play this: ${failure.why.replace(/\.$/, "")}.${back}`;
    }
  }
}

export const live = new Live();
