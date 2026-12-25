use crate::endpoints::UiTheme;
use crate::persian::BOLD_FONT_FAMILY;
use eframe::egui::{self, Color32, FontFamily, FontId, Margin, Pos2, Rect, Rounding, Stroke, Vec2};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_elevated: Color32,
    pub bg_input: Color32,
    pub bg_hover: Color32,

    pub border: Color32,
    pub border_strong: Color32,

    pub cta_bg: Color32,
    pub cta_fg: Color32,

    pub accent: Color32,
    pub accent_soft: Color32,

    pub success: Color32,
    pub success_bg: Color32,
    pub success_border: Color32,

    pub warning: Color32,
    pub warning_bg: Color32,
    pub warning_border: Color32,

    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,

    pub sketchfab: Color32,
    pub sketchfab_bg: Color32,

    pub fab: Color32,
    pub fab_bg: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
}

impl Palette {
    pub fn from_theme(theme: UiTheme) -> Self {
        match theme {
            // Default: Neutral matte carbon studio palette inspired by Blender / Quixel / Linear
            UiTheme::StudioCarbon => Self {
                bg_canvas: Color32::from_rgb(17, 17, 19),
                bg_sidebar: Color32::from_rgb(22, 22, 24),
                bg_card: Color32::from_rgb(28, 28, 31),
                bg_elevated: Color32::from_rgb(36, 36, 41),
                bg_input: Color32::from_rgb(18, 18, 20),
                bg_hover: Color32::from_rgb(44, 44, 50),

                border: Color32::from_rgb(44, 44, 49),
                border_strong: Color32::from_rgb(66, 66, 74),

                cta_bg: Color32::from_rgb(244, 244, 245),
                cta_fg: Color32::from_rgb(17, 17, 19),

                accent: Color32::from_rgb(20, 184, 166), // surgical teal
                accent_soft: Color32::from_rgb(19, 44, 42),

                success: Color32::from_rgb(52, 211, 153),
                success_bg: Color32::from_rgb(16, 40, 32),
                success_border: Color32::from_rgb(31, 87, 68),

                warning: Color32::from_rgb(250, 204, 21),
                warning_bg: Color32::from_rgb(44, 37, 16),
                warning_border: Color32::from_rgb(102, 82, 26),

                danger: Color32::from_rgb(251, 113, 133),
                danger_bg: Color32::from_rgb(49, 21, 28),
                danger_border: Color32::from_rgb(112, 38, 52),

                sketchfab: Color32::from_rgb(56, 189, 248),
                sketchfab_bg: Color32::from_rgb(17, 43, 56),

                fab: Color32::from_rgb(196, 181, 253),
                fab_bg: Color32::from_rgb(41, 31, 66),

                text_primary: Color32::from_rgb(244, 244, 245),
                text_secondary: Color32::from_rgb(161, 161, 170),
                text_muted: Color32::from_rgb(113, 113, 122),
            },
            // Pure OLED dark with sharp hairlines
            UiTheme::ObsidianContrast => Self {
                bg_canvas: Color32::from_rgb(9, 9, 11),
                bg_sidebar: Color32::from_rgb(13, 13, 16),
                bg_card: Color32::from_rgb(18, 18, 22),
                bg_elevated: Color32::from_rgb(27, 27, 32),
                bg_input: Color32::from_rgb(10, 10, 12),
                bg_hover: Color32::from_rgb(35, 35, 42),

                border: Color32::from_rgb(39, 39, 46),
                border_strong: Color32::from_rgb(68, 68, 78),

                cta_bg: Color32::from_rgb(255, 255, 255),
                cta_fg: Color32::from_rgb(9, 9, 11),

                accent: Color32::from_rgb(163, 230, 53), // subtle lime indicator
                accent_soft: Color32::from_rgb(28, 39, 16),

                success: Color32::from_rgb(74, 222, 128),
                success_bg: Color32::from_rgb(12, 34, 21),
                success_border: Color32::from_rgb(24, 78, 46),

                warning: Color32::from_rgb(251, 191, 36),
                warning_bg: Color32::from_rgb(38, 29, 11),
                warning_border: Color32::from_rgb(96, 68, 18),

                danger: Color32::from_rgb(248, 113, 113),
                danger_bg: Color32::from_rgb(42, 16, 18),
                danger_border: Color32::from_rgb(104, 32, 36),

                sketchfab: Color32::from_rgb(56, 189, 248),
                sketchfab_bg: Color32::from_rgb(12, 33, 46),

                fab: Color32::from_rgb(192, 132, 252),
                fab_bg: Color32::from_rgb(34, 20, 54),

                text_primary: Color32::from_rgb(250, 250, 250),
                text_secondary: Color32::from_rgb(163, 163, 172),
                text_muted: Color32::from_rgb(112, 112, 122),
            },
            // Architectural graphite slate
            UiTheme::SlatePro => Self {
                bg_canvas: Color32::from_rgb(20, 23, 28),
                bg_sidebar: Color32::from_rgb(25, 29, 36),
                bg_card: Color32::from_rgb(32, 37, 45),
                bg_elevated: Color32::from_rgb(41, 47, 57),
                bg_input: Color32::from_rgb(20, 24, 30),
                bg_hover: Color32::from_rgb(49, 56, 68),

                border: Color32::from_rgb(50, 58, 70),
                border_strong: Color32::from_rgb(76, 87, 104),

                cta_bg: Color32::from_rgb(45, 212, 191),
                cta_fg: Color32::from_rgb(15, 23, 26),

                accent: Color32::from_rgb(45, 212, 191),
                accent_soft: Color32::from_rgb(22, 48, 49),

                success: Color32::from_rgb(52, 211, 153),
                success_bg: Color32::from_rgb(18, 44, 38),
                success_border: Color32::from_rgb(34, 92, 76),

                warning: Color32::from_rgb(245, 192, 66),
                warning_bg: Color32::from_rgb(48, 40, 20),
                warning_border: Color32::from_rgb(110, 88, 30),

                danger: Color32::from_rgb(248, 113, 113),
                danger_bg: Color32::from_rgb(52, 24, 30),
                danger_border: Color32::from_rgb(116, 44, 54),

                sketchfab: Color32::from_rgb(56, 189, 248),
                sketchfab_bg: Color32::from_rgb(20, 48, 64),

                fab: Color32::from_rgb(186, 168, 255),
                fab_bg: Color32::from_rgb(44, 36, 72),

                text_primary: Color32::from_rgb(239, 243, 248),
                text_secondary: Color32::from_rgb(162, 174, 190),
                text_muted: Color32::from_rgb(114, 126, 144),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Cube,
    Compass,
    Bookmark,
    BookmarkFilled,
    Download,
    Queue,
    History,
    Wrench,
    User,
    Settings,
    Terminal,
    Search,
    Paste,
    Folder,
    Check,
    Warning,
    Close,
    External,
    Plus,
    Trash,
    Refresh,
    Shield,
}

pub fn apply_theme(ctx: &egui::Context, p: &Palette, has_bold_font: bool) {
    let mut visuals = egui::Visuals::dark();

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_input;
    visuals.faint_bg_color = p.bg_elevated;
    visuals.code_bg_color = p.bg_input;
    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.window_rounding = Rounding::same(8.0);
    visuals.menu_rounding = Rounding::same(6.0);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);

    let r = Rounding::same(5.0);
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.noninteractive.rounding = r;

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.rounding = r;

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.rounding = r;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.rounding = r;

    visuals.widgets.open.bg_fill = p.bg_hover;
    visuals.widgets.open.weak_bg_fill = p.bg_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.rounding = r;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(11.0, 6.0);
    style.spacing.interact_size = Vec2::new(36.0, 28.0);
    style.spacing.window_margin = Margin::same(14.0);
    style.spacing.icon_width = 15.0;
    style.spacing.icon_spacing = 8.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    let heading_family = if has_bold_font {
        FontFamily::Name(BOLD_FONT_FAMILY.into())
    } else {
        FontFamily::Proportional
    };

    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(20.0, heading_family),
    );
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(11.8, FontFamily::Monospace),
    );

