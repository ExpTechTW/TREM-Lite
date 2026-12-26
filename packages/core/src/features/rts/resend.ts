import { events } from "@/lib/events";
import { variable } from "@/lib/variable";

/** Send the last station frame round again: what else holds the map has changed. */
export function resendRts(): void {
  events.emit("DataRts", { info: { type: variable.play_mode }, data: variable.data.rts });
}
