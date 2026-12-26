import { useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { arch, type as osType, version as osVersion } from "@tauri-apps/plugin-os";
import { Copy, Download, FolderOpen } from "lucide-react";

import { inTauri } from "@/lib/env";
import { exportLogs } from "@/lib/logger/logStore";
import { versionLabel } from "@/lib/version";

import { Group, Row, Toggle } from "./controls";
import type { Settings } from "./settings";

const REPO = "https://github.com/ExpTechTW/TREM-Lite";

/** 關於: version and updates, logs, data sources, links, and the reset. */
export function AboutPage({
  box,
  say,
  version,
  confirmReset,
  onConfirmReset,
  onReset,
}: Settings & {
  /** Empty on the web. */
  version: string;
  /** The reset asks once more before it is done. */
  confirmReset: boolean;
  onConfirmReset: (asking: boolean) => void;
  onReset: () => void;
}) {
  const [system] = useState(systemName);
  return (
    <>
      <Group title="版本" note={inTauri ? "新版本會在背景自動下載。" : undefined}>
        <Row label="TREM Lite">
          <div className="settings-actions">
            <span className="settings-value">{version || "網頁版"}</span>
            {inTauri && (
              <button type="button" onClick={() => void checkUpdate(say)}>
                檢查更新
              </button>
            )}
          </div>
        </Row>
        {inTauri && (
          <>
            <Toggle
              label="自動重新啟動以完成更新"
              hint="新版本下載後，在沒有地震事件時自動重新啟動並套用；關閉則等下次開啟時套用"
              {...box("update-auto-restart")}
            />
            <Toggle
              label="更新完成後自動開啟主視窗"
              hint="重新啟動套用更新後把主視窗叫回前景；開機時在背景啟動或原本縮在系統匣的電腦，更新完也會打開，直播擷取才不會中斷"
              {...box("update-show-window")}
            />
          </>
        )}
        {system && (
          <Row label="系統">
            <span className="settings-value">{system}</span>
          </Row>
        )}
        <Row label="回報問題時附上版本與系統">
          <button
            type="button"
            onClick={() => void copyText(`TREM Lite ${version || "(web)"}\n${system || navigator.userAgent}`, say)}
          >
            <Copy aria-hidden />
            複製
          </button>
        </Row>
        {inTauri ? (
          <Row label="日誌（最近 7 天，每小時一份）">
            <button type="button" onClick={() => void openLogFolder(say)}>
              <FolderOpen aria-hidden />
              開啟資料夾
            </button>
          </Row>
        ) : (
          <Row label="日誌（存在這個瀏覽器，最近 7 天內）">
            <button type="button" onClick={() => void downloadLogs(say)}>
              <Download aria-hidden />
              下載
            </button>
          </Row>
        )}
      </Group>
      <Group title="資料來源">
        <Row label="地震預警、地震報告">
          <span className="settings-value">交通部中央氣象署</span>
        </Row>
        <Row label="即時測站、震度速報">
          <span className="settings-value">ExpTech Studio（TREM 測站網）</span>
        </Row>
      </Group>
      <Group title="連結">
        <Row label="原始碼與問題回報">
          <a href={REPO} target="_blank" rel="noreferrer">
            GitHub
          </a>
        </Row>
        <Row label="貢獻者">
          <a href={`${REPO}/graphs/contributors`} target="_blank" rel="noreferrer">
            查看
          </a>
        </Row>
      </Group>
      <Group title="還原">
        <Row label="將所有設定還原為預設值">
          {confirmReset ? (
            <div className="settings-actions">
              <button type="button" onClick={() => onConfirmReset(false)}>
                取消
              </button>
              <button type="button" className="is-danger" onClick={onReset}>
                確定還原
              </button>
            </div>
          ) : (
            <button type="button" className="is-danger" onClick={() => onConfirmReset(true)}>
              還原預設
            </button>
          )}
        </Row>
      </Group>
    </>
  );
}

function systemName(): string {
  if (!inTauri) return "";
  try {
    return `${osType()} ${osVersion()} (${arch()})`;
  } catch {
    return ""; // unavailable for a moment during a dev reload
  }
}

type Say = Settings["say"];

async function checkUpdate(say: Say): Promise<void> {
  say("正在檢查更新…");
  try {
    const progress = new Channel<{ downloaded: number; total: number | null }>();
    progress.onmessage = ({ downloaded, total }) =>
      say(`下載更新中…${total ? ` ${Math.round((downloaded / total) * 100)}%` : ""}`);
    const result = await invoke<{ status: "upToDate"; current: string } | { status: "staged"; version: string }>(
      "update_check",
      { onProgress: progress },
    );
    say(
      result.status === "staged"
        ? `已下載 ${versionLabel(result.version)}，下次啟動時更新`
        : `已是最新版本（${versionLabel(result.current)}）`,
    );
  } catch (error) {
    say(`檢查更新失敗：${String(error)}`);
  }
}

async function copyText(text: string, say: Say): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    say("已複製版本資訊");
  } catch {
    say("複製失敗");
  }
}

async function openLogFolder(say: Say): Promise<void> {
  try {
    await invoke("logs_open");
  } catch {
    say("無法開啟日誌資料夾");
  }
}

/** The web's logs: every hour kept, in one file. */
async function downloadLogs(say: Say): Promise<void> {
  const text = await exportLogs();
  if (!text) return say("還沒有日誌");
  const d = new Date();
  const two = (n: number) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}${two(d.getMonth() + 1)}${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}`;
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
  link.download = `trem-lite-${stamp}.log`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
}
