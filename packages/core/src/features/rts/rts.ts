/**
 * The real-time station frames: the station dots, the trigger's sounds and
 * ranking, and what the map shows while no earthquake holds it.
 * Ported from archive/legacy/src/js/index/core/rts.js.
 */
import { intensity_float_to_int, int_to_string, search_loc_name } from "@/domain/utils";
import { refreshEewBox } from "@/features/eew/infoBox";
import { isAutoFocusLocked } from "@/features/focus/focus";
import { setFeatures } from "@/features/map/mapSource";
import { forgetReportPoint, showReportPoint } from "@/features/report/report";
import { getConfig, idleMap, onConfigUpdated } from "@/lib/config";
import { events } from "@/lib/events";
import type { Coord, ReportListItem, RtsData, Station } from "@/lib/types";
import { eventHoldsMap, quietAudio, variable } from "@/lib/variable";
import { ui } from "@/lib/variable.ui";

import { raiseAlertSound, settleAlertSound } from "./alertSound";
import { addDot, addIcon, addStationLayers, addZero, clearDots, drawDots, keepDots, redrawDots } from "./dots";
import { rankPlaces, strongestBand } from "./ranking";
import { resendRts } from "./resend";
import { ShakeGrid } from "./shakeLevel";
import { TownPeaks } from "./townPeaks";

/** A second trigger this soon after the last means the readings are unstable. */
const UNSTABLE_MS = 300_000;

/** The bottom-right ranking's 60 s memory; everything else reads each frame as it comes. */
const townPeaks = new TownPeaks(search_loc_name);

/** What a frame's stations add up to. */
interface Summary {
  /** The feed lists a detection box: an earthquake is being detected. */
  alert: boolean;
  /** Stations triggered on their own, box or not. */
  trigger: number;
  /** Where the triggered stations are, during an alert. */
  alerting: Coord[];
  /** The strongest PGA of all stations. */
  pga: number;
  /** See shakeLevel.ts. */
  level: number;
}

const NO_STATIONS: Summary = { alert: false, trigger: 0, alerting: [], pga: 0, level: 0 };

function hasReading(rts: RtsData): boolean {
  for (const id in rts.station) if (rts.station[id].pga > -Infinity) return true;
  return false;
}

/** Follow the alert across frames: whether it is on, when it was last, and its sounds' memory. */
function trackAlert(alert: boolean, time: number): void {
  const { cache } = variable;
  if (alert) {
    const again = !cache.rts_alert && cache.last_rts_alert && time - cache.last_rts_alert < UNSTABLE_MS;
    if (again) cache.unstable = time;
    cache.last_rts_alert = time;
  } else {
    cache.audio = quietAudio();
  }
  cache.rts_alert = alert;
}

/** Read every station of a frame once: its dot, the alert's sounds, and the summary. */
function readStations(rts: RtsData, stations: Record<string, Station>): Summary {
  const alert = !!rts.box && Object.keys(rts.box).length > 0;
  trackAlert(alert, rts.time ?? 0);

  // String(): YAML reads an all-digit hex id back as a number.
  const ownStation = String(getConfig()["realtime-station-id"]);
  const eewActive = variable.data.eew.length > 0;
  // An intensity or long-period report draws its own markers over the dots.
  const overlay = variable.cache.show_intensity || variable.cache.show_lpgm;

  const alerting: Coord[] = [];
  const shake = new ShakeGrid();
  let trigger = 0;
  let pga = 0;
  let alertPga = -1;
  let alertLevel = -1;

  for (const id in rts.station) {
    const at = stations[id]?.info.at(-1);
    if (!at) continue;
    const { lon, lat } = at;
    const st = rts.station[id];
    st.alert = !!st.alert;

    if (st.pga > pga) pga = st.pga;
    if (st.alert) trigger++;
    shake.add(lon, lat, st.i);

    if (id === ownStation) {
      const place = search_loc_name(at.code);
      ui.currentStation = {
        loc: place ? `${place.city}${place.town}` : "",
        i: intensity_float_to_int(st.i),
        rawI: st.i,
        pga: st.pga,
      };
    }

    if (alert && st.alert) {
      const level = intensity_float_to_int(st.i);
      if (!overlay && level > 0) addIcon(level, lon, lat);
      else if (!overlay && eewActive) addZero(lon, lat);
      else addDot(level, lon, lat);

      alerting.push({ lon, lat });
      if (st.pga > alertPga) alertPga = st.pga;
      if (level > alertLevel) alertLevel = level;
      raiseAlertSound(pga, level);
    } else if (!eewActive) {
      addDot(st.i, lon, lat);
    }
  }
  settleAlertSound(alertPga, alertLevel);

  return { alert, trigger, alerting, pga, level: shake.level() };
}

