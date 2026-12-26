/**
 * Measured intensity: each town's level laid over the map when CWA's report
 * comes or changes. Ported from archive/legacy/src/js/index/core/intensity.js.
 */
import { region } from "@/domain/region";
import { convertIntensityToAreaFormat, search_loc_name } from "@/domain/utils";
import { drawEewArea } from "@/features/estimate/estimate";
import { LEVELS_9_TO_1 } from "@/features/map/layers";
import { events } from "@/lib/events";
import type { TremEvents } from "@/lib/types";
import { variable } from "@/lib/variable";

import { timedOverlay } from "./overlay";

/** Which report the list marks as the one being shown (overlays/ReportPanel). */
function setReported(time: number, max: number): void {
  variable.cache.intensity = { time, max };
  events.emit("ReportListUpdate");
}

export function initIntensity(): void {
  const showOverlay = timedOverlay({
    kind: "intensity",
    showMs: 7500,
    icon: "intensity-square",
    levels: LEVELS_9_TO_1,
    fallback: 0,
  });

  const show = ({ data }: TremEvents["IntensityRelease"]): void => {
    if (!variable.map) return;
    const towns = convertIntensityToAreaFormat(data.area);
    const marks = [];
    for (const [code, i] of Object.entries(towns)) {
      const place = search_loc_name(Number(code));
      if (!place) continue;
      const { lon, lat } = region[place.city][place.town];
      marks.push({ lon, lat, i });
    }
    showOverlay(marks, towns);
    setReported(data.id, data.max);
  };

  events.on("IntensityRelease", show);
  events.on("IntensityUpdate", show);
  events.on("IntensityEnd", () => {
    setReported(0, 0);
    drawEewArea();
  });
}
