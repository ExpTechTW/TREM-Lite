/** The base map: its sources and the layers every feature draws over. */
import type { StyleSpecification } from "maplibre-gl";

import { proxied } from "@/features/map/mapProtocol";
import { COLOR } from "@/lib/constants";

// Keep the base map and terrain definition aligned with DPIP's shared map
// style. The DEM tiles are native Mapbox Terrain-RGB, so MapLibre can render
// the relief directly without an app-side elevation conversion.
// Tile/glyph traffic is rewritten onto the `trem://` protocol so it goes
// through the HTTP proxy instead of the WebView's own network stack. Tiles
// are the biggest winner from the 250 MB ETag LRU: large, near-static, and
// re-requested every launch.
const BASEMAP_TILE_URL = proxied("https://static.lb.exptech.dev/api/v1/map/tiles/{z}/{x}/{y}.pbf");
const BASEMAP_SOURCE_MAX_ZOOM = 9;
const TERRAIN_TILE_URL = proxied("https://static.lb.exptech.dev/api/v1/map/terrain/{z}/{x}/{y}.png");
const TERRAIN_SOURCE_MAX_ZOOM = 11;

export const MAP_STYLE: StyleSpecification = {
  version: 8,
  name: "ExpTech Studio",
  sources: {
    map: {
      type: "vector",
      // Inline the tile template (from .../tiles/tiles.json) instead of a
      // remote `url`. MapLibre must fetch a source's TileJSON before the
      // style can finish loading; through a slow/interfering system proxy
      // (e.g. Surge) that fetch intermittently stalls, so `isStyleLoaded()`
      // never turns true and `MapLoad` — which gates the ENTIRE data/render
      // pipeline (dots, reports, layers) — never fires. Inlining removes
      // that blocking dependency so the style parses synchronously.
      tiles: [BASEMAP_TILE_URL],
      minzoom: 0,
      maxzoom: BASEMAP_SOURCE_MAX_ZOOM,
      // Towns are coloured by feature state, keyed by town code (paintTowns).
      promoteId: { town: "CODE" },
    },
    terrain: {
      type: "raster-dem",
      tiles: [TERRAIN_TILE_URL],
      encoding: "mapbox",
      tileSize: 512,
      minzoom: 0,
      maxzoom: TERRAIN_SOURCE_MAX_ZOOM,
      // Deliberately wider than Taiwan so the edge of the DEM never appears
      // as a hard line while the user pans around the supported viewport.
      bounds: [110, 10, 132, 35],
    },
  },
  sprite: "",
  glyphs: proxied("https://cdn.jsdelivr.net/gh/exptechtw/map-assets/{fontstack}/{range}.pbf"),
  layers: [
    { id: "background", type: "background", paint: { "background-color": COLOR.MAP.BACKGROUND } },
    {
      id: "global",
      type: "fill",
      source: "map",
      "source-layer": "global",
      paint: { "fill-color": COLOR.MAP.GLOBAL_FILL, "fill-opacity": 1 },
    },
    {
      id: "county",
      type: "fill",
      source: "map",
      "source-layer": "city",
      paint: { "fill-color": COLOR.MAP.TW_COUNTY_FILL, "fill-opacity": 1 },
    },
    {
      id: "town",
      type: "fill",
      source: "map",
      "source-layer": "town",
      paint: {
        "fill-color": ["coalesce", ["feature-state", "color"], COLOR.MAP.TW_TOWN_FILL],
        "fill-opacity": 1,
      },
    },
    {
      id: "terrain-hillshade",
      type: "hillshade",
      source: "terrain",
      paint: {
        "hillshade-illumination-direction": 335,
        "hillshade-exaggeration": 0.3,
      },
    },
    {
      id: "town-outline",
      type: "line",
      source: "map",
      "source-layer": "town",
      paint: {
        "line-color": COLOR.MAP.TW_TOWN_OUTLINE,
        "line-width": 0.4,
        "line-opacity": 0.7,
      },
    },
    {
      id: "county-outline",
      type: "line",
      source: "map",
      "source-layer": "city",
      paint: { "line-color": COLOR.MAP.TW_COUNTY_OUTLINE },
    },
    {
      id: "tsunami",
      type: "line",
      source: "map",
      "source-layer": "tsunami",
      paint: { "line-opacity": 0, "line-width": 3 },
    },
  ],
};