/** Take the report's markers off the map. */
function clearReport(): void {
  variable.cache.bounds.report = [];
  forgetReportPoint();
  if (variable.map) setFeatures(variable.map, "report-markers-geojson", []);
}

/** Settle what the map shows: the stations, or while nothing holds it perhaps the latest report. */
function drawFrame(rts: RtsData | null): void {
  const { map, cache } = variable;
  const live = variable.play_mode === 0;
  const idle = eventHoldsMap() ? null : idleMap();

  // No stations while live — a lost connection, or just back from a replay —
  // keeps the last dots when idle shows stations.
  if (rts && idle === "report") clearDots();
  else if (!rts && live && idle === "rts") keepDots();
  drawDots(map);
  if (!map) forgetReportPoint();

  // …and otherwise falls back to the report, whatever holds the map, or the
  // replay's markers would leave with nothing in their place.
  const report = rts ? idle === "report" : live && idle !== "rts";
  if (report) {
    // 使用者鎖定地圖查看報告時不重畫報告點，避免打斷（對應舊版 rts.js:354）。
    if (!cache.bounds.report.length || !isAutoFocusLocked()) {
      showReportPoint(cache.last_report as ReportListItem | null);
    }
  } else if (rts || live) {
    clearReport();
  }
}

/** The places being shaken: this frame's for the trigger box, 60 s of peaks for the ranking. */
function rankFrame(rts: RtsData | null): void {
  // A frame without data (a lost connection, a mode boundary) leaves the ranking as it was.
  const towns = rts?.int ?? [];
  if (rts) {
    ui.rtsIntensityRows = rankPlaces(townPeaks.update(towns, rts.time ?? 0)).sort((a, b) => b.i - a.i);
  }

  const trigger = variable.cache.rts_trigger;
  const max = towns[0]?.i ?? 0;
  if (towns.length) {
    trigger.loc = rankPlaces(strongestBand(towns), 8);
    trigger.max = max;
    refreshEewBox();
  } else {
    trigger.loc = [];
  }
  ui.maxIntensity = { i: max, label: int_to_string(max) };
}

function onFrame(rts: RtsData | null): void {
  // A frame without a single station reading is ignored.
  if (!variable.station || (rts && !hasReading(rts))) return;

  clearDots();
  const { alert, trigger, alerting, pga, level } = rts ? readStations(rts, variable.station) : NO_STATIONS;
  drawFrame(rts);
  rankFrame(rts);

  ui.maxPga = pga;
  ui.maxPgaIntensity = alert && pga >= 5 ? intensity_float_to_int(2 * Math.log10(pga) + 0.7) : 0;
  ui.rtsInfo = { level, trigger };
  variable.cache.bounds.rts = alerting;
  const { unstable } = variable.cache;
  ui.unstable = !!unstable && (rts?.time ?? 0) - unstable < UNSTABLE_MS;
}

function resetMode(): void {
  ui.currentStation = null;
  ui.rtsInfo = { level: 0, trigger: 0 };
  ui.rtsIntensityRows = [];
  ui.maxIntensity = { i: 0, label: int_to_string(0) };
  ui.maxPga = 0;
  ui.maxPgaIntensity = 0;
  ui.unstable = false;
  townPeaks.clear();
  redrawDots();
  forgetReportPoint();
}

export function initRts(): void {
  events.on("DataModeReset", resetMode);
  events.on("MapLoad", () => {
    if (variable.map) addStationLayers(variable.map);
  });
  events.on("DataRts", (ans) => onFrame(ans.data));

  // 無地震時的地圖改了就立刻重畫。地震進行中不換畫面，回到閒置的下一幀會用新的選擇。
  let idleShown = idleMap();
  void onConfigUpdated(() => {
    const next = idleMap();
    if (next === idleShown) return;
    idleShown = next;
    if (!eventHoldsMap()) resendRts();
  });
}
