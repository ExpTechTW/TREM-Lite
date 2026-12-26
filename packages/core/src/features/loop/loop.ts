/**
 * The flash of the crosses and detection boxes, and the watch on the live
 * data. Ported from archive/legacy/src/js/index/core/loop.js.
 */
import { refreshBox } from "@/features/box/box";
import { refreshCross } from "@/features/cross/cross";
import { rtsAsleep } from "@/features/data/data";
import { LAST_DATA_TIMEOUT_ERROR } from "@/lib/constants";
import { events } from "@/lib/events";
import { realNow, startClock } from "@/lib/ntp";
import { inReplay, variable } from "@/lib/variable";
import { ui } from "@/lib/variable.ui";

const BEAT_MS = 500;

let flash = false;
let mapReady = false;
let timer: ReturnType<typeof setInterval> | null = null;

/** A cross that blinks, or detection boxes / their stand-in wavefronts. */
function needsBeat(): boolean {
  return variable.data.eew.some((eew) => eew.status !== 3) || Object.keys(variable.data.rts?.box ?? {}).length > 0;
}

/** One phase of the flash. With nothing left to flash, clear up and stop. */
function beat(): void {
  const active = needsBeat();
  flash = active && !flash;
  refreshCross(flash);
  refreshBox(flash);
  if (active || !timer) return;
  clearInterval(timer);
  timer = null;
}

/** Start flashing if something needs it. Idle, this timer does not run. */
function poke(): void {
  if (!mapReady || timer || !needsBeat()) return;
  flash = false;
  beat();
  timer = setInterval(beat, BEAT_MS);
}

/**
 * 沒有資料事件可依賴，故仍需週期檢查；只有旗標改變時才發事件。
 * 主視窗隱藏時 RTS 串流休眠，只在有測站觸發時才送資料——沒資料不代表斷線。
 */
function watchData(): void {
  const error =
    !inReplay() && !rtsAsleep() && realNow() - variable.cache.last_data_time > LAST_DATA_TIMEOUT_ERROR;
  if (error === ui.internetError) return;
  ui.internetError = error;
  events.emit("InternetErrorChange", error);
}

export function initLoop(): void {
  setInterval(watchData, 1000);

  events.on("MapLoad", () => {
    mapReady = true;
    poke();
  });
  events.on("DataRts", poke);
  events.on("EewRelease", poke);
  events.on("EewUpdate", poke);

  startClock();
}
