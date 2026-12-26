/**
 * The ExpTech services, by their DNS-balanced names — the only names the app
 * writes, and never the ones contacted. The HTTP layer sends each request to a
 * healthy regional node of the same service instead: the Rust proxy on
 * desktop (`apps/desktop/src-tauri/src/http/endpoints.rs`), `lib/http/regions.ts`
 * on the web. Letting DNS pick the region per lookup is what once caused the
 * "phantom drift" between two regions' report sets.
 */
export const HOST = {
  /**
   * The realtime API. (Its host was once a setting, 設定 → API 代理網域; the
   * regional failover made it redundant, and any host outside ExpTech's broke
   * the realtime data, the proxy only speaking to ExpTech.)
   */
  lbApi: "api.lb.exptech.dev",
  lbStatic: "static.lb.exptech.dev",
  coreApi: "api.core.exptech.dev",
  coreStatic: "static.core.exptech.dev",
} as const;

/**
 * The one server contacted by its own name, for the data of the older station
 * network, which nothing else has: api-2 and the lb/core nodes answer 404 for
 * its station list, the core nodes 401 for the lpgm archive.
 */
export const API_1 = "api-1.exptech.dev";
