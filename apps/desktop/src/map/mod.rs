//! The map: Web Mercator tiles from ExpTech's server and everything drawn over
//! them, straight in OpenGL.
//!
//! From the bottom up: the world, an EEW's S wave over the sea, the counties
//! and towns with the relief on them, their borders, the stations, the
//! detection boxes or the earthquakes in their place, a shake report's towns,
//! the latest report's, the EEWs' wavefronts, and their epicentres.

mod camera;
mod gl;
mod icons;
mod mesh;
mod mvt;
mod terrain;
mod tiles;

use std::sync::Arc;
use std::time::Instant;

use crate::core::geo;
use crate::core::level;
use crate::core::types::{Coord, Eew};
use crate::core::view::{Dot, MapView, Overlay, Scale};
use crate::core::Camera as Aim;
use camera::{project, Camera};
use gl::{color, GpuPicture, GpuTile, Painter, Placed};
use mesh::TileMesh;
use terrain::Picture;
use tiles::{covering, Source, TileId, Tiles};

const BACKGROUND: u32 = 0x1f2025;
/// The land, everywhere; a town without a level too.
const LAND: u32 = 0x3f4045;
const TOWN_BORDER: u32 = 0x6a6b72;
const COUNTY_BORDER: u32 = 0xa9b4bc;
const P_WAVE: u32 = 0x00caca;
const S_WAVE: u32 = 0xffaa00;
const S_WAVE_ALERT: u32 = 0xff0000;

/// The base map's tiles end at this zoom, and are enlarged beyond it.
const BASE_ZOOM: f64 = 9.0;
const RELIEF_ZOOM: f64 = 11.0;
/// Where there is relief: west, south, east, north. Wider than Taiwan, so that
/// its edge does not show.
const RELIEF_BOUNDS: [f64; 4] = [110.0, 10.0, 132.0, 35.0];

const TILES: &str = "https://static.lb.exptech.dev/api/v1/map";

/// What of the drawing goes by the clock rather than by the data.
pub struct Moment {
    /// The app's time: a replay's during one.
    pub time: i64,
    /// The phase of what blinks.
    pub flash: bool,
}

pub struct Map {
    painter: Painter,
    base: Tiles<TileMesh, GpuTile>,
    relief: Tiles<Picture, GpuPicture>,
    pub camera: Camera,
    /// The mouse holds the map: the S wave's fill stays off, which would
    /// flicker under it.
    pub held: bool,
    /// Pixels to a point.
    scale: f64,
}

/// A size that grows linearly with the zoom, from `v1` at `z1` to `v2` at `z2`.
fn by_zoom(zoom: f64, (z1, v1): (f64, f64), (z2, v2): (f64, f64)) -> f64 {
    v1 + (v2 - v1) * ((zoom - z1) / (z2 - z1)).clamp(0.0, 1.0)
}

/// A box's or wavefront's colour by its level.
fn box_color(level: u8) -> u32 {
    match level {
        0 | 1 => 0x00db00,
        2 | 3 => 0xeac100,
        _ => 0xff0000,
    }
}

impl Map {
    /// `wake` asks for the map to be drawn again; it may be called from any
    /// thread.
    pub fn new(
        gl: Arc<glow::Context>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let base = Source {
            url: |TileId { z, x, y }| format!("{TILES}/tiles/{z}/{x}/{y}.pbf"),
            prepare: |_, bytes| Ok(mesh::build(bytes)),
            name: "底圖",
        };
        let relief = Source {
            url: |TileId { z, x, y }| format!("{TILES}/terrain/{z}/{x}/{y}.png"),
            prepare: |id, bytes| terrain::shade(bytes, id.z, id.y),
            name: "地形",
        };
        let mut camera = Camera::new();
        camera.home();
        Ok(Self {
            painter: Painter::new(gl)?,
            base: Tiles::new(base, wake.clone()),
            relief: Tiles::new(relief, wake),
            camera,
            held: false,
            scale: 1.0,
        })
    }

    pub fn aim(&mut self, aim: &Aim) {
        match aim {
            Aim::Home => self.camera.home(),
            Aim::Places(places) => self.camera.go_to(places),
        }
    }

    fn base_tiles(&self) -> Vec<TileId> {
        covering(&self.camera, self.camera.zoom.floor().min(BASE_ZOOM) as u32)
    }

