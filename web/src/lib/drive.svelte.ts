// The audio CD in this computer's own drive, in the desktop app only (DISCOVERY.md, "CDs"): the app says what the disc
// says of itself (`disc_views` in apps/chorus), the server which album that is, and the songs play from the drive.
import { Channel, invoke } from "@tauri-apps/api/core";
import { api, type Schemas } from "./api/client";
import { inApp } from "./app";
import { learn, must } from "./data";
import { player } from "./player";
import { standing } from "./standing.svelte";

type Contents = Schemas["DiscContents"];
type Song = Schemas["DiscSongDto"];

class Drive {
  /** The disc's songs, once the server knows them. */
  songs: readonly Song[] = $state.raw([]);
  /** Nobody knows the disc: where to tell MusicBrainz of it. */
  tell: string | undefined = $state();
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
      void this.look();
    };
    void invoke("disc_views", { channel: discs });
  }

  /** Ask which album the disc is. */
  readonly look = async (): Promise<void> => {
    const disc = this.#disc;
    this.songs = [];
    this.tell = this.trouble = undefined;
    if (disc === null) return;
    try {
      const looked = must(await api.POST("/api/discs/look", { body: disc }));
      // Another disc was put in meanwhile.
      if (this.#disc !== disc) return;
      await this.#hand(disc, looked.songs);
      this.songs = looked.songs;
      this.tell = looked.tell_url ?? undefined;
    } catch (e) {
      if (this.#disc === disc) this.trouble = e instanceof Error ? e.message : String(e);
    }
  };

  /** The player gets these songs from the drive. */
  async #hand(disc: Contents, songs: readonly Song[]): Promise<void> {
    await invoke("disc_songs", { disc, songs });
  }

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
