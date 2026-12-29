use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::terminal::VtTerminal;

const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StripState {
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

/// Zero-bloat stateful VT100/ANSI escape sequence stripper for clean plain-text `.log` recording.
pub struct AnsiStripper {
    state: StripState,
}

impl AnsiStripper {
    pub fn new() -> Self {
        Self {
            state: StripState::Normal,
        }
    }

    pub fn strip_into(&mut self, input: &[u8], out: &mut Vec<u8>) {
        out.reserve(input.len());
        for &b in input {
            match self.state {
                StripState::Normal => match b {
                    0x1b => self.state = StripState::Esc,
                    b'\r' => {
                        // Drop CR so CRLF becomes clean LF in log files.
                    }
                    0x00 | 0x07 | 0x08 | 0x7f => {
                        // Drop NUL, BEL, BS, DEL control bytes.
                    }
                    _ => out.push(b),
                },
                StripState::Esc => match b {
                    b'[' => self.state = StripState::Csi,
                    b']' => self.state = StripState::Osc,
                    b'(' | b')' | b'*' | b'+' => {
                        // Charset designation has 1 more byte; consume via Csi-like single terminator wait.
                        self.state = StripState::Csi;
                    }
                    _ => self.state = StripState::Normal,
                },
                StripState::Csi => {
                    // CSI final byte is in 0x40..=0x7E.
                    if (0x40..=0x7e).contains(&b) {
                        self.state = StripState::Normal;
                    }
                }
                StripState::Osc => match b {
                    0x07 => self.state = StripState::Normal,
                    0x1b => self.state = StripState::OscEsc,
                    _ => {}
                },
                StripState::OscEsc => {
                    if b == b'\\' {
                        self.state = StripState::Normal;
                    } else if b != 0x1b {
                        self.state = StripState::Osc;
                    }
                }
            }
        }
    }
}

/// Streams incoming serial data directly to a `.log` file with buffered I/O and periodic flushes.
pub struct LogRecorder {
    path: PathBuf,
    writer: BufWriter<File>,
    stripper: AnsiStripper,
    scratch: Vec<u8>,
    bytes_written: u64,
    last_flush: Instant,
}

impl LogRecorder {
    pub fn start(path: PathBuf) -> io::Result<Self> {
        let file = File::create(&path)?;
        Ok(Self {
            path,
            writer: BufWriter::with_capacity(16 * 1024, file),
            stripper: AnsiStripper::new(),
            scratch: Vec::with_capacity(4096),
            bytes_written: 0,
            last_flush: Instant::now(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    pub fn write_raw(&mut self, raw: &[u8]) -> io::Result<()> {
        if raw.is_empty() {
            return Ok(());
        }
        self.scratch.clear();
        self.stripper.strip_into(raw, &mut self.scratch);
        if !self.scratch.is_empty() {
            self.writer.write_all(&self.scratch)?;
            self.bytes_written = self.bytes_written.saturating_add(self.scratch.len() as u64);
        }
        if self.last_flush.elapsed() >= FLUSH_INTERVAL {
            self.writer.flush()?;
            self.last_flush = Instant::now();
        }
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.last_flush = Instant::now();
        self.writer.flush()
    }
}

impl Drop for LogRecorder {
    fn drop(&mut self) {
        let _ = self.writer.flush();
    }
}

/// Exports all currently buffered lines (archived scrollback + live screen) to a plain-text `.log` file.
pub fn export_terminal_log(terminal: &VtTerminal, path: &Path) -> io::Result<usize> {
    let file = File::create(path)?;
    let mut writer = BufWriter::with_capacity(32 * 1024, file);
    let mut line_count = 0usize;

    for line_str in terminal.iter_history_text() {
        writer.write_all(line_str.as_bytes())?;
        writer.write_all(b"\n")?;
        line_count += 1;
    }

    let live_lines = terminal.collect_live_text_lines();
    for line_str in live_lines {
        writer.write_all(line_str.as_bytes())?;
        writer.write_all(b"\n")?;
        line_count += 1;
    }

    writer.flush()?;
    Ok(line_count)
}

/// Opens a native OS save-file dialog pre-filled with a timestamped `.log` filename.
pub fn pick_save_log_path(port_name: &str, prefix: &str) -> Option<PathBuf> {
    let default_name = default_log_filename(port_name, prefix);
    rfd::FileDialog::new()
        .set_title("Save Serial Log")
        .set_file_name(&default_name)
        .add_filter("Log files", &["log", "txt"])
        .save_file()
}

pub fn default_log_filename(port_name: &str, prefix: &str) -> String {
    let clean_port: String = port_name
        .strip_prefix("/dev/cu.")
        .or_else(|| port_name.strip_prefix("/dev/tty."))
        .or_else(|| port_name.strip_prefix("/dev/"))
        .unwrap_or(port_name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let port_part = if clean_port.is_empty() {
        "session".to_string()
    } else {
        clean_port
    };
    let ts = format_utc_timestamp(SystemTime::now());
    format!("{prefix}_{port_part}_{ts}.log")
}

/// Formats a `SystemTime` as `YYYYMMDD_HHMMSS` (UTC) without external calendar crates.
fn format_utc_timestamp(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hour = sod / 3600;
    let minute = (sod % 3600) / 60;
    let second = sod % 60;

    // Howard Hinnant's civil_from_days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_stripper_handles_split_escape_sequences() {
        let mut stripper = AnsiStripper::new();
        let mut out = Vec::new();
        stripper.strip_into(b"\x1b[32mBoot ", &mut out);
        stripper.strip_into(b"OK\x1b[", &mut out);
        stripper.strip_into(b"0m\r\n\x1b]0;title\x07Ready\r\n", &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "Boot OK\nReady\n");
    }

    #[test]
    fn export_and_live_recorder_write_clean_logs() {
        let dir = std::env::temp_dir();
        let export_path = dir.join("serial_console_test_export.log");
        let rec_path = dir.join("serial_console_test_live.log");

        let mut term = VtTerminal::with_scrollback_limit(4, 40, 100);
        term.process_rx(b"line-1\r\nline-2\r\n\x1b[31mline-3\x1b[0m\r\nline-4\r\nline-5");
        let count = export_terminal_log(&term, &export_path).unwrap();
        assert_eq!(count, 5);
        let exported = std::fs::read_to_string(&export_path).unwrap();
        assert_eq!(exported, "line-1\nline-2\nline-3\nline-4\nline-5\n");

        {
            let mut rec = LogRecorder::start(rec_path.clone()).unwrap();
            rec.write_raw(b"\x1b[32mhello\x1b[0m\r\nworld\r\n").unwrap();
            rec.flush().unwrap();
            assert_eq!(rec.bytes_written(), 12);
        }
        let recorded = std::fs::read_to_string(&rec_path).unwrap();
        assert_eq!(recorded, "hello\nworld\n");

        let _ = std::fs::remove_file(export_path);
        let _ = std::fs::remove_file(rec_path);
    }
}
