// A year told as a story: its screens in words and colours. The page draws them, wrappedCard.ts makes pictures of them.
import type { Schemas } from "./api/client";
import { monthName } from "./recap.ts";

type Year = Schemas["Wrapped"];
export interface Row { name: string; by?: string; count?: string; strong?: boolean; dot?: string }

/** One screen. What it hasn't is left out. `drawn`: what stands in its middle. */
export interface Screen {
  id: "first" | "minutes" | "guess" | "song" | "race" | "one_artist" | "new_artists" | "old" | "unusual" | "personality" | "age" | "hours" | "got_away" | "came_back" | "years" | "end";
  ground: string;
  ink: string;
  over?: string;
  title: string;
  text?: string;
  big?: string;
  picture?: { url: string; as: "disc" | "top" | "bottom" | "middle" };
  rows?: Row[];
  foot?: string;
}

const DARK = "#1c1230";
/** The five of the race, told apart by everybody on that ground (checked for colour blindness). */
export const RACERS = ["#c98500", "#3d8bff", "#f0556a", "#a970ff", "#12a37a"] as const;

/** Whether a year's story is out: from 1 December on. */
export const isOut = (year: number, now: Date): boolean => now >= new Date(year, 11, 1);
export const latestOut = (now: Date): number => (isOut(now.getFullYear(), now) ? now.getFullYear() : now.getFullYear() - 1);

/** The clock's distance from UTC in January and in July. */
export const clocks = (year: number): { january_offset_minutes: number; july_offset_minutes: number } => ({
  january_offset_minutes: -new Date(year, 0, 15).getTimezoneOffset(),
  july_offset_minutes: -new Date(year, 6, 15).getTimezoneOffset(),
});

const number = (n: number): string => n.toLocaleString("en");
const times = (n: number): string => (n === 1 ? "once" : `${number(n)} times`);

/** "2026-03-27" as "27 March", with the year when it is another one. */
export function dayOf(date: string, year?: number): string {
  const [y = 0, m = 1, d = 1] = date.split("-").map(Number);
  return `${String(d)} ${monthName(m, "long")}${year === undefined || y === year ? "" : ` ${String(y)}`}`;
}
const monthOf = (date: string): string => monthName(Number(date.split("-")[1]), "long");

/** The five songs to guess from, always in the same order for the same year, and not the most played first. */
export const guesses = (y: Year): Year["songs"] => y.songs.toSorted((a, b) => (a.track.recording < b.track.recording ? -1 : 1));

function minutes(y: Year): Screen {
  const days = y.minutes / 1440;
  const rest = days >= 2 ? `That is ${number(Math.floor(days))} days without a break. ` : "";
  const longest = y.longest;
  const most = longest === null || longest === undefined ? "" : ` The longest listening was on ${dayOf(longest.date)}: ${longest.minutes < 120 ? `${number(longest.minutes)} minutes` : `${number(Math.floor(longest.minutes / 60))} hours`}.`;
  return { id: "minutes", ground: "#ffd84a", ink: DARK, title: "You pressed play a lot", big: number(y.minutes), text: `${rest}Each line is one day of the year.${most}` };
}

function race(y: Year): Screen {
  const rows = y.artists.map((a, i) => ({ name: a.artist.name, count: number(a.plays), dot: RACERS[i] ?? RACERS[0] }));
  const [first, second] = y.artists;
  const by = (first?.plays ?? 0) - (second?.plays ?? 0);
  const foot = first === undefined ? "" : by <= first.plays / 10 ? `${first.artist.name} won it by ${number(by)}.` : `${first.artist.name} won it with ease.`;
  return { id: "race", ground: DARK, ink: "#ffffff", title: "The race for your top artist", rows, foot };
}

function remarkable(d: Year["remarkable"][number]): Screen {
  const over = `A day to remember: ${dayOf(d.date)}`;
  switch (d.why.kind) {
    case "one_artist": {
      const { artist, plays, of } = d.why;
      return { id: "one_artist", ground: "#ff7ab8", ink: "#2b0719", over, title: `The day of ${artist.name}`, text: plays === of ? `All ${number(of)} songs you played that day were theirs.` : `${number(plays)} of the ${number(of)} songs you played that day were theirs.`, ...pictured(artist.picture_url, "bottom") };
    }
    case "new_artists":
      return { id: "new_artists", ground: "#00a7b5", ink: "#04191c", over, title: "You went exploring", big: number(d.why.artists), text: "artists you had never heard before, all on one day." };
    case "old":
      return { id: "old", ground: "#0f5fff", ink: "#ffffff", over, title: "You went back to", big: String(d.why.year), text: "The average year of the songs you played that day. No other day went back as far." };
    case "unusual":
      return { id: "unusual", ground: "#6d3bff", ink: "#ffffff", over, title: "Not like you at all", text: "That day you played what you hardly ever play:", rows: d.why.genres.map((name) => ({ name, strong: true })) };
  }
}

const pictured = (url: string | null | undefined, as: "disc" | "top" | "bottom" | "middle"): Pick<Screen, "picture"> => (url === null || url === undefined ? {} : { picture: { url, as } });

