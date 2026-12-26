/** The towns' colours. */
import type { Map as MlMap } from "maplibre-gl";

import { COLOR } from "@/lib/constants";

const TOWNS = { source: "map", sourceLayer: "town" } as const;

/** What paintTowns last coloured, by town code, so that the same again costs nothing. */
let painted: Record<string, string> = {};
let paintedKey = "{}";

/**
 * Colour each town by its level — an EEW's estimate, an intensity or a
 * long-period report — and return all others to the base colour.
 *
 * Feature state, not a new `fill-color` expression: a data-driven paint
 * property changed makes MapLibre re-tile the whole basemap source on its
 * workers (every layer of it, not only the towns), where feature state only
 * updates the colours of the tiles already loaded. The town layer reads the
 * state (style.ts, `promoteId` on the town code).
 */
export function paintTowns(
  map: MlMap,
  levels: Record<string, number>,
  palette: Record<number, string> = COLOR.INTENSITY,
): void {
  const colors: Record<string, string> = {};
  for (const code in levels) colors[code] = levels[code] ? palette[levels[code]] : COLOR.MAP.TW_COUNTY_FILL;
  const key = JSON.stringify(colors);
  if (key === paintedKey) return;
  painted = colors;
  paintedKey = key;
  repaintTowns(map);
}

/**
 * Write the colours to the map. Also for a map whose style came back after its
 * WebGL context was lost: feature state is not part of the style.
 */
export function repaintTowns(map: MlMap): void {
  map.removeFeatureState(TOWNS);
  for (const code in painted) map.setFeatureState({ ...TOWNS, id: Number(code) }, { color: painted[code] });
}
