/**
 * Data ingestion state machine — ported from archive/legacy/src/js/index/data/data.js.
 * SSE (live) / HTTP polling / file-replay, normalizing payloads and emitting all
 * the domain lifecycle events. Replay files use tauri-plugin-fs instead of fs-extra.
 */
import { readDir, readTextFile, BaseDirectory } from "@tauri-apps/plugin-fs";

import { stopAll as stopSounds } from "@/features/alert/audio";
import { HTTP_TIMEOUT, LAST_DATA_TIMEOUT_ERROR, EEW_AUTHOR } from "@/lib/constants";
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import { createLogger, fmtDur } from "@/lib/logger";
import { now, realNow } from "@/lib/ntp";
import { stopSpeech } from "@/features/alert/speech";
import { variable, type TremVariable } from "@/lib/variable";
import { ui } from "@/lib/variable.ui";
import type { EewData } from "@/lib/types";

import { abortAll, init as sseInit, getData, type SseManager } from "./dataHttp";

const log = createLogger("data");

const MODE_NAME: Record<number, string> = { 0: "即時", 2: "報告重播", 3: "檔案重播" };

let fileList: string[] = [];
let fileIndex = 0;

/**
 * The data loop's pace: HTTP_TIMEOUT.LOOP, slowed while the replay archive
 * answers nothing and eased back once it answers, adjusted at most every 2 s.
 * (It once tuned the RTS and EEW request timeouts as well; nothing read them.)
 */
class LoopPace {
  private readonly MAX = 10_000;
  private readonly STEP = 500;
  private lastAdjust = performance.now();
  private failures = 0;
  /** ms between runs of the loop. */
  interval: number = HTTP_TIMEOUT.LOOP;

  /** Record a poll's outcome; false when it brought nothing and is skipped. */
  record(got: boolean): boolean {
    const t = performance.now();
    if (t - this.lastAdjust < 2000) return true;
    this.lastAdjust = t;
    if (!got) {
      this.failures = Math.min(this.failures + 1, 10);
      this.interval = Math.min(this.interval + this.STEP * this.failures, this.MAX);
      return false;
    }
    this.failures = Math.max(0, Math.floor(this.failures / 2));
    if (this.interval > HTTP_TIMEOUT.LOOP) {
      this.interval = Math.max(HTTP_TIMEOUT.LOOP, this.interval - this.STEP * (this.failures + 1));
    }
    return true;
  }
}

const pace = new LoopPace();

/**
 * How long the main window stays hidden before the RTS stream sleeps. Waking
 * is immediate: a window brought back by an earthquake needs its data now.
 */
const SLEEP_AFTER_MS = 3000;

class DataManager {
  private fetchTimer: ReturnType<typeof setTimeout> | null = null;
  private mapInitialized = false;
  private sseActive = false;
  private sseManager: SseManager | null = null;
  /** The main window is hidden, so RTS may sleep (see dataHttp.ts). */
  private background = false;
  /** Whether the stream has actually been put to sleep. */
  private asleep = false;
  private sleepTimer: ReturnType<typeof setTimeout> | null = null;
  private transportEpoch = 0;

  constructor() {
    this.initialize();
  }

  private initialize() {
    // Hidden means asleep: the main window on desktop (window.ts watches it),
    // the tab in a browser.
    events.on("MainWindowHidden", (hidden) => this.setBackground(hidden));
    if (!inTauri && typeof document !== "undefined") {
      document.addEventListener("visibilitychange", () => this.setBackground(document.hidden));
      this.setBackground(document.hidden);
      // Edge puts a tab left in the background to sleep, streams and all,
      // unless it holds a Web Lock:
      // https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/sleeping-tabs-faq/1705434
      // Shared, so every open tab holds it, and never released. (Chrome's
      // Memory Saver is not held off by one; there, pinning the tab is.)
      void navigator.locks
        ?.request("trem-live", { mode: "shared" }, () => new Promise<never>(() => {}))
        .catch(() => {}); // no Web Locks here (an insecure origin): the tab may sleep
    }

    events.on("MapLoad", () => {
      if (this.mapInitialized) return;
      this.mapInitialized = true;
      if (this.fetchTimer) clearTimeout(this.fetchTimer);
      this.armFetch(0);
    });

    // Detect replay files under <appData>/replay.
    void this.detectReplay();
  }

