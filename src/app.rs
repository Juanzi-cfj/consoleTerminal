use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Event, FontId, Frame, Id, Key, Layout, Margin,
    Modifiers, PopupCloseBehavior, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};

use crate::log_manager::{export_terminal_log, pick_save_log_path, LogRecorder};
use crate::macro_manager::{
    MacroPlayback, MacroRecorder, MacroShortcut, MacroStep, MacroStore, PlaybackPoll,
};
use crate::serial_session::{
    list_serial_ports, AvailablePort, ConnectionState, DataBitsChoice, FlowControlChoice,
    LineEnding, ParityChoice, PortScanner, SerialConfig, SerialEvent, SerialHandle, StopBitsChoice,
    STANDARD_BAUD_RATES,
};
use crate::split_tree::{split_rect, NavDirection, PaneId, SplitDirection, SplitNode};
use crate::terminal::{encode_paste, VtTerminal, SCROLLBACK_PRESETS};
use crate::terminal_widget::{show_terminal_canvas, terminal_canvas_id, TERMINAL_EVENT_FILTER};
use crate::ui_theme::{
    centered_action_button, clickable_pill_badge, font_size_stepper, icon_button, paint_icon,
    pill_badge, toggle_icon_button, toolbar_icon_button, IconKind, ACCENT_AMBER, ACCENT_AMBER_SOFT,
    ACCENT_BLUE, ACCENT_BLUE_HOVER, ACCENT_BLUE_SOFT, ACCENT_GREEN, ACCENT_GREEN_SOFT, ACCENT_RED,
    ACCENT_RED_SOFT, APP_CANVAS_BG, DIVIDER_PILL_HOVER, DIVIDER_PILL_IDLE, PANE_BORDER_FOCUSED,
    PANE_BORDER_UNFOCUSED, PANE_CARD_BG, PANE_HEADER_BG, PANE_HEADER_DIVIDER,
    PANE_HEADER_FOCUSED_BG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, TOOLBAR_BG, TOOLBAR_BORDER,
};

const DIVIDER_THICKNESS: f32 = 7.0;
const PANE_RADIUS: u8 = 8;

struct TerminalPane {
    id: PaneId,
    config: SerialConfig,
    baud_text: String,
    state: ConnectionState,
    serial: Option<SerialHandle>,
    terminal: VtTerminal,
    recorder: Option<LogRecorder>,
}

impl TerminalPane {
    fn new(id: PaneId, default_port: Option<String>) -> Self {
        let mut config = SerialConfig::default();
        if let Some(port) = default_port {
            config.port_name = port;
        }
        let baud_text = config.baud_rate.to_string();
        Self {
            id,
            config,
            baud_text,
            state: ConnectionState::Disconnected,
            serial: None,
            terminal: VtTerminal::new(24, 80),
            recorder: None,
        }
    }

    fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    fn toggle_recording(&mut self) {
        if let Some(mut rec) = self.recorder.take() {
            let _ = rec.flush();
            let path = rec.path().display().to_string();
            let size = format_bytes(rec.bytes_written());
            self.terminal
                .push_system_notice(&format!("Stopped live log: {path} ({size})"));
            return;
        }

        if let Some(path) = pick_save_log_path(&self.config.port_name, "live") {
            match LogRecorder::start(path.clone()) {
                Ok(rec) => {
                    self.terminal.push_system_notice(&format!(
                        "Recording live log to {}",
                        path.display()
                    ));
                    self.recorder = Some(rec);
                }
                Err(err) => {
                    self.terminal
                        .push_system_notice(&format!("Failed to start live log: {err}"));
                }
            }
        }
    }

    fn save_existing_log(&mut self) {
        if let Some(path) = pick_save_log_path(&self.config.port_name, "export") {
            match export_terminal_log(&self.terminal, &path) {
                Ok(lines) => {
                    self.terminal.push_system_notice(&format!(
                        "Saved {lines} lines to {}",
                        path.display()
                    ));
                }
                Err(err) => {
                    self.terminal
                        .push_system_notice(&format!("Failed to save log: {err}"));
                }
            }
        }
    }

    fn is_connected(&self) -> bool {
        matches!(self.state, ConnectionState::Connected)
    }

    fn active_port(&self) -> Option<&str> {
        self.serial.as_ref().map(|h| h.port_name())
    }

    fn connect(&mut self, ctx: &egui::Context) {
        self.disconnect(false);
        if let Ok(parsed) = self.baud_text.trim().parse::<u32>() {
            if parsed > 0 {
                self.config.baud_rate = parsed;
            }
        }
        self.baud_text = self.config.baud_rate.to_string();

        if self.config.port_name.trim().is_empty() {
            self.state = ConnectionState::Error("Please select a serial port".to_string());
            self.terminal
                .push_system_notice("Error: Please select a serial port");
            return;
        }

        let handle = SerialHandle::connect(self.config.clone(), ctx.clone());
        self.serial = Some(handle);
        self.state = ConnectionState::Reconnecting {
            reason: "Connecting...".to_string(),
            attempts: 0,
        };
    }

    fn disconnect(&mut self, emit_notice: bool) {
        if let Some(handle) = self.serial.take() {
            let port = handle.port_name().to_string();
            handle.disconnect();
            if emit_notice {
                self.terminal
                    .push_system_notice(&format!("Disconnected from {port}"));
            }
        }
        self.state = ConnectionState::Disconnected;
    }

    fn send_bytes(&mut self, tx_bytes: Vec<u8>, local_echo_bytes: Vec<u8>) {
        if !tx_bytes.is_empty() {
            if let Some(serial) = &self.serial {
                self.terminal.tx_bytes = self
                    .terminal
                    .tx_bytes
                    .saturating_add(tx_bytes.len() as u64);
                serial.send(tx_bytes);
            }
        }
        if !local_echo_bytes.is_empty() {
            self.terminal.process_local_echo(&local_echo_bytes);
            if let Some(rec) = &mut self.recorder {
                if let Err(err) = rec.write_raw(&local_echo_bytes) {
                    self.recorder = None;
                    self.terminal
                        .push_system_notice(&format!("Live log write error: {err}"));
                }
            }
        }
    }

