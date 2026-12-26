import { events } from "@/lib/events";
import { variable } from "@/lib/variable";
import { ui } from "@/lib/variable.ui";

/**
 * Prevent live/replay domain objects and alert caches crossing a mode
 * boundary: everything in force is dropped, then ended in the new `mode`'s
 * name, and every module told to clear its own history (DataModeReset).
 */
export function resetDomainState(mode: number): void {
  const info = { type: mode };
  const { eew, intensity } = variable.data;

  variable.data.rts = null;
  variable.data.eew = [];
  variable.data.intensity = [];
  variable.data.lpgm = [];

  const cache = variable.cache;
  cache.rts_alert = false;
  cache.unstable = 0;
  cache.show_eew_box = false;
  cache.rts_trigger = { max: 0, loc: [] };
  cache.eew_last = {};
  cache.intensity_last = {};
  cache.eewIntensityArea = {};
  cache.show_intensity = false;
  cache.show_lpgm = false;
  cache.intensity = { time: 0, max: 0 };
  cache.last_data_time = 0;
  cache.last_rts_alert = 0;
  cache.bounds.rts = [];
  cache.bounds.intensity = [];
  cache.bounds.lpgm = [];
  cache.audio = {
    shindo: -1,
    pga: -1,
    status: { shindo: 0, pga: 0 },
    count: { pga_1: 0, pga_2: 0, shindo_1: 0, shindo_2: 0 },
  };

  ui.currentEew = null;
  ui.currentTrigger = null;
  events.emit("EewDisplayUpdate");

  for (const data of eew) events.emit("EewEnd", { info, data: { ...data, EewEnd: true } });
  for (const data of intensity as object[]) events.emit("IntensityEnd", { info, data: { ...data, IntensityEnd: 1 } });
  events.emit("DataModeReset");
  events.emit("DataRts", { info, data: null });
}