  private async detectReplay() {
    const detectionEpoch = this.transportEpoch;
    const detectionMode = variable.play_mode;
    try {
      const entries = await readDir("replay", { baseDir: BaseDirectory.AppData });
      if (detectionEpoch !== this.transportEpoch || detectionMode !== variable.play_mode) return;
      const frames = entries
        .flatMap((entry) => {
          const name = entry.name;
          if (!name || !/^\d+\.json$/.test(name)) return [];
          const time = Number(name.slice(0, -5));
          return Number.isSafeInteger(time) && time > 0 ? [{ name, time }] : [];
        })
        .sort((a, b) => a.time - b.time);
      if (frames.length) {
        log.info(`找到 ${frames.length} 個重播檔（replay/），進入檔案重播`);
        fileList = frames.map((frame) => frame.name);
        fileIndex = 0;
        this.switchMode(3, { start_time: frames[0].time, local_time: 0, dev: false });
        events.emit("ReplayStateChange", { active: true });
      }
    } catch {
      /* no replay dir — stay in live mode */
    }
  }

  /** Run the loop once per pace.interval, instead of waking every 100 ms to check. */
  private armFetch(delay: number): void {
    if (this.fetchTimer) clearTimeout(this.fetchTimer);
    this.fetchTimer = setTimeout(() => void this.fetchData(), delay);
  }

  async fetchData(): Promise<void> {
    this.armFetch(pace.interval);

    if (variable.play_mode === 0) {
      this.startSSE();
    }
    if (variable.play_mode === 3) this.stopSSE();

    if (this.sseActive) {
      // An EEW and a shake report both end by age, but the stream sends one
      // only when it is issued, never when it expires: age them here, as every
      // poll does. Left unaged, an EEW the server had already stopped listing
      // stayed in `variable.data.eew` (and kept the towns coloured by its
      // predicted intensity) until the window was reloaded.
      this.processEEWData([]);
      this.processIntensityData([]);
      return;
    }

    if (variable.play_mode === 3) {
      if (fileIndex >= fileList.length) {
        this.switchMode(0, { start_time: 0, local_time: 0, dev: false });
        events.emit("ReplayStateChange", { active: false });
        return;
      }
      const fileName = fileList[fileIndex++];
      const fileEpoch = this.transportEpoch;
      const fileMode = variable.play_mode;
      try {
        const text = await readTextFile(`replay/${fileName}`, {
          baseDir: BaseDirectory.AppData,
        });
        if (fileEpoch !== this.transportEpoch || fileMode !== variable.play_mode) return;
        const json = JSON.parse(text);
        variable.data.rts = json.rts;
        events.emit("DataRts", { info: { type: variable.play_mode }, data: json.rts });
        this.processEEWData(json.eew);
        this.processIntensityData(json.intensity);
      } catch (e) {
        log.warn(`重播檔 replay/${fileName} 讀不出來，跳過：`, e);
      }
      return;
    }

    // Live data is the stream's (above), a file replay reads its frames
    // (above): what is left is an HTTP replay, polled at its replay clock.
    const requestEpoch = this.transportEpoch;
    const data = await getData(now());

    // A replay/live transition may occur while HTTP responses or response
    // bodies are pending. Never process a result from the previous mode/epoch.
    if (requestEpoch !== this.transportEpoch || variable.play_mode !== 2) return;

    if (!pace.record(!!(data.eew || data.rts))) return;

    const rts = data.rts as { time?: number } | null;
    if (
      !variable.data.rts ||
      (!data.rts && realNow() - variable.cache.last_data_time > LAST_DATA_TIMEOUT_ERROR) ||
      (variable.data.rts.time ?? 0) < (rts?.time ?? 0)
    ) {
      variable.data.rts = data.rts as never;
      events.emit("DataRts", { info: { type: variable.play_mode }, data: data.rts as never });
    }
    this.processEEWData((data.eew as EewData[]) || []);

    if (data.intensity) this.processIntensityData(data.intensity as never[]);
    if (data.lpgm) this.processLpgmData(data.lpgm as never[]);
    if (data.rts) variable.cache.last_data_time = realNow();
  }

  private startSSE() {
    if (variable.play_mode !== 0) return;
    this.sseActive = true;
    if (this.sseManager) return;

    this.sseManager = sseInit({
      background: this.asleep,
      reconnectDelay: 3000,
      onRts: (rts) => {
        if (variable.play_mode !== 0) return;
        variable.data.rts = rts as never;
        events.emit("DataRts", { info: { type: variable.play_mode }, data: rts as never });
        variable.cache.last_data_time = realNow();
      },
      onEew: (eew) => {
        if (variable.play_mode !== 0) return;
        this.processEEWData(eew as EewData[]);
      },
      onIntensity: (reports) => {
        if (variable.play_mode !== 0) return;
        this.processIntensityData(reports as never[]);
      },
      // Reports are report.ts's: it keeps the list, and fetches it again on
      // each connection to fill what the stream does not replay.
      onReport: (message) => {
        if (variable.play_mode !== 0) return;
        events.emit("DataReport", message);
      },
      onConnect: () => {
        if (variable.play_mode !== 0) return;
        events.emit("DataStreamUp");
      },
    });
  }

