/** The browser's request: tried again, on another node, or given up. `fetch` is stubbed. */
import { afterAll, beforeEach, expect, mock, test } from "bun:test";

const logs: string[] = [];
mock.module("@/lib/logger", () => {
  const put = (...a: unknown[]) => void logs.push(a.map(String).join(" "));
  return { createLogger: () => ({ debug: put, info: put, warn: put, error: put }), fmtDur: (ms: number) => `${ms}ms`, fmtBytes: String };
});

const real = { fetch: globalThis.fetch, setInterval: globalThis.setInterval };
// No probe may outlive this file: the later ones would reach the real nodes.
globalThis.setInterval = (() => 0) as unknown as typeof setInterval;
let asked: string[] = [];
let answer: (url: URL) => Response | Error = () => new Response("ok");
globalThis.fetch = ((input: string, init: RequestInit) => {
  const url = new URL(input);
  // The node probes start with the first routed request; they are not what is tested.
  if (init.method === "HEAD" || url.pathname === "/api/v2/eq/eew") return Promise.resolve(new Response("ok"));
  asked.push(url.host);
  const a = answer(url);
  return a instanceof Error ? Promise.reject(a) : Promise.resolve(a);
}) as typeof fetch;
afterAll(() => void Object.assign(globalThis, real));

const { send } = await import("../src/lib/http/webSend");

beforeEach(() => {
  asked = [];
  logs.length = 0;
});

const PLAIN = "https://plain.example.test/x";

test("an answer below 500 is taken at once", async () => {
  answer = () => new Response("", { status: 404 });
  expect((await send(PLAIN, {})).status).toBe(404);
  expect(asked).toHaveLength(1);
});

test("a 5xx is tried three times, and the last answer handed over", async () => {
  answer = () => new Response("", { status: 503 });
  expect((await send(PLAIN, {})).status).toBe(503);
  expect(asked).toHaveLength(3);
  expect(logs.at(-1)).toContain("第 3 次仍然 HTTP 503，放棄");
});

test("a Retry-After past the caller's timeout is not waited for", async () => {
  answer = () => new Response("", { status: 429, headers: { "retry-after": "30" } });
  expect((await send(PLAIN, { timeout: 2000 })).status).toBe(429);
  expect(asked).toHaveLength(1);
  expect(logs.at(-1)).toContain("剩下的時間不夠再試");
});

test("a failure without an answer is thrown as a network error", async () => {
  answer = () => new TypeError("down");
  const e = await send(PLAIN, { timeout: 100 }).catch((x) => x);
  expect([e.name, e.type]).toEqual(["HttpError", "NETWORK_ERROR"]);
});

test("an abort ends the wait before the next try", async () => {
  answer = () => new Response("", { status: 503 });
  const caller = new AbortController();
  setTimeout(() => caller.abort(), 20);
  const e = await send(PLAIN, { signal: caller.signal }).catch((x) => x);
  expect(e.type).toBe("ABORTED");
  expect(asked).toHaveLength(1);
});

test("a balanced name goes to one region, and to the other when that one fails", async () => {
  answer = (url) => new Response("", { status: url.host.includes("tnn1") ? 502 : 200 });
  expect((await send("https://api.core.exptech.dev/api/v2/eq/report", {})).status).toBe(200);
  expect(asked).toEqual(["api.core-tnn1.exptech.dev", "api.core-tyo1.exptech.dev"]);
});
