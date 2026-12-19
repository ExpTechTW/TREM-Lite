"""Regenerate ml_intensity_golden.json for the intensity model (ML v2).

src/ml_intensity.rs executes packages/core/static/models/intensity_ml_v2.onnx
natively. This records the reference answer for the same inputs, so the Rust
tests hold the port to a reference rather than to itself.

The reference is onnxruntime wherever onnxruntime is reproducible, and the
exactly rounded float32 result where it is not:

  - the tree ensembles and Exp come from onnxruntime itself on one thread (its
    tree sum in tree order, its MLAS Exp kernel);
  - Gather, Mul, Add, Sub, Min and Max are single IEEE float32 operations, so
    numpy float32 gives the same bits onnxruntime does;
  - Log is float32(log(float64(x))), the correctly rounded float32 logarithm.
    onnxruntime's Log is Eigen's: a vectorised polynomial for whole SIMD
    packets and std::log for the tail, so its last bit depends on the batch
    size, the CPU and whether the build uses FMA. Within 1 ulp of this.

The script reports how far onnxruntime's own answer is from the reference.
Only needed when the model file changes:

    pip install onnxruntime onnx numpy
    python apps/desktop/src-tauri/testdata/ml_intensity_golden.py
"""

import json
import math
import os
import random
import sys

import numpy as np
import onnx
import onnxruntime as ort
from onnx import helper, numpy_helper

HERE = os.path.dirname(os.path.abspath(__file__))
CORE = os.path.join(HERE, "..", "..", "..", "..", "packages", "core")
MODEL = os.path.join(CORE, "static", "models", "intensity_ml_v2.onnx")
REGION = os.path.join(CORE, "src", "data", "region.json")
OUT = os.path.join(HERE, "ml_intensity_golden.json")


def session(model):
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 1  # fixed summation order, reproducible output
    return ort.InferenceSession(model.SerializeToString(), opts, providers=["CPUExecutionProvider"])


class Reference:
    """The graph node by node: trees and Exp through onnxruntime, the rest in
    exactly rounded float32."""

    def __init__(self, path):
        self.model = onnx.load(path)
        g = self.model.graph
        self.inits = {t.name: numpy_helper.to_array(t) for t in g.initializer}
        trees = [n for n in g.node if n.op_type == "TreeEnsembleRegressor"]
        tg = helper.make_graph(trees, "trees", [g.input[0]],
                               [helper.make_tensor_value_info(n.output[0], onnx.TensorProto.FLOAT, None) for n in trees])
        self.trees = session(helper.make_model(tg, opset_imports=self.model.opset_import, ir_version=self.model.ir_version))
        x = helper.make_tensor_value_info("x", onnx.TensorProto.FLOAT, [None])
        y = helper.make_tensor_value_info("y", onnx.TensorProto.FLOAT, [None])
        eg = helper.make_graph([helper.make_node("Exp", ["x"], ["y"])], "exp", [x], [y])
        self.exp = session(helper.make_model(eg, opset_imports=[helper.make_opsetid("", 13)], ir_version=8))
        self.whole = session(self.model)

    def run(self, X):
        X = np.asarray(X, np.float32)
        n = len(X)
        v = dict(zip([o.name for o in self.trees.get_outputs()],
                     [o.reshape(n) for o in self.trees.run(None, {"features": X})]))
        arg = lambda name: v[name] if name in v else np.float32(self.inits[name].reshape(()))
        exp = lambda a: self.exp.run(None, {"x": np.ascontiguousarray(a, np.float32)})[0]
        log = lambda a: np.array([math.log(float(t)) if t > 0 else (-math.inf if t == 0 else math.nan) for t in a], np.float32)
        with np.errstate(all="ignore"):  # inf / NaN rows propagate as in onnxruntime
            self._ops(X, v, arg, exp, log)
        return v["PGA"], v["PGV"]

    def _ops(self, X, v, arg, exp, log):
        n = len(X)
        for nd in self.model.graph.node:
            o, i = nd.output[0], nd.input
            if nd.op_type == "TreeEnsembleRegressor":
                continue
            if nd.op_type == "Gather":
                v[o] = X[:, int(self.inits[i[1]].reshape(-1)[0])].copy()
            elif nd.op_type in ("Mul", "Add", "Sub", "Min", "Max"):
                a, b = np.broadcast_arrays(np.float32(arg(i[0])), np.float32(arg(i[1])))
                f = {"Mul": np.multiply, "Add": np.add, "Sub": np.subtract, "Min": np.minimum, "Max": np.maximum}[nd.op_type]
                v[o] = f(a, b, dtype=np.float32).reshape(n)
            elif nd.op_type == "Exp":
                v[o] = exp(v[i[0]])
            elif nd.op_type == "Log":
                v[o] = log(v[i[0]])
            elif nd.op_type == "Identity":
                v[o] = v[i[0]].copy()
            else:
                raise SystemExit(f"op {nd.op_type} has no reference")

    def ort(self, X):
        return [o.ravel() for o in self.whole.run(None, {"features": np.asarray(X, np.float32)})]


