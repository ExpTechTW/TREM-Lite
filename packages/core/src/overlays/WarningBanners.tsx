import type { ReactNode } from "react";
import { AlertTriangle, WifiOff } from "lucide-react";

import { LIGHT_TEXT } from "@/components/sharedStyles";
import { ui } from "@/lib/variable.ui";
import { useRerenderIf } from "@/hooks/useTremEvent";

const FRAME = { backgroundColor: "var(--panel-bg)", borderColor: "#000000ab" };
const INNER = { backgroundColor: "#000000ab" };
const ERROR = { color: "var(--rts-trigger-high)" };
const WARN = { color: "var(--rts-trigger-middle)" };

/** Top-right warning banners (ports warning-message-box): no-internet + unstable. */
export function WarningBanners() {
  useRerenderIf(() => `${ui.internetError}|${ui.unstable}`, "DataRts", "InternetErrorChange");
  if (!ui.internetError && !ui.unstable) return null;

  return (
    <div className="legacy-warning-banners pointer-events-none absolute right-[315px] top-[30px] z-40 flex flex-col items-center gap-[5px] p-[5px] text-[15px]">
      {ui.internetError && (
        <Banner
          icon={<WifiOff className="h-[25px] w-[25px]" />}
          title="網路異常"
          lines={["網路連線異常", "請待稍後重試"]}
          tone={ERROR}
        />
      )}
      {ui.unstable && (
        <Banner
          icon={<AlertTriangle className="h-[25px] w-[25px]" />}
          title="不穩定"
          lines={["受地震活動的影響", "觀測點可能不穩定"]}
          tone={WARN}
        />
      )}
    </div>
  );
}

function Banner({
  icon,
  title,
  lines,
  tone,
}: {
  icon: ReactNode;
  title: string;
  lines: string[];
  tone: { color: string };
}) {
  return (
    <div className="min-w-[160px] rounded-[5px] border-2" style={FRAME}>
      <div className="flex flex-col gap-[3px] rounded-[5px] px-2.5 py-[5px]" style={INNER}>
        <div className="flex items-center gap-2 font-bold" style={tone}>
          {icon}
          <span>{title}</span>
        </div>
        <div className="flex flex-col text-[14px]" style={LIGHT_TEXT}>
          {lines.map((line) => (
            <span key={line}>{line}</span>
          ))}
        </div>
      </div>
    </div>
  );
}
