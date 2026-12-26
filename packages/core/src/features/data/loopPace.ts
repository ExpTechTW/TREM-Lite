import { HTTP_TIMEOUT } from "@/lib/constants";

const MAX_MS = 10_000;
const STEP_MS = 500;
const ADJUST_EVERY_MS = 2000;

/**
 * The data loop's pace: HTTP_TIMEOUT.LOOP, slowed while the replay archive
 * answers nothing and eased back once it answers, adjusted at most every 2 s.
 * (It once tuned the RTS and EEW request timeouts as well; nothing read them.)
 */
export class LoopPace {
  private lastAdjust = performance.now();
  private failures = 0;
  /** ms between runs of the loop. */
  interval: number = HTTP_TIMEOUT.LOOP;

  /** Record a poll's outcome; false when it brought nothing and is skipped. */
  record(got: boolean): boolean {
    const t = performance.now();
    if (t - this.lastAdjust < ADJUST_EVERY_MS) return true;
    this.lastAdjust = t;
    if (!got) {
      this.failures = Math.min(this.failures + 1, 10);
      this.interval = Math.min(this.interval + STEP_MS * this.failures, MAX_MS);
      return false;
    }
    this.failures = Math.floor(this.failures / 2);
    this.interval = Math.max(HTTP_TIMEOUT.LOOP, this.interval - STEP_MS * (this.failures + 1));
    return true;
  }
}
