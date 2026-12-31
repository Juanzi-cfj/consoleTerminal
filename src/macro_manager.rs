use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Modifiers};
use serde::{Deserialize, Serialize};

use crate::split_tree::PaneId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroShortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub key: String,
}

impl MacroShortcut {
    pub fn from_egui(modifiers: Modifiers, key: Key) -> Option<Self> {
        let key_name = key_to_name(key)?.to_string();
        Some(Self {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            cmd: modifiers.mac_cmd,
            key: key_name,
        })
    }

    pub fn to_egui_key(&self) -> Option<Key> {
        name_to_key(&self.key)
    }

    pub fn is_function_key(&self) -> bool {
        matches!(
            self.to_egui_key(),
            Some(
                Key::F1
                    | Key::F2
                    | Key::F3
                    | Key::F4
                    | Key::F5
                    | Key::F6
                    | Key::F7
                    | Key::F8
                    | Key::F9
                    | Key::F10
                    | Key::F11
                    | Key::F12
            )
        )
    }

    pub fn display_label(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push(if cfg!(target_os = "macos") {
                "Opt"
            } else {
                "Alt"
            });
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.cmd {
            parts.push("Cmd");
        }
        parts.push(short_key_label(&self.key));
        parts.join("+")
    }

    /// Validates that a shortcut cannot hijack normal shell typing or built-in app shortcuts.
    pub fn validate(&self) -> Result<(), String> {
        let Some(key) = self.to_egui_key() else {
            return Err("Unsupported shortcut key".to_string());
        };

        let has_safe_modifier = self.alt || self.cmd || (self.ctrl && self.shift);
        if !self.is_function_key() && !has_safe_modifier {
            return Err(
                "Use F1-F12 or a modifier combo (Alt / Opt, Cmd, or Ctrl+Shift) so shell typing stays safe"
                    .to_string(),
            );
        }

        if is_builtin_shortcut(self, key) {
            return Err(format!(
                "{} is reserved by a built-in app shortcut",
                self.display_label()
            ));
        }

        Ok(())
    }

    pub fn matches_key_event(&self, modifiers: Modifiers, key: Key) -> bool {
        self.to_egui_key() == Some(key)
            && self.ctrl == modifiers.ctrl
            && self.alt == modifiers.alt
            && self.shift == modifiers.shift
            && self.cmd == modifiers.mac_cmd
    }

    /// Consumes a matching key press from `egui::InputState` (and suppresses macOS Option+key side-effect text).
    pub fn consume_from_input(&self, input: &mut egui::InputState) -> bool {
        let Some(target_key) = self.to_egui_key() else {
            return false;
        };
        let mut matched = false;
        input.events.retain(|ev| {
            if let Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = ev
            {
                if *key == target_key && self.matches_key_event(*modifiers, *key) {
                    matched = true;
                    return false;
                }
            }
            true
        });

        if matched {
            // Suppress any side-effect printable text generated in the same frame (e.g. macOS Option+1 -> '¡').
            input.events.retain(|ev| !matches!(ev, Event::Text(_)));
        }
        matched
    }
}

fn is_builtin_shortcut(sc: &MacroShortcut, key: Key) -> bool {
    #[cfg(target_os = "macos")]
    {
        if sc.cmd && !sc.ctrl && !sc.alt {
            if !sc.shift
                && matches!(
                    key,
                    Key::D
                        | Key::W
                        | Key::K
                        | Key::S
                        | Key::C
                        | Key::V
                        | Key::X
                        | Key::A
                        | Key::Q
                        | Key::Equals
                        | Key::Minus
                        | Key::Num0
                )
            {
                return true;
            }
            if sc.shift && matches!(key, Key::D) {
                return true;
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        if sc.ctrl && sc.shift && !sc.alt && !sc.cmd {
            if matches!(
                key,
                Key::D | Key::E | Key::W | Key::K | Key::S | Key::C | Key::V
            ) {
                return true;
            }
        }
    }

    false
}

pub fn key_to_name(key: Key) -> Option<&'static str> {
    let name = match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "Num0",
        Key::Num1 => "Num1",
        Key::Num2 => "Num2",
        Key::Num3 => "Num3",
        Key::Num4 => "Num4",
        Key::Num5 => "Num5",
        Key::Num6 => "Num6",
        Key::Num7 => "Num7",
        Key::Num8 => "Num8",
        Key::Num9 => "Num9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Minus => "Minus",
        Key::Equals => "Equals",
        Key::OpenBracket => "OpenBracket",
        Key::CloseBracket => "CloseBracket",
        _ => return None,
    };
    Some(name)
}

