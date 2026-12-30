use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};

pub const STANDARD_BAUD_RATES: &[u32] = &[
    9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1_000_000, 1_500_000, 2_000_000,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataBitsChoice {
    Five,
    Six,
    Seven,
    Eight,
}

impl DataBitsChoice {
    pub const ALL: &'static [Self] = &[Self::Five, Self::Six, Self::Seven, Self::Eight];

    pub fn label(self) -> &'static str {
        match self {
            Self::Five => "5",
            Self::Six => "6",
            Self::Seven => "7",
            Self::Eight => "8",
        }
    }

    pub fn to_serialport(self) -> DataBits {
        match self {
            Self::Five => DataBits::Five,
            Self::Six => DataBits::Six,
            Self::Seven => DataBits::Seven,
            Self::Eight => DataBits::Eight,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParityChoice {
    None,
    Odd,
    Even,
}

impl ParityChoice {
    pub const ALL: &'static [Self] = &[Self::None, Self::Odd, Self::Even];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Odd => "Odd",
            Self::Even => "Even",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::None => "N",
            Self::Odd => "O",
            Self::Even => "E",
        }
    }

    pub fn to_serialport(self) -> Parity {
        match self {
            Self::None => Parity::None,
            Self::Odd => Parity::Odd,
            Self::Even => Parity::Even,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopBitsChoice {
    One,
    Two,
}

impl StopBitsChoice {
    pub const ALL: &'static [Self] = &[Self::One, Self::Two];

    pub fn label(self) -> &'static str {
        match self {
            Self::One => "1",
            Self::Two => "2",
        }
    }

    pub fn to_serialport(self) -> StopBits {
        match self {
            Self::One => StopBits::One,
            Self::Two => StopBits::Two,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowControlChoice {
    None,
    Software,
    Hardware,
}

impl FlowControlChoice {
    pub const ALL: &'static [Self] = &[Self::None, Self::Software, Self::Hardware];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Software => "Software (XON/XOFF)",
            Self::Hardware => "Hardware (RTS/CTS)",
        }
    }

    pub fn to_serialport(self) -> FlowControl {
        match self {
            Self::None => FlowControl::None,
            Self::Software => FlowControl::Software,
            Self::Hardware => FlowControl::Hardware,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Cr,
    Lf,
    CrLf,
}

impl LineEnding {
    pub const ALL: &'static [Self] = &[Self::Cr, Self::Lf, Self::CrLf];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cr => "CR (\\r)",
            Self::Lf => "LF (\\n)",
            Self::CrLf => "CRLF (\\r\\n)",
        }
    }

    pub fn bytes(self) -> &'static [u8] {
        match self {
            Self::Cr => b"\r",
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialConfig {
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: DataBitsChoice,
    pub parity: ParityChoice,
    pub stop_bits: StopBitsChoice,
    pub flow_control: FlowControlChoice,
    pub auto_reconnect: bool,
    pub local_echo: bool,
    pub line_ending: LineEnding,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            port_name: String::new(),
            baud_rate: 115200,
            data_bits: DataBitsChoice::Eight,
            parity: ParityChoice::None,
            stop_bits: StopBitsChoice::One,
            flow_control: FlowControlChoice::None,
            auto_reconnect: true,
            local_echo: false,
            line_ending: LineEnding::Cr,
        }
    }
}

impl SerialConfig {
    pub fn framing_summary(&self) -> String {
        format!(
            "{}{}{}",
            self.data_bits.label(),
            self.parity.short_label(),
            self.stop_bits.label()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailablePort {
    pub name: String,
    pub detail: String,
    pub is_usb: bool,
}

impl AvailablePort {
    pub fn display_label(&self) -> String {
        if self.detail.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.detail)
        }
    }
}

/// Enumerates system serial ports, sorting USB adapters first and avoiding macOS `/dev/tty.*` duplicates.
pub fn list_serial_ports() -> Vec<AvailablePort> {
    let raw_ports = match serialport::available_ports() {
        Ok(ports) => ports,
        Err(_) => return Vec::new(),
    };

    #[cfg(target_os = "macos")]
    let cu_suffixes: std::collections::HashSet<String> = raw_ports
        .iter()
        .filter_map(|p| p.port_name.strip_prefix("/dev/cu.").map(str::to_string))
        .collect();

    let mut result = Vec::with_capacity(raw_ports.len());
    for port in raw_ports {
        // On macOS, `/dev/tty.*` blocks on carrier detect (DCD); hide duplicates when `/dev/cu.*` exists.
        #[cfg(target_os = "macos")]
        if let Some(suffix) = port.port_name.strip_prefix("/dev/tty.") {
            if cu_suffixes.contains(suffix) {
                continue;
            }
        }

        let (detail, is_usb) = match port.port_type {
            SerialPortType::UsbPort(info) => {
                let mut parts = Vec::new();
                if let Some(product) = info.product.filter(|s| !s.trim().is_empty()) {
                    parts.push(product);
                } else if let Some(mfg) = info.manufacturer.filter(|s| !s.trim().is_empty()) {
                    parts.push(mfg);
                }
                if parts.is_empty() {
                    parts.push(format!("USB {:04x}:{:04x}", info.vid, info.pid));
                }
                (parts.join(" "), true)
            }
            SerialPortType::BluetoothPort => ("Bluetooth".to_string(), false),
            SerialPortType::PciPort => ("PCI".to_string(), false),
            SerialPortType::Unknown => (String::new(), false),
        };

        result.push(AvailablePort {
            name: port.port_name,
            detail,
            is_usb,
        });
    }

    result.sort_by(|a, b| b.is_usb.cmp(&a.is_usb).then_with(|| a.name.cmp(&b.name)));
    result
}

/// Background serial port hot-plug scanner so OS device enumeration never blocks the UI thread.
pub struct PortScanner {
    ports_rx: mpsc::Receiver<Vec<AvailablePort>>,
    trigger_tx: mpsc::Sender<()>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PortScanner {
    pub fn start(repaint_ctx: egui::Context, initial_ports: Vec<AvailablePort>) -> Self {
        let (ports_tx, ports_rx) = mpsc::channel();
        let (trigger_tx, trigger_rx) = mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);

        let worker = thread::Builder::new()
            .name("serial-port-scanner".to_string())
            .spawn(move || {
                let mut last_ports = initial_ports;
                while !stop_worker.load(Ordering::Relaxed) {
                    let forced = match trigger_rx.recv_timeout(Duration::from_millis(2500)) {
                        Ok(()) => true,
                        Err(mpsc::RecvTimeoutError::Timeout) => false,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    if stop_worker.load(Ordering::Relaxed) {
                        break;
                    }
                    // Drain coalesced manual refresh triggers.
                    while trigger_rx.try_recv().is_ok() {}

                    let ports = list_serial_ports();
                    if forced || ports != last_ports {
                        last_ports = ports.clone();
                        if ports_tx.send(ports).is_err() {
                            break;
                        }
                        repaint_ctx.request_repaint();
                    }
                }
            })
            .ok();

        Self {
            ports_rx,
            trigger_tx,
            stop_flag,
            worker,
        }
    }

    pub fn request_refresh(&self) {
        let _ = self.trigger_tx.send(());
    }

    pub fn poll_latest(&self) -> Option<Vec<AvailablePort>> {
        let mut latest = None;
        while let Ok(ports) = self.ports_rx.try_recv() {
            latest = Some(ports);
        }
        latest
    }
}

impl Drop for PortScanner {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.trigger_tx.send(());
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connected,
    Reconnecting { reason: String, attempts: u32 },
    Error(String),
}

impl ConnectionState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Connected | Self::Reconnecting { .. })
    }
}

pub enum SerialEvent {
    Data(Vec<u8>),
    StateChanged(ConnectionState),
}

enum SerialCommand {
    Write(Vec<u8>),
    Disconnect,
}

pub struct SerialHandle {
    port_name: String,
    cmd_tx: mpsc::Sender<SerialCommand>,
    event_rx: mpsc::Receiver<SerialEvent>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SerialHandle {
    pub fn connect(config: SerialConfig, repaint_ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_flag_worker = Arc::clone(&stop_flag);
        let port_name = config.port_name.clone();

        let worker = thread::Builder::new()
            .name(format!("serial-{}", config.port_name))
            .spawn(move || {
                run_serial_worker(config, cmd_rx, event_tx, stop_flag_worker, repaint_ctx);
            })
            .ok();

        Self {
            port_name,
            cmd_tx,
            event_rx,
            stop_flag,
            worker,
        }
    }

    pub fn port_name(&self) -> &str {
        &self.port_name
    }

    pub fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.cmd_tx.send(SerialCommand::Write(bytes));
        }
    }

    pub fn drain_events(&self) -> Vec<SerialEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }

    pub fn disconnect(mut self) {
        self.stop_internal();
    }

    fn stop_internal(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(SerialCommand::Disconnect);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for SerialHandle {
    fn drop(&mut self) {
        self.stop_internal();
    }
}

fn open_serial_port(config: &SerialConfig, timeout: Duration) -> Result<Box<dyn SerialPort>, String> {
    if config.port_name.trim().is_empty() {
        return Err("Please select a serial port".to_string());
    }
    if config.baud_rate == 0 {
        return Err("Baud rate must be greater than 0".to_string());
    }

    let port = serialport::new(&config.port_name, config.baud_rate)
        .data_bits(config.data_bits.to_serialport())
        .parity(config.parity.to_serialport())
        .stop_bits(config.stop_bits.to_serialport())
        .flow_control(config.flow_control.to_serialport())
        .timeout(timeout)
        .open()
        .map_err(|e| format!("Failed to open port: {e}"))?;

    // Clear stale driver RX/TX buffers on fresh open.
    let _ = port.clear(serialport::ClearBuffer::All);
    Ok(port)
}

fn notify_state(
    event_tx: &mpsc::Sender<SerialEvent>,
    repaint_ctx: &egui::Context,
    state: ConnectionState,
) {
    let _ = event_tx.send(SerialEvent::StateChanged(state));
    repaint_ctx.request_repaint();
}

fn run_serial_worker(
    config: SerialConfig,
    cmd_rx: mpsc::Receiver<SerialCommand>,
    event_tx: mpsc::Sender<SerialEvent>,
    stop_flag: Arc<AtomicBool>,
    repaint_ctx: egui::Context,
) {
    let mut attempts: u32 = 0;

    while !stop_flag.load(Ordering::Relaxed) {
        // Drain any stale queued writes before (re)connecting.
        while let Ok(cmd) = cmd_rx.try_recv() {
            if matches!(cmd, SerialCommand::Disconnect) {
                notify_state(&event_tx, &repaint_ctx, ConnectionState::Disconnected);
                return;
            }
        }

        // Windows synchronous COM handles serialize WriteFile behind ReadFile; keep timeout short (4ms)
        // so typing never stalls, while POSIX uses poll() which never blocks writes.
        #[cfg(windows)]
        let io_timeout = Duration::from_millis(4);
        #[cfg(not(windows))]
        let io_timeout = Duration::from_millis(40);

        match open_serial_port(&config, io_timeout) {
            Ok(port) => {
                attempts = 0;
                notify_state(&event_tx, &repaint_ctx, ConnectionState::Connected);

                let disconnect_reason = run_connected_session(
                    port,
                    &cmd_rx,
                    &event_tx,
                    &stop_flag,
                    &repaint_ctx,
                );

                if stop_flag.load(Ordering::Relaxed) {
                    notify_state(&event_tx, &repaint_ctx, ConnectionState::Disconnected);
                    return;
                }

                let reason = disconnect_reason.unwrap_or_else(|| "Disconnected".to_string());
                if !config.auto_reconnect {
                    notify_state(&event_tx, &repaint_ctx, ConnectionState::Error(reason));
                    return;
                }

                attempts += 1;
                notify_state(
                    &event_tx,
                    &repaint_ctx,
                    ConnectionState::Reconnecting { reason, attempts },
                );
            }
            Err(err) => {
                if !config.auto_reconnect || attempts == 0 && !port_ever_existed(&config.port_name) {
                    // If user manually clicked Connect on a port that failed immediately with auto_reconnect OFF,
                    // report error. If auto_reconnect is ON, keep waiting for hot-plug / recovery.
                    if !config.auto_reconnect {
                        notify_state(&event_tx, &repaint_ctx, ConnectionState::Error(err));
                        return;
                    }
                }
                attempts += 1;
                notify_state(
                    &event_tx,
                    &repaint_ctx,
                    ConnectionState::Reconnecting {
                        reason: err,
                        attempts,
                    },
                );
            }
        }

        // Wait before next reconnect attempt, waking immediately on Disconnect.
        let wait_until = Instant::now() + Duration::from_millis(1000);
        while Instant::now() < wait_until && !stop_flag.load(Ordering::Relaxed) {
            match cmd_rx.recv_timeout(Duration::from_millis(80)) {
                Ok(SerialCommand::Disconnect) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    stop_flag.store(true, Ordering::SeqCst);
                    notify_state(&event_tx, &repaint_ctx, ConnectionState::Disconnected);
                    return;
                }
                Ok(SerialCommand::Write(_)) => {
                    // Drop writes while disconnected/reconnecting.
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    notify_state(&event_tx, &repaint_ctx, ConnectionState::Disconnected);
}

fn port_ever_existed(port_name: &str) -> bool {
    serialport::available_ports()
        .map(|ports| ports.iter().any(|p| p.port_name == port_name))
        .unwrap_or(false)
}

fn run_connected_session(
    mut reader_port: Box<dyn SerialPort>,
    cmd_rx: &mpsc::Receiver<SerialCommand>,
    event_tx: &mpsc::Sender<SerialEvent>,
    stop_flag: &Arc<AtomicBool>,
    repaint_ctx: &egui::Context,
) -> Option<String> {
    // On Windows, `serialport` opens COM handles synchronously (without FILE_FLAG_OVERLAPPED).
    // Calling ReadFile and WriteFile concurrently from two threads on a duplicated non-overlapped
    // handle can stall or corrupt I/O on USB-UART drivers (CH340/CP210x/usbser). Use a dedicated
    // single-thread ClearCommError (`bytes_to_read`) + `recv_timeout(2ms)` loop on Windows instead.
    #[cfg(windows)]
    {
        return run_windows_single_thread_session(
            reader_port,
            cmd_rx,
            event_tx,
            stop_flag,
            repaint_ctx,
        );
    }

    #[cfg(not(windows))]
    if let Ok(mut writer_port) = reader_port.try_clone() {
        let conn_alive = AtomicBool::new(true);
        let mut disconnect_reason: Option<String> = None;

        thread::scope(|scope| {
            let reader_handle = scope.spawn(|| -> Option<String> {
                let mut buf = [0u8; 16384];
                let mut fast_zero_reads: u32 = 0;

                while conn_alive.load(Ordering::Relaxed) && !stop_flag.load(Ordering::Relaxed) {
                    let read_start = Instant::now();
                    match reader_port.read(&mut buf) {
                        Ok(0) => {
                            if read_start.elapsed() < Duration::from_millis(10) {
                                fast_zero_reads += 1;
                                if fast_zero_reads >= 4 {
                                    conn_alive.store(false, Ordering::SeqCst);
                                    return Some("Serial device disconnected (EOF)".to_string());
                                }
                            } else {
                                fast_zero_reads = 0;
                            }
                        }
                        Ok(n) => {
                            fast_zero_reads = 0;
                            if event_tx.send(SerialEvent::Data(buf[..n].to_vec())).is_err() {
                                conn_alive.store(false, Ordering::SeqCst);
                                return None;
                            }
                            repaint_ctx.request_repaint();
                        }
                        Err(err)
                            if err.kind() == io::ErrorKind::TimedOut
                                || err.kind() == io::ErrorKind::Interrupted =>
                        {
                            fast_zero_reads = 0;
                        }
                        Err(err) => {
                            conn_alive.store(false, Ordering::SeqCst);
                            return Some(format!("Read error: {err}"));
                        }
                    }
                }
                None
            });

            let mut tx_batch = Vec::with_capacity(256);
            while conn_alive.load(Ordering::Relaxed) && !stop_flag.load(Ordering::Relaxed) {
                match cmd_rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(SerialCommand::Write(data)) => {
                        tx_batch.clear();
                        tx_batch.extend_from_slice(&data);
                        // Coalesce any additional queued keystrokes/chunks into one unbuffered OS write.
                        let mut disconnected = false;
                        while let Ok(next_cmd) = cmd_rx.try_recv() {
                            match next_cmd {
                                SerialCommand::Write(more) => tx_batch.extend_from_slice(&more),
                                SerialCommand::Disconnect => {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                        if !tx_batch.is_empty() {
                            // NOTE: Do NOT call `writer_port.flush()` here — on POSIX it invokes
                            // blocking `tcdrain()` and on Windows `FlushFileBuffers()`, stalling
                            // every keystroke for 10-80ms on USB-UART adapters. `write_all` writes
                            // directly to the unbuffered OS serial handle.
                            if let Err(err) = writer_port.write_all(&tx_batch) {
                                conn_alive.store(false, Ordering::SeqCst);
                                disconnect_reason = Some(format!("Write error: {err}"));
                                break;
                            }
                        }
                        if disconnected {
                            stop_flag.store(true, Ordering::SeqCst);
                            conn_alive.store(false, Ordering::SeqCst);
                            break;
                        }
                    }
                    Ok(SerialCommand::Disconnect) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        stop_flag.store(true, Ordering::SeqCst);
                        conn_alive.store(false, Ordering::SeqCst);
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }

            if let Ok(Some(reader_err)) = reader_handle.join() {
                if disconnect_reason.is_none() {
                    disconnect_reason = Some(reader_err);
                }
            }
        });

        disconnect_reason
    } else {
        // Fallback when OS/driver doesn't support port cloning: single-thread short-timeout loop.
        let _ = reader_port.set_timeout(Duration::from_millis(4));
        let mut buf = [0u8; 16384];
        let mut fast_zero_reads: u32 = 0;

        while !stop_flag.load(Ordering::Relaxed) {
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    SerialCommand::Write(data) => {
                        if let Err(err) = reader_port.write_all(&data) {
                            return Some(format!("Write error: {err}"));
                        }
                    }
                    SerialCommand::Disconnect => {
                        stop_flag.store(true, Ordering::SeqCst);
                        return None;
                    }
                }
            }

            let read_start = Instant::now();
            match reader_port.read(&mut buf) {
                Ok(0) => {
                    if read_start.elapsed() < Duration::from_millis(4) {
                        fast_zero_reads += 1;
                        if fast_zero_reads >= 5 {
                            return Some("Serial device disconnected (EOF)".to_string());
                        }
                    } else {
                        fast_zero_reads = 0;
                    }
                }
                Ok(n) => {
                    fast_zero_reads = 0;
                    if event_tx.send(SerialEvent::Data(buf[..n].to_vec())).is_err() {
                        return None;
                    }
                    repaint_ctx.request_repaint();
                }
                Err(err)
                    if err.kind() == io::ErrorKind::TimedOut
                        || err.kind() == io::ErrorKind::Interrupted =>
                {
                    fast_zero_reads = 0;
                }
                Err(err) => {
                    return Some(format!("Read error: {err}"));
                }
            }
        }
        None
    }
}

#[cfg(windows)]
fn run_windows_single_thread_session(
    mut port: Box<dyn SerialPort>,
    cmd_rx: &mpsc::Receiver<SerialCommand>,
    event_tx: &mpsc::Sender<SerialEvent>,
    stop_flag: &Arc<AtomicBool>,
    repaint_ctx: &egui::Context,
) -> Option<String> {
    let _ = port.set_timeout(Duration::from_millis(2));
    let mut buf = [0u8; 16384];
    let mut tx_batch = Vec::with_capacity(256);

    while !stop_flag.load(Ordering::Relaxed) {
        // 1. Drain and write any queued TX keystrokes immediately (zero ReadFile contention).
        tx_batch.clear();
        let mut disconnected = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                SerialCommand::Write(data) => tx_batch.extend_from_slice(&data),
                SerialCommand::Disconnect => {
                    disconnected = true;
                    break;
                }
            }
        }
        if !tx_batch.is_empty() {
            if let Err(err) = port.write_all(&tx_batch) {
                return Some(format!("Write error: {err}"));
            }
        }
        if disconnected {
            stop_flag.store(true, Ordering::SeqCst);
            return None;
        }

        // 2. Check queued RX bytes via ClearCommError (also immediately detects USB unplug).
        match port.bytes_to_read() {
            Ok(avail) if avail > 0 => {
                let to_read = (avail as usize).min(buf.len());
                match port.read(&mut buf[..to_read]) {
                    Ok(n) if n > 0 => {
                        if event_tx.send(SerialEvent::Data(buf[..n].to_vec())).is_err() {
                            return None;
                        }
                        repaint_ctx.request_repaint();
                        continue;
                    }
                    Ok(_) => {}
                    Err(err)
                        if err.kind() == io::ErrorKind::TimedOut
                            || err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        return Some(format!("Read error: {err}"));
                    }
                }
            }
            Ok(_) => {}
            Err(err) => {
                return Some(format!("Serial device disconnected: {err}"));
            }
        }

        // 3. Sleep briefly waiting for the next keystroke (wakes in <0.1ms on TX, <=2ms for RX).
        match cmd_rx.recv_timeout(Duration::from_millis(2)) {
            Ok(SerialCommand::Write(data)) => {
                tx_batch.clear();
                tx_batch.extend_from_slice(&data);
                while let Ok(cmd) = cmd_rx.try_recv() {
                    match cmd {
                        SerialCommand::Write(more) => tx_batch.extend_from_slice(&more),
                        SerialCommand::Disconnect => {
                            stop_flag.store(true, Ordering::SeqCst);
                            return None;
                        }
                    }
                }
                if let Err(err) = port.write_all(&tx_batch) {
                    return Some(format!("Write error: {err}"));
                }
            }
            Ok(SerialCommand::Disconnect) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                stop_flag.store(true, Ordering::SeqCst);
                return None;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    None
}
