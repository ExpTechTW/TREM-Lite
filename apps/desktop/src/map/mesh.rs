//! A base map tile as triangles and lines, ready to be handed to the GPU.

use std::ops::Range;

use earcut::Earcut;

use super::mvt::{self, Feature, Point};

/// Tiles are brought to this many units across.
pub const EXTENT: f64 = 4096.0;

/// A point of a line, pushed out from its middle by `extrude` (in units of
/// [`EXTRUDE`]) towards `side`, -1 or 1.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LinePoint {
    pub at: [i16; 2],
    pub extrude: [i16; 2],
    pub side: [i16; 2],
}

pub const EXTRUDE: f32 = 8192.0;
/// A corner sharper than this is cut off rather than drawn to its point.
const MITER_LIMIT: f64 = 2.0;

#[derive(Default)]
pub struct TileMesh {
    pub fill_points: Vec<[i16; 2]>,
    pub fill_indices: Vec<u32>,
    pub global: Range<u32>,
    pub county: Range<u32>,
    /// Each town by its code, so it can be coloured.
    pub towns: Vec<(u32, Range<u32>)>,
    pub line_points: Vec<LinePoint>,
    pub line_indices: Vec<u32>,
    pub town_lines: Range<u32>,
    pub county_lines: Range<u32>,
}

/// Twice the ring's area, signed by its direction.
fn area(ring: &[Point]) -> i64 {
    let next = ring.iter().cycle().skip(1);
    let cross = |a: &Point, b: &Point| {
        i64::from(a[0]) * i64::from(b[1]) - i64::from(b[0]) * i64::from(a[1])
    };
    ring.iter().zip(next).map(|(a, b)| cross(a, b)).sum()
}

struct Builder {
    mesh: TileMesh,
    earcut: Earcut<f32>,
    scale: f64,
}

impl Builder {
    fn point(&self, p: Point) -> [i16; 2] {
        p.map(|v| (f64::from(v) * self.scale).round() as i16)
    }

    /// The feature's polygons: a ring that turns the way the first one does
    /// starts one, any other is a hole in it.
    fn fill(&mut self, feature: &Feature) -> Range<u32> {
        let from = self.mesh.fill_indices.len() as u32;
        let rings = feature.rings.iter().map(|r| (area(r), r));
        let mut polygon: Vec<&Vec<Point>> = Vec::new();
        let mut outer = 0;
        for (area, ring) in rings.filter(|(a, _)| *a != 0) {
            if outer == 0 {
                outer = area.signum();
            }
            if area.signum() == outer {
                self.polygon(&polygon);
                polygon.clear();
            }
            polygon.push(ring);
        }
        self.polygon(&polygon);
        from..self.mesh.fill_indices.len() as u32
    }

    fn polygon(&mut self, rings: &[&Vec<Point>]) {
        let base = self.mesh.fill_points.len() as u32;
        let mut holes = Vec::new();
        let mut points: Vec<[i16; 2]> = Vec::new();
        for ring in rings {
            if !points.is_empty() {
                holes.push(points.len() as u32);
            }
            points.extend(ring.iter().map(|&p| self.point(p)));
        }
        let mut triangles: Vec<u32> = Vec::new();
        let floats = points.iter().map(|p| p.map(f32::from));
        self.earcut.earcut(floats, &holes, &mut triangles);
        self.mesh.fill_points.extend(points);
        let shifted = triangles.into_iter().map(|i| base + i);
        self.mesh.fill_indices.extend(shifted);
    }

    /// The feature's outlines, each a closed strip around its ring.
    fn outline(&mut self, feature: &Feature) {
        for ring in &feature.rings {
            let mut points: Vec<[i16; 2]> = ring.iter().map(|&p| self.point(p)).collect();
            points.dedup();
            if points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            if points.len() > 1 {
                self.strip(&points);
            }
        }
    }