  /** Sleep the RTS stream once hidden for SLEEP_AFTER_MS; wake it at once. */
  setBackground(hidden: boolean): void {
    this.background = hidden;
    const debouncing = this.sleepTimer !== null;
    if (this.sleepTimer) clearTimeout(this.sleepTimer);
    this.sleepTimer = null;
    if (!hidden) {
      if (debouncing) log.info(`視窗在 ${fmtDur(SLEEP_AFTER_MS)} 內又被叫回，不切休眠`);
      this.applySleep(false);
      return;
    }
    if (!this.asleep) log.info(`視窗收起：${fmtDur(SLEEP_AFTER_MS)} 後切成休眠模式`);
    this.sleepTimer = setTimeout(() => {
      this.sleepTimer = null;
      if (this.background) this.applySleep(true);
    }, SLEEP_AFTER_MS);
  }

  private applySleep(asleep: boolean): void {
    if (asleep === this.asleep) return;
    this.asleep = asleep;
    log.info(
      asleep
        ? "休眠模式生效：rts 只收有測站觸發的資料，eew／intensity／報告照常即時"
        : "視窗叫回：立即切回 live 模式",
    );
    // Frames stopped coming on purpose; the first live one is a moment away.
    if (!asleep) variable.cache.last_data_time = realNow();
    this.sseManager?.setBackground(asleep);
  }

  /** RTS frames come only with an alert while this is true. */
  isAsleep(): boolean {
    return this.asleep;
  }

  private stopSSE() {
    this.sseActive = false;
    if (this.sseManager) {
      this.sseManager.abort();
      this.sseManager = null;
    }
  }

  /** Prevent live/replay domain objects and alert caches crossing a mode boundary. */
  private clearDomainState(mode: number): void {
    const eew = [...variable.data.eew];
    const intensity = [...variable.data.intensity] as { IntensityEnd?: number }[];

    variable.data.rts = null;
    variable.data.eew = [];
    variable.data.intensity = [];
    variable.data.lpgm = [];

    variable.cache.rts_alert = false;
    variable.cache.unstable = 0;
    variable.cache.show_eew_box = false;
    variable.cache.rts_trigger = { max: 0, loc: [] };
    variable.cache.eew_last = {};
    variable.cache.intensity_last = {};
    variable.cache.eewIntensityArea = {};
    variable.cache.show_intensity = false;
    variable.cache.show_lpgm = false;
    variable.cache.intensity = { time: 0, max: 0 };
    variable.cache.last_data_time = 0;
    variable.cache.last_rts_alert = 0;
    variable.cache.bounds.rts = [];
    variable.cache.bounds.intensity = [];
    variable.cache.bounds.lpgm = [];
    variable.cache.audio = {
      shindo: -1,
      pga: -1,
      status: { shindo: 0, pga: 0 },
      count: { pga_1: 0, pga_2: 0, shindo_1: 0, shindo_2: 0 },
    };

    ui.currentEew = null;
    ui.currentTrigger = null;
    events.emit("EewDisplayUpdate");

    eew.forEach((data) =>
      events.emit("EewEnd", { info: { type: mode }, data: { ...data, EewEnd: true } }),
    );
    intensity.forEach((data) =>
      events.emit("IntensityEnd", {
        info: { type: mode },
        data: { ...data, IntensityEnd: 1 },
      }),
    );
    events.emit("DataModeReset");
    events.emit("DataRts", { info: { type: mode }, data: null });
  }

  /**
   * The one way between live and replay, whichever replay it is — a report's
   * (HTTP) or a folder of frames (file). Nothing crosses the boundary: no
   * stream or request, no domain object, alert cache or per-module history
   * (every module clears its own on DataModeReset), and no sound or speech.
   */
  switchMode(mode: number, replay: TremVariable["replay"]): void {
    const at = replay.start_time ? `，從 ${new Date(replay.start_time).toLocaleString("zh-TW", { hour12: false })} 開始` : "";
    log.info(`資料模式：${MODE_NAME[variable.play_mode] ?? variable.play_mode} → ${MODE_NAME[mode] ?? mode}${at}`);
    this.resetTransport();
    variable.play_mode = mode;
    variable.replay = replay;
    this.clearDomainState(mode);
    // After the reset, so nothing its end events set off is heard either.
    stopSounds();
    stopSpeech();
  }

