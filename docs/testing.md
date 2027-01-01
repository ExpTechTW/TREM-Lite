# 驗證

**CI 通過不等於驗證完成。** CI 檢查 commit 格式、型別、Lint、`.bin` 是否最新、網頁版與桌面版的測試，以及能不能編譯；畫面、重播、音效與真實資料的行為要自己確認。

推上 `main` 而會發布快照時，`release.yml` 會在編譯的同時跑同一套檢查，**沒過就不發布**，草稿與 tag 會刪除。這只擋得住測試涵蓋到的部分，推送前仍要先在本機跑過。

## 改到網頁版時

修改 `packages/core` 或 `apps/web`：

| 檢查 | 指令 |
|---|---|
| 型別 | `bun run typecheck` |
| 網頁版建置 | `bun run build:web` |
| 單元測試 | `bun run test` |
| Lint | `bun run lint` |

`bun run lint` 帶有 `--fix`，會直接改檔案，跑完要看一次 diff。只想檢查不想修改，用 CI 跑的這個指令：

```sh
(cd packages/core && bunx eslint "src/**/*.{ts,tsx}")
```

## 改到桌面端時

修改 `apps/desktop`，或桌面版也會讀的 `packages/core/src/data`、`packages/core/static`：

| 檢查 | 指令 |
|---|---|
| 格式 | `cargo fmt --manifest-path apps/desktop/Cargo.toml -- --check` |
| 測試 | `cargo test --manifest-path apps/desktop/Cargo.toml` |
| Lint | `cargo clippy --all-targets --manifest-path apps/desktop/Cargo.toml` |
| 正式版編譯 | `bun run build` |

CI 的桌面版測試只在 Linux 上跑，編譯則涵蓋七個目標：macOS arm64／x64、Linux arm64／x64、Windows arm64／x64／ia32。每個 Pull Request 都會編譯並打包；推上 `main` 時由 `ci.yml` 或 `release.yml` 其中一個編譯，見[版本與發布](release.md)。本機通過只證明本機這個平台，不要寫成所有平台都已驗證。

CI 會在每個平台打包，但不會安裝或執行。改到 `packaging/` 時，在該平台上打包並實際安裝：

```sh
bash apps/desktop/packaging/build.sh x86_64-unknown-linux-gnu   # 產物在 apps/desktop/target/dist
```

### 用模擬的地震執行

`tool/dev/mock-server.mjs` 假扮 ExpTech 的伺服器，送出一場假地震：測站資料、強震即時警報、震度速報與地震報告。

```sh
bun tool/dev/mock-server.mjs --scene quake --delay 12
```

另開一個終端機執行桌面版：

```sh
TREM_HOME=/tmp/trem TREM_MOCK=http://127.0.0.1:8787 bun run dev
```

| 變數 | 作用 |
|---|---|
| `TREM_MOCK` | 把所有請求改送到這個位址。只有開發版（debug build）會看 |
| `TREM_HOME` | 設定、日誌與快取都放在這個目錄，不動到已安裝的那一份 |

`--scene quiet` 是沒有地震的平常狀態。預設仍向真實伺服器要地圖圖磚，離線時用 `--tiles <目錄>` 指定本機圖磚。

## 網頁版的截圖與除錯

兩支腳本都用無頭 WebKit，跟 Safari 的引擎相同。第一次使用前先安裝：`bunx playwright install webkit`。

```sh
bun run dev:core                              # 開發伺服器，port 1420
node tool/dev/shoot.mjs [網址] [輸出檔]          # 截圖，預設是假資料的 preview.html
node tool/dev/debug-live.mjs [秒數] [輸出檔]     # 接真實資料，印出 console 與地圖內容
```

無頭瀏覽器也會真的發出警報音與語音。自己寫自動化腳本時，要先把音效與語音關掉。

## 介面與地圖

能編譯不代表畫面正確。改到介面、地圖、疊層、動畫或子母畫面時：

1. 用相同的視窗大小、地圖位置、資料與時間點，分別截下修改前與修改後的畫面。
2. 疊圖或逐像素比較，檢查位置、字級、顏色、透明度、圖層順序與裁切。
3. 操作一次：點擊、拖曳、切換視窗、疊層出現與消失的時機。
4. 有差異就寫下原因；無法確認的部分列為驗證限制。

要還原舊版行為時，對照 `archive/legacy/`。那裡是基準，不要為了讓比較通過而修改它。

## 重播

至少用一筆會觸發目標行為的固定事件，並記下事件 ID 與時間。一般事件跑得完，不代表警報的分支正確。

- 開始重播、切換到另一筆、停止重播。
- 測站、警報、震度速報與報告的時間軸一致。
- 警示框、最大震度、地圖上色與資訊框在正確的時機出現與清除。
- 子母畫面只在該出現時出現。
- 結束後恢復即時資料，舊事件不會再通知一次。
- 音效、語音與通知不重複、不漏掉。

## 音效、語音與通知

三條路徑各自驗證：

- **音效**：桌面版用 rodio 播放，網頁版用 Web Audio 播放，兩邊的規則相同。檢查佇列、優先順序、重疊、音量與設定開關。
- **語音**：桌面版用系統語音（Windows 的 SAPI、macOS 的 `say`、Linux 的 `spd-say`），網頁版用瀏覽器的 `speechSynthesis`。檢查送進去的完整文字、縣市是否重複、語序，以及「語音播報」開關。只聽到半句時，先看日誌裡實際送出的文字，再判斷是組字錯誤還是系統語音的問題。
- **系統通知**：只有桌面版。檢查權限、標題與內容。

## 資料與連線

修改 SSE、HTTP、校時或節點選擇時，至少確認：

- 正常回應、空資料、格式錯誤、逾時、斷線與重連。
- 即時與重播不會互相污染快取。
- 桌面版與網頁版各走各的網路路徑，兩邊都要試。
- 鄉鎮代碼、震度鍵值與時間單位照 API 的定義，沒有自行猜測或默默轉換。

用假資料或錄下的資料測試，只證明那份資料沒問題，不能說正式環境已驗證。
