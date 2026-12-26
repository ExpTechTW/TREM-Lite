/**
 * A report's replay. Entering and leaving go through the same switch as the
 * file replay (switchPlayMode), so either way every piece of state — data,
 * alert caches, the RTS ranking and trigger history, overlays, sounds —
 * starts clean on the other side.
 * Ported from archive/legacy/src/js/index/core/replay.js.
 */
import { switchPlayMode } from "@/features/data/data";
import { focus, focus_reset, isAutoFocusLocked } from "@/features/focus/focus";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { now } from "@/lib/ntp";
import { variable } from "@/lib/variable";

const log = createLogger("replay");

/**
 * How long a replay runs before it leaves by itself. Everything in it is over
 * by then: a shake report, the longest lived, ends 600 s after its shake.
 */
const REPLAY_MAX_MS = 600_000;

let timeLimit: ReturnType<typeof setInterval> | undefined;

export function startReplay(time: number, reportId?: string): void {
  log.info(`開始重播${reportId ? `報告 ${reportId}` : ""}，最長 ${REPLAY_MAX_MS / 1000} 秒`);
  switchPlayMode(2, { start_time: Number(time), local_time: 0, dev: false });
  events.emit("ReplayStateChange", { active: true, ...(reportId ? { reportId } : {}) });
  clearInterval(timeLimit);
  timeLimit = setInterval(() => {
    if (variable.play_mode !== 2) {
      clearInterval(timeLimit);
      return;
    }
    // Read on the replay's own clock, so a machine that slept through part of
    // the replay still leaves it at 600 s of replay.
    if (now() - variable.replay.start_time > REPLAY_MAX_MS) {
      log.info(`重播滿 ${REPLAY_MAX_MS / 1000} 秒，自動結束`);
      stopReplay();
    }
  }, 1000);
}

export function stopReplay(): void {
  clearInterval(timeLimit);
  switchPlayMode(0, { start_time: 0, local_time: 0, dev: false });
  events.emit("ReplayStateChange", { active: false });
  if (isAutoFocusLocked()) return;
  setTimeout(() => {
    focus_reset();
    focus();
  }, 1500);
}
