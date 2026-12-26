/** The long-period reports in force. Only an HTTP replay brings any. */
import { events } from "@/lib/events";
import { now } from "@/lib/ntp";
import type { TremEvents } from "@/lib/types";
import { variable } from "@/lib/variable";

import { dropOver } from "./lifecycle";

const EXPIRY_MS = 600_000;

type Report = TremEvents["LpgmRelease"]["data"] & { LpgmEnd?: boolean };

/** Take long-period reports: drop the ones that are over, release the new ones. */
export function processLpgm(reports: unknown[]): void {
  const at = now();
  const list = dropOver(
    variable.data.lpgm as Report[],
    (report) => at - report.time > EXPIRY_MS || !!report.LpgmEnd,
  );
  variable.data.lpgm = list;

  for (const data of Array.from(reports as Report[])) {
    if (!data.id || data.LpgmEnd || list.some((item) => item.id == data.id)) continue;
    data.id = Number(data.id);
    data.time = at;
    list.push(data);
    events.emit("LpgmRelease", { info: { type: variable.play_mode }, data });
  }
}
