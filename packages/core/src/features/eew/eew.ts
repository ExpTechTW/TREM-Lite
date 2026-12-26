/**
 * An EEW's life on the map and in the box: released, updated, ended.
 * Ported from archive/legacy/src/js/index/core/eew.js.
 */
import { refreshCross } from "@/features/cross/cross";
import { events } from "@/lib/events";
import type { EewData } from "@/lib/types";
import { variable } from "@/lib/variable";

import { expiredEews, holdEew, refreshEewBox, releaseEew, rotateEewBox } from "./infoBox";
import { addRings, alertRings, removeRings } from "./rings";

function show(eew: EewData): void {
  holdEew(eew);
  addRings(eew);
  refreshEewBox();
}

export function initEew(): void {
  events.on("EewRelease", ({ data }) => show(data));
  events.on("EewAlert", ({ data }) => alertRings(data.id));
  events.on("EewUpdate", ({ data }) => {
    show(data);
    refreshCross(false);
    if (data.status === 3) removeRings(data.id);
  });
  events.on("EewEnd", ({ data }) => {
    removeRings(data.id);
    releaseEew(data.id);
    rotateEewBox();
    // The blink timer may already have stopped (a cancelled EEW does not blink).
    refreshCross(false);
  });

  setInterval(rotateEewBox, 5000);

  // Announced as an end, so that every module clears what it drew for the EEW
  // — the predicted-intensity towns included — not only the rings and the box.
  setInterval(() => {
    for (const eew of expiredEews()) {
      events.emit("EewEnd", { info: { type: variable.play_mode }, data: { ...eew, EewEnd: true } });
    }
  }, 60_000);
}
