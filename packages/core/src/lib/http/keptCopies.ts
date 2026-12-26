/**
 * Responses kept in Cache Storage, for a request with `maxAge`. The browser's
 * own cache obeys `no-store`, which the map tiles are sent with; this keeps
 * them all the same, as the proxy does on desktop.
 */
const FRESH_CACHE = "trem-fresh";
/** When a kept copy was stored (ms), on the copy itself. */
const STORED_AT = "x-trem-stored-at";

/** A kept copy of `url` younger than `maxAge`, if there is one. */
export async function freshCopy(url: string, maxAge: number): Promise<Response | null> {
  try {
    const hit = await (await caches.open(FRESH_CACHE)).match(url);
    const age = Date.now() - Number(hit?.headers.get(STORED_AT));
    return hit && age >= 0 && age < maxAge ? hit : null;
  } catch {
    return null; // no Cache Storage (an insecure origin, a private window)
  }
}

/** Keep a response under `url`, stamped with the time. */
export async function keep(url: string, res: Response): Promise<void> {
  try {
    const headers = new Headers(res.headers);
    headers.set(STORED_AT, String(Date.now()));
    const copy = new Response(await res.arrayBuffer(), { status: res.status, headers });
    await (await caches.open(FRESH_CACHE)).put(url, copy);
  } catch {
    /* not kept: fetched again next time */
  }
}
