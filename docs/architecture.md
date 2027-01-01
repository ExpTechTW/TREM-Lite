# 架構

桌面版與網頁版是兩個獨立的程式，資料來源、規則與名稱相同，程式碼不共用：

| | 桌面版 `apps/desktop` | 網頁版 `packages/core`、`apps/web` |
|---|---|---|
| 語言 | Rust，單一執行檔，不含瀏覽器 | TypeScript、React |
| 視窗 | winit | 瀏覽器分頁 |
| 介面 | egui，文字、面板與按鈕都自己畫 | React 元件 |
| 地圖 | 自己解 MVT 與地形圖磚，直接用 OpenGL 畫 | MapLibre |

兩邊共用的只有檔案：`packages/core/src/data/*.bin`（鄉鎮、走時表、檢知框）、`packages/core/static` 的音效與強度模型。

每個檔案開頭的註解說明它的職責與理由，這份文件只講整體怎麼組在一起。

## 資料從哪裡來

兩邊相同。即時資料走一條 SSE 連線（`api/v1/sse`），重播時改成每秒查一次 HTTP 封存。

一條 SSE 連線帶四個 topic：

| topic | 內容 |
|---|---|
| `trem.rts.v1` | 測站資料，每秒約兩筆 |
| `eq.eew.v1` | 生效中的強震即時警報，每次都是完整清單。app 只顯示中央氣象署的 |
| `trem.intensity.v1` | 震度速報 |
| `eq.report.v1` | 新發布的地震報告。連線前發布的不會重送，所以每次連上都會重抓一次清單 |

主視窗（網頁版是分頁）隱藏時連線進入休眠，只收有測站觸發的資料。休眠與喚醒時會先接上新連線、再關掉舊的，中間不會漏；斷線則自動重連。

### 重播

| `play_mode` | 來源 |
|---|---|
| `0` | 即時（SSE） |
| `2` | 重播地震報告：依重播時間逐秒查 HTTP 封存 |
| `3` | 檔案重播：讀 `<資料目錄>/replay/<unix ms>.json`，只有桌面版 |

長週期地震動目前不在即時串流裡，只有重播時會查詢。

## 桌面版 `apps/desktop/src`

```text
        網路（背景執行緒，rt）                 使用者的點擊、拖曳
   SSE、HTTP、校時、更新                              │
             │  工作（Job）                            │
             ▼                                         ▼
   ┌──────────────────────────┐    工作     ┌──────────────────────┐
   │ core  引擎，自己一條執行緒 │◄────────────│ shell  視窗，主執行緒 │
   │ 狀態只有這裡能改           │             │ map  地圖             │
   │ Event 依序經過每個模組     │────────────►│ ui   疊在地圖上的介面 │
   └──────────────────────────┘ View、Camera └──────────────────────┘
             │ Effect
             ▼
   audio 音效   speech 語音   notify 系統通知   updater 更新
```

- **狀態只屬於引擎。** 收到的資料、計時器、按鈕都是送進引擎執行緒的一個工作（`core/mod.rs`），所以不需要鎖，也不會因為視窗在畫圖而延後警報。
- **引擎不知道視窗。** 它發布一份完整的 `View`（`core/view.rs`），視窗拿到什麼就畫什麼。主視窗關著，警報、音效與語音照常。
- **事件依固定順序經過每個模組**（`core/event.rs` 的 `HANDLERS`）。日誌排第一個，所以日誌裡先看到「發生了什麼」。新模組要在這裡登記。
- **沒有變化就不重畫。** 視窗平常等著，引擎送來新的 `View`、使用者操作或時鐘跳秒時才畫一次。

| 目錄 | 負責 |
|---|---|
| `core/` | 引擎：連線、重播、事件的開始與結束、測站、預估震度、報告、鏡頭該看哪裡、哪些事件要叫回視窗 |
| `map/` | 圖磚的下載與解碼、地形陰影、鏡頭、所有畫在地圖上的東西 |
| `ui/` | 介面：頂端警示、左側震度標尺、右側報告、下方工具列、設定、子母畫面 |
| `shell/` | 視窗、系統匣、把引擎送來的東西交給 `map` 與 `ui` |
| `http/` | 所有 HTTP 請求（含圖磚）：快取、重試、選擇區域節點。串流與更新下載只借用同一個用戶端 |
| `audio/` | 用 rodio 播放音效：佇列、優先順序、音量 |
| `updater/` | 背景下載更新，下次啟動時安裝 |
| `logging/` | 日誌檔 |

根目錄的檔案各管一件事：`config`（設定檔）、`ntp`（校時，UDP 不通時改走 HTTPS）、`math` 與 `ml_intensity`（各鄉鎮的預估震度）、`speech`、`notify`、`autostart`、`instance`（同時只開一份）、`launch`（啟動時要不要顯示主視窗）、`awake`（隱藏時不讓系統降速）、`paths`。

畫面的規則寫在 `ui/mod.rs`：**顏色只留給震度與警報**，其他都是灰階。

圖示與字型是事先產生的檔案，改了來源要重跑：

