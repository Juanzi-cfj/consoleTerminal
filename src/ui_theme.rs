use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Galley, Margin, Pos2, Rect, Response, Sense, Shadow,
    Stroke, StrokeKind, Vec2, Visuals,
};

// Light theme surface & chrome palette
pub const APP_CANVAS_BG: Color32 = Color32::from_rgb(236, 240, 245);
pub const TOOLBAR_BG: Color32 = Color32::from_rgb(248, 250, 252);
pub const TOOLBAR_BORDER: Color32 = Color32::from_rgb(218, 225, 234);

pub const PANE_CARD_BG: Color32 = Color32::from_rgb(255, 255, 255);
pub const PANE_HEADER_BG: Color32 = Color32::from_rgb(248, 250, 252);
pub const PANE_HEADER_FOCUSED_BG: Color32 = Color32::from_rgb(241, 246, 255);
pub const PANE_BORDER_UNFOCUSED: Color32 = Color32::from_rgb(214, 222, 233);
pub const PANE_BORDER_FOCUSED: Color32 = Color32::from_rgb(59, 130, 246);
pub const PANE_HEADER_DIVIDER: Color32 = Color32::from_rgb(226, 232, 240);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(71, 85, 105);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(37, 99, 235);
pub const ACCENT_BLUE_HOVER: Color32 = Color32::from_rgb(29, 78, 216);
pub const ACCENT_BLUE_SOFT: Color32 = Color32::from_rgb(219, 234, 254);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(22, 163, 74);
pub const ACCENT_GREEN_SOFT: Color32 = Color32::from_rgb(220, 252, 231);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(180, 83, 9);
pub const ACCENT_AMBER_SOFT: Color32 = Color32::from_rgb(254, 243, 199);
pub const ACCENT_RED: Color32 = Color32::from_rgb(220, 38, 38);
pub const ACCENT_RED_SOFT: Color32 = Color32::from_rgb(254, 226, 226);

pub const DIVIDER_PILL_IDLE: Color32 = Color32::from_rgb(203, 213, 225);
pub const DIVIDER_PILL_HOVER: Color32 = Color32::from_rgb(59, 130, 246);

// Terminal canvas light theme colors
pub const TERM_BG: Color32 = Color32::from_rgb(255, 255, 255);
pub const TERM_FG: Color32 = Color32::from_rgb(30, 41, 59);
pub const TERM_SELECTION_BG: Color32 = Color32::from_rgb(191, 219, 254);
pub const TERM_SELECTION_FG: Color32 = Color32::from_rgb(15, 23, 42);
pub const TERM_CURSOR_BG: Color32 = Color32::from_rgb(37, 99, 235);
pub const TERM_CURSOR_FG: Color32 = Color32::from_rgb(255, 255, 255);

pub fn apply_light_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::light();
    visuals.panel_fill = APP_CANVAS_BG;
    visuals.window_fill = Color32::from_rgb(255, 255, 255);
    visuals.faint_bg_color = Color32::from_rgb(245, 247, 250);
    visuals.extreme_bg_color = Color32::from_rgb(255, 255, 255);
    visuals.override_text_color = Some(TEXT_PRIMARY);

    visuals.selection.bg_fill = ACCENT_BLUE_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_BLUE);

    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, PANE_BORDER_UNFOCUSED);
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(28),
    };

    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(248, 250, 252);
    visuals.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(248, 250, 252);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, PANE_BORDER_UNFOCUSED);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(255, 255, 255);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(255, 255, 255);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(209, 217, 229));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(241, 245, 249);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(241, 245, 249);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(148, 163, 184));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = Color32::from_rgb(226, 232, 240);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(226, 232, 240);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = Color32::from_rgb(239, 246, 255);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(239, 246, 255);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, ACCENT_BLUE);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.combo_height = 240.0;
    style.spacing.window_margin = Margin::same(10);
    ctx.set_style(style);
}

/// Computes the vertical origin that optically centers a galley's actual ink bounds around `center_y`.
pub fn optical_vcenter_y(center_y: f32, galley: &Galley) -> f32 {
    if galley.mesh_bounds.is_positive() {
        (center_y - galley.mesh_bounds.center().y).round()
    } else {
        (center_y - galley.size().y * 0.5).round()
    }
}

