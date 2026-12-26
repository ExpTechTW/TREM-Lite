import { createLogger, fmtBytes, fmtDur } from "@/lib/logger";
import { adoptServerTime, realNow } from "@/lib/ntp";

import { LIVE_TOPICS, type Greeting } from "./sseFrames";

const log = createLogger("sse");

/** 每條連線每隔多久在日誌寫一次統計。 */
const SUMMARY_EVERY_MS = 300_000;
/** 心跳間隔超過這個才記警告（伺服器固定 60 秒送一次）。 */
const PING_GAP_WARN_MS = 75_000;
/** 心跳時間戳跟本機（已對時）差超過這麼多秒才記警告。 */
const PING_SKEW_WARN_S = 5;

let connSeq = 0;

const FAILURE_REPEAT_MS = 60_000;
const frameFailures = new Map<string, { at: number; again: number }>();

/**
 * 一條連線從撥出到結束的紀錄，照 trem-monitor（live.rs 的 ConnLog）：撥出、HTTP、
 * 問候、心跳、每 5 分鐘的統計，結束時一行總結——被交接或停止收掉的也有，所以
 * 日誌裡每條連線都有頭有尾。
 */
export class ConnLog {
  readonly label: string;
  private readonly started = performance.now();
  private ready: number | null = null;
  private readonly frames = new Map<string, { n: number; bytes: number }>();
  private pings = 0;
  private lastPing: number | null = null;
  private lastSummary = performance.now();
  /** 失敗的原因；沒有＝被我們收掉（交接、切模式、進重播）。 */
  outcome: string | null = null;

  constructor(stream: string, url: string) {
    this.label = `${stream}#${++connSeq}`;
    log.info(`${this.label} 撥出 ${url}`);
  }

  /** 撥出到現在。 */
  since(): string {
    return fmtDur(performance.now() - this.started);
  }

  http(res: Response): void {
    // A browser only shows these where CORS exposes them: named when present.
    const seen = ["x-served-by", "cf-ray"]
      .map((name) => [name, res.headers.get(name)] as const)
      .filter(([, value]) => value)
      .map(([name, value]) => `，${name}=${value}`)
      .join("");
    log.info(`${this.label} HTTP ${res.status}（撥出後 ${this.since()}${seen}）`);
  }

  /** `event: info` 的內容：節點名稱、拿到的 topic、被拒的 topic 與原因。 */
  greeting(g: Greeting | null, data: string): void {
    log.info(`${this.label} 問候（撥出後 ${this.since()}）：${data}`);
    if (!g) return; // 問候不是 JSON：原文已經記下
    const topics = g.topics ? `：收 ${g.topics.length}/${LIVE_TOPICS.length} 個 topic` : "";
    log.info(`${this.label} 連上 ${g.location ?? "?"}${topics}`);
    for (const [topic, reason] of Object.entries(g.denied ?? {})) {
      log.warn(`${this.label} ${topic} 沒拿到：${reason}。其他 topic 照收，這個等下次重連再要`);
    }
  }

  up(): void {
    this.ready = performance.now();
  }

  frame(kind: string, bytes: number): void {
    const f = this.frames.get(kind) ?? { n: 0, bytes: 0 };
    f.n++;
    f.bytes += bytes;
    this.frames.set(kind, f);
    this.maybeSummary();
  }

  /** A frame that failed to process, logged once a minute per error. */
  frameFailed(kind: string, e: unknown): void {
    const key = `${kind}|${e instanceof Error ? e.message : String(e)}`;
    const now = performance.now();
    const seen = frameFailures.get(key);
    if (seen && now - seen.at < FAILURE_REPEAT_MS) {
      seen.again++;
      return;
    }
    const again = seen?.again ? `（前 60s 又發生 ${seen.again} 次）` : "";
    frameFailures.set(key, { at: now, again: 0 });
    log.error(`${this.label} 處理 ${kind} 時出錯，連線保留${again}：`, e);
  }

  /** `: ping <unix 秒>`：記間隔，順便比對伺服器時間。 */
  ping(text: string): void {
    const now = performance.now();
    if (this.lastPing !== null && now - this.lastPing > PING_GAP_WARN_MS) {
      log.warn(`${this.label} 心跳間隔 ${fmtDur(now - this.lastPing)}（正常 60s）`);
    }
    const ts = Number(text.replace(/^ping\s*/, ""));
    if (Number.isFinite(ts) && ts > 0) {
      const skew = Math.round(realNow() / 1000 - ts);
      if (Math.abs(skew) > PING_SKEW_WARN_S) {
        log.warn(`${this.label} 心跳時間戳跟本機差 ${skew}s（伺服器 ${ts}）：傳輸延遲或時鐘不準`);
        // Only when calibration has not been working (see ntp.ts).
        adoptServerTime(ts * 1000, ` ${this.label} 心跳`);
      }
    }
    this.pings++;
    this.lastPing = now;
    this.maybeSummary();
  }

  private stats(): string {
    const perTopic = [...this.frames].map(([k, f]) => `${k} ${f.n} 筆／${fmtBytes(f.bytes)}`).join("、") || "沒有資料";
    const last = this.lastPing === null ? "" : `，最後一次 ${fmtDur(performance.now() - this.lastPing)} 前`;
    return `${perTopic}；心跳 ${this.pings} 次${last}`;
  }

  private maybeSummary(): void {
    if (performance.now() - this.lastSummary < SUMMARY_EVERY_MS) return;
    this.lastSummary = performance.now();
    log.info(`${this.label} 統計（已連 ${this.since()}）：${this.stats()}`);
  }

  end(): void {
    const why = this.outcome ?? "被收掉（交接、切換模式、進入重播或停止）";
    const write = this.outcome ? log.warn : log.info;
    if (this.ready !== null) {
      write(
        `${this.label} 結束：${why}。歷時 ${this.since()}（連上 ${fmtDur(performance.now() - this.ready)}），${this.stats()}`,
      );
    } else {
      write(`${this.label} 結束（沒連上）：${why}。歷時 ${this.since()}`);
    }
  }
}
