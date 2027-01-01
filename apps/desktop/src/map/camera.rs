//! Where the map looks: Web Mercator, north up.

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use crate::core::types::Coord;

/// The size of a tile at its own zoom, in points.
pub const TILE: f64 = 512.0;
pub const MIN_ZOOM: f64 = 4.0;
pub const MAX_ZOOM: f64 = 12.0;

/// Taiwan, whole: west, south, east, north.
const HOME: [f64; 4] = [118.0, 21.2, 124.0, 25.8];
const HOME_PADDING: f64 = 20.0;

/// A place on the world as a unit square: x from the west, y from the north.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct World {
    pub x: f64,
    pub y: f64,
}

pub fn project(at: Coord) -> World {
    let sin = (at.lat * PI / 180.0).sin().clamp(-0.9999, 0.9999);
    World {
        x: at.lon / 360.0 + 0.5,
        y: 0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * PI),
    }
}

pub fn latitude(y: f64) -> f64 {
    ((0.5 - y) * 2.0 * PI).sinh().atan().to_degrees()
}

/// A move under way.
struct Move {
    from: (World, f64),
    to: (World, f64),
    began: Instant,
    lasts: Duration,
}

pub struct Camera {
    pub center: World,
    pub zoom: f64,
    /// The map's size in points.
    pub size: [f64; 2],
    /// How much of it lies under the panels: left, top, right, bottom. What
    /// the app aims at goes where it can be seen.
    pub covered: [f64; 4],
    moving: Option<Move>,
    /// Points a second, after a drag let go in motion.
    glide: Option<([f64; 2], Instant)>,
    /// What the wheel has still to zoom, and about which point.
    wheel: Option<(f64, [f64; 2], Instant)>,
}

/// CSS's `ease`, which is how the moves have always run: cubic-bezier(0.25,
/// 0.1, 0.25, 1).
fn ease(x: f64) -> f64 {
    let bezier = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let t = (low + high) / 2.0;
        if bezier(0.25, 0.25, t) < x {
            low = t;
        } else {
            high = t;
        }
    }
    bezier(0.1, 1.0, (low + high) / 2.0)
}

impl Camera {
    pub fn new() -> Self {
        Self {
            center: project(Coord {
                lon: 121.6,
                lat: 23.5,
            }),
            zoom: 6.8,
            size: [1280.0, 815.0],
            covered: [0.0; 4],
            moving: None,
            glide: None,
            wheel: None,
        }
    }

    /// The width of the world in points.
    pub fn world(&self) -> f64 {
        TILE * self.zoom.exp2()
    }

    /// Where a place is on the map, in points from its top left corner.
    pub fn at(&self, place: World) -> [f64; 2] {
        let world = self.world();
        [
            (place.x - self.center.x) * world + self.size[0] / 2.0,
            (place.y - self.center.y) * world + self.size[1] / 2.0,
        ]
    }

    /// The place at a point of the map.
    fn place(&self, point: [f64; 2]) -> World {
        let world = self.world();
        World {
            x: self.center.x + (point[0] - self.size[0] / 2.0) / world,
            y: self.center.y + (point[1] - self.size[1] / 2.0) / world,
        }
    }

    /// The corners of the view: north-west, south-east.
    pub fn view(&self) -> (World, World) {
        (self.place([0.0, 0.0]), self.place(self.size))
    }

    fn stop(&mut self) {
        self.moving = None;
        self.glide = None;
        self.wheel = None;
    }

    // ─── by hand ────────────────────────────────────────────────────────────

    /// The map follows the pointer by `delta` points.
    pub fn drag(&mut self, delta: [f64; 2]) {
        self.stop();
        self.shift(delta);
    }

    fn shift(&mut self, delta: [f64; 2]) {
        let world = self.world();
        self.center.x = (self.center.x - delta[0] / world).clamp(0.0, 1.0);
        self.center.y = (self.center.y - delta[1] / world).clamp(0.0, 1.0);
    }

