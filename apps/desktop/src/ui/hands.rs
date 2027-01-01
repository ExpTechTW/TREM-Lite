//! The map under the hand.

use egui::{CursorIcon, Event, Id, Key, MouseWheelUnit, PointerButton, Pos2, Rect, Sense, Ui};

use crate::core::lock;
use crate::map::Map;

/// Moves the map by the pointer and the keyboard. Any of it keeps the app's
/// hands off the map until the locate button.
pub fn hands(ui: &mut Ui, all: Rect, map: &mut Map) {
    let back = ui.interact(all, Id::unique("map"), Sense::CLICK | Sense::DRAG);
    let camera = &mut map.camera;
    let at = |p: Pos2| [f64::from(p.x), f64::from(p.y)];

    let down = back.is_pointer_button_down_on();
    if down && ui.input(|i| i.pointer.any_pressed()) {
        lock(if ui.input(|i| i.any_touches()) {
            "觸控"
        } else {
            "點擊"
        });
    }
    map.held = down;
    if back.dragged_by(PointerButton::Primary) {
        let moved = back.drag_delta();
        if moved != egui::Vec2::ZERO {
            camera.drag([f64::from(moved.x), f64::from(moved.y)]);
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    if back.drag_stopped_by(PointerButton::Primary) {
        let speed = ui.input(|i| i.pointer.velocity());
        camera.release([f64::from(speed.x), f64::from(speed.y)]);
    }
    if back.double_clicked() {
        if let Some(point) = back.interact_pointer_pos() {
            let out = ui.input(|i| i.modifiers.shift);
            camera.wheel(if out { -1.0 } else { 1.0 }, at(point));
        }
    }

    if let Some(point) = back.hover_pos().filter(|_| back.contains_pointer()) {
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::MouseWheel { unit, delta, .. } if delta.y != 0.0 => {
                    lock("捲動縮放");
                    // A wheel's notch, or a finger's way over a touch pad.
                    let (amount, rate) = match unit {
                        MouseWheelUnit::Point => (delta.y, 100.0),
                        MouseWheelUnit::Line => (delta.y * 100.0, 450.0),
                        MouseWheelUnit::Page => (delta.y * 400.0, 450.0),
                    };
                    let amount = f64::from(amount);
                    let factor = 2.0 / (1.0 + (-amount.abs() / rate).exp());
                    let by = factor.log2() * amount.signum();
                    if unit == MouseWheelUnit::Point {
                        camera.zoom_about(by, at(point));
                    } else {
                        camera.wheel(by, at(point));
                    }
                }
                Event::Zoom(factor) if factor > 0.0 => {
                    lock("操作");
                    camera.zoom_about(f64::from(factor).log2(), at(point));
                }
                _ => {}
            }
        }
    }
    if let Some(touch) = ui.input(|i| i.multi_touch()) {
        lock("觸控");
        let by = f64::from(touch.zoom_delta).log2();
        camera.zoom_about(by, at(touch.center_pos));
    }

    const STEP: f64 = 100.0;
    let keys = [
        (Key::ArrowLeft, [STEP, 0.0], 0.0),
        (Key::ArrowRight, [-STEP, 0.0], 0.0),
        (Key::ArrowUp, [0.0, STEP], 0.0),
        (Key::ArrowDown, [0.0, -STEP], 0.0),
        (Key::Plus, [0.0, 0.0], 1.0),
        (Key::Equals, [0.0, 0.0], 1.0),
        (Key::Minus, [0.0, 0.0], -1.0),
    ];
    for (key, shift, zoom) in keys {
        if ui.input(|i| i.key_pressed(key)) {
            lock("操作");
            if zoom == 0.0 {
                camera.drag(shift);
            } else {
                camera.wheel(zoom, at(all.center()));
            }
        }
    }
}
