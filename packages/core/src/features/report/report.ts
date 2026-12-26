// Ported from archive/legacy/src/js/index/core/report.js
// The scrollable list UI moves to a React overlay (overlays/ReportPanel.tsx);
// this module wires the earthquake reports together: the list (reportList.ts),
// which of them the map shows (shownReport.ts) and how (reportMap.ts).
import { openUrl as openExternal } from "@tauri-apps/plugin-opener";

import { startReplay, stopReplay } from "@/features/replay/replay";
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import type { ReportListItem } from "@/lib/types";
import { variable } from "@/lib/variable";

import {
  getActiveReplayReportId,
  latestReport,
  onReplayChange,
  onStreamReport,
  refresh,
  restoreList,
} from "./reportList";
import { initReportMap } from "./reportMap";
import { endUpdate, onReportRelease } from "./shownReport";

export { getActiveReplayReportId, getReports } from "./reportList";
export { forgetReportPoint, reportPointShown, showReportPoint } from "./reportMap";

/** Open the CWA / TREM web page for a report. */
export function openReportUrl(item: ReportListItem): void {
  const reportId = item.id.replace(`-${item.id.split("-")[1]}`, "");
  const url = item.trem
    ? `https://api.exptech.dev/file/trem_info.html?id=${item.trem}`
    : `https://www.cwa.gov.tw/V8/C/E/EQ/EQ${reportId}.html`;
  if (inTauri) void openExternal(url);
  else window.open(url, "_blank", "noopener,noreferrer");
}

/** Toggle replay of a report's time window (mirrors the list replay button). */
export function replayReport(item: ReportListItem): void {
  const time = item.time - 5000;
  const wasActive = getActiveReplayReportId() === item.id && variable.replay.start_time === time;
  stopReplay();
  if (!wasActive) startReplay(time, item.id);
}

let started = false;

/** Wire up report layers, the list fetch and the live stream's reports. Call once. */
export function initReport(): void {
  if (started) return;
  started = true;

  restoreList();
  // The report LIST is independent of the map — fetch it immediately so the
  // panel populates even if the basemap is slow to load (the live stream
  // waits for it). showReportPoint() safely no-ops until variable.map exists,
  // and the epicenter map layers are added when MapLoad fires.
  void refresh("啟動");
  events.on("DataStreamUp", () => void refresh("即時連線連上"));
  events.on("DataReport", onStreamReport);
  initReportMap();
  events.on("ReportRelease", onReportRelease);
  events.on("ReportSpeechEnd", ({ id }) => void endUpdate(id, latestReport()));
  events.on("ReplayStateChange", onReplayChange);
}