    /// Let go of the map at this speed, in points a second.
    pub fn release(&mut self, speed: [f64; 2]) {
        let fast = speed[0].hypot(speed[1]);
        if fast > 40.0 {
            // Faster than this is a slip of the hand.
            let factor = (1_400.0 / fast).min(1.0);
            self.glide = Some((speed.map(|v| v * factor), Instant::now()));
        }
    }

    /// Zoom at once about a point: a pinch.
    pub fn zoom_about(&mut self, by: f64, point: [f64; 2]) {
        self.moving = None;
        self.glide = None;
        let fixed = self.place(point);
        self.zoom = (self.zoom + by).clamp(MIN_ZOOM, MAX_ZOOM);
        let now = self.place(point);
        self.center.x = (self.center.x + fixed.x - now.x).clamp(0.0, 1.0);
        self.center.y = (self.center.y + fixed.y - now.y).clamp(0.0, 1.0);
    }

    /// Zoom over a moment about a point: the wheel, a double click.
    pub fn wheel(&mut self, by: f64, point: [f64; 2]) {
        let left = self.wheel.take().map_or(0.0, |w| w.0);
        self.moving = None;
        self.glide = None;
        self.wheel = Some((left + by, point, Instant::now()));
    }

    // ─── by the app ─────────────────────────────────────────────────────────

    /// Taiwan, at once.
    pub fn home(&mut self) {
        let [west, south, east, north] = HOME;
        let corners = [(west, south), (east, north)].map(|(lon, lat)| Coord { lon, lat });
        if let Some((center, zoom)) = self.fit(&corners, HOME_PADDING, MAX_ZOOM) {
            self.stop();
            (self.center, self.zoom) = (center, zoom);
        }
    }

    /// Move to where all of these are in view, with room around them.
    pub fn go_to(&mut self, places: &[Coord]) {
        let short = self.size[1] <= 500.0;
        let padding = if short { 30.0 } else { 100.0 };
        let Some(to) = self.fit(places, padding, 8.0) else {
            return;
        };
        self.stop();
        self.moving = Some(Move {
            from: (self.center, self.zoom),
            to,
            began: Instant::now(),
            lasts: Duration::from_millis(500),
        });
    }

