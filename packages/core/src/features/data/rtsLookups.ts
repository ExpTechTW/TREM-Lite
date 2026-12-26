import { search_loc_name } from "@/domain/utils";
import { boxOf } from "@/features/box/polygons";
import { variable } from "@/lib/variable";

import type { RtsV1Lookups } from "./rtsV1";

/** What readRtsV1 asks of the app: the station list, the boxes and the towns. */
export const lookups: RtsV1Lookups = {
  // The station's own entry, which the reader only reads: no copy of it for
  // each alerting station of each frame.
  station: (id) => variable.station?.[id]?.info.at(-1) || null,
  boxOf,
  townOf: search_loc_name,
};