    fn poll_serial_events(&mut self) {
        let Some(serial) = &self.serial else {
            return;
        };
        let events = serial.drain_events();
        let mut clear_handle = false;

        for event in events {
            match event {
                SerialEvent::Data(bytes) => {
                    self.terminal.process_rx(&bytes);
                    if let Some(rec) = &mut self.recorder {
                        if let Err(err) = rec.write_raw(&bytes) {
                            self.recorder = None;
                            self.terminal
                                .push_system_notice(&format!("Live log write error: {err}"));
                        }
                    }
                }
                SerialEvent::StateChanged(new_state) => {
                    let prev = std::mem::replace(&mut self.state, new_state.clone());
                    match &new_state {
                        ConnectionState::Connected => {
                            if !matches!(prev, ConnectionState::Connected) {
                                self.terminal.push_system_notice(&format!(
                                    "Connected to {} @ {} ({})",
                                    self.config.port_name,
                                    self.config.baud_rate,
                                    self.config.framing_summary()
                                ));
                            }
                        }
                        ConnectionState::Reconnecting { reason, attempts } => {
                            if *attempts <= 1 || matches!(prev, ConnectionState::Connected) {
                                self.terminal.push_system_notice(&format!(
                                    "{reason}, waiting to reconnect..."
                                ));
                            }
                        }
                        ConnectionState::Error(err) => {
                            self.terminal
                                .push_system_notice(&format!("Connection failed: {err}"));
                            clear_handle = true;
                        }
                        ConnectionState::Disconnected => {
                            clear_handle = true;
                        }
                    }
                }
            }
        }

        if clear_handle {
            self.serial = None;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutCaptureTarget {
    Draft,
    Saved(u64),
}

struct PendingMacroSave {
    name: String,
    shortcut: Option<MacroShortcut>,
    steps: Vec<MacroStep>,
}

enum PendingAction {
    Split {
        target: PaneId,
        direction: SplitDirection,
    },
    Close(PaneId),
    SinglePane(PaneId),
    Focus(PaneId),
    Connect(PaneId),
    Disconnect(PaneId),
    Clear(PaneId),
    ToggleRecord(PaneId),
    SaveLog(PaneId),
    Paste(PaneId),
    Copy(String),
    RunMacro {
        macro_id: u64,
        target: PaneId,
    },
    StopMacroPlayback(PaneId),
}

pub struct SerialConsoleApp {
    root: SplitNode,
    panes: BTreeMap<PaneId, TerminalPane>,
    focused_pane: PaneId,
    next_id: u64,
    available_ports: Vec<AvailablePort>,
    port_scanner: PortScanner,
    font_size: f32,
    last_workspace_rect: Rect,
    clipboard: Option<arboard::Clipboard>,
    // Macro state
    macro_store: MacroStore,
    show_macro_panel: bool,
    macro_recorder: Option<MacroRecorder>,
    pending_macro_save: Option<PendingMacroSave>,
    editing_macro_name: Option<(u64, String)>,
    capturing_shortcut: Option<ShortcutCaptureTarget>,
    expanded_macros: BTreeSet<u64>,
    macro_feedback: Option<(String, bool)>, // (message, is_error)
    playbacks: BTreeMap<PaneId, MacroPlayback>,
    macro_panel_text_focused: bool,
}

impl SerialConsoleApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let available_ports = list_serial_ports();
        let default_port = available_ports.first().map(|p| p.name.clone());
        let port_scanner = PortScanner::start(cc.egui_ctx.clone(), available_ports.clone());

        let first_id = 1;
        let mut panes = BTreeMap::new();
        panes.insert(first_id, TerminalPane::new(first_id, default_port));

        Self {
            root: SplitNode::leaf(first_id),
            panes,
            focused_pane: first_id,
            next_id: 2,
            available_ports,
            port_scanner,
            font_size: 13.5,
            last_workspace_rect: Rect::NOTHING,
            clipboard: arboard::Clipboard::new().ok(),
            macro_store: MacroStore::load_default(),
            show_macro_panel: false,
            macro_recorder: None,
            pending_macro_save: None,
            editing_macro_name: None,
            capturing_shortcut: None,
            expanded_macros: BTreeSet::new(),
            macro_feedback: None,
            playbacks: BTreeMap::new(),
            macro_panel_text_focused: false,
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn refresh_ports(&mut self) {
        self.port_scanner.request_refresh();
    }

    fn port_occupied_by_other(&self, pane_id: PaneId, port_name: &str) -> bool {
        if port_name.is_empty() {
            return false;
        }
        self.panes.values().any(|p| {
            p.id != pane_id && p.state.is_active() && p.active_port() == Some(port_name)
        })
    }

    fn first_free_port(&self) -> Option<String> {
        self.available_ports
            .iter()
            .find(|port| {
                !self
                    .panes
                    .values()
                    .any(|p| p.state.is_active() && p.active_port() == Some(port.name.as_str()))
            })
            .map(|p| p.name.clone())
    }

    fn split_pane(&mut self, target: PaneId, direction: SplitDirection) {
        let new_pane_id = self.alloc_id();
        let split_id = self.alloc_id();
        if self.root.split_leaf(target, new_pane_id, direction, split_id) {
            let default_port = self.first_free_port();
            let mut pane = TerminalPane::new(new_pane_id, default_port);
            if let Some(src) = self.panes.get(&target) {
                pane.config.baud_rate = src.config.baud_rate;
                pane.baud_text = src.config.baud_rate.to_string();
                pane.config.data_bits = src.config.data_bits;
                pane.config.parity = src.config.parity;
                pane.config.stop_bits = src.config.stop_bits;
                pane.config.flow_control = src.config.flow_control;
                pane.config.auto_reconnect = src.config.auto_reconnect;
                pane.config.local_echo = src.config.local_echo;
                pane.config.line_ending = src.config.line_ending;
                pane.terminal
                    .set_scrollback_limit(src.terminal.scrollback_limit());
            }
            self.panes.insert(new_pane_id, pane);
            self.focused_pane = new_pane_id;
        }
    }

    fn close_pane(&mut self, target: PaneId) {
        if self.root.leaf_count() <= 1 {
            return;
        }
        if let Some(next_focus) = self.root.remove_leaf(target) {
            self.playbacks.remove(&target);
            if self
                .macro_recorder
                .as_ref()
                .is_some_and(|r| r.target_pane() == target)
            {
                self.macro_recorder = None;
            }
            if let Some(mut removed) = self.panes.remove(&target) {
                removed.disconnect(false);
            }
            if self.focused_pane == target || !self.panes.contains_key(&self.focused_pane) {
                self.focused_pane = next_focus;
            }
        }
    }

    fn collapse_to_single_pane(&mut self, keep: PaneId) {
        if self.root.leaf_count() <= 1 || !self.panes.contains_key(&keep) {
            return;
        }
        let removed_ids = self.root.collapse_to(keep);
        for id in removed_ids {
            self.playbacks.remove(&id);
            if self
                .macro_recorder
                .as_ref()
                .is_some_and(|r| r.target_pane() == id)
            {
                self.macro_recorder = None;
            }
            if let Some(mut removed) = self.panes.remove(&id) {
                removed.disconnect(false);
            }
        }
        self.focused_pane = keep;
    }

    fn start_macro_recording(&mut self) {
        let target = self.focused_pane;
        let is_connected = self.panes.get(&target).is_some_and(|p| p.is_connected());
        if !is_connected {
            self.macro_feedback = Some((
                "Connect a serial port on the active pane before recording".to_string(),
                true,
            ));
            return;
        }
        self.playbacks.remove(&target);
        self.pending_macro_save = None;
        self.capturing_shortcut = None;
        self.macro_feedback = None;
        self.macro_recorder = Some(MacroRecorder::start(target));
    }

    fn stop_macro_recording(&mut self, save_draft: bool) {
        let Some(recorder) = self.macro_recorder.take() else {
            return;
        };
        if !save_draft {
            self.macro_feedback = None;
            return;
        }
        let steps = recorder.finish();
        if steps.is_empty() {
            self.macro_feedback = Some(("No commands were recorded".to_string(), true));
            return;
        }
        self.show_macro_panel = true;
        self.pending_macro_save = Some(PendingMacroSave {
            name: self.macro_store.next_default_name(),
            shortcut: None,
            steps,
        });
        self.macro_feedback = None;
    }

    fn tick_macro_playbacks(&mut self, ctx: &egui::Context) {
        if self.playbacks.is_empty() {
            return;
        }
        let now = Instant::now();
        let pane_ids: Vec<PaneId> = self.playbacks.keys().copied().collect();
        let mut min_wait: Option<Duration> = None;

        for pane_id in pane_ids {
            let connected = self.panes.get(&pane_id).is_some_and(|p| p.is_connected());
            if !connected {
                self.playbacks.remove(&pane_id);
                continue;
            }

            let mut remove_after = false;
            if let Some(pb) = self.playbacks.get_mut(&pane_id) {
                loop {
                    match pb.poll_due(now) {
                        PlaybackPoll::Fire { payload, finished } => {
                            if let Some(pane) = self.panes.get_mut(&pane_id) {
                                let echo = if pane.config.local_echo {
                                    payload.clone()
                                } else {
                                    Vec::new()
                                };
                                pane.send_bytes(payload, echo);
                                pane.terminal.scroll_to_bottom();
                            }
                            if finished {
                                remove_after = true;
                                break;
                            }
                        }
                        PlaybackPoll::Waiting(wait) => {
                            min_wait = Some(match min_wait {
                                Some(prev) => prev.min(wait),
                                None => wait,
                            });
                            break;
                        }
                        PlaybackPoll::Done => {
                            remove_after = true;
                            break;
                        }
                    }
                }
            }
            if remove_after {
                self.playbacks.remove(&pane_id);
            }
        }

        if let Some(wait) = min_wait {
            ctx.request_repaint_after(wait.max(Duration::from_millis(4)));
        }
    }

    fn handle_shortcut_capture(&mut self, ctx: &egui::Context) -> bool {
        let Some(target) = self.capturing_shortcut else {
            return false;
        };

        let mut captured: Option<Result<MacroShortcut, ()>> = None;
        ctx.input_mut(|input| {
            for ev in &input.events {
                if let Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = ev
                {
                    if *key == Key::Escape {
                        captured = Some(Err(()));
                        break;
                    }
                    if let Some(sc) = MacroShortcut::from_egui(*modifiers, *key) {
                        captured = Some(Ok(sc));
                        break;
                    }
                }
            }
            // Swallow keyboard events while waiting for a shortcut capture.
            input
                .events
                .retain(|ev| !matches!(ev, Event::Key { .. } | Event::Text(_)));
        });

        match captured {
            Some(Err(())) => {
                self.capturing_shortcut = None;
                self.macro_feedback = None;
            }
            Some(Ok(sc)) => match target {
                ShortcutCaptureTarget::Draft => {
                    match self.macro_store.check_shortcut_available(&sc, None) {
                        Ok(()) => {
                            if let Some(draft) = &mut self.pending_macro_save {
                                draft.shortcut = Some(sc);
                            }
                            self.capturing_shortcut = None;
                            self.macro_feedback = None;
                        }
                        Err(err) => {
                            self.macro_feedback = Some((err, true));
                        }
                    }
                }
                ShortcutCaptureTarget::Saved(macro_id) => {
                    match self.macro_store.set_shortcut(macro_id, Some(sc)) {
                        Ok(()) => {
                            self.capturing_shortcut = None;
                            self.macro_feedback = None;
                        }
                        Err(err) => {
                            self.macro_feedback = Some((err, true));
                        }
                    }
                }
            },
            None => {}
        }

        true
    }

    fn read_clipboard_text(&mut self) -> Option<String> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()?.get_text().ok()
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<PendingAction>) {
        if self.capturing_shortcut.is_some() || self.macro_panel_text_focused {
            return;
        }
        let canvas_id = terminal_canvas_id(self.focused_pane);
        let other_input_active = ctx.memory(|m| {
            m.any_popup_open() || m.focused().is_some_and(|id| id != canvas_id)
        });
        if other_input_active {
            return;
        }

        let focused = self.focused_pane;
        let can_close = self.root.leaf_count() > 1;
        let workspace_rect = self.last_workspace_rect;
        let bound_macros: Vec<(u64, MacroShortcut)> = self
            .macro_store
            .macros
            .iter()
            .filter_map(|m| m.shortcut.clone().map(|sc| (m.id, sc)))
            .collect();

        ctx.input_mut(|input| {
            // Check user-bound macro hotkeys first and consume them so they never leak to serial TX.
            for (macro_id, sc) in &bound_macros {
                if sc.consume_from_input(input) {
                    actions.push(PendingAction::RunMacro {
                        macro_id: *macro_id,
                        target: focused,
                    });
                    return;
                }
            }
            if is_split_horizontal_shortcut(input) {
                actions.push(PendingAction::Split {
                    target: focused,
                    direction: SplitDirection::Horizontal,
                });
            }

            if is_split_vertical_shortcut(input) {
                actions.push(PendingAction::Split {
                    target: focused,
                    direction: SplitDirection::Vertical,
                });
            }

            if can_close && is_close_pane_shortcut(input) {
                actions.push(PendingAction::Close(focused));
            }

            if is_clear_pane_shortcut(input) {
                actions.push(PendingAction::Clear(focused));
            }

            if is_save_log_shortcut(input) {
                actions.push(PendingAction::SaveLog(focused));
            }

            let cmd_mod = primary_cmd_modifier();
            if input.consume_key(cmd_mod, Key::Equals) || input.consume_key(cmd_mod, Key::Plus) {
                self.font_size = (self.font_size + 1.0).clamp(9.0, 28.0);
            }
            if input.consume_key(cmd_mod, Key::Minus) {
                self.font_size = (self.font_size - 1.0).clamp(9.0, 28.0);
            }
            if input.consume_key(cmd_mod, Key::Num0) {
                self.font_size = 13.5;
            }

            let nav_mod = Modifiers {
                alt: true,
                mac_cmd: cfg!(target_os = "macos"),
                ctrl: !cfg!(target_os = "macos"),
                command: cfg!(target_os = "macos"),
                shift: false,
            };
            let nav_dir = if input.consume_key(nav_mod, Key::ArrowLeft) {
                Some(NavDirection::Left)
            } else if input.consume_key(nav_mod, Key::ArrowRight) {
                Some(NavDirection::Right)
            } else if input.consume_key(nav_mod, Key::ArrowUp) {
                Some(NavDirection::Up)
            } else if input.consume_key(nav_mod, Key::ArrowDown) {
                Some(NavDirection::Down)
            } else {
                None
            };
            if let Some(dir) = nav_dir {
                if workspace_rect.is_positive() {
                    if let Some(neighbor) = self.root.find_neighbor(
                        workspace_rect,
                        DIVIDER_THICKNESS,
                        focused,
                        dir,
                    ) {
                        actions.push(PendingAction::Focus(neighbor));
                    }
                }
            }
        });
    }

    fn apply_actions(&mut self, ctx: &egui::Context, actions: Vec<PendingAction>) {
        for action in actions {
            match action {
                PendingAction::Split { target, direction } => {
                    self.split_pane(target, direction);
                    let cid = terminal_canvas_id(self.focused_pane);
                    ctx.memory_mut(|m| {
                        m.request_focus(cid);
                        m.set_focus_lock_filter(cid, TERMINAL_EVENT_FILTER);
                    });
                    ctx.request_repaint();
                }
                PendingAction::Close(target) => {
                    self.close_pane(target);
                    let cid = terminal_canvas_id(self.focused_pane);
                    ctx.memory_mut(|m| {
                        m.request_focus(cid);
                        m.set_focus_lock_filter(cid, TERMINAL_EVENT_FILTER);
                    });
                    ctx.request_repaint();
                }
                PendingAction::SinglePane(keep) => {
                    self.collapse_to_single_pane(keep);
                    let cid = terminal_canvas_id(self.focused_pane);
                    ctx.memory_mut(|m| {
                        m.request_focus(cid);
                        m.set_focus_lock_filter(cid, TERMINAL_EVENT_FILTER);
                    });
                    ctx.request_repaint();
                }
                PendingAction::Focus(target) => {
                    if self.panes.contains_key(&target) {
                        self.focused_pane = target;
                        let cid = terminal_canvas_id(target);
                        ctx.memory_mut(|m| {
                            m.request_focus(cid);
                            m.set_focus_lock_filter(cid, TERMINAL_EVENT_FILTER);
                        });
                        ctx.request_repaint();
                    }
                }
                PendingAction::Connect(target) => {
                    let port_name = self
                        .panes
                        .get(&target)
                        .map(|p| p.config.port_name.clone())
                        .unwrap_or_default();
                    if self.port_occupied_by_other(target, &port_name) {
                        if let Some(pane) = self.panes.get_mut(&target) {
                            pane.state =
                                ConnectionState::Error(format!("Port {port_name} is already open"));
                            pane.terminal.push_system_notice(&format!(
                                "Cannot connect: {port_name} is already in use by another pane"
                            ));
                        }
                    } else if let Some(pane) = self.panes.get_mut(&target) {
                        pane.connect(ctx);
                    }
                }
                PendingAction::Disconnect(target) => {
                    self.playbacks.remove(&target);
                    if let Some(pane) = self.panes.get_mut(&target) {
                        pane.disconnect(true);
                    }
                }
                PendingAction::Clear(target) => {
                    if let Some(pane) = self.panes.get_mut(&target) {
                        pane.terminal.clear();
                    }
                }
                PendingAction::ToggleRecord(target) => {
                    if let Some(pane) = self.panes.get_mut(&target) {
                        pane.toggle_recording();
                    }
                }
                PendingAction::SaveLog(target) => {
                    if let Some(pane) = self.panes.get_mut(&target) {
                        pane.save_existing_log();
                    }
                }
                PendingAction::Copy(text) => {
                    ctx.copy_text(text);
                }
                PendingAction::Paste(target) => {
                    if let Some(text) = self.read_clipboard_text() {
                        if let Some(pane) = self.panes.get_mut(&target) {
                            if pane.is_connected() && !text.is_empty() {
                                let bracketed = pane.terminal.screen().bracketed_paste();
                                let (tx, echo) =
                                    encode_paste(&text, bracketed, pane.config.line_ending);
                                if let Some(rec) = &mut self.macro_recorder {
                                    if rec.target_pane() == target {
                                        rec.record_tx(&tx);
                                    }
                                }
                                let echo_bytes = if pane.config.local_echo {
                                    echo
                                } else {
                                    Vec::new()
                                };
                                pane.send_bytes(tx, echo_bytes);
                                pane.terminal.scroll_to_bottom();
                            }
                        }
                    }
                }
                PendingAction::RunMacro { macro_id, target } => {
                    let Some(def) = self.macro_store.find(macro_id).cloned() else {
                        continue;
                    };
                    let is_connected = self.panes.get(&target).is_some_and(|p| p.is_connected());
                    if !is_connected {
                        self.macro_feedback = Some((
                            format!("Connect a serial port to run \"{}\"", def.name),
                            true,
                        ));
                        if let Some(pane) = self.panes.get_mut(&target) {
                            pane.terminal.push_system_notice(&format!(
                                "Cannot run macro \"{}\": serial port is not connected",
                                def.name
                            ));
                        }
                        continue;
                    }
                    if let Some(pb) = MacroPlayback::start(&def) {
                        self.playbacks.insert(target, pb);
                        self.macro_feedback = None;
                        ctx.request_repaint();
                    }
                }
                PendingAction::StopMacroPlayback(target) => {
                    self.playbacks.remove(&target);
                }
            }
        }
    }

    fn render_top_toolbar(&mut self, ctx: &egui::Context, actions: &mut Vec<PendingAction>) {
        let connected_count = self.panes.values().filter(|p| p.is_connected()).count();
        let total_panes = self.panes.len();
        let is_split = total_panes > 1;
        let focused = self.focused_pane;
        let focused_stats = self
            .panes
            .get(&focused)
            .map(|p| (p.terminal.rx_bytes, p.terminal.tx_bytes, p.terminal.size()));

        egui::TopBottomPanel::top("global_toolbar")
            .exact_height(42.0)
            .frame(
                Frame::new()
                    .fill(TOOLBAR_BG)
                    .inner_margin(Margin::symmetric(12, 6))
                    .stroke(Stroke::new(1.0, TOOLBAR_BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;

                    // Brand icon + title
                    let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    paint_icon(ui.painter(), logo_rect, IconKind::TerminalBrand, ACCENT_BLUE);
                    ui.label(
                        RichText::new("Serial Console")
                            .strong()
                            .size(14.0)
                            .color(TEXT_PRIMARY),
                    );

                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(2.0);

                    // Split controls
                    if toolbar_icon_button(
                        ui,
                        IconKind::SplitHorizontal,
                        "Split Right",
                        split_h_hint(),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        actions.push(PendingAction::Split {
                            target: focused,
                            direction: SplitDirection::Horizontal,
                        });
                    }

                    if toolbar_icon_button(
                        ui,
                        IconKind::SplitVertical,
                        "Split Down",
                        split_v_hint(),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        actions.push(PendingAction::Split {
                            target: focused,
                            direction: SplitDirection::Vertical,
                        });
                    }

                    // Prominent split-cancel controls whenever split is active
                    if is_split {
                        if toolbar_icon_button(
                            ui,
                            IconKind::ClosePane,
                            "Close Pane",
                            close_pane_hint(),
                            true,
                            true,
                        )
                        .clicked()
                        {
                            actions.push(PendingAction::Close(focused));
                        }

                        if toolbar_icon_button(
                            ui,
                            IconKind::SinglePane,
                            "Unsplit",
                            "Close all other panes and keep only the active pane",
                            true,
                            false,
                        )
                        .clicked()
                        {
                            actions.push(PendingAction::SinglePane(focused));
                        }
                    }

                    ui.separator();

                    if toolbar_icon_button(
                        ui,
                        IconKind::Refresh,
                        "Refresh",
                        "Rescan serial ports (auto-scans every 1.5s)",
                        true,
                        false,
                    )
                    .clicked()
                    {
                        self.refresh_ports();
                    }

                    // Optically centered font-size stepper
                    font_size_stepper(ui, &mut self.font_size);

                    ui.separator();

                    // Macros drawer toggle button
                    let macro_label = if self.macro_store.macros.is_empty() {
                        "Macros".to_string()
                    } else {
                        format!("Macros ({})", self.macro_store.macros.len())
                    };
                    if toolbar_icon_button(
                        ui,
                        IconKind::Macro,
                        &macro_label,
                        "Open Macro Recorder & Hotkey Manager",
                        true,
                        self.macro_recorder.is_some(),
                    )
                    .clicked()
                    {
                        self.show_macro_panel = !self.show_macro_panel;
                    }

                    // Active macro recording quick-stop pill in toolbar
                    if let Some(rec) = &self.macro_recorder {
                        let rec_text = format!(
                            "REC MACRO ({}) · Stop",
                            rec.step_count()
                        );
                        if clickable_pill_badge(
                            ui,
                            &rec_text,
                            ACCENT_RED_SOFT,
                            Color32::from_rgb(252, 165, 165),
                            ACCENT_RED,
                            "Click to stop macro recording and save",
                        )
                        .clicked()
                        {
                            self.stop_macro_recording(true);
                        }
                    }

                    // Active macro playback quick-stop pill for focused pane
                    if let Some(pb) = self.playbacks.get(&focused) {
                        let (done, total) = pb.progress();
                        let pb_text = format!("Running {} ({done}/{total}) · Stop", pb.macro_name());
                        if clickable_pill_badge(
                            ui,
                            &pb_text,
                            ACCENT_BLUE_SOFT,
                            ACCENT_BLUE,
                            ACCENT_BLUE,
                            "Click to stop running macro on active pane",
                        )
                        .clicked()
                        {
                            actions.push(PendingAction::StopMacroPlayback(focused));
                        }
                    }

                    // Right-aligned live status & shortcuts help
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let _ = icon_button(ui, IconKind::Help, shortcuts_help_text(), false);

                        if let Some((rx, tx, (rows, cols))) = focused_stats {
                            ui.label(
                                RichText::new(format!(
                                    "{cols}x{rows}  RX {}  TX {}",
                                    format_bytes(rx),
                                    format_bytes(tx)
                                ))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                            );
                        }

                        let (badge_bg, badge_fg) = if connected_count > 0 {
                            (ACCENT_GREEN_SOFT, ACCENT_GREEN)
                        } else {
                            (Color32::from_rgb(233, 238, 246), TEXT_SECONDARY)
                        };
                        let port_word = if self.available_ports.len() == 1 {
                            "Port"
                        } else {
                            "Ports"
                        };
                        pill_badge(
                            ui,
                            &format!(
                                "Connected {connected_count}/{total_panes} · {} {port_word}",
                                self.available_ports.len()
                            ),
                            badge_bg,
                            badge_fg,
                        );
                    });
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_split_node(
        node: &mut SplitNode,
        bounds: Rect,
        ui: &mut egui::Ui,
        panes: &mut BTreeMap<PaneId, TerminalPane>,
        macro_recorder: &mut Option<MacroRecorder>,
        available_ports: &[AvailablePort],
        occupied_ports: &[(PaneId, String)],
        focused_pane: PaneId,
        total_panes: usize,
        font_size: f32,
        suppress_terminal_keys: bool,
        actions: &mut Vec<PendingAction>,
    ) {
        match node {
            SplitNode::Leaf(pane_id) => {
                let id = *pane_id;
                if let Some(pane) = panes.get_mut(&id) {
                    render_pane(
                        ui,
                        bounds,
                        pane,
                        macro_recorder,
                        available_ports,
                        occupied_ports,
                        focused_pane == id,
                        total_panes > 1,
                        font_size,
                        suppress_terminal_keys,
                        actions,
                    );
                }
            }
            SplitNode::Split {
                id: split_id,
                direction,
                ratio,
                first,
                second,
            } => {
                let (r1, div_rect, r2) = split_rect(bounds, *direction, *ratio, DIVIDER_THICKNESS);

                Self::render_split_node(
                    first,
                    r1,
                    ui,
                    panes,
                    macro_recorder,
                    available_ports,
                    occupied_ports,
                    focused_pane,
                    total_panes,
                    font_size,
                    suppress_terminal_keys,
                    actions,
                );
                Self::render_split_node(
                    second,
                    r2,
                    ui,
                    panes,
                    macro_recorder,
                    available_ports,
                    occupied_ports,
                    focused_pane,
                    total_panes,
                    font_size,
                    suppress_terminal_keys,
                    actions,
                );

                // Interactive split handle with centered grab pill
                let div_id = ui.id().with(("split_divider", *split_id));
                let div_resp = ui.interact(div_rect, div_id, Sense::drag());
                let active = div_resp.hovered() || div_resp.dragged();
                if active {
                    let cursor = match direction {
                        SplitDirection::Horizontal => CursorIcon::ResizeHorizontal,
                        SplitDirection::Vertical => CursorIcon::ResizeVertical,
                    };
                    ui.ctx().set_cursor_icon(cursor);
                }
                if div_resp.dragged() {
                    if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                        let new_ratio = match direction {
                            SplitDirection::Horizontal => {
                                let usable = (bounds.width() - DIVIDER_THICKNESS).max(1.0);
                                (pointer.x - bounds.min.x) / usable
                            }
                            SplitDirection::Vertical => {
                                let usable = (bounds.height() - DIVIDER_THICKNESS).max(1.0);
                                (pointer.y - bounds.min.y) / usable
                            }
                        };
                        *ratio = new_ratio.clamp(0.14, 0.86);
                    }
                }

                let pill_size = match direction {
                    SplitDirection::Horizontal => Vec2::new(3.0, 32.0),
                    SplitDirection::Vertical => Vec2::new(32.0, 3.0),
                };
                let pill_rect = Rect::from_center_size(div_rect.center(), pill_size);
                let pill_color = if active {
                    DIVIDER_PILL_HOVER
                } else {
                    DIVIDER_PILL_IDLE
                };
                ui.painter()
                    .rect_filled(pill_rect, CornerRadius::same(2), pill_color);
            }
        }
    }
    fn render_macro_panel(&mut self, ctx: &egui::Context, actions: &mut Vec<PendingAction>) {
        if !self.show_macro_panel {
            self.macro_panel_text_focused = false;
            return;
        }

        let focused_pane = self.focused_pane;
        let mut any_text_focused = false;

        egui::SidePanel::right("macro_panel")
            .resizable(true)
            .default_width(300.0)
            .min_width(250.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(TOOLBAR_BG)
                    .inner_margin(Margin::same(10))
                    .stroke(Stroke::new(1.0, TOOLBAR_BORDER)),
            )
            .show(ctx, |ui| {
                // Panel header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Macros")
                            .strong()
                            .size(14.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, IconKind::ClosePane, "Close Macros Panel", false)
                            .clicked()
                        {
                            self.show_macro_panel = false;
                            self.capturing_shortcut = None;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(6.0);

                // Section 1: Recording controls
                if let Some(rec) = &self.macro_recorder {
                    let rec_pane = rec.target_pane();
                    let port_label = self
                        .panes
                        .get(&rec_pane)
                        .map(|p| short_port_name(&p.config.port_name).to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("Pane {rec_pane}"));
                    let steps = rec.step_count();
                    let elapsed = rec.elapsed().as_secs_f32();

                    let mut stop_and_save = false;
                    let mut cancel_rec = false;
                    Frame::new()
                        .fill(ACCENT_RED_SOFT)
                        .stroke(Stroke::new(1.0, Color32::from_rgb(252, 165, 165)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Recording on {port_label}"))
                                    .strong()
                                    .size(12.5)
                                    .color(ACCENT_RED),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{steps} step(s) · {elapsed:.1}s  (type commands in terminal)"
                                ))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if centered_action_button(
                                    ui,
                                    "Stop & Save",
                                    ACCENT_RED,
                                    Color32::from_rgb(185, 28, 28),
                                    None,
                                    Color32::WHITE,
                                    96.0,
                                )
                                .clicked()
                                {
                                    stop_and_save = true;
                                }
                                if centered_action_button(
                                    ui,
                                    "Cancel",
                                    Color32::WHITE,
                                    Color32::from_rgb(241, 245, 249),
                                    Some(PANE_BORDER_UNFOCUSED),
                                    TEXT_PRIMARY,
                                    66.0,
                                )
                                .clicked()
                                {
                                    cancel_rec = true;
                                }
                            });
                        });
                    if stop_and_save {
                        self.stop_macro_recording(true);
                    } else if cancel_rec {
                        self.stop_macro_recording(false);
                    }
                    ctx.request_repaint_after(Duration::from_millis(200));
                } else {
                    if toolbar_icon_button(
                        ui,
                        IconKind::RecordLog,
                        "Record New Macro",
                        "Record commands and timing gaps on the currently focused pane",
                        true,
                        false,
                    )
                    .clicked()
                    {
                        self.start_macro_recording();
                    }
                }

                // Inline feedback banner (errors / validation)
                if let Some((msg, is_err)) = &self.macro_feedback {
                    ui.add_space(6.0);
                    let (bg, border, fg) = if *is_err {
                        (
                            ACCENT_RED_SOFT,
                            Color32::from_rgb(252, 165, 165),
                            ACCENT_RED,
                        )
                    } else {
                        (ACCENT_GREEN_SOFT, ACCENT_GREEN, ACCENT_GREEN)
                    };
                    Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(1.0, border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).size(11.5).color(fg));
                        });
                }

