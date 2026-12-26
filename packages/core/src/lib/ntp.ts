/**
 * The app's standard time. Every wall-clock reading in the app — what the
 * clock shows, a report's or an EEW's age, when data last came — goes through
 * here, never through the local clock alone.
 *
 *   realNow()  the calibrated time: the local clock plus the offset `syncClock`
 *              measured against ExpTech's time server
 *   now()      the same, or the replay's clock while a replay runs — the time
 *              the data being shown belongs to
 *
 * Calibration (every CALIBRATE_MS, and at start): the desktop asks Rust
 * (src-tauri/src/ntp.rs — SNTP to time.exptech.com.tw, or HTTP when UDP is
 * blocked); the web asks lb.exptech.dev/ntp over HTTP itself. Both take the NTP
 * offset ((t2 − t1) + (t3 − t4)) / 2. The web cannot read the server's
 * x-ntp-t2/t3 headers across origins, so it uses the body, which is t3, for
 * both t2 and t3 — the server's own time between them is well under a
 * millisecond.
 *
 * When neither answers (UDP blocked and the HTTP time server out of reach, or
 * a round trip too slow to trust), the realtime stream's heartbeat, which
 * carries the server's unix second, stands in: `adoptServerTime`. Without it a
 * clock a few minutes fast made every EEW look older than 240 s, and all of
 * them were dropped.
 *
 * Elapsed time (a timeout, a rate) is not wall-clock time: it is measured with
 * performance.now(), which a calibration never moves.
 */
import { invoke } from "@tauri-apps/api/core";

import { inTauri } from "./env";
import { http } from "./http";
import { createLogger } from "./logger";
import { variable } from "./variable";

const log = createLogger("clock");
const CALIBRATE_MS = 600_000;
const HTTP_NTP = "https://lb.exptech.dev/ntp";
/** A sample whose round trip took longer than this says too little. */
const MAX_RTT_MS = 1_000;
/** A calibration younger than this outranks the stream's heartbeat. */
const TRUSTED_MS = 30 * 60_000;
/** A heartbeat closer to the clock than this changes nothing. */
const MAX_SKEW_MS = 5_000;
/** performance.now() of the last successful calibration. */
let calibratedAt = -Infinity;

/** Calibrated wall-clock time in ms. */
export function realNow(): number {
  return Date.now() + variable.cache.time.offset;
}

/** Replay-aware standard time in ms: the replay's clock during a replay. */
export function now(): number {
  const v = variable;
  if ((v.play_mode === 2 || v.play_mode === 3) && v.replay.start_time) {
    // Match the legacy clock: anchor elapsed real time on the first replay
    // tick. Without this initialization `Date.now() - 0` adds an entire Unix
    // epoch to the requested archive timestamp.
    if (!v.replay.local_time) v.replay.local_time = realNow();
    return v.replay.start_time + (realNow() - v.replay.local_time);
  }
  return realNow();
}

async function measure(): Promise<{ offset_ms: number; rtt_ms: number; via: string }> {
  if (inTauri) return invoke("ntp_sync");
  const t1 = Date.now();
  const res = await http.request(HTTP_NTP, { store: false, timeout: 3_000 });
  const t4 = Date.now();
  const t3 = Number((await res.text()).trim());
  if (!res.ok || !Number.isFinite(t3)) throw new Error(`ntp: HTTP ${res.status}`);
  return { offset_ms: (t3 - t1 + (t3 - t4)) / 2, rtt_ms: t4 - t1, via: "http" };
}

/** Measure the offset once; a failed or slow measurement keeps the last one. */
export async function syncClock(): Promise<void> {
  try {
    const r = await measure();
    if (r.rtt_ms > MAX_RTT_MS) throw new Error(`來回 ${Math.round(r.rtt_ms)}ms，超過 ${MAX_RTT_MS}ms 不採用`);
    const before = variable.cache.time.offset;
    variable.cache.time.offset = r.offset_ms;
    calibratedAt = performance.now();
    log.info(
      `校時（${r.via}）：本機時鐘差 ${r.offset_ms >= 0 ? "+" : ""}${r.offset_ms.toFixed(1)}ms（上次 ${before.toFixed(1)}ms），來回 ${r.rtt_ms.toFixed(1)}ms`,
    );
  } catch (err) {
    log.warn("校時失敗，沿用上次的時鐘差：", err);
  }
}

/**
 * The server's time, from a heartbeat (`serverMs`, to the second), adopted when
 * no calibration has succeeded for TRUSTED_MS and the clock is off by more than
 * MAX_SKEW_MS. Accurate to about a second — plenty for an EEW's 240 s window.
 */
export function adoptServerTime(serverMs: number, via: string): void {
  if (performance.now() - calibratedAt < TRUSTED_MS) return;
  const offset = serverMs - Date.now();
  const before = variable.cache.time.offset;
  if (Math.abs(offset - before) < MAX_SKEW_MS) return;
  variable.cache.time.offset = offset;
  log.warn(
    `校時一直失敗，改用${via}的伺服器時間：本機時鐘差 ${offset >= 0 ? "+" : ""}${Math.round(offset)}ms（原本 ${Math.round(before)}ms）`,
  );
}

/** Calibrate now and every CALIBRATE_MS. */
export function startClock(): void {
  void syncClock();
  setInterval(() => void syncClock(), CALIBRATE_MS);
}
