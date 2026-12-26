/**
 * DataRts 的日誌。一秒兩筆，逐筆記會淹沒其他內容：觸發的測站或最大震度、最大
 * 加速度改變時記一行，另外每分鐘記一行摘要。
 */
import { search_loc_name } from "@/domain/utils";
import { createLogger } from "@/lib/logger";
import type { RtsData, RtsStation } from "@/lib/types";
import { variable } from "@/lib/variable";

import { when } from "./eventText";

const log = createLogger("event");

const SUMMARY_MS = 60_000;

/** 上一行摘要之後收到幾筆、從何時算起。 */
let frames = 0;
let since = Date.now();
/** 上次記下的觸發狀況。 */
let lastKey = "";

/** 測站代碼 → 所在鄉鎮。 */
function stationPlace(id: string): string {
  const code = variable.station?.[id]?.info.at(-1)?.code;
  const place = code ? search_loc_name(code) : null;
  return place ? `${place.city}${place.town}` : "?";
}

/** 警戒中的測站，與其中最大的震度、加速度。 */
function alertedStations(rts: RtsData) {
  const list: [id: string, station: RtsStation][] = [];
  let maxI = -1;
  let maxPga = 0;
  for (const id in rts.station) {
    const s = rts.station[id];
    if (!s.alert) continue;
    list.push([id, s]);
    if (s.i > maxI) maxI = s.i;
    if (s.pga > maxPga) maxPga = s.pga;
  }
  return { list, maxI, maxPga };
}

export function logRts(rts: RtsData | null): void {
  if (!rts) {
    if (lastKey) log.info("RTS 清空（模式切換或資料重設）");
    lastKey = "";
    return;
  }
  frames++;
  // 平時沒有警戒框：不為了日誌把每個測站展開，狀態就是「沒有觸發」。摘要才數一次。
  const boxes = Object.keys(rts.box ?? {}).length;
  const alerted = boxes ? alertedStations(rts) : { list: [], maxI: -1, maxPga: 0 };
  logChange(alerted, boxes);

  const now = Date.now();
  if (now - since < SUMMARY_MS) return;
  const lag = rts.time ? ((now - rts.time) / 1000).toFixed(1) : "?";
  log.debug(
    `RTS 近 ${Math.round((now - since) / 1000)} 秒 ${frames} 筆｜回報測站 ${Object.keys(rts.station ?? {}).length}｜觸發 ${alerted.list.length}｜資料時間 ${when(rts.time)}（落後 ${lag} 秒）`,
  );
  frames = 0;
  since = now;
}

/** 觸發狀況跟上次記的不同時記一行。 */
function logChange({ list, maxI, maxPga }: ReturnType<typeof alertedStations>, boxes: number): void {
  const key = `${list.length}|${Math.round(maxI)}|${Math.round(maxPga)}|${boxes}`;
  if (key === lastKey) return;
  if (list.length) {
    const top = list
      .sort(([, a], [, b]) => b.i - a.i || b.pga - a.pga)
      .slice(0, 5)
      .map(([id, s]) => `${id} ${stationPlace(id)} 震度 ${s.i.toFixed(1)} PGA ${s.pga.toFixed(1)}`)
      .join("；");
    log.info(
      `RTS 觸發 ${list.length} 站｜最大震度 ${maxI.toFixed(1)}｜最大 PGA ${maxPga.toFixed(1)} gal｜警戒框 ${boxes} 區｜${top}`,
    );
  } else if (lastKey && !lastKey.startsWith("0|")) {
    log.info("RTS 觸發結束，沒有測站在警戒中");
  }
  lastKey = key;
}
