//! What a settings page is made of: titled groups of rows, laid out from the
//! top as they are added.

use egui::{pos2, vec2, Color32, CursorIcon, Id, Painter, Rangef, Rect, Response, Sense, Ui};

use super::icons::{self, Icon};
use super::{
    css, face, focus_ring, icon, icon_with, paragraph, rect, text, text_width, text_within, At,
    Face,
};
use super::{GROUND, INK, LINE, MUTED, RAISED, TROUBLE};

const BOLD: Face = face(15.0, 600.0, INK);
const HINT: Face = face(13.0, 500.0, MUTED);
const LINE_HEIGHT: f32 = 22.0;
const HINT_LINE: f32 = 19.5;
/// Above and below what is in a row.
const PAD: f32 = 11.0;

/// A page being laid out in the window's scrolled part.
pub struct Page<'a> {
    pub ui: &'a mut Ui,
    p: Painter,
    left: f32,
    right: f32,
    /// Where the next thing goes.
    pub y: f32,
    first_group: bool,
    first_row: bool,
    opacity: f32,
    /// What has just got the keyboard's focus.
    pub focused: Option<Rangef>,
}

/// A row: its box, and where its control ends.
#[derive(Clone, Copy)]
pub struct Row {
    pub at: Rect,
    pub right: f32,
}

impl<'a> Page<'a> {
    pub fn new(ui: &'a mut Ui, view: Rect, top: f32) -> Self {
        let p = ui.painter().with_clip_rect(view);
        ui.set_clip_rect(view);
        Self {
            ui,
            p,
            left: view.left() + 32.0,
            right: view.right() - 32.0,
            y: top + 8.0,
            first_group: true,
            first_row: true,
            opacity: 1.0,
            focused: None,
        }
    }

    pub fn group(&mut self, title: &str, note: Option<&str>, rows: impl FnOnce(&mut Self)) {
        if !std::mem::take(&mut self.first_group) {
            self.y += 30.0;
        }
        let bold = face(17.0, 700.0, INK);
        text(&self.p, At::Left, self.left, self.y + 12.0, title, bold);
        self.y += 26.0;
        if let Some(note) = note {
            let width = self.right - self.left;
            let at = pos2(self.left, self.y);
            self.y += paragraph(&self.p, at, width, HINT_LINE, note, HINT);
        }
        self.y += 4.0;
        self.first_row = true;
        rows(self);
    }

    /// A row with its label, and room for a control of this size.
    pub fn row(&mut self, label: &str, hint: Option<&str>, control: [f32; 2]) -> Row {
        let border = if std::mem::take(&mut self.first_row) {
            0.0
        } else {
            1.0
        };
        let (left, right) = (self.left, self.right);
        let top = self.y + border;
        let width = right - control[0] - 16.0 - left;
        let text_top = top + PAD;
        let mut p = self.p.clone();
        p.set_opacity(self.opacity);
        let hint_height = match hint {
            Some(hint) => {
                let at = pos2(left, text_top + LINE_HEIGHT);
                paragraph(&p, at, width, HINT_LINE, hint, HINT)
            }
            None => 0.0,
        };
        let inner = (LINE_HEIGHT + hint_height).max(control[1]);
        let height = inner + 2.0 * PAD + border;
        let at = Rect::from_min_max(pos2(left, self.y), pos2(right, self.y + height));
        let middle = if hint.is_some() {
            text_top + LINE_HEIGHT / 2.0
        } else {
            at.center().y + border / 2.0
        };
        text(&p, At::Left, left, middle, label, BOLD);
        if border > 0.0 {
            let line = Rect::from_min_size(at.min, vec2(at.width(), 1.0));
            p.rect_filled(line, 0.0, css(0xffffff17));
        }
        self.y += height;
        let at = Rect::from_min_max(pos2(at.left(), top), at.max);
        Row { at, right }
    }

