/**
 * Audio wiring — subscribes to domain events and forwards them to the Rust
 * audio engine (see src-tauri/src/audio). Ported from the routing logic of
 * archive/legacy/src/js/index/core/audio.js. On desktop all playback happens in Rust,
 * with the queue/priority/volume rules; on the web, webAudio.ts plays the same
 * clips by the same rules. Speech is handled separately by speech.ts so
 * effects and speech keep independent queues.
 */
import { invoke } from "@tauri-apps/api/core";

import { AUDIO } from "@/lib/constants";
import { getConfig } from "@/lib/config";
import { events, type TremEvents } from "@/lib/events";
import { inTauri } from "@/lib/env";
import { createLogger } from "@/lib/logger";
import { webAudio, type QueueName } from "./webAudio";

const log = createLogger("audio");

function enqueue(queue: QueueName, sound: string): void {
  log.info(`音效排入 ${queue} 佇列：${sound}`);
  if (!inTauri) return webAudio.enqueue(queue, sound);
  void invoke("audio_enqueue", { queue, sound });
}

function play(sound: string): void {
  log.info(`播放音效：${sound}`);
  if (!inTauri) return webAudio.play(sound);
  void invoke("audio_play", { sound });
}

function clearQueue(queue: QueueName): void {
  log.debug(`清空 ${queue} 佇列裡還沒播的音效`);
  if (!inTauri) return webAudio.clear(queue);
  void invoke("audio_clear", { queue });
}

/** Play a clip once for the settings page, cutting off the previous preview. */
export function preview(sound: string): void {
  log.info(`試聽音效：${sound}`);
  if (!inTauri) return webAudio.preview(sound);
  void invoke("audio_preview", { sound });
}

/** Silence everything playing or queued — at a live/replay boundary. */
export function stopAll(): void {
  log.info("停止所有音效（播放中與排隊中的）");
  if (!inTauri) return webAudio.stopAll();
  void invoke("audio_stop_all");
}

function allowed(setting: string): boolean {
  try {
    const on = !!getConfig()["check-box"][setting];
    if (!on) log.debug(`音效設定 ${setting} 關閉，這次不播`);
    return on;
  } catch {
    return false;
  }
}

/** Play a clip its setting allows: in its queue, or at once over whatever is playing. */
function effect(setting: string, sound: string, queue?: QueueName): void {
  if (!allowed(setting)) return;
  if (queue) enqueue(queue, sound);
  else play(sound);
}

/** The events that play one clip, whatever they carry. */
const EFFECTS: [event: keyof TremEvents, ...Parameters<typeof effect>][] = [
  ["EewAlert", "sound-effects-EEW2", AUDIO.ALERT, "eew"],
  ["RtsPga2", "sound-effects-PGA2", AUDIO.PGA2, "pga"],
  ["RtsPga1", "sound-effects-PGA1", AUDIO.PGA1, "pga"],
  ["RtsShindo2", "sound-effects-Shindo2", AUDIO.SHINDO2, "shindo"],
  ["RtsShindo1", "sound-effects-Shindo1", AUDIO.SHINDO1, "shindo"],
  ["RtsShindo0", "sound-effects-Shindo0", AUDIO.SHINDO0, "shindo"],
  ["ReportRelease", "sound-effects-Report", AUDIO.REPORT],
  ["LpgmRelease", "sound-effects-PAlert", AUDIO.INTENSITY],
  ["IntensityRelease", "sound-effects-PAlert", AUDIO.INTENSITY],
  ["IntensityUpdate", "sound-effects-PAlert", AUDIO.INTENSITY],
];

let bound = false;

/** Subscribe the audio engine to the event bus. Call once at startup. */
export function initAudio(): void {
  if (bound) return;
  bound = true;

  for (const [event, ...played] of EFFECTS) events.on(event, () => effect(...played));

  events.on("EewRelease", ({ data }) => {
    if (data.status == 1) effect("sound-effects-EEW2", AUDIO.ALERT, "eew");
    else effect("sound-effects-EEW", AUDIO.EEW, "eew");
  });
  events.on("EewUpdate", () => {
    clearQueue("update");
    effect("sound-effects-Update", AUDIO.UPDATE, "update");
  });
  // TSUNAMI always plays.
  events.on("TsunamiRelease", () => play(AUDIO.TSUNAMI));
}
