import { useEffect, useMemo, useState } from "react";

import { region, regionReady } from "@/domain/region";
import { search_loc_name } from "@/domain/utils";
import { STATION_CACHE_KEY } from "@/features/data/resource";
import type { Station } from "@/lib/types";

export interface TownStations {
  town: string;
  ids: string[];
}

export interface CityStations {
  city: string;
  towns: TownStations[];
}

/**
 * The stations to choose from, by city and town. The list is the one the main
 * window keeps, read once as the settings open; empty until the region table
 * has loaded, or when no list was kept yet.
 */
export function useStationTree(chosen: string): CityStations[] {
  const [stations] = useState(loadCachedStations);
  const [regionLoaded, setRegionLoaded] = useState(false);
  useEffect(() => {
    void regionReady.then(() => setRegionLoaded(true));
  }, []);
  return useMemo(() => (regionLoaded ? stationsByPlace(stations, chosen) : []), [stations, chosen, regionLoaded]);
}

/** The city and town a station is listed under, with the stations beside it. */
export function townOf(tree: CityStations[], id: string): (TownStations & { city: string }) | null {
  for (const { city, towns } of tree) {
    const town = towns.find((t) => t.ids.includes(id));
    if (town) return { city, ...town };
  }
  return null;
}

function loadCachedStations(): Record<string, Station> {
  try {
    const cached = localStorage.getItem(STATION_CACHE_KEY);
    return cached ? (JSON.parse(cached) as Record<string, Station>) : {};
  } catch {
    return {};
  }
}

/**
 * In the region table's order (north to south). Only those the server takes
 * data from (`work`): a station out of service would show nothing. The one
 * chosen is listed even so.
 */
function stationsByPlace(stations: Record<string, Station>, chosen: string): CityStations[] {
  const byTown = new Map<string, string[]>();
  for (const [id, s] of Object.entries(stations)) {
    if (s.work === false && id !== chosen) continue;
    const code = s.info.at(-1)?.code;
    const place = code ? search_loc_name(code) : null;
    if (!place) continue;
    const key = `${place.city}|${place.town}`;
    const ids = byTown.get(key);
    if (ids) ids.push(id);
    else byTown.set(key, [id]);
  }
  return Object.keys(region).flatMap((city) => {
    const towns = Object.keys(region[city]).flatMap((town) => {
      const ids = byTown.get(`${city}|${town}`);
      return ids ? [{ town, ids: ids.sort() }] : [];
    });
    return towns.length ? [{ city, towns }] : [];
  });
}
