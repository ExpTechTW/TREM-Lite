//! The PiP window: the headline alone, on top of everything, while the main
//! window is out of sight. With the pointer over it, a way back and a way out.

use egui::{pos2, Id, Rect, Sense, Ui};

use super::{css, face, headline, icon, icons, text, At, GROUND, INK, OVER_DRAG, RAISED};
use crate::core::view::Panel;

pub const SIZE: [f64; 2] = [340.0, 124.0];

pub enum Act {
    /// The window is dragged by its card.
    Drag,
    /// Back to the main window.
    Return,
    Close,
}

pub fn show(ui: &mut Ui, panel: &Panel) -> Option<Act> {
    let all = ui.max_rect();
    let mut act = None;
    let back = ui.interact(all, Id::unique("card"), Sense::DRAG);
    if back.drag_started() {
        act = Some(Act::Drag);
    }
    const BAND: f32 = 30.0;
    let p = ui.painter();
    p.rect_filled(all, 0.0, GROUND);
    if headline::band(p, all.with_max_y(BAND), panel, 14.5) {
        headline::card(p, all.with_min_y(BAND), panel);
    }

    // X11 tells a window that gets the focus where the pointer is, even outside.
    let inside = ui.rect_contains_pointer(all);
    let veil = ui
        .ctx()
        .animate_bool_with_time(Id::unique("veil"), inside, 0.12);
    if veil > 0.0 {
        let mut p = ui.painter().clone();
        p.set_opacity(veil);
        p.rect_filled(all, 0.0, css(0x000000b0));
        let size = egui::vec2(132.0, 40.0);
        let middle = all.center();
        let buttons = [
            (-72.0, icons::EXTERNAL_LINK, "回主視窗", Act::Return),
            (72.0, icons::X, "關閉", Act::Close),
        ];
        for (x, picture, name, does) in buttons {
            let at = Rect::from_center_size(middle + egui::vec2(x, 0.0), size);
            let button = ui.interact(at, Id::unique(name), OVER_DRAG);
            let (fill, ink) = if button.hovered() {
                (INK, GROUND)
            } else {
                (RAISED, INK)
            };
            p.rect_filled(at, 6, fill);
            let left = at.left() + 18.0;
            let glyph =
                Rect::from_center_size(pos2(left + 8.0, at.center().y), egui::vec2(18.0, 18.0));
            icon(&p, glyph, picture, ink);
            text(
                &p,
                At::Left,
                left + 26.0,
                at.center().y,
                name,
                face(14.0, 600.0, ink),
            );
            if button.clicked() {
                act = Some(does);
            }
        }
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::click;

    fn clicked(x: f32, y: f32) -> (Vec<Act>, Vec<Act>) {
        let panel = Panel::default();
        click(SIZE, pos2(x, y), |ui| {
            show(ui, &panel).into_iter().collect()
        })
    }

    #[test]
    fn its_buttons_do_not_drag_the_window() {
        let (pressed, released) = clicked(98.0, 62.0);
        assert!(pressed.is_empty());
        assert!(matches!(released[..], [Act::Return]));
        let (pressed, released) = clicked(242.0, 62.0);
        assert!(pressed.is_empty());
        assert!(matches!(released[..], [Act::Close]));
    }

    #[test]
    fn its_card_drags_the_window() {
        let (pressed, _) = clicked(170.0, 110.0);
        assert!(matches!(pressed[..], [Act::Drag]));
    }
}