    fn relief_tiles(&self) -> Vec<TileId> {
        let zoom = self.camera.zoom.round().min(RELIEF_ZOOM) as u32;
        let [west, south, east, north] = RELIEF_BOUNDS;
        let low = project(Coord {
            lon: west,
            lat: north,
        });
        let high = project(Coord {
            lon: east,
            lat: south,
        });
        let mut ids = covering(&self.camera, zoom);
        ids.retain(|id| {
            let (at, width) = id.place();
            at.x < high.x && at.x + width > low.x && at.y < high.y && at.y + width > low.y
        });
        ids
    }

    /// Draw the map over the whole of a surface of `size` pixels, `scale` of
    /// them to a point. Whether it is still moving.
    pub fn draw(&mut self, view: &MapView, moment: &Moment, size: [u32; 2], scale: f64) -> bool {
        self.scale = scale;
        self.camera.size = size.map(|v| f64::from(v) / scale);
        let moving = self.camera.step(Instant::now());

        let base = self.base_tiles();
        let relief = self.relief_tiles();
        let painter = &self.painter;
        self.base.update(
            &base,
            |mesh| painter.upload(mesh),
            |tile| painter.drop_tile(tile),
        );
        self.relief.update(
            &relief,
            |picture| painter.upload_picture(picture),
            |picture| painter.drop_picture(picture),
        );

        self.painter.begin(size, color(BACKGROUND, 1.0));
        self.each_base(&base, |painter, tile, placed| {
            painter.fill(tile, placed, &tile.global, color(LAND, 1.0));
        });
        let rings = self.wave_fills(view, moment);
        self.land(view, &base);
        for (picture, tile, area) in self.placed(&self.relief, &relief) {
            let (id, placed) = picture;
            self.clip(area);
            // The picture's own unit is the whole tile.
            let scale = self.tile_width(id) as f32;
            self.painter.picture(tile, Placed { scale, ..placed });
        }
        self.borders(&base);
        self.painter.anywhere();

        self.stations(view);
        if moment.flash {
            self.boxes(view, moment);
            self.quakes(view, moment);
        }
        if let Some(overlay) = &view.overlay {
            self.overlay(overlay);
        }
        self.report(view);
        self.waves(&rings);
        self.crosses(view, moment);
        self.painter.end();
        moving
    }

    // ─── the base map ───────────────────────────────────────────────────────

    fn pixel(&self, at: Coord) -> [f32; 2] {
        let point = self.camera.at(project(at));
        point.map(|v| (v * self.scale) as f32)
    }

    fn tile_width(&self, id: TileId) -> f64 {
        id.place().1 * self.camera.world() * self.scale
    }

    fn tile_corner(&self, id: TileId) -> [f64; 2] {
        self.camera.at(id.place().0).map(|v| v * self.scale)
    }

    fn placed<'a, P: Send + 'static, G>(
        &'a self,
        tiles: &'a Tiles<P, G>,
        wanted: &[TileId],
    ) -> Vec<((TileId, Placed), &'a G, TileId)> {
        let place = |id: TileId| Placed {
            offset: self.tile_corner(id).map(|v| v as f32),
            scale: (self.tile_width(id) / mesh::EXTENT) as f32,
        };
        let drawn = tiles.drawn(wanted).into_iter();
        drawn
            .map(|(id, tile, area)| ((id, place(id)), tile, area))
            .collect()
    }

    fn clip(&self, area: TileId) {
        let (low, width) = (self.tile_corner(area), self.tile_width(area));
        let high = low.map(|v| (v + width) as f32);
        self.painter.within(low.map(|v| v as f32), high);
    }

    fn each_base(&self, wanted: &[TileId], draw: impl Fn(&Painter, &GpuTile, Placed)) {
        for ((_, placed), tile, area) in self.placed(&self.base, wanted) {
            self.clip(area);
            draw(&self.painter, tile, placed);
        }
        self.painter.anywhere();
    }

    /// The counties, and over them the towns that have a level.
    fn land(&self, view: &MapView, base: &[TileId]) {
        let levels = &view.towns.levels;
        let colors: &[u32] = match view.towns.scale {
            Scale::Intensity => &level::COLORS,
            Scale::Lpgm => &level::LPGM_COLORS,
        };
        self.each_base(base, |painter, tile, placed| {
            painter.fill(tile, placed, &tile.county, color(LAND, 1.0));
            for (code, range) in &tile.towns {
                let level = levels.get(code).copied().unwrap_or(0);
                if let Some(&rgb) = colors.get(usize::from(level)).filter(|_| level > 0) {
                    painter.fill(tile, placed, range, color(rgb, 1.0));
                }
            }
        });
    }

