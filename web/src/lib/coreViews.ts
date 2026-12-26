import { Channel } from "@tauri-apps/api/core";

/** Where the app's core sends every view of one thing: each is shown as it comes. */
export function showing<T>(show: (view: T) => void): Channel<T> {
  const views = new Channel<T>();
  views.onmessage = show;
  return views;
}
