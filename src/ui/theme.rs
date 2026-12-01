//! Warm palette and rounded widgets for both light and dark mode.
//! `Theme::System` lets egui follow the portal's colour scheme.

use eframe::egui;

use egui::{Color32, CornerRadius, Stroke, Visuals};

use crate::settings::Theme;

pub const CARD_RADIUS: u8 = 12;
pub const COVER_RADIUS: u8 = 8;

/// Colours the views use beyond egui's own visuals.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub card: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub muted: Color32,
    pub placeholder: Color32,
    pub overlay: Color32,
    pub warning_bg: Color32,
}

const LIGHT: Palette = Palette {
    card: Color32::from_rgb(0xFF, 0xFA, 0xF2),
    accent: Color32::from_rgb(0xB8, 0x62, 0x2E),
    on_accent: Color32::WHITE,
    muted: Color32::from_rgb(0x7A, 0x6A, 0x5C),
    placeholder: Color32::from_rgb(0xE6, 0xD8, 0xC6),
    overlay: Color32::from_rgba_premultiplied(0x30, 0x20, 0x14, 0xB0),
    warning_bg: Color32::from_rgb(0xF6, 0xE0, 0xB5),
};

const DARK: Palette = Palette {
    card: Color32::from_rgb(0x36, 0x2E, 0x28),
    accent: Color32::from_rgb(0xE3, 0x9B, 0x5B),
    on_accent: Color32::from_rgb(0x24, 0x1C, 0x16),
    muted: Color32::from_rgb(0xB5, 0xA5, 0x96),
    placeholder: Color32::from_rgb(0x4A, 0x3F, 0x36),
    overlay: Color32::from_rgba_premultiplied(0x10, 0x0A, 0x06, 0xC0),
    warning_bg: Color32::from_rgb(0x5A, 0x44, 0x22),
};

pub fn palette(dark_mode: bool) -> Palette {
    if dark_mode {
        return DARK;
    }
    LIGHT
}

pub fn palette_of(ui: &egui::Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

fn warm(mut visuals: Visuals, panel: Color32, window: Color32, extreme: Color32) -> Visuals {
    let p = palette(visuals.dark_mode);
    visuals.panel_fill = panel;
    visuals.window_fill = window;
    visuals.extreme_bg_color = extreme;
    visuals.faint_bg_color = p.card;
    visuals.hyperlink_color = p.accent;
    visuals.selection.bg_fill = p.accent.gamma_multiply(0.55);
    visuals.selection.stroke = Stroke::new(1.0, p.on_accent);
    visuals.slider_trailing_fill = true;
    visuals.window_corner_radius = CornerRadius::same(CARD_RADIUS);
    visuals.menu_corner_radius = CornerRadius::same(COVER_RADIUS);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(COVER_RADIUS);
    }
    visuals
}

fn light_visuals() -> Visuals {
    warm(
        Visuals::light(),
        Color32::from_rgb(0xF5, 0xEE, 0xE4),
        Color32::from_rgb(0xFB, 0xF6, 0xEE),
        Color32::from_rgb(0xFF, 0xFD, 0xF9),
    )
}

fn dark_visuals() -> Visuals {
    warm(
        Visuals::dark(),
        Color32::from_rgb(0x26, 0x20, 0x1C),
        Color32::from_rgb(0x2E, 0x27, 0x22),
        Color32::from_rgb(0x1C, 0x17, 0x14),
    )
}

/// Installs the palette for both themes; call once at start-up.
pub fn install(ctx: &egui::Context) {
    ctx.set_visuals_of(egui::Theme::Light, light_visuals());
    ctx.set_visuals_of(egui::Theme::Dark, dark_visuals());
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
    });
}

/// Applies the user's theme choice.
pub fn apply(ctx: &egui::Context, theme: Theme) {
    let preference = match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    };
    ctx.set_theme(preference);
}
