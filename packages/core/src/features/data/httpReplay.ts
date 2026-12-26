/**
 * The transport of a report's replay, the one mode that polls: ExpTech's
 * archives at the replay clock's second. RTS and intensity come from the v3
 * archives (rts.v1, intensity.v1).
 */
import { HTTP_TIMEOUT } from "@/lib/constants";
import { API_1, HOST } from "@/lib/endpoints";
import { withController } from "@/lib/http";
import type { EewData } from "@/lib/types";

import { readIntensityV1 } from "./intensityV1";
import { lookups } from "./rtsLookups";
import { readRtsV1, type RtsV1 } from "./rtsV1";

const inFlight = new Set<AbortController>();
let polls = 0;

/** Drop the requests still out, at a mode switch. */
export function abortPolls(): void {
  inFlight.forEach((controller) => controller.abort());
  inFlight.clear();
}

/**
 * An archive's JSON for one second, or null when it has none or fails.
 *
 * `store: false`: each second is asked for once, so an ETag could never match,
 * and writing 1 Hz payloads into the 250 MB LRU would evict the station,
 * report and tile entries that do benefit from it.
 */
async function ask(archive: string, second: number, timeout: number): Promise<unknown> {
  const { controller, execute } = withController(`https://${archive}/${second}`, timeout, { store: false });
  inFlight.add(controller);
  try {
    const res = await execute();
    return res.ok ? await res.json() : null;
  } catch {
    return null;
  } finally {
    inFlight.delete(controller);
  }
}

/** The archives at `time`: RTS and EEW every call, intensity each 5th, lpgm each 7th. */
export async function pollArchives(time: number) {
  const second = Math.round(time / 1000);
  polls++;
  const [rts, eew, intensity, lpgm] = await Promise.all([
    ask(`${HOST.coreApi}/api/v3/trem/rts`, second, HTTP_TIMEOUT.RTS),
    ask(`${HOST.coreApi}/api/v2/eq/eew`, second, HTTP_TIMEOUT.EEW),
    polls % 5 === 0 ? ask(`${HOST.coreApi}/api/v3/trem/intensity`, second, HTTP_TIMEOUT.INTENSITY) : null,
    // Served only by api-1; the core nodes answer 401.
    polls % 7 === 0 ? ask(`${API_1}/api/v2/trem/lpgm`, second, HTTP_TIMEOUT.LPGM) : null,
  ]);
  return {
    rts: rts ? readRtsV1(rts as RtsV1, lookups) : null,
    eew: eew as EewData[] | null,
    intensity: readIntensityV1(intensity),
    lpgm: lpgm as unknown[] | null,
  };
}
