/** Which town a code stands for, and where it is. */
import type { Coord } from "@/lib/types";

import { region } from "./region";

export interface Place extends Coord {
  city: string;
  town: string;
}

/** Built the first time region.bin is ready. */
let placesByCode: Map<number, Place> | null = null;

/** The town with this code, or null — also until region.bin has been read. */
export function townOf(code: number): Readonly<Place> | null {
  if (!placesByCode) {
    const cities = Object.entries(region);
    if (!cities.length) return null;
    placesByCode = new Map();
    for (const [city, towns] of cities) {
      for (const [town, { code, lon, lat }] of Object.entries(towns)) {
        // A code used twice keeps its first town.
        if (!placesByCode.has(code)) placesByCode.set(code, { city, town, lon, lat });
      }
    }
  }
  return placesByCode.get(Number(code)) ?? null;
}

/** A town with its city in front, as it is written: 宜蘭縣五結鄉. */
export function placeName({ city, town }: Pick<Place, "city" | "town">): string {
  return city + town;
}