/// Paints a galley optically centered both horizontally and vertically inside `rect`.
pub fn paint_centered_galley(
    painter: &egui::Painter,
    rect: Rect,
    galley: Arc<Galley>,
    color: Color32,
) {
    let x = if galley.mesh_bounds.is_positive() {
        (rect.center().x - galley.mesh_bounds.center().x).round()
    } else {
        (rect.center().x - galley.size().x * 0.5).round()
    };
    let y = optical_vcenter_y(rect.center().y, &galley);
    painter.galley(Pos2::new(x, y), galley, color);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    TerminalBrand,
    SplitHorizontal,
    SplitVertical,
    ClosePane,
    SinglePane,
    Refresh,
    Settings,
    Clear,
    RecordLog,
    SaveLog,
    Macro,
    Play,
    Stop,
    Edit,
    Trash,
    Help,
}

/// Paints crisp, pixel-aligned vector icons so UI never relies on inconsistent Unicode glyphs.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: IconKind, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let r = s * 0.42;
    let stroke = Stroke::new(1.4, color);

    match icon {
        IconKind::TerminalBrand => {
            let box_rect = Rect::from_center_size(c, Vec2::splat(s * 0.92));
            painter.rect_filled(box_rect, CornerRadius::same(5), ACCENT_BLUE);
            let fg = Stroke::new(1.7, Color32::WHITE);
            let p1 = Pos2::new(c.x - r * 0.62, c.y - r * 0.38);
            let p2 = Pos2::new(c.x - r * 0.12, c.y);
            let p3 = Pos2::new(c.x - r * 0.62, c.y + r * 0.38);
            painter.line_segment([p1, p2], fg);
            painter.line_segment([p2, p3], fg);
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.08, c.y + r * 0.38),
                    Pos2::new(c.x + r * 0.68, c.y + r * 0.38),
                ],
                fg,
            );
        }
        IconKind::SplitHorizontal => {
            let box_rect = Rect::from_center_size(c, Vec2::new(r * 2.1, r * 1.75));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(c.x, box_rect.min.y + 1.0),
                    Pos2::new(c.x, box_rect.max.y - 1.0),
                ],
                stroke,
            );
        }
        IconKind::SplitVertical => {
            let box_rect = Rect::from_center_size(c, Vec2::new(r * 2.1, r * 1.75));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(box_rect.min.x + 1.0, c.y),
                    Pos2::new(box_rect.max.x - 1.0, c.y),
                ],
                stroke,
            );
        }
        IconKind::SinglePane => {
            let box_rect = Rect::from_center_size(c, Vec2::new(r * 2.1, r * 1.75));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let inner = box_rect.shrink(3.2);
            painter.rect_filled(inner, CornerRadius::same(1), color.linear_multiply(0.25));
        }
        IconKind::ClosePane => {
            let d = r * 0.72;
            painter.line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], stroke);
            painter.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], stroke);
        }
        IconKind::Refresh => {
            let rad = r * 0.78;
            let segments = 12;
            let start_ang = -0.35_f32;
            let end_ang = std::f32::consts::TAU - 1.05;
            for i in 0..segments {
                let a0 = start_ang + (end_ang - start_ang) * (i as f32 / segments as f32);
                let a1 = start_ang + (end_ang - start_ang) * ((i + 1) as f32 / segments as f32);
                painter.line_segment(
                    [
                        Pos2::new(c.x + rad * a0.cos(), c.y + rad * a0.sin()),
                        Pos2::new(c.x + rad * a1.cos(), c.y + rad * a1.sin()),
                    ],
                    stroke,
                );
            }
            let tip = Pos2::new(c.x + rad * start_ang.cos(), c.y + rad * start_ang.sin());
            painter.line_segment([tip, Pos2::new(tip.x - r * 0.45, tip.y - r * 0.15)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.05, tip.y - r * 0.48)], stroke);
        }
        IconKind::Settings => {
            let w = r * 0.95;
            let offsets = [(-r * 0.58, -0.32), (0.0, 0.35), (r * 0.58, -0.15)];
            for (dy, knob_frac) in offsets {
                let y = c.y + dy;
                painter.line_segment([Pos2::new(c.x - w, y), Pos2::new(c.x + w, y)], stroke);
                let kx = c.x + w * knob_frac;
                painter.circle_filled(Pos2::new(kx, y), 2.2, color);
            }
        }
        IconKind::Clear => {
            let w = r * 0.85;
            painter.line_segment(
                [Pos2::new(c.x - w, c.y - r * 0.48), Pos2::new(c.x + w, c.y - r * 0.48)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - w * 0.7, c.y), Pos2::new(c.x + w * 0.7, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - w * 0.4, c.y + r * 0.48), Pos2::new(c.x + w * 0.4, c.y + r * 0.48)],
                stroke,
            );
        }
        IconKind::RecordLog => {
            painter.circle_stroke(c, r * 0.9, stroke);
            painter.circle_filled(c, r * 0.44, color);
        }
        IconKind::SaveLog => {
            // Downward arrow into bottom tray
            let top_y = c.y - r * 0.85;
            let tip_y = c.y + r * 0.25;
            painter.line_segment([Pos2::new(c.x, top_y), Pos2::new(c.x, tip_y)], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, tip_y - r * 0.42),
                    Pos2::new(c.x, tip_y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.45, tip_y - r * 0.42),
                    Pos2::new(c.x, tip_y),
                ],
                stroke,
            );
            let tray_y = c.y + r * 0.78;
            let tray_w = r * 0.88;
            painter.line_segment(
                [
                    Pos2::new(c.x - tray_w, tray_y - r * 0.32),
                    Pos2::new(c.x - tray_w, tray_y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - tray_w, tray_y),
                    Pos2::new(c.x + tray_w, tray_y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + tray_w, tray_y),
                    Pos2::new(c.x + tray_w, tray_y - r * 0.32),
                ],
                stroke,
            );
        }
        IconKind::Macro => {
            // Crisp lightning bolt icon
            let p1 = Pos2::new(c.x + r * 0.15, c.y - r * 0.92);
            let p2 = Pos2::new(c.x - r * 0.65, c.y + r * 0.08);
            let p3 = Pos2::new(c.x + r * 0.05, c.y + r * 0.08);
            let p4 = Pos2::new(c.x - r * 0.15, c.y + r * 0.92);
            let p5 = Pos2::new(c.x + r * 0.65, c.y - r * 0.08);
            let p6 = Pos2::new(c.x - r * 0.05, c.y - r * 0.08);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment([p3, p4], stroke);
            painter.line_segment([p4, p5], stroke);
            painter.line_segment([p5, p6], stroke);
            painter.line_segment([p6, p1], stroke);
        }
        IconKind::Play => {
            let pts = vec![
                Pos2::new(c.x - r * 0.45, c.y - r * 0.72),
                Pos2::new(c.x + r * 0.72, c.y),
                Pos2::new(c.x - r * 0.45, c.y + r * 0.72),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::Stop => {
            let sq = Rect::from_center_size(c, Vec2::splat(r * 1.25));
            painter.rect_filled(sq, CornerRadius::same(2), color);
        }
        IconKind::Edit => {
            let p1 = Pos2::new(c.x - r * 0.68, c.y + r * 0.68);
            let p2 = Pos2::new(c.x + r * 0.52, c.y - r * 0.52);
            let p3 = Pos2::new(c.x + r * 0.75, c.y - r * 0.28);
            let p4 = Pos2::new(c.x - r * 0.45, c.y + r * 0.75);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment([p3, p4], stroke);
            painter.line_segment([p4, p1], stroke);
        }
        IconKind::Trash => {
            let top = c.y - r * 0.55;
            let bot = c.y + r * 0.78;
            painter.line_segment([Pos2::new(c.x - r * 0.75, top), Pos2::new(c.x + r * 0.75, top)], stroke);
            painter.line_segment(
                [Pos2::new(c.x - r * 0.28, top - r * 0.28), Pos2::new(c.x + r * 0.28, top - r * 0.28)],
                stroke,
            );
            let body = Rect::from_min_max(
                Pos2::new(c.x - r * 0.55, top),
                Pos2::new(c.x + r * 0.55, bot),
            );
            painter.rect_stroke(body, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        IconKind::Help => {
            painter.circle_stroke(c, r * 0.92, stroke);
            let galley = painter.layout_no_wrap(
                "?".to_owned(),
                FontId::proportional(s * 0.68),
                color,
            );
            paint_centered_galley(painter, rect, galley, color);
        }
    }
}

/// Compact square icon-only button for pane headers and tight controls.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    tooltip: &str,
    danger_hover: bool,
) -> Response {
    let size = Vec2::splat(24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let (fill, stroke_col, icon_col) = if response.hovered() {
        if danger_hover {
            (ACCENT_RED_SOFT, Color32::from_rgb(252, 165, 165), ACCENT_RED)
        } else {
            (
                Color32::from_rgb(226, 232, 240),
                Color32::from_rgb(203, 213, 225),
                TEXT_PRIMARY,
            )
        }
    } else if response.is_pointer_button_down_on() {
        (ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE)
    } else {
        (Color32::TRANSPARENT, Color32::TRANSPARENT, TEXT_SECONDARY)
    };

    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(5), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, stroke_col),
            StrokeKind::Inside,
        );
    }
    paint_icon(painter, rect.shrink(4.5), icon, icon_col);

    response.on_hover_text(tooltip)
}