    fn borders(&self, base: &[TileId]) {
        let scale = self.scale as f32;
        self.each_base(base, |painter, tile, placed| {
            let border = color(TOWN_BORDER, 0.7);
            painter.lines(tile, placed, &tile.town_lines, 0.4 * scale, border);
            let border = color(COUNTY_BORDER, 1.0);
            painter.lines(tile, placed, &tile.county_lines, scale, border);
        });
    }

    // ─── what goes over it ──────────────────────────────────────────────────

    /// `width` points as pixels.
    fn points(&self, width: f64) -> f32 {
        (width * self.scale) as f32
    }

    fn wavefront(&self, center: Coord, km: f64) -> Vec<[f32; 2]> {
        let zoom = self.camera.zoom + self.scale.log2();
        let ring = geo::wavefront(center, km, zoom);
        ring.into_iter().map(|at| self.pixel(at)).collect()
    }

    /// Every EEW's wavefronts, P and S; the S wave's area goes on at once,
    /// beneath the land.
    fn wave_fills(&mut self, view: &MapView, moment: &Moment) -> Vec<(Ring, Ring, u32)> {
        let mut rings = Vec::new();
        for eew in view.eews.iter().filter(|e| !e.cancelled()) {
            let radii = geo::wave_radii(eew.eq.depth, eew.eq.time, moment.time);
            let ring = |km: f64| {
                let there = km > 0.0;
                there.then(|| self.wavefront(epicentre(eew), km))
            };
            let rgb = if eew.alert() { S_WAVE_ALERT } else { S_WAVE };
            let (p, s) = (ring(radii.p), ring(radii.s));
            if let Some(s) = s.as_ref().filter(|_| !self.held) {
                self.painter.disc(s, color(rgb, 0.25));
            }
            rings.push((p, s, rgb));
        }
        self.painter.shapes();
        rings
    }

    fn waves(&mut self, rings: &[(Ring, Ring, u32)]) {
        let (thin, thick) = (self.points(1.0), self.points(2.0));
        for (p, s, rgb) in rings {
            if let Some(p) = p {
                self.painter.ring(p, thin, color(P_WAVE, 1.0));
            }
            if let Some(s) = s {
                self.painter.ring(s, thick, color(*rgb, 1.0));
            }
        }
        self.painter.shapes();
    }

    /// The crosses blink, but for a cancelled EEW's, which is fainter.
    /// Numbered from 1 when there are several, as far as there are icons.
    fn crosses(&mut self, view: &MapView, moment: &Moment) {
        let width = by_zoom(self.camera.zoom, (5.0, 0.02), (10.0, 0.1)) * 1080.0;
        let width = self.points(width);
        let several = view.eews.len() > 1;
        for (n, eew) in view.eews.iter().enumerate() {
            let opacity = match (eew.cancelled(), moment.flash) {
                (true, _) => 0.6,
                (false, true) => 1.0,
                (false, false) => continue,
            };
            let number = if several && n < 4 { n + 1 } else { 0 };
            let at = self.pixel(epicentre(eew));
            self.painter.icon(at, icons::cross(number), width, opacity);
        }
        self.painter.draw_icons();
    }

    fn stations(&mut self, view: &MapView) {
        let zoom = self.camera.zoom;
        let radius = self.points(by_zoom(zoom, (4.0, 2.0), (12.0, 8.0)));
        let width = self.points(60.0 * by_zoom(zoom, (5.0, 0.2), (10.0, 0.6)));
        let opacity = if view.overlay.is_some() { 0.2 } else { 1.0 };

        let mut triggered: Vec<(u8, Coord)> = Vec::new();
        for dot in view.dots.iter() {
            match *dot {
                Dot::Quiet { color: n, at } => {
                    let rgb = crate::core::PALETTE[usize::from(n)];
                    self.painter
                        .circle(self.pixel(at), radius, color(rgb, opacity));
                }
                Dot::Triggered { level, at } => triggered.push((level, at)),
            }
        }
        // The strongest on top.
        triggered.sort_by_key(|(level, _)| *level);
        for (_, at) in triggered.iter().filter(|(level, _)| *level == 0) {
            let rgb = level::COLORS[0];
            self.painter
                .circle(self.pixel(*at), radius, color(rgb, opacity));
        }
        self.painter.shapes();
        for (level, at) in triggered.into_iter().filter(|(level, _)| *level > 0) {
            let at = self.pixel(at);
            self.painter.icon(at, icons::circle(level), width, opacity);
        }
        self.painter.draw_icons();
    }

