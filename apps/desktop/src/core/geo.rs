//! Places and distances: the towns (region.bin), the detection boxes
//! (box.bin), the waves' travel times (time.bin), and the arithmetic on them.
//! The three files are the web version's own (tool/data/encode-data.mjs).

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Mutex, OnceLock};

use super::types::Coord;

const REGION_BIN: &[u8] = include_bytes!("../../../../packages/core/src/data/region.bin");
const TIME_BIN: &[u8] = include_bytes!("../../../../packages/core/src/data/time.bin");
const BOX_BIN: &[u8] = include_bytes!("../../../../packages/core/src/data/box.bin");

/// Minimal sequential reader (LEB128 varints, LE f64, length-prefixed utf8).
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn varint(&mut self) -> u64 {
        let mut result = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.buf[self.pos];
            self.pos += 1;
            result |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return result;
            }
            shift += 7;
        }
    }

    fn f64(&mut self) -> f64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.buf[self.pos..self.pos + 8]);
        self.pos += 8;
        f64::from_le_bytes(b)
    }

    fn str(&mut self) -> &'a str {
        let len = self.varint() as usize;
        let bytes = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        std::str::from_utf8(bytes).expect("the bundled data is utf8")
    }
}

/// Great-circle distance (km) by the spherical law of cosines.
///
/// The cosine is capped at 1: for two points in the same place it can round to
/// just above, and the arccosine of that is NaN — which the nearest-station
/// searches would then skip, choosing a station farther away. Capped, it is 0.
pub fn distance(lat_a: f64, lon_a: f64, lat_b: f64, lon_b: f64) -> f64 {
    let (la, lb) = (lat_a * PI / 180.0, lat_b * PI / 180.0);
    let d_lon = lon_a * PI / 180.0 - lon_b * PI / 180.0;
    let cos = la.sin() * lb.sin() + la.cos() * lb.cos() * d_lon.cos();
    cos.min(1.0).acos() * 6371.008
}

// ─── towns ──────────────────────────────────────────────────────────────────

pub struct Town {
    pub code: u32,
    pub name: &'static str,
    pub at: Coord,
}

pub struct City {
    pub name: &'static str,
    pub towns: Vec<Town>,
}

/// A town and the city it is in.
#[derive(Clone, Copy)]
pub struct Place {
    pub city: &'static str,
    pub town: &'static str,
    pub at: Coord,
}

impl Place {
    /// As it is written: 宜蘭縣五結鄉.
    pub fn name(&self) -> String {
        format!("{}{}", self.city, self.town)
    }
}

/// Every city with its towns, in the file's order.
pub fn cities() -> &'static [City] {
    static CITIES: OnceLock<Vec<City>> = OnceLock::new();
    CITIES.get_or_init(|| {
        let mut r = Reader::new(REGION_BIN);
        r.varint(); // version
        let count = r.varint();
        (0..count)
            .map(|_| {
                let name = r.str();
                let towns = r.varint();
                let towns = (0..towns)
                    .map(|_| {
                        let name = r.str();
                        let code = r.varint() as u32;
                        let lat = r.f64();
                        let lon = r.f64();
                        Town {
                            code,
                            name,
                            at: Coord { lon, lat },
                        }
                    })
                    .collect();
                City { name, towns }
            })
            .collect()
    })
}

/// The town with this code. A code used twice keeps its first town.
pub fn town_of(code: u32) -> Option<Place> {
    static PLACES: OnceLock<HashMap<u32, Place>> = OnceLock::new();
    let places = PLACES.get_or_init(|| {
        let mut places = HashMap::new();
        for city in cities() {
            for town in &city.towns {
                places.entry(town.code).or_insert(Place {
                    city: city.name,
                    town: town.name,
                    at: town.at,
                });
            }
        }
        places
    });
    places.get(&code).copied()
}

/// The cities these town codes lie in, each once.
pub fn cities_of(codes: &[u32]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for place in codes.iter().filter_map(|&code| town_of(code)) {
        if !out.contains(&place.city) {
            out.push(place.city);
        }
    }
    out
}

// ─── detection boxes ────────────────────────────────────────────────────────

pub struct DetectionBox {
    pub id: u32,
    pub ring: Vec<Coord>,
}

