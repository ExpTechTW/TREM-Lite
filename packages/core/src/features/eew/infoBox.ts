/**
 * What the EEW box shows: one warning at a time, in turns, or without a
 * warning the places where stations are triggered. The box in the window
 * (overlays/EewInfoBox) and the picture-in-picture one both render it.
 */
import { events } from "@/lib/events";
import { realNow } from "@/lib/ntp";
import type { EewData } from "@/lib/types";
import { variable } from "@/lib/variable";
import { ui, type EewDisplay } from "@/lib/variable.ui";

/** How long a warning is held without an update. */
const HOLD_MS = 600_000;

/** Each warning as it was last released or updated. */
const held: Record<string, EewData & { heldAt: number }> = {};
/** Whose turn it is. */
let turn = 0;

/** Hold a warning's latest report for the box. */
export function holdEew(eew: EewData): void {
  held[eew.id] = { ...eew, heldAt: realNow() };
}

export function releaseEew(id: string): void {
  delete held[id];
}

/** The warnings whose end never came. */
export function expiredEews(): EewData[] {
  const now = realNow();
  return Object.values(held).filter((eew) => now - eew.heldAt > HOLD_MS);
}

function display({ id, status, serial, final, author, eq }: EewData, count: number): EewDisplay {
  return {
    id,
    statusClass: status === 3 ? "eew-cancel" : status === 1 ? "eew-alert" : "eew-warn",
    serial,
    final: !!final,
    unitText: author.toUpperCase() + (count === 1 ? "" : ` ${turn + 1}/${count}`),
    loc: eq.loc,
    depth: eq.depth,
    mag: eq.mag,
    max: eq.max,
    time: eq.time,
  };
}

export function refreshEewBox(): void {
  const eews = Object.values(held);
  const count = variable.data.eew.length;
  if (count && eews.length) {
    ui.currentTrigger = null;
    if (eews[turn]) ui.currentEew = display(eews[turn], count);
  } else {
    const { max, loc } = variable.cache.rts_trigger;
    ui.currentEew = null;
    ui.currentTrigger = loc.length ? { max, locations: loc.slice(0, 8) } : null;
  }
  events.emit("EewDisplayUpdate");
}

/** Refresh the box, then pass the turn on. */
export function rotateEewBox(): void {
  refreshEewBox();
  const count = Object.keys(held).length;
  if (count && variable.data.eew.length) turn = turn + 1 < count ? turn + 1 : 0;
}
