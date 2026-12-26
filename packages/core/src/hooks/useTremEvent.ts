import { useEffect, useRef, useState } from "react";

import { events, type TremEvents } from "@/lib/events";

/** Listen to several events with one handler; returns what ends it. */
function subscribe<K extends keyof TremEvents>(types: K[], handler: (payload: TremEvents[K]) => void): () => void {
  for (const type of types) events.on(type, handler);
  return () => {
    for (const type of types) events.off(type, handler);
  };
}

/** Subscribe a React component to a bus event for its lifetime, with the first render's `handler`. */
export function useTremEvent<K extends keyof TremEvents>(
  type: K,
  handler: (payload: TremEvents[K]) => void,
): void {
  useEffect(() => {
    return subscribe([type], handler);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [type]);
}

/**
 * Re-render the component whenever any of the given bus events fire. Lets overlays
 * read from `ui`/`variable` on demand (event-driven) instead of polling on a timer.
 */
export function useRerenderOn<K extends keyof TremEvents>(...types: K[]): void {
  const [, setN] = useState(0);
  useEffect(() => {
    return subscribe(types, () => setN((n) => n + 1));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [types.join("|")]);
}

/**
 * Re-render on these events only when `signature` changes.
 *
 * `signature` must read module state (`ui`), not React props: the subscription
 * keeps the first function, and that state is updated in place before the event.
 */
export function useRerenderIf<K extends keyof TremEvents>(signature: () => string, ...types: K[]): void {
  const [, setN] = useState(0);
  const sig = useRef("");
  useEffect(() => {
    return subscribe(types, () => {
      const next = signature();
      if (next === sig.current) return;
      sig.current = next;
      setN((n) => n + 1);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [types.join("|")]);
}

/** Re-render on an interval — for overlays that genuinely need time (e.g. a clock). */
export function useTick(ms: number): void {
  const [, setN] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setN((n) => n + 1), ms);
    return () => clearInterval(id);
  }, [ms]);
}
