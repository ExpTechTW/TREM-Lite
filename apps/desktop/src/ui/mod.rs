//! What is painted into the windows, over the map and beside it.
//!
//! One rule holds the look together: colour belongs to intensity and to alarm.
//! Whatever is coloured on screen is shaking, or stops the app from telling of
//! it; the panels, the controls and their states are greys and white. And what
//! is data has square corners, what can be pressed has round ones.

mod controls;
mod hands;
pub mod headline;
#[allow(clippy::approx_constant)]
pub mod icons;
pub mod main_window;
pub mod pip;
mod reports;
mod ruler;
pub mod settings;
mod station_menu;
pub mod stations;

use std::sync::Arc;

use egui::epaint::text::VariationCoords;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Galley, Id, Painter, Pos2, Rangef, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextFormat, Ui,
};

use crate::core::level;
use icons::Icon;

/// `0xRRGGBBAA`, as a style sheet writes it.
pub const fn css(rgba: u32) -> Color32 {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

pub const fn rgb(rgb: u32) -> Color32 {
    css(rgb << 8 | 0xff)
}

/// Under everything: the map's own, where there is no land.
pub const GROUND: Color32 = rgb(0x1f2025);
/// Over the map.
pub const PANEL: Color32 = css(0x2a2c33f2);
/// The bar along the bottom, and the settings' list of pages.
pub const BAR: Color32 = rgb(0x26282e);
/// A row of a list, and one under the pointer.
pub const ROW: Color32 = rgb(0x30333b);
pub const RAISED: Color32 = rgb(0x3c404b);
pub const LINE: Color32 = rgb(0x4a4e59);
pub const INK: Color32 = rgb(0xf2f3f5);
pub const MUTED: Color32 = rgb(0xa8adb8);
/// Something keeps the app from hearing of an earthquake.
pub const TROUBLE: Color32 = rgb(0xff6b61);

/// Set up a window's fonts and the look of the few ready-made widgets.
pub fn prepare(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &[u8]); 2] = [
        (
            "Manrope",
            include_bytes!("../../assets/fonts/Manrope-subset.ttf"),
        ),
        (
            "Noto Sans TC",
            include_bytes!("../../assets/fonts/NotoSansTC-subset.ttf"),
        ),
    ];
    for (name, bytes) in faces {
        let data = Arc::new(FontData::from_static(bytes));
        fonts.font_data.insert(name.into(), data);
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals.panel_fill = GROUND;
        style.visuals.window_fill = RAISED;
        style.visuals.window_stroke = Stroke::NONE;
        style.visuals.override_text_color = Some(INK);
        style.visuals.menu_corner_radius = CornerRadius::same(6);
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.35;
        for id in style.text_styles.values_mut() {
            id.size = 13.0;
        }
        style.spacing.scroll = egui::style::ScrollStyle::floating();
    });
    // The windows' scale is the system's alone.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

// ─── text ───────────────────────────────────────────────────────────────────

/// How text looks: its size in points, weight and colour.
#[derive(Clone, Copy)]
pub struct Face {
    pub size: f32,
    pub weight: f32,
    pub color: Color32,
}

pub const fn face(size: f32, weight: f32, color: Color32) -> Face {
    Face {
        size,
        weight,
        color,
    }
}

impl Face {
    pub const fn color(self, color: Color32) -> Self {
        Self { color, ..self }
    }

    pub fn format(self) -> TextFormat {
        TextFormat {
            font_id: FontId::proportional(self.size),
            color: self.color,
            coords: VariationCoords::new([(b"wght", self.weight)]),
            ..TextFormat::default()
        }
    }
}

fn galley(p: &Painter, text: &str, face: Face, wrap: TextWrapping) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.into(), face.format());
    job.wrap = wrap;
    p.layout_job(job)
}

/// Where along a line the point given to [`text`] is.
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Left,
    Center,
    Right,
}

/// One line of text. `y` is its middle.
pub fn text(p: &Painter, at: At, x: f32, y: f32, text: &str, face: Face) -> Rect {
    let galley = galley(p, text, face, TextWrapping::no_max_width());
    let anchor = match at {
        At::Left => Align2::LEFT_CENTER,
        At::Center => Align2::CENTER_CENTER,
        At::Right => Align2::RIGHT_CENTER,
    };
    let rect = anchor.anchor_size(pos2(x, y), galley.size());
    p.galley(rect.min, galley, face.color);
    rect
}

