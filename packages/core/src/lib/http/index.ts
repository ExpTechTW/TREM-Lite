/**
 * The app's single HTTP entry point. **Nothing outside this directory may call
 * `fetch` or `XMLHttpRequest` directly** — the
 * ESLint config in `packages/core/eslint.config.js` enforces that, so any new
 * network code has to come through here.
 *
 * What the layer guarantees:
 *
 * * a regional node picked and health-checked for every request (regions.ts),
 *   and another one, or a wait, after a failure (webSend.ts);
 * * the browser's own HTTP cache, or Cache Storage for a request with `maxAge`
 *   (keptCopies.ts).
 *
 * Callers write ExpTech's DNS-balanced names (see `@/lib/endpoints`); what goes
 * on the wire is always one region's node, retried once on the next healthy
 * node when it gives no answer or a 5xx.
 *
 * Two shapes of request exist:
 *
 * * {@link http.request} / {@link http.json} — buffered,
 *   cached by default.
 * * {@link http.stream} — long-lived SSE, never cached. A cache has nothing to
 *   offer an endless stream, but the call still routes through this layer so
 *   there is exactly one place that knows how the app reaches the network.
 */
import { webBackend } from "./webBackend";
import { HttpError, type HttpResponse, type HttpOptions } from "./types";

export const http = {
  /** Buffered request. Throws {@link HttpError} on timeout/network failure. */
  request(url: string, options: HttpOptions = {}): Promise<HttpResponse> {
    return webBackend.request(url, options);
  },

  /** Buffered request parsed as JSON. Returns `null` on any failure. */
  async json<T>(url: string, options: HttpOptions = {}): Promise<T | null> {
    try {
      const res = await webBackend.request(url, options);
      if (!res.ok) return null;
      return await res.json<T>();
    } catch {
      return null;
    }
  },

  /**
   * Long-lived response for SSE. Never cached, no timeout — the caller owns
   * the lifetime through `options.signal`.
   */
  stream(url: string, options: HttpOptions = {}): Promise<Response> {
    return webBackend.stream(url, { ...options, store: false });
  },

  /**
   * Same-origin asset bundled by Vite (`@/data/*.bin?url`). It stays
   * inside this layer so the "no bare fetch" rule holds everywhere.
   */
  async asset(url: string): Promise<Uint8Array> {
    const res = await webBackend.request(url, {});
    if (!res.ok) throw new HttpError(`HTTP ${res.status}: ${url}`, "NETWORK_ERROR");
    return res.bytes;
  },
};
