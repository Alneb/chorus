// The audio CD in this computer's own drive, in the desktop app only (DISCOVERY.md, "CDs"): the app says what the disc
// says of itself (`disc_views` in apps/chorus), the server which album that is, and the songs play from the drive.
import { Channel, invoke } from "@tauri-apps/api/core";
import { api, type Schemas } from "./api/client";
import { inApp } from "./app";
import { learn, must } from "./data";
import { count } from "./format";
import { player } from "./player";
import { standing } from "./standing.svelte";

type Contents = Schemas["DiscContents"];
type Song = Schemas["DiscSongDto"];
/** `Progress` and `Copied` in the core's `disc_copy`. */
interface Progress { done: number; songs: number; percent: number; waits: boolean }
interface Copied { songs: number; verified: number }

class Drive {
  /** The disc's songs, once the server knows them. */
  songs: readonly Song[] = $state.raw([]);
  /** Nobody knows the disc: where to tell MusicBrainz of it. */
  tell: string | undefined = $state();
  /** It is in the library already. */
  copied = $state(false);
  /** How far its copy is, while it is copied. */
  copying: Progress | null = $state.raw(null);
  /** The server couldn't be asked. */
  trouble: string | undefined = $state();
  #disc: Contents | null = null;
  #started = false;

  start(): void {
    if (!inApp || standing.guest || this.#started) return;
    this.#started = true;
    const discs = new Channel<Contents | null>();
    discs.onmessage = (disc) => {
      this.#disc = disc;
      this.songs = [];
      this.tell = undefined;
      this.copied = false;
      void this.look();
    };
    void invoke("disc_views", { channel: discs });
    const copies = new Channel<Progress | null>();
    copies.onmessage = (now) => {
      const over = this.copying !== null && now === null;
      this.copying = now;
      // Its songs are files now, or some of them.
      if (over) void this.look();
    };
    void invoke("disc_copy_views", { channel: copies });
  }

  /** Ask which album the disc is. */
  readonly look = async (): Promise<void> => {
    const disc = this.#disc;
    this.trouble = undefined;
    if (disc === null) return;
    try {
      const looked = must(await api.POST("/api/discs/look", { body: disc }));
      // Another disc was put in meanwhile.
      if (this.#disc !== disc) return;
      await this.#hand(disc, looked.songs);
      this.songs = looked.songs;
      this.tell = looked.tell_url ?? undefined;
      this.copied = looked.copied;
    } catch (e) {
      if (this.#disc === disc) this.trouble = e instanceof Error ? e.message : String(e);
    }
  };

  /** The player gets these songs from the drive. */
  async #hand(disc: Contents, songs: readonly Song[]): Promise<void> {
    await invoke("disc_songs", { disc, songs });
  }

  /** Copy it into the library; answers at the end what to say of it. */
  async copy(): Promise<string | undefined> {
    const copied = await invoke<Copied | null>("disc_copy", { disc: this.#disc }).catch((e: unknown) => {
      throw e instanceof Error ? e : new Error(String(e));
    });
    if (copied === null) return undefined;
    const { songs, verified } = copied;
    return `Copied ${count(songs, "song")}${verified === songs ? ", all checked" : verified > 0 ? `, ${verified.toLocaleString()} checked` : ""}`;
  }

  readonly stop = (): void => { void invoke("disc_copy_stop"); };

  async play(from = 0): Promise<void> {
    const { songs } = this;
    if (this.#disc === null) return;
    await this.#hand(this.#disc, songs);
    const tracks = songs.map((s) => s.track);
    learn(tracks);
    player.play({ kind: "mix" }, tracks.map((t) => t.id), from);
  }
}

export const drive = new Drive();
