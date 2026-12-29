use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::serial_session::LineEnding;
use crate::split_tree::SplitDirection;
use crate::terminal::{
    encode_key_press, encode_paste, is_copy_shortcut, is_paste_shortcut, vt100_color_to_egui,
    CellPos, TerminalSelection, VtTerminal, TERM_BG, TERM_CURSOR_BG, TERM_CURSOR_FG, TERM_FG,
    TERM_SELECTION_BG, TERM_SELECTION_FG,
};
use crate::ui_theme::{
    paint_centered_galley, ACCENT_BLUE, ACCENT_BLUE_SOFT, TEXT_MUTED, TEXT_SECONDARY,
};

#[derive(Default)]
pub struct TerminalCanvasOutput {
    pub clicked: bool,
    pub tx_bytes: Vec<u8>,
    pub local_echo_bytes: Vec<u8>,
    pub copy_text: Option<String>,
    pub request_paste: bool,
    pub request_clear: bool,
    pub request_split: Option<SplitDirection>,
    pub request_close: bool,
    pub request_single_pane: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn show_terminal_canvas(
    ui: &mut egui::Ui,
    pane_id: u64,
    terminal: &mut VtTerminal,
    is_focused: bool,
    is_connected: bool,
    can_close: bool,
    font_size: f32,
    line_ending: LineEnding,
    local_echo: bool,
) -> TerminalCanvasOutput {
    let mut output = TerminalCanvasOutput::default();
    let avail = ui.available_size();
    let desired = Vec2::new(avail.x.max(40.0), avail.y.max(40.0));
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }

    if response.clicked() || response.drag_started() || response.secondary_clicked() {
        output.clicked = true;
    }

    let font_id = FontId::monospace(font_size);
    let (char_w, line_h) = ui.fonts(|fonts| {
        let w = fonts.glyph_width(&font_id, 'W').max(font_size * 0.55);
        let h = (fonts.row_height(&font_id) * 1.12).max(font_size * 1.28);
        (w, h)
    });