/** How this year's habits differ from the last one's, the greatest change first. */
export function changed({ is, was }: Schemas["Personality"], year: number): string {
  if (was === null || was === undefined) return "This is how you listen.";
  const says: [number, string][] = [
    [is.new_artists - was.new_artists, is.new_artists > was.new_artists ? "more new artists" : "more of your old friends"],
    [is.variety - was.variety, is.variety > was.variety ? "fewer repeats" : "more repeats"],
    [is.new_releases - was.new_releases, is.new_releases > was.new_releases ? "more new releases" : "more older music"],
    [is.albums - was.albums, is.albums > was.albums ? "more whole albums" : "fewer whole albums"],
  ];
  const real = says.filter(([by]) => Math.abs(by) >= 0.05).toSorted(([a], [b]) => Math.abs(b) - Math.abs(a)).map(([, say]) => say);
  if (real.length === 0) return `You listen as you did in ${String(year - 1)}.`;
  const first = real.slice(0, -1).join(", ");
  return `Compared with ${String(year - 1)}: ${first === "" ? "" : `${first} and `}${real.slice(-1).join("")}.`;
}

export const HABITS = [
  ["new_artists", "Old friends", "New artists"],
  ["variety", "Repeats", "Variety"],
  ["new_releases", "Older music", "New releases"],
  ["albums", "Song by song", "Whole albums"],
] as const satisfies readonly (readonly [keyof Schemas["Habits"], string, string])[];

function age(y: Year, a: Schemas["ListeningAge"]): Screen {
  const was = a.was === null || a.was === undefined ? "" : ` In ${String(y.year - 1)} it was ${String(a.was)}.`;
  return {
    id: "age", ground: "#ff9a3d", ink: "#2a1200", over: "Your listening age", title: `You listen like somebody born in ${String(y.year - a.age)}`, big: String(a.age),
    text: `Half of what you played came out in ${String(a.middle_year)} or later. Whoever was 18 then is ${String(a.age)} now.${was}`,
  };
}

/** A year of birth as somebody typed it; nothing for one that can't be. */
export function bornIn(typed: string, year: number): number | undefined {
  const born = Number(typed.trim());
  return Number.isInteger(born) && born > year - 120 && born < year ? born : undefined;
}

/** The listening age beside the real one. */
export function besideReal(age: number, born: number, year: number): string {
  const real = year - born;
  if (age === real) return `Just as old as you turned in ${String(year)}.`;
  const by = Math.abs(age - real);
  return `You turned ${String(real)}: your ears are ${by === 1 ? "a year" : `${String(by)} years`} ${age > real ? "older" : "younger"}.`;
}

/** "54 plays between midnight and five, 31 of them theirs." */
export function partOfDay(p: NonNullable<Year["night"]>, between: string): string {
  return `${number(p.plays)} plays between ${between}, ${p.theirs === p.plays ? "all" : number(p.theirs)} of them theirs.`;
}

/** What `y` says, screen by screen. */
export function screens(y: Year): Screen[] {
  const out: Screen[] = [];
  const top = y.songs[0];
  if (y.first) {
    const { track, date, time } = y.first;
    out.push({ id: "first", ground: "#e8361d", ink: "#ffffff", over: `${dayOf(date)}, ${time}`, title: `The first song of your ${String(y.year)}`, rows: [{ name: track.title, by: track.artist, strong: true }], ...pictured(track.cover_url, "disc") });
  }
  out.push(minutes(y));
  if (y.songs.length === 5 && top !== undefined) out.push({ id: "guess", ground: "#6d3bff", ink: "#ffffff", title: "Guess your top song", foot: `One of these five you played ${times(top.plays)}.` });
  if (top !== undefined) {
    const theirs = y.songs.filter((s) => s.track.artist === top.track.artist).length;
    const more = theirs > 1 ? ` ${["", "", "Two", "Three", "Four", "All"][theirs] ?? String(theirs)} of your five most played songs are theirs.` : "";
    out.push({ id: "song", ground: "#12b886", ink: "#0c1f19", over: "Your top song", title: top.track.title, text: `${top.track.artist}, ${times(top.plays)}.${more}`, ...pictured(top.track.cover_url, "top") });
  }
  if (y.artists.length > 1) out.push(race(y));
  out.push(...y.remarkable.map(remarkable));
  if (y.personality) out.push({ id: "personality", ground: "#c9f23b", ink: "#17220a", over: "Your listening personality", title: y.personality.name, text: changed(y.personality, y.year) });
  if (y.age) out.push(age(y, y.age));
  if (y.night && y.morning) out.push({ id: "hours", ground: "#120b33", ink: "#ffffff", over: "After midnight", title: y.night.artists[0]?.name ?? "", text: partOfDay(y.night, "midnight and five") });
  if (y.got_away) {
    const { artist, plays, date } = y.got_away;
    out.push({ id: "got_away", ground: "#8b1e3f", ink: "#ffe9d6", over: "The one that got away", title: artist.name, text: `${number(plays)} plays until ${monthOf(date)}. Not one since.`, ...pictured(artist.picture_url, "disc") });
  }
  if (y.came_back.length > 0) out.push({ id: "came_back", ground: "#f4b6d8", ink: "#2b0719", title: "You came back to", rows: y.came_back.map((c) => ({ name: c.track.title, by: `${c.track.artist}, silent since ${monthOf(c.silent_since)} ${c.silent_since.slice(0, 4)}. Played ${times(c.plays)} this year.`, strong: true })) });
  if (y.years.length > 1) out.push({ id: "years", ground: "#f4efe4", ink: DARK, title: "Time machine", text: "Who ruled each year", rows: y.years.slice(-9).map((x) => ({ name: `${String(x.year)}  ${x.artist.name}`, count: number(x.plays), strong: x.year === y.year })) });
  const face = y.artists[0]?.artist.picture_url;
  out.push({ id: "end", ground: "#e8361d", ink: "#ffffff", title: String(y.year), ...pictured(face, "middle") });
  return out;
}
