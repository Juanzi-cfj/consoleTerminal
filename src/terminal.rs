use std::collections::VecDeque;
use std::sync::Arc;

use eframe::egui::{self, Color32, Key, Modifiers};
use unicode_width::UnicodeWidthChar;

use crate::serial_session::LineEnding;
pub use crate::ui_theme::{
    TERM_BG, TERM_CURSOR_BG, TERM_CURSOR_FG, TERM_FG, TERM_SELECTION_BG, TERM_SELECTION_FG,
};

/// Default deep scrollback capacity (MobaXterm-class 100,000 lines, ~12 MB when full).
pub const DEFAULT_SCROLLBACK_LINES: usize = 100_000;

/// Small staging scrollback inside `vt100::Parser` before rows are compacted into `CompactLine`.
const VT_STAGING_SCROLLBACK: usize = 512;

pub const SCROLLBACK_PRESETS: &[(usize, &str)] = &[
    (10_000, "10,000 lines"),
    (50_000, "50,000 lines"),
    (100_000, "100,000 lines"),
    (200_000, "200,000 lines"),
    (500_000, "500,000 lines"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellPos {
    pub row: u16,
    pub col: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSelection {
    pub anchor: CellPos,
    pub head: CellPos,
}

impl TerminalSelection {
    pub fn normalized(self) -> (CellPos, CellPos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn contains(&self, row: u16, col: u16) -> bool {
        let (start, end) = self.normalized();
        let pos = CellPos { row, col };
        pos >= start && pos <= end
    }
}

/// Compact run-length-encoded style span inside a `CompactLine`.
#[derive(Debug, Clone)]
pub struct StyledSpan {
    pub byte_start: u32,
    pub byte_end: u32,
    pub col_start: u16,
    pub col_len: u16,
    pub fg: Color32,
    pub bg: Color32,
    pub underline: bool,
    pub is_wide: bool,
}

/// Memory-efficient archived scrollback line (~120 bytes avg vs ~4,800 bytes for a raw `vt100::Row`).
#[derive(Debug, Clone)]
pub struct CompactLine {
    pub id: u64,
    pub text: Box<str>,
    pub spans: Box<[StyledSpan]>,
}

/// Pre-shaped GPU-ready background span for a single terminal row.
#[derive(Clone)]
pub struct CachedBgSpan {
    pub start_col: u16,
    pub len_cols: u16,
    pub color: Color32,
}

/// Pre-shaped GPU-ready text run (`Arc<Galley>`) for a single terminal row.
#[derive(Clone)]
pub struct CachedTextRun {
    pub start_col: u16,
    pub len_cols: u16,
    pub fg: Color32,
    pub underline: bool,
    pub galley: Arc<egui::Galley>,
}

/// Cached shaped representation of one visible terminal row to avoid re-shaping unchanged rows.
#[derive(Clone)]
pub struct CachedVisualRow {
    pub key: u64,
    pub bgs: Vec<CachedBgSpan>,
    pub runs: Vec<CachedTextRun>,
}

/// Per-pane row-level galley cache keyed by content hash, font size, DPI, & live epoch.
#[derive(Default)]
pub struct RowRenderCache {
    pub last_epoch: u64,
    pub last_font_bits: u32,
    pub last_ppp_bits: u32,
    pub last_cols: u16,
    pub last_selection: Option<TerminalSelection>,
    pub rows: Vec<Option<CachedVisualRow>>,
}

impl CompactLine {
    /// Extracts plain text for columns `[col_start..=col_end]`, trimmed of trailing spaces.
    pub fn slice_text(&self, col_start: u16, col_end: u16) -> String {
        if self.spans.is_empty() || col_start > col_end {
            return String::new();
        }
        let mut out = String::new();
        let mut cursor_col = col_start;

        for span in self.spans.iter() {
            let span_end_col = span.col_start.saturating_add(span.col_len);
            if span_end_col <= col_start {
                continue;
            }
            if span.col_start > col_end {
                break;
            }

            if span.col_start > cursor_col {
                let gap = (span.col_start.min(col_end + 1) - cursor_col) as usize;
                for _ in 0..gap {
                    out.push(' ');
                }
                cursor_col = span.col_start;
            }

            let slice = &self.text[span.byte_start as usize..span.byte_end as usize];
            let mut c = span.col_start;
            for ch in slice.chars() {
                let w = if span.is_wide {
                    2
                } else {
                    UnicodeWidthChar::width(ch).unwrap_or(1).max(1) as u16
                };
                if c >= col_start && c <= col_end {
                    out.push(ch);
                    cursor_col = c.saturating_add(w);
                }
                c = c.saturating_add(w);
                if c > col_end {
                    break;
                }
            }
        }
        out.trim_end_matches(' ').to_string()
    }

    /// Returns the character at display column `target_col` if present.
    pub fn char_at_col(&self, target_col: u16) -> Option<char> {
        for span in self.spans.iter() {
            let span_end_col = span.col_start.saturating_add(span.col_len);
            if target_col < span.col_start {
                return None;
            }
            if target_col >= span_end_col {
                continue;
            }
            let slice = &self.text[span.byte_start as usize..span.byte_end as usize];
            let mut c = span.col_start;
            for ch in slice.chars() {
                let w = if span.is_wide {
                    2
                } else {
                    UnicodeWidthChar::width(ch).unwrap_or(1).max(1) as u16
                };
                if target_col >= c && target_col < c.saturating_add(w) {
                    return Some(ch);
                }
                c = c.saturating_add(w);
            }
        }
        None
    }
}

/// A visible row in the terminal viewport: either an archived `CompactLine` or a live `vt100` row.
pub enum VisibleRow<'a> {
    History(&'a CompactLine),
    Live(u16),
}

pub struct VtTerminal {
    parser: vt100::Parser,
    vt_has_scrollback: bool,
    history: VecDeque<CompactLine>,
    next_line_id: u64,
    rows: u16,
    cols: u16,
    scrollback_offset: usize,
    scrollback_limit: usize,
    content_epoch: u64,
    pub render_cache: RowRenderCache,
    pub selection: Option<TerminalSelection>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub has_content: bool,
}

impl VtTerminal {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self::with_scrollback_limit(rows, cols, DEFAULT_SCROLLBACK_LINES)
    }

    pub fn with_scrollback_limit(rows: u16, cols: u16, scrollback_limit: usize) -> Self {
        let rows = rows.max(2);
        let cols = cols.max(10);
        Self {
            parser: vt100::Parser::new(rows, cols, VT_STAGING_SCROLLBACK),
            vt_has_scrollback: false,
            history: VecDeque::new(),
            next_line_id: 1,
            rows,
            cols,
            scrollback_offset: 0,
            scrollback_limit,
            content_epoch: 1,
            render_cache: RowRenderCache::default(),
            selection: None,
            rx_bytes: 0,
            tx_bytes: 0,
            has_content: false,
        }
    }

    pub fn content_epoch(&self) -> u64 {
        self.content_epoch
    }

    fn bump_epoch(&mut self) {
        self.content_epoch = self.content_epoch.wrapping_add(1);
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    pub fn size(&self) -> (u16, u16) {
        (self.rows, self.cols)
    }

    pub fn scrollback_offset(&self) -> usize {
        self.scrollback_offset
    }

    pub fn history_len(&self) -> usize {
        if self.parser.screen().alternate_screen() {
            0
        } else {
            self.history.len()
        }
    }

    pub fn scrollback_limit(&self) -> usize {
        self.scrollback_limit
    }

    pub fn iter_history_text(&self) -> impl Iterator<Item = &str> {
        self.history.iter().map(|line| line.text.trim_end_matches(' '))
    }

    pub fn collect_live_text_lines(&self) -> Vec<String> {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let mut lines = Vec::with_capacity(rows as usize);
        let mut last_non_empty: Option<usize> = None;

        for r in 0..rows {
            let mut line = String::new();
            for c in 0..cols {
                if let Some(cell) = screen.cell(r, c) {
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let text = cell.contents();
                    if text.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(&text);
                    }
                }
            }
            let trimmed = line.trim_end_matches(' ').to_string();
            if !trimmed.is_empty() {
                last_non_empty = Some(r as usize);
            }
            lines.push(trimmed);
        }

        match last_non_empty {
            Some(last) => {
                lines.truncate(last + 1);
                lines
            }
            None => Vec::new(),
        }
    }

    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_limit = limit;
        while self.history.len() > self.scrollback_limit {
            self.history.pop_front();
        }
        self.scrollback_offset = self.scrollback_offset.min(self.history.len());
    }

    /// Maps a visible screen row `0..self.rows` to either an archived `CompactLine` or a live `vt100` row.
    pub fn visible_row(&self, visual_row: u16) -> VisibleRow<'_> {
        if self.parser.screen().alternate_screen() || self.scrollback_offset == 0 {
            return VisibleRow::Live(visual_row);
        }
        let hist_len = self.history.len();
        let offset = self.scrollback_offset.min(hist_len);
        let top_virtual = hist_len - offset;
        let v_idx = top_virtual + visual_row as usize;
        if v_idx < hist_len {
            VisibleRow::History(&self.history[v_idx])
        } else {
            VisibleRow::Live((v_idx - hist_len) as u16)
        }
    }

    pub fn process_rx(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.has_content = true;
        self.rx_bytes = self.rx_bytes.saturating_add(bytes.len() as u64);
        self.feed_and_harvest(bytes);
        self.bump_epoch();
    }

    /// Feeds local echo bytes directly into the local VT100 state without inflating rx_bytes.
    pub fn process_local_echo(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.has_content = true;
        self.feed_and_harvest(bytes);
        self.scroll_to_bottom();
        self.bump_epoch();
    }

    /// Writes a subtle system status line into the terminal (e.g. connect/disconnect markers).
    pub fn push_system_notice(&mut self, msg: &str) {
        self.has_content = true;
        let formatted = format!("\r\n\x1b[90m• {msg}\x1b[0m\r\n");
        self.feed_and_harvest(formatted.as_bytes());
        self.bump_epoch();
    }

    /// Feeds bytes to `vt100` in bounded chunks and compacts every scrolled-off row into `self.history`.
    fn feed_and_harvest(&mut self, mut remaining: &[u8]) {
        while !remaining.is_empty() {
            let split_at = find_harvest_chunk_end(remaining, self.rows, self.cols);
            let chunk = &remaining[..split_at];
            remaining = &remaining[split_at..];

            let was_alt = self.parser.screen().alternate_screen();
            let used_sentinel = if !was_alt && self.vt_has_scrollback {
                self.parser.set_scrollback(1);
                true
            } else {
                false
            };

            self.parser.process(chunk);

            if self.parser.screen().alternate_screen() {
                self.parser.set_scrollback(0);
                continue;
            }

            let new_lines = if used_sentinel {
                let after = self.parser.screen().scrollback();
                if after == 0 {
                    // Terminal was reset (RIS) or exited alternate screen; probe actual staging count.
                    self.parser.set_scrollback(usize::MAX);
                    let len = self.parser.screen().scrollback();
                    self.vt_has_scrollback = len > 0;
                    len
                } else {
                    after.saturating_sub(1)
                }
            } else {
                self.parser.set_scrollback(usize::MAX);
                let len = self.parser.screen().scrollback();
                if len > 0 {
                    self.vt_has_scrollback = true;
                }
                len
            };

            if new_lines > 0 && self.scrollback_limit > 0 {
                self.harvest_newest_staging_rows(new_lines);
            }

            self.parser.set_scrollback(0);
        }
    }

    fn harvest_newest_staging_rows(&mut self, count: usize) {
        // `vt100 0.15`'s `visible_rows()` requires `scrollback_offset <= self.rows` to avoid underflow.
        // Chunking ensures `count <= self.rows` in normal operation; clamping guarantees panic safety
        // even on explicit CSI scroll-up sequences like `\x1b[999S`.
        let readable_target = count.min(self.rows as usize);
        if readable_target == 0 {
            return;
        }
        self.parser.set_scrollback(readable_target);
        let actual_offset = self.parser.screen().scrollback();
        let readable = readable_target.min(actual_offset);
        for r in 0..readable {
            let line_id = self.next_line_id;
            self.next_line_id = self.next_line_id.wrapping_add(1);
            let line = compact_screen_row(self.parser.screen(), r as u16, self.cols, line_id);
            self.history.push_back(line);
        }

        let mut evicted = 0usize;
        while self.history.len() > self.scrollback_limit {
            self.history.pop_front();
            evicted += 1;
        }

        // Keep viewport anchored on the same historical lines if the user is currently scrolled up.
        if self.scrollback_offset > 0 {
            self.scrollback_offset = self
                .scrollback_offset
                .saturating_add(readable)
                .saturating_sub(evicted)
                .min(self.history.len());
        }
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(10);
        if rows != self.rows || cols != self.cols {
            self.rows = rows;
            self.cols = cols;
            self.parser.set_size(rows, cols);
            self.parser.set_scrollback(0);
            self.scrollback_offset = self.scrollback_offset.min(self.history.len());
            self.selection = None;
            self.render_cache.rows.clear();
            self.bump_epoch();
        }
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        if self.parser.screen().alternate_screen() {
            return;
        }
        let max_offset = self.history.len();
        let next = if delta_lines >= 0 {
            self.scrollback_offset
                .saturating_add(delta_lines as usize)
                .min(max_offset)
        } else {
            self.scrollback_offset
                .saturating_sub(delta_lines.unsigned_abs())
        };
        if next != self.scrollback_offset {
            self.scrollback_offset = next;
            self.selection = None;
            self.bump_epoch();
        }
    }

    pub fn set_scrollback_offset(&mut self, offset: usize) {
        if self.parser.screen().alternate_screen() {
            return;
        }
        let clamped = offset.min(self.history.len());
        if clamped != self.scrollback_offset {
            self.scrollback_offset = clamped;
            self.selection = None;
            self.bump_epoch();
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.scrollback_offset != 0 {
            self.scrollback_offset = 0;
            self.selection = None;
            self.bump_epoch();
        }
    }

    pub fn scroll_to_top(&mut self) {
        if !self.parser.screen().alternate_screen() {
            let max_offset = self.history.len();
            if self.scrollback_offset != max_offset {
                self.scrollback_offset = max_offset;
                self.selection = None;
                self.bump_epoch();
            }
        }
    }

    pub fn clear(&mut self) {
        self.parser = vt100::Parser::new(self.rows, self.cols, VT_STAGING_SCROLLBACK);
        self.vt_has_scrollback = false;
        self.history.clear();
        self.history.shrink_to_fit();
        self.render_cache.rows.clear();
        self.scrollback_offset = 0;
        self.selection = None;
        self.has_content = false;
        self.bump_epoch();
    }

    pub fn char_at(&self, visual_row: u16, col: u16) -> Option<char> {
        match self.visible_row(visual_row) {
            VisibleRow::History(line) => line.char_at_col(col),
            VisibleRow::Live(live_r) => self
                .parser
                .screen()
                .cell(live_r, col)
                .and_then(|cell| cell.contents().chars().next()),
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let (start, end) = sel.normalized();
        if self.rows == 0 || self.cols == 0 {
            return None;
        }

        let start_row = start.row.min(self.rows - 1);
        let end_row = end.row.min(self.rows - 1);
        let mut lines = Vec::with_capacity((end_row - start_row + 1) as usize);

        for r in start_row..=end_row {
            let c_start = if r == start_row {
                start.col.min(self.cols - 1)
            } else {
                0
            };
            let c_end = if r == end_row {
                end.col.min(self.cols - 1)
            } else {
                self.cols - 1
            };

            match self.visible_row(r) {
                VisibleRow::History(hist_line) => {
                    lines.push(hist_line.slice_text(c_start, c_end));
                }
                VisibleRow::Live(live_r) => {
                    let screen = self.parser.screen();
                    let mut line = String::new();
                    for c in c_start..=c_end {
                        if let Some(cell) = screen.cell(live_r, c) {
                            if cell.is_wide_continuation() {
                                continue;
                            }
                            let text = cell.contents();
                            if text.is_empty() {
                                line.push(' ');
                            } else {
                                line.push_str(&text);
                            }
                        }
                    }
                    lines.push(line.trim_end_matches(' ').to_string());
                }
            }
        }

        let joined = lines.join("\n");
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    }
}

fn find_harvest_chunk_end(bytes: &[u8], rows: u16, cols: u16) -> usize {
    // Keep worst-case scroll per chunk strictly <= `rows` so `vt100::Screen::cell` never underflows.
    let max_lines = (rows as usize).saturating_sub(2).max(1);
    let col_width = (cols as usize).max(10);
    let mut lines_used = 0usize;
    let mut col_bytes = 0usize;

    for (idx, &b) in bytes.iter().enumerate() {
        if matches!(b, b'\n' | b'\x0b' | b'\x0c') {
            lines_used += 1;
            col_bytes = 0;
        } else {
            col_bytes += 1;
            if col_bytes >= col_width {
                lines_used += 1;
                col_bytes = 0;
            }
        }
        if lines_used >= max_lines {
            return idx + 1;
        }
    }
    bytes.len()
}

/// Compacts a single `vt100` row into a trimmed, run-length-encoded `CompactLine`.
fn compact_screen_row(screen: &vt100::Screen, row: u16, cols: u16, line_id: u64) -> CompactLine {
    // Find last column that has visible content or a non-default background.
    let mut last_used_col: Option<u16> = None;
    for c in (0..cols).rev() {
        let Some(cell) = screen.cell(row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let bg = if cell.inverse() {
            vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
        } else {
            vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
        };
        let has_glyph = cell.has_contents() && cell.contents() != " ";
        if has_glyph || bg != TERM_BG || cell.underline() {
            let end_c = if cell.is_wide() {
                c.saturating_add(1)
            } else {
                c
            };
            last_used_col = Some(end_c);
            break;
        }
    }

    let Some(last_col) = last_used_col else {
        return CompactLine {
            id: line_id,
            text: Box::from(""),
            spans: Box::from([]),
        };
    };

    let mut text = String::with_capacity((last_col as usize + 1).min(256));
    let mut spans: Vec<StyledSpan> = Vec::with_capacity(4);

    let mut run_byte_start: u32 = 0;
    let mut run_col_start: u16 = 0;
    let mut run_col_len: u16 = 0;
    let mut run_fg = TERM_FG;
    let mut run_bg = TERM_BG;
    let mut run_underline = false;
    let mut in_run = false;

    let flush = |text: &String,
                 spans: &mut Vec<StyledSpan>,
                 in_run: &mut bool,
                 byte_start: u32,
                 col_start: u16,
                 col_len: u16,
                 fg: Color32,
                 bg: Color32,
                 underline: bool| {
        if *in_run && col_len > 0 {
            spans.push(StyledSpan {
                byte_start,
                byte_end: text.len() as u32,
                col_start,
                col_len,
                fg,
                bg,
                underline,
                is_wide: false,
            });
            *in_run = false;
        }
    };

    for c in 0..=last_col {
        let Some(cell) = screen.cell(row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }

        let fg = if cell.inverse() {
            vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
        } else {
            vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
        };
        let bg = if cell.inverse() {
            vt100_color_to_egui(cell.fgcolor(), TERM_FG, cell.bold())
        } else {
            vt100_color_to_egui(cell.bgcolor(), TERM_BG, false)
        };
        let underline = cell.underline();
        if !cell.has_contents() && bg == TERM_BG && !underline {
            // Fast path: empty default cell (zero heap allocation!)
            if !in_run {
                in_run = true;
                run_byte_start = text.len() as u32;
                run_col_start = c;
                run_col_len = 1;
                run_fg = fg;
                run_bg = bg;
                run_underline = false;
                text.push(' ');
            } else if fg == run_fg
                && bg == run_bg
                && !run_underline
                && run_col_start.saturating_add(run_col_len) == c
            {
                run_col_len = run_col_len.saturating_add(1);
                text.push(' ');
            } else {
                flush(
                    &text,
                    &mut spans,
                    &mut in_run,
                    run_byte_start,
                    run_col_start,
                    run_col_len,
                    run_fg,
                    run_bg,
                    run_underline,
                );
                in_run = true;
                run_byte_start = text.len() as u32;
                run_col_start = c;
                run_col_len = 1;
                run_fg = fg;
                run_bg = bg;
                run_underline = false;
                text.push(' ');
            }
            continue;
        }

        let contents = if cell.has_contents() {
            cell.contents()
        } else {
            String::new()
        };

        if cell.is_wide() || !contents.is_ascii() {
            flush(
                &text,
                &mut spans,
                &mut in_run,
                run_byte_start,
                run_col_start,
                run_col_len,
                run_fg,
                run_bg,
                run_underline,
            );
            let bs = text.len() as u32;
            if contents.is_empty() {
                text.push(' ');
            } else {
                text.push_str(&contents);
            }
            spans.push(StyledSpan {
                byte_start: bs,
                byte_end: text.len() as u32,
                col_start: c,
                col_len: if cell.is_wide() { 2 } else { 1 },
                fg,
                bg,
                underline,
                is_wide: cell.is_wide(),
            });
            continue;
        }

        let ch_str = if contents.is_empty() { " " } else { &contents };

        if !in_run {
            in_run = true;
            run_byte_start = text.len() as u32;
            run_col_start = c;
            run_col_len = 1;
            run_fg = fg;
            run_bg = bg;
            run_underline = underline;
            text.push_str(ch_str);
        } else if fg == run_fg
            && bg == run_bg
            && underline == run_underline
            && run_col_start.saturating_add(run_col_len) == c
        {
            run_col_len = run_col_len.saturating_add(1);
            text.push_str(ch_str);
        } else {
            flush(
                &text,
                &mut spans,
                &mut in_run,
                run_byte_start,
                run_col_start,
                run_col_len,
                run_fg,
                run_bg,
                run_underline,
            );
            in_run = true;
            run_byte_start = text.len() as u32;
            run_col_start = c;
            run_col_len = 1;
            run_fg = fg;
            run_bg = bg;
            run_underline = underline;
            text.push_str(ch_str);
        }
    }

    flush(
        &text,
        &mut spans,
        &mut in_run,
        run_byte_start,
        run_col_start,
        run_col_len,
        run_fg,
        run_bg,
        run_underline,
    );

    CompactLine {
        id: line_id,
        text: text.into_boxed_str(),
        spans: spans.into_boxed_slice(),
    }
}

/// Encodes a keyboard press into VT100/ANSI bytes for serial TX.
/// Returns `Some((tx_bytes, local_echo_bytes))`.
pub fn encode_key_press(
    key: Key,
    modifiers: Modifiers,
    application_cursor: bool,
    line_ending: LineEnding,
) -> Option<(Vec<u8>, Vec<u8>)> {
    if modifiers.ctrl && !modifiers.mac_cmd {
        if let Some(ctrl_byte) = ctrl_key_to_byte(key) {
            let bytes = vec![ctrl_byte];
            let echo = if ctrl_byte == 0x03 {
                b"^C".to_vec()
            } else if ctrl_byte == 0x04 {
                b"^D".to_vec()
            } else {
                Vec::new()
            };
            return Some((bytes, echo));
        }
    }

    if modifiers.mac_cmd {
        return None;
    }

    let csi_cursor = |letter: u8| -> Vec<u8> {
        if application_cursor && !modifiers.shift && !modifiers.alt && !modifiers.ctrl {
            vec![0x1b, b'O', letter]
        } else {
            let mod_code = xterm_modifier_code(modifiers);
            if mod_code == 1 {
                vec![0x1b, b'[', letter]
            } else {
                format!("\x1b[1;{mod_code}{}", letter as char).into_bytes()
            }
        }
    };

    match key {
        Key::Enter => {
            let tx = line_ending.bytes().to_vec();
            let echo = b"\r\n".to_vec();
            Some((tx, echo))
        }
        Key::Backspace => Some((vec![0x7f], b"\x08 \x08".to_vec())),
        Key::Tab => {
            if modifiers.shift {
                Some((b"\x1b[Z".to_vec(), Vec::new()))
            } else {
                Some((vec![b'\t'], vec![b'\t']))
            }
        }
        Key::Escape => Some((vec![0x1b], Vec::new())),
        Key::ArrowUp => Some((csi_cursor(b'A'), Vec::new())),
        Key::ArrowDown => Some((csi_cursor(b'B'), Vec::new())),
        Key::ArrowRight => Some((csi_cursor(b'C'), Vec::new())),
        Key::ArrowLeft => Some((csi_cursor(b'D'), Vec::new())),
        Key::Home => Some((csi_cursor(b'H'), Vec::new())),
        Key::End => Some((csi_cursor(b'F'), Vec::new())),
        Key::Insert => Some((b"\x1b[2~".to_vec(), Vec::new())),
        Key::Delete => Some((b"\x1b[3~".to_vec(), Vec::new())),
        Key::PageUp => Some((b"\x1b[5~".to_vec(), Vec::new())),
        Key::PageDown => Some((b"\x1b[6~".to_vec(), Vec::new())),
        Key::F1 => Some((b"\x1bOP".to_vec(), Vec::new())),
        Key::F2 => Some((b"\x1bOQ".to_vec(), Vec::new())),
        Key::F3 => Some((b"\x1bOR".to_vec(), Vec::new())),
        Key::F4 => Some((b"\x1bOS".to_vec(), Vec::new())),
        Key::F5 => Some((b"\x1b[15~".to_vec(), Vec::new())),
        Key::F6 => Some((b"\x1b[17~".to_vec(), Vec::new())),
        Key::F7 => Some((b"\x1b[18~".to_vec(), Vec::new())),
        Key::F8 => Some((b"\x1b[19~".to_vec(), Vec::new())),
        Key::F9 => Some((b"\x1b[20~".to_vec(), Vec::new())),
        Key::F10 => Some((b"\x1b[21~".to_vec(), Vec::new())),
        Key::F11 => Some((b"\x1b[23~".to_vec(), Vec::new())),
        Key::F12 => Some((b"\x1b[24~".to_vec(), Vec::new())),
        _ => None,
    }
}

pub fn encode_paste(text: &str, bracketed_paste: bool, line_ending: LineEnding) -> (Vec<u8>, Vec<u8>) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let tx_body = match line_ending {
        LineEnding::Cr => normalized.replace('\n', "\r"),
        LineEnding::Lf => normalized.clone(),
        LineEnding::CrLf => normalized.replace('\n', "\r\n"),
    };
    let echo = normalized.replace('\n', "\r\n").into_bytes();

    if bracketed_paste {
        let mut out = Vec::with_capacity(tx_body.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(tx_body.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        (out, echo)
    } else {
        (tx_body.into_bytes(), echo)
    }
}

fn xterm_modifier_code(m: Modifiers) -> u8 {
    let mut code = 1u8;
    if m.shift {
        code += 1;
    }
    if m.alt {
        code += 2;
    }
    if m.ctrl {
        code += 4;
    }
    code
}

fn ctrl_key_to_byte(key: Key) -> Option<u8> {
    let byte = match key {
        Key::Space => 0x00,
        Key::A => 0x01,
        Key::B => 0x02,
        Key::C => 0x03,
        Key::D => 0x04,
        Key::E => 0x05,
        Key::F => 0x06,
        Key::G => 0x07,
        Key::H => 0x08,
        Key::I => 0x09,
        Key::J => 0x0a,
        Key::K => 0x0b,
        Key::L => 0x0c,
        Key::M => 0x0d,
        Key::N => 0x0e,
        Key::O => 0x0f,
        Key::P => 0x10,
        Key::Q => 0x11,
        Key::R => 0x12,
        Key::S => 0x13,
        Key::T => 0x14,
        Key::U => 0x15,
        Key::V => 0x16,
        Key::W => 0x17,
        Key::X => 0x18,
        Key::Y => 0x19,
        Key::Z => 0x1a,
        Key::OpenBracket => 0x1b,
        Key::Backslash => 0x1c,
        Key::CloseBracket => 0x1d,
        _ => return None,
    };
    Some(byte)
}

pub fn vt100_color_to_egui(color: vt100::Color, default: Color32, bold_bright: bool) -> Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(idx) => {
            let idx = if bold_bright && idx < 8 { idx + 8 } else { idx };
            ansi_256_color_light(idx)
        }
    }
}

/// High-contrast ANSI 16/256 palette calibrated for bright light-mode terminal surfaces.
fn ansi_256_color_light(idx: u8) -> Color32 {
    const ANSI_16_LIGHT: [(u8, u8, u8); 16] = [
        (30, 41, 59),    // 0 Black (Slate 800)
        (205, 49, 49),   // 1 Red
        (21, 128, 61),   // 2 Green
        (161, 98, 7),    // 3 Yellow / Ochre
        (29, 78, 216),   // 4 Blue
        (147, 51, 234),  // 5 Magenta
        (14, 116, 144),  // 6 Cyan
        (100, 116, 139), // 7 White / Muted Slate
        (100, 116, 139), // 8 Bright Black
        (220, 38, 38),   // 9 Bright Red
        (22, 163, 74),   // 10 Bright Green
        (180, 83, 9),    // 11 Bright Yellow / Amber
        (37, 99, 235),   // 12 Bright Blue
        (168, 85, 247),  // 13 Bright Magenta
        (8, 145, 178),   // 14 Bright Cyan
        (15, 23, 42),    // 15 Bright White
    ];

    match idx {
        0..=15 => {
            let (r, g, b) = ANSI_16_LIGHT[idx as usize];
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let v = idx - 16;
            let r = v / 36;
            let g = (v % 36) / 6;
            let b = v % 6;
            let to_level = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
            Color32::from_rgb(to_level(r), to_level(g), to_level(b))
        }
        232..=255 => {
            let gray = 8 + (idx - 232) * 10;
            Color32::from_rgb(gray, gray, gray)
        }
    }
}

/// Checks if a modifier combination is a terminal copy shortcut.
pub fn is_copy_shortcut(modifiers: Modifiers, key: Key) -> bool {
    if key != Key::C {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        modifiers.mac_cmd && !modifiers.ctrl
    }
    #[cfg(not(target_os = "macos"))]
    {
        modifiers.ctrl && modifiers.shift
    }
}

/// Checks if a modifier combination is a terminal paste shortcut.
pub fn is_paste_shortcut(modifiers: Modifiers, key: Key) -> bool {
    if key != Key::V {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        modifiers.mac_cmd && !modifiers.ctrl
    }
    #[cfg(not(target_os = "macos"))]
    {
        modifiers.ctrl && modifiers.shift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt100_parses_ansi_and_selection() {
        let mut term = VtTerminal::new(10, 40);
        term.process_rx(b"\x1b[32mhello\x1b[0m world\r\nsecond line");
        term.selection = Some(TerminalSelection {
            anchor: CellPos { row: 0, col: 0 },
            head: CellPos { row: 1, col: 5 },
        });
        assert_eq!(term.selected_text().as_deref(), Some("hello world\nsecond"));
    }

    #[test]
    fn key_encoding_supports_ctrl_c_and_application_arrows() {
        let ctrl_c = encode_key_press(
            Key::C,
            Modifiers {
                ctrl: true,
                ..Default::default()
            },
            false,
            LineEnding::Cr,
        );
        assert_eq!(ctrl_c, Some((vec![0x03], b"^C".to_vec())));

        let app_up = encode_key_press(Key::ArrowUp, Modifiers::NONE, true, LineEnding::Cr);
        assert_eq!(app_up, Some((b"\x1bOA".to_vec(), Vec::new())));

        let norm_up = encode_key_press(Key::ArrowUp, Modifiers::NONE, false, LineEnding::Cr);
        assert_eq!(norm_up, Some((b"\x1b[A".to_vec(), Vec::new())));
    }

    #[test]
    fn deep_compact_scrollback_preserves_order_and_bounds() {
        let mut term = VtTerminal::with_scrollback_limit(5, 40, 2000);
        let mut payload = String::new();
        for i in 0..2500 {
            payload.push_str(&format!("log-line-{i:04}\r\n"));
        }
        term.process_rx(payload.as_bytes());

        // Should retain exactly 2000 archived lines in exact chronological order.
        assert_eq!(term.history_len(), 2000);
        assert_eq!(term.scrollback_offset(), 0);

        // Scroll all the way to the top and verify the oldest retained line.
        term.scroll_to_top();
        assert_eq!(term.scrollback_offset(), 2000);
        term.selection = Some(TerminalSelection {
            anchor: CellPos { row: 0, col: 0 },
            head: CellPos { row: 0, col: 39 },
        });
        // 2500 lines printed with trailing \r\n -> cursor sits on empty line 2500,
        // live viewport shows 4 lines (2496..=2499) + empty line, so 2496 lines scrolled off,
        // oldest retained among last 2000 is log-line-0496!
        assert_eq!(term.selected_text().as_deref(), Some("log-line-0496"));

        // Selecting across history + live boundary works cleanly.
        term.set_scrollback_offset(2);
        term.selection = Some(TerminalSelection {
            anchor: CellPos { row: 0, col: 0 },
            head: CellPos { row: 3, col: 39 },
        });
        assert_eq!(
            term.selected_text().as_deref(),
            Some("log-line-2494\nlog-line-2495\nlog-line-2496\nlog-line-2497")
        );

        // Dynamically lowering scrollback limit immediately frees old lines.
        term.set_scrollback_limit(500);
        assert_eq!(term.history_len(), 500);
        term.scroll_to_bottom();
        assert_eq!(term.scrollback_offset(), 0);
    }
}
