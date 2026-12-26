/**
 * Boots every feature module. Mirrors the load order of the old
 * archive/legacy/src/js/index/require.js. All subscriptions must be registered BEFORE
 * the map emits `MapLoad`, so call initFeatures() then setupMap().
 */
import { initAudio } from "@/features/alert/audio";
import { initAutostart } from "@/features/window/autostart";
import { createLogger } from "@/lib/logger";
import { initPipBridge } from "@/features/pip/pipBridge";
import { initNotifications } from "@/features/alert/notifications";
import { initSpeech } from "@/features/alert/speech";

import { initEventLog } from "./log/eventLog";
import { initData } from "./data/data";
import { initResource } from "./data/resource";
import { initRts } from "./rts/rts";
import { initEew } from "./eew/eew";
import { initEstimate } from "./estimate/estimate";
import { initFocus } from "./focus/focus";
import { initCross } from "./cross/cross";
import { initBox } from "./box/box";
import { initIntensity } from "./intensity/intensity";
import { initLpgm } from "./lpgm/lpgm";
import { initReport } from "./report/report";
import { initLoop } from "./loop/loop";
import { initUpdate } from "./update/update";
import { initWindowControl } from "./window/window";

const log = createLogger("init");

function guard(name: string, fn: () => void) {
  try {
    fn();
  } catch (e) {
    log.error(`功能模組 ${name} 初始化失敗：`, e);
  }
}

export function initFeatures(): void {
  // First: every event is logged before any module acts on it.
  guard("event-log", initEventLog);
  guard("autostart", initAutostart);
  guard("audio", initAudio);
  guard("notifications", initNotifications);
  guard("speech", initSpeech);
  guard("resource", initResource);
  guard("focus", initFocus);
  guard("rts", initRts);
  guard("eew", initEew);
  guard("estimate", initEstimate);
  guard("cross", initCross);
  guard("box", initBox);
  guard("intensity", initIntensity);
  guard("lpgm", initLpgm);
  guard("report", initReport);
  guard("loop", initLoop);
  guard("pip", initPipBridge);
  // Register the attention/PiP handlers after their data producers, matching
  // legacy require order so content state is ready before a window is shown.
  guard("window", initWindowControl);
  guard("update", initUpdate);
  guard("data", initData);
}
