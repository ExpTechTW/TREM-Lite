/**
 * 把事件匯流排上發生的事記進日誌：預警、震度速報、長週期、報告、測站警報、
 * 重播、視窗、更新……所有模組的事件都經過這裡，一個訂閱就涵蓋全部。
 *
 * 有描述的事件各自註冊，而且最先註冊（features/index.ts），所以日誌裡先看到
 * 「發生了什麼」，再看到各模組因此做了什麼（音效、語音、視窗）。沒有描述的事件
 * 由萬用字元接住、以 DEBUG 記下名稱，新加的事件不會悄悄漏記。
 * 每則寫成什麼樣子在 eventText.ts，一秒兩筆的 DataRts 在 rtsLog.ts。
 */
import { events, type TremEvents } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { variable } from "@/lib/variable";

import { areas, eew, mode, report, shindo } from "./eventText";
import { logRts } from "./rtsLog";

const log = createLogger("event");

/** 各事件怎麼記。 */
type Describe = { [K in keyof TremEvents]?: (payload: TremEvents[K]) => void };

/** Whether a first live frame has come since the app started. */
let hadData = false;

const DESCRIBE: Describe = {
  MapLoad: () => log.info("地圖載入完成"),
  MainWindowHidden: (hidden) => log.info(hidden ? "主視窗隱藏" : "主視窗顯示"),
  InternetErrorChange: (down) => {
    // The flag is up from the start until the first frame: not a drop.
    if (!hadData) {
      if (down) log.info("等待第一筆即時資料");
      else log.info("收到第一筆即時資料");
      hadData = !down;
      return;
    }
    if (down) log.warn("超過時限沒有收到即時資料，顯示斷線警告");
    else log.info("即時資料恢復，斷線警告解除");
  },
  UpdateReady: (label) => log.info(`更新 ${label} 已下載，等重新啟動套用`),
  FocusLockChange: (locked) => log.debug(locked ? "使用者移動了地圖，自動聚焦暫停" : "自動聚焦恢復"),

  DataRts: (ans) => logRts(ans.data),
  DataModeReset: () => log.info("即時／重播切換，清除所有事件狀態"),

  EewRelease: (ans) => log.info(eew("地震預警 發布", ans)),
  EewUpdate: (ans) => log.info(eew("地震預警 更新", ans)),
  EewAlert: (ans) => log.warn(eew("地震預警 升級為警報", ans)),
  EewCancel: (ans) => log.warn(eew("地震預警 取消", ans)),
  EewEnd: (ans) => log.info(eew("地震預警 結束", ans)),
  EewNewAreaAlert: (ans) => log.warn(`${mode(ans)}預警新增警報區域：${ans.data.city_alert_list.join("、")}`),

  IntensityRelease: (ans) =>
    log.info(`${mode(ans)}震度速報 發布 ${ans.data.id}｜最大 ${shindo(ans.data.max)}｜${areas(ans.data.area)}`),
  IntensityUpdate: (ans) =>
    log.info(`${mode(ans)}震度速報 更新 ${ans.data.id}｜最大 ${shindo(ans.data.max)}｜${areas(ans.data.area)}`),
  IntensityEnd: (ans) => log.info(`${mode(ans)}震度速報 結束 ${(ans.data as { id?: number })?.id ?? ""}`),

  LpgmRelease: (ans) => {
    const max = Math.max(0, ...ans.data.list.map((l) => l.lpgm));
    log.info(`${mode(ans)}長週期地震動 ${ans.data.id}｜${ans.data.list.length} 站｜最大階級 ${max}`);
  },

  ReportRelease: (ans) => log.info(`${mode(ans)}${report(ans.data, ans.update)}`),
  ReportSpeechEnd: ({ id }) => log.debug(`報告 ${id} 的語音播報結束`),
  ReportListUpdate: () => log.debug(`報告列表更新，共 ${variable.data.report.length} 筆`),
  ReplayStateChange: ({ active, reportId }) =>
    log.info(active ? `重播開始${reportId ? `（報告 ${reportId}）` : "（檔案）"}` : "重播結束，回到即時"),

  RtsShindo0: () => log.info("測站警報音：測站開始觸發"),
  RtsShindo1: () => log.info("測站警報音：測站震度 2 以上"),
  RtsShindo2: () => log.warn("測站警報音：測站震度 4 以上"),
  RtsPga1: () => log.info("測站警報音：測站加速度超過 8 gal"),
  RtsPga2: () => log.warn("測站警報音：測站加速度超過 200 gal"),

  TsunamiRelease: (ans) => log.warn(`海嘯警報：${JSON.stringify(ans.data)}`),
};

/** 太頻繁、又沒有內容的 UI 訊號：資訊卡每 5 秒輪播一次。 */
const QUIET: ReadonlySet<keyof TremEvents> = new Set(["EewDisplayUpdate"]);

let started = false;

/** 在所有功能模組之前呼叫。 */
export function initEventLog(): void {
  if (started) return;
  started = true;
  for (const [type, describe] of Object.entries(DESCRIBE) as [keyof TremEvents, (p: unknown) => void][]) {
    events.on(type, (payload: unknown) => {
      try {
        describe(payload);
      } catch (e) {
        log.warn(`記錄 ${String(type)} 時出錯：`, e);
      }
    });
  }
  events.on("*", (type) => {
    if (!(type in DESCRIBE) && !QUIET.has(type)) log.debug(`事件 ${String(type)}`);
  });
}
