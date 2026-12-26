/**
 * The stations on the map: a coloured dot each, an icon with its level while a
 * station is triggered, a zero dot for one triggered below level 1 during an
 * EEW. A frame collects its dots, and the map is written only when the picture
 * differs from the one it shows — writing the same dots again would retile and
 * redraw for nothing.
 */
import type { Map as MlMap } from "maplibre-gl";

import { addFeatureSource, byProperty, byZoom, LEVELS_1_TO_9, point } from "@/features/map/layers";
import { setFeatures } from "@/features/map/mapSource";
import { COLOR } from "@/lib/constants";

import { RTS_PALETTE, rtsColorIndex } from "./palette";

const DOT = 0;
const ICON = 1;
const ZERO = 2;

/**
 * Four numbers a dot: kind, value (a palette index or a level), longitude,
 * latitude. Flat, so a frame of a thousand stations allocates no objects.
 */
let frame: number[] = [];
let shown: number[] = [];
/** The map lost its picture (context gone, or a mode change) and must be drawn again. */
let stale = true;

/** Start a frame, or drop the dots it has collected. */
export function clearDots(): void {
  frame.length = 0;
}

export function addDot(i: number, lon: number, lat: number): void {
  frame.push(DOT, rtsColorIndex(i), lon, lat);
}

export function addIcon(level: number, lon: number, lat: number): void {
  frame.push(ICON, level, lon, lat);
}

export function addZero(lon: number, lat: number): void {
  frame.push(ZERO, 0, lon, lat);
}

/** Keep what the map shows, for a frame that brought no stations. */
export function keepDots(): void {
  frame = [...shown];
}

/** The next drawDots writes the map even if nothing changed. */
export function redrawDots(): void {
  stale = true;
}

function unchanged(): boolean {
  return frame.length === shown.length && frame.every((n, k) => n === shown[k]);
}

export function drawDots(map: MlMap | null): void {
  if (!map) {
    stale = true;
    return;
  }
  if (!stale && unchanged()) return;

  const dots: GeoJSON.Feature[] = [];
  const icons: GeoJSON.Feature[] = [];
  const zeros: GeoJSON.Feature[] = [];
  for (let k = 0; k < frame.length; k += 4) {
    const [kind, value, lon, lat] = [frame[k], frame[k + 1], frame[k + 2], frame[k + 3]];
    if (kind === DOT) dots.push(point(lon, lat, { c: RTS_PALETTE[value] }));
    else if (kind === ICON) icons.push(point(lon, lat, { i: value }));
    else zeros.push(point(lon, lat));
  }
  setFeatures(map, "rts", dots);
  setFeatures(map, "markers-geojson", icons);
  setFeatures(map, "markers-geojson-0", zeros);
  [frame, shown] = [shown, frame];
  stale = false;
}

export function addStationLayers(map: MlMap): void {
  addFeatureSource(map, "markers-geojson");
  addFeatureSource(map, "markers-geojson-0");
  addFeatureSource(map, "rts");

  const radius = byZoom(4, 2, 12, 8);
  map.addLayer({
    id: "rts-layer",
    type: "circle",
    source: "rts",
    // The colour is baked into each dot (`c`). A 100-stop step expression here
    // was evaluated for every station on every redraw.
    paint: { "circle-color": ["get", "c"], "circle-radius": radius },
  });
  map.addLayer({
    id: "markers-0",
    type: "circle",
    source: "markers-geojson-0",
    paint: { "circle-color": COLOR.INTENSITY[0], "circle-radius": radius },
  });
  map.addLayer({
    id: "markers",
    type: "symbol",
    source: "markers-geojson",
    layout: {
      "symbol-sort-key": ["get", "i"],
      "symbol-z-order": "source",
      "icon-image": byProperty("i", LEVELS_1_TO_9, (i) => `intensity-${i}`, "intensity-0"),
      "icon-size": byZoom(5, 0.2, 10, 0.6),
      "icon-allow-overlap": true,
      "icon-ignore-placement": true,
    },
  });
}
