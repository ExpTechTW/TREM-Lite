import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, test } from "bun:test";

import { features, level, loadModel, MODEL_SHA256, N_FEAT, predict } from "../src/domain/mlIntensity";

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
      expect([i, level(pga[i], pgv[i])]).toEqual([i, c.level]);
    });
  });

  test("features from the event parameters give the reference levels", () => {
    const row = new Float32Array(N_FEAT);
    let off = 0;
    for (const c of GOLDEN.cases) {
      features(row, 0, c.mag, c.depth, c.ev_lat, c.ev_lon, c.t_lat, c.t_lon);
      const { pga, pgv } = predict(model, row, 1);
      if (level(pga[0], pgv[0]) !== c.level) off++;
    }
    expect(off).toBe(0);
  });
});
