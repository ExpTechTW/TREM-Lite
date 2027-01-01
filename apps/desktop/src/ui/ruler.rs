//! The intensity scale down the left edge, as an instrument: its cells light
//! up to the strongest level observed now, and what is known is pinned to it
//! where it belongs — the chosen station's reading, the strongest acceleration
//! observed, and the strongest level a warning expects. It is the map's legend
//! as well: each cell's edge always has the level's colour.

use egui::{pos2, Painter, Rect, Shape, Stroke};

use super::{
    face, level_colors, level_label, rect, text, text_width, text_within, At, Color32, Face,
    GROUND, INK, LINE, MUTED, PANEL,
};
use crate::core::view::{Panel, View};

pub const WIDTH: f32 = 50.0;
const TITLE: f32 = 26.0;
/// Between two tags.
const GAP: f32 = 6.0;

/// Where a measured intensity is on the scale, in cells from its foot. A cell
/// is one level: a whole unit up to 4.5, half a one between the two 5s and the
/// two 6s.
fn along(i: f64) -> f32 {
    let at = if i < 4.5 {
        i + 0.5
    } else if i < 6.5 {
        5.0 + (i - 4.5) * 2.0
    } else {
        9.0 + (i - 6.5)
    };
    at.clamp(0.15, 9.85) as f32
}

struct Tag {
    /// Where it points.
    y: f32,
    title: String,
    value: String,
    /// The user's own station stands out.
    own: bool,
}

const TITLE_FACE: Face = face(15.0, 700.0, INK);
const VALUE_FACE: Face = face(13.0, 600.0, MUTED);

pub fn draw(p: &Painter, top: f32, bottom: f32, view: &View) {
    let panel = &view.panel;
    let step = ((bottom - top - TITLE) / 10.0).clamp(24.0, 44.0);
    let head = bottom - 10.0 * step;
    let all = Rect::from_min_max(pos2(0.0, head - TITLE), pos2(WIDTH, bottom));
    p.rect_filled(all, 0.0, PANEL);
    let small = face(13.0, 600.0, MUTED);
    text(
        p,
        At::Center,
        WIDTH / 2.0,
        head - TITLE / 2.0,
        "震度",
        small,
    );

    for level in 0..10u8 {
        let y = bottom - f32::from(level + 1) * step;
        let at = rect(0.0, y, WIDTH, step - 1.0);
        let (on, ink) = level_colors(level);
        let lit = level <= panel.max_level;
        let (ink, weight) = if lit { (ink, 700.0) } else { (MUTED, 600.0) };
        let fill = if lit { WIDTH } else { 8.0 };
        p.rect_filled(at.with_max_x(fill), 0.0, on);
        let center = at.center();
        // Beside the colour rather than on its edge.
        let x = if lit { center.x } else { center.x + 4.0 };
        level_label(p, At::Center, x, center.y, level, face(18.0, weight, ink));
    }

    let middle = |level: u8| bottom - (f32::from(level) + 0.5) * step;
    let mut tags = vec![station(panel, |i| bottom - along(i) * step)];
    tags.push(Tag {
        y: middle(panel.max_level),
        title: "觀測最大".into(),
        value: format!("{:.2} gal", panel.max_pga),
        own: false,
    });
    if view.map.expected > 0 {
        tags.push(Tag {
            y: middle(view.map.expected.min(9)),
            // The app's own estimate, which colours the map; the headline's
            // 預估最大 is the agency's, and the two can differ.
            title: "地圖預估".into(),
            value: "各鄉鎮最大".into(),
            own: false,
        });
    }
    place(p, tags, bottom - 8.0);
}

fn station(panel: &Panel, at: impl Fn(f64) -> f32) -> Tag {
    let (y, title, value) = match &panel.station {
        Some(s) => {
            // Not "-0.0".
            let i = (s.i * 10.0).round() / 10.0 + 0.0;
            let value = format!("震度 {i:.1}　{:.2} gal", s.pga);
            (at(s.i), s.place.clone(), value)
        }
        None => (at(-3.0), "你的測站".into(), "沒有資料".into()),
    };
    Tag {
        y,
        title,
        value,
        own: true,
    }
}

/// Beside where they point, from the foot up, each clear of the one below.
fn place(p: &Painter, mut tags: Vec<Tag>, mut floor: f32) {
    tags.sort_by(|a, b| b.y.total_cmp(&a.y));
    for tag in tags {
        let height = if tag.value.is_empty() { 28.0 } else { 46.0 };
        let y = (tag.y - height / 2.0).min(floor - height);
        floor = y - GAP;
        let width =
            text_width(p, &tag.title, TITLE_FACE).max(text_width(p, &tag.value, VALUE_FACE));
        let at = rect(WIDTH + 14.0, y, width.min(260.0) + 20.0, height);
        let (fill, title, value) = if tag.own {
            (INK, GROUND, rgb_on_light())
        } else {
            (PANEL, INK, MUTED)
        };
        let line = if tag.own { INK } else { LINE };
        let foot = pos2(at.left(), at.center().y);
        // Beside the others', where two of them pass.
        let turn = WIDTH + if tag.own { 9.5 } else { 5.0 };
        let points = vec![
            pos2(WIDTH, tag.y),
            pos2(turn, tag.y),
            pos2(turn, foot.y),
            foot,
        ];
        p.add(Shape::line(points, Stroke::new(2.0, line)));
        p.rect_filled(at, 0.0, fill);
        let x = at.left() + 10.0;
        let first = if tag.value.is_empty() {
            at.center().y
        } else {
            y + 15.5
        };
        text_within(p, x, first, 260.0, &tag.title, TITLE_FACE.color(title));
        text(
            p,
            At::Left,
            x,
            y + 33.0,
            &tag.value,
            VALUE_FACE.color(value),
        );
    }
}

/// Second to what is written in the ground's colour on white.
const fn rgb_on_light() -> Color32 {
    super::rgb(0x4d515c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::level;

    #[test]
    fn a_reading_is_in_the_cell_of_its_level() {
        for tenth in 0..80 {
            let i = f64::from(tenth) / 10.0;
            assert_eq!(along(i) as u8, level::of(i), "at {i}");
        }
        assert_eq!(along(-3.0) as u8, 0);
    }
}
