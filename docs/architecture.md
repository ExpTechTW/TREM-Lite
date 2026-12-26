# 架構

桌面版與網頁版共用同一套前端（`packages/core`）。桌面版另外有一層 Rust（`apps/desktop/src-tauri`），負責瀏覽器做不好或做不到的事；網頁版沒有這一層，由前端用瀏覽器的功能代替。

每個檔案開頭的註解說明它的職責與理由，這份文件只講整體怎麼組在一起。

## 資料怎麼流動

```text
ExpTech SSE（api/v1/sse，一條連線）          重播：HTTP 封存，每秒查一次
             │                                          │
             └──────────────┬───────────────────────────┘
                            ▼
              features/data   解碼、去重、判斷開始與結束
                            │
                            ▼  寫入 lib/variable，再發出事件
                 lib/events（事件匯流排）
        ┌───────────┬───────┴───────┬──────────────┐
        ▼           ▼               ▼              ▼
     地圖圖層     音效、語音     視窗、通知      React 疊層
   eew rts box…     alert       window pip      overlays
```

- **即時資料與重播只由 `features/data` 接收。** 其他模組訂閱事件，不自己連線。唯一的例外是地震報告清單，由 `features/report` 自己抓。
- **狀態放在兩個物件**：`lib/variable.ts` 是資料與快取，`lib/variable.ui.ts` 是算好要給畫面顯示的值。React 元件用 `hooks/useTremEvent.ts` 訂閱事件後再去讀，不用計時器輪詢。
- **一個模組出錯不會拖垮其他模組。** 事件匯流排會接住處理函式丟出的錯誤並寫進日誌，其他訂閱者照常執行。
- **訂閱要早於地圖載入。** `features/index.ts` 先初始化所有模組，才啟動地圖並發出 `MapLoad`；新模組要在這裡登記。

### 即時資料

一條 SSE 連線帶四個 topic：

| topic | 內容 |
|---|---|
| `trem.rts.v1` | 測站資料，每秒約兩筆 |
| `eq.eew.v1` | 生效中的強震即時警報，每次都是完整清單。app 只顯示中央氣象署的 |
| `trem.intensity.v1` | 震度速報 |
| `eq.report.v1` | 新發布的地震報告。連線前發布的不會重送，所以每次連上都會重抓一次清單 |

主視窗隱藏時連線進入休眠，只收有測站觸發的資料。休眠與喚醒時會先接上新連線、再關掉舊的，中間不會漏；斷線則自動重連。

### 重播

| `play_mode` | 來源 |
|---|---|
| `0` | 即時（SSE） |
| `2` | 重播地震報告：依重播時間逐秒查 HTTP 封存 |
| `3` | 檔案重播：讀 `<app data>/replay/<unix ms>.json`，只有桌面版 |

長週期地震動目前不在即時串流裡，只有重播時會查詢。

## 前端 `packages/core/src`

| 目錄 | 內容 |
|---|---|
| `features/` | 一個功能一個目錄：接收事件、畫地圖圖層、發出聲音 |
| `overlays/` | 疊在地圖上的 React 元件，只負責顯示 |
| `domain/` | 純計算：距離、走時、震度分級、預估震度。不碰畫面與網路 |
| `lib/` | 基礎設施：HTTP、日誌、事件、設定、校時 |
| `data/` | 走時表、鄉鎮、檢知框。`.json` 是原始檔，程式讀的是 `.bin` |
| `styles/` | `globals.css` 只負責匯入，規則依區塊分檔。匯入順序會影響結果，不要隨意調換 |

常動到的功能：

| 模組 | 負責 |
|---|---|
| `features/data` | 連線、重播、各類事件的開始與結束 |
| `features/map` | 建立地圖、底圖樣式、圖示、WebGL 失效後的復原 |
| `features/rts` | 測站圓點、檢知提示音、各地震度排行 |
| `features/eew` | P 波、S 波的圈與警報資訊框 |
| `features/estimate` | 各鄉鎮預估震度上色 |
| `features/intensity`、`features/lpgm` | 震度速報、長週期地震動，共用 `intensity/overlay.ts` |
| `features/report` | 報告清單、目前顯示哪一份、畫在地圖上 |
| `features/focus` | 鏡頭跟著地震移動；使用者自己移動地圖後就停下 |
| `features/alert` | 音效、語音、系統通知 |
| `features/window`、`features/pip` | 哪些事件叫回主視窗、子母畫面 |

