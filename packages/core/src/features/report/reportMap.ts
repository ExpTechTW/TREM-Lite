/** The report on the map: its towns' intensities, its epicentre, and the camera on them. */
import type { SymbolLayerSpecification } from "maplibre-gl";

import { autoZoom, isAutoFocusLocked, onAutoZoomChange, updateMapBounds } from "@/features/focus/focus";
import { byProperty, byZoom, LEVELS_1_TO_9, point } from "@/features/map/layers";
import { addFeatureSource, setFeatures } from "@/features/map/mapSource";
import { events } from "@/lib/events";
import type { ReportListItem } from "@/lib/types";
import { variable } from "@/lib/variable";

const SOURCE = "report-markers-geojson";

/** The report object currently drawn. The same object every RTS frame is not redrawn. */
let plottedReport: ReportListItem | null = null;
/** Camera position the report was last fitted to. Empty while a fit is still moving. */
let fittedAt = "";

function addLayers(): void {
  const map = variable.map;
  if (!map || map.getSource(SOURCE)) return;
  addFeatureSource(map, SOURCE);

  const layout = {
    "symbol-sort-key": ["get", "i"],
    "symbol-z-order": "source",
    "icon-allow-overlap": true,
    "icon-ignore-placement": true,
  } satisfies SymbolLayerSpecification["layout"];

  map.addLayer({
    id: "report-markers",
    type: "symbol",
    source: SOURCE,
    filter: ["!=", ["get", "i"], 0],
    layout: {
      ...layout,
      "icon-image": byProperty("i", LEVELS_1_TO_9, (i) => `intensity-${i}`, "cross"),
      "icon-size": byZoom(5, 0.2, 10, 0.6),
    },
  });

  // The epicentre, over the towns.
  map.addLayer({
    id: "report-markers-cross",
    type: "symbol",
    source: SOURCE,
    filter: ["==", ["get", "i"], 0],
    layout: { ...layout, "icon-image": "cross", "icon-size": byZoom(5, 0.01, 10, 0.09) },
  });
}

function cameraKey(): string {
  const map = variable.map;
  if (!map) return "";
  const c = map.getCenter();
  return `${map.getZoom().toFixed(4)}|${c.lng.toFixed(4)}|${c.lat.toFixed(4)}`;
}

/** Fit the report, unless the camera is already there or already on its way. */
function fitReport(): void {
  if (!autoZoom()) return;
  const map = variable.map;
  if (!map || map.isMoving() || cameraKey() === fittedAt) return;
  updateMapBounds(variable.cache.bounds.report);
  fittedAt = map.isMoving() ? "" : cameraKey();
}

/** The report markers were cleared; the next showReportPoint must draw them again. */
export function forgetReportPoint(): void {
  plottedReport = null;
  fittedAt = "";
}

/** A report is the one currently drawn. Used to skip clearing an empty source. */
export function reportPointShown(): boolean {
  return plottedReport !== null;
}

/** Plot a report's town-level intensity points + epicenter cross. */
export function showReportPoint(data: ReportListItem | null): void {
  if (!data || !variable.map) return;

  // Idle calls this on every station frame with the same report. The points
  // are already on the map; fitting again is a no-op once the camera is there
  // (see fitBounds), and rebuilding the features only to throw them away is not.
  if (data === plottedReport) {
    if (!isAutoFocusLocked()) fitReport();
    return;
  }

  const towns = Object.values(data.list ?? {}).flatMap((city) => Object.values(city.town));
  variable.cache.bounds.report = towns;

  plottedReport = data;
  fittedAt = "";
  fitReport();
  setFeatures(variable.map, SOURCE, [
    ...towns.map((town) => point(town.lon, town.lat, { i: town.int })),
    point(data.lon, data.lat, { i: 0 }),
  ]);
}

/** Add the layers once the map is there, and fit the report when auto zoom is turned back on. */
export function initReportMap(): void {
  events.on("MapLoad", addLayers);

  onAutoZoomChange((on) => {
    if (on && plottedReport) fitReport();
  });
}