  /** Fully reset the live transport before entering or leaving replay. */
  private resetTransport(): void {
    this.transportEpoch++;
    abortAll();
    this.stopSSE();
  }

  processEEWData(newData: EewData[] = []): void {
    const currentTime = now();
    const EXPIRY_TIME = 240 * 1000;
    const STATUS_3_TIMEOUT = 60 * 1000;
    const eewList = variable.data.eew;

    type EewItem = EewData & { EewEnd?: boolean; status3Time?: number };
    const list = eewList as EewItem[];

    list
      .filter(
        (item) =>
          item.eq?.time &&
          (currentTime - item.eq.time > EXPIRY_TIME ||
            item.EewEnd ||
            (item.status === 3 && currentTime - (item.status3Time ?? 0) > STATUS_3_TIMEOUT)),
      )
      .forEach((data) => {
        events.emit("EewEnd", { info: { type: variable.play_mode }, data: { ...data, EewEnd: true } });
      });

    variable.data.eew = list.filter(
      (item) =>
        item.eq?.time &&
        currentTime - item.eq.time <= EXPIRY_TIME &&
        !item.EewEnd &&
        !(item.status === 3 && currentTime - (item.status3Time ?? 0) > STATUS_3_TIMEOUT),
    );

    Array.from(newData || []).forEach((data: EewItem) => {
      if (!data.eq?.time || currentTime - data.eq.time > EXPIRY_TIME || data.EewEnd) {
        // The server still sends it as current (issued within 240 s of the
        // shake) yet the clock here says it is old: the clock is wrong, and
        // every EEW is being dropped. Said loudly, since nothing else shows it.
        const current = data.time && data.eq?.time && data.time - data.eq.time <= EXPIRY_TIME;
        if (variable.play_mode === 0 && current && !data.EewEnd) {
          log.warn(
            `略過預警 ${data.id} 第 ${data.serial} 報：本機時間比它的發布時間晚 ${Math.round((currentTime - (data.time ?? 0)) / 1000)} 秒，時鐘可能不準`,
          );
        } else {
          log.debug(`略過預警 ${data.id} 第 ${data.serial} 報：${data.EewEnd ? "已結束" : "發震超過 240 秒或沒有發震時間"}`);
        }
        return;
      }

      const cur = variable.data.eew as EewItem[];
      const existingIndex = cur.findIndex((item) => item.id == data.id);
      const eventData = { info: { type: variable.play_mode }, data };
      const eewLast = variable.cache.eew_last as Record<string, { last_time: number; serial: number }>;

      if (existingIndex == -1) {
        if (!eewLast[data.id]) {
          if ((EEW_AUTHOR as readonly string[]).includes(data.author)) {
            // The serial it arrived with: first seen at the 3rd, the same 3rd
            // sent again (a reconnect, another EEW's change) is no update.
            eewLast[data.id] = { last_time: currentTime, serial: data.serial };
            cur.push(data);
            events.emit("EewRelease", eventData);
          } else {
            log.debug(`略過 ${data.author} 的預警 ${data.id} 第 ${data.serial} 報：只顯示 ${EEW_AUTHOR.join("、")}`);
          }
          return;
        }
      }

      if (eewLast[data.id] && eewLast[data.id].serial < data.serial) {
        eewLast[data.id].serial = data.serial;
        if (data.status === 3) data.status3Time = currentTime;
        // Ended here already (cancelled over 60 s ago) and yet a newer serial
        // came: it is current again. Reading the missing entry's status threw,
        // which dropped the stream and every EEW behind it in the frame, again
        // at each reconnect.
        const before = existingIndex === -1 ? undefined : cur[existingIndex];
        if (!before) log.info(`預警 ${data.id} 本機已結束，又收到第 ${data.serial} 報，重新顯示`);
        events.emit("EewUpdate", eventData);
        if (data.status == 3 && before?.status != data.status) {
          events.emit("EewCancel", eventData);
        }
        if (before?.status != 1 && data.status == 1) {
          events.emit("EewAlert", eventData);
        }
        if (before) cur[existingIndex] = data;
        else cur.push(data);
      }
    });

    this.cleanupCache("eew_last");
  }

