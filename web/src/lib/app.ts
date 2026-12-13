// In the Tauri app (docs/design/APP.md) the client core answers instead of the network: API calls
// go to the core over IPC, pictures come through the core's `chorus-media` scheme, and the server's
// pushes arrive from the core's socket. In the browser none of this runs.
import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Push } from "./api/client";

/** Running inside the app. */
export const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * openapi-fetch's `fetch`, in the app: the request goes to the core (`api` in apps/chorus), which
 * sends it with the device key. Without the server it answers 503; the mirror's answers come next
 * (APP.md §3).
 *
 * The answer is binary: two bytes of status, one byte of content-type length, the content type,
 * then the body.
 */
export async function appFetch(request: Request): Promise<Response> {
  const url = new URL(request.url);
  const body = request.method === "GET" || request.method === "HEAD" ? new Uint8Array() : new Uint8Array(await request.arrayBuffer());
  const raw = await invoke<ArrayBuffer>("api", body, {
    headers: {
      "x-method": request.method,
      "x-path": url.pathname + url.search,
      "x-content-type": request.headers.get("content-type") ?? "",
    },
  });
  const bytes = new Uint8Array(raw);
  const view = new DataView(raw);
  const status = view.getUint16(0);
  const typeLength = view.getUint8(2);
  const type = new TextDecoder().decode(bytes.subarray(3, 3 + typeLength));
  const rest = bytes.subarray(3 + typeLength);
  const empty = status === 204 || status === 304;
  return new Response(empty ? null : rest, { status, headers: type === "" ? {} : { "content-type": type } });
}

/** A picture the server gave as a relative URL, fetched through the core in the app. */
export function mediaUrl(url: string): string {
  if (!inApp || !url.startsWith("/")) return url;
  return convertFileSrc(url.slice(1), "chorus-media");
}

/** The core's copy of each push from the server's event socket. */
export function onPush(take: (push: Push) => void): void {
  const channel = new Channel<Push>();
  channel.onmessage = take;
  void invoke("pushes", { channel });
}