    fn strip(&mut self, points: &[[i16; 2]]) {
        let count = points.len();
        let mesh = &mut self.mesh;
        // The unit normal of the edge that leaves each point.
        let normal = |n: usize| {
            let (a, b) = (points[n % count], points[(n + 1) % count]);
            let d = [
                f64::from(b[0]) - f64::from(a[0]),
                f64::from(b[1]) - f64::from(a[1]),
            ];
            let length = d[0].hypot(d[1]);
            [-d[1] / length, d[0] / length]
        };
        let mut pair = |at: [i16; 2], out: [f64; 2]| {
            let base = mesh.line_points.len() as u32;
            for side in [-1i16, 1] {
                let sign = f64::from(side) * f64::from(EXTRUDE);
                mesh.line_points.push(LinePoint {
                    at,
                    extrude: out.map(|v| (v * sign) as i16),
                    side: [side, 0],
                });
            }
            base
        };
        // Each point's pair on the way in and on the way out: the same one,
        // but at a corner too sharp for it.
        let pairs: Vec<(u32, u32)> = (0..count)
            .map(|n| {
                let (before, after) = (normal(n + count - 1), normal(n));
                let sum = [before[0] + after[0], before[1] + after[1]];
                let length = sum[0].hypot(sum[1]);
                // 1 / cos of half the turn.
                let miter = 2.0 / length;
                if miter > MITER_LIMIT {
                    (pair(points[n], before), pair(points[n], after))
                } else {
                    let base = pair(points[n], sum.map(|v| v / length * miter));
                    (base, base)
                }
            })
            .collect();
        for n in 0..count {
            let (a, b) = (pairs[n].1, pairs[(n + 1) % count].0);
            mesh.line_indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
}

/// `bytes`, a vector tile, as a mesh.
pub fn build(bytes: &[u8]) -> TileMesh {
    let mut b = Builder {
        mesh: TileMesh::default(),
        earcut: Earcut::new(),
        scale: 1.0,
    };
    let layers = mvt::read(bytes);
    let layer = |b: &mut Builder, name: &str, fill: bool, line: bool| {
        let from = (b.mesh.fill_indices.len(), b.mesh.line_indices.len());
        for layer in layers.iter().filter(|l| l.name == name) {
            b.scale = EXTENT / f64::from(layer.extent);
            for feature in &layer.features {
                if fill {
                    let range = b.fill(feature);
                    if let Some(code) = feature.code.filter(|_| name == "town") {
                        b.mesh.towns.push((code, range));
                    }
                }
                if line {
                    b.outline(feature);
                }
            }
        }
        (
            from.0 as u32..b.mesh.fill_indices.len() as u32,
            from.1 as u32..b.mesh.line_indices.len() as u32,
        )
    };
    b.mesh.global = layer(&mut b, "global", true, false).0;
    (b.mesh.county, b.mesh.county_lines) = layer(&mut b, "city", true, true);
    b.mesh.town_lines = layer(&mut b, "town", true, true).1;
    b.mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &[Point] = &[[0, 0], [100, 0], [100, 100], [0, 100]];

    fn covered(mesh: &TileMesh, range: &Range<u32>) -> f64 {
        let indices = &mesh.fill_indices[range.start as usize..range.end as usize];
        indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] =
                    [t[0], t[1], t[2]].map(|i| mesh.fill_points[i as usize].map(f64::from));
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn a_town_is_filled_but_for_its_hole() {
        // The hole turns the other way; the third ring is a second polygon.
        let hole: &[Point] = &[[20, 20], [20, 40], [40, 40], [40, 20]];
        let island: &[Point] = &[[200, 0], [210, 0], [210, 10], [200, 10]];
        let tile = mvt::write::layer("town", &[(970, &[SQUARE, hole, island])]);
        let mesh = build(&tile);
        let (code, range) = &mesh.towns[0];
        assert_eq!(*code, 970);
        assert_eq!(covered(&mesh, range), 10_000.0 - 400.0 + 100.0);
        assert!(mesh.global.is_empty() && mesh.county.is_empty());
        // Four edges, two triangles each, for each of the three rings.
        assert_eq!(mesh.town_lines.len(), 3 * 4 * 6);
    }

    #[test]
    fn a_corner_is_mitred_and_a_spike_is_cut() {
        let tile = mvt::write::layer("city", &[(0, &[SQUARE])]);
        let mesh = build(&tile);
        assert_eq!(mesh.line_points.len(), 8);
        // Out along the diagonal, as far as both edges are wide.
        let out = mesh.line_points[0].extrude.map(|v| f32::from(v) / EXTRUDE);
        assert!((out[0].abs() - 1.0).abs() < 0.01 && (out[1].abs() - 1.0).abs() < 0.01);

        let spike: &[Point] = &[[0, 0], [1000, 5], [0, 10]];
        let mesh = build(&mvt::write::layer("city", &[(0, &[spike])]));
        assert!(mesh.line_points.len() > 6);
        assert!(mesh
            .line_points
            .iter()
            .all(|p| p.extrude.iter().all(|v| v.abs() <= 16384)));
    }

    #[test]
    fn rings_of_no_size_are_nothing() {
        let dot: &[Point] = &[[5, 5], [5, 5], [5, 5]];
        let mesh = build(&mvt::write::layer("town", &[(1, &[dot]), (2, &[&[]])]));
        assert!(mesh.fill_indices.is_empty() && mesh.line_indices.is_empty());
    }
}
