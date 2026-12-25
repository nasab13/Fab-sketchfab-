use crate::persian::BOLD_FONT_FAMILY;
use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, Rounding, Stroke, Vec2};

// Refined obsidian-slate palette inspired by modern creative tools (Blender / Linear / Unreal)
pub const BG_CANVAS: Color32 = Color32::from_rgb(13, 16, 23);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(18, 22, 31);
pub const BG_CARD: Color32 = Color32::from_rgb(24, 29, 41);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(31, 38, 54);
pub const BG_INPUT: Color32 = Color32::from_rgb(15, 19, 28);
pub const BG_HOVER: Color32 = Color32::from_rgb(38, 46, 65);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(37, 45, 62);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(56, 68, 94);

pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(96, 165, 250);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(23, 41, 74);

pub const SUCCESS: Color32 = Color32::from_rgb(16, 185, 129);
pub const SUCCESS_HOVER: Color32 = Color32::from_rgb(52, 211, 153);
pub const SUCCESS_BG: Color32 = Color32::from_rgb(14, 42, 35);
pub const SUCCESS_BORDER: Color32 = Color32::from_rgb(24, 98, 76);

pub const WARNING: Color32 = Color32::from_rgb(245, 158, 11);
pub const WARNING_BG: Color32 = Color32::from_rgb(48, 35, 14);
pub const WARNING_BORDER: Color32 = Color32::from_rgb(120, 82, 22);

pub const DANGER: Color32 = Color32::from_rgb(239, 68, 68);
pub const DANGER_BG: Color32 = Color32::from_rgb(54, 21, 26);
pub const DANGER_BORDER: Color32 = Color32::from_rgb(127, 40, 48);

pub const SKETCHFAB_COLOR: Color32 = Color32::from_rgb(28, 170, 217);
pub const SKETCHFAB_BG: Color32 = Color32::from_rgb(15, 45, 58);

pub const FAB_COLOR: Color32 = Color32::from_rgb(167, 139, 250);
pub const FAB_BG: Color32 = Color32::from_rgb(38, 29, 66);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(163, 177, 198);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(107, 122, 148);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Cube,
    Download,
    Search,
    User,
    Wrench,
    History,
    Settings,
    Terminal,
    Folder,
    Paste,
    Check,
    Warning,
    Close,
    Refresh,
    External,
    Globe,
    Shield,
}

pub fn apply_theme(ctx: &egui::Context, has_bold_font: bool) {
    let mut visuals = egui::Visuals::dark();

    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_ELEVATED;
    visuals.code_bg_color = BG_INPUT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;

    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    visuals.window_rounding = Rounding::same(10.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);

    let r_btn = Rounding::same(7.0);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.rounding = r_btn;

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = r_btn;

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = r_btn;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = ACCENT_SOFT;
    visuals.widgets.active.weak_bg_fill = ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.rounding = r_btn;

    visuals.widgets.open.bg_fill = BG_HOVER;
    visuals.widgets.open.weak_bg_fill = BG_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.rounding = r_btn;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.interact_size = Vec2::new(40.0, 30.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.spacing.indent = 16.0;
    style.spacing.icon_width = 16.0;
    style.spacing.icon_spacing = 10.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    let heading_family = if has_bold_font {
        FontFamily::Name(BOLD_FONT_FAMILY.into())
    } else {
        FontFamily::Proportional
    };

    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(21.0, heading_family),
    );
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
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

pub fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    card_tinted(ui, BG_CARD, BORDER_SUBTLE, 16.0, add_contents)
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
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(padding))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(add_contents).inner
        })
}

pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(5.0))
        .inner_margin(egui::Margin::symmetric(8.0, 2.5))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(fg).strong());
        });
}

pub fn status_dot(ui: &mut egui::Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.42, color);
}

pub fn primary_button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    min_size: Vec2,
    has_bold: bool,
) -> egui::Response {
    let btn = egui::Button::new(bold_text(text, 13.5, Color32::WHITE, has_bold))
        .fill(if enabled { ACCENT } else { BG_ELEVATED })
        .stroke(Stroke::new(1.0_f32, if enabled { ACCENT_HOVER } else { BORDER_SUBTLE }))
        .rounding(Rounding::same(8.0))
        .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn success_button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    min_size: Vec2,
    has_bold: bool,
) -> egui::Response {
    let btn = egui::Button::new(bold_text(text, 13.5, Color32::WHITE, has_bold))
        .fill(if enabled { SUCCESS } else { BG_ELEVATED })
        .stroke(Stroke::new(
            1.0_f32,
            if enabled { SUCCESS_HOVER } else { BORDER_SUBTLE },
        ))
        .rounding(Rounding::same(8.0))
        .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn danger_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(12.5)
            .color(if enabled { Color32::from_rgb(255, 190, 190) } else { TEXT_MUTED })
            .strong(),
    )
    .fill(DANGER_BG)
    .stroke(Stroke::new(1.0_f32, DANGER_BORDER))
    .rounding(Rounding::same(7.0));
    ui.add_enabled(enabled, btn)
}

