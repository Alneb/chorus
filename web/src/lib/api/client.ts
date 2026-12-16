// The typed client for chorusd's native API. Types come from ./schema.ts (generated from the
// server's OpenAPI document; see web/scripts/gen-api.mjs); requests go through openapi-fetch,
// which checks paths, parameters and bodies against those types at compile time.
//
// The browser authenticates with its session cookie (same origin), so no header is set here. In
// the app the core sends each request with the device key instead (../app.ts).
import createClient from "openapi-fetch";
import { appFetch, inApp } from "../app";
import { batched } from "./batch";
import { patient } from "./patient";
import type { components, paths } from "./schema";

export type Schemas = components["schemas"];

/** `api.GET("/api/library/albums/{id}", { params: { path: { id } } })` and so on. */
export const api = createClient<paths>(inApp ? { fetch: batched(patient(appFetch)) } : { credentials: "same-origin", fetch: batched(patient((request) => fetch(request))) });

/** One frame from `/api/events` (server → client). */
export type Push = Schemas["Push"];
/** One frame to `/api/events` (client → server, Chorus Connect). */
export type ClientMsg = Schemas["ClientMsg"];

// Compile-time guarantees the generator must keep: ids of different kinds don't mix, and a plain
// string isn't an id. If branding broke, these stop compiling (svelte-check runs in the gate).
type Assert<T extends true> = T;
export type IdsAreDistinct = Assert<Schemas["ReleaseUid"] extends Schemas["TrackUid"] ? false : true>;
export type StringsAreNotIds = Assert<string extends Schemas["TrackUid"] ? false : true>;
