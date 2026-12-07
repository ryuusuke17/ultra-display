//! Brand colors (from the "UD" monogram: cyan -> deep blue "U", silver "D", on deep navy) and light/dark styles.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Theme};

pub const CYAN: Color32 = Color32::from_rgb(0x00, 0xC6, 0xFF);
pub const BLUE: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
/// Legacy name: the logo's silver (the "D"), which replaced the old violet.
pub const VIOLET: Color32 = Color32::from_rgb(0xA9, 0xB8, 0xE0);

/// Colors used by our own widgets, per theme.
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub card_alt: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub ok_bg: Color32,
    pub warn_bg: Color32,
    pub error_bg: Color32,
    pub info_bg: Color32,
}

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x06, 0x0A, 0x18),
    sidebar: Color32::from_rgb(0x09, 0x0F, 0x22),
    card: Color32::from_rgb(0x0F, 0x16, 0x2E),
    card_alt: Color32::from_rgb(0x15, 0x1E, 0x3B),
    border: Color32::from_rgb(0x20, 0x2B, 0x4D),
    text: Color32::from_rgb(0xE8, 0xEC, 0xF7),
    muted: Color32::from_rgb(0x8E, 0x99, 0xB8),
    accent: Color32::from_rgb(0x1E, 0x8C, 0xFF),
    on_accent: Color32::WHITE,
    ok: Color32::from_rgb(0x34, 0xD3, 0x99),
    warn: Color32::from_rgb(0xFB, 0xBF, 0x24),
    error: Color32::from_rgb(0xF8, 0x71, 0x71),
    ok_bg: Color32::from_rgb(0x0B, 0x2A, 0x24),
    warn_bg: Color32::from_rgb(0x2E, 0x24, 0x0A),
    error_bg: Color32::from_rgb(0x34, 0x12, 0x18),
    info_bg: Color32::from_rgb(0x0B, 0x22, 0x48),
};

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xF4, 0xF6, 0xFB),
    sidebar: Color32::from_rgb(0xEC, 0xEF, 0xF8),
    card: Color32::WHITE,
    card_alt: Color32::from_rgb(0xF1, 0xF4, 0xFB),
    border: Color32::from_rgb(0xDD, 0xE3, 0xF0),
    text: Color32::from_rgb(0x0E, 0x14, 0x30),
    muted: Color32::from_rgb(0x5A, 0x64, 0x82),
    accent: Color32::from_rgb(0x00, 0x6E, 0xE6),
    on_accent: Color32::WHITE,
    ok: Color32::from_rgb(0x0F, 0x9D, 0x6B),
    warn: Color32::from_rgb(0xB4, 0x63, 0x08),
    error: Color32::from_rgb(0xD0, 0x2B, 0x2B),
    ok_bg: Color32::from_rgb(0xE3, 0xF7, 0xEE),
    warn_bg: Color32::from_rgb(0xFE, 0xF3, 0xDC),
    error_bg: Color32::from_rgb(0xFD, 0xE7, 0xE7),
    info_bg: Color32::from_rgb(0xE6, 0xF1, 0xFF),
};

pub fn palette(ctx: &egui::Context) -> Palette {
    match ctx.theme() {
        Theme::Dark => DARK,
        Theme::Light => LIGHT,
    }
}

fn visuals(p: &Palette, dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card_alt;
    v.faint_bg_color = p.card_alt;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0_f32, p.on_accent);
    v.window_rounding = Rounding::same(12.0);
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;

    let r = Rounding::same(8.0);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.noninteractive.rounding = r;
    for (state, fill) in [
        (&mut w.inactive, p.card_alt),
        (&mut w.hovered, p.border),
        (&mut w.active, p.border),
        (&mut w.open, p.card_alt),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.rounding = r;
        state.fg_stroke = Stroke::new(1.0_f32, p.text);
        state.bg_stroke = Stroke::new(1.0_f32, p.border);
    }
    w.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    w.inactive.bg_stroke = Stroke::NONE;
    v
}

pub fn install(ctx: &egui::Context) {
    ctx.set_visuals_of(Theme::Dark, visuals(&DARK, true));
    ctx.set_visuals_of(Theme::Light, visuals(&LIGHT, false));
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = egui::vec2(8.0, 8.0);
            s.spacing.button_padding = egui::vec2(14.0, 7.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.slider_width = 260.0;
            s.text_styles = [
                (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
                (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
                (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
                (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
                (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            ]
            .into();
        });
    }
}

/// Horizontal cyan -> blue -> silver bar, like the logo.
pub fn brand_gradient(painter: &egui::Painter, rect: egui::Rect) {
    let mut mesh = egui::Mesh::default();
    let stops = [(0.0, CYAN), (0.5, BLUE), (1.0, VIOLET)];
    for (i, (t, c)) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * t;
        mesh.colored_vertex(egui::pos2(x, rect.top()), *c);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), *c);
        if i > 0 {
            let b = (i as u32 - 1) * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 2, b + 3);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}
