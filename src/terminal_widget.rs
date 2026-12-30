use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, EventFilter, FontId, Id, Key, Pos2,
    Rect, Sense, Stroke, StrokeKind, Vec2,
};
use unicode_width::UnicodeWidthChar;

use crate::serial_session::LineEnding;
use crate::split_tree::SplitDirection;
use crate::terminal::{
    encode_key_press, encode_paste, is_copy_shortcut, is_paste_shortcut, vt100_color_to_egui,
    CachedBgSpan, CachedTextRun, CachedVisualRow, CellPos, CompactLine, TerminalSelection,
    VisibleRow, VtTerminal, TERM_BG, TERM_CURSOR_BG, TERM_CURSOR_FG, TERM_FG, TERM_SELECTION_BG,
    TERM_SELECTION_FG,
};
use crate::ui_theme::{
    paint_centered_galley, ACCENT_BLUE, ACCENT_BLUE_SOFT, TEXT_MUTED, TEXT_SECONDARY,
};

const SCROLLBAR_WIDTH: f32 = 12.0;

pub const TERMINAL_EVENT_FILTER: EventFilter = EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
};

pub fn terminal_canvas_id(pane_id: u64) -> Id {
    Id::new(("term_canvas", pane_id))
}

#[derive(Default)]
pub struct TerminalCanvasOutput {
    pub clicked: bool,
    pub tx_bytes: Vec<u8>,
    pub local_echo_bytes: Vec<u8>,
    pub copy_text: Option<String>,
    pub request_paste: bool,
    pub request_clear: bool,
    pub request_toggle_record: bool,
    pub request_save_log: bool,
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
    is_recording: bool,
    can_close: bool,
    font_size: f32,
    line_ending: LineEnding,
    local_echo: bool,
) -> TerminalCanvasOutput {
    let mut output = TerminalCanvasOutput::default();
    let avail = ui.available_size();
    let desired = Vec2::new(avail.x.max(40.0), avail.y.max(40.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());

    let hist_len = terminal.history_len();
    let show_scrollbar = hist_len > 0 && rect.width() > 80.0;

    let text_area_rect = if show_scrollbar {
        Rect::from_min_max(
            rect.min,
            Pos2::new((rect.max.x - SCROLLBAR_WIDTH).max(rect.min.x + 20.0), rect.max.y),
        )
    } else {
        rect
    };

    let canvas_id = terminal_canvas_id(pane_id);
    let response = ui.interact(text_area_rect, canvas_id, Sense::click_and_drag());

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }

    if response.clicked() || response.drag_started() || response.secondary_clicked() {
        output.clicked = true;
    }

    let font_id = FontId::monospace(font_size);
    let ppp = ui.ctx().pixels_per_point().max(0.5);
    let (char_w, line_h) = ui.fonts(|fonts| {
        // `epaint::text::layout` snaps each glyph cursor advance via `round_to_pixel`,
        // so matching `round_to_pixel(glyph_width)` guarantees 0px cumulative drift between
        // multi-character Galleys and column-indexed cursor/selection coordinates on all DPIs.
        let raw_w = fonts.glyph_width(&font_id, '0').max(1.0);
        let snapped_w = ((raw_w * ppp).round() / ppp).max(1.0);
        let raw_h = (fonts.row_height(&font_id) * 1.12).max(font_size * 1.28);
        let snapped_h = ((raw_h * ppp).round() / ppp).max(1.0);
        (snapped_w, snapped_h)
    });

    let pad_left = 12.0;
    let pad_right = if show_scrollbar { 6.0 } else { 12.0 };
    let pad_y = 8.0;
    let origin_x = ((text_area_rect.min.x + pad_left) * ppp).round() / ppp;
    let origin_y = ((text_area_rect.min.y + pad_y) * ppp).round() / ppp;
    let inner_rect = Rect::from_min_max(
        Pos2::new(origin_x, origin_y),
        Pos2::new(
            (text_area_rect.max.x - pad_right).max(origin_x + char_w),
            (text_area_rect.max.y - pad_y).max(origin_y + line_h),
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
            let lines = (scroll_delta / line_h * 2.5).round() as isize;
            let lines = if lines == 0 {
                if scroll_delta > 0.0 { 1 } else { -1 }
            } else {
                lines
            };
            terminal.scroll_by(lines);
        }
    }

    // Right-click context menu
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
        let rec_label = if is_recording {
            "Stop Live Log"
        } else {
            "Start Live Log..."
        };
        if ui.button(rec_label).clicked() {
            output.request_toggle_record = true;
            ui.close_menu();
        }
        if ui.button("Save Existing Log...").clicked() {
            output.request_save_log = true;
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

    // Keyboard input handling when this pane is focused and no other text field / popup owns focus.
    let other_input_active = ui.memory(|m| {
        m.any_popup_open() || m.focused().is_some_and(|id| id != canvas_id)
    });
    if is_focused && !other_input_active {
        let mut need_repaint = false;
        ui.memory_mut(|m| {
            if m.focused() != Some(canvas_id) {
                m.request_focus(canvas_id);
                need_repaint = true;
            }
            m.set_focus_lock_filter(canvas_id, TERMINAL_EVENT_FILTER);
        });
        if need_repaint {
            ui.ctx().request_repaint();
        }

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
                Event::Ime(egui::ImeEvent::Commit(text)) => {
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
                    if modifiers.shift && key == Key::Home {
                        terminal.scroll_to_top();
                        continue;
                    }
                    if modifiers.shift && key == Key::End {
                        terminal.scroll_to_bottom();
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

    // Paint terminal background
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

    // Paint visible rows using per-row pre-shaped Galley cache (avoids re-shaping unchanged rows).
    let (v_rows, v_cols) = terminal.size();
    let selection = terminal.selection;
    let epoch = terminal.content_epoch();
    let font_bits = font_size.to_bits();
    let ppp_bits = ppp.to_bits();

    let cache_fully_valid = terminal.render_cache.last_epoch == epoch
        && terminal.render_cache.last_font_bits == font_bits
        && terminal.render_cache.last_ppp_bits == ppp_bits
        && terminal.render_cache.last_cols == v_cols
        && terminal.render_cache.last_selection == selection
        && terminal.render_cache.rows.len() == v_rows as usize;

    if !cache_fully_valid {
        if terminal.render_cache.rows.len() != v_rows as usize {
            terminal.render_cache.rows.resize(v_rows as usize, None);
        }
        let mut run_text = String::with_capacity(v_cols as usize);

        for r in 0..v_rows {
            let sel_cols = selection_cols_for_row(selection, r, v_cols);
            let existing_key = terminal.render_cache.rows[r as usize]
                .as_ref()
                .map(|c| c.key);

            let maybe_new_row = match terminal.visible_row(r) {
                VisibleRow::History(hist_line) => {
                    let key =
                        hash_history_row_key(hist_line.id, font_bits, ppp_bits, v_cols, sel_cols);
                    if existing_key == Some(key) {
                        None
                    } else {
                        Some(build_cached_history_row(
                            &painter,
                            hist_line,
                            v_cols,
                            &font_id,
                            sel_cols,
                            key,
                        ))
                    }
                }
                VisibleRow::Live(live_r) => {
                    let screen = terminal.screen();
                    let key =
                        hash_live_row_key(screen, live_r, v_cols, font_bits, ppp_bits, sel_cols);
                    if existing_key == Some(key) {
                        None
                    } else {
                        Some(build_cached_live_row(
                            &painter,
                            screen,
                            live_r,
                            r,
                            v_cols,
                            &font_id,
                            selection,
                            key,
                            &mut run_text,
                        ))
                    }
                }
            };

            if let Some(new_row) = maybe_new_row {
                terminal.render_cache.rows[r as usize] = Some(new_row);
            }
        }

        terminal.render_cache.last_epoch = epoch;
        terminal.render_cache.last_font_bits = font_bits;
        terminal.render_cache.last_ppp_bits = ppp_bits;
        terminal.render_cache.last_cols = v_cols;
        terminal.render_cache.last_selection = selection;
    }

    for r in 0..v_rows {
        if let Some(cached) = &terminal.render_cache.rows[r as usize] {
            let y = inner_rect.min.y + r as f32 * line_h;
            blit_cached_row(&painter, cached, inner_rect.min.x, y, char_w, line_h);
        }
    }

    // Cursor rendering when at live bottom and cursor is visible
    let screen = terminal.screen();
    if terminal.scrollback_offset() == 0 && !screen.hide_cursor() {
        let (cr, cc) = screen.cursor_position();
        if cr < v_rows && cc < v_cols {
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
                    if cell.has_contents() {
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

    // Draggable vertical scrollbar for instant navigation across 100k+ history lines
    if show_scrollbar {
        let track_rect = Rect::from_min_max(
            Pos2::new(rect.max.x - SCROLLBAR_WIDTH, rect.min.y + 4.0),
            Pos2::new(rect.max.x - 2.0, rect.max.y - 4.0),
        );
        let sb_resp = ui.interact(
            track_rect,
            ui.id().with(("term_scrollbar", pane_id)),
            Sense::click_and_drag(),
        );
        if sb_resp.hovered() || sb_resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }

        let total_lines = hist_len + v_rows as usize;
        let track_h = track_rect.height().max(1.0);
        let thumb_h = ((v_rows as f32 / total_lines as f32) * track_h)
            .clamp(28.0, track_h);
        let max_travel = (track_h - thumb_h).max(1.0);

        if sb_resp.clicked() || sb_resp.dragged() {
            output.clicked = true;
            if let Some(pointer) = sb_resp.interact_pointer_pos() {
                let frac_from_top =
                    ((pointer.y - track_rect.min.y - thumb_h * 0.5) / max_travel).clamp(0.0, 1.0);
                let new_offset = ((1.0 - frac_from_top) * hist_len as f32).round() as usize;
                terminal.set_scrollback_offset(new_offset);
            }
        }

        let offset = terminal.scrollback_offset();
        let frac_from_top = 1.0 - (offset as f32 / hist_len.max(1) as f32);
        let thumb_top = track_rect.min.y + frac_from_top * max_travel;
        let thumb_rect = Rect::from_min_size(
            Pos2::new(track_rect.min.x + 2.0, thumb_top),
            Vec2::new((track_rect.width() - 4.0).max(4.0), thumb_h),
        );

        let thumb_color = if sb_resp.dragged() {
            ACCENT_BLUE
        } else if sb_resp.hovered() {
            Color32::from_rgb(148, 163, 184)
        } else {
            Color32::from_rgb(203, 213, 225)
        };
        painter.rect_filled(thumb_rect, CornerRadius::same(3), thumb_color);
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
        let right_margin = if show_scrollbar {
            SCROLLBAR_WIDTH + 10.0
        } else {
            12.0
        };
        let badge_rect = Rect::from_min_size(
            Pos2::new(
                (rect.max.x - badge_size.x - right_margin).max(rect.min.x + 6.0),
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

fn selection_cols_for_row(
    selection: Option<TerminalSelection>,
    visual_row: u16,
    max_cols: u16,
) -> Option<(u16, u16)> {
    let sel = selection?;
    let (start, end) = sel.normalized();
    if visual_row < start.row || visual_row > end.row {
        return None;
    }
    let c0 = if visual_row == start.row { start.col } else { 0 };
    let c1 = if visual_row == end.row {
        end.col.min(max_cols.saturating_sub(1))
    } else {
        max_cols.saturating_sub(1)
    };
    (c0 <= c1).then_some((c0, c1))
}

#[inline]
fn fnv_mix(mut hash: u64, val: u64) -> u64 {
    hash ^= val;
    hash.wrapping_mul(0x1000_0000_01b3)
}

fn hash_history_row_key(
    line_id: u64,
    font_bits: u32,
    ppp_bits: u32,
    max_cols: u16,
    sel_cols: Option<(u16, u16)>,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = fnv_mix(h, 1); // history tag
    h = fnv_mix(h, line_id);
    h = fnv_mix(h, font_bits as u64);
    h = fnv_mix(h, ppp_bits as u64);
    h = fnv_mix(h, max_cols as u64);
    if let Some((c0, c1)) = sel_cols {
        h = fnv_mix(h, ((c0 as u64) << 16) | (c1 as u64) | (1u64 << 32));
    }
    h
}

fn hash_live_row_key(
    screen: &vt100::Screen,
    live_row: u16,
    s_cols: u16,
    font_bits: u32,
    ppp_bits: u32,
    sel_cols: Option<(u16, u16)>,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = fnv_mix(h, 2); // live tag
    h = fnv_mix(h, font_bits as u64);
    h = fnv_mix(h, ppp_bits as u64);
    h = fnv_mix(h, s_cols as u64);
    if let Some((c0, c1)) = sel_cols {
        h = fnv_mix(h, ((c0 as u64) << 16) | (c1 as u64) | (1u64 << 32));
    }

    for c in 0..s_cols {
        let Some(cell) = screen.cell(live_row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let has_contents = cell.has_contents();
        let has_style = cell.bgcolor() != vt100::Color::Default
            || cell.inverse()
            || cell.underline();
        if !has_contents && !has_style {
            continue;
        }
        let flags = (c as u64)
            | ((cell.inverse() as u64) << 16)
            | ((cell.bold() as u64) << 17)
            | ((cell.underline() as u64) << 18)
            | ((cell.is_wide() as u64) << 19);
        h = fnv_mix(h, flags);
        h = fnv_mix(h, color_hash_bits(cell.fgcolor()) as u64);
        h = fnv_mix(h, color_hash_bits(cell.bgcolor()) as u64);
        if has_contents {
            for &b in cell.contents().as_bytes() {
                h = fnv_mix(h, b as u64);
            }
        }
    }
    h
}

#[inline]
fn color_hash_bits(color: vt100::Color) -> u32 {
    match color {
        vt100::Color::Default => 0,
        vt100::Color::Idx(i) => 1u32 | ((i as u32) << 2),
        vt100::Color::Rgb(r, g, b) => 2u32 | ((r as u32) << 2) | ((g as u32) << 10) | ((b as u32) << 18),
    }
}

fn blit_cached_row(
    painter: &egui::Painter,
    cached: &CachedVisualRow,
    origin_x: f32,
    y: f32,
    char_w: f32,
    line_h: f32,
) {
    for bg in &cached.bgs {
        let rect = Rect::from_min_size(
            Pos2::new(origin_x + bg.start_col as f32 * char_w, y),
            Vec2::new(bg.len_cols as f32 * char_w, line_h),
        );
        painter.rect_filled(rect, CornerRadius::ZERO, bg.color);
    }
    for run in &cached.runs {
        let x = origin_x + run.start_col as f32 * char_w;
        painter.galley(Pos2::new(x, y), std::sync::Arc::clone(&run.galley), run.fg);
        if run.underline {
            let uy = y + line_h - 1.5;
            painter.line_segment(
                [Pos2::new(x, uy), Pos2::new(x + run.len_cols as f32 * char_w, uy)],
                Stroke::new(1.0, run.fg),
            );
        }
    }
}

fn build_cached_history_row(
    painter: &egui::Painter,
    line: &CompactLine,
    max_cols: u16,
    font_id: &FontId,
    sel_cols: Option<(u16, u16)>,
    key: u64,
) -> CachedVisualRow {
    let mut bgs = Vec::new();
    let mut runs = Vec::new();

    if let Some((c0, c1)) = sel_cols {
        bgs.push(CachedBgSpan {
            start_col: c0,
            len_cols: c1 - c0 + 1,
            color: TERM_SELECTION_BG,
        });
    }

    for span in line.spans.iter() {
        if span.col_start >= max_cols {
            break;
        }
        let visible_col_len = span.col_len.min(max_cols - span.col_start);
        if visible_col_len == 0 {
            continue;
        }

        let span_slice = &line.text[span.byte_start as usize..span.byte_end as usize];

        if let Some((sel_start, sel_end)) = sel_cols {
            let span_end = span.col_start.saturating_add(visible_col_len).saturating_sub(1);
            let overlaps = !(span_end < sel_start || span.col_start > sel_end);
            if overlaps {
                let mut col = span.col_start;
                for ch in span_slice.chars() {
                    if col >= max_cols {
                        break;
                    }
                    let w = if span.is_wide {
                        2
                    } else {
                        UnicodeWidthChar::width(ch).unwrap_or(1).max(1) as u16
                    };
                    let in_sel = col >= sel_start && col <= sel_end;
                    if !in_sel && span.bg != TERM_BG {
                        bgs.push(CachedBgSpan {
                            start_col: col,
                            len_cols: w,
                            color: span.bg,
                        });
                    }
                    let fg = if in_sel { TERM_SELECTION_FG } else { span.fg };
                    if ch != ' ' {
                        let galley = painter.layout_no_wrap(ch.to_string(), font_id.clone(), fg);
                        runs.push(CachedTextRun {
                            start_col: col,
                            len_cols: w,
                            fg,
                            underline: span.underline,
                            galley,
                        });
                    }
                    col = col.saturating_add(w);
                }
                continue;
            }
        }

        if span.bg != TERM_BG {
            bgs.push(CachedBgSpan {
                start_col: span.col_start,
                len_cols: visible_col_len,
                color: span.bg,
            });
        }
        let draw_str = if visible_col_len < span.col_len {
            truncate_str_to_cols(span_slice, visible_col_len, span.is_wide)
        } else {
            span_slice
        };
        if !draw_str.trim().is_empty() || span.underline {
            let galley = painter.layout_no_wrap(draw_str.to_owned(), font_id.clone(), span.fg);
            runs.push(CachedTextRun {
                start_col: span.col_start,
                len_cols: visible_col_len,
                fg: span.fg,
                underline: span.underline,
                galley,
            });
        }
    }

    CachedVisualRow { key, bgs, runs }
}

fn truncate_str_to_cols(s: &str, max_cols: u16, is_wide: bool) -> &str {
    let mut cols = 0u16;
    for (idx, ch) in s.char_indices() {
        let w = if is_wide {
            2
        } else {
            UnicodeWidthChar::width(ch).unwrap_or(1).max(1) as u16
        };
        if cols.saturating_add(w) > max_cols {
            return &s[..idx];
        }
        cols = cols.saturating_add(w);
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn build_cached_live_row(
    painter: &egui::Painter,
    screen: &vt100::Screen,
    live_row: u16,
    visual_row: u16,
    s_cols: u16,
    font_id: &FontId,
    selection: Option<TerminalSelection>,
    key: u64,
    run_text: &mut String,
) -> CachedVisualRow {
    let mut bgs = Vec::new();
    let mut runs = Vec::new();

    // Pass 1: batched background spans
    let mut bg_start_col: Option<u16> = None;
    let mut bg_color = TERM_BG;

    for c in 0..s_cols {
        let Some(cell) = screen.cell(live_row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let selected = selection.map_or(false, |s| s.contains(visual_row, c));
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
                    bgs.push(CachedBgSpan {
                        start_col: start,
                        len_cols: c - start,
                        color: bg_color,
                    });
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
            bgs.push(CachedBgSpan {
                start_col: start,
                len_cols: s_cols - start,
                color: bg_color,
            });
        }
    }

    // Pass 2: batched foreground text runs (zero-alloc empty cell fast path!)
    run_text.clear();
    let mut run_start_col: u16 = 0;
    let mut run_len_cols: u16 = 0;
    let mut run_fg = TERM_FG;
    let mut run_underline = false;
    let mut run_has_non_space = false;

    let flush_run = |runs: &mut Vec<CachedTextRun>,
                     run_text: &mut String,
                     start_col: u16,
                     len_cols: u16,
                     fg: Color32,
                     underline: bool,
                     has_non_space: bool| {
        if run_text.is_empty() {
            return;
        }
        if has_non_space || underline {
            let trimmed = if underline {
                run_text.as_str()
            } else {
                run_text.trim_end_matches(' ')
            };
            if !trimmed.is_empty() || underline {
                let galley = painter.layout_no_wrap(trimmed.to_owned(), font_id.clone(), fg);
                runs.push(CachedTextRun {
                    start_col,
                    len_cols,
                    fg,
                    underline,
                    galley,
                });
            }
        }
        run_text.clear();
    };

    for c in 0..s_cols {
        let Some(cell) = screen.cell(live_row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }

        let selected = selection.map_or(false, |s| s.contains(visual_row, c));
        let fg = if selected {
            TERM_SELECTION_FG
        } else if cell.inverse() {
            vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
        } else {
            vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
        };
        let underline = cell.underline();

        // Zero-allocation fast path for empty cells (75-90% of a typical screen!)
        if !cell.has_contents() {
            if run_text.is_empty() {
                if underline {
                    run_start_col = c;
                    run_len_cols = 1;
                    run_fg = fg;
                    run_underline = true;
                    run_has_non_space = false;
                    run_text.push(' ');
                }
            } else if fg == run_fg && underline == run_underline {
                run_len_cols = run_len_cols.saturating_add(1);
                run_text.push(' ');
            } else {
                flush_run(
                    &mut runs,
                    run_text,
                    run_start_col,
                    run_len_cols,
                    run_fg,
                    run_underline,
                    run_has_non_space,
                );
                if underline {
                    run_start_col = c;
                    run_len_cols = 1;
                    run_fg = fg;
                    run_underline = true;
                    run_has_non_space = false;
                    run_text.push(' ');
                }
            }
            continue;
        }

        let contents = cell.contents();
        // Isolate wide OR non-ASCII glyphs (which may come from proportional fallback fonts)
        // so subsequent ASCII characters always snap back to exact `col * char_w`.
        if cell.is_wide() || !contents.is_ascii() {
            flush_run(
                &mut runs,
                run_text,
                run_start_col,
                run_len_cols,
                run_fg,
                run_underline,
                run_has_non_space,
            );
            if !contents.is_empty() {
                let galley = painter.layout_no_wrap(contents, font_id.clone(), fg);
                runs.push(CachedTextRun {
                    start_col: c,
                    len_cols: if cell.is_wide() { 2 } else { 1 },
                    fg,
                    underline,
                    galley,
                });
            }
            run_has_non_space = false;
            continue;
        }

        let ch = if contents.is_empty() { " " } else { &contents };
        let is_space = ch == " ";

        if run_text.is_empty() {
            run_start_col = c;
            run_len_cols = 1;
            run_fg = fg;
            run_underline = underline;
            run_has_non_space = !is_space;
            run_text.push_str(ch);
        } else if fg == run_fg && underline == run_underline {
            if !is_space {
                run_has_non_space = true;
            }
            run_len_cols = run_len_cols.saturating_add(1);
            run_text.push_str(ch);
        } else {
            flush_run(
                &mut runs,
                run_text,
                run_start_col,
                run_len_cols,
                run_fg,
                run_underline,
                run_has_non_space,
            );
            run_start_col = c;
            run_len_cols = 1;
            run_fg = fg;
            run_underline = underline;
            run_has_non_space = !is_space;
            run_text.push_str(ch);
        }
    }

    flush_run(
        &mut runs,
        run_text,
        run_start_col,
        run_len_cols,
        run_fg,
        run_underline,
        run_has_non_space,
    );

    CachedVisualRow { key, bgs, runs }
}

fn select_word_at(terminal: &mut VtTerminal, pos: CellPos) {
    let (_, cols) = terminal.size();
    if cols == 0 {
        return;
    }

    let is_word_char = |c: u16| -> bool {
        terminal.char_at(pos.row, c).map_or(false, |ch| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_and_arrows_are_captured_by_terminal_not_egui_focus() {
        let ctx = egui::Context::default();
        let mut terminal = VtTerminal::new(24, 80);
        let mut dummy_text = String::from("115200");
        let pane_id = 1;
        let canvas_id = terminal_canvas_id(pane_id);

        // Warm up two frames so egui locks TERMINAL_EVENT_FILTER on canvas_id.
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::TopBottomPanel::top("hdr").show(ctx, |ui| {
                    let _ = ui.button("Connect");
                    let _ = ui.text_edit_singleline(&mut dummy_text);
                });
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_terminal_canvas(
                        ui,
                        pane_id,
                        &mut terminal,
                        true,
                        true,
                        false,
                        false,
                        14.0,
                        LineEnding::Cr,
                        false,
                    );
                });
            });
        }

        // Send Tab, ArrowUp, and Escape while buttons and TextEdit exist in the UI.
        let mut raw = egui::RawInput::default();
        raw.events.push(Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        raw.events.push(Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        raw.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });

        let mut sent_bytes = Vec::new();
        let _ = ctx.run(raw, |ctx| {
            egui::TopBottomPanel::top("hdr").show(ctx, |ui| {
                let _ = ui.button("Connect");
                let _ = ui.text_edit_singleline(&mut dummy_text);
            });
            egui::CentralPanel::default().show(ctx, |ui| {
                let out = show_terminal_canvas(
                    ui,
                    pane_id,
                    &mut terminal,
                    true,
                    true,
                    false,
                    false,
                    14.0,
                    LineEnding::Cr,
                    false,
                );
                sent_bytes = out.tx_bytes;
            });
        });

        assert_eq!(sent_bytes, b"\t\x1b[A\x1b");
        assert_eq!(ctx.memory(|m| m.focused()), Some(canvas_id));
    }

    #[test]
    fn snapped_char_width_matches_epaint_galley_advance_across_dpis() {
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let font_id = FontId::monospace(13.5);
                let (snapped_w, glyph_xs) = ctx.fonts(|fonts| {
                    let raw_w = fonts.glyph_width(&font_id, '0').max(1.0);
                    let snapped = ((raw_w * ppp).round() / ppp).max(1.0);
                    let galley = fonts.layout_no_wrap(
                        "0123456789abcdefghijklmnopqrstuvwxyz2/".to_owned(),
                        font_id.clone(),
                        TERM_FG,
                    );
                    let xs: Vec<f32> = galley.rows[0].glyphs.iter().map(|g| g.pos.x).collect();
                    (snapped, xs)
                });
                for (i, x) in glyph_xs.iter().enumerate() {
                    let expected = i as f32 * snapped_w;
                    assert!(
                        (*x - expected).abs() < 0.01,
                        "At DPI {ppp}, col {i}: glyph x ({x}) drifted from col * char_w ({expected})"
                    );
                }
            });
        }
    }
}
