// What is the person's own: settings, this device's music, signing out. The side bar's name opens
// it; a phone has no side bar, so there it also holds the places the four tabs leave out.
import { notices } from "../notices.svelte";
import { reportProblem } from "../report";
import { offline } from "../offline.svelte";
import { router, type SettingsTab } from "../router.svelte";
import { adds, signOut, type Me } from "../session";
import type { Item } from "./menu.svelte";

export function yourItems(me: Me, phone: boolean): Item[] {
  const tab = (to: SettingsTab) => (): void => { router.go({ page: "settings", tab: to }); };
  const places: Item[] = phone
    ? [
        ...(me.curate ? [{ label: "Tidy up", icon: "tidy", act: () => { router.go({ page: "tidy" }); } } satisfies Item] : []),
        ...(me.manage === true ? [{ label: "Server", icon: "server", act: () => { router.go({ page: "server" }); } } satisfies Item] : []),
      ]
    : [];
  // One way in on a phone: the page has a tab for this device and one for the server.
  const downloads = offline.available ? "device" : adds(me) ? "downloads" : undefined;
  const mine: Item[] = [
    ...(phone && downloads !== undefined ? [{ label: "Downloads", icon: "down", act: () => { router.go({ page: downloads }); } } satisfies Item] : []),
    ...(!phone && offline.available ? [{ label: "On this device", icon: "keep", act: () => { router.go({ page: "device" }); } } satisfies Item] : []),
    { label: "Settings", icon: "settings", act: tab("look") },
    { label: "Apps & passwords", icon: "device", act: tab("apps") },
    { label: "Account", icon: "artists", act: tab("account") },
  ];
  return [
    ...places,
    ...mine.map((m, i) => (i === 0 && places.length > 0 ? { ...m, split: true } : m)),
    { label: "Report a problem", icon: "flag", split: true, act: () => { notices.attempt(reportProblem()); } },
    { label: "Sign out", split: true, act: () => { notices.attempt(signOut()); } },
  ];
}