    ctx.set_style(style);
}

pub fn bold_text(text: impl Into<String>, size: f32, color: Color32, has_bold: bool) -> egui::RichText {
    let mut rt = egui::RichText::new(text.into()).size(size).color(color);
    if has_bold {
        rt = rt.family(FontFamily::Name(BOLD_FONT_FAMILY.into()));
    } else {
        rt = rt.strong();
    }
    rt
}

pub fn card<R>(
    ui: &mut egui::Ui,
    p: &Palette,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card_tinted(ui, p.bg_card, p.border, 15.0, add_contents)
}

pub fn card_tinted<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    border: Color32,
    padding: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::same(padding))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(add_contents).inner
        })
}

pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(4.0))
        .inner_margin(Margin::symmetric(6.5, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).color(fg).strong());
        });
}

pub fn status_dot(ui: &mut egui::Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.42, color);
}

/// High-contrast monochrome studio primary button (white/silver on dark, matching Linear/Vercel/Quixel).
pub fn cta_button(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    enabled: bool,
    min_size: Vec2,
    has_bold: bool,
) -> egui::Response {
    let fill = if enabled { p.cta_bg } else { p.bg_elevated };
    let fg = if enabled { p.cta_fg } else { p.text_muted };
    let border = if enabled { p.cta_bg } else { p.border };
    let btn = egui::Button::new(bold_text(text, 12.8, fg, has_bold))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(6.0))
        .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn accent_button(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    enabled: bool,
    min_size: Vec2,
    has_bold: bool,
) -> egui::Response {
    let fill = if enabled { p.accent_soft } else { p.bg_elevated };
    let fg = if enabled { p.accent } else { p.text_muted };
    let border = if enabled { p.accent } else { p.border };
    let btn = egui::Button::new(bold_text(text, 12.6, fg, has_bold))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(6.0))
        .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn secondary_button(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    enabled: bool,
    min_size: Vec2,
) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(12.2)
            .color(if enabled { p.text_primary } else { p.text_muted }),
    )
    .fill(p.bg_elevated)
    .stroke(Stroke::new(1.0_f32, p.border_strong))
    .rounding(Rounding::same(6.0))
    .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn danger_button(ui: &mut egui::Ui, p: &Palette, text: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(12.0)
            .color(if enabled { p.danger } else { p.text_muted })
            .strong(),
    )
    .fill(p.danger_bg)
    .stroke(Stroke::new(1.0_f32, p.danger_border))
    .rounding(Rounding::same(6.0));
    ui.add_enabled(enabled, btn)
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.42;
    let s = Stroke::new(1.5_f32, color);

    match icon {
        Icon::Cube => {
            let top = Pos2::new(c.x, c.y - r);
            let tl = Pos2::new(c.x - r * 0.88, c.y - r * 0.42);
            let tr = Pos2::new(c.x + r * 0.88, c.y - r * 0.42);
            let bl = Pos2::new(c.x - r * 0.88, c.y + r * 0.46);
            let br = Pos2::new(c.x + r * 0.88, c.y + r * 0.46);
            let bot = Pos2::new(c.x, c.y + r);
            for (a, b) in [
                (top, tr),
                (tr, br),
                (br, bot),
                (bot, bl),
                (bl, tl),
                (tl, top),
                (tl, c),
                (tr, c),
                (c, bot),
            ] {
                painter.line_segment([a, b], s);
            }
        }
        Icon::Compass => {
            painter.circle_stroke(c, r * 0.86, s);
            let tip = Pos2::new(c.x + r * 0.36, c.y - r * 0.36);
            let tail = Pos2::new(c.x - r * 0.36, c.y + r * 0.36);
            let l = Pos2::new(c.x - r * 0.14, c.y - r * 0.14);
            let ri = Pos2::new(c.x + r * 0.14, c.y + r * 0.14);
            painter.line_segment([tip, l], s);
            painter.line_segment([l, tail], s);
            painter.line_segment([tail, ri], s);
            painter.line_segment([ri, tip], s);
        }
        Icon::Bookmark => {
            let l = c.x - r * 0.56;
            let ri = c.x + r * 0.56;
            let t = c.y - r * 0.78;
            let b = c.y + r * 0.82;
            let notch = c.y + r * 0.36;
            for (a, z) in [
                (Pos2::new(l, t), Pos2::new(ri, t)),
                (Pos2::new(ri, t), Pos2::new(ri, b)),
                (Pos2::new(ri, b), Pos2::new(c.x, notch)),
                (Pos2::new(c.x, notch), Pos2::new(l, b)),
                (Pos2::new(l, b), Pos2::new(l, t)),
            ] {
                painter.line_segment([a, z], s);
            }
        }
        Icon::BookmarkFilled => {
            let l = c.x - r * 0.56;
            let ri = c.x + r * 0.56;
            let t = c.y - r * 0.78;
            let b = c.y + r * 0.82;
            let notch = c.y + r * 0.36;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(l, t),
                    Pos2::new(ri, t),
                    Pos2::new(ri, b),
                    Pos2::new(c.x, notch),
                ],
                color,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(l, t),
                    Pos2::new(c.x, notch),
                    Pos2::new(l, b),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Download => {
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r * 0.35)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.52, c.y - r * 0.1), Pos2::new(c.x, c.y + r * 0.45)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.52, c.y - r * 0.1), Pos2::new(c.x, c.y + r * 0.45)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.82, c.y + r * 0.84), Pos2::new(c.x + r * 0.82, c.y + r * 0.84)], s);
        }
        Icon::Queue => {
            for dy in [-0.55f32, 0.0, 0.55] {
                let y = c.y + dy * r;
                painter.circle_filled(Pos2::new(c.x - r * 0.68, y), 1.4, color);
                painter.line_segment([Pos2::new(c.x - r * 0.32, y), Pos2::new(c.x + r * 0.82, y)], s);
            }
        }
        Icon::History => {
            painter.circle_stroke(c, r * 0.84, s);
            painter.line_segment([c, Pos2::new(c.x, c.y - r * 0.48)], s);
            painter.line_segment([c, Pos2::new(c.x + r * 0.38, c.y + r * 0.15)], s);
        }
        Icon::Wrench => {
            painter.line_segment([Pos2::new(c.x - r * 0.72, c.y + r * 0.72), Pos2::new(c.x + r * 0.25, c.y - r * 0.25)], Stroke::new(1.8_f32, color));
            painter.circle_stroke(Pos2::new(c.x + r * 0.46, c.y - r * 0.46), r * 0.34, s);
        }
        Icon::User => {
            painter.circle_stroke(Pos2::new(c.x, c.y - r * 0.36), r * 0.36, s);
            painter.line_segment([Pos2::new(c.x - r * 0.68, c.y + r * 0.78), Pos2::new(c.x - r * 0.44, c.y + r * 0.32)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.44, c.y + r * 0.32), Pos2::new(c.x + r * 0.44, c.y + r * 0.32)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.44, c.y + r * 0.32), Pos2::new(c.x + r * 0.68, c.y + r * 0.78)], s);
        }
        Icon::Settings => {
            for (dy, knob_x) in [(-0.55f32, -0.25f32), (0.0, 0.35), (0.55, -0.1)] {
                let y = c.y + dy * r;
                painter.line_segment([Pos2::new(c.x - r * 0.82, y), Pos2::new(c.x + r * 0.82, y)], s);
                painter.circle_filled(Pos2::new(c.x + knob_x * r, y), r * 0.21, color);
            }
        }
        Icon::Terminal => {
            painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(r * 1.62)), Rounding::same(2.5), s);
            painter.line_segment([Pos2::new(c.x - r * 0.42, c.y - r * 0.25), Pos2::new(c.x - r * 0.08, c.y)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.08, c.y), Pos2::new(c.x - r * 0.42, c.y + r * 0.25)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.08, c.y + r * 0.25), Pos2::new(c.x + r * 0.46, c.y + r * 0.25)], s);
        }
        Icon::Search => {
            let cc = Pos2::new(c.x - r * 0.16, c.y - r * 0.16);
            painter.circle_stroke(cc, r * 0.56, s);
            painter.line_segment([Pos2::new(cc.x + r * 0.40, cc.y + r * 0.40), Pos2::new(c.x + r * 0.84, c.y + r * 0.84)], s);
        }
        Icon::Paste => {
            painter.rect_stroke(Rect::from_center_size(Pos2::new(c.x, c.y + r * 0.1), Vec2::new(r * 1.3, r * 1.48)), Rounding::same(2.0), s);
            painter.rect_filled(Rect::from_center_size(Pos2::new(c.x, c.y - r * 0.65), Vec2::new(r * 0.68, r * 0.32)), Rounding::same(1.0), color);
        }
        Icon::Folder => {
            let top = c.y - r * 0.52;
            let bot = c.y + r * 0.64;
            let l = c.x - r * 0.84;
            let ri = c.x + r * 0.84;
            painter.line_segment([Pos2::new(l, top - r * 0.14), Pos2::new(c.x - r * 0.15, top - r * 0.14)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.15, top - r * 0.14), Pos2::new(c.x + r * 0.05, top + r * 0.1)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.05, top + r * 0.1), Pos2::new(ri, top + r * 0.1)], s);
            painter.line_segment([Pos2::new(ri, top + r * 0.1), Pos2::new(ri, bot)], s);
            painter.line_segment([Pos2::new(ri, bot), Pos2::new(l, bot)], s);
            painter.line_segment([Pos2::new(l, bot), Pos2::new(l, top - r * 0.14)], s);
        }
        Icon::Check => {
            painter.line_segment([Pos2::new(c.x - r * 0.64, c.y + r * 0.04), Pos2::new(c.x - r * 0.14, c.y + r * 0.54)], Stroke::new(1.9_f32, color));
            painter.line_segment([Pos2::new(c.x - r * 0.14, c.y + r * 0.54), Pos2::new(c.x + r * 0.72, c.y - r * 0.44)], Stroke::new(1.9_f32, color));
        }
        Icon::Warning => {
            let p1 = Pos2::new(c.x, c.y - r * 0.78);
            let p2 = Pos2::new(c.x + r * 0.82, c.y + r * 0.70);
            let p3 = Pos2::new(c.x - r * 0.82, c.y + r * 0.70);
            painter.line_segment([p1, p2], s);
            painter.line_segment([p2, p3], s);
            painter.line_segment([p3, p1], s);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.24), Pos2::new(c.x, c.y + r * 0.2)], s);
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.44), 1.3, color);
        }
        Icon::Close => {
            painter.line_segment([Pos2::new(c.x - r * 0.5, c.y - r * 0.5), Pos2::new(c.x + r * 0.5, c.y + r * 0.5)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.5, c.y - r * 0.5), Pos2::new(c.x - r * 0.5, c.y + r * 0.5)], s);
        }
        Icon::External => {
            painter.rect_stroke(Rect::from_center_size(Pos2::new(c.x - r * 0.12, c.y + r * 0.14), Vec2::splat(r * 1.1)), Rounding::same(2.0), s);
            painter.line_segment([Pos2::new(c.x - r * 0.04, c.y + r * 0.04), Pos2::new(c.x + r * 0.76, c.y - r * 0.76)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.24, c.y - r * 0.76), Pos2::new(c.x + r * 0.76, c.y - r * 0.76)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.76, c.y - r * 0.76), Pos2::new(c.x + r * 0.76, c.y - r * 0.24)], s);
        }
        Icon::Plus => {
            painter.line_segment([Pos2::new(c.x - r * 0.7, c.y), Pos2::new(c.x + r * 0.7, c.y)], s);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.7), Pos2::new(c.x, c.y + r * 0.7)], s);
        }
        Icon::Trash => {
            painter.line_segment([Pos2::new(c.x - r * 0.72, c.y - r * 0.45), Pos2::new(c.x + r * 0.72, c.y - r * 0.45)], s);
            painter.rect_stroke(Rect::from_center_size(Pos2::new(c.x, c.y + r * 0.15), Vec2::new(r * 1.05, r * 1.15)), Rounding::same(1.5), s);
            painter.line_segment([Pos2::new(c.x - r * 0.28, c.y - r * 0.75), Pos2::new(c.x + r * 0.28, c.y - r * 0.75)], s);
        }
        Icon::Refresh => {
            painter.circle_stroke(c, r * 0.72, s);
            painter.line_segment([Pos2::new(c.x + r * 0.4, c.y - r * 0.8), Pos2::new(c.x + r * 0.72, c.y - r * 0.3)], s);
        }
        Icon::Shield => {
            let pts = [
                Pos2::new(c.x, c.y - r * 0.82),
                Pos2::new(c.x + r * 0.72, c.y - r * 0.45),
                Pos2::new(c.x + r * 0.62, c.y + r * 0.2),
                Pos2::new(c.x, c.y + r * 0.82),
                Pos2::new(c.x - r * 0.62, c.y + r * 0.2),
                Pos2::new(c.x - r * 0.72, c.y - r * 0.45),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], s);
            }
        }
    }
}

pub fn draw_icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint_icon(ui.painter(), rect, icon, color);
}
