import { HTTP_TIMEOUT, REPORT_LIMIT } from "@/lib/constants";
import { HOST } from "@/lib/endpoints";
import { http } from "@/lib/http";
import { createLogger } from "@/lib/logger";
import type { ReportListItem } from "@/lib/types";

const log = createLogger("report");

const REPORTS = `https://${HOST.coreApi}/api/v2/eq/report`;

/** The report list's body, verbatim, or null on any failure. */
export async function fetchListText(): Promise<string | null> {
  const url = `${REPORTS}?limit=${REPORT_LIMIT}`;
  try {
    const res = await http.request(url, { timeout: HTTP_TIMEOUT.REPORT });
    if (!res.ok) log.warn(`地震報告取得失敗（HTTP ${res.status}）：${url}`);
    return res.ok ? await res.text() : null;
  } catch (e) {
    log.warn(`地震報告取得失敗：${url}`, e);
    return null;
  }
}

/** One report with its town intensities, or null on any failure. */
export function fetchReport(id: string): Promise<ReportListItem | null> {
  return http.json<ReportListItem>(`${REPORTS}/${id}`, { timeout: HTTP_TIMEOUT.REPORT });
}