fn name_to_key(name: &str) -> Option<Key> {
    let key = match name {
        "A" => Key::A,
        "B" => Key::B,
        "C" => Key::C,
        "D" => Key::D,
        "E" => Key::E,
        "F" => Key::F,
        "G" => Key::G,
        "H" => Key::H,
        "I" => Key::I,
        "J" => Key::J,
        "K" => Key::K,
        "L" => Key::L,
        "M" => Key::M,
        "N" => Key::N,
        "O" => Key::O,
        "P" => Key::P,
        "Q" => Key::Q,
        "R" => Key::R,
        "S" => Key::S,
        "T" => Key::T,
        "U" => Key::U,
        "V" => Key::V,
        "W" => Key::W,
        "X" => Key::X,
        "Y" => Key::Y,
        "Z" => Key::Z,
        "Num0" => Key::Num0,
        "Num1" => Key::Num1,
        "Num2" => Key::Num2,
        "Num3" => Key::Num3,
        "Num4" => Key::Num4,
        "Num5" => Key::Num5,
        "Num6" => Key::Num6,
        "Num7" => Key::Num7,
        "Num8" => Key::Num8,
        "Num9" => Key::Num9,
        "F1" => Key::F1,
        "F2" => Key::F2,
        "F3" => Key::F3,
        "F4" => Key::F4,
        "F5" => Key::F5,
        "F6" => Key::F6,
        "F7" => Key::F7,
        "F8" => Key::F8,
        "F9" => Key::F9,
        "F10" => Key::F10,
        "F11" => Key::F11,
        "F12" => Key::F12,
        "Minus" => Key::Minus,
        "Equals" => Key::Equals,
        "OpenBracket" => Key::OpenBracket,
        "CloseBracket" => Key::CloseBracket,
        _ => return None,
    };
    Some(key)
}