桌面版有三個視窗，各有自己的 HTML 進入點與 JS 環境：`index.html`（主視窗）、`settings.html`、`pip.html`。它們之間只能透過 Tauri 事件溝通。網頁版只有主視窗，設定直接疊在地圖上。

`preview.html` 用假資料畫出所有疊層，不需要後端，供截圖使用，不會隨 app 發布。

## 桌面端 `apps/desktop/src-tauri/src`

| 模組 | 負責 |
|---|---|
| `http/` | 前端的 HTTP 請求（含地圖圖磚）都從這裡出去：快取、重試、選擇區域節點。SSE 例外，由 Tauri 的 HTTP plugin 直接串流 |
| `audio/` | 用 rodio 播放音效。不在 WebView 裡播，OBS 視窗擷取才不會異常收音 |
| `math.rs`、`ml_intensity.rs` | 各鄉鎮的預估震度（強度模型） |
| `ntp.rs` | 跟 ExpTech 的時間伺服器校時，UDP 不通時改走 HTTPS |
| `updater/` | 背景下載更新，下次啟動時安裝 |
| `window.rs`、`tray.rs`、`launch.rs` | 視窗、系統匣、啟動時要不要顯示主視窗 |
| `awake.rs` | 視窗隱藏時不讓系統降速 |
| `config.rs`、`logging/` | 設定檔、日誌檔 |

### 檔案放在哪裡

| 內容 | 桌面版 | 網頁版 |
|---|---|---|
| 設定 | app config 目錄的 `config.yml`，預設值在 `default.yml` | localStorage |
| 日誌 | app data 目錄的 `logs/YYYY/MM/DD/HH.log`，保留 7 天 | localStorage，同樣的格式與保留天數 |
| HTTP 快取 | app cache 目錄的 SQLite，上限 250 MB | 瀏覽器快取 |
| 強度模型 | 首次啟動時下載到 app local data 目錄 | Cache Storage |

目錄的實際位置依作業系統而定，見 [Tauri 的路徑說明](https://v2.tauri.app/reference/javascript/api/namespacepath/)。

## 兩邊必須一致的地方

改了一邊就要改另一邊：

| 內容 | 桌面 | 網頁 |
|---|---|---|
| 區域節點表 | `http/endpoints.rs` | `lib/http/regions.ts` |
| 強度模型的計算 | `ml_intensity.rs` | `domain/mlIntensity.ts` |
| 音效佇列與優先順序 | `audio/` | `features/alert/webAudio.ts` |
| 版本名稱的寫法 | `version.rs` | `lib/version.ts` |

`packages/core/static/models/intensity_ml_v1.onnx` 看起來沒人用，但舊版桌面程式與 DPIP 仍會下載，不能刪。

## 規則

- **網路請求一律經過 `lib/http`。** 直接用 `fetch`、`XMLHttpRequest`、`EventSource` 或 `@tauri-apps/plugin-http` 會被 ESLint 擋下，因為會繞過快取、重試與節點選擇。
- **現在時間用 `lib/ntp` 的 `now()` 或 `realNow()`。** 本機時鐘可能不準，重播時也不是現在。量測經過多久則用 `performance.now()`。
- **寫入地圖用 `features/map/mapSource.ts`。** 內容沒變就不寫，少掉一次重畫。這是省電與流暢的關鍵。
- **日誌用 `createLogger("模組名")`。** 訊息寫繁體中文。
- **改了 `data/*.json` 要重新編碼**：`bun tool/data/encode-data.mjs`，並把 `.bin` 一起提交。CI 會檢查。
- **新設定要加進 `default.yml` 並提高 `ver`**，網頁版的預設值在 `lib/config.ts`。
