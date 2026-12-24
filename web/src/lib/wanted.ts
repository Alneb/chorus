// The list of music to get (DISCOVERY.md, "Wanted"): an album goes on it from any menu, and is crossed off by itself
// once it is here.
import { api, type Schemas } from "./api/client";
import { must, mustBeDone } from "./data";
import { notices, type Offer } from "./notices.svelte";
import { router } from "./router.svelte";

export type WantedAlbum = Schemas["WantedAlbumDto"];

const open: Offer = { label: "Open", act: () => { router.go({ page: "wanted" }); return Promise.resolve(); } };

export const wanted = async (): Promise<Schemas["WantedDto"]> => must(await api.GET("/api/wanted"));

/** `at`: its page's address. What is here already is wanted in better quality. */
export async function want(at: string): Promise<void> {
  const album = must(await api.POST("/api/wanted", { body: { at } }));
  notices.say(album.better ? `Wanted in better quality: ${album.title}` : `Wanted: ${album.title}`, open);
}

export async function forget(id: number): Promise<void> {
  mustBeDone(await api.DELETE("/api/wanted/{id}", { params: { path: { id } } }));
}

/** Their new albums come to the list. */
export async function follow(at: string, name: string): Promise<void> {
  const artist = must(await api.POST("/api/wanted/artists", { body: { at, name } }));
  notices.say(`New albums by ${artist.name} will be on your Wanted list.`, open);
}

export async function unfollow(id: number): Promise<void> {
  mustBeDone(await api.DELETE("/api/wanted/artists/{id}", { params: { path: { id } } }));
}
