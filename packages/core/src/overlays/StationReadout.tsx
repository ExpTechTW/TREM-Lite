import { IntensityBadge } from "@/components/IntensityBadge";
import { LIGHT_TEXT } from "@/components/sharedStyles";
import { ui } from "@/lib/variable.ui";
import { useRerenderIf } from "@/hooks/useTremEvent";

// Made once: this station's readings change on most RTS frames, and each
// render then reuses this object.
const CARD = { backgroundColor: "var(--panel-bg)", borderColor: "var(--panel-border)" };

/** "Your station" readout (from ui.currentStation + ui.rtsInfo): matches legacy .station-pga-wrapper. */
export function StationReadout() {
  useRerenderIf(() => {
    const s = ui.currentStation;
    const info = ui.rtsInfo;
    return s
      ? `${s.loc}|${s.i}|${s.rawI.toFixed(1)}|${s.pga.toFixed(2)}|${info.level}|${info.trigger}`
      : `|${info.level}|${info.trigger}`;
  }, "DataRts");
  const s = ui.currentStation;

  return (
    <div
      className="legacy-station-readout pointer-events-none absolute left-[6.9rem] top-[10rem] z-[1000] flex flex-col text-[11px] font-medium"
      style={LIGHT_TEXT}
    >
      {/* 所在地震度、加速度 + 大震度徽章 */}
      <div
        className="legacy-current-station mt-[5px] flex w-[224px] flex-row-reverse justify-between rounded-[5px] border p-[2px] text-center font-medium"
        style={CARD}
      >
        <div className="legacy-current-station-info flex w-[160px] flex-col flex-wrap">
          <div className="legacy-current-station-loc text-start text-[17px] font-bold">
            {s?.loc || "---"}
          </div>
          <div className="flex justify-between text-[14px] font-bold">
            <div className="flex gap-1">
              <span>震度</span>
              <span>{s ? s.rawI.toFixed(1) : "---"}</span>
            </div>
            <div className="flex gap-1">
              <span>加速度</span>
              <span>{s ? s.pga.toFixed(2) : "---"}</span>
            </div>
          </div>
        </div>
        <IntensityBadge
          i={s?.i ?? 0}
          className="legacy-current-station-intensity h-[45px] w-[45px] rounded-[5px] text-[25px]"
        />
      </div>

      {/* level / trigger */}
      <div
        className="legacy-rts-info mt-[3px] flex w-[65px] flex-col rounded-[5px] border text-center text-[11px] font-medium"
        style={CARD}
      >
        <div className="flex items-center justify-between px-1">
          <div>level</div>
          <div>{ui.rtsInfo.level}</div>
        </div>
        <div className="flex items-center justify-between px-1">
          <div>trigger</div>
          <div>{ui.rtsInfo.trigger}</div>
        </div>
      </div>
    </div>
  );
}
