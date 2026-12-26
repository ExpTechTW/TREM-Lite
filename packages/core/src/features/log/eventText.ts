/** 事件的內容寫成日誌裡的一段文字。 */
import { search_loc_name } from "@/domain/utils";
import { INTENSITY_LIST } from "@/lib/constants";
import type { EewData, ReportListItem } from "@/lib/types";

const pad = (n: number) => String(n).padStart(2, "0");

/** `MM/DD HH:mm:ss`，本地時間。 */
export function when(t: number | undefined): string {
  if (!t) return "?";
  const d = new Date(t);
  return `${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export const shindo = (i: number | undefined) => (i == null ? "?" : (INTENSITY_LIST[i] ?? String(i)));

/** 事件的 `info.type`：0 即時，2 報告重播，3 檔案重播。 */
export function mode(ans: { [k: string]: unknown }): string {
  const type = (ans.info as { type?: number } | undefined)?.type;
  return type === 2 ? "〔報告重播〕" : type === 3 ? "〔檔案重播〕" : "";
}

const EEW_STATUS: Record<number, string> = { 0: "預警", 1: "警報", 3: "取消" };

export function eew(kind: string, ans: { data: EewData; [k: string]: unknown }): string {
  const e = ans.data;
  const eq = e.eq ?? ({} as EewData["eq"]);
  return [
    `${mode(ans)}${kind} ${e.id} 第 ${e.serial} 報`,
    `${e.author} ${EEW_STATUS[e.status] ?? `status ${e.status}`}${e.final ? "（最終報）" : ""}`,
    `${eq.loc ?? "?"} (${eq.lat}, ${eq.lon})`,
    `M${eq.mag} 深 ${eq.depth} km`,
    `預估最大 ${shindo(eq.max)}`,
    `發震 ${when(eq.time)}`,
  ].join("｜");
}

/** `{ 震度: [鄉鎮代碼] }` → 各震度幾個鄉鎮，最高的那級列出地名。 */
export function areas(area: Record<number, number[]> | undefined): string {
  if (!area) return "無區域資料";
  const levels = Object.keys(area)
    .map(Number)
    .sort((a, b) => b - a);
  if (!levels.length) return "無區域資料";
  const counts = levels.map((i) => `${shindo(i)}×${area[i].length}`).join(" ");
  const top = area[levels[0]]
    .slice(0, 12)
    .map((code) => {
      const place = search_loc_name(code);
      return place ? `${place.city}${place.town}` : String(code);
    })
    .join("、");
  const more = area[levels[0]].length > 12 ? ` 等 ${area[levels[0]].length} 處` : "";
  return `${counts}｜${shindo(levels[0])}：${top}${more}`;
}

export function report(r: ReportListItem, update?: boolean): string {
  return [
    `地震報告${update ? "（修正）" : ""} ${r.id}`,
    `${r.loc} (${r.lat}, ${r.lon})`,
    `M${r.mag} 深 ${r.depth} km`,
    `最大 ${shindo(r.int)}`,
    `發震 ${when(r.time)}`,
  ].join("｜");
}
