/**
 * Where the data comes from, and the one way to change it — ported from
 * archive/legacy/src/js/index/data/data.js.
 *
 *   play_mode 0  live: the SSE stream (liveStream.ts)
 *             2  a report's replay: the HTTP archives, polled at its clock
 *             3  a file replay: recorded frames under <appData>/replay
 *
 * Whichever it is, station frames go out as DataRts, and the EEWs, shake
 * reports and long-period reports through their lifecycles, which emit the
 * domain events.
 */
import { stopAll as stopSounds } from "@/features/alert/audio";
import { stopSpeech } from "@/features/alert/speech";
import { LAST_DATA_TIMEOUT_ERROR } from "@/lib/constants";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { now, realNow } from "@/lib/ntp";
import type { EewData, RtsData } from "@/lib/types";
import { variable, type TremVariable } from "@/lib/variable";

import { processEew } from "./eewLifecycle";
import { listFrames, readFrame, type ReplayFrame } from "./fileReplay";
import { abortPolls, pollArchives } from "./httpReplay";
import { processIntensity } from "./intensityLifecycle";
import { openLiveStream, type LiveStream } from "./liveStream";
import { LoopPace } from "./loopPace";
import { processLpgm } from "./lpgmLifecycle";
import { resetDomainState } from "./modeReset";
import { rtsAsleep, watchSleep } from "./sleep";

export { rtsAsleep } from "./sleep";

const log = createLogger("data");

const MODE_NAME: Record<number, string> = { 0: "即時", 2: "報告重播", 3: "檔案重播" };

const pace = new LoopPace();
let loopTimer: ReturnType<typeof setTimeout> | null = null;
/** The live stream while play_mode is 0, from the loop's first run. */
let stream: LiveStream | null = null;
/** A file replay's frames still to be played. */
let frames: ReplayFrame[] = [];
/** Bumped by every mode switch: an answer still pending across one is dropped. */
let epoch = 0;
let started = false;

/** Wire the window's sleep, the data loop (from MapLoad) and the file replay. Call once. */
export function initData(): void {
  if (started) return;
  started = true;

  watchSleep((asleep) => stream?.setBackground(asleep));
  let mapLoaded = false;
  events.on("MapLoad", () => {
    if (mapLoaded) return;
    mapLoaded = true;
    schedule(0);
  });
  void startFileReplay();
}

/** Run the loop once per pace.interval, instead of waking every 100 ms to check. */
function schedule(delay: number): void {
  if (loopTimer) clearTimeout(loopTimer);
  loopTimer = setTimeout(() => void run(), delay);
}

async function run(): Promise<void> {
  schedule(pace.interval);
  if (variable.play_mode === 0) runLive();
  else if (variable.play_mode === 3) await playFrame();
  else await pollReplay();
}

function setRts(rts: RtsData | null): void {
  variable.data.rts = rts;
  events.emit("DataRts", { info: { type: variable.play_mode }, data: rts });
}

// ─── live ───────────────────────────────────────────────────────────────────

function runLive(): void {
  stream ??= startStream();
  // An EEW and a shake report both end by age, but the stream sends one
  // only when it is issued, never when it expires: age them here, as every
  // poll does. Left unaged, an EEW the server had already stopped listing
  // stayed in `variable.data.eew` (and kept the towns coloured by its
  // predicted intensity) until the window was reloaded.
  processEew([]);
  processIntensity([]);
}

/** A closed stream may still be handing out its last chunk: a replay takes none of it. */
function whileLive<A extends unknown[]>(handler: (...args: A) => void): (...args: A) => void {
  return (...args) => {
    if (variable.play_mode === 0) handler(...args);
  };
}

function startStream(): LiveStream {
  return openLiveStream(
    {
      onRts: whileLive((rts) => {
        setRts(rts);
        variable.cache.last_data_time = realNow();
      }),
      onEew: whileLive((list) => processEew(list as EewData[])),
      onIntensity: whileLive(processIntensity),
      // Reports are reportList.ts's: it keeps the list, and fetches it again on
      // each connection to fill what the stream does not replay.
      onReport: whileLive((message) => events.emit("DataReport", message)),
      onConnect: whileLive(() => events.emit("DataStreamUp")),
    },
    rtsAsleep(),
  );
}

// ─── replay ─────────────────────────────────────────────────────────────────

/** A report's replay: one poll of the archives at the replay clock. */
async function pollReplay(): Promise<void> {
  const asked = epoch;
  const data = await pollArchives(now());
  if (asked !== epoch) return;
  if (!pace.record(!!(data.eew || data.rts))) return;

  const { rts } = data;
  const shown = variable.data.rts;
  const silent = !rts && realNow() - variable.cache.last_data_time > LAST_DATA_TIMEOUT_ERROR;
  if (!shown || silent || (shown.time ?? 0) < (rts?.time ?? 0)) setRts(rts);
  processEew(data.eew);
  if (data.intensity) processIntensity(data.intensity);
  if (data.lpgm) processLpgm(data.lpgm);
  if (rts) variable.cache.last_data_time = realNow();
}

/** Recorded frames in the replay folder are played at once, in place of live data. */
async function startFileReplay(): Promise<void> {
  const asked = epoch;
  const found = await listFrames();
  if (asked !== epoch || !found.length) return;
  log.info(`找到 ${found.length} 個重播檔（replay/），進入檔案重播`);
  frames = found;
  switchPlayMode(3, { start_time: found[0].time, local_time: 0, dev: false });
  events.emit("ReplayStateChange", { active: true });
}

/** A file replay: the next frame, or back to live after the last. */
async function playFrame(): Promise<void> {
  const frame = frames.shift();
  if (!frame) {
    switchPlayMode(0, { start_time: 0, local_time: 0, dev: false });
    events.emit("ReplayStateChange", { active: false });
    return;
  }
  const asked = epoch;
  try {
    const text = await readFrame(frame);
    if (asked !== epoch) return;
    const { rts, eew, intensity } = JSON.parse(text);
    setRts(rts);
    processEew(eew);
    processIntensity(intensity);
  } catch (e) {
    log.warn(`重播檔 replay/${frame.name} 讀不出來，跳過：`, e);
  }
}

// ─── the switch ─────────────────────────────────────────────────────────────

/**
 * The one way between live and replay, whichever replay it is — a report's
 * (HTTP) or a folder of frames (file). Nothing crosses the boundary: no
 * stream or request, no domain object, alert cache or per-module history
 * (every module clears its own on DataModeReset), and no sound or speech.
 */
export function switchPlayMode(mode: number, replay: TremVariable["replay"]): void {
  const at = replay.start_time ? `，從 ${new Date(replay.start_time).toLocaleString("zh-TW", { hour12: false })} 開始` : "";
  log.info(`資料模式：${MODE_NAME[variable.play_mode] ?? variable.play_mode} → ${MODE_NAME[mode] ?? mode}${at}`);
  epoch++;
  stream?.abort();
  stream = null;
  abortPolls();
  variable.play_mode = mode;
  variable.replay = replay;
  resetDomainState(mode);
  // After the reset, so nothing its end events set off is heard either.
  stopSounds();
  stopSpeech();
}
