/** The places a list of per-town levels names, strongest first. */
import { search_loc_name } from "@/domain/utils";
import type { RtsTriggerLocation } from "@/lib/variable.ui";

import type { TownLevel } from "./townPeaks";

/** Only the strongest band: all from 4 when there is one, else all from 2, else all. */
export function strongestBand(towns: TownLevel[]): TownLevel[] {
  const max = towns[0].i;
  const floor = max > 3 ? 3 : max > 1 ? 1 : -Infinity;
  return towns.filter((town) => town.i > floor);
}

/** Up to `limit` towns by name; more than that, the strongest level of each city instead. */
export function rankPlaces(towns: TownLevel[], limit = 6): RtsTriggerLocation[] {
  if (towns.length <= limit) {
    return towns.map(({ code, i }) => {
      const place = search_loc_name(code);
      return { i, name: place ? `${place.city}${place.town}` : "" };
    });
  }

  const cities = new Map<string, number>();
  for (const { code, i } of towns) {
    const city = search_loc_name(code)?.city;
    if (city !== undefined && i > (cities.get(city) ?? -Infinity)) cities.set(city, i);
  }
  return [...cities]
    .map(([name, i]) => ({ i, name }))
    .sort((a, b) => b.i - a.i)
    .slice(0, limit);
}
