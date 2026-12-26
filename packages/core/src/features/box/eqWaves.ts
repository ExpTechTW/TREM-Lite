/**
 * The earthquakes the RTS feed lists (rts.v1 `eq`, see data/rtsV1.ts): each
 * one's S wavefront and a small dot on its epicentre, flashing in the place of
 * the detection boxes, fainter than an EEW's rings.
 */
import type { Map as MlMap } from "maplibre-gl";

import { distance } from "@/domain/distance";
import { levelOf } from "@/domain/intensity";
import { travelTimes, wavefront } from "@/features/eew/waves";
import { point } from "@/features/map/layers";
import { addFeatureSource, replaceFeatures, setFeatures } from "@/features/map/mapSource";
import { now } from "@/lib/ntp";
import type { RtsData, RtsEq } from "@/lib/types";
import { variable } from "@/lib/variable";

import { LEVEL_COLOR } from "./levelColor";

/** An EEW this close (km, horizontal) is taken to be the listed earthquake: its own rings show it. */
const EEW_NEAR_KM = 50;

export function addEqWaveLayers(map: MlMap): void {
  addFeatureSource(map, "eq-waves", { tolerance: 1, buffer: 128 });
  // As wide as a box's edge, partly transparent.
  map.addLayer({
    id: "eq-waves",
    type: "line",
    source: "eq-waves",
    filter: ["==", ["geometry-type"], "Polygon"],
    paint: { "line-width": 2, "line-color": LEVEL_COLOR, "line-opacity": 0.6 },
  });
  map.addLayer({
    id: "eq-epicentres",
    type: "circle",
    source: "eq-waves",
    filter: ["==", ["geometry-type"], "Point"],
    paint: { "circle-radius": 4, "circle-color": LEVEL_COLOR, "circle-opacity": 0.6 },
  });
}

function hasEew([lat, lon]: RtsEq): boolean {
  return variable.data.eew.some(({ eq }) => distance(lat, lon, eq.lat, eq.lon) <= EEW_NEAR_KM);
}

/** Which of several earthquakes a station is nearest to; -1 for a station of unknown place. */
function nearest(eqs: RtsEq[], station: string): number {
  if (eqs.length === 1) return 0;
  const at = variable.station?.[station]?.info.at(-1);
  if (!at) return -1;
  const km = eqs.map(([lat, lon]) => distance(lat, lon, at.lat, at.lon));
  return km.indexOf(Math.min(...km));
}

/** Each earthquake's colour level: the highest among the triggered stations nearest to it. */
function eqLevels(rts: RtsData, eqs: RtsEq[]): number[] {
  const levels = eqs.map(() => 0);
  for (const id in rts.station) {
    const { alert, i } = rts.station[id];
    if (!alert) continue;
    const n = nearest(eqs, id);
    if (n >= 0) levels[n] = Math.max(levels[n], levelOf(i));
  }
  return levels;
}

export function drawEqWaves(map: MlMap, rts: RtsData, eqs: RtsEq[]): void {
  const times = travelTimes();
  if (!times) return clearEqWaves(map);
  const levels = eqLevels(rts, eqs);
  const time = now();
  const features: GeoJSON.Feature[] = [];
  eqs.forEach((eq, n) => {
    if (hasEew(eq)) return;
    const [lat, lon, depth, origin] = eq;
    features.push(point(lon, lat, { i: levels[n] }));
    const km = times.radii(depth, origin * 1000, time).s_dist;
    if (km > 0) features.push(wavefront(lon, lat, km, map.getZoom(), { i: levels[n] }));
  });
  // The rings have grown since the last flash, so there is nothing to compare against.
  if (features.length) replaceFeatures(map, "eq-waves", features);
  else clearEqWaves(map);
}

export function clearEqWaves(map: MlMap): void {
  setFeatures(map, "eq-waves", []);
}