fn short_key_label(name: &str) -> &str {
    match name {
        "Num0" => "0",
        "Num1" => "1",
        "Num2" => "2",
        "Num3" => "3",
        "Num4" => "4",
        "Num5" => "5",
        "Num6" => "6",
        "Num7" => "7",
        "Num8" => "8",
        "Num9" => "9",
        "Minus" => "-",
        "Equals" => "=",
        "OpenBracket" => "[",
        "CloseBracket" => "]",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroStep {
    /// Delay in milliseconds waited before transmitting this step (0 for the first step).
    pub delay_ms: u64,
    /// Raw bytes sent to the serial port.
    pub payload: Vec<u8>,
    /// Human-readable display label (e.g. "ls -la [Enter]", "^C", "Tab").
    pub display: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroDef {
    pub id: u64,
    pub name: String,
    pub shortcut: Option<MacroShortcut>,
    pub steps: Vec<MacroStep>,
}

impl MacroDef {
    pub fn total_delay_ms(&self) -> u64 {
        self.steps.iter().map(|s| s.delay_ms).sum()
    }
}

/// Records outgoing serial commands on a single pane, coalescing typed commands while capturing exact inter-command gaps.
pub struct MacroRecorder {
    target_pane: PaneId,
    started_at: Instant,
    last_step_at: Option<Instant>,
    pending_line: Vec<u8>,
    pending_started_at: Option<Instant>,
    steps: Vec<MacroStep>,
}

impl MacroRecorder {
    pub fn start(target_pane: PaneId) -> Self {
        let now = Instant::now();
        Self {
            target_pane,
            started_at: now,
            last_step_at: None,
            pending_line: Vec::new(),
            pending_started_at: None,
            steps: Vec::new(),
        }
    }

    pub fn target_pane(&self) -> PaneId {
        self.target_pane
    }

    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len() + usize::from(!self.pending_line.is_empty())
    }

    pub fn record_tx(&mut self, bytes: &[u8]) {
        self.record_tx_at(bytes, Instant::now());
    }

    pub fn record_tx_at(&mut self, bytes: &[u8], now: Instant) {
        if bytes.is_empty() {
            return;
        }

        // Escape sequence or single ESC (e.g. ArrowUp, F1, Esc, bracketed paste)
        if bytes[0] == 0x1b {
            self.flush_pending_as_step(now);
            let display = format_control_display(bytes);
            self.push_step(bytes.to_vec(), display, now);
            return;
        }

        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            match b {
                b'\r' => {
                    let mut ending = vec![b'\r'];
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                        ending.push(b'\n');
                        i += 1;
                    }
                    self.commit_pending_with_enter(&ending, now);
                }
                b'\n' => {
                    self.commit_pending_with_enter(b"\n", now);
                }
                0x7f | 0x08 => {
                    // Absorb backspace into pending command buffer if user is fixing a typo while typing.
                    if !self.pending_line.is_empty() {
                        pop_last_utf8_char(&mut self.pending_line);
                        if self.pending_line.is_empty() {
                            self.pending_started_at = None;
                        }
                    } else {
                        self.push_step(vec![b], "Backspace".to_string(), now);
                    }
                }
                0x00..=0x1f => {
                    // Control key (e.g., Ctrl+C, Ctrl+D, Tab)
                    self.flush_pending_as_step(now);
                    let display = format_control_display(&[b]);
                    self.push_step(vec![b], display, now);
                }
                _ => {
                    if self.pending_started_at.is_none() {
                        self.pending_started_at = Some(now);
                    }
                    self.pending_line.push(b);
                }
            }
            i += 1;
        }
    }

    pub fn finish(mut self) -> Vec<MacroStep> {
        self.flush_pending_as_step(Instant::now());
        self.steps
    }

    fn compute_delay_ms(&self, event_time: Instant) -> u64 {
        match self.last_step_at {
            None => 0,
            Some(prev) => event_time.saturating_duration_since(prev).as_millis() as u64,
        }
    }

    fn push_step(&mut self, payload: Vec<u8>, display: String, now: Instant) {
        let delay_ms = self.compute_delay_ms(now);
        self.steps.push(MacroStep {
            delay_ms,
            payload,
            display,
        });
        self.last_step_at = Some(now);
    }

    fn commit_pending_with_enter(&mut self, ending: &[u8], now: Instant) {
        let step_time = self.pending_started_at.take().unwrap_or(now);
        let delay_ms = self.compute_delay_ms(step_time);
        let mut payload = std::mem::take(&mut self.pending_line);
        let text_preview = String::from_utf8_lossy(&payload).to_string();
        payload.extend_from_slice(ending);

        let display = if text_preview.is_empty() {
            "[Enter]".to_string()
        } else {
            format!("{text_preview} [Enter]")
        };
        self.steps.push(MacroStep {
            delay_ms,
            payload,
            display,
        });
        self.last_step_at = Some(now);
    }

    fn flush_pending_as_step(&mut self, now: Instant) {
        if self.pending_line.is_empty() {
            return;
        }
        let step_time = self.pending_started_at.take().unwrap_or(now);
        let delay_ms = self.compute_delay_ms(step_time);
        let payload = std::mem::take(&mut self.pending_line);
        let display = String::from_utf8_lossy(&payload).to_string();
        self.steps.push(MacroStep {
            delay_ms,
            payload,
            display,
        });
        self.last_step_at = Some(now);
    }
}

fn pop_last_utf8_char(buf: &mut Vec<u8>) {
    // Walk back past UTF-8 continuation bytes (10xxxxxx) to remove one full codepoint.
    while let Some(b) = buf.pop() {
        if (b & 0b1100_0000) != 0b1000_0000 {
            break;
        }
    }
}

