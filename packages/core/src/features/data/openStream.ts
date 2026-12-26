/** One SSE stream kept open: reconnects, and hands over to a new connection without a gap. */
import { http } from "@/lib/http";
import { createLogger, fmtDur } from "@/lib/logger";
import { mark } from "@/lib/perf";

import { ConnLog } from "./connLog";
import { dispatchFrame, frameReader, type FrameHandlers } from "./sseFrames";
import { newHealth, STALE_MS } from "./streamStatus";

const log = createLogger("sse");

/**
 * A connection is up once the server's `info` greeting arrives: the
 * subscription exists. Until then a handover keeps the connection it would
 * replace, and one that brings no greeting in this long is dropped — a hung
 * connect must not wait forever, nor hold two connections open.
 */
const READY_MS = 10_000;
/**
 * Reconnect delays double from `reconnectDelay` up to this. Kept short: the
 * stream is the early-warning path, and a node that comes back must not sit
 * unused for a minute.
 */
const BACKOFF_MAX_MS = 15_000;

export interface Stream {
  name: string;
  /** Read at every connection, so a reconnect or handover takes the current mode. */
  url: () => string;
  /** One connection's handlers, made when its response arrives. */
  handlers: (conn: ConnLog) => FrameHandlers;
  /** A connection became the one in use: its greeting arrived. */
  onUp: () => void;
}

/**
 * Keep one stream open until `signal` aborts, reconnecting with backoff.
 * `handover()` opens a second connection and closes the first once the new one
 * is up (READY_MS); should the new one fail first, the old one carries on and
 * the handover is tried again.
 */
export function openStream(s: Stream, signal: AbortSignal, reconnectDelay: number): { handover: () => void } {
  const health = newHealth();
  signal.addEventListener("abort", () => (health.up = false), { once: true });

  /** Connections failed in a row. */
  let failures = 0;
  /** The connection in use, and one taking over from it. */
  let active: AbortController | null = null;
  let pending: AbortController | null = null;
  /** The connection in use, for the handover's log line. */
  let activeLabel = "";
  let retryTimer: ReturnType<typeof setTimeout> | null = null;

  function cancelRetry(): void {
    if (retryTimer) clearTimeout(retryTimer);
    retryTimer = null;
  }

  function retry(handover: boolean): void {
    cancelRetry();
    const delay = Math.min(reconnectDelay * 2 ** failures, BACKOFF_MAX_MS);
    log.info(`${s.name} ${fmtDur(delay)} 後${handover ? "再試交接" : "重連"}（連續失敗 ${failures + 1} 次）`);
    retryTimer = setTimeout(() => connect(handover), delay);
    failures++;
  }

  function connect(handover: boolean): void {
    if (signal.aborted) return;
    cancelRetry();
    const attempt = new AbortController();
    pending?.abort();
    if (handover && active && !active.signal.aborted) {
      pending = attempt;
    } else {
      pending = null;
      active?.abort();
      active = attempt;
    }
    void run(attempt);
  }

  /** One connection, from dialling to its end. */
  async function run(attempt: AbortController): Promise<void> {
    const stop = () => attempt.abort();
    signal.addEventListener("abort", stop, { once: true });
    const url = s.url();
    const conn = new ConnLog(s.name, url);
    const giveUp = (why: string) => {
      conn.outcome = why;
      attempt.abort();
    };
    const notReady = setTimeout(() => giveUp(`${fmtDur(READY_MS)} 內沒有問候，放棄這條連線`), READY_MS);
    let stale: ReturnType<typeof setTimeout> | undefined;
    const alive = () => {
      clearTimeout(stale);
      stale = setTimeout(() => giveUp(`${fmtDur(STALE_MS)} 沒有任何資料（心跳 60s 一次），視為斷線`), STALE_MS);
    };

    try {
      const res = await http.stream(url, {
        signal: attempt.signal,
        headers: { Accept: "text/event-stream", "Cache-Control": "no-cache" },
      });
      conn.http(res);
      if (!res.ok || !res.body) throw new Error(`HTTP ${res.status}`);
      mark(`sse-${s.name}-connected`);
      alive();
      const reader = res.body.getReader();
      const split = frameReader();
      const on = s.handlers(conn);
      let up = false;
      for (;;) {
        const { value, done } = await reader.read();
        if (done) throw new Error("stream ended");
        alive();
        if (attempt === active) health.last = performance.now();
        for (const frame of split(value)) {
          const kind = frame.event ?? "message";
          if (frame.data || frame.event) {
            if (!up) {
              up = true;
              clearTimeout(notReady);
              ready(attempt, conn);
            }
            conn.frame(kind, frame.data.length);
          }
          let closing = false;
          try {
            closing = dispatchFrame(frame, on) === "close";
          } catch (e) {
            // A frame this app failed to process is the app's fault, not
            // the connection's: dropping it would lose every frame after.
            conn.frameFailed(kind, e);
          }
          if (closing) {
            // The server is closing it: reconnect now, not when the
            // connection finally drops.
            giveUp("伺服器主動關閉");
            throw new Error("closed by the server");
          }
        }
      }
    } catch (e) {
      // Entering replay aborts the stream on purpose, and a handover
      // closes the connection it replaced. Neither is a failure: no warning,
      // no reconnect. (Node health is the HTTP layer's; it ignores aborts too.)
      if (!attempt.signal.aborted) conn.outcome = e instanceof Error ? e.message : String(e);
      if (!signal.aborted) replace(attempt, conn);
    } finally {
      clearTimeout(stale);
      clearTimeout(notReady);
      signal.removeEventListener("abort", stop);
      // The connection in use ended (not one a handover replaced).
      if (attempt === active) health.up = false;
      conn.end();
    }
  }

  /** `attempt` had its greeting: it is the connection in use from now on. */
  function ready(attempt: AbortController, conn: ConnLog): void {
    conn.up();
    failures = 0;
    if (pending === attempt) {
      log.info(`交接完成：${conn.label} 就緒（等了 ${conn.since()}），關閉舊連線 ${activeLabel}`);
      // Also drops a reconnect the replaced connection had asked for.
      cancelRetry();
      active?.abort();
      active = attempt;
      pending = null;
    }
    activeLabel = conn.label;
    health.up = true;
    health.last = performance.now();
    s.onUp();
  }

  /** `attempt` ended by itself: open another in its place, unless it had been replaced. */
  function replace(attempt: AbortController, conn: ConnLog): void {
    if (attempt === pending) {
      log.warn(`交接失敗：新連線 ${conn.label} 在就緒前就結束，保留目前的連線 ${activeLabel}`);
      pending = null;
      retry(true);
    } else if (attempt === active) {
      retry(false);
    }
  }

  connect(false);
  return { handover: () => connect(true) };
}
