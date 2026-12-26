import { disable as disableAutostart, enable as enableAutostart } from "@tauri-apps/plugin-autostart";

import { idleMap } from "@/lib/config";
import { inTauri } from "@/lib/env";

import { Group, Select, Toggle } from "./controls";
import { StationPicker } from "./StationPicker";
import type { CityStations } from "./stations";
import type { Settings } from "./settings";

/** 一般: the station shown on the map, what an idle map shows, the automatic zoom, starting with the system. */
export function GeneralPage({ config, save, box, say, stations }: Settings & { stations: CityStations[] }) {
  // Stored the other way round: the config says when not to zoom.
  const zoomBlocked = box("graphics-block-auto-zoom");
  return (
    <>
      <Group title="我的測站" note="主畫面顯示這個測站的即時震度與加速度。">
        <StationPicker
          tree={stations}
          value={String(config["realtime-station-id"])}
          onPick={(id) => save({ ...config, "realtime-station-id": id })}
        />
      </Group>
      <Group title="地圖">
        <Select
          label="無地震時顯示"
          hint="沒有地震預警、檢知或震度速報時，地圖上預設看到的內容"
          value={idleMap(config)}
          options={[
            ["report", "地震報告"],
            ["rts", "即時測站（RTS）"],
          ]}
          onChange={(value) => save({ ...config, "idle-map": value })}
        />
        <Toggle
          label="自動縮放到事件"
          hint="有地震預警、檢知或報告時，地圖自動移到相關區域"
          checked={!zoomBlocked.checked}
          onChange={(on) => zoomBlocked.onChange(!on)}
        />
      </Group>
      {inTauri && <SystemGroup box={box} say={say} />}
    </>
  );
}

function SystemGroup({ box, say }: Pick<Settings, "box" | "say">) {
  const autostart = box("other-auto-start");
  const toggleAutostart = async (on: boolean) => {
    try {
      await (on ? enableAutostart() : disableAutostart());
      autostart.onChange(on);
    } catch (error) {
      say(`開機啟動設定失敗：${String(error)}`);
    }
  };
  return (
    <Group title="系統">
      <Toggle
        label="開機時自動啟動"
        hint="登入電腦後自動啟動 TREM Lite"
        checked={autostart.checked}
        onChange={(on) => void toggleAutostart(on)}
      />
      <div className={`settings-dependent${autostart.checked ? " is-open" : ""}`} inert={!autostart.checked}>
        <div className="settings-dependent-content">
          <Toggle
            label="開機啟動時顯示主視窗"
            hint="關閉時在背景啟動，可從系統匣開啟主視窗；不影響手動啟動"
            {...box("autostart-show-window")}
          />
        </div>
      </div>
    </Group>
  );
}
