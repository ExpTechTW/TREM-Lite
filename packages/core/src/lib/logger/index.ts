/**
 * 統一日誌介面：`const log = createLogger("sse"); log.info("已連線");`
 *
 * 格式、歸檔與壓縮照 trem-monitor：每行 `[HH:MM:SS.mmm][LEVEL][模組]: 訊息`，每
 * 小時一份，過了的小時壓成 gzip，保留 7 天。
 *
 *   desktop  送到 Rust（src-tauri/src/logging），和 Rust 自己的日誌寫進同一個
 *            {app_data_dir}/logs/YYYY/MM/DD/HH.log
 *   web      存在 localStorage（logStore.ts），同樣的格式與規則
 *
 * 寫下的是 DEBUG 以上；TRACE 只在開發時印到 console。網頁版與開發時每行也印到
 * console。
 *
 * 全域攔截（capture.ts）在這個模組一載入就掛上——比任何會記日誌的模組都早。攔截到
 * 的東西限流；各模組自己寫的日誌不限流——一次地震幾秒內就有幾十行，每一行都要留。
 */
import { installGlobalLogging } from "./capture";
import { pad, writeLog, type Level } from "./writeLog";

export { installGlobalLogging, reactRootErrorHandlers } from "./capture";
export { describe } from "./writeLog";

installGlobalLogging();

export type Logger = Record<Level, (...a: unknown[]) => void>;

/** 建立帶模組標籤的 logger。 */
export function createLogger(scope: string): Logger {
  const at =
    (level: Level) =>
    (...a: unknown[]) =>
      writeLog(level, scope, a);
  return { trace: at("trace"), debug: at("debug"), info: at("info"), warn: at("warn"), error: at("error") };
}

/** 時間長度，照 trem-monitor：`850ms`、`1.2s`、`3m05s`、`2h10m`。 */
export function fmtDur(ms: number): string {
  const secs = Math.floor(ms / 1000);
  if (secs < 1) return `${Math.max(0, Math.round(ms))}ms`;
  if (secs < 60) return `${(ms / 1000).toFixed(1)}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m${pad(secs % 60)}s`;
  return `${Math.floor(secs / 3600)}h${pad(Math.floor((secs % 3600) / 60))}m`;
}

/** 大小，照 trem-monitor：`512 B`、`1.2 KB`、`3.4 MB`。 */
export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1_048_576) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1_048_576).toFixed(1)} MB`;
}