fn format_control_display(bytes: &[u8]) -> String {
    match bytes {
        [0x03] => "^C".to_string(),
        [0x04] => "^D".to_string(),
        [0x09] => "Tab".to_string(),
        [0x1a] => "^Z".to_string(),
        [0x1b] => "Esc".to_string(),
        b"\x1b[A" | b"\x1bOA" => "Up".to_string(),
        b"\x1b[B" | b"\x1bOB" => "Down".to_string(),
        b"\x1b[C" | b"\x1bOC" => "Right".to_string(),
        b"\x1b[D" | b"\x1bOD" => "Left".to_string(),
        [b] if *b >= 1 && *b <= 26 => format!("^{}", (b'A' + (*b - 1)) as char),
        other => {
            if let Ok(s) = std::str::from_utf8(other) {
                if s.chars().all(|c| !c.is_control()) {
                    return s.to_string();
                }
            }
            format!("0x{:02X} ({}B)", other[0], other.len())
        }
    }
}

pub enum PlaybackPoll {
    Fire {
        payload: Vec<u8>,
        finished: bool,
    },
    Waiting(Duration),
    Done,
}

/// Non-blocking timed playback scheduler for a single pane.
pub struct MacroPlayback {
    macro_id: u64,
    macro_name: String,
    steps: Vec<MacroStep>,
    next_idx: usize,
    next_fire_at: Instant,
}

impl MacroPlayback {
    pub fn start(def: &MacroDef) -> Option<Self> {
        Self::start_at(def, Instant::now())
    }

    pub fn start_at(def: &MacroDef, now: Instant) -> Option<Self> {
        let first = def.steps.first()?;
        Some(Self {
            macro_id: def.id,
            macro_name: def.name.clone(),
            steps: def.steps.clone(),
            next_idx: 0,
            next_fire_at: now + Duration::from_millis(first.delay_ms),
        })
    }

    pub fn macro_id(&self) -> u64 {
        self.macro_id
    }

    pub fn macro_name(&self) -> &str {
        &self.macro_name
    }

    pub fn progress(&self) -> (usize, usize) {
        (self.next_idx.min(self.steps.len()), self.steps.len())
    }

