/**
 * What a finished report lays over the map for a few seconds: its towns
 * coloured, a marker on each, and the station dots faded beneath. Shared by
 * measured intensity (intensity.ts) and long-period motion (features/lpgm);
 * one going up takes the other down.
 */
import { drawEewArea } from "@/features/estimate/estimate";
import { focus } from "@/features/focus/focus";
import { byProperty, byZoom, point } from "@/features/map/layers";
import { addFeatureSource, setFeatures } from "@/features/map/mapSource";
import { paintTowns } from "@/features/map/towns";
import { resendRts } from "@/features/rts/resend";
import { COLOR } from "@/lib/constants";
import { events } from "@/lib/events";
import type { Coord } from "@/lib/types";
import { variable } from "@/lib/variable";

type Kind = "intensity" | "lpgm";

interface OverlayOptions {
  kind: Kind;
  /** How long it stays up, ms. */
  showMs: number;
  /** A level's icon is `${icon}-${level}`. */
  icon: string;
  /** The levels with an icon and a drawing order of their own; the rest take `fallback`. */
  levels: readonly number[];
  fallback: number;
}

const sourceOf = (kind: Kind) => `${kind}-markers-geojson`;

function setMarkers(kind: Kind, marks: (Coord & { i: number })[]): void {
  variable.cache.bounds[kind] = marks;
  if (variable.map) {
    setFeatures(variable.map, sourceOf(kind), marks.map(({ lon, lat, i }) => point(lon, lat, { i })));
  }
}

function fadeStations(opacity: number): void {
  const { map } = variable;
  if (map?.getLayer("rts-layer")) map.setPaintProperty("rts-layer", "circle-opacity", opacity);
}

function takeDown(kind: Kind): void {
  variable.cache[`show_${kind}`] = false;
  setMarkers(kind, []);
}

/** Set up an overlay's layer; returns what puts it up. */
export function timedOverlay({ kind, showMs, icon, levels, fallback }: OverlayOptions) {
  events.on("DataModeReset", () => {
    takeDown(kind);
    fadeStations(1);
    drawEewArea();
  });

  events.on("MapLoad", () => {
    const { map } = variable;
    if (!map) return;
    addFeatureSource(map, sourceOf(kind));
    map.addLayer({
      id: `${kind}-markers`,
      type: "symbol",
      source: sourceOf(kind),
      layout: {
        // The strongest is placed first, so it is the one kept where they collide.
        "symbol-sort-key": byProperty("i", levels, (i) => -i, -1),
        "symbol-z-order": "source",
        "icon-image": byProperty("i", levels, (i) => `${icon}-${i}`, `${icon}-${fallback}`),
        "icon-size": byZoom(5, 0.3, 10, 0.7),
      },
    });
  });

  /** Mark each place and colour each town by its level, until `showMs` has passed. */
  return (marks: (Coord & { i: number })[], towns: Record<string, number>): void => {
    if (!variable.map) return;
    takeDown(kind === "lpgm" ? "intensity" : "lpgm");
    variable.cache[`show_${kind}`] = true;
    resendRts();
    paintTowns(variable.map, towns, kind === "lpgm" ? COLOR.LPGM : COLOR.INTENSITY);
    fadeStations(0.2);
    setMarkers(kind, marks);

    setTimeout(() => {
      if (!variable.cache[`show_${kind}`]) return;
      takeDown(kind);
      resendRts();
      focus();
      fadeStations(1);
      drawEewArea();
    }, showMs);
  };
}
