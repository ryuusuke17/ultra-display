use super::theme::{palette, Palette};
use eframe::egui::{self, Color32, Margin, RichText, Rounding, Sense, Stroke, Ui, Vec2};

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui.ctx());
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(14.0))
        .inner_margin(Margin::same(18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn card_title(ui: &mut Ui, title: &str, subtitle: Option<&str>) {
    let p = palette(ui.ctx());
    ui.label(RichText::new(title).size(16.5).strong().color(p.text));
    if let Some(s) = subtitle {
        ui.label(RichText::new(s).color(p.muted));
    }
    ui.add_space(4.0);
}

pub fn page_title(ui: &mut Ui, title: &str, subtitle: &str) {
    let p = palette(ui.ctx());
    ui.label(RichText::new(title).size(24.0).strong().color(p.text));
    ui.label(RichText::new(subtitle).color(p.muted));
    ui.add_space(10.0);
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> egui::Response {
    let p = palette(ui.ctx());
    ui.label(RichText::new(text.into()).color(p.muted))
}

/// Small rounded "● text" badge.
pub fn status_pill(ui: &mut Ui, color: Color32, text: &str) {
    let p = palette(ui.ctx());
    egui::Frame::none()
        .fill(p.card_alt)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(20.0))
        .inner_margin(Margin::symmetric(12.0, 5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Inside a right-to-left row, add in reverse so the dot still leads the text.
                let rtl = ui.layout().prefer_right_to_left();
                let dot = |ui: &mut Ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, color);
                };
                if !rtl {
                    dot(ui);
                }
                ui.label(RichText::new(text).strong().color(p.text));
                if rtl {
                    dot(ui);
                }
            });
        });
}

pub fn chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().strong().color(fg));
        });
}

/// A filled, accent-colored button.
pub fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::Button::new(RichText::new(text).strong().color(p.on_accent))
            .fill(p.accent)
            .rounding(Rounding::same(8.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, text: &str) -> egui::Response {
    let p = palette(ui.ctx());
    ui.add(
        egui::Button::new(RichText::new(text).color(p.text))
            .fill(p.card_alt)
            .stroke(Stroke::new(1.0_f32, p.border))
            .rounding(Rounding::same(8.0)),
    )
}

/// Segmented control. Returns true when the selection changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette(ui.ctx());
    let mut changed = false;
    egui::Frame::none()
        .fill(p.card_alt)
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::same(3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (opt, label) in options {
                    let selected = *value == *opt;
                    let text = if selected {
                        RichText::new(*label).strong().color(p.on_accent)
                    } else {
                        RichText::new(*label).color(p.text)
                    };
                    let btn = egui::Button::new(text)
                        .fill(if selected { p.accent } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(84.0, 30.0));
                    if ui.add(btn).clicked() && !selected {
                        *value = *opt;
                        changed = true;
                    }
                }
            });
        });
    changed
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Ok,
    Warn,
    Error,
}

fn tone_colors(p: &Palette, tone: Tone) -> (Color32, Color32) {
    match tone {
        Tone::Info => (p.accent, p.info_bg),
        Tone::Ok => (p.ok, p.ok_bg),
        Tone::Warn => (p.warn, p.warn_bg),
        Tone::Error => (p.error, p.error_bg),
    }
}

/// Inline message with an optional action button. Returns true if the action was clicked.
pub fn banner(ui: &mut Ui, tone: Tone, title: &str, body: &str, action: Option<&str>) -> bool {
    let p = palette(ui.ctx());
    let (fg, bg) = tone_colors(&p, tone);
    let mut clicked = false;
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.35)))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 36.0), Sense::hover());
                ui.painter().rect_filled(r, Rounding::same(2.0), fg);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).strong().color(p.text));
                    if !body.is_empty() {
                        ui.label(RichText::new(body).color(p.muted));
                    }
                    if let Some(a) = action {
                        ui.add_space(2.0);
                        if ui
                            .add(
                                egui::Button::new(RichText::new(a).strong().color(p.on_accent))
                                    .fill(fg)
                                    .rounding(Rounding::same(8.0)),
                            )
                            .clicked()
                        {
                            clicked = true;
                        }
                    }
                });
            });
        });
    clicked
}

/// A big number with a caption, for the diagnostics grid.
pub fn metric(ui: &mut Ui, label: &str, value: &str, width: f32) {
    let p = palette(ui.ctx());
    egui::Frame::none()
        .fill(p.card_alt)
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(label).small().color(p.muted));
                ui.label(RichText::new(value).size(20.0).strong().color(p.text));
            });
        });
}

/// A labelled row: label on the left, content on the right.
pub fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.add_sized(
            [150.0, 22.0],
            egui::Label::new(RichText::new(label).color(p.muted)).wrap_mode(egui::TextWrapMode::Truncate),
        );
        add(ui);
    });
}