                // Section 2: Save newly recorded macro draft
                let mut draft_save_clicked = false;
                let mut draft_discard_clicked = false;
                let mut draft_bind_clicked = false;
                let mut draft_clear_sc = false;

                if let Some(draft) = &mut self.pending_macro_save {
                    ui.add_space(8.0);
                    let total_ms: u64 = draft.steps.iter().map(|s| s.delay_ms).sum();
                    Frame::new()
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.2, ACCENT_BLUE))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Save Recorded Macro")
                                    .strong()
                                    .size(12.5)
                                    .color(ACCENT_BLUE),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} step(s) · {:.2}s total gap",
                                    draft.steps.len(),
                                    total_ms as f64 / 1000.0
                                ))
                                .size(11.0)
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("Name").size(11.5).color(TEXT_SECONDARY));
                            let name_edit = ui.add(
                                egui::TextEdit::singleline(&mut draft.name)
                                    .id(Id::new("macro_draft_name"))
                                    .desired_width(f32::INFINITY)
                                    .hint_text("e.g. Boot Diagnostics"),
                            );
                            if name_edit.has_focus() {
                                any_text_focused = true;
                            }

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Hotkey").size(11.5).color(TEXT_SECONDARY),
                                );
                                let capturing =
                                    self.capturing_shortcut == Some(ShortcutCaptureTarget::Draft);
                                let sc_label = if capturing {
                                    "Press keys... (Esc)".to_string()
                                } else if let Some(sc) = &draft.shortcut {
                                    sc.display_label()
                                } else {
                                    "Bind Key".to_string()
                                };
                                let (bg, hover, border, fg) = if capturing {
                                    (ACCENT_BLUE, ACCENT_BLUE_HOVER, None, Color32::WHITE)
                                } else if draft.shortcut.is_some() {
                                    (
                                        ACCENT_BLUE_SOFT,
                                        Color32::from_rgb(191, 219, 254),
                                        Some(ACCENT_BLUE),
                                        ACCENT_BLUE,
                                    )
                                } else {
                                    (
                                        Color32::from_rgb(248, 250, 252),
                                        Color32::from_rgb(238, 242, 248),
                                        Some(PANE_BORDER_UNFOCUSED),
                                        TEXT_SECONDARY,
                                    )
                                };
                                if centered_action_button(ui, &sc_label, bg, hover, border, fg, 76.0)
                                    .clicked()
                                {
                                    draft_bind_clicked = true;
                                }
                                if draft.shortcut.is_some()
                                    && icon_button(
                                        ui,
                                        IconKind::ClosePane,
                                        "Clear hotkey",
                                        true,
                                    )
                                    .clicked()
                                {
                                    draft_clear_sc = true;
                                }
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if centered_action_button(
                                    ui,
                                    "Save Macro",
                                    ACCENT_BLUE,
                                    ACCENT_BLUE_HOVER,
                                    None,
                                    Color32::WHITE,
                                    88.0,
                                )
                                .clicked()
                                {
                                    draft_save_clicked = true;
                                }
                                if centered_action_button(
                                    ui,
                                    "Discard",
                                    Color32::WHITE,
                                    Color32::from_rgb(241, 245, 249),
                                    Some(PANE_BORDER_UNFOCUSED),
                                    TEXT_PRIMARY,
                                    66.0,
                                )
                                .clicked()
                                {
                                    draft_discard_clicked = true;
                                }
                            });
                        });
                }

                if draft_bind_clicked {
                    if self.capturing_shortcut == Some(ShortcutCaptureTarget::Draft) {
                        self.capturing_shortcut = None;
                    } else {
                        self.capturing_shortcut = Some(ShortcutCaptureTarget::Draft);
                        self.macro_feedback = None;
                    }
                }
                if draft_clear_sc {
                    if let Some(draft) = &mut self.pending_macro_save {
                        draft.shortcut = None;
                    }
                    if self.capturing_shortcut == Some(ShortcutCaptureTarget::Draft) {
                        self.capturing_shortcut = None;
                    }
                }
                if draft_save_clicked {
                    if let Some(draft) = self.pending_macro_save.take() {
                        match self.macro_store.add_macro(
                            draft.name.clone(),
                            draft.shortcut.clone(),
                            draft.steps.clone(),
                        ) {
                            Ok(_) => {
                                self.capturing_shortcut = None;
                                self.macro_feedback = None;
                            }
                            Err(err) => {
                                self.pending_macro_save = Some(draft);
                                self.macro_feedback = Some((err, true));
                            }
                        }
                    }
                } else if draft_discard_clicked {
                    self.pending_macro_save = None;
                    if self.capturing_shortcut == Some(ShortcutCaptureTarget::Draft) {
                        self.capturing_shortcut = None;
                    }
                    self.macro_feedback = None;
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // Section 3: Saved macros list
                if self.macro_store.macros.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(20.0);
                        ui.label(
                            RichText::new("No Saved Macros")
                                .strong()
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Click \"Record New Macro\", type commands in the terminal, then save and bind a hotkey.",
                            )
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                    });
                } else {
                    let macro_ids: Vec<u64> = self.macro_store.macros.iter().map(|m| m.id).collect();
                    let mut to_delete: Option<u64> = None;
                    let mut to_clear_shortcut: Option<u64> = None;
                    let mut delay_updates: Vec<(u64, usize, u64)> = Vec::new();
                    let mut commit_rename: Option<(u64, String)> = None;
                    let mut cancel_rename = false;

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for id in macro_ids {
                                let Some(m) = self.macro_store.find(id).cloned() else {
                                    continue;
                                };
                                let is_playing_here = self
                                    .playbacks
                                    .get(&focused_pane)
                                    .is_some_and(|pb| pb.macro_id() == id);
                                let is_expanded = self.expanded_macros.contains(&id);
                                let is_capturing_this =
                                    self.capturing_shortcut == Some(ShortcutCaptureTarget::Saved(id));

                                Frame::new()
                                    .fill(Color32::WHITE)
                                    .stroke(Stroke::new(
                                        1.0,
                                        if is_playing_here || is_capturing_this {
                                            ACCENT_BLUE
                                        } else {
                                            PANE_BORDER_UNFOCUSED
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        // Row 1: Macro name (or inline rename) + Play/Stop + Rename + Delete
                                        ui.horizontal(|ui| {
                                            let editing_this = self
                                                .editing_macro_name
                                                .as_ref()
                                                .is_some_and(|(eid, _)| *eid == id);

                                            if editing_this {
                                                if let Some((_, ref mut buf)) =
                                                    self.editing_macro_name
                                                {
                                                    let resp = ui.add(
                                                        egui::TextEdit::singleline(buf)
                                                            .id(Id::new("macro_rename_input"))
                                                            .desired_width(120.0),
                                                    );
                                                    if resp.has_focus() {
                                                        any_text_focused = true;
                                                    }
                                                    if resp.lost_focus()
                                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                                    {
                                                        commit_rename = Some((id, buf.clone()));
                                                    } else if ui
                                                        .input(|i| i.key_pressed(Key::Escape))
                                                    {
                                                        cancel_rename = true;
                                                    }
                                                    if ui.small_button("OK").clicked() {
                                                        commit_rename = Some((id, buf.clone()));
                                                    }
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new(&m.name)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(TEXT_PRIMARY),
                                                );
                                            }

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 2.0;
                                                    if icon_button(
                                                        ui,
                                                        IconKind::Trash,
                                                        "Delete Macro",
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        to_delete = Some(id);
                                                    }
                                                    if !editing_this
                                                        && icon_button(
                                                            ui,
                                                            IconKind::Edit,
                                                            "Rename Macro",
                                                            false,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.editing_macro_name =
                                                            Some((id, m.name.clone()));
                                                    }
                                                    if is_playing_here {
                                                        if toggle_icon_button(
                                                            ui,
                                                            IconKind::Stop,
                                                            "Stop Macro",
                                                            true,
                                                            ACCENT_RED,
                                                            ACCENT_RED_SOFT,
                                                            Color32::from_rgb(252, 165, 165),
                                                        )
                                                        .clicked()
                                                        {
                                                            actions.push(
                                                                PendingAction::StopMacroPlayback(
                                                                    focused_pane,
                                                                ),
                                                            );
                                                        }
                                                    } else if toggle_icon_button(
                                                        ui,
                                                        IconKind::Play,
                                                        "Run Macro on Active Pane",
                                                        true,
                                                        ACCENT_GREEN,
                                                        ACCENT_GREEN_SOFT,
                                                        Color32::from_rgb(134, 239, 172),
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.push(PendingAction::RunMacro {
                                                            macro_id: id,
                                                            target: focused_pane,
                                                        });
                                                    }
                                                },
                                            );
                                        });

                                        ui.add_space(4.0);

                                        // Row 2: Hotkey binding pill + expandable steps summary
                                        ui.horizontal(|ui| {
                                            let sc_label = if is_capturing_this {
                                                "Press keys...".to_string()
                                            } else if let Some(sc) = &m.shortcut {
                                                sc.display_label()
                                            } else {
                                                "Bind Key".to_string()
                                            };
                                            let (bg, hover, border, fg) = if is_capturing_this {
                                                (ACCENT_BLUE, ACCENT_BLUE_HOVER, None, Color32::WHITE)
                                            } else if m.shortcut.is_some() {
                                                (
                                                    ACCENT_BLUE_SOFT,
                                                    Color32::from_rgb(191, 219, 254),
                                                    Some(ACCENT_BLUE),
                                                    ACCENT_BLUE,
                                                )
                                            } else {
                                                (
                                                    Color32::from_rgb(248, 250, 252),
                                                    Color32::from_rgb(238, 242, 248),
                                                    Some(PANE_BORDER_UNFOCUSED),
                                                    TEXT_SECONDARY,
                                                )
                                            };
                                            if centered_action_button(
                                                ui,
                                                &sc_label,
                                                bg,
                                                hover,
                                                border,
                                                fg,
                                                68.0,
                                            )
                                            .on_hover_text(
                                                "Click to bind a shortcut (F1-F12, Alt/Opt+Key, Cmd+Key, or Ctrl+Shift+Key)",
                                            )
                                            .clicked()
                                            {
                                                if is_capturing_this {
                                                    self.capturing_shortcut = None;
                                                } else {
                                                    self.capturing_shortcut =
                                                        Some(ShortcutCaptureTarget::Saved(id));
                                                    self.macro_feedback = None;
                                                }
                                            }
                                            if m.shortcut.is_some()
                                                && icon_button(
                                                    ui,
                                                    IconKind::ClosePane,
                                                    "Clear hotkey binding",
                                                    true,
                                                )
                                                .clicked()
                                            {
                                                to_clear_shortcut = Some(id);
                                            }

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let summary = format!(
                                                        "{} {} · {:.1}s",
                                                        if is_expanded { "v" } else { ">" },
                                                        format!("{} steps", m.steps.len()),
                                                        m.total_delay_ms() as f64 / 1000.0
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new(summary)
                                                                    .size(11.0)
                                                                    .color(TEXT_MUTED),
                                                            )
                                                            .frame(false),
                                                        )
                                                        .on_hover_text("Toggle steps & timing gaps")
                                                        .clicked()
                                                    {
                                                        if is_expanded {
                                                            self.expanded_macros.remove(&id);
                                                        } else {
                                                            self.expanded_macros.insert(id);
                                                        }
                                                    }
                                                },
                                            );
                                        });

                                        // Expanded step list with editable inter-command delays
                                        if is_expanded {
                                            ui.add_space(4.0);
                                            ui.separator();
                                            ui.add_space(3.0);
                                            for (idx, step) in m.steps.iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("#{}", idx + 1))
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(TEXT_MUTED),
                                                    );
                                                    let mut delay = step.delay_ms;
                                                    let dv = ui.add(
                                                        egui::DragValue::new(&mut delay)
                                                            .range(0..=60_000)
                                                            .speed(10)
                                                            .suffix(" ms"),
                                                    );
                                                    if dv.has_focus() {
                                                        any_text_focused = true;
                                                    }
                                                    if dv.changed() {
                                                        delay_updates.push((id, idx, delay));
                                                    }
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&step.display)
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(TEXT_PRIMARY),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                            }
                                        }
                                    });
                                ui.add_space(6.0);
                            }
                        });

                    if let Some((rid, new_name)) = commit_rename {
                        match self.macro_store.rename_macro(rid, &new_name) {
                            Ok(()) => {
                                self.editing_macro_name = None;
                                self.macro_feedback = None;
                            }
                            Err(err) => {
                                self.macro_feedback = Some((err, true));
                            }
                        }
                    } else if cancel_rename {
                        self.editing_macro_name = None;
                    }
                    if let Some(cid) = to_clear_shortcut {
                        let _ = self.macro_store.set_shortcut(cid, None);
                    }
                    for (mid, sidx, delay) in delay_updates {
                        self.macro_store.update_step_delay(mid, sidx, delay);
                    }
                    if let Some(did) = to_delete {
                        self.macro_store.delete_macro(did);
                        self.expanded_macros.remove(&did);
                        if self.capturing_shortcut == Some(ShortcutCaptureTarget::Saved(did)) {
                            self.capturing_shortcut = None;
                        }
                        self.playbacks.retain(|_, pb| pb.macro_id() != did);
                    }
                }
            });

        self.macro_panel_text_focused = any_text_focused;
    }
}

