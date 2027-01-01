//! The tiles a view needs: fetched and prepared off the drawing thread, kept
//! for a while, and while one is on its way what is nearest to it in its place.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use super::camera::{Camera, World};
use crate::{http, rt};

const TIMEOUT_MS: u64 = 15_000;
/// How long a tile is served from the cache without asking again: the server
/// sends `no-store` and a Last-Modified that moves forward every minute, so a
/// conditional request would download it afresh.
const FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long until a tile that failed is asked for again.
const RETRY: Duration = Duration::from_secs(5);
/// Tiles out of view that are kept.
const SPARE: usize = 32;

/// Requests at once, over both layers.
static REQUESTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(12)));

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct TileId {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    fn parent(self) -> Option<Self> {
        Some(Self {
            z: self.z.checked_sub(1)?,
            x: self.x / 2,
            y: self.y / 2,
        })
    }

    fn children(self) -> [Self; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| Self {
            z: self.z + 1,
            x: self.x * 2 + dx,
            y: self.y * 2 + dy,
        })
    }

    /// Its north-west corner, and its width as a part of the world.
    pub fn place(self) -> (World, f64) {
        let width = (-f64::from(self.z)).exp2();
        let corner = World {
            x: f64::from(self.x) * width,
            y: f64::from(self.y) * width,
        };
        (corner, width)
    }
}

/// Every tile at `z` that the view touches.
pub fn covering(camera: &Camera, z: u32) -> Vec<TileId> {
    let count = f64::from(z).exp2();
    let (nw, se) = camera.view();
    let clamp = |v: f64| (v * count).floor().clamp(0.0, count - 1.0) as u32;
    let (xs, ys) = (clamp(nw.x)..=clamp(se.x), clamp(nw.y)..=clamp(se.y));
    ys.flat_map(|y| xs.clone().map(move |x| TileId { z, x, y }))
        .collect()
}

/// A set of tiles: where they come from, and what they are made into.
pub struct Source<P> {
    pub url: fn(TileId) -> String,
    /// Prepares a tile off the drawing thread.
    pub prepare: fn(TileId, &[u8]) -> Result<P, String>,
    /// For the log.
    pub name: &'static str,
}

enum State<G> {
    Coming(JoinHandle<()>),
    /// The server has none there.
    Empty,
    Failed(Instant),
    Ready(G),
}

struct Slot<G> {
    state: State<G>,
    /// The last drawing that wanted it.
    used: u64,
}

pub struct Tiles<P, G> {
    source: Source<P>,
    slots: HashMap<TileId, Slot<G>>,
    drawing: u64,
    done: Receiver<(TileId, Result<Option<P>, String>)>,
    tell: Sender<(TileId, Result<Option<P>, String>)>,
    /// Asks for the map to be drawn again.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// A failure was logged, and none has succeeded since.
    failing: bool,
}

