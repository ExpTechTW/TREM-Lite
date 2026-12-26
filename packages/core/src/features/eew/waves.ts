/**
 * P/S wavefronts, shared by the EEW rings (eew.ts) and the flashing rings of
 * the earthquakes the RTS feed lists (box.ts).
 */
import { decodeTimeTable } from "@/data/bindata";
import timeBinUrl from "@/data/time.bin?url";
import { TravelTimes } from "@/domain/travelTimes";
import { http } from "@/lib/http";

// Needed only once an earthquake is under way, long after startup.
let table: TravelTimes | null = null;
void http
  .asset(timeBinUrl)
  .then((buf) => {
    table = new TravelTimes(decodeTimeTable(buf));
  })
  .catch(() => {});

/** The travel times, or null while their table is still loading. */
export function travelTimes(): TravelTimes | null {
  return table;
}

/** The source an EEW's P and S rings are drawn from (rings.ts; cross.ts reads it). */
export const waveSource = (id: string) => `${id}-wave`;

/** Vertices of a fully detailed wavefront. Coarser rings step through this table. */
const RING_STEPS = 256;
const RAD = Math.PI / 180;
const DEG = 180 / Math.PI;
const EARTH_KM = 6371;
/** Web Mercator kilometres per pixel at zoom 0 on the equator. */
const KM_PER_PX_Z0 = 156.54303392;

/** The sine and cosine of every vertex's bearing. */
const BEARINGS = Array.from({ length: RING_STEPS }, (_, i) => {
  const rad = (i / RING_STEPS) * 2 * Math.PI;
  return { sin: Math.sin(rad), cos: Math.cos(rad) };
});

/** The size of a pixel at this latitude and zoom: a ring that grew less is the same picture. */
export function kmPerPixel(lat: number, zoom: number): number {
  return (KM_PER_PX_Z0 * Math.cos(lat * RAD)) / 2 ** zoom;
}

/**
 * The circle of `km` around a point, as a polygon on the sphere, with a vertex
 * about every 8 pixels at this zoom — at least 16, at most all 256.
 *
 * `sin φ2` is `a + b·cos θ`, the value `asin` is given, so it is not computed
 * again; and `b`, `cos φ1·sin δ`, is also the factor of `sin θ` in the `atan2`.
 */
export function wavefront(
  lon: number,
  lat: number,
  km: number,
  zoom: number,
  properties: GeoJSON.GeoJsonProperties,
): GeoJSON.Feature<GeoJSON.Polygon> {
  const sinLat = Math.sin(lat * RAD);
  const cosDelta = Math.cos(km / EARTH_KM);
  const a = sinLat * cosDelta;
  const b = Math.cos(lat * RAD) * Math.sin(km / EARTH_KM);

  const vertices = Math.max(16, Math.ceil((2 * Math.PI * km) / kmPerPixel(lat, zoom) / 8));
  const stride = Math.max(1, Math.floor(RING_STEPS / vertices));
  const ring: number[][] = [];
  for (let i = 0; i < RING_STEPS; i += stride) {
    const { sin, cos } = BEARINGS[i];
    const sinLat2 = Math.min(1, Math.max(-1, a + b * cos));
    ring.push([lon + Math.atan2(sin * b, cosDelta - sinLat * sinLat2) * DEG, Math.asin(sinLat2) * DEG]);
  }
  ring.push(ring[0]);
  return { type: "Feature", properties, geometry: { type: "Polygon", coordinates: [ring] } };
}
