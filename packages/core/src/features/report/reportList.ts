/**
 * The report list, and announcing what is new on it.
 *
 * How it is kept current: the whole list once at start, then the live
 * stream's eq.report.v1 messages (relayed by data.ts as DataReport). The
 * stream does not replay what was issued before a connection, so the list is
 * fetched again each time one comes up (DataStreamUp) — the first one too,
 * since the start's fetch can be well before it. No timer polls it.
 *
 * Which reports are new, revised or already seen is reportBook.ts's: by id
 * and earthquake, not md5, and only one under 48 h old is announced.
 */
import { REPORT_LIMIT, SHOW_REPORT } from "@/lib/constants";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { now } from "@/lib/ntp";
import { mark } from "@/lib/perf";
import type { ReportListItem } from "@/lib/types";
import { variable } from "@/lib/variable";

import { ReportBook, type ReportChange } from "./reportBook";
import { fetchListText, fetchReport } from "./reportFetch";
import { adoptStored, showReport } from "./shownReport";

const log = createLogger("report");

const SEEN_LIMIT = 200;
const FRESH_MS = 48 * 60 * 60 * 1000;
const REPORT_CACHE_KEY = "cache.report"; // 上次的報告列表，供冷啟動秒開
/** The HTTP list's own default `minIntensity`: unfelt reports are not on it. */
const MIN_INT = 1;

const book = new ReportBook({ limit: REPORT_LIMIT, seenLimit: SEEN_LIMIT, freshMs: FRESH_MS, minInt: MIN_INT });

/** The list `refresh` last acted on, verbatim. */
let lastListText = "";
/** The report a replay was started from. */
let replayedId: string | null = null;
/** Bumped as a replay starts or ends: a detail still being fetched is then dropped. */
let replayEpoch = 0;
/**
 * Set by a replay. The stream is closed while one runs, so reports issued
 * meanwhile come with the next list fetched after it: they are remembered
 * without being announced, as they were when the list was polled through a
 * replay.
 */
let quietNextList = false;

/** The panel's rows. */
export function getReports(): ReportListItem[] {
  return variable.data.report as ReportListItem[];
}

/** The newest report, whatever the panel shows. */
export function latestReport(): ReportListItem | undefined {
  return book.list[0];
}

/** The report being replayed, or null. */
export function getActiveReplayReportId(): string | null {
  return variable.replay.start_time ? replayedId : null;
}

/**
 * Replay hides reports that had not happened yet, but the report used to start
 * the replay is five seconds newer than replay.start_time. Keep that one row in
 * the list so its yellow replay frame does not disappear on the next poll.
 */
function visible(list: ReportListItem[]): ReportListItem[] {
  const { start_time } = variable.replay;
  return start_time ? list.filter((item) => item.time < start_time || item.id === replayedId) : list;
}

/** 立即通知面板刷新，讓列表一載入就顯示（不必等 ReportPanel 的輪詢 tick）。 */
function showRows(rows: ReportListItem[]): void {
  variable.data.report = rows;
  events.emit("ReportListUpdate");
}

/** 冷啟動先用上次快取立即顯示列表（fetch 完成會覆蓋為最新），避免等網路。 */
export function restoreList(): void {
  try {
    const cached = localStorage.getItem(REPORT_CACHE_KEY);
    if (!cached || variable.data.report.length) return;
    const list = JSON.parse(cached) as ReportListItem[];
    if (!Array.isArray(list) || !list.length) return;
    book.restore(list);
    showRows(list);
  } catch {
    /* 壞快取忽略 */
  }
}

/** The panel's rows, and the copy kept for the next cold start. */
function publishList(): void {
  // Keep the full list separate from the replay-filtered panel. Persisting
  // the filtered list used to discard newer reports from the cold-start cache
  // and made them look newly released after replay ended.
  showRows(visible(book.list));
  try {
    localStorage.setItem(REPORT_CACHE_KEY, JSON.stringify(book.list));
  } catch {
    /* 配額滿等情況忽略 */
  }
}

