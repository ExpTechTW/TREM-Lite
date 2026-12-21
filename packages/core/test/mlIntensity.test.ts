import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, test } from "bun:test";

import { features, level, loadModel, MODEL_SHA256, N_FEAT, pgaClass, pgvClass, predict } from "../src/domain/mlIntensity";

const ONNX = readFileSync(join(import.meta.dir, "../static/models/intensity_ml_v2.onnx"));
/** The reference shared with the desktop evaluator (ml_intensity_golden.py). */
const GOLDEN = JSON.parse(
  readFileSync(join(import.meta.dir, "../../../apps/desktop/src-tauri/testdata/ml_intensity_golden.json"), "utf8"),
) as {
  cases: {
    mag: number;
    depth: number;
    ev_lat: number;
    ev_lon: number;
    t_lat: number;
    t_lon: number;
    features: number[];
    pga: number;
    pgv: number;
    level: number;
  }[];
};

const bits = (x: number) => new Uint32Array(new Float32Array([x]).buffer)[0];

describe("intensity model (ML v2)", () => {
  const model = loadModel(new Uint8Array(ONNX));

  test("the file in static/models is the pinned one", () => {
    expect(createHash("sha256").update(ONNX).digest("hex")).toBe(MODEL_SHA256);
  });

  test("bit-identical to the reference on its input rows", () => {
    const n = GOLDEN.cases.length;
    const rows = new Float32Array(n * N_FEAT);
    GOLDEN.cases.forEach((c, i) => rows.set(c.features, i * N_FEAT));
    const { pga, pgv } = predict(model, rows, n);
    GOLDEN.cases.forEach((c, i) => {
      expect([i, bits(pga[i]), bits(pgv[i])]).toEqual([i, bits(c.pga), bits(c.pgv)]);
      // The reference grades by the higher of the two classes, not by CWA's rule
      // level() uses: it holds the bounds.
      expect([i, Math.max(pgaClass(pga[i]), pgvClass(pgv[i]))]).toEqual([i, c.level]);
    });
  });

  test("features from the event parameters give the reference levels", () => {
    const row = new Float32Array(N_FEAT);
    let off = 0;
    for (const c of GOLDEN.cases) {
      features(row, 0, c.mag, c.depth, c.ev_lat, c.ev_lon, c.t_lat, c.t_lon);
      const { pga, pgv } = predict(model, row, 1);
      if (Math.max(pgaClass(pga[0]), pgvClass(pgv[0])) !== c.level) off++;
    }
    expect(off).toBe(0);
  });

  test("levels follow CWA's rule: PGA below 5弱, then PGV, never below 4", () => {
    const cases: [number, number, number][] = [
      [0.79, 0.69, 0],
      [0.8, 0, 1],
      [2.5, 50, 2], // below 5弱 PGV is not read
      [79.9, 100, 4],
      [80, 1, 4], // PGV that low still gives 4
      [80, 14.9, 4],
      [80, 15, 5],
      [900, 29.9, 5], // PGA at 7 does not lift it
      [139, 49.9, 6],
      [300, 79.9, 7],
      [300, 80, 8],
      [300, 140, 9],
      [NaN, 50, 0], // NaN reaches no bound
      [100, NaN, 4],
    ];
    for (const [pga, pgv, want] of cases) expect([pga, pgv, level(pga, pgv)]).toEqual([pga, pgv, want]);
  });
});