    /// The closest view of these places that keeps `padding` points clear on
    /// every side of them, and them out from under the panels.
    fn fit(&self, places: &[Coord], padding: f64, max_zoom: f64) -> Option<(World, f64)> {
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for place in places {
            let World { x, y } = project(*place);
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
        let [left, top, right, bottom] = self.covered;
        let room = [
            self.size[0] - left - right - 2.0 * padding,
            self.size[1] - top - bottom - 2.0 * padding,
        ];
        if places.is_empty() || room[0] <= 0.0 || room[1] <= 0.0 {
            return None;
        }
        let zoom = |n: usize| (room[n] / ((high[n] - low[n]) * TILE)).log2();
        let zoom = zoom(0).min(zoom(1)).min(max_zoom).max(MIN_ZOOM);
        let world = TILE * zoom.exp2();
        let center = World {
            x: (low[0] + high[0]) / 2.0 + (right - left) / 2.0 / world,
            y: (low[1] + high[1]) / 2.0 + (bottom - top) / 2.0 / world,
        };
        Some((center, zoom))
    }

    /// Run what is under way up to `now`; whether there is more to come.
    pub fn step(&mut self, now: Instant) -> bool {
        if let Some(m) = &self.moving {
            let t = now.saturating_duration_since(m.began).as_secs_f64() / m.lasts.as_secs_f64();
            let k = ease(t.min(1.0));
            let ((from, z0), (to, z1)) = (m.from, m.to);
            self.zoom = z0 + (z1 - z0) * k;
            // About the one point that both views have in the same place, so
            // that it is a zoom and not a swing.
            let k = if (z1 - z0).abs() < 1e-6 {
                k
            } else {
                (1.0 - (z0 - self.zoom).exp2()) / (1.0 - (z0 - z1).exp2())
            };
            self.center = World {
                x: from.x + (to.x - from.x) * k,
                y: from.y + (to.y - from.y) * k,
            };
            if t >= 1.0 {
                (self.center, self.zoom) = m.to;
                self.moving = None;
            }
        }
        if let Some((speed, at)) = self.glide {
            let dt = now.saturating_duration_since(at).as_secs_f64().min(0.1);
            self.shift(speed.map(|v| v * dt));
            let slower = speed.map(|v| v * (-dt / 0.12).exp());
            self.glide = (slower[0].hypot(slower[1]) > 8.0).then_some((slower, now));
        }
        if let Some((left, point, at)) = self.wheel {
            let dt = now.saturating_duration_since(at).as_secs_f64().min(0.1);
            let step = left * (1.0 - (-dt / 0.06).exp());
            let rest = left - step;
            if rest.abs() < 0.002 {
                self.zoom_about(left, point);
                self.wheel = None;
            } else {
                self.zoom_about(step, point);
                self.wheel = Some((rest, point, now));
            }
        }
        self.moving.is_some() || self.glide.is_some() || self.wheel.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUALIEN: Coord = Coord {
        lon: 121.6,
        lat: 23.98,
    };

    fn finish(camera: &mut Camera) {
        assert!(!camera.step(Instant::now() + Duration::from_secs(2)));
    }

    #[test]
    fn the_projection_goes_both_ways() {
        let at = project(HUALIEN);
        assert!((latitude(at.y) - HUALIEN.lat).abs() < 1e-9);
        assert!((project(Coord { lon: 0.0, lat: 0.0 }).y - 0.5).abs() < 1e-12);
    }

    #[test]
    fn home_shows_all_of_taiwan() {
        let mut camera = Camera::new();
        camera.home();
        let (nw, se) = camera.view();
        assert!(latitude(nw.y) >= 25.8 && latitude(se.y) <= 21.2);
        assert!(camera.zoom > 6.5 && camera.zoom < 8.0, "{}", camera.zoom);
    }

    #[test]
    fn a_move_ends_with_its_places_in_view_and_no_closer_than_8() {
        let mut camera = Camera::new();
        camera.go_to(&[HUALIEN]);
        assert!(camera.step(Instant::now()));
        finish(&mut camera);
        assert_eq!(camera.zoom, 8.0);
        let at = camera.at(project(HUALIEN));
        assert!((at[0] - 640.0).abs() < 1e-6 && (at[1] - 407.5).abs() < 1e-6);

        let taipei = Coord {
            lon: 121.5,
            lat: 25.05,
        };
        camera.go_to(&[HUALIEN, taipei]);
        finish(&mut camera);
        for place in [HUALIEN, taipei] {
            let [x, y] = camera.at(project(place));
            assert!((99.9..=1180.1).contains(&x) && (99.9..=715.1).contains(&y));
        }
    }

    #[test]
    fn places_come_to_the_middle_of_what_the_panels_leave() {
        let mut camera = Camera::new();
        camera.covered = [60.0, 40.0, 300.0, 46.0];
        camera.go_to(&[HUALIEN]);
        finish(&mut camera);
        let at = camera.at(project(HUALIEN));
        assert!((at[0] - 520.0).abs() < 1e-6 && (at[1] - 404.5).abs() < 1e-6);
    }

    #[test]
    fn a_zoom_keeps_the_place_under_the_pointer() {
        let mut camera = Camera::new();
        let point = [200.0, 700.0];
        let place = camera.place(point);
        camera.zoom_about(1.5, point);
        let now = camera.at(place);
        assert!((now[0] - 200.0).abs() < 1e-6 && (now[1] - 700.0).abs() < 1e-6);
        camera.zoom_about(99.0, point);
        assert_eq!(camera.zoom, MAX_ZOOM);
        camera.drag([10.0, -20.0]);
        assert!(!camera.step(Instant::now()));
    }

    #[test]
    fn nowhere_to_go_and_no_room_change_nothing() {
        let mut camera = Camera::new();
        camera.go_to(&[]);
        camera.size = [150.0, 600.0];
        camera.go_to(&[HUALIEN]);
        assert!(!camera.step(Instant::now()));
        assert_eq!(camera.zoom, 6.8);
    }
}
