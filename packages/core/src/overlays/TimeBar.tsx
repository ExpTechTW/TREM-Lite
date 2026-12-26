import { LIGHT_TEXT } from "@/components/sharedStyles";
import { formatTime } from "@/domain/utils";
import { streamStatus } from "@/features/data/streamStatus";
import { restartForUpdate } from "@/features/update/update";
import { now } from "@/lib/ntp";
import { ui } from "@/lib/variable.ui";
import { variable } from "@/lib/variable";
import { useRerenderOn, useTick } from "@/hooks/useTremEvent";

// Made once: the bar renders every second.
const PILL = { backgroundColor: "var(--panel-bg)", borderColor: "#00000008" };
const LOST_TEXT = { color: "#ce3333" };
const REPLAY_TEXT = { color: "#ffca00" };

/**
 * Bottom-left clock + connection state (ports the #time element of loop.js).
 *
 * Disconnected, the clock stops at the last data it received, in red: it then
 * reads when the connection was lost. A downloaded update waiting for a
 * restart is a one-line note above it, positioned out of the layout so it
 * takes no room from anything; a click restarts now.
 *
 * Right of the time, small and unboxed so they stay out of the way, a light
 * for each kind of realtime data: EEW (the CWA EEW topic) and RTS (the station
 * topic), both on the one live connection. Green when it works, red when it
 * does not — not connected, silent past its heartbeat, the server not sending
 * that topic, or, for RTS while the map is live, no station data. Grey during
 * a replay, when the stream is closed on purpose. Hovering says which.
 */
export function TimeBar() {
  useTick(1000);
  useRerenderOn("UpdateReady");
  const replay = variable.play_mode === 2 || variable.play_mode === 3;
  const error = ui.internetError;
  const lost = variable.cache.last_data_time;

  const eew = streamStatus("eew");
  const rts = streamStatus("rts");

  // Legacy `.connect #time` sits INSIDE the nav-bar row right after the buttons,
  // so this renders as an inline pill (NavBar owns the absolute positioning).
  return (
    <>
      <div
        className="relative flex min-w-[145px] items-center justify-around rounded-[5px] border-2 p-[3px]"
        style={PILL}
      >
        {ui.updateReady && (
          <button
            type="button"
            onClick={restartForUpdate}
            title="重新啟動以完成更新"
            className="absolute bottom-full left-0 mb-[3px] whitespace-nowrap rounded-[4px] bg-[var(--panel-bg)] px-[5px] py-[1px] text-[11px] font-medium text-[#8fd18f] hover:text-white"
          >
            新版本 {ui.updateReady} 已下載・點此重新啟動
          </button>
        )}
        <span
          className="text-[15px] font-bold tabular-nums"
          style={error ? LOST_TEXT : replay ? REPLAY_TEXT : LIGHT_TEXT}
          title={error ? "連線中斷的時間" : undefined}
        >
          {formatTime(error && lost ? lost : now())}
        </span>
      </div>
      <div className="legacy-status-lights">
        <StatusLight label="EEW" replay={replay} trouble={eew.why} />
        <StatusLight
          label="RTS"
          replay={replay}
          trouble={rts.ok && error ? "超過 3 秒沒有即時測站資料" : rts.why}
        />
      </div>
    </>
  );
}

/** `trouble`: what is wrong with this data, empty when it is coming. */
function StatusLight({ label, replay, trouble }: { label: string; replay: boolean; trouble: string }) {
  const state = replay ? "paused" : trouble ? "down" : "ok";
  const title = replay
    ? `重播中，${label} 即時連線暫停`
    : trouble
      ? `${label} 異常：${trouble}`
      : `${label} 連線正常`;
  return (
    <span className="legacy-status-light" data-state={state} title={title}>
      <span className="legacy-status-dot" aria-hidden />
      {label}
    </span>
  );
}
