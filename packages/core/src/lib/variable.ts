/**
 * Mutable app-state singleton — ported from `TREM.variable` in constant.js.
 *
 * The imperative data/feature layer (features/data, rts/eew/… map drivers) reads
 * and writes this object directly, exactly like the Electron app did. React
 * overlays stay reactive by subscribing to the `events` bus (see hooks/useTremEvent)
 * and pulling from here, plus the mutable `ui` object (variable.ui.ts) for shared
 * UI values.
 */
import type { Map as MlMap } from "maplibre-gl";

import type { Coord, EewData, IntensityReport, LpgmReport, ReportListItem, RtsData, Station } from "./types";
import type { RtsTriggerLocation } from "./variable.ui";

/** The level an EEW is expected to bring each town, by town code, and the highest of them. */
export interface EstimatedArea {
  max_i: number;
  towns: Record<string, number>;
}

/** What the trigger's sounds remember between frames (features/rts/alertSound.ts). */
export interface AlertAudio {
  shindo: number;
  pga: number;
  status: { shindo: number; pga: number };
  count: { pga_1: number; pga_2: number; shindo_1: number; shindo_2: number };
}

/** No trigger: nothing has sounded yet. */
export const quietAudio = (): AlertAudio => ({
  shindo: -1,
  pga: -1,
  status: { shindo: 0, pga: 0 },
  count: { pga_1: 0, pga_2: 0, shindo_1: 0, shindo_2: 0 },
});

/** What is remembered of an id: when it was first seen, and the last serial taken (features/data/lifecycle.ts). */
export interface Seen {
  last_time: number;
  serial: number;
}

export interface TremVariable {
  map: MlMap | null;
  data: {
    rts: RtsData | null;
    intensity: IntensityReport[];
    /** The report panel's rows. */
    report: ReportListItem[];
    eew: EewData[];
    lpgm: LpgmReport[];
  };
  /** 0 realtime (SSE) | 2 replay (HTTP) | 3 replay (file). 1, legacy's WebSocket mode, is never set. */
  play_mode: number;
  replay: { start_time: number; local_time: number };
  /** Hex-id stations of the rts.v1 feed (see features/data/resource.ts). */
  station: Record<string, Station> | null;
  /** Decimal-id stations of the older network, still named by lpgm reports. */
  legacyStation: Record<string, Station> | null;
  cache: {
    rts_alert: boolean;
    unstable: number;
    rts_trigger: { max: number; loc: RtsTriggerLocation[] };
    /** The report the idle map shows (features/report/shownReport.ts). */
    last_report: ReportListItem | null;
    /** Each active EEW's estimate, by its id (features/estimate). */
    eewIntensityArea: Record<string, EstimatedArea>;
    show_intensity: boolean;
    show_lpgm: boolean;
    eew_last: Record<string, Seen>;
    intensity_last: Record<string, Seen>;
    /** The clock's calibration: server − local, ms (lib/ntp.ts). */
    time: { offset: number };
    intensity: { time: number; max: number };
    last_data_time: number;
    last_rts_alert: number;
    /** What each overlay has on the map, for the camera to frame (features/focus). */
    bounds: Record<"rts" | "intensity" | "report" | "lpgm", Coord[]>;
    audio: AlertAudio;
  };
}

export const variable: TremVariable = {
  map: null,
  data: {
    rts: null,
    intensity: [],
    report: [],
    eew: [],
    lpgm: [],
  },
  play_mode: 0,
  replay: { start_time: 0, local_time: 0 },
  station: null,
  legacyStation: null,
  cache: {
    rts_alert: false,
    unstable: 0,
    rts_trigger: { max: 0, loc: [] },
    last_report: null,
    eewIntensityArea: {},
    show_intensity: false,
    show_lpgm: false,
    eew_last: {},
    intensity_last: {},
    time: { offset: 0 },
    intensity: { time: 0, max: 0 },
    last_data_time: 0,
    last_rts_alert: 0,
    bounds: { rts: [], intensity: [], report: [], lpgm: [] },
    audio: quietAudio(),
  },
};

/** A replay, from the server or from a file, drives the app instead of the live feed. */
export function inReplay(): boolean {
  return variable.play_mode === 2 || variable.play_mode === 3;
}

/**
 * An earthquake still holds the map: an EEW, the 15 s after an RTS alert, an
 * intensity or long-period overlay, or a replay. Without station data there
 * is no alert to measure those 15 s from.
 */
export function eventHoldsMap(): boolean {
  if (variable.cache.show_lpgm || variable.cache.show_intensity) return true;
  if (variable.data.eew.length > 0) return true;
  if (inReplay()) return true;
  const time = variable.data.rts?.time;
  return time != null && time - variable.cache.last_rts_alert < 15000;
}
