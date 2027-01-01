<div align="center">

[![TREM-Lite — 臺灣即時地震監測](.github/assets/splash.png)](#下載)

**臺灣即時地震監測 —— 即時震度、強震即時警報與地震報告，常駐在你的桌面上。**

[![正式版](https://img.shields.io/github/v/release/exptechtw/trem-lite?label=%E6%AD%A3%E5%BC%8F%E7%89%88&color=1B8A50)](https://github.com/ExpTechTW/TREM-Lite/releases/latest)
[![測試版](https://img.shields.io/github/v/tag/exptechtw/trem-lite?sort=date&label=%E6%B8%AC%E8%A9%A6%E7%89%88&color=orange)](https://github.com/ExpTechTW/TREM-Lite/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/ExpTechTW/TREM-Lite/ci.yml?branch=main&label=CI)](https://github.com/ExpTechTW/TREM-Lite/actions/workflows/ci.yml)
[![Discord](https://img.shields.io/discord/926545182407688273?logo=discord&logoColor=white&label=Discord&color=5865F2)](https://discord.gg/5dbHqV8ees)

[官網](https://exptech.dev/trem) • [網頁版](https://exptechtw.github.io/TREM-Lite/) • [更新日誌](https://github.com/ExpTechTW/TREM-Lite/releases) • [Commit 規則](commit.md)

</div>

## TREM-Lite 是什麼

TREM（Taiwan Real-time Earthquake Monitoring，臺灣即時地震監測）是臺灣本土團隊 [ExpTech Studio](https://exptech.dev/) 開發的開源地震監測軟體，在地圖上即時顯示各地震度，並在地震發生的第一時間收到中央氣象署發布的強震即時警報。

地震發生時，地震波從震央傳到你所在的位置需要數秒到數十秒。強震即時警報就是在這段時間差裡送出通知 —— 讓你在搖晃抵達之前，還有時間趴下、掩護、穩住。

## 能做什麼

| | |
|---|---|
| **即時震度** | 地圖上即時顯示 TREM-Net 測站的震度，每秒更新約兩次 |
| **地震檢知** | 測站偵測到搖晃時，在地圖上標出範圍並發出提示音 |
| **強震即時警報** | 中央氣象署的強震即時警報，含 P 波、S 波的傳播範圍、預估最大震度與各鄉鎮的預估震度 |
| **震度速報** | 地震後由 TREM-Net 測得的各鄉鎮震度，直接疊在地圖上 |
| **地震報告** | 中央氣象署最新的地震報告與各地震度，可以重播當時的測站、警報與震度 |
| **語音與音效** | 警報、震度與報告的提示音和語音播報。桌面版的音效由程式本身播放，OBS 視窗擷取不受影響 |
| **通知與子母畫面** | 有事件時發出系統通知，並把主視窗叫回前景；主視窗隱藏時也可以改用子母畫面小視窗提醒。都能在設定的「警報」裡調整 |
| **常駐系統匣** | 關閉視窗後持續監測。預設會隨開機在背景啟動，可在設定的「一般」裡關閉 |
| **自動更新** | 在背景下載新版本，沒有地震時才自動重新啟動完成更新，不會打斷監測；也可以改成自己決定何時重新啟動 |

## 下載

到 [Releases 頁面](https://github.com/ExpTechTW/TREM-Lite/releases/latest)下載正式版：

| 系統 | 檔案 |
|---|---|
| Windows | x64、arm64、32 位元（ia32）的安裝程式（`.exe`） |
| macOS | Apple Silicon（`arm64`）與 Intel（`x64`）各自的 `.dmg` |
| Linux | x64、arm64 的 `.deb`，適用 Debian 12、Ubuntu 22.04 以上及其衍生版 |

不確定 Mac 是哪一種：從「蘋果」選單打開「關於這台 Mac」，顯示「晶片」項目的是 Apple Silicon，下載 `arm64`；顯示「處理器」項目的是 Intel，下載 `x64`（[Apple 說明](https://support.apple.com/zh-tw/116943)）。

Linux 在下載的資料夾執行 `sudo apt install ./<檔名>.deb`，需要的套件會一併裝好。其他發行版請使用下方的網頁版。

結尾是 `.sig` 或 `.app.tar.gz` 的檔案是自動更新用的，不需要下載。

不想安裝的話，可以直接用 **[網頁版](https://exptechtw.github.io/TREM-Lite/)**。網頁版有地圖、即時震度、強震即時警報、地震報告、音效、語音播報和設定；系統通知、子母畫面與系統匣常駐只有桌面版提供。

### 版本命名

| | 名稱 | 什麼時候出現 |
|---|---|---|
| **正式版** | `26.2` | 手動發布，會透過自動更新推送給所有使用者 |
| **測試版（快照）** | `26w39a` | 推上 `main` 的變更裡有使用者看得到的修改時自動發布，標示為 Pre-release |

快照以「年份 + 週次 + 當週序號」命名，**不會**透過自動更新推送給正式版使用者。想搶先試用新功能，請到 [Releases](https://github.com/ExpTechTW/TREM-Lite/releases) 手動下載一次，之後會自動更新到最新的快照；想回到正式版，下載正式版重新安裝即可。

## 資料來源

**[交通部中央氣象署](https://www.cwa.gov.tw/)（CWA）** —— 強震即時警報與地震報告。

**TREM-Net 臺灣即時地震觀測網** —— 即時震度與震度速報。由 [ExpTech Studio](https://exptech.dev/) 自 2022 年 6 月起在全臺部署，由兩個子系統組成：**SE-Net**（強震觀測網，加速度儀）與 **MS-Net**（微震觀測網，速度儀），共同記錄地震發生時的完整波形。

## 開發

桌面版只需要 [Rust](https://www.rust-lang.org/tools/install)，Linux 另外要 `libasound2-dev`。網頁版與開發工具需要 [Bun](https://bun.sh)。

```bash
git clone https://github.com/ExpTechTW/TREM-Lite.git
cd TREM-Lite
bun install
git config core.hooksPath .githooks   # 啟用 commit 規則檢查
```

| 要做什麼 | 指令 |
|---|---|
| 啟動桌面版（開發模式） | `bun run dev` |
| 啟動網頁版 | `bun run dev:web` |
| 建置桌面版 | `bun run build` |
| 建置網頁版 | `bun run build:web` |
| 網頁版型別檢查 | `bun run typecheck` |
| 網頁版 Lint（會直接修正檔案） | `bun run lint` |
| 網頁版測試 | `bun run test` |
| 桌面版測試 | `cargo test --manifest-path apps/desktop/Cargo.toml` |
| 用模擬的地震執行桌面版 | 見[驗證](docs/testing.md#用模擬的地震執行) |
| 重新產生 `.bin` 資料 | `bun tool/data/encode-data.mjs` |

| 目錄 | 內容 |
|---|---|
| `apps/desktop` | 桌面版：純 Rust 的原生程式，介面用 egui、地圖直接用 OpenGL 畫，不含瀏覽器 |
| `packages/core` | 網頁版的程式：React、MapLibre、地震資料處理。鄉鎮資料、音效與強度模型也放在這裡，桌面版會讀 |
| `apps/web` | 網頁版的建置設定（GitHub Pages） |
| `tool/` | commit 檢查、版本與發布、資料編碼、開發用的截圖與除錯腳本 |
| `docs/` | 開發文件 |
| `archive/` | 不再使用的程式碼。`archive/legacy/` 是 3.x 以前的 Electron 原始碼，僅供參照，不再修改 |

| 文件 | 內容 |
|---|---|
| [架構](docs/architecture.md) | 資料怎麼流動、各模組負責什麼、新程式碼該放哪裡 |
| [驗證](docs/testing.md) | 提交前要跑什麼、CI 檢查哪些、哪些要自己確認 |
| [版本與發布](docs/release.md) | 版本號怎麼來、怎麼發正式版、發布失敗怎麼處理 |
| [Commit 規則](commit.md) | 訊息格式、更新日誌條目、提交邊界 |

## 貢獻

- 回報問題或提出建議：[Issues](https://github.com/ExpTechTW/TREM-Lite/issues)
- 提交程式碼：[Fork](https://github.com/ExpTechTW/TREM-Lite/fork) 後發 [Pull Request](https://github.com/ExpTechTW/TREM-Lite/pulls)

**commit 訊息就是更新日誌。** 格式寫在 [commit.md](commit.md)，由 git hook 與 CI 自動檢查 —— 使用者看得到的變更要附上中英文的更新日誌條目，這些條目會原封不動出現在發布說明與 Discord 公告上。

[![貢獻者](https://contrib.rocks/image?repo=exptechtw/trem-lite)](https://github.com/ExpTechTW/TREM-Lite/graphs/contributors)

## 合作夥伴

| | |
|---|---|
| [<img alt="巨科資訊有限公司" height="28" src="https://github.com/user-attachments/assets/34875ff1-ace2-4e92-ac32-d98e5717b62e">](https://www.geoscience.com.tw/) | [巨科資訊有限公司](https://www.geoscience.com.tw/) 提供開發與測試所需的設備 |
| [<img alt="台灣數位串流有限公司" height="28" src="https://branding.twds.com.tw/assets/twds_text_standard.svg">](https://www.twds.com.tw/) | [台灣數位串流有限公司](https://www.twds.com.tw/) 提供雲端運算資源、網路頻寬與技術諮詢 |
| [<img alt="興創知能股份有限公司" height="28" src="https://www.thinktronltd.com/wp-content/uploads/2024/05/cropped-%E8%88%88%E5%89%B5%E7%9F%A5%E8%83%BD%E8%82%A1%E4%BB%BD%E6%9C%89%E9%99%90%E5%85%AC%E5%8F%B8logo2023-1-scaled-768x256.png">](https://www.thinktronltd.com/) | [興創知能股份有限公司](https://www.thinktronltd.com/) 提供開發與測試所需的設備 |
| | [阿良的嵌入式系統技術學習區](https://jimsun-embedded.blogspot.com/?m=1) 提供開發與測試所需的設備 |

## 授權

[GNU AGPL-3.0](LICENSE)。

## Star History

<a href="https://www.star-history.com/#ExpTechTW/TREM-Lite&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=ExpTechTW/TREM-Lite&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=ExpTechTW/TREM-Lite&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=ExpTechTW/TREM-Lite&type=Date" />
 </picture>
</a>
