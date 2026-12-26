/**
 * What the lists of things in force share — EEWs (eewLifecycle.ts), shake
 * reports (intensityLifecycle.ts) and long-period reports (lpgmLifecycle.ts).
 * An item leaves its list once it is over; its id and last serial are
 * remembered a while longer, so the same serial sent again is nothing new.
 */
import { now } from "@/lib/ntp";

/** What is remembered of an id: when it was first seen, and the last serial taken. */
export interface Seen {
  last_time: number;
  serial: number;
}

/** How long an id is remembered, from when it was first seen. */
const REMEMBER_MS = 600_000;

/**
 * The list without what is over. `ended` hears of each one first, while the
 * list still holds them all.
 */
export function dropOver<T>(list: T[], over: (item: T) => boolean, ended?: (item: T) => void): T[] {
  if (ended) list.filter(over).forEach(ended);
  return list.filter((item) => !over(item));
}

/** Whether `data` is a newer serial of an id seen before; it is then the last one taken. */
export function takeNewer(seen: Record<string, Seen>, data: { id: string | number; serial: number }): boolean {
  const last = seen[data.id];
  if (!last || !(last.serial < data.serial)) return false;
  last.serial = data.serial;
  return true;
}

export function forgetOld(seen: Record<string, Seen>): void {
  const at = now();
  for (const id of Object.keys(seen)) {
    if (at - seen[id].last_time > REMEMBER_MS) delete seen[id];
  }
}