impl<P: Send + 'static, G> Tiles<P, G> {
    pub fn new(source: Source<P>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tell, done) = channel();
        Self {
            source,
            slots: HashMap::new(),
            drawing: 0,
            done,
            tell,
            wake,
            failing: false,
        }
    }

    fn ask(&self, id: TileId) -> JoinHandle<()> {
        let url = (self.source.url)(id);
        let prepare = self.source.prepare;
        let (tell, wake) = (self.tell.clone(), self.wake.clone());
        rt::spawn(async move {
            let Ok(_one_of_a_few) = REQUESTS.clone().acquire_owned().await else {
                return;
            };
            let options = http::Options::timeout_ms(TIMEOUT_MS).max_age(FRESH);
            let tile = match http::request(&url, options).await {
                // A sparse pyramid answers so for a tile with nothing in it.
                Ok(answer) if matches!(answer.status, 204 | 404) => Ok(None),
                Ok(answer) if answer.ok() => {
                    let work = move || prepare(id, &answer.body);
                    let made = rt::spawn_blocking(work).await.map_err(|e| e.to_string());
                    made.and_then(|tile| tile).map(Some)
                }
                Ok(answer) => Err(format!("HTTP {}", answer.status)),
                Err(why) => Err(why),
            };
            let _ = tell.send((id, tile));
            wake();
        })
    }

    /// Take the tiles that arrived, with `upload` for each, then ask for those
    /// of `wanted` there are none of. Tiles nobody wants go: at once if still
    /// on their way, else when there are too many, through `drop`.
    pub fn update(
        &mut self,
        wanted: &[TileId],
        mut upload: impl FnMut(P) -> G,
        mut drop: impl FnMut(G),
    ) {
        while let Ok((id, tile)) = self.done.try_recv() {
            let Some(slot) = self.slots.get_mut(&id) else {
                continue;
            };
            slot.state = match tile {
                Ok(tile) => {
                    self.failing = false;
                    tile.map_or(State::Empty, |tile| State::Ready(upload(tile)))
                }
                Err(why) => {
                    if !std::mem::replace(&mut self.failing, true) {
                        let TileId { z, x, y } = id;
                        let name = self.source.name;
                        log::warn!(target: "map", "{name} {z}/{x}/{y} 載入失敗，會再試：{why}");
                    }
                    let (wake, at) = (self.wake.clone(), Instant::now() + RETRY);
                    rt::spawn(async move {
                        tokio::time::sleep(RETRY).await;
                        wake();
                    });
                    State::Failed(at)
                }
            };
        }

        self.drawing += 1;
        for &id in wanted {
            let due = match self.slots.get(&id).map(|s| &s.state) {
                None => true,
                Some(State::Failed(at)) => *at <= Instant::now(),
                Some(_) => false,
            };
            if due {
                let state = State::Coming(self.ask(id));
                self.slots.insert(id, Slot { state, used: 0 });
            }
            if let Some(slot) = self.slots.get_mut(&id) {
                slot.used = self.drawing;
            }
        }
        self.clear_out(&mut drop);
    }

    fn clear_out(&mut self, drop: &mut impl FnMut(G)) {
        let now = self.drawing;
        self.slots.retain(|_, slot| {
            let gone = slot.used != now && !matches!(slot.state, State::Ready(_));
            if let (true, State::Coming(task)) = (gone, &slot.state) {
                task.abort();
            }
            !gone
        });
        let spare = |s: &Slot<G>| s.used != now;
        let mut spares: Vec<(u64, TileId)> = (self.slots.iter())
            .filter(|(_, slot)| spare(slot))
            .map(|(id, slot)| (slot.used, *id))
            .collect();
        if spares.len() <= SPARE {
            return;
        }
        spares.sort_unstable();
        for (_, id) in &spares[..spares.len() - SPARE] {
            if let Some(Slot {
                state: State::Ready(tile),
                ..
            }) = self.slots.remove(id)
            {
                drop(tile);
            }
        }
    }

    fn ready(&self, id: TileId) -> Option<&G> {
        match &self.slots.get(&id)?.state {
            State::Ready(tile) => Some(tile),
            _ => None,
        }
    }

    /// What to draw for `wanted`: each tile, or while it is not there the
    /// nearest one it is part of, or its quarters. With the tile comes the
    /// area to draw it in.
    pub fn drawn(&self, wanted: &[TileId]) -> Vec<(TileId, &G, TileId)> {
        let mut out = Vec::new();
        for &id in wanted {
            if let Some(tile) = self.ready(id) {
                out.push((id, tile, id));
                continue;
            }
            if matches!(self.slots.get(&id).map(|s| &s.state), Some(State::Empty)) {
                continue;
            }
            let above = std::iter::successors(id.parent(), |id| id.parent());
            if let Some((up, tile)) = above.filter_map(|up| Some((up, self.ready(up)?))).next() {
                out.push((up, tile, id));
                continue;
            }
            for child in id.children() {
                if let Some(tile) = self.ready(child) {
                    out.push((child, tile, child));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(z: u32, x: u32, y: u32) -> TileId {
        TileId { z, x, y }
    }

    /// Tiles that only ever have what a test puts in them.
    fn tiles() -> Tiles<u32, u32> {
        let source = Source {
            url: |_| String::new(),
            prepare: |_, _| Ok(0),
            name: "test",
        };
        Tiles::new(source, Arc::new(|| {}))
    }

    fn put(tiles: &mut Tiles<u32, u32>, id: TileId, tile: u32) {
        let used = tiles.drawing;
        let state = State::Ready(tile);
        tiles.slots.insert(id, Slot { state, used });
    }

    #[test]
    fn a_view_is_covered_edge_to_edge() {
        let camera = Camera::new();
        let ids = covering(&camera, 6);
        let (nw, se) = camera.view();
        for corner in [nw, se] {
            let inside = |id: &TileId| {
                let (at, width) = id.place();
                (at.x..at.x + width).contains(&corner.x) && (at.y..at.y + width).contains(&corner.y)
            };
            assert_eq!(ids.iter().filter(|id| inside(id)).count(), 1);
        }
    }

    #[test]
    fn a_missing_tile_is_drawn_from_the_nearest_there_is() {
        let mut t = tiles();
        put(&mut t, id(5, 1, 1), 5);
        put(&mut t, id(3, 0, 0), 3);
        // Its parent's parent, for its own area only.
        let drawn = t.drawn(&[id(7, 5, 6)]);
        assert_eq!(drawn, [(id(5, 1, 1), &5, id(7, 5, 6))]);
        // Nothing above: the quarter that is there.
        let drawn = t.drawn(&[id(4, 8, 8)]);
        assert!(drawn.is_empty());
        put(&mut t, id(5, 17, 16), 9);
        assert_eq!(
            t.drawn(&[id(4, 8, 8)]),
            [(id(5, 17, 16), &9, id(5, 17, 16))]
        );
    }

    #[test]
    fn the_tiles_longest_out_of_view_go_first() {
        let mut t = tiles();
        for n in 0..(SPARE as u32 + 5) {
            t.drawing = n.into();
            put(&mut t, id(9, n, 0), n);
        }
        let mut gone = Vec::new();
        t.update(&[], |n| n, |n| gone.push(n));
        gone.sort_unstable();
        assert_eq!(gone, [0, 1, 2, 3, 4]);
        assert_eq!(t.slots.len(), SPARE);
    }
}
