/** A file replay's frames, and how the data loop slows for an archive that does not answer. */
import { afterAll, expect, spyOn, test } from "bun:test";

import { framesIn } from "../src/features/data/fileReplay";
import { LoopPace } from "../src/features/data/loopPace";

test("frames are the files named by a time, oldest first", () => {
  expect(framesIn(["2000.json", "notes.txt", "1000.json", "0.json", "12a.json", "99999999999999999999.json", "300.json.bak"])).toEqual([
    { name: "1000.json", time: 1000 },
    { name: "2000.json", time: 2000 },
  ]);
});

let clock = 0;
const perf = spyOn(performance, "now").mockImplementation(() => clock);
afterAll(() => void perf.mockRestore());

test("the loop slows step by step while nothing comes, and eases back", () => {
  const pace = new LoopPace();
  const poll = (got: boolean) => {
    clock += 2000;
    return [pace.record(got), pace.interval];
  };
  clock += 1999;
  expect([pace.record(false), pace.interval]).toEqual([true, 1000]); // too soon to judge
  clock -= 1999;
  expect(poll(false)).toEqual([false, 1500]);
  expect(poll(false)).toEqual([false, 2500]);
  expect(poll(false)).toEqual([false, 4000]);
  expect(poll(true)).toEqual([true, 3000]);
  expect(poll(true)).toEqual([true, 2500]);
  for (let i = 0; i < 5; i++) poll(true);
  expect(pace.interval).toBe(1000);
  for (let i = 0; i < 20; i++) poll(false);
  expect(pace.interval).toBe(10_000);
});