/// Square icon button with a distinct active/recording visual state.
pub fn toggle_icon_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    tooltip: &str,
    active: bool,
    active_fg: Color32,
    active_bg: Color32,
    active_border: Color32,
) -> Response {
    let size = Vec2::splat(24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    let (fill, stroke_col, icon_col) = if active {
        let fill = if response.hovered() {
            active_border.linear_multiply(0.55)
        } else {
            active_bg
        };
        (fill, active_border, active_fg)
    } else if response.hovered() {
        (
            Color32::from_rgb(226, 232, 240),
            Color32::from_rgb(203, 213, 225),
            TEXT_PRIMARY,
        )
    } else if response.is_pointer_button_down_on() {
        (ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE)
    } else {
        (Color32::TRANSPARENT, Color32::TRANSPARENT, TEXT_SECONDARY)
    };

    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(5), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, stroke_col),
            StrokeKind::Inside,
        );
    }
    paint_icon(painter, rect.shrink(4.5), icon, icon_col);

    response.on_hover_text(tooltip)
}

/// Refined toolbar button with a crisp vector icon and optically centered label.
pub fn toolbar_icon_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    label: &str,
    tooltip: &str,
    enabled: bool,
    danger_tint: bool,
) -> Response {
    let font_id = FontId::proportional(12.5);
    let text_galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        font_id,
        if enabled { TEXT_PRIMARY } else { TEXT_MUTED },
    );
    let icon_sz = 14.0;
    let pad_x = 9.0;
    let gap = 5.0;
    let content_w = icon_sz + gap + text_galley.size().x;
    let width = (pad_x * 2.0 + content_w).ceil();
    let height = 26.0;

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);

    let (fill, border, fg) = if !enabled {
        (
            Color32::from_rgb(241, 245, 249),
            Color32::from_rgb(226, 232, 240),
            Color32::from_rgb(148, 163, 184),
        )
    } else if response.is_pointer_button_down_on() {
        if danger_tint {
            (ACCENT_RED_SOFT, ACCENT_RED, ACCENT_RED)
        } else {
            (ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE)
        }
    } else if response.hovered() {
        if danger_tint {
            (ACCENT_RED_SOFT, Color32::from_rgb(252, 165, 165), ACCENT_RED)
        } else {
            (
                Color32::from_rgb(238, 242, 248),
                Color32::from_rgb(180, 192, 208),
                TEXT_PRIMARY,
            )
        }
    } else if danger_tint {
        (
            Color32::from_rgb(255, 250, 250),
            Color32::from_rgb(254, 202, 202),
            Color32::from_rgb(185, 28, 28),
        )
    } else {
        (
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(212, 220, 232),
            TEXT_PRIMARY,
        )
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let start_x = (rect.center().x - content_w * 0.5).round();
    let icon_rect = Rect::from_min_size(
        Pos2::new(start_x, (rect.center().y - icon_sz * 0.5).round()),
        Vec2::splat(icon_sz),
    );
    paint_icon(painter, icon_rect, icon, fg);

    let text_x = (icon_rect.max.x + gap).round();
    let text_y = optical_vcenter_y(rect.center().y, &text_galley);
    painter.galley(Pos2::new(text_x, text_y), text_galley, fg);

    response.on_hover_text(tooltip)
}

