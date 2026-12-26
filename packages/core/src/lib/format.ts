/** Times and places as the window writes them. */

const pad = (n: number) => String(n).padStart(2, "0");

/** `HH:MM` */
export function formatClock(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** `YYYY-MM-DD HH:MM`, as the report list has it. */
export function formatReportTime(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${formatClock(ms)}`;
}

/** `YYYY-MM-DD HH:MM:SS` */
export function formatTime(ms: number): string {
  return `${formatReportTime(ms)}:${pad(new Date(ms).getSeconds())}`;
}

/** The place in a report's location: 「花蓮縣政府南南西方 30.2 公里 (位於花蓮縣近海)」 is 花蓮縣近海. */
export function extractLocation(loc: string): string {
  const place = loc.match(/位於(.+)(?=\))/)?.[1] ?? loc;
  return place.split(" ", 1)[0];
}
