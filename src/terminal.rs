use eframe::egui::{Color32, Key, Modifiers};

use crate::serial_session::LineEnding;
pub use crate::ui_theme::{
    TERM_BG, TERM_CURSOR_BG, TERM_CURSOR_FG, TERM_FG, TERM_SELECTION_BG, TERM_SELECTION_FG,
};

pub const DEFAULT_SCROLLBACK_LINES: usize = 5000;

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

pub struct VtTerminal {
    parser: vt100::Parser,
    rows: u16,
    cols: u16,
    scrollback_offset: usize,
    scrollback_limit: usize,
    pub selection: Option<TerminalSelection>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub has_content: bool,
}

impl VtTerminal {
    pub fn new(rows: u16, cols: u16) -> Self {
        let rows = rows.max(2);
        let cols = cols.max(10);
        Self {
            parser: vt100::Parser::new(rows, cols, DEFAULT_SCROLLBACK_LINES),
            rows,
            cols,
            scrollback_offset: 0,
            scrollback_limit: DEFAULT_SCROLLBACK_LINES,
            selection: None,
            rx_bytes: 0,
            tx_bytes: 0,
            has_content: false,
        }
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

    pub fn process_rx(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.has_content = true;
        self.rx_bytes = self.rx_bytes.saturating_add(bytes.len() as u64);
        self.parser.process(bytes);
        if self.scrollback_offset == 0 {
            self.parser.set_scrollback(0);
        } else {
            self.parser.set_scrollback(self.scrollback_offset);
            self.scrollback_offset = self.parser.screen().scrollback();
        }
    }

    /// Feeds local echo bytes directly into the local VT100 state without inflating rx_bytes.
    pub fn process_local_echo(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.has_content = true;
        self.parser.process(bytes);
        self.scroll_to_bottom();
    }

    /// Writes a subtle system status line into the terminal (e.g. connect/disconnect markers).
    pub fn push_system_notice(&mut self, msg: &str) {
        self.has_content = true;
        let formatted = format!("\r\n\x1b[90m• {msg}\x1b[0m\r\n");
        self.parser.process(formatted.as_bytes());
        if self.scrollback_offset == 0 {
            self.parser.set_scrollback(0);
        }
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(10);
        if rows != self.rows || cols != self.cols {
            self.rows = rows;
            self.cols = cols;
            self.parser.set_size(rows, cols);
            self.parser.set_scrollback(self.scrollback_offset);
            self.scrollback_offset = self.parser.screen().scrollback();
            self.selection = None;
        }
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        if self.parser.screen().alternate_screen() {
            return;
        }
        let next = if delta_lines >= 0 {
            self.scrollback_offset
                .saturating_add(delta_lines as usize)
                .min(self.scrollback_limit)
        } else {
            self.scrollback_offset
                .saturating_sub(delta_lines.unsigned_abs())
        };
        self.parser.set_scrollback(next);
        self.scrollback_offset = self.parser.screen().scrollback();
        self.selection = None;
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.scrollback_offset != 0 {
            self.scrollback_offset = 0;
            self.parser.set_scrollback(0);
        }
    }

    pub fn clear(&mut self) {
        self.parser = vt100::Parser::new(self.rows, self.cols, self.scrollback_limit);
        self.scrollback_offset = 0;
        self.selection = None;
        self.has_content = false;
    }

    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let (start, end) = sel.normalized();
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        if rows == 0 || cols == 0 {
            return None;
        }

        let start_row = start.row.min(rows - 1);
        let end_row = end.row.min(rows - 1);
        let mut lines = Vec::with_capacity((end_row - start_row + 1) as usize);

        for r in start_row..=end_row {
            let c_start = if r == start_row {
                start.col.min(cols - 1)
            } else {
                0
            };
            let c_end = if r == end_row {
                end.col.min(cols - 1)
            } else {
                cols - 1
            };

            let mut line = String::new();
            for c in c_start..=c_end {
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
            lines.push(line.trim_end_matches(' ').to_string());
        }

        let joined = lines.join("\n");
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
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
        (161, 98, 7),    // 3 Yellow / Ochre (readable on white)
        (29, 78, 216),   // 4 Blue
        (147, 51, 234),  // 5 Magenta
        (14, 116, 144),  // 6 Cyan
        (100, 116, 139), // 7 White / Muted Slate
        (100, 116, 139), // 8 Bright Black (Dim Gray)
        (220, 38, 38),   // 9 Bright Red
        (22, 163, 74),   // 10 Bright Green
        (180, 83, 9),    // 11 Bright Yellow / Amber
        (37, 99, 235),   // 12 Bright Blue
        (168, 85, 247),  // 13 Bright Magenta
        (8, 145, 178),   // 14 Bright Cyan
        (15, 23, 42),    // 15 Bright White (Deep Ink on light bg)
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
        assert_eq!(
            term.selected_text().as_deref(),
            Some("hello world\nsecond")
        );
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
    fn scrollback_is_bounded_and_scrollable() {
        let mut term = VtTerminal::new(5, 20);
        for i in 0..30 {
            term.process_rx(format!("line-{i}\r\n").as_bytes());
        }
        assert_eq!(term.scrollback_offset(), 0);
        term.scroll_by(10);
        assert_eq!(term.scrollback_offset(), 10);
        term.scroll_to_bottom();
        assert_eq!(term.scrollback_offset(), 0);
    }
}