| 檔案 | 產生方式 |
|---|---|
| `assets/map/icons.png` | `bun tool/data/draw-map-icons.mjs` |
| `src/ui/icons.rs` | `bun tool/data/draw-ui-icons.mjs` |
| `assets/fonts/*.ttf` | `python tool/data/subset-fonts.py`。含 Big5 常用字，以及程式與鄉鎮名用到的字。**介面用了更少見的字要重跑**，否則會顯示成方框 |

`packaging/` 是安裝檔：`build.sh` 編譯並打包一個平台，`sign.sh` 為自動更新簽章。

## 網頁版 `packages/core/src`

`apps/web` 只有建置設定，內容都在 `packages/core`。

- **即時資料與重播只由 `features/data` 接收**，寫入 `lib/variable` 後發出事件（`lib/events`）。其他模組訂閱事件，不自己連線。唯一的例外是地震報告清單，由 `features/report` 自己抓。
- **狀態放在兩個物件**：`lib/variable.ts` 是資料與快取，`lib/variable.ui.ts` 是算好要給畫面顯示的值。React 元件用 `hooks/useTremEvent.ts` 訂閱事件後再去讀，不用計時器輪詢。
- **一個模組出錯不會拖垮其他模組。** 事件匯流排會接住處理函式丟出的錯誤並寫進日誌，其他訂閱者照常執行。
- **訂閱要早於地圖載入。** `features/index.ts` 先初始化所有模組，才啟動地圖並發出 `MapLoad`；新模組要在這裡登記。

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
| `features/alert` | 音效、語音 |

`preview.html` 用假資料畫出所有疊層，不需要後端，供截圖使用，不會隨 app 發布。

## 檔案放在哪裡

| 內容 | 桌面版 | 網頁版 |
|---|---|---|
| 設定 | 設定目錄的 `config.yml`，預設值在 `default.yml` | localStorage |
| 日誌 | 資料目錄的 `logs/YYYY/MM/DD/HH.log`，保留 7 天 | localStorage，同樣的格式與保留天數 |
| HTTP 快取 | 快取目錄的 SQLite，上限 250 MB | 瀏覽器快取 |
| 強度模型 | 首次啟動時下載，之後留在本機 | Cache Storage |

桌面版的目錄在使用者自己的資料夾下，名稱都是 `com.exptech.trem-lite`：

| | Windows | macOS | Linux |
|---|---|---|---|
| 設定 | `%APPDATA%` | `~/Library/Application Support` | `~/.config` |
| 日誌、檔案重播 | `%APPDATA%` | `~/Library/Application Support` | `~/.local/share` |
| 強度模型 | `%LOCALAPPDATA%` | `~/Library/Application Support` | `~/.local/share` |
| 快取、下載好的更新 | `%LOCALAPPDATA%` | `~/Library/Caches` | `~/.cache` |

位置與 Tauri 時期相同，升級後沿用原本的設定。

## 兩邊必須一致的地方

改了一邊就要改另一邊：

| 內容 | 桌面 `apps/desktop/src` | 網頁 `packages/core/src` |
|---|---|---|
| 區域節點表 | `http/endpoints.rs` | `lib/http/regions.ts` |
| 強度模型的計算 | `ml_intensity.rs` | `domain/mlIntensity.ts` |
| 音效佇列與優先順序 | `audio/` | `features/alert/webAudio.ts` |
| 哪些事件播什麼、說什麼 | `core/sounds.rs`、`core/spoken.rs` | `features/alert/audio.ts`、`speech.ts` |
| 事件的開始與結束 | `core/lifecycle.rs` | `features/data/lifecycle.ts` |
| 檢知音何時響 | `core/alert_sound.rs` | `features/rts/alertSound.ts` |

`packages/core/static/models/intensity_ml_v1.onnx` 看起來沒人用，但舊版桌面程式與 DPIP 仍會下載，不能刪。

## 規則

兩邊都適用：

- **現在時間用校正過的時鐘。** 本機時鐘可能不準，重播時也不是現在。桌面版用 `core/clock.rs`，網頁版用 `lib/ntp` 的 `now()` 或 `realNow()`。量測經過多久則用 `Instant` 或 `performance.now()`。
- **日誌訊息寫繁體中文**，標上模組名：桌面版 `log::info!(target: "模組", …)`，網頁版 `createLogger("模組名")`。
- **改了 `packages/core/src/data/*.json` 要重新編碼**：`bun tool/data/encode-data.mjs`，並把 `.bin` 一起提交。兩邊讀的都是 `.bin`，CI 會檢查。
- **新設定要加進 `apps/desktop/default.yml` 並提高 `ver`**，網頁版的預設值在 `lib/config.ts`。

桌面版：

- **畫圖的執行緒不做網路、磁碟或解碼。** 交給 `rt`，做完再送工作回引擎或地圖。
- **網路請求一律經過 `http/`**，否則會繞過快取、重試與節點選擇。
- **不加 WebView 或大型介面框架。** 加套件前先看執行檔多了多少。

網頁版：

- **網路請求一律經過 `lib/http`。** 直接用 `fetch`、`XMLHttpRequest` 或 `EventSource` 會被 ESLint 擋下。
- **寫入地圖用 `features/map/mapSource.ts`。** 內容沒變就不寫，少掉一次重畫。