pub fn secondary_button(ui: &mut egui::Ui, text: &str, enabled: bool, min_size: Vec2) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(12.5)
            .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
    )
    .fill(BG_ELEVATED)
    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
    .rounding(Rounding::same(7.0))
    .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.42;
    let s = Stroke::new(1.6_f32, color);

    match icon {
        Icon::Cube => {
            let top = Pos2::new(c.x, c.y - r);
            let tl = Pos2::new(c.x - r * 0.9, c.y - r * 0.42);
            let tr = Pos2::new(c.x + r * 0.9, c.y - r * 0.42);
            let bl = Pos2::new(c.x - r * 0.9, c.y + r * 0.48);
            let br = Pos2::new(c.x + r * 0.9, c.y + r * 0.48);
            let bot = Pos2::new(c.x, c.y + r);
            painter.line_segment([top, tr], s);
            painter.line_segment([tr, br], s);
            painter.line_segment([br, bot], s);
            painter.line_segment([bot, bl], s);
            painter.line_segment([bl, tl], s);
            painter.line_segment([tl, top], s);
            painter.line_segment([tl, c], s);
            painter.line_segment([tr, c], s);
            painter.line_segment([c, bot], s);
        }
        Icon::Download => {
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r * 0.35)], s);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.55, c.y - r * 0.1),
                    Pos2::new(c.x, c.y + r * 0.45),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.55, c.y - r * 0.1),
                    Pos2::new(c.x, c.y + r * 0.45),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.85, c.y + r * 0.85),
                    Pos2::new(c.x + r * 0.85, c.y + r * 0.85),
                ],
                s,
            );
        }
        Icon::Search => {
            let cc = Pos2::new(c.x - r * 0.18, c.y - r * 0.18);
            painter.circle_stroke(cc, r * 0.58, s);
            painter.line_segment(
                [
                    Pos2::new(cc.x + r * 0.42, cc.y + r * 0.42),
                    Pos2::new(c.x + r * 0.88, c.y + r * 0.88),
                ],
                s,
            );
        }
        Icon::User => {
            painter.circle_stroke(Pos2::new(c.x, c.y - r * 0.38), r * 0.38, s);
            let arc = Rect::from_center_size(
                Pos2::new(c.x, c.y + r * 0.72),
                Vec2::new(r * 1.5, r * 0.9),
            );
            painter.line_segment(
                [
                    Pos2::new(arc.left(), c.y + r * 0.78),
                    Pos2::new(arc.left() + r * 0.25, c.y + r * 0.32),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(arc.left() + r * 0.25, c.y + r * 0.32),
                    Pos2::new(arc.right() - r * 0.25, c.y + r * 0.32),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(arc.right() - r * 0.25, c.y + r * 0.32),
                    Pos2::new(arc.right(), c.y + r * 0.78),
                ],
                s,
            );
        }
        Icon::Wrench => {
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.75, c.y + r * 0.75),
                    Pos2::new(c.x + r * 0.3, c.y - r * 0.3),
                ],
                Stroke::new(2.0_f32, color),
            );
            painter.circle_stroke(Pos2::new(c.x + r * 0.45, c.y - r * 0.45), r * 0.38, s);
            painter.circle_filled(
                Pos2::new(c.x + r * 0.65, c.y - r * 0.65),
                r * 0.18,
                BG_SIDEBAR,
            );
        }
        Icon::History => {
            painter.circle_stroke(c, r * 0.85, s);
            painter.line_segment([c, Pos2::new(c.x, c.y - r * 0.48)], s);
            painter.line_segment([c, Pos2::new(c.x + r * 0.38, c.y + r * 0.15)], s);
        }
        Icon::Settings => {
            for (dy, knob_x) in [(-0.55f32, -0.25f32), (0.0, 0.35), (0.55, -0.1)] {
                let y = c.y + dy * r;
                painter.line_segment([Pos2::new(c.x - r * 0.85, y), Pos2::new(c.x + r * 0.85, y)], s);
                painter.circle_filled(Pos2::new(c.x + knob_x * r, y), r * 0.22, color);
            }
        }
        Icon::Terminal => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(r * 1.65)),
                Rounding::same(3.0),
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, c.y - r * 0.25),
                    Pos2::new(c.x - r * 0.1, c.y),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.1, c.y),
                    Pos2::new(c.x - r * 0.45, c.y + r * 0.25),
                ],
                s,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.08, c.y + r * 0.25),
                    Pos2::new(c.x + r * 0.48, c.y + r * 0.25),
                ],
                s,
            );
        }
        Icon::Folder => {
            let top = c.y - r * 0.55;
            let bot = c.y + r * 0.65;
            let l = c.x - r * 0.85;
            let ri = c.x + r * 0.85;
            painter.line_segment([Pos2::new(l, top - r * 0.15), Pos2::new(c.x - r * 0.15, top - r * 0.15)], s);
            painter.line_segment([Pos2::new(c.x - r * 0.15, top - r * 0.15), Pos2::new(c.x + r * 0.05, top + r * 0.1)], s);
            painter.line_segment([Pos2::new(c.x + r * 0.05, top + r * 0.1), Pos2::new(ri, top + r * 0.1)], s);
            painter.line_segment([Pos2::new(ri, top + r * 0.1), Pos2::new(ri, bot)], s);
            painter.line_segment([Pos2::new(ri, bot), Pos2::new(l, bot)], s);
            painter.line_segment([Pos2::new(l, bot), Pos2::new(l, top - r * 0.15)], s);
        }
        Icon::Paste => {
            painter.rect_stroke(
                Rect::from_center_size(Pos2::new(c.x, c.y + r * 0.1), Vec2::new(r * 1.35, r * 1.5)),
                Rounding::same(2.0),
                s,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(c.x, c.y - r * 0.65), Vec2::new(r * 0.72, r * 0.36)),
                Rounding::same(1.5),
                color,
            );
        }
        Icon::Check => {
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.65, c.y + r * 0.05),
                    Pos2::new(c.x - r * 0.15, c.y + r * 0.55),
                ],
                Stroke::new(2.0_f32, color),
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.15, c.y + r * 0.55),
                    Pos2::new(c.x + r * 0.72, c.y - r * 0.45),
                ],
                Stroke::new(2.0_f32, color),
            );
        }
        Icon::Warning => {
            let p1 = Pos2::new(c.x, c.y - r * 0.8);
            let p2 = Pos2::new(c.x + r * 0.85, c.y + r * 0.72);
            let p3 = Pos2::new(c.x - r * 0.85, c.y + r * 0.72);
            painter.line_segment([p1, p2], s);
            painter.line_segment([p2, p3], s);
            painter.line_segment([p3, p1], s);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.25), Pos2::new(c.x, c.y + r * 0.22)], s);
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.46), 1.3, color);
        }
        Icon::Close => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.55, c.y - r * 0.55), Pos2::new(c.x + r * 0.55, c.y + r * 0.55)],
                s,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.55, c.y - r * 0.55), Pos2::new(c.x - r * 0.55, c.y + r * 0.55)],
                s,
            );
        }
        Icon::Refresh => {
            painter.circle_stroke(c, r * 0.72, s);
            painter.line_segment(
                [Pos2::new(c.x + r * 0.4, c.y - r * 0.82), Pos2::new(c.x + r * 0.72, c.y - r * 0.35)],
                s,
            );
        }
        Icon::External => {
            painter.rect_stroke(
                Rect::from_center_size(Pos2::new(c.x - r * 0.12, c.y + r * 0.15), Vec2::splat(r * 1.15)),
                Rounding::same(2.0),
                s,
            );
            painter.line_segment(
                [Pos2::new(c.x - r * 0.05, c.y + r * 0.05), Pos2::new(c.x + r * 0.78, c.y - r * 0.78)],
                s,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.25, c.y - r * 0.78), Pos2::new(c.x + r * 0.78, c.y - r * 0.78)],
                s,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.78, c.y - r * 0.78), Pos2::new(c.x + r * 0.78, c.y - r * 0.25)],
                s,
            );
        }
        Icon::Globe => {
            painter.circle_stroke(c, r * 0.8, s);
            painter.line_segment([Pos2::new(c.x - r * 0.8, c.y), Pos2::new(c.x + r * 0.8, c.y)], s);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.8), Pos2::new(c.x, c.y + r * 0.8)], s);
        }
        Icon::Shield => {
            let pts = [
                Pos2::new(c.x, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.75, c.y - r * 0.48),
                Pos2::new(c.x + r * 0.65, c.y + r * 0.22),
                Pos2::new(c.x, c.y + r * 0.85),
                Pos2::new(c.x - r * 0.65, c.y + r * 0.22),
                Pos2::new(c.x - r * 0.75, c.y - r * 0.48),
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
