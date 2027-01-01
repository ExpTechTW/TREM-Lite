import { idleMap } from "@/lib/config";

import { Group, Select, Toggle } from "./controls";
import { StationPicker } from "./StationPicker";
import type { CityStations } from "./stations";
import type { Settings } from "./settings";

/** 一般: the station shown on the map, what an idle map shows, the automatic zoom. */
export function GeneralPage({ config, save, box, stations }: Settings & { stations: CityStations[] }) {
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
    </>
  );
}
