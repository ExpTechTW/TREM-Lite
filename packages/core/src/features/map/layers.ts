/** The few map-layer building blocks every feature repeats. */
import type { ExpressionSpecification, GeoJSONSourceSpecification, Map as MlMap } from "maplibre-gl";

/** An empty GeoJSON source, filled later through mapSource.ts. */
export function addFeatureSource(
  map: MlMap,
  id: string,
  options: Pick<GeoJSONSourceSpecification, "tolerance" | "buffer"> = {},
): void {
  map.addSource(id, { type: "geojson", data: { type: "FeatureCollection", features: [] }, ...options });
}

export function point(
  lon: number,
  lat: number,
  properties: GeoJSON.GeoJsonProperties = {},
): GeoJSON.Feature<GeoJSON.Point> {
  return { type: "Feature", geometry: { type: "Point", coordinates: [lon, lat] }, properties };
}

/** A value that grows linearly with zoom, from `v1` at `z1` to `v2` at `z2`. */
export function byZoom(z1: number, v1: number, z2: number, v2: number): ExpressionSpecification {
  return ["interpolate", ["linear"], ["zoom"], z1, v1, z2, v2];
}

/** `of(key)` where the feature's `property` is one of `keys`, else `fallback`. */
export function byProperty<T extends string | number>(
  property: string,
  keys: readonly number[],
  of: (key: number) => T,
  fallback: T,
): ExpressionSpecification {
  return ["match", ["get", property], ...keys.flatMap((k) => [k, of(k)]), fallback] as unknown as ExpressionSpecification;
}

export const LEVELS_1_TO_9 = [1, 2, 3, 4, 5, 6, 7, 8, 9] as const;
export const LEVELS_9_TO_1 = [9, 8, 7, 6, 5, 4, 3, 2, 1] as const;