pub fn boxes() -> &'static [DetectionBox] {
    static BOXES: OnceLock<Vec<DetectionBox>> = OnceLock::new();
    BOXES.get_or_init(|| {
        let mut r = Reader::new(BOX_BIN);
        r.varint(); // version
        let scale = r.varint() as f64;
        let count = r.varint();
        (0..count)
            .map(|_| {
                let id = r.varint() as u32;
                let points = r.varint();
                let ring = (0..points)
                    .map(|_| {
                        let lon = r.varint() as f64 / scale;
                        let lat = r.varint() as f64 / scale;
                        Coord { lon, lat }
                    })
                    .collect();
                DetectionBox { id, ring }
            })
            .collect()
    })
}

/// Even-odd ray cast against one ring.
fn inside(p: Coord, ring: &[Coord]) -> bool {
    let mut hit = false;
    let mut j = ring.len().wrapping_sub(1);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.lat > p.lat) != (b.lat > p.lat)
            && p.lon < ((b.lon - a.lon) * (p.lat - a.lat)) / (b.lat - a.lat) + a.lon
        {
            hit = !hit;
        }
        j = i;
    }
    hit
}

/// The id of the box a point lies in. Stations never move within a run, so
/// each point is looked up once.
pub fn box_of(at: Coord) -> Option<u32> {
    type Boxes = HashMap<(u64, u64), Option<u32>>;
    static KNOWN: Mutex<Option<Boxes>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    *known
        .get_or_insert_with(HashMap::new)
        .entry((at.lon.to_bits(), at.lat.to_bits()))
        .or_insert_with(|| boxes().iter().find(|b| inside(at, &b.ring)).map(|b| b.id))
}

// ─── waves ──────────────────────────────────────────────────────────────────

/// One distance's travel times: seconds for each wave, km along the surface.
struct Row {
    p: f64,
    s: f64,
    r: f64,
}

struct TravelTimes(Vec<(f64, Vec<Row>)>);

fn travel_times() -> &'static TravelTimes {
    static TABLE: OnceLock<TravelTimes> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut r = Reader::new(TIME_BIN);
        r.varint(); // version
        let scale = r.varint() as f64;
        let depths = r.varint();
        TravelTimes(
            (0..depths)
                .map(|_| {
                    let depth = r.varint() as f64;
                    let rows = r.varint() as usize;
                    // Four columns — P, S, R and D — each as running sums.
                    let mut column = || {
                        let mut sum = 0;
                        (0..rows)
                            .map(|_| {
                                sum += r.varint();
                                sum as f64 / scale
                            })
                            .collect::<Vec<f64>>()
                    };
                    let (p, s, distance, _) = (column(), column(), column(), column());
                    let rows = p
                        .into_iter()
                        .zip(s)
                        .zip(distance)
                        .map(|((p, s), r)| Row { p, s, r })
                        .collect();
                    (depth, rows)
                })
                .collect(),
        )
    })
}

/// The radius in km each wave has reached on the surface; 0 before it surfaces.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Radii {
    pub p: f64,
    pub s: f64,
}

/// How far an earthquake's waves have come. `depth` in km is taken to the
/// table's closest; `origin` and `now` in ms.
pub fn wave_radii(depth: f64, origin: i64, now: i64) -> Radii {
    let table = &travel_times().0;
    let off = |d: f64| (d - depth).abs();
    let mut closest = &table[0];
    for entry in &table[1..] {
        if off(entry.0) < off(closest.0) {
            closest = entry;
        }
    }
    let seconds = (now - origin) as f64 / 1000.0;
    Radii {
        p: radius(&closest.1, |row| row.p, seconds),
        s: radius(&closest.1, |row| row.s, seconds),
    }
}

/// Linear between the last row the wave has passed and the next one it reaches.
fn radius(rows: &[Row], wave: impl Fn(&Row) -> f64, seconds: f64) -> f64 {
    let Some(next) = rows.iter().position(|row| wave(row) > seconds) else {
        return 0.0;
    };
    let b = &rows[next];
    if next == 0 {
        return b.r;
    }
    let a = &rows[next - 1];
    a.r + ((seconds - wave(a)) / (wave(b) - wave(a))) * (b.r - a.r)
}