    /// Presses on a control, and its focus.
    pub fn press(&mut self, at: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
        let response = self.ui.interact(at, Id::unique(id), Sense::click());
        if response.gained_focus() {
            self.focused = Some(at.y_range().expand(20.0));
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A row with a switch; a sound's has its 試聽 beside it. What it was
    /// switched to.
    pub fn toggle(&mut self, label: &str, hint: Option<&str>, on: bool) -> Option<bool> {
        self.toggle_with(label, hint, on, 0.0).0
    }

    fn toggle_with(
        &mut self,
        label: &str,
        hint: Option<&str>,
        on: bool,
        extra: f32,
    ) -> (Option<bool>, Row) {
        let row = self.row(label, hint, [42.0 + extra, 24.0]);
        let at = Rect::from_min_size(
            pos2(row.right - 42.0, row.at.center().y - 12.0),
            vec2(42.0, 24.0),
        );
        // The label is as good a place to press as the switch.
        let rest = Rect::from_min_max(row.at.min, pos2(at.left() - 16.0 - extra, row.at.bottom()));
        let id = Id::unique((label, "label"));
        let named = self.ui.interact(rest, id, Sense::CLICK);
        let named = named.on_hover_cursor(CursorIcon::PointingHand).clicked();
        let switch = self.press(at, label);
        let ctx = self.ui.ctx().clone();
        let t = ctx.animate_bool_with_time(Id::unique((label, "knob")), on, 0.15);
        let mut p = self.p.clone();
        p.set_opacity(self.opacity);
        p.rect_filled(at, 12, RAISED.lerp_to_gamma(INK, t));
        let knob = at.left_center() + vec2(12.0 + 18.0 * t, 0.0);
        p.circle_filled(knob, 8.5, MUTED.lerp_to_gamma(GROUND, t));
        if switch.has_focus() {
            focus_ring(&p, at.expand(3.0), 15);
        }
        ((named || switch.clicked()).then_some(!on), row)
    }

    /// A sound's row: its switch, and whether 試聽 was pressed.
    pub fn sound(&mut self, label: &str, hint: &str, on: bool) -> (Option<bool>, bool) {
        let (switched, row) = self.toggle_with(label, Some(hint), on, 84.0);
        let size = vec2(68.0, 32.0);
        let min = pos2(row.right - 126.0, row.at.center().y - size.y / 2.0);
        let at = Rect::from_min_size(min, size);
        let button = self.press(at, (label, "preview"));
        let (fill, ink) = if button.hovered() {
            (LINE, INK)
        } else {
            (RAISED, INK)
        };
        self.p.rect_filled(at, 6, fill);
        let y = at.center().y;
        let play = rect(at.left() + 11.0, y - 5.5, 11.0, 11.0);
        icon_with(&self.p, play, icons::PLAY, ink, 2.0, true);
        text(
            &self.p,
            At::Left,
            at.left() + 28.0,
            y,
            "試聽",
            face(14.0, 600.0, ink),
        );
        if button.has_focus() {
            focus_ring(&self.p, at.expand(3.0), 8);
        }
        (switched, button.clicked())
    }

    /// How wide a button with this on it is.
    pub fn button_width(&self, label: &str, picture: Option<Icon>) -> f32 {
        let picture = if picture.is_some() { 24.0 } else { 0.0 };
        text_width(&self.p, label, face(14.0, 600.0, INK)) + 26.0 + picture
    }

    /// A button whose right edge is `right`.
    pub fn button(&mut self, row: Row, right: f32, label: &str, picture: Option<Icon>) -> bool {
        self.button_in(row, right, label, picture, INK)
    }

    pub fn danger_button(&mut self, row: Row, right: f32, label: &str) -> bool {
        self.button_in(row, right, label, None, TROUBLE)
    }

    fn button_in(
        &mut self,
        row: Row,
        right: f32,
        label: &str,
        picture: Option<Icon>,
        ink: Color32,
    ) -> bool {
        let width = self.button_width(label, picture);
        let y = row.at.center().y;
        let at = rect(right - width, y - 16.0, width, 32.0);
        let button = self.press(at, label);
        let fill = if button.hovered() { LINE } else { RAISED };
        self.p.rect_filled(at, 6, fill);
        if let Some(picture) = picture {
            icon(
                &self.p,
                rect(at.left() + 12.0, y - 9.0, 18.0, 18.0),
                picture,
                ink,
            );
        }
        let word = face(14.0, 600.0, ink);
        text(&self.p, At::Right, at.right() - 13.0, y, label, word);
        if button.has_focus() {
            focus_ring(&self.p, at.expand(3.0), 8);
        }
        button.clicked()
    }

    /// A few choices side by side, the one in force filled. The one pressed.
    pub fn choice(&mut self, row: Row, words: &[&str], chosen: usize) -> Option<usize> {
        let bold = face(14.0, 600.0, INK);
        let widths: Vec<f32> = words
            .iter()
            .map(|w| text_width(&self.p, w, bold) + 26.0)
            .collect();
        let y = row.at.center().y;
        let mut x = row.right - widths.iter().sum::<f32>();
        self.p.rect_filled(
            Rect::from_min_max(pos2(x, y - 16.0), pos2(row.right, y + 16.0)),
            6,
            RAISED,
        );
        let mut pressed = None;
        for (n, (word, width)) in words.iter().zip(widths).enumerate() {
            let at = rect(x, y - 16.0, width, 32.0);
            let button = self.press(at, ("choice", *word));
            let (fill, ink) = match (n == chosen, button.hovered()) {
                (true, _) => (INK, GROUND),
                (_, true) => (LINE, INK),
                _ => (Color32::TRANSPARENT, INK),
            };
            self.p.rect_filled(at, 6, fill);
            let center = at.center();
            text(
                &self.p,
                At::Center,
                center.x,
                center.y,
                word,
                bold.color(ink),
            );
            if button.has_focus() {
                focus_ring(&self.p, at.expand(3.0), 8);
            }
            if button.clicked() {
                pressed = Some(n);
            }
            x += width;
        }
        pressed
    }

    /// Written at the right end of a row.
    pub fn value(&mut self, row: Row, right: f32, value: &str) {
        let muted = face(14.0, 400.0, MUTED);
        text(&self.p, At::Right, right, row.at.center().y, value, muted);
    }

    pub fn link(&mut self, row: Row, label: &str) -> bool {
        let y = row.at.center().y;
        let at = text(&self.p, At::Right, row.right, y, label, BOLD);
        let link = self.press(at, label);
        let weight = if link.hovered() { 2.0 } else { 1.0 };
        let line = Rect::from_min_size(at.left_bottom(), vec2(at.width(), weight));
        self.p.rect_filled(line, 0.0, INK);
        if link.has_focus() {
            focus_ring(&self.p, at.expand(4.0), 4);
        }
        link.clicked()
    }

    /// A field with an arrow down that opens a menu.
    pub fn field(&mut self, row: Row, width: f32, value: &str, open: bool) -> Response {
        let y = row.at.center().y;
        let at = rect(row.right - width, y - 17.0, width, 34.0);
        let field = self.press(at, "field");
        let fill = if open || field.hovered() {
            LINE
        } else {
            RAISED
        };
        self.p.rect_filled(at, 6, fill);
        let words = face(14.0, 600.0, INK);
        text_within(&self.p, at.left() + 13.0, y, width - 45.0, value, words);
        let arrow = rect(at.right() - 26.0, y - 7.0, 15.0, 15.0);
        icon(&self.p, arrow, icons::CHEVRON_DOWN, INK);
        if field.has_focus() {
            focus_ring(&self.p, at.expand(3.0), 8);
        }
        field
    }

    /// How wide a field's or a button's word is.
    pub fn text_width(&self, text: &str) -> f32 {
        text_width(&self.p, text, face(14.0, 600.0, INK))
    }

    /// Rows that open and close with the one above them. `t` is how open.
    pub fn dependent(&mut self, t: f32, rows: impl FnOnce(&mut Self)) {
        if t <= 0.0 {
            return;
        }
        let top = self.y;
        let (all, whole) = (self.ui.clip_rect(), self.p.clone());
        self.opacity = t;
        // How tall it is when open comes out only once it is painted.
        let id = Id::unique("dependent");
        let height = self.ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let shown = all.with_max_y(all.bottom().min(top + height * t));
        self.p.set_clip_rect(shown);
        self.ui.set_clip_rect(shown);
        if t < 1.0 {
            self.ui.disable();
        }
        rows(self);
        self.ui.data_mut(|d| d.insert_temp(id, self.y - top));
        self.y = top + height * t;
        self.opacity = 1.0;
        self.p = whole;
        self.ui.set_clip_rect(all);
    }
}
