import { Copy, Download } from "lucide-react";

import { exportLogs } from "@/lib/logger/logStore";

import { Group, Row } from "./controls";
import type { Settings } from "./settings";

const REPO = "https://github.com/ExpTechTW/TREM-Lite";

/** 關於: version, logs, data sources, links, and the reset. */
export function AboutPage({
  say,
  confirmReset,
  onConfirmReset,
  onReset,
}: Settings & {
  /** The reset asks once more before it is done. */
  confirmReset: boolean;
  onConfirmReset: (asking: boolean) => void;
  onReset: () => void;
}) {
  return (
    <>
      <Group title="版本">
        <Row label="TREM Lite">
          <span className="settings-value">網頁版</span>
        </Row>
        <Row label="回報問題時附上版本與系統">
          <button type="button" onClick={() => void copyText(`TREM Lite (web)\n${navigator.userAgent}`, say)}>
            <Copy aria-hidden />
            複製
          </button>
        </Row>
        <Row label="日誌（存在這個瀏覽器，最近 7 天內）">
          <button type="button" onClick={() => void downloadLogs(say)}>
            <Download aria-hidden />
            下載
          </button>
        </Row>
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

type Say = Settings["say"];

async function copyText(text: string, say: Say): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    say("已複製版本資訊");
  } catch {
    say("複製失敗");
  }
}

/** Every hour of the log kept, in one file. */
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
