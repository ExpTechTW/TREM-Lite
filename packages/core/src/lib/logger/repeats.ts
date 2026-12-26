const REPEAT_MS = 60_000;

/**
 * For failures that can recur many times a second: each is logged once a
 * minute, with how often it came meanwhile. The returned function gives what
 * to add to the line, or null when it is not to be logged now. Two failures
 * are the same when `where` and the error's message are.
 */
export function onceAMinute(): (where: string, error: unknown) => string | null {
  const failures = new Map<string, { at: number; again: number }>();
  return (where, error) => {
    const key = `${where}|${error instanceof Error ? error.message : String(error)}`;
    const now = performance.now();
    const seen = failures.get(key);
    if (seen && now - seen.at < REPEAT_MS) {
      seen.again++;
      return null;
    }
    failures.set(key, { at: now, again: 0 });
    return seen?.again ? `（前 ${REPEAT_MS / 1000}s 又發生 ${seen.again} 次）` : "";
  };
}
