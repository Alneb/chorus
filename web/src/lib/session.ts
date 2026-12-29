// How the web UI gets a signed-in user: ask `/api/me`; without a session, ask the server what it
// offers (`/api/auth/methods`, which depends on the deployment mode) and act on it.
import { answered } from "./trouble";
import { api, type Schemas } from "./api/client";
import { forgetLasting, lastingFor } from "./lasting";
import { live } from "./live.svelte";
import { BORN, readStored, SEARCHED, writeStored } from "./stored";

export type Me = Schemas["Me"];

/** Whether they may put songs in the library; a server from before libraries of one's own says only who corrects it. */
export const adds = (me: Me): boolean => me.adds ?? me.curate;
export type AuthMethods = Schemas["AuthMethods"];

/** What the page shows (or does) next. */
export type Entry =
  | { kind: "signed-in"; me: Me }
  | { kind: "redirect"; to: string }
  | { kind: "password-form" }
  | { kind: "problem"; message: string };

/**
 * The OIDC login URL; with `returnTo` (a same-origin path such as `/pair?code=…`) the browser
 * comes back there afterwards. The server accepts only same-origin paths and ignores anything else.
 */
export function oidcLogin(returnTo?: string): string {
  return returnTo === undefined ? "/auth/oidc/login" : `/auth/oidc/login?return_to=${encodeURIComponent(returnTo)}`;
}

/** The first login method the UI can use, by the server's order of preference. */
export function entryFor(m: AuthMethods, returnTo?: string): Entry {
  if (m.redirect_to_idp) {
    return { kind: "redirect", to: oidcLogin(returnTo) };
  }
  for (const method of m.methods) {
    switch (method) {
      case "password":
        return { kind: "password-form" };
      case "oidc":
        return { kind: "redirect", to: oidcLogin(returnTo) };
      case "proxy":
        // The proxy should have signed the browser in before the request reached chorus.
        return {
          kind: "problem",
          message:
            "The reverse proxy did not vouch for you (mode proxy-header). Sign in at the proxy, or ask the admin to check that your account exists in chorus.",
        };
      default: {
        const unreachable: never = method;
        return unreachable;
      }
    }
  }
  return { kind: "problem", message: `This server (mode ${m.mode}) offers no browser login.` };
}

const LAST = "chorus.me";

/** Who was signed in the last time. The app opens as them at once and without the server, which is asked
    all the same; a browser waits, as its session may be somebody else's by now. */
export function lastSignedIn(): Me | undefined {
  const { user, admin, curate, adds: own, manage, standing, device } = readStored(LAST);
  if (typeof user !== "string") return undefined;
  void lastingFor(user);
  return { user, via: "device", admin: admin === true, curate: curate === true, adds: (own ?? curate) === true, manage: manage === true, standing: standing === "guest" ? "guest" : "member", device: typeof device === "string" ? device : null };
}

/** Find out who is signed in, or what to do about it; a login comes back to `returnTo`. */
export async function resolveEntry(returnTo?: string): Promise<Entry> {
  // Asked together, and both waited for: what the pages read afterwards is no older than the log's place here.
  const [me, log] = await Promise.all([
    api.GET("/api/me"),
    api.GET("/api/sync", { params: { query: { since: Number.MAX_SAFE_INTEGER, limit: 1 } } }).catch(() => undefined),
  ]);
  if (me.data !== undefined) {
    if (log?.data !== undefined) live.from(log.data.cursor, log.data.mark ?? undefined);
    void lastingFor(me.data.user);
    writeStored(LAST, me.data);
    return { kind: "signed-in", me: me.data };
  }
  if (me.response.status !== 401) {
    return { kind: "problem", message: answered(me.response) };
  }
  const methods = await api.GET("/api/auth/methods");
  if (methods.data === undefined) {
    return { kind: "problem", message: answered(methods.response) };
  }
  return entryFor(methods.data, returnTo);
}

/** Where a sign-out lands: a page that says so, instead of signing straight back in. */
export const SIGNED_OUT = "/signed-out";

/**
 * Sign out. In the app: the server revokes this app's key and the stored login is forgotten.
 * In a browser: only chorus's own session ends; the identity provider's (Authelia, and the
 * accounts parked in its switcher) is left alone, so other apps stay signed in.
 */
export async function signOut(): Promise<void> {
  const { inApp } = await import("./app");
  await forgetLasting();
  writeStored(LAST, {});
  writeStored(SEARCHED, {});
  writeStored(BORN, {});
  if (inApp) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("sign_out");
    window.location.assign("/");
    return;
  }
  await api.POST("/auth/logout");
  window.location.assign(SIGNED_OUT);
}
