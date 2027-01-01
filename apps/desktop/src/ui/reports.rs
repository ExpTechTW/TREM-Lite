//! The earthquake reports, down the right side: the latest one large, then the
//! rest, each led by its strongest level.

use egui::{CursorIcon, Id, Painter, Rect, Sense, Stroke, StrokeKind, Ui};

use super::main_window::Act;
use super::{cell, face, focus_ring, rect, text, text_width, text_within, At, Scroll};
use super::{GROUND, INK, LINE, MUTED, RAISED, ROW};
use crate::core::text::{minute, place};
use crate::core::types::Report;
use crate::core::view::Panel;

pub const WIDTH: f32 = 304.0;
const LATEST: f32 = 104.0;
const REST: f32 = 58.0;

pub fn draw(ui: &mut Ui, list: Rect, scroll: &mut Scroll, panel: &Panel, acts: &mut Vec<Act>) {
    let survey = panel.survey.is_some();
    let count = panel.reports.len() + usize::from(survey);
    let content = match count {
        0 => 0.0,
        n => LATEST + 1.0 + (n - 1) as f32 * (REST + 1.0),
    };
    // Over the map: it takes the wheel and the clicks.
    ui.interact(list, Id::unique("reports"), Sense::CLICK | Sense::DRAG);
    let inside = ui.rect_contains_pointer(list);
    scroll.wheel(ui, list, content, inside);
    let p = ui.painter().with_clip_rect(list);
    p.rect_filled(list, 0.0, GROUND);
    if count == 0 {
        let (x, y) = (list.center().x, list.top() + 40.0);
        text(
            &p,
            At::Center,
            x,
            y,
            "地震報告載入中",
            face(14.0, 500.0, MUTED),
        );
    }

    let clip = ui.clip_rect();
    ui.set_clip_rect(list);
    let mut y = list.top() - scroll.at;
    let mut slot = |height: f32| {
        let at = rect(list.left(), y, list.width(), height);
        y += height + 1.0;
        at
    };
    if let Some((time, level)) = panel.survey {
        let at = slot(LATEST);
        p.rect_filled(at, 0.0, ROW);
        latest(&p, at, level, "震源調查中", time);
        let words = face(14.0, 500.0, INK);
        text(
            &p,
            At::Left,
            at.left() + 90.0,
            at.top() + 79.0,
            "地震報告稍後發布",
            words,
        );
    }
    for (n, report) in panel.reports.iter().enumerate() {
        let first = n == 0 && !survey;
        let at = slot(if first { LATEST } else { REST });
        if !at.intersects(list) {
            continue;
        }
        row(ui, &p, at, report, first, panel, acts);
    }
    scroll.bar(ui, Id::unique("reports-bar"), list, content, inside);
    ui.set_clip_rect(clip);
}

fn row(
    ui: &mut Ui,
    p: &Painter,
    at: Rect,
    report: &Report,
    first: bool,
    panel: &Panel,
    acts: &mut Vec<Act>,
) {
    let replayed = panel.replayed.as_deref() == Some(&report.id);
    // One of TREM's own has a page of what it detected.
    let page = if report.trem != 0 { "檢知" } else { "報告" };
    let replay = if replayed { "停止" } else { "重播" };
    let y = if first {
        at.top() + 79.0
    } else {
        at.center().y
    };
    let mut right = at.right() - 12.0;
    let buttons = [replay, page].map(|word| {
        let button = rect(right - 48.0, y - 15.0, 48.0, 30.0);
        right -= 54.0;
        let id = Id::unique(("report", word == page, &report.id));
        (word, button, ui.interact(button, id, Sense::click()))
    });
    let over = ui.rect_contains_pointer(at);
    let active = over || buttons.iter().any(|b| b.2.has_focus());

    p.rect_filled(at, 0.0, if over { RAISED } else { ROW });
    let level = report.int.clamp(0, 9) as u8;
    if first {
        latest(p, at, level, place(&report.loc), report.time);
        if !active {
            measures(p, at, report);
        }
    } else {
        let left = at.left() + 48.0;
        cell(p, at.with_max_x(left), level, 25.0);
        let room = if active { right - left - 14.0 } else { 150.0 };
        let name = face(16.0, 700.0, INK);
        text_within(
            p,
            left + 12.0,
            at.top() + 20.0,
            room,
            place(&report.loc),
            name,
        );
        let small = face(13.0, 500.0, MUTED);
        text_within(
            p,
            left + 12.0,
            at.top() + 41.0,
            room,
            &minute(report.time),
            small,
        );
        if !active {
            size_and_depth(p, at, report);
        }
    }
    for (word, button, response) in buttons {
        if !active {
            continue;
        }
        let hovered = response.hovered();
        let (fill, ink) = if hovered { (INK, GROUND) } else { (LINE, INK) };
        p.rect_filled(button, 6, fill);
        let center = button.center();
        text(
            p,
            At::Center,
            center.x,
            center.y,
            word,
            face(14.0, 600.0, ink),
        );
        if response.has_focus() {
            focus_ring(p, button.expand(3.0), 8);
        }
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            acts.push(if word == page {
                Act::OpenReport(report.clone())
            } else {
                Act::Replay(report.clone())
            });
        }
    }
    if replayed {
        p.rect_stroke(at, 0.0, Stroke::new(2.0, INK), StrokeKind::Inside);
    }
}

fn magnitude(report: &Report) -> String {
    if report.mag == 0.0 {
        "M --".into()
    } else {
        format!("M {:.1}", report.mag)
    }
}

/// The large row's level, place and time.
fn latest(p: &Painter, at: Rect, level: u8, title: &str, time: i64) {
    cell(p, at.with_max_x(at.left() + 76.0), level, 44.0);
    let x = at.left() + 90.0;
    let width = at.right() - x - 10.0;
    text_within(p, x, at.top() + 25.0, width, title, face(23.0, 700.0, INK));
    let small = face(13.0, 500.0, MUTED);
    text(p, At::Left, x, at.top() + 51.0, &minute(time), small);
}

fn measures(p: &Painter, at: Rect, report: &Report) {
    let (x, y) = (at.left() + 90.0, at.top() + 79.0);
    let end = text_size(p, x, y, report, 20.0) + 14.0;
    let depth = format!("深度 {} 公里", report.depth);
    text(p, At::Left, end, y, &depth, face(14.0, 500.0, INK));
}

/// The magnitude from `x`; where it ends. That of a numbered earthquake, one
/// felt widely, is on white.
fn text_size(p: &Painter, x: f32, y: f32, report: &Report, size: f32) -> f32 {
    let words = magnitude(report);
    let bold = face(size, 700.0, INK);
    if !report.numbered() {
        return text(p, At::Left, x, y, &words, bold).right();
    }
    let width = text_width(p, &words, bold) + 12.0;
    let height = size + 6.0;
    p.rect_filled(rect(x, y - height / 2.0, width, height), 0.0, INK);
    text(p, At::Left, x + 6.0, y, &words, bold.color(GROUND));
    x + width
}

fn size_and_depth(p: &Painter, at: Rect, report: &Report) {
    let right = at.right() - 12.0;
    let width = text_width(p, &magnitude(report), face(17.0, 700.0, INK));
    let pad = if report.numbered() { 12.0 } else { 0.0 };
    text_size(p, right - width - pad, at.top() + 20.0, report, 17.0);
    let depth = format!("{} 公里", report.depth);
    let small = face(13.0, 500.0, MUTED);
    text(p, At::Right, right, at.top() + 41.0, &depth, small);
}