/// One line of text, cut off with an ellipsis where it would be wider.
pub fn text_within(p: &Painter, x: f32, y: f32, width: f32, text: &str, face: Face) -> Rect {
    let galley = galley(p, text, face, TextWrapping::truncate_at_width(width));
    let rect = Align2::LEFT_CENTER.anchor_size(pos2(x, y), galley.size());
    p.galley(rect.min, galley, face.color);
    rect
}

pub fn text_width(p: &Painter, text: &str, face: Face) -> f32 {
    let galley = galley(p, text, face, TextWrapping::no_max_width());
    galley.size().x
}

/// An intensity level by its middle: the digit, and its sign raised beside it,
/// which is drawn, for no font at hand has it.
pub fn level_label(p: &Painter, at: At, x: f32, y: f32, level: u8, face: Face) {
    let label = level::LABELS[usize::from(level.min(9))];
    let digit = &label[..1];
    let sign = label.chars().nth(1);
    let gap = 0.43 * face.size;
    let width = text_width(p, digit, face) + if sign.is_some() { gap } else { 0.0 };
    let left = match at {
        At::Left => x,
        At::Center => x - width / 2.0,
        At::Right => x - width,
    };
    let digit = text(p, At::Left, left, y, digit, face);
    let Some(sign) = sign else { return };
    let middle = pos2(digit.right() + gap / 2.0, y - 0.21 * face.size);
    let thick = face.size * if face.weight >= 600.0 { 0.1 } else { 0.075 };
    let long = 0.35 * face.size;
    let bar = |size| {
        p.rect_filled(Rect::from_center_size(middle, size), 0.0, face.color);
    };
    bar(vec2(long, thick));
    if sign == '⁺' {
        bar(vec2(thick, long));
    }
}

// ─── shapes ─────────────────────────────────────────────────────────────────

pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(width, height))
}

