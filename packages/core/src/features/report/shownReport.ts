/**
 * Which report the map shows while no earthquake holds it (`last_report`):
 * the latest one, or an update for as long as it is being announced.
 */
import { idleMap } from "@/lib/config";
import { SHOW_REPORT } from "@/lib/constants";
import { events } from "@/lib/events";
import type { ReportListItem } from "@/lib/types";
import { eventHoldsMap, variable } from "@/lib/variable";

import { fetchReport } from "./reportFetch";
import { showReportPoint } from "./reportMap";

/**
 * An update being shown until its announcement ends. While it is set it is
 * `last_report`, so an RTS alert or EEW that takes the map over hands it back
 * to the update if it is still being read; after that, the latest report
 * returns.
 */
let updateOnShow: string | null = null;

/** Make `report` the one shown, and draw it at once. */
export function showReport(report: ReportListItem): void {
  // 不管畫不畫都要留下，之後從「即時測站」切回「地震報告」才有得畫。
  variable.cache.last_report = report;
  // 閒置且改看即時測站時，不蓋上地圖（列表照常）。
  // 地震進行中仍畫，下一幀 RTS 會清掉，跟以前一樣。
  if (idleMap() === "report" || eventHoldsMap()) showReportPoint(report);
}

/**
 * Make `report` the one shown, drawn by the RTS handler, which shows the
 * report only while the map is not taken by an alert.
 */
function showWhenIdle(report: ReportListItem): void {
  variable.cache.last_report = report;
  events.emit("DataRts", { info: { type: variable.play_mode }, data: variable.data.rts });
}

/** A report was released: show it, an update until its announcement ends. */
export function onReportRelease({ data, update }: { data: ReportListItem; update?: boolean }): void {
  updateOnShow = update ? data.id : null;
  if (SHOW_REPORT) showReport(data);
  if (data.trem && Math.abs(data.trem - variable.cache.intensity.time) < 15000) {
    variable.cache.intensity.time = 0;
    variable.cache.intensity.max = 0;
  }
}

/** The announcement of update `id` is over: back to the `latest` report. */
export async function endUpdate(id: string, latest: ReportListItem | undefined): Promise<void> {
  if (updateOnShow !== id) return; // a later report has taken over
  updateOnShow = null;
  if (!latest || latest.id === id) return; // the update is the latest report
  const detail = await fetchReport(latest.id);
  if (detail && updateOnShow === null) showWhenIdle(detail);
}

/**
 * A report shown from its realtime copy (the stream's first message) is now
 * stored: show the stored version, whose station list may differ.
 */
export async function adoptStored(id: string): Promise<void> {
  const shown = () => variable.play_mode === 0 && (variable.cache.last_report as ReportListItem | null)?.id === id;
  if (!SHOW_REPORT || !shown()) return;
  const detail = await fetchReport(id);
  if (detail && shown()) showWhenIdle(detail);
}
