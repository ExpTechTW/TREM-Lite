//! The stations to choose from in the settings, by city and town.

use std::collections::HashMap;

use crate::core::geo;
use crate::core::types::Stations;

pub struct TownStations {
    pub town: &'static str,
    pub ids: Vec<String>,
}

pub struct CityStations {
    pub city: &'static str,
    pub towns: Vec<TownStations>,
}

/// In the region table's order (north to south). Only those the server takes
/// data from (`work`): a station out of service would show nothing. The one
/// chosen is listed even so.
pub fn by_place(stations: &Stations, chosen: &str) -> Vec<CityStations> {
    let mut by_town = HashMap::<(&str, &str), Vec<String>>::new();
    for (id, station) in stations {
        if station.work == Some(false) && id != chosen {
            continue;
        }
        let place = station.at().and_then(|at| geo::town_of(at.code));
        if let Some(place) = place {
            let ids = by_town.entry((place.city, place.town)).or_default();
            ids.push(id.clone());
        }
    }
    let towns_of = |city: &geo::City| {
        let towns = city.towns.iter().filter_map(|town| {
            let mut ids = by_town.get(&(city.name, town.name))?.clone();
            ids.sort();
            Some(TownStations {
                town: town.name,
                ids,
            })
        });
        towns.collect::<Vec<_>>()
    };
    geo::cities()
        .iter()
        .map(|city| CityStations {
            city: city.name,
            towns: towns_of(city),
        })
        .filter(|city| !city.towns.is_empty())
        .collect()
}

/// Where a station is listed: its city and its town within it.
pub fn listed_under(tree: &[CityStations], id: &str) -> Option<(usize, usize)> {
    tree.iter().enumerate().find_map(|(c, city)| {
        let in_town = |t: &TownStations| t.ids.iter().any(|i| i == id);
        Some((c, city.towns.iter().position(in_town)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{Station, StationInfo};

    fn station(code: u32, work: bool) -> Station {
        Station {
            info: vec![StationInfo {
                code,
                ..Default::default()
            }],
            work: Some(work),
            ..Default::default()
        }
    }

    #[test]
    fn by_city_and_town() {
        let cities = geo::cities();
        let (first, second) = (&cities[0], &cities[1]);
        let (a, b) = (first.towns[0].code, second.towns[1].code);
        let stations = Stations::from([
            ("2".into(), station(a, true)),
            ("1".into(), station(a, true)),
            ("off".into(), station(b, false)),
            ("nowhere".into(), station(0, true)),
        ]);

        let tree = by_place(&stations, "1");
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].city, first.name);
        assert_eq!(tree[0].towns[0].ids, ["1", "2"]);
        assert_eq!(listed_under(&tree, "2"), Some((0, 0)));
        assert_eq!(listed_under(&tree, "off"), None);

        // The one chosen, even out of service.
        let tree = by_place(&stations, "off");
        assert_eq!(listed_under(&tree, "off"), Some((1, 0)));
        assert_eq!(tree[1].towns[0].town, second.towns[1].name);
    }
}
