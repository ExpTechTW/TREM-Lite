/**
 * The blinking cross on each EEW's epicentre, numbered when there are several.
 * Ported from archive/legacy/src/js/index/core/cross.js.
 */
import { waveSource } from "@/features/eew/waves";
import { byProperty, byZoom, point } from "@/features/map/layers";
import { addFeatureSource, setFeatures } from "@/features/map/mapSource";
import { events } from "@/lib/events";
import { variable } from "@/lib/variable";

const SOURCE = "cross-geojson";

export function initCross(): void {
  events.on("MapLoad", () => {
    const { map } = variable;
    if (!map) return;
    addFeatureSource(map, SOURCE);
    map.addLayer({
      id: "cross",
      type: "symbol",
      source: SOURCE,
      layout: {
        "symbol-sort-key": ["get", "no"],
        "symbol-z-order": "source",
        "icon-image": byProperty("no", [1, 2, 3, 4], (no) => `cross${no}`, "cross"),
        "icon-size": byZoom(5, 0.02, 10, 0.1),
        "icon-allow-overlap": true,
        "icon-ignore-placement": true,
      },
      paint: { "icon-opacity": ["case", ["boolean", ["feature-state", "off"], false], 0, ["get", "opacity"]] },
    });
  });
}

/**
 * Draw the crosses in one phase of the blink. A cancelled EEW's does not
 * blink, but is fainter. The phase is feature state: the crosses stay in the
 * source, so a blink redraws the map once and retiles nothing.
 */
export function refreshCross(on: boolean): void {
  const { map } = variable;
  if (!map) return;

  const eews = variable.data.eew.filter((eew) => eew.status === 3 || map.getSource(waveSource(eew.id)));
  const crosses = eews.map(({ status, eq }, index) => {
    const cancelled = status === 3;
    // Numbered from 1 when there are several, as far as there are icons.
    const no = eews.length > 1 && index < 4 ? index + 1 : 0;
    map.setFeatureState({ source: SOURCE, id: index }, { off: !on && !cancelled });
    return { ...point(eq.lon, eq.lat, { no, opacity: cancelled ? 0.6 : 1 }), id: index };
  });
  setFeatures(map, SOURCE, crosses);

  // Every moveLayer forces a style update and a full label placement: only
  // when something was put on top of the crosses.
  if (crosses.length && map.getLayersOrder().at(-1) !== "cross") map.moveLayer("cross");
}
