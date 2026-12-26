/**
 * An EEW's P and S wavefronts on the map.
 *
 * Both rings share one GeoJSON source, `waveSource(id)`: a P and an S polygon,
 * told apart by `ring`. Three layers filter theirs out — the S fill also reads
 * `bg`, off while the map is dragged — so a wavefront tick is one setData per
 * EEW, and the S ring is tiled once, not twice.
 */
import type { ExpressionSpecification, Map as MlMap } from "maplibre-gl";

import { distance } from "@/domain/distance";
import { mouseDown } from "@/features/focus/focus";
import { addFeatureSource, replaceFeatures } from "@/features/map/mapSource";
import { COLOR } from "@/lib/constants";
import { now } from "@/lib/ntp";
import type { EewData } from "@/lib/types";
import { variable } from "@/lib/variable";

import { kmPerPixel, travelTimes, wavefront, waveSource } from "./waves";

const TICK_MS = 100;

const IS_P: ExpressionSpecification = ["==", ["get", "ring"], "p"];
const IS_S: ExpressionSpecification = ["==", ["get", "ring"], "s"];
const IS_S_BG: ExpressionSpecification = ["all", IS_S, ["==", ["get", "bg"], true]];

const pOutline = (id: string) => `${id}-p-wave-outline`;
const sOutline = (id: string) => `${id}-s-wave-outline`;
const sFill = (id: string) => `${id}-s-wave-background`;

/** The rings last sent to the map, so that a step nobody could see does not rebuild them. */
interface Rings {
  lon: number;
  lat: number;
  zoom: number;
  bg: boolean;
  p: number;
  s: number;
}
const drawn = new Map<string, Rings>();

let timer: ReturnType<typeof setInterval> | null = null;

/** The S ring's outline and, beneath the county borders, its fill. */
function addSLayers(map: MlMap, id: string, color: string): void {
  const source = waveSource(id);
  map.addLayer({
    id: sOutline(id),
    type: "line",
    source,
    filter: IS_S,
    paint: { "line-color": color, "line-width": 2 },
  });
  map.addLayer(
    { id: sFill(id), type: "fill", source, filter: IS_S_BG, paint: { "fill-color": color, "fill-opacity": 0.25 } },
    "county",
  );
}

function removeLayers(map: MlMap, ...layers: string[]): void {
  for (const layer of layers) if (map.getLayer(layer)) map.removeLayer(layer);
}

/** Put an EEW's rings on the map, unless they are there already, and let them grow. */
export function addRings(eew: EewData): void {
  const { map } = variable;
  if (!map) return;
  const { id } = eew;
  const source = waveSource(id);
  if (!map.getSource(source)) addFeatureSource(map, source, { tolerance: 1, buffer: 128 });
  if (!map.getLayer(pOutline(id))) {
    map.addLayer({
      id: pOutline(id),
      type: "line",
      source,
      filter: IS_P,
      paint: { "line-color": COLOR.EEW.P, "line-width": 1 },
    });
  }
  if (!map.getLayer(sOutline(id))) {
    addSLayers(map, id, eew.status === 1 ? COLOR.EEW.S.ALERT : COLOR.EEW.S.WARN);
  }
  timer ??= setInterval(growRings, TICK_MS);
}

/** The EEW became an alert: its S ring turns red, and goes back on top. */
export function alertRings(id: string): void {
  const { map } = variable;
  if (!map?.getSource(waveSource(id))) return;
  removeLayers(map, sOutline(id), sFill(id));
  addSLayers(map, id, COLOR.EEW.S.ALERT);
}

export function removeRings(id: string): void {
  drawn.delete(id);
  const { map } = variable;
  if (!map) return;
  removeLayers(map, pOutline(id), sOutline(id), sFill(id));
  if (map.getSource(waveSource(id))) map.removeSource(waveSource(id));
}

/** The nearest and farthest the view gets from an epicentre, km: a ring outside that range is not in it. */
interface Reach {
  near: number;
  far: number;
}

/** Half a view is added on each side, so a ring is there before the map is moved to it. */
function reach(map: MlMap, lon: number, lat: number): Reach {
  const view = map.getBounds();
  const [west, south, east, north] = [view.getWest(), view.getSouth(), view.getEast(), view.getNorth()];
  const [dx, dy] = [(east - west) / 2, (north - south) / 2];
  const [w, s, e, n] = [west - dx, south - dy, east + dx, north + dy];
  const clamp = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));
  return {
    near: distance(lat, lon, clamp(lat, s, n), clamp(lon, w, e)),
    far: Math.max(...[s, n].flatMap((y) => [w, e].map((x) => distance(lat, lon, y, x)))),
  };
}

/** Whether a ring grown from `a` to `b` km looks the same: within a pixel, or out of view on the same side. */
function sameRing(a: number, b: number, pixel: number, { near, far }: Reach): boolean {
  return Math.abs(a - b) < pixel || Math.max(a, b) < near || Math.min(a, b) > far;
}

/** Whether both rings would come out the same. */
function samePicture(map: MlMap, a: Rings, b: Rings): boolean {
  if (a.bg !== b.bg || a.lon !== b.lon || a.lat !== b.lat || a.zoom !== b.zoom) return false;
  const pixel = kmPerPixel(b.lat, b.zoom);
  const view = reach(map, b.lon, b.lat);
  return sameRing(a.p, b.p, pixel, view) && sameRing(a.s, b.s, pixel, view);
}

/** One tick for every EEW; the last one gone, the timer stops. */
function growRings(): void {
  const { map } = variable;
  if (!map || !variable.data.eew.length) {
    if (timer) clearInterval(timer);
    timer = null;
    return;
  }
  const times = travelTimes();
  if (!times) return;
  // 拖動地圖時不畫 S 波背景圈，避免拖動中閃爍（對應舊版 FocusManager.mouseDown()）。
  const bg = !mouseDown();
  const zoom = Math.round(map.getZoom() * 1000) / 1000;
  for (const eew of variable.data.eew) {
    if (!map.getSource(waveSource(eew.id))) continue;
    const { lon, lat, depth, time } = eew.eq;
    eew.dist = times.radii(depth, time, now());
    const next: Rings = { lon, lat, zoom, bg, p: eew.dist.p_dist, s: eew.dist.s_dist };
    const last = drawn.get(eew.id);
    if (last && samePicture(map, last, next)) continue;
    drawn.set(eew.id, next);
    replaceFeatures(map, waveSource(eew.id), [
      wavefront(lon, lat, next.p, zoom, { ring: "p" }),
      wavefront(lon, lat, next.s, zoom, { ring: "s", bg }),
    ]);
  }
}
