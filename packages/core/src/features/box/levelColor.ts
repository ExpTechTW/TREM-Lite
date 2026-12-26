import type { ExpressionSpecification } from "maplibre-gl";

import { COLOR } from "@/lib/constants";

/** A box's or wavefront's colour by its level `i`: green up to 1, yellow 2–3, red from 4. */
export const LEVEL_COLOR: ExpressionSpecification = [
  "step",
  ["get", "i"],
  COLOR.BOX[0],
  2,
  COLOR.BOX[1],
  4,
  COLOR.BOX[2],
];