/** Fetch the whole list: at start, and each time the live stream connects. */
export async function refresh(why: string): Promise<void> {
  const text = await fetchListText();
  if (text === null) return;
  const quiet = quietNextList && !variable.replay.start_time;
  if (quiet) quietNextList = false;

  // An unchanged list is the usual answer — the proxy revalidates it with an
  // ETag and the server says 304 — and nothing below does anything with one:
  // the panel gets the rows it already shows, the cache the bytes it already
  // holds, and every id in it has been seen. Stopping here skips re-parsing
  // the list, re-rendering its rows and re-writing localStorage.
  if (book.seeded && text === lastListText) return;

  const list = parseList(text);
  if (!list) return;
  lastListText = text;
  const { first, changes, confirmed } = book.applyList(list, now());
  // 首次載入用 info（里程碑）；之後的更新降為 debug，避免洗版日誌檔。
  if (first) log.info(`報告列表首次載入（${why}），共 ${list.length} 筆`);
  else log.debug(`報告列表有變動（${why}），共 ${list.length} 筆`);
  mark("report-loaded");
  publishList();
  // The first list only seeds what has been seen: no report event.
  if (first) return seedIdleMap();

  for (const id of confirmed) void adoptStored(id);
  for (const c of changes) logChange(c, why);
  if (quiet && changes.length) log.info(`重播期間發布的 ${changes.length} 筆報告只記下，不發布`);

  // Remember live arrivals while replaying so they do not become false "new"
  // reports afterwards, but never surface live report alerts in replay mode.
  if (variable.replay.start_time || quiet) return;

  const target = changes.find((c) => c.fresh); // list is newest-first
  if (target) await release(target);
}

function parseList(text: string): ReportListItem[] | null {
  try {
    const list = JSON.parse(text) as unknown;
    return Array.isArray(list) ? list : null;
  } catch {
    return null;
  }
}

/**
 * Seed the idle map with the most recent quake's shaking points (legacy sets
 * cache.last_report on first load WITHOUT emitting ReportRelease). Without
 * this, the idle RTS handler clears the live station dots and has no report
 * point to fall back to → a completely blank map ("沒有點").
 */
async function seedIdleMap(): Promise<void> {
  const newest = visible(book.list)[0];
  if (!SHOW_REPORT || !newest) return;
  const asked = replayEpoch;
  const detail = await fetchReport(newest.id);
  if (detail && asked === replayEpoch) showReport(detail);
}

/** An eq.report.v1 message from the live stream. */
export function onStreamReport(message: { reason: number; data: unknown }): void {
  const result = book.applyStream(message, now());
  if (result.skipped) {
    const id = (message.data as { id?: unknown } | null)?.id;
    if (result.skipped === "invalid") log.warn(`即時報告訊息格式不對，略過：reason ${message.reason}`);
    else log.debug(`即時報告 ${String(id)} 略過：${result.skipped === "old-backfill" ? "維護回填的舊報告" : "全臺最大震度未達列表門檻"}`);
    return;
  }
  if (result.listChanged) publishList();
  if (result.confirmed) void adoptStored(result.detail!.id);
  const change = result.change;
  if (!change) return;
  logChange(change, `即時 reason ${message.reason}`);
  if (!change.fresh || variable.replay.start_time) return;
  void release(change, result.detail);
}

function logChange(c: ReportChange, via: string): void {
  // Named in the log, so the next "why did this report pop up" has an answer.
  const r = c.report;
  log.info(
    `${c.update ? "報告修正" : "新報告"} ${r.id}｜${r.loc} M${r.mag} 深 ${r.depth} km（${via}）${c.fresh ? "" : "｜發震超過 48 小時，不發布"}`,
  );
}

/**
 * Announce a new or revised report, with its town intensities (the detail).
 * One issued a moment ago may not be stored yet (404 until then); the
 * stream's own copy, when there is one, carries them too.
 */
async function release(change: ReportChange, fallback: ReportListItem | null = null): Promise<void> {
  if (!SHOW_REPORT) return;
  const asked = replayEpoch;
  const detail = (await fetchReport(change.report.id)) ?? fallback;
  if (detail && asked === replayEpoch && !variable.replay.start_time) {
    events.emit("ReportRelease", { data: detail, update: change.update });
  }
}

/** A replay started or ended: the panel shows what there was at its time. */
export function onReplayChange({ active, reportId }: { active: boolean; reportId?: string }): void {
  replayEpoch++;
  replayedId = active ? (reportId ?? null) : null;
  if (active) quietNextList = true;
  showRows(visible(book.list.length ? book.list : getReports()));
}
