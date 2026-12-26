# Commit 規則

**一個 commit 只處理一件可以獨立說明、驗證與回退的事。**

格式由 `tool/check/commits.sh` 強制檢查，那支腳本才是規格，本文件是它的說明。它會檢查三次：寫訊息時（`commit-msg` hook）、推送前（`pre-push` hook）、推上去後（CI 的 `gates`）。啟用 hook：

```sh
git config core.hooksPath .githooks
```

腳本只能判斷格式。拆分得當不當、描述誠不誠實，仍然靠作者與 review。提交前要跑哪些檢查見 [docs/testing.md](docs/testing.md)。

---

## 訊息格式

```text
<type>(<scope>): <英文摘要>

Platform: <all|web|desktop|macos|windows|linux>

<Category>(zh-Hant): <繁體中文更新日誌條目>
<Category>(en-US): <英文更新日誌條目>
```

使用者看得到的變更：

```text
fix(speech): announce counties in intensity alerts

Platform: all

Fix(zh-Hant): 震度速報會念出最高震度地區的縣市名稱
Fix(en-US): intensity alerts now announce the counties at the maximum intensity
```

純內部變更不寫條目，也不用寫 `Platform:`：

```text
test(replay): cover intensity overlay restoration
```

需要解釋原因時，在摘要與條目之間用英文寫。寫為什麼要改，不必重述 diff。

---

## 摘要行

### type

| type | 用在 | 更新日誌條目 |
|---|---|---|
| `feat` | 新增使用者可用的功能 | 必須，用 `New` |
| `fix` | 修正使用者遇得到的錯誤 | 必須，用 `Fix` |
| `perf` | 行為不變但更快或更省資源 | 必須，用 `Optimization` |
| `refactor` | 對外行為不變的結構調整 | 不用 |
| `docs` | 只有文件 | 不用 |
| `test` | 只有測試或測試工具 | 不用 |
| `build` | 建置、相依套件、打包或版本 | 影響使用者時才寫 |
| `ci` | GitHub Actions 或檢查流程 | 不用 |
| `style` | 只有格式，沒有語意或視覺變化 | 不用 |
| `chore` | 其他維護工作 | 不用 |
| `revert` | 回退既有 commit | 影響使用者時才寫 |

看的是**使用者感受不感受得到**，不是改到哪種檔案。修改 Rust 也可能是 `fix(audio)`，修改 CSS 也可能是 `feat(map)`。開發工具的錯誤使用者遇不到，用 `build(tool)`，不用 `fix`。

### scope

選填，小寫。腳本不限制用詞，常用的有：

- 地震資料與顯示：`eew`、`rts`、`intensity`、`estimate`、`report`、`replay`、`data`。
- 介面與地圖：`map`、`focus`、`pip`、`settings`、`window`、`ui`。
- 輸出：`audio`、`speech`、`notify`。
- 平台與基礎設施：`core`、`http`、`logging`、`updater`、`desktop`、`web`、`release`、`tool`。

一件事合理地跨越多個模組時可以不寫，不要為了填欄位歸到錯的區域。

### 英文摘要

- 純 ASCII，最多 72 個字元，結尾不加句號。
- 用祈使句：`add`、`fix`、`keep`、`stop`、`show`。
- 說明完成的行為，不寫 `update files` 或 `misc fixes`。
- 不要用 `and` 串接兩件可以各自回退的事。

---

## 更新日誌條目

| 分類 | 用途 |
|---|---|
| `New` | 新功能 |
| `Optimization` | 效能或體驗最佳化 |
| `Fix` | 錯誤修正 |

每個條目都要有 `zh-Hant` 與 `en-US`，兩個語言的數量與順序必須一致。

**這些條目會原文公開。** 推上 `main` 後，通常十分鐘內就會出現在 GitHub 發布說明與 Discord 公告上，推送之後就改不了。只寫使用者得到的結果，不寫實作：

```text
✗ Fix(zh-Hant): 重構 IntensityRelease listener 並共用 Set 去重 helper
✓ Fix(zh-Hant): 震度速報會念出最高震度地區且不會重複縣市名稱
```

一個 commit 可以有多個條目。需要跨分類或超過三項時，先檢查是不是混入了多件事。

### 平台 trailer

有更新日誌條目就一定要寫 `Platform:`，放在條目前。沒寫或寫錯都會被擋下。發布說明的每一條都會依它標上平台：

| 值 | 影響範圍 | 標記 |
|---|---|---|
| `all` | 網頁版與所有桌面版 | ![Web](.github/assets/web.svg) ![Windows](.github/assets/windows.svg) ![macOS](.github/assets/macos.svg) ![Linux](.github/assets/linux.svg) |
| `desktop` | 所有桌面版 | ![Windows](.github/assets/windows.svg) ![macOS](.github/assets/macos.svg) ![Linux](.github/assets/linux.svg) |
| `web` | 只有網頁版 | ![Web](.github/assets/web.svg) |
| `windows`、`macos`、`linux` | 只有該系統 | ![Windows](.github/assets/windows.svg)、![macOS](.github/assets/macos.svg)、![Linux](.github/assets/linux.svg) |

三個桌面系統都受影響時寫 `desktop`，不要任選其中一個。

---

## 一個 commit 一件事

出現以下情況就停下來重新切分：

- 摘要要列舉多件事，或同時需要兩個 type 才說得清楚。
- 一半是功能，一半是無關的文件或整理。
- 無法用一組明確的步驟驗證整個 commit。

跨層的變更仍可以是一件事。例如「震度速報念出縣市」可能同時改到地區轉換、語音與測試，因為三者共同完成同一個結果。

已經 commit 才發現混在一起，而且**還沒推送**時：

```sh
git reset --mixed HEAD~1
git add <第一組檔案> && git commit
git add <第二組檔案> && git commit
```

---

## 提交與推送前

```sh
git status --short
git diff --stat
git diff --cached --stat
```

- 分清楚哪些是這次的變更，哪些是別人或其他工作留下的。**不要為了整理 commit 丟棄不屬於自己的變更**，混在一起時逐檔或逐段 stage。
- 新增的檔案要 stage，`git diff` 不會顯示還沒追蹤的檔案。
- 不要放入 `dist/`、`target/`、`node_modules/`、日誌、截圖或臨時腳本。

用 Pull Request 合併時，分支必須以最新的 `origin/main` 為基底，而且不能有 merge commit，CI 會檢查：

```sh
git fetch origin
git rebase origin/main
git push --force-with-lease      # 改寫已推送的分支時，不要用 --force
```

推上 `main` 可能會自動發布快照，見 [docs/release.md](docs/release.md)。

---

## 禁止

- `Co-Authored-By:`、`Signed-off-by:` 掛上工具、agent 或模型的名字，以及 `Generated with`、機器人 emoji。真人的 `Co-authored-by:` 可以，GitHub 合併多人的 PR 時會自動加上，那是作者紀錄。
- 看不出行為的摘要，例如 `fix: update`、`misc changes`。
- 把無關的修改、整個 repo 的格式化或除錯用的檔案混進功能 commit。
- 沒驗證就寫「所有平台正常」或「正式環境已確認」。
- 還沒確認有沒有別人在用同一個遠端分支，就 force push。