impl eframe::App for SerialConsoleApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(ports) = self.port_scanner.poll_latest() {
            self.available_ports = ports;
        }

        for pane in self.panes.values_mut() {
            pane.poll_serial_events();
        }

        self.tick_macro_playbacks(ctx);

        // Handle interactive shortcut binding capture before any terminal or global shortcuts.
        let capturing_hotkey = self.handle_shortcut_capture(ctx);

        // Ensure clicking non-text buttons never traps Tab/Arrow focus away from the active terminal.
        let focused_canvas = terminal_canvas_id(self.focused_pane);
        let baud_edit_ids: Vec<Id> = self
            .panes
            .keys()
            .map(|&pid| Id::new(("baud_edit", pid)))
            .collect();
        let macro_text_ids = [Id::new("macro_draft_name"), Id::new("macro_rename_input")];
        let mut need_focus_repaint = false;
        ctx.memory_mut(|m| {
            let focused_is_text = m.focused().is_some_and(|id| {
                baud_edit_ids.contains(&id) || macro_text_ids.contains(&id)
            });
            if !capturing_hotkey
                && !self.macro_panel_text_focused
                && !m.any_popup_open()
                && !focused_is_text
            {
                if m.focused() != Some(focused_canvas) {
                    m.request_focus(focused_canvas);
                    need_focus_repaint = true;
                }
                m.set_focus_lock_filter(focused_canvas, TERMINAL_EVENT_FILTER);
            }
        });
        if need_focus_repaint {
            ctx.request_repaint();
        }

        let mut actions = Vec::new();
        if !capturing_hotkey {
            self.handle_global_shortcuts(ctx, &mut actions);
        }
        self.render_top_toolbar(ctx, &mut actions);
        self.render_macro_panel(ctx, &mut actions);

        let occupied_ports: Vec<(PaneId, String)> = self
            .panes
            .values()
            .filter_map(|p| {
                if p.state.is_active() {
                    p.active_port().map(|name| (p.id, name.to_string()))
                } else {
                    None
                }
            })
            .collect();

        let total_panes = self.panes.len();
        let focused_pane = self.focused_pane;
        let font_size = self.font_size;
        let suppress_terminal_keys = capturing_hotkey || self.macro_panel_text_focused;

        egui::CentralPanel::default()
            .frame(Frame::new().fill(APP_CANVAS_BG).inner_margin(Margin::same(8)))
            .show(ctx, |ui| {
                let bounds = ui.available_rect_before_wrap();
                self.last_workspace_rect = bounds;
                Self::render_split_node(
                    &mut self.root,
                    bounds,
                    ui,
                    &mut self.panes,
                    &mut self.macro_recorder,
                    &self.available_ports,
                    &occupied_ports,
                    focused_pane,
                    total_panes,
                    font_size,
                    suppress_terminal_keys,
                    &mut actions,
                );
            });

        self.apply_actions(ctx, actions);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_pane(
    ui: &mut egui::Ui,
    bounds: Rect,
    pane: &mut TerminalPane,
    macro_recorder: &mut Option<MacroRecorder>,
    available_ports: &[AvailablePort],
    occupied_ports: &[(PaneId, String)],
    is_focused: bool,
    can_close: bool,
    font_size: f32,
    suppress_terminal_keys: bool,
    actions: &mut Vec<PendingAction>,
) {
    let header_height = 38.0;
    let card_radius = CornerRadius::same(PANE_RADIUS);
    let top_radius = CornerRadius {
        nw: PANE_RADIUS,
        ne: PANE_RADIUS,
        sw: 0,
        se: 0,
    };

    // Card background
    ui.painter().rect_filled(bounds, card_radius, PANE_CARD_BG);

    let header_rect = Rect::from_min_max(
        bounds.min,
        Pos2::new(bounds.max.x, (bounds.min.y + header_height).min(bounds.max.y)),
    );
    let canvas_rect = Rect::from_min_max(
        Pos2::new(bounds.min.x + 1.0, header_rect.max.y),
        Pos2::new(
            (bounds.max.x - 1.0).max(bounds.min.x + 1.0),
            (bounds.max.y - 2.0).max(header_rect.max.y),
        ),
    );

    // Header surface + subtle focused top accent bar
    let header_bg = if is_focused {
        PANE_HEADER_FOCUSED_BG
    } else {
        PANE_HEADER_BG
    };
    ui.painter().rect_filled(header_rect, top_radius, header_bg);
    if is_focused {
        let accent_bar = Rect::from_min_max(
            Pos2::new(bounds.min.x + 4.0, bounds.min.y),
            Pos2::new((bounds.max.x - 4.0).max(bounds.min.x + 4.0), bounds.min.y + 2.5),
        );
        ui.painter()
            .rect_filled(accent_bar, CornerRadius::same(1), ACCENT_BLUE);
    }
    ui.painter().line_segment(
        [
            Pos2::new(header_rect.min.x, header_rect.max.y),
            Pos2::new(header_rect.max.x, header_rect.max.y),
        ],
        Stroke::new(1.0, PANE_HEADER_DIVIDER),
    );

    // Reserve dedicated right strip so log, clear, split, and close icon buttons NEVER clip
    let right_btn_count: f32 = if can_close { 6.0 } else { 5.0 };
    let right_strip_width =
        (right_btn_count * 26.0 + 10.0).min((header_rect.width() * 0.52).max(56.0));
    let right_rect = Rect::from_min_max(
        Pos2::new(
            (header_rect.max.x - right_strip_width - 6.0).max(header_rect.min.x),
            header_rect.min.y + 2.0,
        ),
        Pos2::new(header_rect.max.x - 6.0, header_rect.max.y - 2.0),
    );
    let left_rect = Rect::from_min_max(
        Pos2::new(header_rect.min.x + 8.0, header_rect.min.y + 2.0),
        Pos2::new(
            (right_rect.min.x - 6.0).max(header_rect.min.x + 8.0),
            header_rect.max.y - 2.0,
        ),
    );

    // Render right-aligned pane action icons first (Record, Save Log, Clear, Split H, Split V, Close)
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right_ui.spacing_mut().item_spacing.x = 2.0;

    if can_close
        && icon_button(&mut right_ui, IconKind::ClosePane, close_pane_hint(), true).clicked()
    {
        actions.push(PendingAction::Close(pane.id));
    }
    if icon_button(&mut right_ui, IconKind::SplitVertical, "Split Down", false).clicked() {
        actions.push(PendingAction::Split {
            target: pane.id,
            direction: SplitDirection::Vertical,
        });
    }
    if icon_button(&mut right_ui, IconKind::SplitHorizontal, "Split Right", false).clicked() {
        actions.push(PendingAction::Split {
            target: pane.id,
            direction: SplitDirection::Horizontal,
        });
    }
    if icon_button(&mut right_ui, IconKind::Clear, "Clear Terminal", false).clicked() {
        actions.push(PendingAction::Clear(pane.id));
    }
    if icon_button(
        &mut right_ui,
        IconKind::SaveLog,
        save_log_hint(),
        false,
    )
    .clicked()
    {
        actions.push(PendingAction::SaveLog(pane.id));
    }
    let rec_tooltip = if let Some(rec) = &pane.recorder {
        format!(
            "Stop Live Log\n{} ({})",
            rec.path().display(),
            format_bytes(rec.bytes_written())
        )
    } else {
        "Start Live Log Recording...".to_string()
    };
    if toggle_icon_button(
        &mut right_ui,
        IconKind::RecordLog,
        &rec_tooltip,
        pane.is_recording(),
        ACCENT_RED,
        ACCENT_RED_SOFT,
        Color32::from_rgb(252, 165, 165),
    )
    .clicked()
    {
        actions.push(PendingAction::ToggleRecord(pane.id));
    }

    // Render left-aligned serial connection controls
    let mut header_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    header_ui.set_clip_rect(left_rect);
    header_ui.spacing_mut().item_spacing.x = 5.0;

    // Status LED dot
    let (dot_color, dot_ring, status_tip) = match &pane.state {
        ConnectionState::Connected => (
            ACCENT_GREEN,
            ACCENT_GREEN_SOFT,
            format!(
                "Connected: {} @ {} ({})",
                pane.config.port_name,
                pane.config.baud_rate,
                pane.config.framing_summary()
            ),
        ),
        ConnectionState::Reconnecting { reason, attempts } => (
            ACCENT_AMBER,
            ACCENT_AMBER_SOFT,
            format!("Reconnecting (attempt {attempts}): {reason}"),
        ),
        ConnectionState::Error(err) => (
            ACCENT_RED,
            ACCENT_RED_SOFT,
            format!("Connection error: {err}"),
        ),
        ConnectionState::Disconnected => (
            Color32::from_rgb(148, 163, 184),
            Color32::from_rgb(226, 232, 240),
            "Disconnected".to_string(),
        ),
    };
    let (dot_rect, dot_resp) = header_ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
    header_ui
        .painter()
        .circle_filled(dot_rect.center(), 6.5, dot_ring);
    header_ui
        .painter()
        .circle_filled(dot_rect.center(), 3.6, dot_color);
    dot_resp.on_hover_text(status_tip);

    // Adaptive width for serial port dropdown when panes get narrow
    let port_combo_width = (left_rect.width() - 228.0).clamp(84.0, 160.0);
    let port_disabled = pane.state.is_active();
    let selected_port_label = if pane.config.port_name.is_empty() {
        "Select Port".to_string()
    } else {
        short_port_name(&pane.config.port_name).to_string()
    };

    header_ui.add_enabled_ui(!port_disabled, |ui| {
        egui::ComboBox::from_id_salt(("port_combo", pane.id))
            .width(port_combo_width)
            .selected_text(RichText::new(selected_port_label).monospace().size(12.0))
            .show_ui(ui, |ui| {
                if available_ports.is_empty() {
                    ui.label(RichText::new("No serial ports found").color(TEXT_MUTED));
                } else {
                    for port in available_ports {
                        let used_by_other = occupied_ports
                            .iter()
                            .any(|(pid, name)| *pid != pane.id && name == &port.name);
                        let label = if used_by_other {
                            format!("[In Use] {}", port.display_label())
                        } else {
                            port.display_label()
                        };
                        let resp = ui.add_enabled(
                            !used_by_other,
                            egui::SelectableLabel::new(
                                pane.config.port_name == port.name,
                                RichText::new(label).monospace().size(12.0),
                            ),
                        );
                        if resp.clicked() {
                            pane.config.port_name = port.name.clone();
                        }
                    }
                }
            });
    });

    // Baud rate input + quick preset picker
    header_ui.add_enabled_ui(!port_disabled, |ui| {
        let baud_edit = ui.add(
            egui::TextEdit::singleline(&mut pane.baud_text)
                .id(Id::new(("baud_edit", pane.id)))
                .desired_width(58.0)
                .font(FontId::monospace(12.0))
                .vertical_align(Align::Center)
                .hint_text("115200"),
        );
        if baud_edit.changed() {
            pane.baud_text.retain(|c| c.is_ascii_digit());
            if let Ok(v) = pane.baud_text.parse::<u32>() {
                if v > 0 {
                    pane.config.baud_rate = v;
                }
            }
        }
        egui::ComboBox::from_id_salt(("baud_preset", pane.id))
            .width(18.0)
            .selected_text("")
            .show_ui(ui, |ui| {
                for &rate in STANDARD_BAUD_RATES {
                    if ui
                        .selectable_label(
                            pane.config.baud_rate == rate,
                            RichText::new(rate.to_string()).monospace().size(12.0),
                        )
                        .clicked()
                    {
                        pane.config.baud_rate = rate;
                        pane.baud_text = rate.to_string();
                    }
                }
            });
    });

    // Connect / Disconnect pill button (optically centered text)
    match &pane.state {
        ConnectionState::Connected => {
            if centered_action_button(
                &mut header_ui,
                "Disconnect",
                ACCENT_RED_SOFT,
                Color32::from_rgb(254, 202, 202),
                Some(Color32::from_rgb(252, 165, 165)),
                ACCENT_RED,
                74.0,
            )
            .clicked()
            {
                actions.push(PendingAction::Disconnect(pane.id));
            }
        }
        ConnectionState::Reconnecting { .. } => {
            if centered_action_button(
                &mut header_ui,
                "Stop",
                ACCENT_AMBER_SOFT,
                Color32::from_rgb(253, 230, 138),
                Some(Color32::from_rgb(252, 211, 77)),
                ACCENT_AMBER,
                56.0,
            )
            .on_hover_text("Stop auto-reconnecting")
            .clicked()
            {
                actions.push(PendingAction::Disconnect(pane.id));
            }
        }
        ConnectionState::Disconnected | ConnectionState::Error(_) => {
            if centered_action_button(
                &mut header_ui,
                "Connect",
                ACCENT_BLUE,
                ACCENT_BLUE_HOVER,
                None,
                Color32::WHITE,
                68.0,
            )
            .clicked()
            {
                actions.push(PendingAction::Focus(pane.id));
                actions.push(PendingAction::Connect(pane.id));
            }
        }
    }

    // Settings popover button (crisp vector sliders icon)
    let settings_popup_id = Id::new(("pane_settings_popup", pane.id));
    let settings_btn = icon_button(
        &mut header_ui,
        IconKind::Settings,
        "Serial & Terminal Settings (8N1, Flow Control, Reconnect, Local Echo)",
        false,
    );
    if settings_btn.clicked() {
        header_ui.memory_mut(|m| m.toggle_popup(settings_popup_id));
    }

    let mut need_reconnect = false;
    egui::popup_below_widget(
        &header_ui,
        settings_popup_id,
        &settings_btn,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(248.0);
            ui.label(
                RichText::new("Serial & Terminal Settings")
                    .strong()
                    .size(13.0)
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(2.0);
            ui.separator();
            ui.add_space(2.0);

            let mut serial_param_changed = false;
            egui::Grid::new(("settings_grid", pane.id))
                .num_columns(2)
                .spacing([14.0, 8.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Data Bits").color(TEXT_SECONDARY));
                    egui::ComboBox::from_id_salt(("data_bits", pane.id))
                        .selected_text(pane.config.data_bits.label())
                        .show_ui(ui, |ui| {
                            for &choice in DataBitsChoice::ALL {
                                if ui
                                    .selectable_value(
                                        &mut pane.config.data_bits,
                                        choice,
                                        choice.label(),
                                    )
                                    .changed()
                                {
                                    serial_param_changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label(RichText::new("Parity").color(TEXT_SECONDARY));
                    egui::ComboBox::from_id_salt(("parity", pane.id))
                        .selected_text(pane.config.parity.label())
                        .show_ui(ui, |ui| {
                            for &choice in ParityChoice::ALL {
                                if ui
                                    .selectable_value(
                                        &mut pane.config.parity,
                                        choice,
                                        choice.label(),
                                    )
                                    .changed()
                                {
                                    serial_param_changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label(RichText::new("Stop Bits").color(TEXT_SECONDARY));
                    egui::ComboBox::from_id_salt(("stop_bits", pane.id))
                        .selected_text(pane.config.stop_bits.label())
                        .show_ui(ui, |ui| {
                            for &choice in StopBitsChoice::ALL {
                                if ui
                                    .selectable_value(
                                        &mut pane.config.stop_bits,
                                        choice,
                                        choice.label(),
                                    )
                                    .changed()
                                {
                                    serial_param_changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label(RichText::new("Flow Control").color(TEXT_SECONDARY));
                    egui::ComboBox::from_id_salt(("flow_ctrl", pane.id))
                        .selected_text(pane.config.flow_control.label())
                        .show_ui(ui, |ui| {
                            for &choice in FlowControlChoice::ALL {
                                if ui
                                    .selectable_value(
                                        &mut pane.config.flow_control,
                                        choice,
                                        choice.label(),
                                    )
                                    .changed()
                                {
                                    serial_param_changed = true;
                                }
                            }
                        });
                    ui.end_row();

                    ui.label(RichText::new("Enter Sends").color(TEXT_SECONDARY));
                    egui::ComboBox::from_id_salt(("line_end", pane.id))
                        .selected_text(pane.config.line_ending.label())
                        .show_ui(ui, |ui| {
                            for &choice in LineEnding::ALL {
                                ui.selectable_value(
                                    &mut pane.config.line_ending,
                                    choice,
                                    choice.label(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label(RichText::new("Scrollback").color(TEXT_SECONDARY));
                    let current_limit = pane.terminal.scrollback_limit();
                    let current_label = SCROLLBACK_PRESETS
                        .iter()
                        .find(|&&(v, _)| v == current_limit)
                        .map(|&(_, l)| l.to_string())
                        .unwrap_or_else(|| format!("{current_limit} lines"));
                    egui::ComboBox::from_id_salt(("scrollback_limit", pane.id))
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for &(limit, label) in SCROLLBACK_PRESETS {
                                if ui
                                    .selectable_label(current_limit == limit, label)
                                    .clicked()
                                {
                                    pane.terminal.set_scrollback_limit(limit);
                                }
                            }
                        });
                    ui.end_row();
                });

            ui.label(
                RichText::new(format!(
                    "Buffered: {} / {} lines",
                    pane.terminal.history_len(),
                    pane.terminal.scrollback_limit()
                ))
                .size(11.0)
                .color(TEXT_MUTED),
            );
            if let Some(rec) = &pane.recorder {
                let file_name = rec
                    .path()
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| rec.path().display().to_string());
                ui.label(
                    RichText::new(format!(
                        "Recording: {file_name} ({})",
                        format_bytes(rec.bytes_written())
                    ))
                    .size(11.0)
                    .color(ACCENT_RED),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (rec_label, rec_bg, rec_hover, rec_border, rec_fg) = if pane.is_recording() {
                    (
                        "Stop Live Log",
                        ACCENT_RED_SOFT,
                        Color32::from_rgb(254, 202, 202),
                        Some(Color32::from_rgb(252, 165, 165)),
                        ACCENT_RED,
                    )
                } else {
                    (
                        "Start Live Log...",
                        Color32::WHITE,
                        Color32::from_rgb(241, 245, 249),
                        Some(PANE_BORDER_UNFOCUSED),
                        TEXT_PRIMARY,
                    )
                };
                if centered_action_button(ui, rec_label, rec_bg, rec_hover, rec_border, rec_fg, 108.0)
                    .clicked()
                {
                    actions.push(PendingAction::ToggleRecord(pane.id));
                }
                if centered_action_button(
                    ui,
                    "Save Log...",
                    Color32::WHITE,
                    Color32::from_rgb(241, 245, 249),
                    Some(PANE_BORDER_UNFOCUSED),
                    TEXT_PRIMARY,
                    90.0,
                )
                .clicked()
                {
                    actions.push(PendingAction::SaveLog(pane.id));
                }
            });

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
            if ui
                .checkbox(&mut pane.config.auto_reconnect, "Auto-Reconnect")
                .changed()
            {
                serial_param_changed = true;
            }
            ui.checkbox(&mut pane.config.local_echo, "Local Echo");

            if serial_param_changed && pane.state.is_active() {
                need_reconnect = true;
            }
            if pane.state.is_active() {
                ui.add_space(6.0);
                if centered_action_button(
                    ui,
                    "Apply & Reconnect",
                    ACCENT_BLUE_SOFT,
                    Color32::from_rgb(191, 219, 254),
                    Some(ACCENT_BLUE),
                    ACCENT_BLUE,
                    140.0,
                )
                .clicked()
                {
                    need_reconnect = true;
                }
            }
        },
    );
    if need_reconnect {
        actions.push(PendingAction::Connect(pane.id));
    }

    if let Some(rec) = &pane.recorder {
        let tip = format!(
            "Live logging to {} ({})\nClick to stop",
            rec.path().display(),
            format_bytes(rec.bytes_written())
        );
        if clickable_pill_badge(
            &mut header_ui,
            "REC",
            ACCENT_RED_SOFT,
            Color32::from_rgb(252, 165, 165),
            ACCENT_RED,
            &tip,
        )
        .clicked()
        {
            actions.push(PendingAction::ToggleRecord(pane.id));
        }
    }

    if pane.config.local_echo {
        pill_badge(&mut header_ui, "ECHO", ACCENT_BLUE_SOFT, ACCENT_BLUE);
    }

    // Terminal canvas
    if canvas_rect.height() > 4.0 && canvas_rect.width() > 4.0 {
        let is_connected = pane.is_connected();
        let is_recording = pane.is_recording();
        let line_ending = pane.config.line_ending;
        let local_echo = pane.config.local_echo;
        let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));
        let out = show_terminal_canvas(
            &mut canvas_ui,
            pane.id,
            &mut pane.terminal,
            is_focused && !suppress_terminal_keys,
            is_connected,
            is_recording,
            can_close,
            font_size,
            line_ending,
            local_echo,
        );

        if out.clicked {
            actions.push(PendingAction::Focus(pane.id));
        }
        if !out.tx_bytes.is_empty() || !out.local_echo_bytes.is_empty() {
            if !out.tx_bytes.is_empty() {
                if let Some(rec) = macro_recorder.as_mut() {
                    if rec.target_pane() == pane.id {
                        rec.record_tx(&out.tx_bytes);
                    }
                }
            }
            pane.send_bytes(out.tx_bytes, out.local_echo_bytes);
        }
        if let Some(copy_text) = out.copy_text {
            actions.push(PendingAction::Copy(copy_text));
        }
        if out.request_paste {
            actions.push(PendingAction::Paste(pane.id));
        }
        if out.request_clear {
            actions.push(PendingAction::Clear(pane.id));
        }
        if out.request_toggle_record {
            actions.push(PendingAction::ToggleRecord(pane.id));
        }
        if out.request_save_log {
            actions.push(PendingAction::SaveLog(pane.id));
        }
        if let Some(dir) = out.request_split {
            actions.push(PendingAction::Split {
                target: pane.id,
                direction: dir,
            });
        }
        if out.request_close {
            actions.push(PendingAction::Close(pane.id));
        }
        if out.request_single_pane {
            actions.push(PendingAction::SinglePane(pane.id));
        }
    }

    // Card outer border
    let border_stroke = if is_focused {
        Stroke::new(1.5, PANE_BORDER_FOCUSED)
    } else {
        Stroke::new(1.0, PANE_BORDER_UNFOCUSED)
    };
    ui.painter()
        .rect_stroke(bounds, card_radius, border_stroke, StrokeKind::Inside);
}

fn short_port_name(port: &str) -> &str {
    port.strip_prefix("/dev/cu.")
        .or_else(|| port.strip_prefix("/dev/tty."))
        .or_else(|| port.strip_prefix("/dev/"))
        .unwrap_or(port)
}

fn format_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n}B")
    } else if n < 1024 * 1024 {
        format!("{:.1}KB", n as f64 / 1024.0)
    } else {
        format!("{:.2}MB", n as f64 / (1024.0 * 1024.0))
    }
}

fn primary_cmd_modifier() -> Modifiers {
    Modifiers {
        mac_cmd: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        command: true,
        alt: false,
        shift: false,
    }
}

fn is_split_horizontal_shortcut(input: &mut egui::InputState) -> bool {
    #[cfg(target_os = "macos")]
    {
        input.consume_key(Modifiers::MAC_CMD, Key::D)
    }
    #[cfg(not(target_os = "macos"))]
    {
        input.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::D,
        )
    }
}

fn is_split_vertical_shortcut(input: &mut egui::InputState) -> bool {
    #[cfg(target_os = "macos")]
    {
        input.consume_key(
            Modifiers {
                mac_cmd: true,
                command: true,
                shift: true,
                ..Default::default()
            },
            Key::D,
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        input.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::E,
        )
    }
}

fn is_close_pane_shortcut(input: &mut egui::InputState) -> bool {
    #[cfg(target_os = "macos")]
    {
        input.consume_key(Modifiers::MAC_CMD, Key::W)
    }
    #[cfg(not(target_os = "macos"))]
    {
        input.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::W,
        )
    }
}

fn is_clear_pane_shortcut(input: &mut egui::InputState) -> bool {
    #[cfg(target_os = "macos")]
    {
        input.consume_key(Modifiers::MAC_CMD, Key::K)
    }
    #[cfg(not(target_os = "macos"))]
    {
        input.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::K,
        )
    }
}

fn is_save_log_shortcut(input: &mut egui::InputState) -> bool {
    #[cfg(target_os = "macos")]
    {
        input.consume_key(Modifiers::MAC_CMD, Key::S)
    }
    #[cfg(not(target_os = "macos"))]
    {
        input.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::S,
        )
    }
}

fn save_log_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Save Existing Log... (Cmd+S)"
    } else {
        "Save Existing Log... (Ctrl+Shift+S)"
    }
}

fn split_h_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Split Right (Cmd+D)"
    } else {
        "Split Right (Ctrl+Shift+D)"
    }
}

fn split_v_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Split Down (Cmd+Shift+D)"
    } else {
        "Split Down (Ctrl+Shift+E)"
    }
}

