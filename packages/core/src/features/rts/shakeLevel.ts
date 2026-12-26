/**
 * The shake level — rts-image-go's ShakeLevel (internal/intensity/
 * shakelevel.go, shared with palert-core): an earthquake's impact, range ×
 * severity, from each station's 計測震度, whatever the station density.
 *
 * Stations are binned into a 0.05° grid (about 5.5 km); each cell keeps its
 * strongest intensity, and every cell above 計測震度 0 adds I^1.5. The sum
 * is scaled by 1.4, so quiet times score 0 and a quake felt island-wide about
 * 2000. A dense city thus scores no more than a sparsely instrumented county
 * shaking just as hard.
 *
 * `i` is the rts.v1 feed's, which is not floored at 0: sub-felt noise is
 * negative and adds nothing.
 */
const CELL = 0.05;
const GAMMA = 1.5;
const K = 1.4;

/** One frame's grid: add every station, then read the level. */
export class ShakeGrid {
  private readonly cells = new Map<number, number>();

  add(lon: number, lat: number, i: number): void {
    if (!(i > 0)) return;
    // lat/0.05 stays well under 100000, so each cell has one key.
    const key = Math.floor(lon / CELL) * 100000 + Math.floor(lat / CELL);
    if (i > (this.cells.get(key) ?? 0)) this.cells.set(key, i);
  }

  level(): number {
    let sum = 0;
    for (const i of this.cells.values()) sum += i ** GAMMA;
    return Math.round(K * sum);
  }
}
