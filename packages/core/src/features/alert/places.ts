import { search_loc_name } from "@/domain/utils";
import { variable } from "@/lib/variable";

/** The cities these town codes lie in, each once. */
export function citiesOf(codes: number[] = []): string[] {
  return [...new Set(codes.flatMap((code) => search_loc_name(code)?.city ?? []))];
}

/** The city and town of a station of the older network, which the long-period reports name, or null. */
export function legacyStationPlace(id: number): { city: string; town: string } | null {
  const station = variable.legacyStation?.[id]?.info.at(-1);
  return station ? search_loc_name(station.code) : null;
}
