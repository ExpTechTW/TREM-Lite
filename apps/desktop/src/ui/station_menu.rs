//! The cascading menu under the station field: the cities; beside the city
//! picked, its towns; beside the town picked, only where a town has several,
//! its stations. A town with one station is that station, chosen as soon as
//! the town is.

use egui::{CursorIcon, Id, Key, Modifiers, Order, Rangef, Rect, Sense, Ui};

use super::stations::{listed_under, CityStations};
use super::{css, face, focus_ring, icon, icons, rect, text, text_within, At, Scroll};
use super::{GROUND, INK, LINE, MUTED, RAISED};

/// Between the field and the menu, and between the menu and the window's edge.
const GAP: f32 = 6.0;
const MARGIN: f32 = 8.0;
const MAX_HEIGHT: f32 = 340.0;
const COLUMN: f32 = 150.0;
const TITLE: f32 = 32.0;
const ITEM: f32 = 37.0;

pub enum Picked {
    Station(String),
    /// Closed with nothing chosen.
    Nothing,
}

pub struct StationMenu {
    /// The city and the town that are open, by their places in the list.
    city: Option<usize>,
    town: Option<usize>,
    scroll: [Scroll; 3],
    /// The item the keyboard is on: column and row.
    on: Option<(usize, usize)>,
    /// What the keyboard moved to in a column, to be brought into sight.
    reveal_in: Option<(usize, Rangef)>,
    /// Bring the open items into sight, once the menu's height is known.
    opening: bool,
}

struct Item {
    name: String,
    more: String,
    open: bool,
    current: bool,
    leads_on: bool,
}

impl StationMenu {
    /// Opens on the path of the station in use.
    pub fn new(tree: &[CityStations], value: &str) -> Self {
        let here = listed_under(tree, value);
        let several = |&(c, t): &(usize, usize)| tree[c].towns[t].ids.len() > 1;
        Self {
            city: here.map(|h| h.0),
            town: here.filter(several).map(|h| h.1),
            scroll: Default::default(),
            on: None,
            reveal_in: None,
            opening: true,
        }
    }

    fn columns(&self, tree: &[CityStations], value: &str) -> Vec<(&'static str, Vec<Item>)> {
        let here = listed_under(tree, value);
        let cities = tree.iter().enumerate().map(|(n, city)| Item {
            name: city.city.into(),
            more: String::new(),
            open: self.city == Some(n),
            current: here.is_some_and(|h| h.0 == n),
            leads_on: true,
        });
        let mut columns = vec![("縣市", cities.collect::<Vec<_>>())];
        let Some(city) = self.city else {
            return columns;
        };
        let towns = tree[city].towns.iter().enumerate().map(|(n, town)| {
            let several = town.ids.len() > 1;
            Item {
                name: town.town.into(),
                more: if several {
                    format!("{} 站", town.ids.len())
                } else {
                    String::new()
                },
                open: self.town == Some(n),
                current: here == Some((city, n)),
                leads_on: several,
            }
        });
        columns.push(("鄉鎮市區", towns.collect()));
        let Some(town) = self.town else {
            return columns;
        };
        let ids = tree[city].towns[town].ids.iter().map(|id| Item {
            name: id.clone(),
            more: String::new(),
            open: false,
            current: id == value,
            leads_on: false,
        });
        columns.push(("測站", ids.collect()));
        columns
    }

    /// Opens an item, or chooses the station it is.
    fn pick(&mut self, tree: &[CityStations], column: usize, row: usize) -> Option<Picked> {
        match (column, self.city, self.town) {
            (0, city, _) => {
                if city != Some(row) {
                    self.city = Some(row);
                    self.town = None;
                    self.scroll[1] = Scroll::default();
                    self.scroll[2] = Scroll::default();
                }
                None
            }
            (1, Some(city), _) => match tree[city].towns[row].ids.as_slice() {
                [only] => Some(Picked::Station(only.clone())),
                _ => {
                    self.town = Some(row);
                    self.scroll[2] = Scroll::default();
                    None
                }
            },
            (_, Some(city), Some(town)) => {
                let id = tree[city].towns[town].ids[row].clone();
                Some(Picked::Station(id))
            }
            _ => None,
        }
    }

