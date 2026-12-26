/** The shake reports in force: released, updated and ended. */
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { now } from "@/lib/ntp";
import { variable } from "@/lib/variable";

import type { IntensityReport } from "./intensityV1";
import { dropOver, forgetOld, takeNewer, type Seen } from "./lifecycle";

const log = createLogger("data");

/** A report ends this long after its shake, which is its id. */
const EXPIRY_MS = 600_000;

type Report = IntensityReport & { IntensityEnd?: boolean };

const over = (report: Report, at: number) => at - report.id > EXPIRY_MS || !!report.IntensityEnd;

/** Whether the towns at any level differ, whatever their order. */
export function areaChanged(a?: Record<string, number[]>, b?: Record<string, number[]>): boolean {
  if (!a || !b) return true;
  const levels = Object.keys(a);
  if (levels.length !== Object.keys(b).length) return true;
  return levels.some((level) => {
    const before = a[level] || [];
    const after = b[level] || [];
    return before.length !== after.length || !before.every((code) => after.includes(code));
  });
}

/** Take shake reports: end the ones that are over, then release or update from each. */
export function processIntensity(list: unknown[] | null | undefined): void {
  const at = now();
  variable.data.intensity = dropOver(
    variable.data.intensity as Report[],
    (report) => over(report, at),
    (report) =>
      events.emit("IntensityEnd", { info: { type: variable.play_mode }, data: { ...report, IntensityEnd: true } }),
  );
  for (const data of Array.from((list ?? []) as Report[])) take(data, at);
  forgetOld(variable.cache.intensity_last as Record<string, Seen>);
}

function take(data: Report, at: number): void {
  if (!data.id || over(data, at)) return;

  const list = variable.data.intensity as Report[];
  const seen = variable.cache.intensity_last as Record<string, Seen>;
  const index = list.findIndex((item) => item.id == data.id);
  const before = index === -1 ? undefined : list[index];
  const ans = { info: { type: variable.play_mode }, data };

  if (!before && !seen[data.id]) {
    // Counted from 1 whatever serial it arrived with; the same report sent
    // again is then stopped by its unchanged area.
    seen[data.id] = { last_time: at, serial: 1 };
    list.push(data);
    events.emit("IntensityRelease", ans);
    return;
  }

  if (!takeNewer(seen, data)) return;
  // Ended here already (older than 600 s, or marked ended) and yet a newer
  // serial came. Reading the missing entry threw, which dropped this report
  // and every intensity behind it in the frame.
  if (!before) log.info(`震度報告 ${data.id} 本機已結束，又收到第 ${data.serial} 報，重新顯示`);
  if (!areaChanged(data.area, before?.area)) return;
  events.emit("IntensityUpdate", ans);
  if (before) list[index] = data;
  else list.push(data);
}
