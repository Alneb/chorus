// Which year or month a recap tells, and what it is called.
export interface Time { year: number; month: number | null }

/** The years there are to tell, the latest first. */
export const yearsSince = (first: number | null | undefined, now: Date): number[] =>
  Array.from({ length: Math.max(1, now.getFullYear() - (first ?? now.getFullYear()) + 1) }, (_, i) => now.getFullYear() - i);

/** A year's months that have begun, from January. */
export const monthsOf = (year: number, now: Date): number[] =>
  Array.from({ length: year === now.getFullYear() ? now.getMonth() + 1 : 12 }, (_, i) => i + 1);

export const monthName = (month: number, length: "long" | "short"): string =>
  new Date(Date.UTC(2000, month - 1, 1)).toLocaleDateString("en", { timeZone: "UTC", month: length });

export const called = (t: Time): string => (t.month === null ? String(t.year) : `${monthName(t.month, "long")} ${String(t.year)}`);

/** How far the clock was ahead of UTC in the middle of that time (a year has both; July or January decides little). */
export const aheadOfUtc = (t: Time): number => -new Date(t.year, (t.month ?? 1) - 1, 15).getTimezoneOffset();

/** "a third more than 2025": how this time compares with the one before; "" when that had too little to say. */
export function against(listens: number, before: number, t: Time): string {
  if (before < 20 || listens === 0) return "";
  const last = t.month === null ? String(t.year - 1) : monthName(t.month === 1 ? 12 : t.month - 1, "long");
  const more = Math.round((100 * (listens - before)) / before);
  if (Math.abs(more) < 5) return `about as many as in ${last}`;
  if (more >= 200) return `${String(Math.round(listens / before))} times as many as in ${last}`;
  return more > 0 ? `${String(more)} % more than in ${last}` : `${String(-more)} % fewer than in ${last}`;
}
