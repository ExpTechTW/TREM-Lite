/**
 * What enters, changes and leaves the lists of things in force, and the event
 * each step sends. The clock, the event bus and the shared state are stubbed.
 */
import { beforeEach, describe, expect, mock, test } from "bun:test";

import type { EewData } from "../src/lib/types";

const T0 = 1_790_000_000_000;
let clock = T0;
let sent: { type: string; data: { id: unknown; serial?: number } }[] = [];
let logs: string[] = [];
const variable = {
  play_mode: 0,
  data: { eew: [] as EewData[], intensity: [] as unknown[], lpgm: [] as unknown[] },
  cache: { eew_last: {} as Record<string, unknown>, intensity_last: {} as Record<string, unknown> },
};

mock.module("@/lib/ntp", () => ({ now: () => clock, realNow: () => clock, adoptServerTime: () => {} }));
mock.module("@/lib/variable", () => ({ variable }));
mock.module("@/lib/events", () => ({
  events: { emit: (type: string, ans: { data: { id: unknown; serial?: number } }) => void sent.push({ type, data: ans.data }) },
}));
mock.module("@/lib/logger", () => {
  const put = (...a: unknown[]) => void logs.push(a.map(String).join(" "));
  return { createLogger: () => ({ debug: put, info: put, warn: put, error: put }), fmtDur: String, fmtBytes: String };
});

const { processEew } = await import("../src/features/data/eewLifecycle");
const { areaChanged, processIntensity } = await import("../src/features/data/intensityLifecycle");
const { processLpgm } = await import("../src/features/data/lpgmLifecycle");

beforeEach(() => {
  clock = T0;
  sent = [];
  logs = [];
  variable.play_mode = 0;
  variable.data = { eew: [], intensity: [], lpgm: [] };
  variable.cache = { eew_last: {}, intensity_last: {} };
});

/** What was sent since the last call, as `type id#serial`. */
const events = () => sent.splice(0).map((e) => `${e.type} ${e.data.id}${e.data.serial ? `#${e.data.serial}` : ""}`);

const eew = (over: Partial<EewData> = {}, time = T0 - 10_000): EewData => ({
  id: "1",
  author: "cwa",
  serial: 1,
  status: 0,
  time: time + 5000,
  eq: { lat: 23, lon: 121, depth: 10, mag: 5, max: 4, loc: "花蓮縣近海", time },
  ...over,
});

describe("EEWs", () => {
  test("released once, updated by a newer serial only", () => {
    processEew([eew()]);
    processEew([eew()]);
    processEew([eew({ serial: 3 })]);
    processEew([eew({ serial: 2 })]);
    expect(events()).toEqual(["EewRelease 1#1", "EewUpdate 1#3"]);
    expect(variable.data.eew.map((e) => e.serial)).toEqual([3]);
  });

  test("the serial it is first seen with counts as taken", () => {
    processEew([eew({ serial: 3 })]);
    processEew([eew({ serial: 3 })]);
    expect(events()).toEqual(["EewRelease 1#3"]);
  });

  test("another agency's is not shown", () => {
    processEew([eew({ author: "jma" })]);
    expect(events()).toEqual([]);
    expect(logs[0]).toContain("只顯示 cwa");
  });

  test("an update that raises it to an alert says so once", () => {
    processEew([eew()]);
    processEew([eew({ serial: 2, status: 1 })]);
    processEew([eew({ serial: 3, status: 1 })]);
    expect(events()).toEqual(["EewRelease 1#1", "EewUpdate 1#2", "EewAlert 1#2", "EewUpdate 1#3"]);
  });

  test("a cancelled one ends 60 s after the cancellation", () => {
    processEew([eew()]);
    processEew([eew({ serial: 2, status: 3 })]);
    expect(events()).toEqual(["EewRelease 1#1", "EewUpdate 1#2", "EewCancel 1#2"]);
    clock += 60_000;
    processEew([]);
    expect(events()).toEqual([]);
    clock += 1;
    processEew([]);
    expect(events()).toEqual(["EewEnd 1#2"]);
    expect(variable.data.eew).toEqual([]);
  });

  test("ends 240 s after its shake, and the same serial does not bring it back", () => {
    processEew([eew()]);
    events();
    clock = T0 - 10_000 + 240_001;
    processEew([eew()]);
    expect(events()).toEqual(["EewEnd 1#1"]);
    expect(variable.data.eew).toEqual([]);
  });

  test("ended here, a newer serial shows it again", () => {
    processEew([eew({ status: 3 })]);
    processEew([]);
    expect(events()).toEqual(["EewRelease 1#1", "EewEnd 1#1"]);
    processEew([eew({ serial: 2, status: 1 })]);
    expect(events()).toEqual(["EewUpdate 1#2", "EewAlert 1#2"]);
    expect(variable.data.eew).toHaveLength(1);
  });

  test("a current one that looks old means a wrong clock, and is said so while live", () => {
    clock = T0 + 600_000;
    processEew([eew()]);
    expect(logs[0]).toContain("時鐘可能不準");
    variable.play_mode = 2;
    processEew([eew()]);
    expect(logs[1]).toContain("發震超過 240 秒");
    expect(events()).toEqual([]);
  });

  test("no list only ages the ones here", () => {
    processEew([eew()]);
    processEew(undefined);
    processEew(null);
    expect(events()).toEqual(["EewRelease 1#1"]);
  });
});

describe("shake reports", () => {
  const shake = (serial: number, area: Record<string, number[]>, id = T0 - 20_000) => ({ id, serial, max: 3, area });

  test("released, then updated only when the area changes", () => {
    processIntensity([shake(1, { 3: [260] })]);
    processIntensity([shake(2, { 3: [260] })]);
    processIntensity([shake(2, { 4: [260] })]); // serial 2 was taken above
    processIntensity([shake(3, { 4: [260] })]);
    const id = T0 - 20_000;
    expect(events()).toEqual([`IntensityRelease ${id}#1`, `IntensityUpdate ${id}#3`]);
  });

  test("ends 600 s after its shake", () => {
    processIntensity([shake(1, { 3: [260] })]);
    events();
    clock = T0 - 20_000 + 600_001;
    processIntensity([]);
    expect(events()).toEqual([`IntensityEnd ${T0 - 20_000}#1`]);
    expect(variable.data.intensity).toEqual([]);
    processIntensity([shake(2, { 4: [260] })]);
    expect(events()).toEqual([]);
  });

  test("areaChanged ignores the order of the towns", () => {
    expect(areaChanged({ 1: [1, 2] }, { 1: [2, 1] })).toBe(false);
    expect(areaChanged({ 1: [1, 2] }, { 1: [1] })).toBe(true);
    expect(areaChanged({ 1: [1] }, { 2: [1] })).toBe(true);
    expect(areaChanged({ 1: [1] }, undefined)).toBe(true);
  });
});

test("a long-period report is released once, by its numeric id, and drops after 600 s", () => {
  const list = [{ id: 1, lpgm: 2 }];
  processLpgm([{ id: "77", time: 1, list }]);
  processLpgm([{ id: 77, time: 1, list }, { id: 0, time: 1, list }]);
  expect(events()).toEqual(["LpgmRelease 77"]);
  expect(variable.data.lpgm).toEqual([{ id: 77, time: T0, list }]);
  clock += 600_001;
  processLpgm([]);
  expect(variable.data.lpgm).toEqual([]);
  expect(events()).toEqual([]);
});
