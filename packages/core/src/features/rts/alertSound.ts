/**
 * When a trigger sounds. The strongest PGA and the highest level each climb
 * through steps; reaching a step for the first time announces it. A step is
 * given up, and can sound again, only after enough frames in a row below it,
 * so a reading that hovers around a threshold sounds once.
 */
import { events } from "@/lib/events";
import { variable } from "@/lib/variable";

/** Frames below a step before it is given up. */
const PGA_HOLD = 30;
const SHINDO_HOLD = 15;

/**
 * One triggered station: the strongest PGA of the frame so far, and its own
 * level. Called station by station, so a frame that jumps two steps announces
 * both, in the order the stations bring them.
 */
export function raiseAlertSound(pga: number, level: number): void {
  const { audio } = variable.cache;
  const { status, count } = audio;

  if (pga > audio.pga) {
    if (pga > 200 && status.pga !== 2) {
      events.emit("RtsPga2");
      status.pga = 2;
    } else if (pga > 8 && !status.pga) {
      events.emit("RtsPga1");
      status.pga = 1;
    }
    audio.pga = pga;
    if (pga > 8) count.pga_1 = 0;
    if (pga > 200) count.pga_2 = 0;
  }

  if (level > audio.shindo) {
    if (level > 3 && status.shindo !== 3) {
      events.emit("RtsShindo2");
      status.shindo = 3;
    } else if (level > 1 && status.shindo < 2) {
      events.emit("RtsShindo1");
      status.shindo = 2;
    } else if (!status.shindo) {
      events.emit("RtsShindo0");
      status.shindo = 1;
    }
    audio.shindo = level;
    if (level > 1) count.shindo_1 = 0;
    if (level > 3) count.shindo_2 = 0;
  }
}

/** The end of a frame: its strongest PGA and highest level among triggered stations, -1 for none. */
export function settleAlertSound(pga: number, level: number): void {
  const { audio } = variable.cache;
  const { status, count } = audio;

  if (audio.pga && pga < audio.pga) {
    if (status.pga === 2) {
      count.pga_2 = pga < 200 ? count.pga_2 + 1 : 0;
      if (count.pga_2 >= PGA_HOLD) {
        count.pga_2 = 0;
        status.pga = 1;
      }
    } else if (status.pga === 1) {
      count.pga_1 = pga < 8 ? count.pga_1 + 1 : 0;
      if (count.pga_1 >= PGA_HOLD) {
        count.pga_1 = 0;
        status.pga = 0;
      }
    }
    audio.pga = pga;
  }

  if (audio.shindo && level < audio.shindo) {
    if (status.shindo === 3) {
      count.shindo_2 = level < 4 ? count.shindo_2 + 1 : 0;
      if (count.shindo_2 >= SHINDO_HOLD) {
        count.shindo_2 = 0;
        status.shindo = 2;
      }
    } else if (status.shindo === 2) {
      count.shindo_1 = level < 2 ? count.shindo_1 + 1 : 0;
      if (count.shindo_1 >= SHINDO_HOLD) {
        count.shindo_1 = 0;
        status.shindo = 1;
      }
    }
    audio.shindo = level;
  }
}
