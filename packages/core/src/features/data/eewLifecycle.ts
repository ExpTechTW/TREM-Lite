/** The EEWs in force: released, updated, alerted, cancelled and ended. */
import { EEW_AUTHOR } from "@/lib/constants";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { now } from "@/lib/ntp";
import type { EewData } from "@/lib/types";
import { variable } from "@/lib/variable";

import { dropOver, forgetOld, takeNewer, type Seen } from "./lifecycle";

const log = createLogger("data");

/** An EEW ends this long after its shake, a cancelled one this long after the cancellation. */
const EXPIRY_MS = 240_000;
const CANCELLED_MS = 60_000;

const expired = (eew: EewData, at: number) => at - eew.eq.time > EXPIRY_MS;

const over = (eew: EewData, at: number) =>
  expired(eew, at) || !!eew.EewEnd || (eew.status === 3 && at - (eew.status3Time ?? 0) > CANCELLED_MS);

/**
 * Take a list of EEWs, whole or partial: end the ones that are over, then
 * release or update from each entry. An empty list only ages the ones here.
 */
export function processEew(list: EewData[] | null | undefined): void {
  const at = now();
  variable.data.eew = dropOver(
    variable.data.eew,
    (eew) => over(eew, at),
    (eew) => events.emit("EewEnd", { info: { type: variable.play_mode }, data: { ...eew, EewEnd: true } }),
  );
  for (const data of Array.from(list ?? [])) take(data, at);
  forgetOld(variable.cache.eew_last as Record<string, Seen>);
}

function take(data: EewData, at: number): void {
  if (!data.eq?.time || expired(data, at) || data.EewEnd) return logSkipped(data, at);

  const list = variable.data.eew;
  const seen = variable.cache.eew_last as Record<string, Seen>;
  const index = list.findIndex((item) => item.id == data.id);
  const before = index === -1 ? undefined : list[index];
  const ans = { info: { type: variable.play_mode }, data };

  if (!before && !seen[data.id]) {
    if (!(EEW_AUTHOR as readonly string[]).includes(data.author)) {
      log.debug(`略過 ${data.author} 的預警 ${data.id} 第 ${data.serial} 報：只顯示 ${EEW_AUTHOR.join("、")}`);
      return;
    }
    // The serial it arrived with: first seen at the 3rd, the same 3rd
    // sent again (a reconnect, another EEW's change) is no update.
    seen[data.id] = { last_time: at, serial: data.serial };
    list.push(data);
    events.emit("EewRelease", ans);
    return;
  }

  if (!takeNewer(seen, data)) return;
  if (data.status === 3) data.status3Time = at;
  // Ended here already (cancelled over 60 s ago) and yet a newer serial came:
  // it is current again. Reading the missing entry's status threw, which
  // dropped the stream and every EEW behind it in the frame, again at each
  // reconnect.
  if (!before) log.info(`預警 ${data.id} 本機已結束，又收到第 ${data.serial} 報，重新顯示`);
  events.emit("EewUpdate", ans);
  if (data.status == 3 && before?.status != 3) events.emit("EewCancel", ans);
  if (data.status == 1 && before?.status != 1) events.emit("EewAlert", ans);
  if (before) list[index] = data;
  else list.push(data);
}

function logSkipped(data: EewData, at: number): void {
  // The server still sends it as current (issued within 240 s of the
  // shake) yet the clock here says it is old: the clock is wrong, and
  // every EEW is being dropped. Said loudly, since nothing else shows it.
  const current = data.time && data.eq?.time && data.time - data.eq.time <= EXPIRY_MS;
  if (variable.play_mode === 0 && current && !data.EewEnd) {
    log.warn(
      `略過預警 ${data.id} 第 ${data.serial} 報：本機時間比它的發布時間晚 ${Math.round((at - (data.time ?? 0)) / 1000)} 秒，時鐘可能不準`,
    );
  } else {
    log.debug(`略過預警 ${data.id} 第 ${data.serial} 報：${data.EewEnd ? "已結束" : "發震超過 240 秒或沒有發震時間"}`);
  }
}