    pub fn poll_due(&mut self, now: Instant) -> PlaybackPoll {
        if self.next_idx >= self.steps.len() {
            return PlaybackPoll::Done;
        }
        if now < self.next_fire_at {
            return PlaybackPoll::Waiting(self.next_fire_at.saturating_duration_since(now));
        }

        let idx = self.next_idx;
        let payload = self.steps[idx].payload.clone();
        self.next_idx += 1;

        let finished = self.next_idx >= self.steps.len();
        if !finished {
            let next_delay = self.steps[self.next_idx].delay_ms;
            self.next_fire_at = now + Duration::from_millis(next_delay);
        }

        PlaybackPoll::Fire { payload, finished }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedMacros {
    version: u32,
    next_id: u64,
    macros: Vec<MacroDef>,
}

/// Manages the collection of named macros and cross-platform JSON persistence (`macros.json`).
pub struct MacroStore {
    pub macros: Vec<MacroDef>,
    next_id: u64,
    storage_path: Option<PathBuf>,
}

impl MacroStore {
    pub fn load_default() -> Self {
        match default_macros_path() {
            Some(path) => Self::load_from(path),
            None => Self {
                macros: Vec::new(),
                next_id: 1,
                storage_path: None,
            },
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<PersistedMacros>(&raw) {
                let max_id = parsed.macros.iter().map(|m| m.id).max().unwrap_or(0);
                let next_id = parsed.next_id.max(max_id + 1).max(1);
                return Self {
                    macros: parsed.macros,
                    next_id,
                    storage_path: Some(path),
                };
            }
        }
        Self {
            macros: Vec::new(),
            next_id: 1,
            storage_path: Some(path),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = PersistedMacros {
            version: 1,
            next_id: self.next_id,
            macros: self.macros.clone(),
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        fs::write(path, json)
    }

    pub fn next_default_name(&self) -> String {
        let mut idx = self.macros.len() + 1;
        loop {
            let candidate = format!("Macro {idx}");
            if !self.macros.iter().any(|m| m.name == candidate) {
                return candidate;
            }
            idx += 1;
        }
    }

    pub fn add_macro(
        &mut self,
        name: String,
        shortcut: Option<MacroShortcut>,
        steps: Vec<MacroStep>,
    ) -> Result<u64, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Macro name cannot be empty".to_string());
        }
        if steps.is_empty() {
            return Err("Recorded macro has no commands".to_string());
        }
        if let Some(sc) = &shortcut {
            self.check_shortcut_available(sc, None)?;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.macros.push(MacroDef {
            id,
            name: trimmed.to_string(),
            shortcut,
            steps,
        });
        let _ = self.save();
        Ok(id)
    }

    pub fn rename_macro(&mut self, id: u64, new_name: &str) -> Result<(), String> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err("Macro name cannot be empty".to_string());
        }
        if let Some(m) = self.macros.iter_mut().find(|m| m.id == id) {
            m.name = trimmed.to_string();
            let _ = self.save();
        }
        Ok(())
    }

    pub fn delete_macro(&mut self, id: u64) {
        self.macros.retain(|m| m.id != id);
        let _ = self.save();
    }

    pub fn check_shortcut_available(
        &self,
        shortcut: &MacroShortcut,
        ignore_macro_id: Option<u64>,
    ) -> Result<(), String> {
        shortcut.validate()?;
        if let Some(conflict) = self.macros.iter().find(|m| {
            Some(m.id) != ignore_macro_id && m.shortcut.as_ref() == Some(shortcut)
        }) {
            return Err(format!(
                "{} is already bound to \"{}\"",
                shortcut.display_label(),
                conflict.name
            ));
        }
        Ok(())
    }

    pub fn set_shortcut(&mut self, id: u64, shortcut: Option<MacroShortcut>) -> Result<(), String> {
        if let Some(sc) = &shortcut {
            self.check_shortcut_available(sc, Some(id))?;
        }
        if let Some(m) = self.macros.iter_mut().find(|m| m.id == id) {
            m.shortcut = shortcut;
            let _ = self.save();
        }
        Ok(())
    }

    pub fn update_step_delay(&mut self, macro_id: u64, step_idx: usize, delay_ms: u64) {
        if let Some(m) = self.macros.iter_mut().find(|m| m.id == macro_id) {
            if let Some(step) = m.steps.get_mut(step_idx) {
                if step.delay_ms != delay_ms {
                    step.delay_ms = delay_ms;
                    let _ = self.save();
                }
            }
        }
    }

    pub fn find(&self, id: u64) -> Option<&MacroDef> {
        self.macros.iter().find(|m| m.id == id)
    }
}

fn default_macros_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("serial-console")
                .join("macros.json"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("serial-console")
                .join("macros.json"),
        )
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(xdg).join("serial-console").join("macros.json"));
        }
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("serial-console")
                .join("macros.json"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_captures_command_order_backspace_and_delays() {
        let mut rec = MacroRecorder::start(1);
        let t0 = Instant::now();

        rec.record_tx_at(b"echp", t0);
        rec.record_tx_at(&[0x7f], t0 + Duration::from_millis(20));
        rec.record_tx_at(b"o hi", t0 + Duration::from_millis(40));
        rec.record_tx_at(b"\r", t0 + Duration::from_millis(80));

        // 1200ms gap before next command
        rec.record_tx_at(b"ls -la", t0 + Duration::from_millis(1280));
        rec.record_tx_at(b"\r", t0 + Duration::from_millis(1340));

        // 500ms gap before Ctrl+C
        rec.record_tx_at(&[0x03], t0 + Duration::from_millis(1840));

        let steps = rec.finish();
        assert_eq!(steps.len(), 3);

        assert_eq!(steps[0].payload, b"echo hi\r");
        assert_eq!(steps[0].delay_ms, 0);
        assert_eq!(steps[0].display, "echo hi [Enter]");

        assert_eq!(steps[1].payload, b"ls -la\r");
        assert_eq!(steps[1].delay_ms, 1200);
        assert_eq!(steps[1].display, "ls -la [Enter]");

        assert_eq!(steps[2].payload, vec![0x03]);
        assert_eq!(steps[2].delay_ms, 500);
        assert_eq!(steps[2].display, "^C");
    }

    #[test]
    fn playback_scheduler_fires_steps_in_order_after_delays() {
        let def = MacroDef {
            id: 1,
            name: "Boot Check".to_string(),
            shortcut: None,
            steps: vec![
                MacroStep {
                    delay_ms: 0,
                    payload: b"uname -a\r".to_vec(),
                    display: "uname -a [Enter]".to_string(),
                },
                MacroStep {
                    delay_ms: 300,
                    payload: b"uptime\r".to_vec(),
                    display: "uptime [Enter]".to_string(),
                },
            ],
        };

        let t0 = Instant::now();
        let mut pb = MacroPlayback::start_at(&def, t0).unwrap();

        match pb.poll_due(t0) {
            PlaybackPoll::Fire { payload, finished } => {
                assert_eq!(payload, b"uname -a\r");
                assert_eq!(pb.progress(), (1, 2));
                assert!(!finished);
            }
            _ => panic!("expected first step to fire immediately"),
        }

        // Still waiting before 300ms elapses
        assert!(matches!(
            pb.poll_due(t0 + Duration::from_millis(150)),
            PlaybackPoll::Waiting(_)
        ));

        // Fires at 300ms
        match pb.poll_due(t0 + Duration::from_millis(300)) {
            PlaybackPoll::Fire { payload, finished } => {
                assert_eq!(payload, b"uptime\r");
                assert_eq!(pb.progress(), (2, 2));
                assert!(finished);
            }
            _ => panic!("expected second step to fire at 300ms"),
        }
        assert!(matches!(
            pb.poll_due(t0 + Duration::from_millis(400)),
            PlaybackPoll::Done
        ));
    }

    #[test]
    fn shortcut_validation_rejects_unsafe_and_duplicate_bindings() {
        // Bare letter rejected
        let bare = MacroShortcut::from_egui(Modifiers::NONE, Key::A).unwrap();
        assert!(bare.validate().is_err());

        // Function key allowed
        let f6 = MacroShortcut::from_egui(Modifiers::NONE, Key::F6).unwrap();
        assert!(f6.validate().is_ok());

        // Alt+1 allowed
        let alt1 = MacroShortcut::from_egui(Modifiers::ALT, Key::Num1).unwrap();
        assert!(alt1.validate().is_ok());

        // Duplicate binding rejected across two macros
        let dir = std::env::temp_dir();
        let path = dir.join("serial_console_macro_dup_test.json");
        let _ = fs::remove_file(&path);
        let mut store = MacroStore::load_from(path.clone());
        let step = vec![MacroStep {
            delay_ms: 0,
            payload: b"ls\r".to_vec(),
            display: "ls [Enter]".to_string(),
        }];
        let id1 = store
            .add_macro("First".to_string(), Some(alt1.clone()), step.clone())
            .unwrap();
        let id2 = store
            .add_macro("Second".to_string(), None, step)
            .unwrap();
        assert!(store.set_shortcut(id2, Some(alt1.clone())).is_err());
        assert!(store.set_shortcut(id1, Some(alt1)).is_ok());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn macro_store_roundtrip_json_persistence() {
        let dir = std::env::temp_dir();
        let path = dir.join("serial_console_macro_roundtrip_test.json");
        let _ = fs::remove_file(&path);

        let sc = MacroShortcut::from_egui(Modifiers::ALT, Key::Num2).unwrap();
        {
            let mut store = MacroStore::load_from(path.clone());
            store
                .add_macro(
                    "Init Board".to_string(),
                    Some(sc.clone()),
                    vec![
                        MacroStep {
                            delay_ms: 0,
                            payload: b"root\r".to_vec(),
                            display: "root [Enter]".to_string(),
                        },
                        MacroStep {
                            delay_ms: 750,
                            payload: b"dmesg | tail\r".to_vec(),
                            display: "dmesg | tail [Enter]".to_string(),
                        },
                    ],
                )
                .unwrap();
        }

        let reloaded = MacroStore::load_from(path.clone());
        assert_eq!(reloaded.macros.len(), 1);
        assert_eq!(reloaded.macros[0].name, "Init Board");
        assert_eq!(reloaded.macros[0].shortcut, Some(sc));
        assert_eq!(reloaded.macros[0].steps.len(), 2);
        assert_eq!(reloaded.macros[0].steps[1].delay_ms, 750);

        let _ = fs::remove_file(path);
    }
}