    /// The detection boxes with a triggered station that no EEW's S wave has
    /// passed, all four corners; the strongest on top.
    fn boxes(&mut self, view: &MapView, moment: &Moment) {
        let waves: Vec<(Coord, f64)> = view
            .eews
            .iter()
            .map(|e| {
                let radii = geo::wave_radii(e.eq.depth, e.eq.time, moment.time);
                (epicentre(e), radii.s)
            })
            .collect();
        let passed = |ring: &[Coord]| {
            waves.iter().any(|(at, km)| {
                let mut corners = ring.iter().take(4);
                corners.all(|c| geo::distance(at.lat, at.lon, c.lat, c.lon) < *km)
            })
        };
        let mut boxes: Vec<(u8, &[Coord])> = geo::boxes()
            .iter()
            .filter_map(|b| Some((*view.boxes.get(&b.id)?, &b.ring[..])))
            .filter(|(_, ring)| !passed(ring))
            .collect();
        boxes.sort_by_key(|(level, _)| *level);
        let width = self.points(2.0);
        for (level, ring) in boxes {
            let mut ring: Vec<[f32; 2]> = ring.iter().map(|&at| self.pixel(at)).collect();
            ring.dedup();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            self.painter
                .ring(&ring, width, color(box_color(level), 1.0));
        }
        self.painter.shapes();
    }

    /// The earthquakes the station feed found: each one's S wavefront and a
    /// dot on its epicentre, fainter than an EEW's.
    fn quakes(&mut self, view: &MapView, moment: &Moment) {
        let (width, radius) = (self.points(2.0), self.points(4.0));
        for quake in &view.quakes {
            let shade = color(box_color(quake.level), 0.6);
            let km = geo::wave_radii(quake.depth, quake.origin, moment.time).s;
            if km > 0.0 {
                let ring = self.wavefront(quake.at, km);
                self.painter.ring(&ring, width, shade);
            }
            self.painter.circle(self.pixel(quake.at), radius, shade);
        }
        self.painter.shapes();
    }

    /// A finished report's towns, the strongest kept where they collide.
    fn overlay(&mut self, overlay: &Overlay) {
        /// Kept clear around each icon, in points.
        const MARGIN: f64 = 2.0;
        let width = 60.0 * by_zoom(self.camera.zoom, (5.0, 0.3), (10.0, 0.7));
        let apart = self.points(width + 2.0 * MARGIN);
        let width = self.points(width);
        let mut kept: Vec<[f32; 2]> = Vec::new();
        for (level, at) in &overlay.marks {
            let at = self.pixel(*at);
            let hits = |k: &[f32; 2]| (k[0] - at[0]).abs() < apart && (k[1] - at[1]).abs() < apart;
            if kept.iter().any(hits) {
                continue;
            }
            kept.push(at);
            let icon = match overlay.scale {
                Scale::Intensity => icons::square(*level),
                Scale::Lpgm => icons::lpgm(*level),
            };
            self.painter.icon(at, icon, width, 1.0);
        }
        self.painter.draw_icons();
    }

    /// The latest report's towns, the strongest on top, and its epicentre over
    /// them.
    fn report(&mut self, view: &MapView) {
        let Some(report) = &view.report else {
            return;
        };
        let towns = report.list.0.iter().flat_map(|(_, county)| &county.town.0);
        let mut towns: Vec<(i64, Coord)> = towns
            .filter(|(_, town)| town.int > 0)
            .map(|(_, town)| {
                let at = Coord {
                    lon: town.lon,
                    lat: town.lat,
                };
                (town.int, at)
            })
            .collect();
        towns.sort_by_key(|(level, _)| *level);
        let zoom = self.camera.zoom;
        let width = self.points(60.0 * by_zoom(zoom, (5.0, 0.2), (10.0, 0.6)));
        for (level, at) in towns {
            let icon = icons::circle(level.min(9) as u8);
            self.painter.icon(self.pixel(at), icon, width, 1.0);
        }
        let width = self.points(1080.0 * by_zoom(zoom, (5.0, 0.01), (10.0, 0.09)));
        let at = self.pixel(report.at());
        self.painter.icon(at, icons::cross(0), width, 1.0);
        self.painter.draw_icons();
    }
}

/// A wavefront in pixels, once the wave has reached the ground.
type Ring = Option<Vec<[f32; 2]>>;

fn epicentre(eew: &Eew) -> Coord {
    Coord {
        lon: eew.eq.lon,
        lat: eew.eq.lat,
    }
}