def ulps(a, b):
    ia = np.asarray(a, np.float32).view(np.int32).astype(np.int64)
    ib = np.asarray(b, np.float32).view(np.int32).astype(np.int64)
    return np.abs(ia - ib)


PGA_B = [0.8, 2.5, 8, 25, 80, 140, 250, 440, 800]
PGV_B = [0.2, 0.7, 1.9, 5.7, 15, 30, 50, 80, 140]


# Feature row exactly as cwa-eew-web's featRow builds it.
def features(M, depth, ev_lat, ev_lon, t_lat, t_lon):
    p1, p2 = math.radians(ev_lat), math.radians(t_lat)
    dl = math.radians(t_lon - ev_lon)
    a = math.sin((p2 - p1) / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl / 2) ** 2
    dist = 2 * 6371.0 * math.asin(math.sqrt(a))
    lnR = math.log(max(math.hypot(dist, depth), 3.0))
    az = math.atan2(math.sin(dl) * math.cos(p2),
                    math.cos(p1) * math.sin(p2) - math.sin(p1) * math.cos(p2) * math.cos(dl))
    return [M, depth, dist, lnR, ev_lat, ev_lon, t_lat, t_lon, math.sin(az), math.cos(az)]


def level(pga, pgv):
    cls = lambda v, b: sum(1 for x in b if float(v) >= x)
    return max(cls(pga, PGA_B), cls(pgv, PGV_B))


def main():
    ref = Reference(MODEL)
    worst = [0, 0, 0]  # max ulp from onnxruntime, rows that differ, rows

    def run(X):
        pga, pgv = ref.run(X)
        oa, ov = ref.ort(X)
        d = np.maximum(ulps(pga, oa), ulps(pgv, ov))
        worst[0], worst[1], worst[2] = max(worst[0], int(d.max())), worst[1] + int((d > 0).sum()), worst[2] + len(d)
        return pga, pgv

    region = json.load(open(REGION, encoding="utf-8"))
    towns = sorted((t["code"], t["lat"], t["lon"]) for c in region.values() for t in c.values())

    # Random events around Taiwan, from barely felt to beyond the training
    # range, against town reference points and arbitrary points alike.
    rnd = random.Random(20260928)
    params = [(7.2, 30, 23.77, 121.67, 25.03, 121.56),  # model card: Taipei
              (7.2, 30, 23.77, 121.67, 23.87, 121.51)]  # model card: Shoufeng
    while len(params) < 600:
        M = round(rnd.uniform(2.5, 8.0), 1)
        depth = rnd.choice([5, 10, 15, 20, 30, 50, 80, 120, 150])
        ev = (round(rnd.uniform(21.5, 25.8), 2), round(rnd.uniform(119.5, 122.8), 2))
        if rnd.random() < 0.7:
            _, t_lat, t_lon = rnd.choice(towns)
        else:
            t_lat, t_lon = round(rnd.uniform(21.9, 25.3), 3), round(rnd.uniform(120.0, 122.0), 3)
        params.append((M, depth, *ev, t_lat, t_lon))
    X = np.array([features(*p) for p in params], np.float32)
    pga, pgv = run(X)
    cases = [{
        "mag": p[0], "depth": p[1], "ev_lat": p[2], "ev_lon": p[3], "t_lat": p[4], "t_lon": p[5],
        "features": [float(v) for v in x],
        "pga": float(a), "pgv": float(v), "level": level(a, v),
    } for p, x, a, v in zip(params, X, pga, pgv)]

    # Whole town tables, so the per-town map is pinned as well as the maximum.
    fields = []
    for lat, lon, M, depth in [(24.32, 121.8, 4.5, 10), (23.77, 121.67, 7.2, 30), (22.9, 120.3, 5.6, 15)]:
        Xf = np.array([features(M, depth, lat, lon, t_lat, t_lon) for _, t_lat, t_lon in towns], np.float32)
        fa, fv = run(Xf)
        fields.append({"lat": lat, "lon": lon, "mag": M, "depth": depth,
                       "levels": {str(c): level(a, v) for (c, _, _), a, v in zip(towns, fa, fv)}})

    with open(OUT, "w", encoding="utf-8") as f:
        json.dump({"onnxruntime": ort.__version__, "log": "float32(log(float64(x)))",
                   "cases": cases, "fields": fields}, f, separators=(",", ":"))
    print(f"wrote {OUT}: {len(cases)} cases, {len(fields)} fields")
    print(f"onnxruntime {ort.__version__} itself: {worst[1]} of {worst[2]} rows differ, by at most {worst[0]} ulp")
    sys.stdout.flush()
    sys.stdout.flush()
    os._exit(0)  # onnxruntime can abort in its own teardown on macOS


if __name__ == "__main__":
    main()
