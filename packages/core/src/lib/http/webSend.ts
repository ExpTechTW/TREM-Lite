/** Sending a request from the browser: the node it goes to, its timeout, and trying again. */
import { createLogger, fmtDur } from "@/lib/logger";

import { alternative, report, route, type Route } from "./regions";
import { HttpError, type HttpOptions } from "./types";

const log = createLogger("http");

/** Merge a caller signal with our own timeout into one signal. */
function linkSignals(timeout: number | undefined, external: AbortSignal | undefined) {
  const controller = new AbortController();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let timedOut = false;

  if (timeout != null) {
    timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeout);
  }
  if (external) {
    if (external.aborted) controller.abort();
    else external.addEventListener("abort", () => controller.abort(), { once: true });
  }

  return {
    signal: controller.signal,
    didTimeOut: () => timedOut,
    done: () => {
      if (timer) clearTimeout(timer);
    },
  };
}

async function run(url: string, options: HttpOptions): Promise<Response> {
  const link = linkSignals(options.timeout, options.signal);
  try {
    return await fetch(url, {
      method: options.method ?? "GET",
      headers: options.headers,
      signal: link.signal,
      cache: options.store === false ? "no-store" : "default",
    });
  } catch (err) {
    if (link.didTimeOut()) throw new HttpError(`Request timed out: ${url}`, "TIMEOUT");
    if (link.signal.aborted) throw new HttpError("Aborted", "ABORTED");
    throw new HttpError(`Network error: ${String(err)}`, "NETWORK_ERROR");
  } finally {
    link.done();
  }
}

export const aborted = (err: unknown) => err instanceof HttpError && err.type === "ABORTED";

const hostOf = (url: string) => {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
};

/** One attempt at a route, its outcome told to the node's health. */
export async function attempt(r: Route, options: HttpOptions): Promise<Response> {
  try {
    const res = await run(r.url, options);
    if (r.target) report(r.target, res.status < 500);
    return res;
  } catch (err) {
    if (r.target && !aborted(err)) report(r.target, false);
    throw err;
  }
}

/** Tries per request, the first included — the desktop app's rule (apps/desktop/src/http). */
const MAX_ATTEMPTS = 3;
/** The first backoff; each retry on the same node waits twice the last. */
const BACKOFF_BASE_MS = 300;
const MAX_RETRY_AFTER_MS = 60_000;

const retryable = (status: number) => status >= 500 || status === 429;

/**
 * Wait `ms`, or until `signal` aborts. The abort listener goes when the wait
 * ends: a long-lived signal otherwise gained one for every retry.
 */
const sleep = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const onAbort = () => {
      clearTimeout(timer);
      reject(new HttpError("Aborted", "ABORTED"));
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", onAbort, { once: true });
  });

/**
 * As the desktop app does: no answer, a 5xx or a 429 is tried again, up to
 * MAX_ATTEMPTS times within the caller's timeout — at once on another healthy
 * node when there is one, else after an exponential backoff, or the server's
 * Retry-After.
 */
export async function send(url: string, options: HttpOptions): Promise<Response> {
  const deadline = options.timeout == null ? Infinity : performance.now() + options.timeout;
  let target = route(url);
  let last: Response | unknown = null;
  for (let tries = 1; tries <= MAX_ATTEMPTS; tries++) {
    const left = deadline - performance.now();
    if (left <= 0) break;
    let wait = BACKOFF_BASE_MS * 2 ** (tries - 1) * (0.9 + Math.random() * 0.2);
    let why: string;
    try {
      const res = await attempt(target, { ...options, timeout: Number.isFinite(left) ? left : undefined });
      if (!retryable(res.status)) return res;
      last = res;
      why = `HTTP ${res.status}`;
      const after = Number(res.headers.get("retry-after"));
      if (res.status === 429 && after > 0) wait = Math.min(after * 1000, MAX_RETRY_AFTER_MS);
    } catch (err) {
      if (aborted(err)) throw err;
      last = err;
      why = err instanceof Error ? err.message : String(err);
    }
    if (tries === MAX_ATTEMPTS) {
      log.warn(`${hostOf(target.url)} 第 ${tries} 次仍然 ${why}，放棄：${url}`);
      break;
    }
    const next = alternative(target);
    if (next) {
      log.warn(`${hostOf(target.url)} 第 ${tries} 次 ${why}，改走 ${hostOf(next.url)}：${url}`);
      target = next;
      continue;
    }
    if (performance.now() + wait >= deadline) {
      log.warn(`${hostOf(target.url)} 第 ${tries} 次 ${why}，剩下的時間不夠再試：${url}`);
      break;
    }
    log.warn(`${hostOf(target.url)} 第 ${tries} 次 ${why}，${fmtDur(wait)} 後重試：${url}`);
    await sleep(wait, options.signal);
  }
  if (last instanceof Response) return last;
  throw last ?? new HttpError(`Request timed out: ${url}`, "TIMEOUT");
}
