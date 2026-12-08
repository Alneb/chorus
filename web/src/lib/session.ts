// How the web UI gets a signed-in user: ask `/api/me`; without a session, ask the server what it
// offers (`/api/auth/methods`, which depends on the deployment mode) and act on it.
import { api, type Schemas } from "./api/client";

export type Me = Schemas["Me"];
export type AuthMethods = Schemas["AuthMethods"];

/** What the page shows (or does) next. */
export type Entry =
  | { kind: "signed-in"; me: Me }
  | { kind: "redirect"; to: string }
  | { kind: "password-form" }
  | { kind: "problem"; message: string };

/** The first login method the UI can use, by the server's order of preference. */
export function entryFor(m: AuthMethods): Entry {
  if (m.redirect_to_idp) {
    return { kind: "redirect", to: "/auth/oidc/login" };
  }
  for (const method of m.methods) {
    switch (method) {
      case "password":
        return { kind: "password-form" };
      case "oidc":
        return { kind: "redirect", to: "/auth/oidc/login" };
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

/** Find out who is signed in, or what to do about it. */
export async function resolveEntry(): Promise<Entry> {
  const me = await api.GET("/api/me");
  if (me.data !== undefined) {
    return { kind: "signed-in", me: me.data };
  }
  if (me.response.status !== 401) {
    return { kind: "problem", message: `chorus answered ${String(me.response.status)} to /api/me.` };
  }
  const methods = await api.GET("/api/auth/methods");
  if (methods.data === undefined) {
    return { kind: "problem", message: "Could not ask chorus how to sign in." };
  }
  return entryFor(methods.data);
}