fn close_pane_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Close Active Pane (Cmd+W)"
    } else {
        "Close Active Pane (Ctrl+Shift+W)"
    }
}

fn shortcuts_help_text() -> &'static str {
    if cfg!(target_os = "macos") {
        "Shortcuts (macOS):\n\
         • Cmd+D : Split Right\n\
         • Cmd+Shift+D : Split Down\n\
         • Cmd+W : Close Active Pane\n\
         • Cmd+K : Clear Terminal\n\
         • Cmd+S : Save Existing Log\n\
         • Cmd+Option+Arrows : Move Focus Between Panes\n\
         • Cmd+C / Cmd+V : Copy / Paste\n\
         • Ctrl+C : Send Interrupt (SIGINT)\n\
         • Cmd+= / Cmd+- / Cmd+0 : Zoom Font Size\n\
         • Wheel / Shift+PgUp/PgDn / Home/End : Scroll History"
    } else {
        "Shortcuts (Windows / Linux):\n\
         • Ctrl+Shift+D : Split Right\n\
         • Ctrl+Shift+E : Split Down\n\
         • Ctrl+Shift+W : Close Active Pane\n\
         • Ctrl+Shift+K : Clear Terminal\n\
         • Ctrl+Shift+S : Save Existing Log\n\
         • Ctrl+Alt+Arrows : Move Focus Between Panes\n\
         • Ctrl+Shift+C / V : Copy / Paste\n\
         • Ctrl+C : Copy Selection, or Send SIGINT\n\
         • Ctrl+= / Ctrl+- / Ctrl+0 : Zoom Font Size\n\
         • Wheel / Shift+PgUp/PgDn / Home/End : Scroll History"
    }
}
