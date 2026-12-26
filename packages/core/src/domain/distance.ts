/**
 * Great-circle distance (km) by the spherical law of cosines.
 *
 * Legacy took each latitude's sine and cosine through `atan(tan(x))`, which is
 * x itself for any latitude (|x| < 90°): four tangents and four arctangents on
 * every call, for nothing. Over every pair of towns, 99.3% of distances come
 * out identical without them; the rest differ by rounding, at most 9.5 cm, and
 * only for two points in the same place — where the arccosine's argument is 1
 * and the formula's own noise is that large either way. The callers only ever
 * compare a distance with another or with 50 km, and no comparison changes.
 *
 * The cosine is capped at 1: for two points in the same place it can round to
 * just above, and the arccosine of that is NaN — which the nearest-station
 * searches then skip, choosing a station farther away. Capped, it is 0.
 */
export function distance(latA: number, lngA: number, latB: number, lngB: number): number {
  const radLatA = (latA * Math.PI) / 180;
  const radLatB = (latB * Math.PI) / 180;
  const dLng = (lngA * Math.PI) / 180 - (lngB * Math.PI) / 180;
  const cos = Math.sin(radLatA) * Math.sin(radLatB) + Math.cos(radLatA) * Math.cos(radLatB) * Math.cos(dLng);
  return Math.acos(Math.min(1, cos)) * 6371.008;
}
