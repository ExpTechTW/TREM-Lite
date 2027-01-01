//! What is happening now: a band across the top in the alarm's colour, and
//! under it the warning in force, or where stations are triggered. The PiP
//! window is these two alone.

use egui::{Painter, Rect};

use super::{
    cell, css, face, level_colors, level_label, rect, rgb, text, text_within, At, Color32, INK,
    MUTED, PANEL,
};
use crate::core::text::exact_clock;
use crate::core::types::Eew;
use crate::core::view::{EewCard, Panel, TriggerCard};

/// How tall the two are in the main window.
pub const BAND: f32 = 38.0;
pub const CARD: [f32; 2] = [470.0, 108.0];

struct State {
    color: Color32,
    ink: Color32,
    name: &'static str,
}

const fn state(color: u32, dark_ink: bool, name: &'static str) -> State {
    State {
        color: rgb(color),
        ink: if dark_ink {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
        name,
    }
}

fn state_of(panel: &Panel) -> Option<State> {
    Some(match (&panel.eew, &panel.trigger) {
        (Some(card), _) if card.eew.cancelled() => state(0x000000, false, "地震速報已取消"),
        (Some(card), _) if card.eew.alert() => state(0xe00000, false, "緊急地震速報"),
        (Some(_), _) => state(0xffaa00, true, "地震速報"),
        (None, Some(trigger)) => match trigger.max {
            0 | 1 => state(0x1e9632, false, "弱反應"),
            2 | 3 => state(0xffc800, true, "震動檢測"),
            _ => state(0xc00000, false, "強震檢測"),
        },
        (None, None) => return None,
    })
}

/// The band. Without anything to tell it is not drawn, and says so.
pub fn band(p: &Painter, at: Rect, panel: &Panel, size: f32) -> bool {
    let Some(state) = state_of(panel) else {
        return false;
    };
    p.rect_filled(at, 0.0, state.color);
    let y = at.center().y;
    let bold = face(size, 700.0, state.ink);
    let plain = face(size - 2.0, 600.0, state.ink);
    let left = at.left() + 14.0;
    let name = text(p, At::Left, left, y, state.name, bold);
    if let Some(EewCard { eew, unit }) = &panel.eew {
        let last = if eew.last && !eew.cancelled() {
            "，最終報"
        } else {
            ""
        };
        let number = format!("第 {} 報{last}", eew.serial);
        text(p, At::Left, name.right() + 14.0, y, &number, plain);
        text(p, At::Right, at.right() - 14.0, y, unit, plain);
    }
    true
}

/// The card under the band, filling `at`.
pub fn card(p: &Painter, at: Rect, panel: &Panel) {
    let (level, label) = match (&panel.eew, &panel.trigger) {
        (Some(card), _) => (card.eew.eq.max.clamp(0, 9) as u8, "預估最大"),
        (None, Some(trigger)) => (trigger.max, "檢測最大"),
        (None, None) => return,
    };
    p.rect_filled(at, 0.0, PANEL);
    // Everything is in proportion to its height.
    let k = at.height() / CARD[1];
    let square = rect(at.left(), at.top(), at.height(), at.height());
    let (on, ink) = level_colors(level);
    p.rect_filled(square, 0.0, on);
    let x = square.center().x;
    let small = face(13.0 * k.max(0.92), 600.0, ink);
    text(p, At::Center, x, at.top() + 18.0 * k, label, small);
    let digit = face(62.0 * k, 700.0, ink);
    level_label(p, At::Center, x, at.top() + 65.0 * k, level, digit);

    let beside = at.with_min_x(square.right() + 16.0 * k);
    match (&panel.eew, &panel.trigger) {
        (Some(card), _) => details(p, beside, k, &card.eew),
        (None, Some(trigger)) => places(p, beside, k, trigger),
        (None, None) => {}
    }
}

fn details(p: &Painter, at: Rect, k: f32, eew: &Eew) {
    let ink = if eew.cancelled() { MUTED } else { INK };
    let (x, y) = (at.left(), at.top());
    let place = face(27.0 * k, 700.0, ink);
    let width = at.width() - 12.0;
    text_within(p, x, y + 28.0 * k, width, &eew.eq.loc, place);
    let big = face(23.0 * k, 700.0, ink);
    let small = face(15.0 * k.max(0.9), 500.0, ink);
    let y = y + 60.0 * k;
    let magnitude = format!("M {:.1}", eew.eq.mag);
    let end = text(p, At::Left, x, y, &magnitude, big).right();
    let depth = eew.eq.depth.to_string();
    let end = text(p, At::Left, end + 18.0 * k, y, "深度", small).right();
    let end = text(p, At::Left, end + 6.0 * k, y, &depth, big).right();
    text(p, At::Left, end + 4.0 * k, y, "公里", small);
    let when = format!("{} 發震", exact_clock(eew.eq.time));
    let muted = face(14.0 * k.max(0.88), 500.0, MUTED);
    text(p, At::Left, x, at.top() + 88.0 * k, &when, muted);
}

/// Two columns of four places.
fn places(p: &Painter, at: Rect, k: f32, trigger: &TriggerCard) {
    let column = at.width() / 2.0;
    let face = face(15.0 * k.max(0.9), 600.0, INK);
    for (n, place) in trigger.places.iter().take(8).enumerate() {
        let x = at.left() + (n / 4) as f32 * column;
        let y = at.top() + (18.0 + (n % 4) as f32 * 24.0) * k;
        text_within(p, x, y, column - 8.0, place, face);
    }
}

/// The towns shaken in the last minute, strongest first, up from `corner`.
pub fn ranking(p: &Painter, corner: egui::Pos2, room: f32, panel: &Panel) {
    if panel.ranking.is_empty() {
        return;
    }
    const WIDTH: f32 = 176.0;
    const ROW: f32 = 29.0;
    const TITLE: f32 = 30.0;
    let most = ((room - TITLE) / ROW).clamp(1.0, 8.0) as usize;
    let rows = panel.ranking.len().min(most);
    let height = TITLE + rows as f32 * ROW;
    let at = rect(corner.x - WIDTH, corner.y - height, WIDTH, height);
    p.rect_filled(at, 0.0, PANEL);
    let title = face(13.0, 600.0, MUTED);
    let y = at.top() + TITLE / 2.0;
    text(p, At::Left, at.left() + 10.0, y, "各地震度", title);
    for (n, (level, place)) in panel.ranking.iter().take(rows).enumerate() {
        let y = at.top() + TITLE + n as f32 * ROW;
        cell(p, rect(at.left(), y, 38.0, ROW), *level, 17.0);
        if n > 0 {
            let line = rect(at.left() + 38.0, y, WIDTH - 38.0, 1.0);
            p.rect_filled(line, 0.0, css(0xffffff14));
        }
        let name = face(14.0, 600.0, INK);
        text_within(
            p,
            at.left() + 48.0,
            y + ROW / 2.0,
            WIDTH - 54.0,
            place,
            name,
        );
    }
}