    /// Up and down within a column; right into the next, opening the item;
    /// left back to the column before.
    fn keys(
        &mut self,
        ui: &Ui,
        tree: &[CityStations],
        columns: &[(&'static str, Vec<Item>)],
    ) -> Option<Picked> {
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) || pressed(Key::Tab) {
            return Some(Picked::Nothing);
        }
        let last = |column: usize| columns[column].1.len().saturating_sub(1);
        let deepest = || {
            let marked = |(n, c): (usize, &(_, Vec<Item>))| {
                Some((n, c.1.iter().position(|i| i.current || i.open)?))
            };
            let found = columns.iter().enumerate().rev().find_map(marked);
            found.unwrap_or((0, 0))
        };
        let moves = [
            Key::ArrowDown,
            Key::ArrowUp,
            Key::Home,
            Key::End,
            Key::ArrowRight,
            Key::ArrowLeft,
            Key::Enter,
            Key::Space,
        ];
        for key in moves {
            if !pressed(key) {
                continue;
            }
            let (column, row) = self.on.unwrap_or_else(deepest);
            let row = row.min(last(column));
            let on = match key {
                Key::ArrowDown => (column, (row + 1).min(last(column))),
                Key::ArrowUp => (column, row.saturating_sub(1)),
                Key::Home => (column, 0),
                Key::End => (column, last(column)),
                Key::ArrowLeft => {
                    let back = column.saturating_sub(1);
                    let open = columns[back].1.iter().position(|i| i.open);
                    (back, open.unwrap_or(0))
                }
                Key::ArrowRight if columns[column].1[row].leads_on => {
                    if !columns[column].1[row].open {
                        self.pick(tree, column, row);
                    }
                    (column + 1, 0)
                }
                Key::ArrowRight => (column, row),
                _ => return self.pick(tree, column, row),
            };
            self.on = Some(on);
            if on.0 == column {
                let y = on.1 as f32 * ITEM;
                self.reveal_in = Some((on.0, Rangef::new(y, y + ITEM)));
            }
            break;
        }
        None
    }

    /// Draws the menu by its field; what was chosen, if it is over.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        window: Rect,
        field: Rect,
        tree: &[CityStations],
        value: &str,
    ) -> Option<Picked> {
        let columns = self.columns(tree, value);
        if let Some(picked) = self.keys(ui, tree, &columns) {
            return Some(picked);
        }
        let columns = self.columns(tree, value);

        // Under the field, or over it when there is more room there. Its left
        // edge is the field's, moved left where three columns would run out of
        // the window, so the columns opening on the right never shift it.
        let most = window.right() - MARGIN - 3.0 * COLUMN - 2.0;
        let left = field.left().min(most).max(window.left() + MARGIN);
        let below = window.bottom() - field.bottom() - GAP - MARGIN;
        let above = field.top() - window.top() - GAP - MARGIN;
        let under = below >= 240.0 || below >= above;
        let longest = columns.iter().map(|c| c.1.len()).max().unwrap_or(0);
        let natural = 2.0 + TITLE + longest as f32 * ITEM;
        let room = if under { below } else { above };
        let height = natural.min(MAX_HEIGHT).min(room);
        let top = if under {
            field.bottom() + GAP
        } else {
            field.top() - GAP - height
        };
        let width = 2.0 + columns.len() as f32 * COLUMN;
        let at = rect(left, top, width, height);

        // A press outside only closes the menu.
        let outside = ui.input(|i| {
            let on = i.pointer.interact_pos();
            i.pointer.any_pressed() && on.is_some_and(|p| !at.contains(p) && !field.contains(p))
        });
        if outside {
            return Some(Picked::Nothing);
        }

        let mut picked = None;
        egui::Area::new(Id::unique("station-menu"))
            .order(Order::Foreground)
            .fixed_pos(at.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.allocate_rect(at, Sense::CLICK);
                let p = ui.painter().clone();
                let dark = css(0x000000aa);
                let shadow = egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: dark,
                };
                p.add(shadow.as_shape(at, 6));
                p.rect_filled(at, 6, RAISED);
                for (n, (title, items)) in columns.iter().enumerate() {
                    let x = at.left() + 1.0 + n as f32 * COLUMN;
                    let column = rect(x, at.top() + 1.0, COLUMN, height - 2.0);
                    if n > 0 {
                        let line = rect(x, column.top(), 1.0, column.height());
                        p.rect_filled(line, 0.0, css(0xffffff17));
                    }
                    let faint = face(13.0, 600.0, MUTED);
                    text(&p, At::Left, x + 12.0, column.top() + 17.0, title, faint);
                    if let Some(row) = self.column(ui, n, column, items) {
                        picked = self.pick(tree, n, row);
                    }
                }
            });
        self.opening = false;
        picked
    }

    /// One column's items; the one pressed.
    fn column(&mut self, ui: &mut Ui, n: usize, column: Rect, items: &[Item]) -> Option<usize> {
        let view = column.with_min_y(column.top() + TITLE);
        let content = items.len() as f32 * ITEM;
        let inside = ui.rect_contains_pointer(column);
        let scroll = &mut self.scroll[n];
        if self.opening {
            if let Some(row) = items.iter().position(|i| i.open || i.current) {
                let y = row as f32 * ITEM;
                scroll.reveal(view, Rangef::new(y, y + ITEM));
            }
        }
        if let Some((_, item)) = self.reveal_in.take_if(|r| r.0 == n) {
            scroll.reveal(view, item);
        }
        scroll.wheel(ui, view, content, inside);
        let p = ui.painter().with_clip_rect(view);
        let clip = ui.clip_rect();
        ui.set_clip_rect(view);
        let mut pressed = None;
        for (row, item) in items.iter().enumerate() {
            let y = view.top() + row as f32 * ITEM - scroll.at;
            let at = rect(column.left(), y, COLUMN, ITEM);
            if !at.intersects(view) {
                continue;
            }
            let button = ui.interact(at, Id::unique(("station", n, row)), Sense::CLICK);
            let button = button.on_hover_cursor(CursorIcon::PointingHand);
            // The station in use, and the path to it, are filled.
            let (fill, ink) = match (item.current, item.open || button.hovered()) {
                (true, _) => (INK, GROUND),
                (_, true) => (LINE, INK),
                _ => (RAISED, INK),
            };
            p.rect_filled(at, 0.0, fill);
            let second = if item.current { GROUND } else { MUTED };
            let words = face(14.0, if item.current { 700.0 } else { 500.0 }, ink);
            let y = at.center().y;
            let mut end = at.right() - 8.0;
            if item.leads_on {
                icon(
                    &p,
                    rect(end - 14.0, y - 7.0, 14.0, 14.0),
                    icons::CHEVRON_RIGHT,
                    second,
                );
                end -= 16.0;
            }
            if !item.more.is_empty() {
                let small = face(13.0, 500.0, second);
                end = text(&p, At::Right, end, y, &item.more, small).left() - 6.0;
            }
            let room = end - at.left() - 12.0;
            text_within(&p, at.left() + 12.0, y, room, &item.name, words);
            if self.on == Some((n, row)) {
                focus_ring(&p, at.shrink(4.0), 0);
            }
            if button.clicked() {
                pressed = Some(row);
            }
        }
        scroll.bar(ui, Id::unique(("station-bar", n)), view, content, inside);
        ui.set_clip_rect(clip);
        pressed
    }
}