/// Primary/status pill button with optically centered text (both X and Y).
pub fn centered_action_button(
    ui: &mut egui::Ui,
    label: &str,
    bg: Color32,
    hover_bg: Color32,
    border: Option<Color32>,
    fg: Color32,
    min_width: f32,
) -> Response {
    let font_id = FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let width = (galley.size().x + 18.0).max(min_width).ceil();
    let height = 24.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let fill = if response.hovered() || response.is_pointer_button_down_on() {
        hover_bg
    } else {
        bg
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    if let Some(border_col) = border {
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, border_col),
            StrokeKind::Inside,
        );
    }
    paint_centered_galley(painter, rect, galley, fg);
    response
}

/// Compact font-size stepper (`A-` | `14` | `A+`) with optically centered segments.
pub fn font_size_stepper(ui: &mut egui::Ui, font_size: &mut f32) {
    let height = 26.0;
    let btn_w = 28.0;
    let val_w = 28.0;
    let total_w = btn_w * 2.0 + val_w;
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());

    let painter = ui.painter();
    painter.rect_filled(outer_rect, CornerRadius::same(6), Color32::WHITE);
    painter.rect_stroke(
        outer_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, Color32::from_rgb(212, 220, 232)),
        StrokeKind::Inside,
    );

    let dec_rect = Rect::from_min_size(outer_rect.min, Vec2::new(btn_w, height));
    let val_rect = Rect::from_min_size(
        Pos2::new(dec_rect.max.x, outer_rect.min.y),
        Vec2::new(val_w, height),
    );
    let inc_rect = Rect::from_min_size(
        Pos2::new(val_rect.max.x, outer_rect.min.y),
        Vec2::new(btn_w, height),
    );

    let dec_resp = ui
        .interact(dec_rect, ui.id().with("font_dec"), Sense::click())
        .on_hover_text("Decrease font size");
    let inc_resp = ui
        .interact(inc_rect, ui.id().with("font_inc"), Sense::click())
        .on_hover_text("Increase font size");

    let hover_fill = Color32::from_rgb(238, 242, 248);
    if dec_resp.hovered() {
        painter.rect_filled(
            dec_rect.shrink(1.0),
            CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 },
            hover_fill,
        );
    }
    if inc_resp.hovered() {
        painter.rect_filled(
            inc_rect.shrink(1.0),
            CornerRadius { nw: 0, sw: 0, ne: 5, se: 5 },
            hover_fill,
        );
    }

    let div_stroke = Stroke::new(1.0, Color32::from_rgb(226, 232, 240));
    painter.line_segment(
        [Pos2::new(dec_rect.max.x, outer_rect.min.y + 4.0), Pos2::new(dec_rect.max.x, outer_rect.max.y - 4.0)],
        div_stroke,
    );
    painter.line_segment(
        [Pos2::new(val_rect.max.x, outer_rect.min.y + 4.0), Pos2::new(val_rect.max.x, outer_rect.max.y - 4.0)],
        div_stroke,
    );

    let dec_galley = painter.layout_no_wrap("A-".to_owned(), FontId::proportional(11.5), TEXT_PRIMARY);
    let val_galley = painter.layout_no_wrap(
        format!("{:.0}", *font_size),
        FontId::monospace(11.5),
        TEXT_SECONDARY,
    );
    let inc_galley = painter.layout_no_wrap("A+".to_owned(), FontId::proportional(11.5), TEXT_PRIMARY);

    paint_centered_galley(painter, dec_rect, dec_galley, TEXT_PRIMARY);
    paint_centered_galley(painter, val_rect, val_galley, TEXT_SECONDARY);
    paint_centered_galley(painter, inc_rect, inc_galley, TEXT_PRIMARY);

    if dec_resp.clicked() {
        *font_size = (*font_size - 1.0).clamp(9.0, 28.0);
    }
    if inc_resp.clicked() {
        *font_size = (*font_size + 1.0).clamp(9.0, 28.0);
    }
}

/// Optically centered rounded status badge pill.
pub fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    let font_id = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font_id, fg);
    let width = (galley.size().x + 18.0).ceil();
    let height = 22.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), bg);
    paint_centered_galley(painter, rect, galley, fg);
}

/// Clickable optically centered rounded badge pill (e.g. active REC indicator).
pub fn clickable_pill_badge(
    ui: &mut egui::Ui,
    text: &str,
    bg: Color32,
    border: Color32,
    fg: Color32,
    tooltip: &str,
) -> Response {
    let font_id = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font_id, fg);
    let width = (galley.size().x + 14.0).ceil();
    let height = 20.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    paint_centered_galley(painter, rect, galley, fg);
    response.on_hover_text(tooltip)
}
