/**
 * The intensity each active EEW is expected to bring, coloured over the towns.
 * Ported from archive/legacy/src/js/index/core/estimate.js.
 */
import { eewAreaIntensity, prepareIntensityModel, type EewArea } from "@/domain/eewMath";
import { search_loc_name, townColors } from "@/domain/utils";
import { paintTowns } from "@/features/map/mapSource";
import { INTENSITY_LIST } from "@/lib/constants";
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import { createLogger, fmtDur } from "@/lib/logger";
import type { EewData } from "@/lib/types";
import { variable, type EstimatedArea } from "@/lib/variable";

const log = createLogger("estimate");

/** From this level (5⁻) a town's city is warned about. */
const WARN_LEVEL = 5;

/** The cities already warned about in this episode. */
const warnedCities = new Set<string>();

/** The model's level for each town, raised where the EEW itself says more. */
function estimate(area: EewArea["area"], reported: Record<string, number[]> = {}): EstimatedArea {
  const towns: Record<string, number> = {};
  for (const code in area) towns[code] = area[code].level;
  for (const [level, codes] of Object.entries(reported)) {
    for (const code of codes) if (towns[code] < Number(level)) towns[code] = Number(level);
  }
  return { max_i: Math.max(0, ...Object.values(towns)), towns };
}

/** The model's answer in a line of the log: how many towns feel it, and the eight strongest. */
function summary(area: EewArea["area"], max: number): string {
  const name = (level: number) => INTENSITY_LIST[level] ?? level;
  const felt = Object.entries(area).filter(([, town]) => town.level > 0);
  const top = [...felt]
    .sort(([, a], [, b]) => b.level - a.level || a.dist - b.dist)
    .slice(0, 8)
    .map(([code, { level }]) => {
      const place = search_loc_name(Number(code));
      return `${place ? `${place.city}${place.town}` : code} ${name(level)}`;
    });
  return `${felt.length} 個鄉鎮有感，最大 ${name(max)}｜${top.join("、") || "無"}`;
}

async function updateEstimate({ id, serial, eq }: EewData): Promise<void> {
  const which = `預警 ${id} 第 ${serial} 報`;
  const started = performance.now();
  let area: EewArea["area"];
  try {
    ({ area } = await eewAreaIntensity(eq.lat, eq.lon, eq.depth, eq.mag));
  } catch (e) {
    log.warn(`${which} 的預估震度算不出來，地圖不上色：`, e);
    return;
  }

  // The answer can come after an update, an end or a switch to a replay.
  if (!variable.data.eew.some((eew) => eew.id === id && eew.serial === serial && !eew.EewEnd)) {
    log.debug(`${which} 的預估震度算完時，這一報已被更新或結束，丟棄`);
    return;
  }

  const estimated = estimate(area, eq.area);
  log.info(`${which} 預估震度：${summary(area, estimated.max_i)}｜計算 ${fmtDur(performance.now() - started)}`);
  variable.cache.eewIntensityArea[id] = estimated;
  drawEewArea();
}

/**
 * Colour the towns, then tell the legend — also when nothing is coloured,
 * because a measured report covers the map or the map is not ready, so that
 * its scale returns to the full range instead of staying cut.
 */
export function drawEewArea(): void {
  try {
    colourTowns();
  } finally {
    events.emit("EewAreaPaint");
  }
}

function colourTowns(): void {
  const { map, cache, data } = variable;
  if (!map || cache.show_lpgm || cache.show_intensity) return;

  // Only an EEW still held as active may colour the towns. An area left by one
  // whose end never reached here would otherwise keep them painted for as long
  // as the window stayed open, with the box already saying no warning is up.
  const areas = cache.eewIntensityArea;
  for (const id of Object.keys(areas)) {
    if (!data.eew.some((eew) => String(eew.id) === id)) delete areas[id];
  }

  // Under several EEWs a town takes the strongest.
  const towns: Record<string, number> = {};
  for (const area of Object.values(areas)) {
    for (const code in area.towns) towns[code] = Math.max(towns[code] ?? 0, area.towns[code]);
  }
  warnCities(towns);
  paintTowns(map, Object.keys(areas).length ? townColors(towns) : null);
}

/** Announce the cities with a town at WARN_LEVEL, when one of them is new. */
function warnCities(towns: Record<string, number>): void {
  const cities = new Set<string>();
  for (const code in towns) {
    const city = towns[code] >= WARN_LEVEL && search_loc_name(Number(code))?.city;
    if (city) cities.add(city);
  }
  if ([...cities].every((city) => warnedCities.has(city))) return;
  events.emit("EewNewAreaAlert", { data: { city_alert_list: [...cities] } });
  for (const city of cities) warnedCities.add(city);
}

export function initEstimate(): void {
  // The web fetches and builds the model now, not when the first EEW comes.
  if (!inTauri) void prepareIntensityModel().catch(() => {});
  events.on("EewRelease", ({ data }) => void updateEstimate(data));
  events.on("EewUpdate", ({ data }) => void updateEstimate(data));
  events.on("EewEnd", ({ data }) => {
    delete variable.cache.eewIntensityArea[data.id];
    // The episode is over: a city warned about for this EEW can be again for the next.
    warnedCities.clear();
    drawEewArea();
  });
}
