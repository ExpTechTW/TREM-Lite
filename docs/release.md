# 版本與發布

| | 怎麼觸發 | 結果 |
|---|---|---|
| **快照**（測試版） | 推上 `main`，而且上次發布以來有更新日誌條目 | 自動發布為 Pre-release，並公告到 Discord |
| **正式版** | 推送 `v` 開頭的 tag，例如 `v26.2` | 建立草稿，由人檢查後手動發布 |

兩種都由 `.github/workflows/release.yml` 處理。推上 `main` 但沒有更新日誌條目時不發布，改由 `ci.yml` 編譯各平台確認沒壞；想在這種情況下仍然發布快照，可以到 GitHub Actions 手動執行 Release。

## 版本號

**不用手改。** `tool/release/version.sh` 從 git 狀態算出所有值，發布流程會寫進各個 `package.json` 與桌面版的 `Cargo.toml`、`Cargo.lock`。repo 裡看到的版本號只是佔位。

| 值 | 意義 | 正式版 | 快照 |
|---|---|---|---|
| `label` | 給人看的名稱 | `26.2` | `26w39a` |
| `train` | 這個快照通往哪個正式版 | `26.2` | `26.2` |
| `semver` | 自動更新用來比較新舊 | `26.2.0` | `26.2.0-26w39a` |
| `code` | 只增不減的序號：`4`、年份、今年第幾個 commit | `426000312` | `426000313` |

- 正式版是 `<年>.<序號>`，修補版是 `26.2.1`。**開頭的 `v` 是判斷正式版的唯一依據。**
- 快照是 `<年>w<週><字母>`，字母代表當週第幾個。週次依 ISO 週、以臺北時間計算。
- 快照的 `semver` 是該正式版的 pre-release，所以排在正式版之前。

```sh
tool/release/version.sh           # 印出各個值
tool/release/version.sh --json
```

## 自動更新

正式版只會更新到正式版，快照只會更新到快照。

| 裝的是 | 從哪裡查 |
|---|---|
| 正式版 | `releases/latest` 的 `latest.json` |
| 快照 | 網頁版網站上的 `updater/snapshot.json`，快照發布後由 `web.yml` 更新 |

更新檔都有簽章，簽章不符就不安裝。查詢網址與公鑰在編譯時寫進執行檔（`TREM_UPDATER_ENDPOINT`、`TREM_UPDATER_PUBKEY`）；自己在本機編譯的沒有這兩個值，不會自動更新。

### 第一次發布前：建立簽章金鑰

沒有金鑰，Release workflow 會在一開始就停下來。

1. 產生一組金鑰。私鑰存在指定的檔案，公鑰在旁邊的 `.pub`：

   ```sh
   bunx @tauri-apps/cli@2.13.1 signer generate -w ~/.trem-lite.key
   ```

2. 到 GitHub 的 Settings → Secrets and variables → Actions 設定：

   | 種類 | 名稱 | 內容 |
   |---|---|---|
   | Secret | `TAURI_SIGNING_PRIVATE_KEY` | 私鑰檔案的內容 |
   | Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 產生時設的密碼，沒設就不用 |
   | Variable | `TREM_UPDATER_PUBKEY` | `.pub` 檔案的內容 |

3. 快照的更新資訊放在 GitHub Pages，要先在 Settings → Pages 把 Source 設成 GitHub Actions。

**私鑰要備份。** 弄丟之後，已安裝的版本再也收不到更新，只能請使用者重新下載。簽章格式與 Tauri 時期相同，原本就有金鑰的話沿用即可，已安裝的舊版也能更新過來。

macOS 的簽章與公證另外需要 `APPLE_*` 這幾個 Secret（見 `apps/desktop/packaging/macos/pack.sh`）。沒有也能發布，但使用者第一次開啟時要自行允許。

## 發布正式版

1. 確認 `main` 的 CI 通過，最近的快照在各平台安裝過、沒有問題。
2. 打 tag 並推送：

   ```sh
   git switch main && git pull --ff-only
   git tag v26.2
   git push origin v26.2
   ```

3. 等 Release workflow 建好草稿。檢查安裝檔是否齊全（Windows 三個、macOS 兩個、Linux 兩個）、更新日誌是否正確。更新日誌包含上一個正式版以來的所有條目。
4. 在 GitHub 按下發布。**這一步會推送給所有正式版使用者**，並由 `announce.yml` 公告到 Discord。

## 快照發布失敗

| 情況 | 會發生什麼 | 怎麼處理 |
|---|---|---|
| 測試沒過，或某個平台編譯失敗 | 草稿與 tag 自動刪除，使用者看不到 | 修好再推，會沿用同一個名稱 |
| 發布途中又推了新的 commit | 進行中的發布被取消，改發布新的 | 不用處理。還在發布時，不急的 commit 先別推 |
| GitHub 沒有機器可用，工作顯示 `cancelled`（macOS 較常見） | 草稿與 tag 會留著，`retry.yml` 會自動重跑，最多到第 6 次（約一個半小時） | 不用處理。6 次都排不到，再手動只重跑失敗的工作，會接著原本的草稿完成 |

```sh
gh run list --workflow release.yml --limit 3
gh run rerun <run id> --failed
```

快照通常二十分鐘內會發布，macOS 要排隊時會更久。GitHub 的 macOS 機器很少，所以兩種 macOS 版本在同一台上先後編譯，每次發布只需要排到一台。

沒發布成功的快照，內容會出現在下一個快照的更新日誌（`tool/release/since.sh` 從上一個已發布的快照算起）。
