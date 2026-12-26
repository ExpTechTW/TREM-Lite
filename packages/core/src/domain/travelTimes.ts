/** How far an earthquake's P and S waves have come, from the travel-time table (data/time.bin). */
import type { TimeTable, TimeTableRow } from "@/data/bindata";

/** The radius in km each wave has reached on the surface; 0 before it surfaces. */
export interface WaveRadii {
  p_dist: number;
  s_dist: number;
}

/** Linear between the last row the wave has passed and the next one it reaches. */
function radius(rows: TimeTableRow[], wave: "P" | "S", seconds: number): number {
  const next = rows.findIndex((row) => row[wave] > seconds);
  if (next < 0) return 0;
  const b = rows[next];
  if (next === 0) return b.R;
  const a = rows[next - 1];
  return a.R + ((seconds - a[wave]) / (b[wave] - a[wave])) * (b.R - a.R);
}

export class TravelTimes {
  private readonly depths: number[];

  constructor(private readonly table: TimeTable) {
    this.depths = Object.keys(table).map(Number);
  }

  /** `depth` in km, taken to the table's closest; `origin` and `now` in ms. */
  radii(depth: number, origin: number, now: number): WaveRadii {
    const closest = this.depths.reduce((best, d) => (Math.abs(d - depth) < Math.abs(best - depth) ? d : best));
    const rows = this.table[closest];
    const seconds = (now - origin) / 1000;
    return { p_dist: radius(rows, "P", seconds), s_dist: radius(rows, "S", seconds) };
  }
}
