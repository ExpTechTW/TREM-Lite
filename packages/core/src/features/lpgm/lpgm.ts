/**
 * Long-period ground motion: each station's class laid over the map when the
 * report comes. Ported from archive/legacy/src/js/index/core/lpgm.js.
 */
import { focus } from "@/features/focus/focus";
import { timedOverlay } from "@/features/intensity/overlay";
import { events } from "@/lib/events";
import { variable } from "@/lib/variable";

export function initLpgm(): void {
  const showOverlay = timedOverlay({
    kind: "lpgm",
    showMs: 15_000,
    icon: "lpgm",
    levels: [4, 3, 2],
    fallback: 1,
  });

  events.on("LpgmRelease", ({ data }) => {
    if (!variable.map) return;
    const marks = [];
    const towns: Record<number, number> = {};
    for (const { id, lpgm } of data.list) {
      const at = variable.legacyStation?.[id]?.info.at(-1);
      if (!lpgm || !at) continue;
      towns[at.code] = Math.max(towns[at.code] ?? 0, lpgm);
      marks.push({ lon: at.lon, lat: at.lat, i: lpgm });
    }
    showOverlay(marks, towns);
    focus();
  });
}
