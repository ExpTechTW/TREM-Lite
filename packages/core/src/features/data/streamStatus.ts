/** The live stream's state, for the status lights next to the clock (TimeBar). */
import { fmtDur } from "@/lib/logger";

import { TOPIC } from "./sseFrames";

/**
 * The server comments `: ping` into every stream each 60 s. Silence for one
 * and a half of those means the connection is dead even if it looks open.
 */
export const STALE_MS = 90_000;

export interface Health {
  /** The connection in use has had its greeting and has not ended since. */
  up: boolean;
  /** performance.now() of its last byte: a frame or a heartbeat. */
  last: number;
}

let health: Health | null = null;

/** A stream was opened: the lights show its health from now on, and no longer an earlier one's. */
export function newHealth(): Health {
  health = { up: false, last: 0 };
  return health;
}

/**
 * Topics the connection in use does not carry, with the server's reason
 * (refused in the greeting, or stopped by `unsubscribed`). Cleared by the next
 * connection, which asks for every topic again.
 */
export const lostTopics = new Map<string, string>();

/** The topic each status light stands for. */
const LIGHT_TOPIC = { eew: TOPIC.eew, rts: TOPIC.rts } as const;

/**
 * Whether the data behind a status light is coming: the stream connected and
 * heard from within STALE_MS, and its topic granted. `why` says what is wrong
 * when it is not — in words a user reads, so never the topic's name.
 */
export function streamStatus(light: keyof typeof LIGHT_TOPIC): { ok: boolean; why: string } {
  if (!health?.up) return { ok: false, why: health ? "連線中斷，重連中" : "尚未連線" };
  const quiet = performance.now() - health.last;
  if (quiet > STALE_MS) return { ok: false, why: `${fmtDur(quiet)} 沒有收到任何資料` };
  const lost = lostTopics.get(LIGHT_TOPIC[light]);
  if (lost !== undefined) return { ok: false, why: `伺服器沒有傳送這項資料${lost ? `（${lost}）` : ""}，下次重連再要` };
  return { ok: true, why: "" };
}
