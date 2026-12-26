/**
 * The blinking cross on each EEW's epicentre, numbered when there are several.
 * Ported from archive/legacy/src/js/index/core/cross.js.
 */
import { waveSource } from "@/features/eew/waves";
import { byProperty, byZoom, point } from "@/features/map/layers";
import { addFeatureSource, setFeatures } from "@/features/map/mapSource";
import { events } from "@/lib/events";
import { variable } from "@/lib/variable";

export function initCross(): void {
  events.on("MapLoad", () => {
    const { map } = variable;
    if (!map) return;
    addFeatureSource(map, "cross-geojson");
    map.addLayer({
      id: "cross",
      type: "symbol",
      source: "cross-geojson",
      layout: {
        "symbol-sort-key": ["get", "no"],
        "symbol-z-order": "source",
        "icon-image": byProperty("no", [1, 2, 3, 4], (no) => `cross${no}`, "cross"),
        "icon-size": byZoom(5, 0.02, 10, 0.1),
        "icon-allow-overlap": true,
        "icon-ignore-placement": true,
      },
      paint: { "icon-opacity": ["get", "opacity"] },
    });
  });
}

/** Draw the crosses in one phase of the blink. A cancelled EEW's does not blink, but is fainter. */
export function refreshCross(on: boolean): void {
  const { map } = variable;
  if (!map) return;

  const eews = variable.data.eew.filter((eew) => eew.status === 3 || map.getSource(waveSource(eew.id)));
  const crosses: GeoJSON.Feature[] = [];
  eews.forEach(({ status, eq }, index) => {
    const cancelled = status === 3;
    if (!on && !cancelled) return;
    // Numbered from 1 when there are several, as far as there are icons.
    const no = eews.length > 1 && index < 4 ? index + 1 : 0;
    crosses.push(point(eq.lon, eq.lat, { no, opacity: cancelled ? 0.6 : 1 }));
  });
  setFeatures(map, "cross-geojson", crosses);

  // Every moveLayer forces a style update and a full label placement. An empty
  // flash frame has nothing to order; a cross already on top is left there.
  if (crosses.length && map.getLayersOrder().at(-1) !== "cross") map.moveLayer("cross");
}
