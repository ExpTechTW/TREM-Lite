import { inTauri } from "@/lib/env";

import { Group, Toggle } from "./controls";
import type { Settings } from "./settings";

const WINDOW_EVENTS: [key: string, label: string][] = [
  ["show-window-eew", "地震預警"],
  ["show-window-detect", "地震檢知"],
  ["show-window-rts-intensity", "震度速報"],
  ["show-window-report", "地震報告"],
];

/** 警報: which events bring the window forward, the picture-in-picture window, speech announcements. */
export function AlertsPage({ box }: Settings) {
  return (
    <>
      {inTauri && (
        <>
          <Group title="跳出主視窗" note="主視窗縮小或隱藏時，發生以下事件會把它叫回前景。">
            {WINDOW_EVENTS.map(([key, label]) => (
              <Toggle key={key} label={label} {...box(key)} />
            ))}
          </Group>
          <Group
            title="子母畫面"
            note="主視窗縮小或隱藏，而且正在地震預警或檢知時，用置頂小視窗顯示。預設開著。"
          >
            <Toggle
              label="顯示子母畫面"
              hint="關掉之後不再跳出這個小視窗。若上面的跳出主視窗有開，會改把主視窗叫回前景"
              {...box("show-pip")}
            />
          </Group>
        </>
      )}
      <Group title="語音">
        <Toggle label="語音播報" hint="朗讀地震預警、震度速報與地震報告的內容" {...box("other-tts")} />
      </Group>
    </>
  );
}