/// Vertices of a fully detailed wavefront; coarser rings step through them.
const RING_STEPS: usize = 256;
const EARTH_KM: f64 = 6371.0;
/// Web Mercator kilometres per pixel at zoom 0 on the equator.
const KM_PER_PX_Z0: f64 = 156.54303392;

/// The size of a pixel at this latitude and zoom, km.
pub fn km_per_pixel(lat: f64, zoom: f64) -> f64 {
    KM_PER_PX_Z0 * (lat * PI / 180.0).cos() / zoom.exp2()
}

/// The circle of `km` around a point, as a ring on the sphere, with a vertex
/// about every 8 pixels at this zoom — at least 16, at most all 256. The first
/// vertex is not repeated at the end.
pub fn wavefront(center: Coord, km: f64, zoom: f64) -> Vec<Coord> {
    let lat = center.lat * PI / 180.0;
    let (sin_delta, cos_delta) = (km / EARTH_KM).sin_cos();
    let a = lat.sin() * cos_delta;
    let b = lat.cos() * sin_delta;

    let around = 2.0 * PI * km / km_per_pixel(center.lat, zoom) / 8.0;
    let vertices = (around.ceil() as usize).max(16);
    let stride = (RING_STEPS / vertices).max(1);
    (0..RING_STEPS)
        .step_by(stride)
        .map(|i| {
            let (sin, cos) = (i as f64 / RING_STEPS as f64 * 2.0 * PI).sin_cos();
            let sin_lat2 = (a + b * cos).clamp(-1.0, 1.0);
            let d_lon = (sin * b).atan2(cos_delta - lat.sin() * sin_lat2);
            Coord {
                lon: center.lon + d_lon * 180.0 / PI,
                lat: sin_lat2.asin() * 180.0 / PI,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_town_is_found_by_its_code() {
        assert_eq!(cities().iter().map(|c| c.towns.len()).sum::<usize>(), 368);
        for town in cities().iter().flat_map(|c| &c.towns) {
            assert_eq!(town_of(town.code).unwrap().town, town.name);
        }
        assert!(town_of(1).is_none());
    }

    #[test]
    fn one_point_is_no_distance_from_itself() {
        for town in cities().iter().flat_map(|c| &c.towns) {
            let d = distance(town.at.lat, town.at.lon, town.at.lat, town.at.lon);
            assert!(d.is_finite() && d < 1e-3, "{}: {d}", town.name);
        }
        let taipei_kaohsiung = distance(25.03, 121.56, 22.63, 120.30);
        assert!((taipei_kaohsiung - 296.0).abs() < 15.0);
    }

    #[test]
    fn a_boxs_centre_is_inside_it() {
        assert!(!boxes().is_empty());
        for b in boxes() {
            let corners = &b.ring[..4];
            let mid = |f: fn(&Coord) -> f64| corners.iter().map(f).sum::<f64>() / 4.0;
            let at = Coord {
                lon: mid(|c| c.lon),
                lat: mid(|c| c.lat),
            };
            assert!(inside(at, &b.ring), "box {}", b.id);
        }
        assert_eq!(box_of(Coord { lon: 0.0, lat: 0.0 }), None);
    }

    #[test]
    fn waves_spread_and_p_leads() {
        let at = |s: i64| wave_radii(10.0, 0, s * 1000);
        let (near, far) = (at(20), at(40));
        assert!(near.p > near.s && far.p > far.s);
        assert!(far.p > near.p && far.s > near.s && near.s > 0.0);
        // Roughly 6–8 km/s and 3.5–4.5 km/s.
        assert!((200.0..360.0).contains(&far.p), "P {}", far.p);
        assert!((120.0..200.0).contains(&far.s), "S {}", far.s);
        // Before the origin time, the table's first row, as on the web.
        assert_eq!(at(-5).s, travel_times().0[0].1[0].r);
    }

    #[test]
    fn a_wavefront_is_that_far_from_its_centre() {
        let center = Coord {
            lon: 121.5,
            lat: 23.8,
        };
        for zoom in [4.0, 8.0, 12.0] {
            let ring = wavefront(center, 100.0, zoom);
            assert!((16..=256).contains(&ring.len()));
            for p in ring {
                let d = distance(center.lat, center.lon, p.lat, p.lon);
                assert!((d - 100.0).abs() < 0.1, "{d}");
            }
        }
    }
}
