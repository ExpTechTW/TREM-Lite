/**
 * The live stream: ExpTech's SSE server at api/v1/sse carries every topic the
 * app takes on one connection, each frame named by its topic and sent as
 * base64(gzip(…)) — the format and the dispatch are sseFrames.ts, keeping the
 * connection is openStream.ts:
 *
 *   trem.intensity.v1  TREM XML (intensityV1.ts)
 *   eq.eew.v1          the agencies' EEWs in force, a JSON array that replaces
 *                      the last one; the app shows CWA's (EEW_AUTHOR). It used
 *                      to be a second connection, api/v2/eq/eew?sse=1.
 *   eq.report.v1       earthquake reports as they are issued (reportList.ts
 *                      merges them into the list). Not replayed on connect: the
 *                      list is fetched again each time a connection comes up.
 *   trem.rts.v1        station frames, JSON (rtsV1.ts)
 *
 * All public, so no token. The server also carries trem.eew.v1, TREM's own
 * EEW, which is not this app's business and is never asked for.
 *
 * `mode=live` asks for every RTS frame, about 2 Hz; without it the server
 * sends only frames with a triggered station (it affects no other topic).
 * While the main window is hidden the stream sleeps (sleep.ts), as
 * trem-monitor does: the map is not seen, and an alert frame still arrives —
 * which is also what brings the window back. Switching is make-before-break:
 * the new connection opens, and the old one is closed once it is up.
 */
import { INTENSITY_LIST } from "@/lib/constants";
import { HOST } from "@/lib/endpoints";
import { createLogger, fmtDur } from "@/lib/logger";
import { realNow } from "@/lib/ntp";
import type { EewData, IntensityReport, RtsData } from "@/lib/types";

import type { ConnLog } from "./connLog";
import { readIntensityXml } from "./intensityV1";
import { openStream } from "./openStream";
import { lookups } from "./rtsLookups";
import { readRtsV1 } from "./rtsV1";
import { LIVE_TOPICS, TOPIC, type FrameHandlers, type ReportMessage } from "./sseFrames";
import { lostTopics } from "./streamStatus";

const log = createLogger("sse");

const TOPICS = LIVE_TOPICS.join(",");

export interface LiveHandlers {
  onRts: (rts: RtsData) => void;
  /** Every EEW in force: replaces the previous list. */
  onEew: (list: EewData[]) => void;
  onIntensity: (reports: IntensityReport[]) => void;
  /** An eq.report.v1 message. */
  onReport: (message: ReportMessage) => void;
  /**
   * A connection came up — the first, a reconnect, or a handover. Reports are
   * not replayed on connect: whatever was issued before it is the HTTP list's.
   */
  onConnect: () => void;
}

export interface LiveStream {
  /** Close it, for good. */
  abort: () => void;
  /** Sleep (true) or wake the stream, handing over to a new connection. */
  setBackground: (background: boolean) => void;
}

/** Open the live stream, asleep or awake (see the top of this file). */
export function openLiveStream(on: LiveHandlers, background: boolean, reconnectDelay = 3000): LiveStream {
  const controller = new AbortController();
  const { signal } = controller;
  log.info(
    `啟動即時連線：節點 ${HOST.lbApi}，topic ${TOPICS}（${background ? "休眠：rts 只收有測站觸發的資料" : "live"}）`,
  );

  const live = openStream(
    {
      name: "live",
      url: () => `https://${HOST.lbApi}/api/v1/sse?topics=${TOPICS}${background ? "" : "&mode=live"}`,
      onUp: () => {
        // A new connection asks for every topic again.
        lostTopics.clear();
        on.onConnect();
      },
      handlers: (conn) => frameHandlers(conn, on),
    },
    signal,
    reconnectDelay,
  );

  // A network that comes back (another Wi-Fi, the machine waking) can leave
  // a connection that looks open and is dead, which STALE_MS takes a minute
  // and a half to notice, or one still waiting out its backoff. Take a fresh
  // connection at once, keeping the old until it is up.
  if (typeof window !== "undefined") {
    const renew = () => {
      log.info("網路恢復：建立新連線，舊的留到交接完成");
      live.handover();
    };
    window.addEventListener("online", renew);
    signal.addEventListener("abort", () => window.removeEventListener("online", renew), { once: true });
  }

  return {
    abort: () => controller.abort(),
    setBackground: (value) => {
      if (value === background || signal.aborted) return;
      background = value;
      log.info(`切成${background ? "休眠" : " live "}模式，建立新連線，舊的留到交接完成`);
      live.handover();
    },
  };
}

/** What each frame of one connection does: a log line, the lights, and the data to its handler. */
function frameHandlers(conn: ConnLog, on: LiveHandlers): FrameHandlers {
  return {
    ping: (text) => conn.ping(text),
    info: (greeting, raw) => {
      conn.greeting(greeting, raw);
      if (!greeting?.topics) return;
      for (const topic of LIVE_TOPICS) {
        if (!greeting.topics.includes(topic)) lostTopics.set(topic, greeting.denied?.[topic] ?? "");
      }
    },
    rts: (payload) => {
      const rts = readRtsV1(payload, lookups);
      if (rts) on.onRts(rts);
    },
    intensity: (xml) => {
      const report = readIntensityXml(xml);
      if (!report) {
        log.warn(`${conn.label} ${TOPIC.intensity} 解不開，略過`);
        return;
      }
      log.info(
        `${conn.label} 收到 ${TOPIC.intensity}：EventID=${report.id} 第 ${report.serial} 報 ${report.status} 最大震度 ${shindo(report.max)}`,
      );
      on.onIntensity([report]);
    },
    eew: (list) => {
      log.info(`${conn.label} 收到 EEW：${eewSummary(list)}`);
      on.onEew(list as EewData[]);
    },
    report: (message) => {
      const d = message.data as { id?: unknown; loc?: unknown; mag?: unknown };
      log.info(`${conn.label} 收到 ${TOPIC.report}：reason ${message.reason} ${String(d.id)}｜${String(d.loc)} M${String(d.mag)}`);
      on.onReport(message);
    },
    unsubscribed: (topic, reason) => {
      if (topic) lostTopics.set(topic, reason);
      log.warn(`${conn.label} ${topic ?? "topic"} 被伺服器停掉：${reason}。其他 topic 照收，等下次重連再要`);
    },
    close: (reason) => log.warn(`${conn.label} 伺服器主動關閉：${reason}，立即重連`),
    unknown: (event) => log.info(`${conn.label} 略過 app 不認得的 event ${event}`),
    bad: (event, e) => conn.frameFailed(event, e),
  };
}

const shindo = (i: number) => INTENSITY_LIST[i] ?? String(i);

/** 一個 EEW 訊框的內容，一則一段：編號、第幾報、單位、預警或警報、規模與震央。 */
function eewSummary(parsed: unknown): string {
  const list = parsed as {
    id?: string;
    serial?: number;
    author?: string;
    status?: number;
    eq?: { mag?: number; loc?: string; max?: number };
    time?: number;
  }[];
  if (!list.length) return "空的（目前沒有生效中的預警）";
  return list
    .map((e) => {
      const kind = e.status === 1 ? "警報" : e.status === 3 ? "取消" : "預警";
      const lag = e.time && e.time > 1e12 ? `，發布後 ${fmtDur(realNow() - e.time)} 收到` : "";
      return `${e.author ?? "?"} ${e.id ?? "?"} 第 ${e.serial ?? "?"} 報 ${kind} M${e.eq?.mag ?? "?"} ${e.eq?.loc ?? "?"} 最大 ${shindo(e.eq?.max ?? -1)}${lag}`;
    })
    .join("；");
}
