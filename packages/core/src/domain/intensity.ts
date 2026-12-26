/** CWA's intensity levels, 0 to 9: 0–4, 5弱, 5強, 6弱, 6強 and 7. */

/**
 * CWA level for a measured intensity: rounded below 4.5, then one level per
 * half step — 5弱 from 4.5, 5強 from 5, 6弱 from 5.5, 6強 from 6 — and 7 from
 * 6.5. `i * 2` is exact, so the floor splits exactly on those bounds. NaN
 * still gives 9 (7級), as the chain of comparisons this replaced did.
 */
export function levelOf(i: number): number {
  return i < 0 ? 0 : i < 4.5 ? Math.round(i) : i < 6.5 ? Math.floor(i * 2) - 4 : 9;
}

/** Levels 5-9 by name; the rest are their number. */
const LEVEL_NAMES: Record<number, string> = { 5: "5弱", 6: "5強", 7: "6弱", 8: "6強", 9: "7級" };

export function levelName(level: number): string {
  return LEVEL_NAMES[level] ?? `${level}級`;
}

/** An area given as the towns of each level, turned round: each town's level, by town code. */
export function townLevels(area: Record<string, number[]>): Record<string, number> {
  const levels: Record<string, number> = {};
  for (const [level, codes] of Object.entries(area)) for (const code of codes) levels[code] = parseInt(level);
  return levels;
}
