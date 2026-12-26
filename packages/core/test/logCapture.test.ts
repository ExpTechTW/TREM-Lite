/** Errors caught for the log: a repeat is counted, a burst is cut off. */
import { afterAll, expect, mock, spyOn, test } from "bun:test";

const written: string[] = [];
mock.module("../src/lib/logger/writeLog", () => ({
  writeLog: (_level: string, _scope: string, args: unknown[]) => void written.push(args.join(" ")),
  describe: String,
  rawConsole: { log: () => {}, warn: () => {}, error: () => {} },
}));

let clock = 1000;
const perf = spyOn(performance, "now").mockImplementation(() => clock);
afterAll(() => void perf.mockRestore());

const { reactRootErrorHandlers } = await import("../src/lib/logger/capture");
const fail = (message: string) => reactRootErrorHandlers.onCaughtError(message, {});
const seen = () => written.splice(0).map((line) => line.replace("React error boundary 接到錯誤：", ""));

test("the same error again is only counted, and the count written before the next one", () => {
  fail("a");
  fail("a");
  fail("a");
  expect(seen()).toEqual(["a"]);
  fail("b");
  expect(seen()).toEqual(["（上一則又重複了 2 次）", "b"]);
  clock += 5000;
  fail("b");
  expect(seen()).toEqual(["b"]);
});

test("thirty in ten seconds, the rest dropped and counted in the next window", () => {
  clock += 10_000;
  for (let i = 0; i < 35; i++) fail(`e${i}`);
  expect(seen()).toHaveLength(30);
  clock += 10_000;
  fail("after");
  expect(seen()).toEqual(["（限流：前 10 秒丟掉 5 則）", "after"]);
});