/// What an intensity level is written with, and on.
pub fn level_colors(level: u8) -> (Color32, Color32) {
    let level = level.min(9);
    let on = rgb(level::COLORS[usize::from(level)]);
    let text = if level::bright(level) {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    (on, text)
}

/// An intensity level on its colour.
pub fn cell(p: &Painter, at: Rect, level: u8, size: f32) {
    let (on, ink) = level_colors(level);
    p.rect_filled(at, 0.0, on);
    let center = at.center();
    level_label(
        p,
        At::Center,
        center.x,
        center.y,
        level,
        face(size, 700.0, ink),
    );
}

/// What a button on a part that drags the window is sensitive to. Such a part
/// has the system move the window as soon as it is pressed, and the button never
/// hears that the pointer was let go; so the button takes the drag from it.
pub const OVER_DRAG: Sense = Sense::CLICK.union(Sense::FOCUSABLE).union(Sense::DRAG);

/// A small button with a word on it, filled when `on`; its width goes by the
/// word. `right` is its right edge, `y` its middle.
pub fn word_button(ui: &mut Ui, right: f32, y: f32, word: &str, on: bool) -> Response {
    let bold = face(14.0, 600.0, INK);
    let width = text_width(ui.painter(), word, bold) + 24.0;
    let at = rect(right - width, y - 16.0, width, 32.0);
    let button = ui.interact(at, Id::unique(("word", word)), Sense::click());
    let (fill, ink) = match (on, button.hovered()) {
        (true, false) => (INK, GROUND),
        (true, true) => (Color32::WHITE, GROUND),
        (false, true) => (LINE, INK),
        (false, false) => (RAISED, INK),
    };
    let p = ui.painter();
    p.rect_filled(at, 6, fill);
    let center = at.center();
    text(p, At::Center, center.x, center.y, word, bold.color(ink));
    if button.has_focus() {
        focus_ring(p, at.expand(3.0), 8);
    }
    button.on_hover_cursor(CursorIcon::PointingHand)
}

/// An icon filling `at`, in lines of `width` on its 24×24 grid.
pub fn icon(p: &Painter, at: Rect, icon: Icon, color: Color32) {
    icon_with(p, at, icon, color, 2.0, false);
}

pub fn icon_with(p: &Painter, at: Rect, icon: Icon, color: Color32, width: f32, solid: bool) {
    let scale = at.width() / 24.0;
    let stroke = Stroke::new(width * scale, color);
    let place = |&(x, y): &(f32, f32)| at.min + vec2(x, y) * scale;
    for line in icon {
        let mut points: Vec<Pos2> = line.iter().map(place).collect();
        let closed = line.len() > 2 && line.first() == line.last();
        if closed {
            points.pop();
            if solid {
                p.add(Shape::convex_polygon(points.clone(), color, Stroke::NONE));
            }
            p.add(Shape::closed_line(points, stroke));
        } else {
            // Round ends.
            for end in [points[0], points[points.len() - 1]] {
                p.circle_filled(end, stroke.width / 2.0, color);
            }
            p.add(Shape::line(points, stroke));
        }
    }
}

/// Text in lines of `line` points, broken at `width`; how tall it is.
pub fn paragraph(p: &Painter, at: Pos2, width: f32, line: f32, text: &str, face: Face) -> f32 {
    let mut format = face.format();
    format.line_height = Some(line);
    let mut job = LayoutJob::single_section(text.into(), format);
    job.wrap = TextWrapping::wrap_at_width(width);
    let galley = p.layout_job(job);
    let height = galley.size().y;
    p.galley(at, galley, face.color);
    height
}

/// Around what has the keyboard's focus.
pub fn focus_ring(p: &Painter, at: Rect, radius: u8) {
    let ring = Stroke::new(2.0, INK);
    p.rect_stroke(at, radius, ring, StrokeKind::Inside);
}

/// A list scrolled by the wheel, with its bar over the edge while the pointer
/// is on it.
#[derive(Default)]
pub struct Scroll {
    /// How far down, in points.
    pub at: f32,
}

impl Scroll {
    /// Before the content is painted.
    pub fn wheel(&mut self, ui: &Ui, view: Rect, content: f32, inside: bool) {
        if inside {
            self.at -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        let most = (content - view.height()).max(0.0);
        self.at = self.at.clamp(0.0, most);
    }

    /// Scrolls just as far as `item`, given in the content's own points, needs
    /// to be seen.
    pub fn reveal(&mut self, view: Rect, item: Rangef) {
        self.at = self.at.max(item.max - view.height()).min(item.min);
    }

    /// Over the content.
    pub fn bar(&mut self, ui: &mut Ui, id: Id, view: Rect, content: f32, inside: bool) {
        let most = content - view.height();
        if most <= 0.0 {
            return;
        }
        let track = Rect::from_min_max(pos2(view.right() - 8.0, view.top()), view.max);
        let height = (view.height() / content * view.height()).max(20.0);
        let room = view.height() - height;
        let bar = ui.interact(track, id, Sense::CLICK | Sense::DRAG);
        if let Some(at) = bar.interact_pointer_pos() {
            let top = (at.y - track.top() - height / 2.0).clamp(0.0, room);
            self.at = top / room * most;
        }
        let shown = inside || bar.hovered() || bar.dragged();
        let shown = ui.ctx().animate_bool_with_time(id, shown, 0.15);
        if shown > 0.0 {
            let mut p = ui.painter().clone();
            p.set_opacity(shown);
            let top = track.top() + self.at / most * room;
            let thumb = rect(track.right() - 7.0, top, 7.0, height);
            p.rect_filled(thumb.shrink2(vec2(1.0, 2.0)), 3, css(0xffffff8c));
        }
    }
}

/// Quick to start and slow to arrive.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// A window of `size` whose pointer comes to `at`, presses and lets go: what it
/// asks for while it is pressed, and once it is let go.
#[cfg(test)]
pub fn click<A>(
    size: [f64; 2],
    at: Pos2,
    mut show: impl FnMut(&mut Ui) -> Vec<A>,
) -> (Vec<A>, Vec<A>) {
    let ctx = Context::default();
    prepare(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, size.map(|side| side as f32).into());
    let mut time = 0.0;
    let mut frames = |events: Vec<egui::Event>| {
        let mut acts = Vec::new();
        for events in [events, Vec::new()] {
            time += 0.2;
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| acts.extend(show(ui)));
            // Nothing is painted.
            output.textures_delta.clear();
        }
        acts
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frames(vec![egui::Event::PointerMoved(at)]);
    (frames(vec![button(true)]), frames(vec![button(false)]))
}
