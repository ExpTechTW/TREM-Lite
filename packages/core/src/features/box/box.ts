/**
 * What flashes on the map while stations are triggered — that is, while the
 * RTS feed has detection boxes: the boxes themselves, or, once the feed lists
 * the earthquakes it has found, those (eqWaves.ts) in the boxes' place. The
 * feed keeps an earthquake listed for 240 s after its origin, but it stops
 * flashing when the boxes would.
 * Ported from archive/legacy/src/js/index/core/box.js.
 */
import type { Map as MlMap } from "maplibre-gl";

import type { BoxFeature } from "@/data/bindata";
import { distance } from "@/domain/distance";
import { addFeatureSource, setFeatures } from "@/features/map/mapSource";
import { events } from "@/lib/events";
import type { EewData, RtsData } from "@/lib/types";
import { variable } from "@/lib/variable";

import { addEqWaveLayers, clearEqWaves, drawEqWaves } from "./eqWaves";
import { LEVEL_COLOR } from "./levelColor";
import { getBoxes } from "./polygons";

export function initBox(): void {
  events.on("MapLoad", () => {
    const { map } = variable;
    if (!map) return;
    addFeatureSource(map, "box-geojson");
    map.addLayer({
      id: "box-geojson",
      type: "line",
      source: "box-geojson",
      paint: { "line-width": 2, "line-color": LEVEL_COLOR },
    });
    addEqWaveLayers(map);
  });
}

/** Whether the EEW's S wave has passed the whole box, all four corners. */
function passed({ dist, eq }: EewData, box: BoxFeature): boolean {
  if (!dist) return false;
  const corners = box.geometry.coordinates[0].slice(0, 4);
  return corners.every(([lon, lat]) => distance(eq.lat, eq.lon, lat, lon) < dist.s_dist);
}

/** The boxes with a triggered station that no EEW's S wave has passed, strongest on top. */
function drawBoxes(map: MlMap, rts: RtsData): void {
  const features: GeoJSON.Feature<GeoJSON.Polygon, { i: number }>[] = [];
  for (const box of getBoxes()) {
    const i = rts.box[box.properties.ID];
    if (i === undefined || variable.data.eew.some((eew) => passed(eew, box))) continue;
    features.push({ type: "Feature", geometry: box.geometry, properties: { i } });
  }
  setFeatures(map, "box-geojson", features.sort((a, b) => a.properties.i - b.properties.i));
}

/** Draw one phase of the flash from the latest RTS frame. */
export function refreshBox(on: boolean): void {
  const { map, data } = variable;
  if (!map) return;
  const { rts } = data;
  const flashing = on && !!rts?.box && Object.keys(rts.box).length > 0;
  const eqs = rts?.eq ?? [];

  if (flashing && !eqs.length) drawBoxes(map, rts);
  else setFeatures(map, "box-geojson", []);
  if (flashing && eqs.length) drawEqWaves(map, rts, eqs);
  else clearEqWaves(map);
}
