/**
 * Browser backend — used by `apps/web`, by the headless-WebKit screenshot
 * harness, and for same-origin bundled assets in every runtime.
 *
 * There is no SQLite here, so ETag revalidation and gzip are delegated to the
 * browser's own HTTP cache: `cache: "default"` lets it send `If-None-Match`
 * and handle the 304, and `Accept-Encoding` is set by the browser itself and
 * is not settable from script. That cache obeys `no-store`, which the map
 * tiles are sent with, so a request with `maxAge` is kept in Cache Storage
 * instead, as the proxy keeps it on desktop.
 */
import { createLogger, fmtBytes, fmtDur } from "@/lib/logger";

import { freshCopy, keep } from "./keptCopies";
import { report, route } from "./regions";
import { HttpResponse, type HttpBackend } from "./types";
import { watchBody } from "./watchBody";
import { aborted, attempt, send } from "./webSend";

const log = createLogger("http");

/** Map tiles, terrain and glyphs: hundreds a pan, so counted, not listed. */
const isMapAsset = (url: string) => /\/api\/v1\/map\/(tiles|terrain)\/|map-assets\//.test(url);

const MAP_SUMMARY_MS = 60_000;
const mapStats = { n: 0, kept: 0, failed: 0, bytes: 0, since: performance.now() };

/** One map asset, and a line for the minute's worth once a minute has passed. */
function countMapAsset(kept: boolean, ok: boolean, bytes: number): void {
  mapStats.n++;
  if (kept) mapStats.kept++;
  if (!ok) mapStats.failed++;
  mapStats.bytes += bytes;
  const now = performance.now();
  if (now - mapStats.since < MAP_SUMMARY_MS) return;
  log.debug(
    `地圖圖資 ${fmtDur(now - mapStats.since)} 內 ${mapStats.n} 個（本機副本 ${mapStats.kept}，失敗 ${mapStats.failed}，${fmtBytes(mapStats.bytes)}）`,
  );
  Object.assign(mapStats, { n: 0, kept: 0, failed: 0, bytes: 0, since: now });
}

export const webBackend: HttpBackend = {
  async request(url, options) {
    const started = performance.now();
    const method = options.method ?? "GET";
    const mapAsset = isMapAsset(url);
    const kept = options.maxAge ? await freshCopy(url, options.maxAge) : null;
    let res: Response;
    try {
      res = kept ?? (await send(url, options));
    } catch (err) {
      if (mapAsset) countMapAsset(false, false, 0);
      else if (!aborted(err)) log.warn(`${method} ${url} 失敗（${fmtDur(performance.now() - started)}）：${err instanceof Error ? err.message : String(err)}`);
      throw err;
    }
    if (!kept && options.maxAge && res.status === 200) void keep(url, res.clone());
    const bytes = new Uint8Array(await res.arrayBuffer());
    if (mapAsset) countMapAsset(!!kept, res.ok, bytes.length);
    else {
      const line = `${method} ${url} → ${res.status}（${fmtDur(performance.now() - started)}，${fmtBytes(bytes.length)}${kept ? "，本機副本" : ""}）`;
      if (res.ok || res.status === 304) log.debug(line);
      else log.warn(line);
    }
    return new HttpResponse(
      {
        status: res.status,
        ok: res.ok,
        url: res.url || url,
        headers: Object.fromEntries(res.headers),
        // A kept copy is ours to know about. The browser cache is opaque: it
        // may well have served the rest from disk, but it never says so.
        fromCache: !!kept,
        stale: false,
      },
      bytes,
    );
  },

  async stream(url, options) {
    const r = route(url);
    const res = await attempt(r, { ...options, store: false, timeout: undefined });
    const target = r.target;
    return target ? watchBody(res, () => report(target, false), options.signal) : res;
  },
};