    let pad_x = 12.0;
    let pad_y = 8.0;
    let inner_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_x, rect.min.y + pad_y),
        Pos2::new(
            (rect.max.x - pad_x).max(rect.min.x + pad_x + char_w),
            (rect.max.y - pad_y).max(rect.min.y + pad_y + line_h),
        ),
    );

    let cols = ((inner_rect.width() / char_w).floor() as i32).clamp(10, 500) as u16;
    let rows = ((inner_rect.height() / line_h).floor() as i32).clamp(2, 200) as u16;
    terminal.resize(rows, cols);

    let pos_to_cell = |pos: Pos2| -> CellPos {
        let col = (((pos.x - inner_rect.min.x) / char_w).floor() as i32)
            .clamp(0, cols.saturating_sub(1) as i32) as u16;
        let row = (((pos.y - inner_rect.min.y) / line_h).floor() as i32)
            .clamp(0, rows.saturating_sub(1) as i32) as u16;
        CellPos { row, col }
    };

    // Mouse selection handling
    if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some(pos) = response.interact_pointer_pos() {
            let cell = pos_to_cell(pos);
            terminal.selection = Some(TerminalSelection {
                anchor: cell,
                head: cell,
            });
        }
    } else if response.dragged_by(egui::PointerButton::Primary) {
        if let Some(pos) = response.interact_pointer_pos() {
            let cell = pos_to_cell(pos);
            if let Some(sel) = &mut terminal.selection {
                sel.head = cell;
            }
        }
    } else if response.clicked_by(egui::PointerButton::Primary) {
        terminal.selection = None;
    }

    if response.double_clicked_by(egui::PointerButton::Primary) {
        if let Some(pos) = response.interact_pointer_pos() {
            let cell = pos_to_cell(pos);
            select_word_at(terminal, cell);
        }
    }

    // Mouse wheel scrollback
    if response.hovered() {
        let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_delta.abs() > 0.5 {
            let lines = (scroll_delta / line_h * 2.0).round() as isize;
            let lines = if lines == 0 {
                if scroll_delta > 0.0 { 1 } else { -1 }
            } else {
                lines
            };
            terminal.scroll_by(lines);
        }
    }

    // Right-click context menu (including explicit split-close actions)
    response.context_menu(|ui| {
        ui.set_min_width(175.0);
        let has_sel = terminal.selection.is_some();
        if ui
            .add_enabled(has_sel, egui::Button::new("Copy Selection"))
            .clicked()
        {
            output.copy_text = terminal.selected_text();
            ui.close_menu();
        }
        if ui.button("Paste").clicked() {
            output.request_paste = true;
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Clear Terminal").clicked() {
            output.request_clear = true;
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Split Right").clicked() {
            output.request_split = Some(SplitDirection::Horizontal);
            ui.close_menu();
        }
        if ui.button("Split Down").clicked() {
            output.request_split = Some(SplitDirection::Vertical);
            ui.close_menu();
        }
        if can_close {
            ui.separator();
            if ui.button("Close This Pane").clicked() {
                output.request_close = true;
                ui.close_menu();
            }
            if ui.button("Unsplit All (Keep Active)").clicked() {
                output.request_single_pane = true;
                ui.close_menu();
            }
        }
    });

    // Keyboard input handling when focused and no text field owns focus
    let any_widget_focused = ui.ctx().wants_keyboard_input();
    if is_focused && !any_widget_focused {
        let app_cursor = terminal.screen().application_cursor();
        let bracketed_paste = terminal.screen().bracketed_paste();
        let events = ui.input(|i| i.events.clone());

        for event in events {
            match event {
                Event::Copy => {
                    if let Some(text) = terminal.selected_text() {
                        output.copy_text = Some(text);
                    }
                }
                Event::Paste(text) => {
                    if is_connected && !text.is_empty() {
                        let (tx, echo) = encode_paste(&text, bracketed_paste, line_ending);
                        output.tx_bytes.extend_from_slice(&tx);
                        if local_echo {
                            output.local_echo_bytes.extend_from_slice(&echo);
                        }
                        terminal.scroll_to_bottom();
                    }
                }
                Event::Text(text) => {
                    if is_connected && !text.is_empty() {
                        let bytes = text.as_bytes();
                        output.tx_bytes.extend_from_slice(bytes);
                        if local_echo {
                            output.local_echo_bytes.extend_from_slice(bytes);
                        }
                        terminal.selection = None;
                        terminal.scroll_to_bottom();
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if is_copy_shortcut(modifiers, key) {
                        if let Some(text) = terminal.selected_text() {
                            output.copy_text = Some(text);
                        }
                        continue;
                    }
                    if is_paste_shortcut(modifiers, key) {
                        output.request_paste = true;
                        continue;
                    }
                    #[cfg(not(target_os = "macos"))]
                    if modifiers.ctrl && !modifiers.shift && key == Key::C {
                        if let Some(text) = terminal.selected_text() {
                            output.copy_text = Some(text);
                            terminal.selection = None;
                            continue;
                        }
                    }
                    if modifiers.shift && key == Key::PageUp {
                        terminal.scroll_by((rows as isize / 2).max(1));
                        continue;
                    }
                    if modifiers.shift && key == Key::PageDown {
                        terminal.scroll_by(-((rows as isize / 2).max(1)));
                        continue;
                    }

                    if is_connected {
                        if let Some((tx, echo)) =
                            encode_key_press(key, modifiers, app_cursor, line_ending)
                        {
                            output.tx_bytes.extend_from_slice(&tx);
                            if local_echo && !echo.is_empty() {
                                output.local_echo_bytes.extend_from_slice(&echo);
                            }
                            terminal.selection = None;
                            terminal.scroll_to_bottom();
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Paint terminal surface
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, TERM_BG);

    // Clean empty-state guidance when disconnected and no output yet
    if !terminal.has_content && !is_connected {
        let title_galley = painter.layout_no_wrap(
            "Disconnected".to_owned(),
            FontId::proportional(15.0),
            TEXT_SECONDARY,
        );
        let subtitle_galley = painter.layout_no_wrap(
            "Select a port and baud rate above, then click Connect".to_owned(),
            FontId::proportional(12.0),
            TEXT_MUTED,
        );
        let title_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.center().y - 11.0),
            Vec2::new(rect.width(), 22.0),
        );
        let sub_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.center().y + 13.0),
            Vec2::new(rect.width(), 20.0),
        );
        paint_centered_galley(&painter, title_rect, title_galley, TEXT_SECONDARY);
        paint_centered_galley(&painter, sub_rect, subtitle_galley, TEXT_MUTED);
        return output;
    }

    let screen = terminal.screen();
    let (s_rows, s_cols) = screen.size();
    let selection = terminal.selection;
    let mut run_text = String::with_capacity(s_cols as usize);

    for r in 0..s_rows {
        let y = inner_rect.min.y + r as f32 * line_h;

        // Pass 1: batched background spans
        let mut bg_start_col: Option<u16> = None;
        let mut bg_color = TERM_BG;

        for c in 0..s_cols {
            let Some(cell) = screen.cell(r, c) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let selected = selection.map_or(false, |s| s.contains(r, c));
            let cell_bg = if selected {
                TERM_SELECTION_BG
            } else if cell.inverse() {
                vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
            } else {
                vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
            };

            match bg_start_col {
                Some(_) if bg_color == cell_bg => {}
                Some(start) => {
                    if bg_color != TERM_BG {
                        let bg_rect = Rect::from_min_size(
                            Pos2::new(inner_rect.min.x + start as f32 * char_w, y),
                            Vec2::new((c - start) as f32 * char_w, line_h),
                        );
                        painter.rect_filled(bg_rect, CornerRadius::ZERO, bg_color);
                    }
                    bg_start_col = if cell_bg != TERM_BG { Some(c) } else { None };
                    bg_color = cell_bg;
                }
                None => {
                    if cell_bg != TERM_BG {
                        bg_start_col = Some(c);
                        bg_color = cell_bg;
                    }
                }
            }
        }
        if let Some(start) = bg_start_col {
            if bg_color != TERM_BG {
                let bg_rect = Rect::from_min_size(
                    Pos2::new(inner_rect.min.x + start as f32 * char_w, y),
                    Vec2::new((s_cols - start) as f32 * char_w, line_h),
                );
                painter.rect_filled(bg_rect, CornerRadius::ZERO, bg_color);
            }
        }

        // Pass 2: batched foreground text spans
        run_text.clear();
        let mut run_start_col: u16 = 0;
        let mut run_fg = TERM_FG;
        let mut run_underline = false;
        let mut run_has_non_space = false;

        let flush_run = |painter: &egui::Painter,
                         run_text: &mut String,
                         start_col: u16,
                         fg: Color32,
                         underline: bool,
                         has_non_space: bool| {
            if run_text.is_empty() {
                return;
            }
            let x = inner_rect.min.x + start_col as f32 * char_w;
            if has_non_space {
                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_TOP,
                    run_text.as_str(),
                    font_id.clone(),
                    fg,
                );
            }
            if underline {
                let end_x = x + run_text.chars().count() as f32 * char_w;
                let uy = y + line_h - 1.5;
                painter.line_segment(
                    [Pos2::new(x, uy), Pos2::new(end_x, uy)],
                    Stroke::new(1.0, fg),
                );
            }
            run_text.clear();
        };

        for c in 0..s_cols {
            let Some(cell) = screen.cell(r, c) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }

            let selected = selection.map_or(false, |s| s.contains(r, c));
            let fg = if selected {
                TERM_SELECTION_FG
            } else if cell.inverse() {
                vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
            } else {
                vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
            };
            let underline = cell.underline();
            let contents = cell.contents();
            let is_wide = cell.is_wide();

            if is_wide {
                flush_run(
                    &painter,
                    &mut run_text,
                    run_start_col,
                    run_fg,
                    run_underline,
                    run_has_non_space,
                );
                let x = inner_rect.min.x + c as f32 * char_w;
                if !contents.is_empty() {
                    painter.text(
                        Pos2::new(x, y),
                        Align2::LEFT_TOP,
                        &contents,
                        font_id.clone(),
                        fg,
                    );
                }
                if underline {
                    let uy = y + line_h - 1.5;
                    painter.line_segment(
                        [Pos2::new(x, uy), Pos2::new(x + 2.0 * char_w, uy)],
                        Stroke::new(1.0, fg),
                    );
                }
                run_has_non_space = false;
                continue;
            }

            let ch = if contents.is_empty() { " " } else { &contents };
            let is_space = ch == " ";

            if run_text.is_empty() {
                run_start_col = c;
                run_fg = fg;
                run_underline = underline;
                run_has_non_space = !is_space;
                run_text.push_str(ch);
            } else if fg == run_fg && underline == run_underline {
                if !is_space {
                    run_has_non_space = true;
                }
                run_text.push_str(ch);
            } else {
                flush_run(
                    &painter,
                    &mut run_text,
                    run_start_col,
                    run_fg,
                    run_underline,
                    run_has_non_space,
                );
                run_start_col = c;
                run_fg = fg;
                run_underline = underline;
                run_has_non_space = !is_space;
                run_text.push_str(ch);
            }
        }
        flush_run(
            &painter,
            &mut run_text,
            run_start_col,
            run_fg,
            run_underline,
            run_has_non_space,
        );
    }

    // Cursor rendering
    if terminal.scrollback_offset() == 0 && !screen.hide_cursor() {
        let (cr, cc) = screen.cursor_position();
        if cr < s_rows && cc < s_cols {
            let cursor_rect = Rect::from_min_size(
                Pos2::new(
                    inner_rect.min.x + cc as f32 * char_w,
                    inner_rect.min.y + cr as f32 * line_h,
                ),
                Vec2::new(char_w, line_h),
            );
            if is_focused {
                painter.rect_filled(cursor_rect, CornerRadius::same(2), TERM_CURSOR_BG);
                if let Some(cell) = screen.cell(cr, cc) {
                    let text = cell.contents();
                    if !text.is_empty() && text != " " {
                        painter.text(
                            cursor_rect.min,
                            Align2::LEFT_TOP,
                            &text,
                            font_id.clone(),
                            TERM_CURSOR_FG,
                        );
                    }
                }
            } else {
                painter.rect_stroke(
                    cursor_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.2, Color32::from_rgb(148, 163, 184)),
                    StrokeKind::Inside,
                );
            }
        }
    }

    // Scrollback indicator pill in bottom-right when scrolled up
    if terminal.scrollback_offset() > 0 {
        let badge_text = format!("History +{} lines · Bottom", terminal.scrollback_offset());
        let badge_galley = painter.layout_no_wrap(
            badge_text,
            FontId::proportional(11.5),
            ACCENT_BLUE,
        );
        let badge_id = ui.id().with(("scroll_bottom", pane_id));
        let badge_size = Vec2::new((badge_galley.size().x + 22.0).ceil(), 26.0);
        let badge_rect = Rect::from_min_size(
            Pos2::new(
                (rect.max.x - badge_size.x - 12.0).max(rect.min.x + 6.0),
                (rect.max.y - badge_size.y - 12.0).max(rect.min.y + 6.0),
            ),
            badge_size,
        );
        let badge_resp = ui.interact(badge_rect, badge_id, Sense::click());
        let fill = if badge_resp.hovered() {
            ACCENT_BLUE_SOFT
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 245)
        };
        painter.rect_filled(badge_rect, CornerRadius::same(13), fill);
        painter.rect_stroke(
            badge_rect,
            CornerRadius::same(13),
            Stroke::new(1.0, ACCENT_BLUE),
            StrokeKind::Inside,
        );
        paint_centered_galley(&painter, badge_rect, badge_galley, ACCENT_BLUE);
        if badge_resp.clicked() {
            terminal.scroll_to_bottom();
        }
    }

    output
}

fn select_word_at(terminal: &mut VtTerminal, pos: CellPos) {
    let screen = terminal.screen();
    let (_, cols) = screen.size();
    if cols == 0 {
        return;
    }

    let is_word_char = |c: u16| -> bool {
        screen
            .cell(pos.row, c)
            .and_then(|cell| cell.contents().chars().next())
            .map_or(false, |ch| {
                ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | ':')
            })
    };

    if !is_word_char(pos.col) {
        return;
    }

    let mut start = pos.col;
    while start > 0 && is_word_char(start - 1) {
        start -= 1;
    }
    let mut end = pos.col;
    while end + 1 < cols && is_word_char(end + 1) {
        end += 1;
    }

    terminal.selection = Some(TerminalSelection {
        anchor: CellPos {
            row: pos.row,
            col: start,
        },
        head: CellPos {
            row: pos.row,
            col: end,
        },
    });
}