  private isAreaDifferent(
    area1?: Record<string, number[]>,
    area2?: Record<string, number[]>,
  ): boolean {
    if (!area1 || !area2) return true;
    const keys1 = Object.keys(area1);
    const keys2 = Object.keys(area2);
    if (keys1.length !== keys2.length) return true;
    return keys1.some((key) => {
      const a1 = area1[key] || [];
      const a2 = area2[key] || [];
      if (a1.length !== a2.length) return true;
      return !a1.every((v) => a2.includes(v));
    });
  }

  processIntensityData(newData: unknown[] = []): void {
    const currentTime = now();
    const EXPIRY_TIME = 600 * 1000;
    type IntItem = { id: number; serial: number; area?: Record<string, number[]>; IntensityEnd?: boolean };
    const list = variable.data.intensity as IntItem[];

    list
      .filter((item) => item.id && (currentTime - item.id > EXPIRY_TIME || item.IntensityEnd))
      .forEach((data) => {
        events.emit("IntensityEnd", { info: { type: variable.play_mode }, data: { ...data, IntensityEnd: true } });
      });

    variable.data.intensity = list.filter(
      (item) => item.id && currentTime - item.id <= EXPIRY_TIME && !item.IntensityEnd,
    );

    Array.from((newData as IntItem[]) || []).forEach((data) => {
      if (!data.id || currentTime - data.id > EXPIRY_TIME || data.IntensityEnd) return;
      const cur = variable.data.intensity as IntItem[];
      const existingIndex = cur.findIndex((item) => item.id == data.id);
      const eventData = { info: { type: variable.play_mode }, data };
      const last = variable.cache.intensity_last as Record<string, { last_time: number; serial: number }>;

      if (existingIndex == -1) {
        if (!last[data.id]) {
          last[data.id] = { last_time: currentTime, serial: 1 };
          cur.push(data);
          events.emit("IntensityRelease", eventData as never);
          return;
        }
      }

      if (last[data.id] && last[data.id].serial < data.serial) {
        last[data.id].serial = data.serial;
        // Ended here already (older than 600 s, or marked ended) and yet a
        // newer serial came. Reading the missing entry threw, which dropped
        // this report and every intensity behind it in the frame.
        const before = existingIndex === -1 ? undefined : cur[existingIndex];
        if (!before) log.info(`震度報告 ${data.id} 本機已結束，又收到第 ${data.serial} 報，重新顯示`);
        if (this.isAreaDifferent(data.area, before?.area)) {
          events.emit("IntensityUpdate", eventData as never);
          if (before) cur[existingIndex] = data;
          else cur.push(data);
        }
      }
    });

    this.cleanupCache("intensity_last");
  }

  processLpgmData(newData: unknown[] = []): void {
    const currentTime = now();
    const EXPIRY_TIME = 600 * 1000;
    type LpgmItem = { id: number; time: number; LpgmEnd?: boolean };
    const list = variable.data.lpgm as LpgmItem[];

    variable.data.lpgm = list.filter(
      (item) => item.time && currentTime - item.time <= EXPIRY_TIME && !item.LpgmEnd,
    );

    Array.from((newData as LpgmItem[]) || []).forEach((data) => {
      if (!data.id || data.LpgmEnd) return;
      const cur = variable.data.lpgm as LpgmItem[];
      const existingIndex = cur.findIndex((item) => item.id == data.id);
      const eventData = { info: { type: variable.play_mode }, data };
      if (existingIndex == -1) {
        data.id = Number(data.id);
        data.time = now();
        cur.push(data);
        events.emit("LpgmRelease", eventData as never);
      }
    });
  }

  private cleanupCache(cacheKey: "eew_last" | "intensity_last"): void {
    const currentTime = now();
    const cache = variable.cache[cacheKey] as Record<string, { last_time: number }>;
    Object.keys(cache).forEach((id) => {
      if (currentTime - cache[id].last_time > 600000) delete cache[id];
    });
  }
}

let manager: DataManager | null = null;

/** Create the DataManager (idempotent). Wires MapLoad → the data loop. */
export function initData(): DataManager {
  if (!manager) manager = new DataManager();
  return manager;
}

/** Switch between live and replay (see DataManager.switchMode). */
export function switchPlayMode(mode: number, replay: TremVariable["replay"]): void {
  initData().switchMode(mode, replay);
}

/** Whether the RTS stream is asleep: no frames until a station triggers. */
export function rtsAsleep(): boolean {
  return manager?.isAsleep() ?? false;
}
