/** The report on the map: its towns' intensities, its epicentre, and the camera on them. */
import { isAutoFocusLocked, updateMapBounds } from "@/features/focus/focus";
import { setFeatures } from "@/features/map/mapSource";
import { getConfig, onConfigUpdated } from "@/lib/config";
import { events } from "@/lib/events";
import type { ReportListItem, TremConfig } from "@/lib/types";
import { variable } from "@/lib/variable";

const SOURCE = "report-markers-geojson";

/** The report object currently drawn. The same object every RTS frame is not redrawn. */
let plottedReport: ReportListItem | null = null;
/** Camera position the report was last fitted to. Empty while a fit is still moving. */
let fittedAt = "";

function addLayers(): void {
  const map = variable.map;
  if (!map || map.getSource(SOURCE)) return;

  map.addSource(SOURCE, {
    type: "geojson",
    data: { type: "FeatureCollection", features: [] },
  });

  map.addLayer({
    id: "report-markers",
    type: "symbol",
    source: SOURCE,
    filter: ["!=", ["get", "i"], 0],
    layout: {
      "symbol-sort-key": ["get", "i"],
      "symbol-z-order": "source",
      "icon-image": [
        "match",
        ["get", "i"],
        1, "intensity-1",
        2, "intensity-2",
        3, "intensity-3",
        4, "intensity-4",
        5, "intensity-5",
        6, "intensity-6",
        7, "intensity-7",
        8, "intensity-8",
        9, "intensity-9",
        "cross",
      ],
      "icon-size": ["interpolate", ["linear"], ["zoom"], 5, 0.2, 10, 0.6],
      "icon-allow-overlap": true,
      "icon-ignore-placement": true,
    },
  });

  map.addLayer({
    id: "report-markers-cross",
    type: "symbol",
    source: SOURCE,
    filter: ["==", ["get", "i"], 0],
    layout: {
      "symbol-sort-key": ["get", "i"],
      "symbol-z-order": "source",
      "icon-image": "cross",
      "icon-size": ["interpolate", ["linear"], ["zoom"], 5, 0.01, 10, 0.09],
      "icon-allow-overlap": true,
      "icon-ignore-placement": true,
    },
  });
}

function cameraKey(): string {
  const map = variable.map;
  if (!map) return "";
  const c = map.getCenter();
  return `${map.getZoom().toFixed(4)}|${c.lng.toFixed(4)}|${c.lat.toFixed(4)}`;
}

const autoZoom = (config: TremConfig = getConfig()) => !config["check-box"]["graphics-block-auto-zoom"];

/** Fit the report, unless the camera is already there or already on its way. */
function fitReport(): void {
  if (!autoZoom()) return;
  const map = variable.map;
  if (!map || map.isMoving() || cameraKey() === fittedAt) return;
  updateMapBounds(variable.cache.bounds.report as never);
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

const point = (lon: number, lat: number, i: number): GeoJSON.Feature => ({
  type: "Feature",
  geometry: { type: "Point", coordinates: [lon, lat] },
  properties: { i },
});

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
  variable.cache.bounds.report = towns.map(({ lon, lat }) => ({ lon, lat })) as never[];

  plottedReport = data;
  fittedAt = "";
  fitReport();
  setFeatures(variable.map, SOURCE, [
    ...towns.map((town) => point(town.lon, town.lat, town.int)),
    point(data.lon, data.lat, 0),
  ]);
}

/** Add the layers once the map is there, and fit the report when auto zoom is turned back on. */
export function initReportMap(): void {
  events.on("MapLoad", addLayers);

  // `config-updated` carries the whole config, so every other setting — the
  // volume, TTS — arrives here too. Only the toggle itself is worth acting on:
  // without the comparison, turning the volume down pulled the map back to the
  // report.
  let wasOn = autoZoom();
  void onConfigUpdated((next) => {
    const on = autoZoom(next);
    if (on === wasOn) return;
    wasOn = on;
    if (on && plottedReport) fitReport();
  });
}
