use iced::{
    clipboard, keyboard,
    widget::{button, column, container, image, mouse_area, row, rule, scrollable, stack, text},
    ContentFit, Element, Length, Subscription, Task,
};
use rand::Rng;
use std::io::Write;
use std::sync::{Arc, Mutex};

// ── Layout & style constants ─────────────────────────────────────────────────

pub const INITIAL_SLOTS: usize = 2;
const VT_COLS: u16 = 120;
const VT_ROWS: u16 = 24;
const VT_SCROLLBACK: usize = 1000;

// Font sizes (pixels).
const FONT_TITLE: f32 = 24.0;
const FONT_BODY: f32 = 13.0;
const FONT_SMALL: f32 = 12.0;
const FONT_TINY: f32 = 11.0;

// Spacing & layout (pixels).
const SPACING_TIGHT: f32 = 4.0;
const SPACING_NORMAL: f32 = 8.0;
const SPACING_WIDE: f32 = 12.0;
// Map panel layout (proportional).
const MAP_PANEL_PORTION: u16 = 2;  // FillPortion(2) of 5 => ~40%
const CHAT_PANEL_PORTION: u16 = 3; // FillPortion(3) of 5 => ~60%

// Tier tint colours (RGB multipliers applied to base sprite at load time).
const TINT_OPUS: [f32; 3] = [1.0, 0.55, 0.55];   // red
const TINT_SONNET: [f32; 3] = [1.0, 1.0, 0.55];   // yellow
const TINT_HAIKU: [f32; 3] = [0.55, 1.0, 0.55];   // green

// Unit isometric sprite layout.
const UNIT_SPRITE_SIZE_SONNET: f32 = 55.0;   // Sonnet (villager)
const UNIT_SPRITE_SPACING: f32 = 10.0;       // tighter spacing for smaller units
const BUILDING_SPRITE_SIZE: f32 = 154.0;     // ~1.2× original unit size
const BUILDING_UNIT_GAP: f32 = 4.0;          // gap between building and unit row
const MAX_UNITS_PER_ROW: usize = 6;
const PRODUCTION_ICON_SIZE: f32 = 48.0;
const UNIT_SELECTED_BORDER: f32 = 3.0;
const UNIT_UNSELECTED_BORDER: f32 = 1.0;
const KILL_ICON_SIZE: f32 = 24.0;
const TAB_ICON_SIZE: f32 = 16.0;
const GLOBAL_PADDING: f32 = 16.0;
const RULE_THICKNESS: f32 = 1.0;

// Top resource bar.
const TOPBAR_ICON_SIZE: f32 = 20.0;
const FONT_TOPBAR: f32 = 14.0;

// Button style.
const BORDER_RADIUS: f32 = 4.0;
const BORDER_WIDTH: f32 = 1.0;
const HOVER_ALPHA: f32 = 0.15;
const DISABLED_ALPHA: f32 = 0.3;
const KILL_BUTTON_COLOR: iced::Color = iced::Color::from_rgb(0.8, 0.15, 0.15);

// Channel buffer size for output streaming.
const STREAM_BUFFER: usize = 32;

// Bracketed paste mode escape sequences (DEC private mode 2004).
// A proper terminal emulator wraps pasted text in these markers so the child
// can distinguish paste from typed input.  An *empty* bracketed paste (start
// immediately followed by end) acts as a paste trigger for programs like
// Claude Code that also check the system clipboard for non-text data (images).
const BRACKETED_PASTE_START: &str = "\x1b[200~";
const BRACKETED_PASTE_END: &str = "\x1b[201~";

// Status block detection: max lines that can be a status bar.
const MAX_STATUS_LINES: usize = 3;

// Permission mode badge.
const MODE_BADGE_FONT: f32 = 12.0;
const MODE_BADGE_PADDING: f32 = 4.0;
const MODE_BADGE_RADIUS: f32 = 4.0;
const MODE_PLAN_BG: iced::Color = iced::Color::from_rgb(0.83, 0.66, 0.0);
const MODE_ACCEPT_BG: iced::Color = iced::Color::from_rgb(0.24, 0.65, 0.32);
const MODE_BYPASS_BG: iced::Color = iced::Color::from_rgb(0.77, 0.21, 0.21);
const MODE_TEXT_COLOR: iced::Color = iced::Color::WHITE;

// Banner detection: block-drawing characters used in the Claude Code ASCII art logo.
// The banner is a contiguous block at the top of the screen; any leading line that
// contains one of these characters is part of the banner.
const BANNER_BLOCK_CHARS: &str = "▀▄█▌▐░▒▓";

// Cursor display character (full block, same as standard terminal block cursor).
const CURSOR_BLOCK: char = '█';

// Byte formatting thresholds.
const KB: usize = 1024;
const MB: usize = 1024 * 1024;

// ── Messages ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Message {
    Launch(usize),
    SessionSpawned(usize),
    LaunchFailed(usize),
    Kill(usize),
    OutputChunk { slot: usize, data: Vec<u8> },
    OutputDone(usize),
    PtyPaste,
    PtyPasteResult(Option<String>),
    SendInput(usize, String),
    SelectSlot(usize),
    SelectTownCentre,
    TrainUnit(ModelTier),
    RemoveSlot(usize),
    ClosePanel,
    ToggleView(usize),
    SwitchSlot(i32),
    SelectAnySlot,
    PtyKeystroke(String),
    KeyboardIgnored,
    ToggleMute,
    ToggleDeathCries,
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentStatus {
    Idle,
    Pending,
    Ready(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum OutputView {
    #[default]
    Filtered,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ModelTier {
    Haiku,
    #[default]
    Sonnet,
    Opus,
}

impl ModelTier {
    pub fn model_flag(self) -> &'static str {
        match self {
            Self::Haiku => "claude-haiku-4-5-20251001",
            Self::Sonnet => "claude-sonnet-4-6",
            Self::Opus => "claude-opus-4-6",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Haiku => "Haiku",
            Self::Sonnet => "Sonnet",
            Self::Opus => "Opus",
        }
    }

    pub fn unit_name(self) -> &'static str {
        match self {
            Self::Haiku => "Villager",
            Self::Sonnet => "Villager",
            Self::Opus => "Villager",
        }
    }

    pub fn sprite_size(self) -> f32 {
        match self {
            Self::Haiku => UNIT_SPRITE_SIZE_SONNET,
            Self::Sonnet => UNIT_SPRITE_SIZE_SONNET,
            Self::Opus => UNIT_SPRITE_SIZE_SONNET,
        }
    }

    fn tint(self) -> [f32; 3] {
        match self {
            Self::Haiku => TINT_HAIKU,
            Self::Sonnet => TINT_SONNET,
            Self::Opus => TINT_OPUS,
        }
    }

    fn label_color(self) -> iced::Color {
        match self {
            Self::Haiku => iced::Color::from_rgb(0.2, 0.8, 0.2),
            Self::Sonnet => iced::Color::from_rgb(0.85, 0.75, 0.0),
            Self::Opus => iced::Color::from_rgb(0.9, 0.2, 0.2),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum PanelContent {
    Agent(usize),
    TownCentre,
}

// ── AgentSlot ────────────────────────────────────────────────────────────────

pub struct AgentSlot {
    id: usize,
    cmd: Vec<String>,
    status: AgentStatus,
    model_tier: ModelTier,
    gender: crate::audio::Gender,
    session: Option<crate::session::SessionHandle>,
    session_mailbox: Arc<Mutex<Option<(crate::session::SessionHandle, Vec<u8>)>>>,
    output_log: Vec<u8>,
    vt_parser: vt100::Parser,
    output_view: OutputView,
    log_file: Option<std::fs::File>,
    raw_log_cache: String,
    content_cache: String,
    status_cache: String,
    display_cache: String,
    content_start_row: usize,
    content_end_row: usize,
}

impl AgentSlot {
    fn new(id: usize, cmd: Vec<String>, model_tier: ModelTier) -> Self {
        let gender = if rand::rng().random_bool(0.5) {
            crate::audio::Gender::Male
        } else {
            crate::audio::Gender::Female
        };
        Self {
            id,
            cmd,
            status: AgentStatus::Idle,
            model_tier,
            gender,
            session: None,
            session_mailbox: Arc::new(Mutex::new(None)),
            output_log: Vec::new(),
            vt_parser: vt100::Parser::new(VT_ROWS, VT_COLS, VT_SCROLLBACK),
            output_view: OutputView::default(),
            log_file: None,
            raw_log_cache: String::new(),
            content_cache: String::new(),
            status_cache: String::new(),
            display_cache: String::new(),
            content_start_row: 0,
            content_end_row: 0,
        }
    }

    fn append_output(&mut self, data: &[u8]) {
        self.output_log.extend(data);
        self.vt_parser.process(data);
        if let Some(ref mut f) = self.log_file {
            let _ = f.write_all(data);
            let _ = f.flush();
        }
        self.rebuild_caches();
    }

    /// Recompute content and status caches from the vt100 screen.  Called once
    /// per `append_output` (i.e. per PTY chunk), not per frame or per message.
    fn rebuild_caches(&mut self) {
        let (text, start, end) = self.compute_content_range();
        self.content_cache = text;
        self.content_start_row = start;
        self.content_end_row = end;
        self.status_cache = self.compute_status_text();
        self.display_cache = self.compute_display_text();
    }

    fn log_input(&mut self, data: &[u8]) {
        if let Some(ref mut f) = self.log_file {
            let _ = f.write_all(b"\n<<< INPUT >>>\n");
            let _ = f.write_all(data);
            let _ = f.write_all(b"\n<<< /INPUT >>>\n");
            let _ = f.flush();
        }
    }

    fn content_text(&self) -> &str {
        &self.content_cache
    }

    /// Returns (content_text, start_row, end_row) where rows are screen-relative
    /// indices into the vt100 screen.  `end_row` is exclusive and already trimmed
    /// of trailing blank lines.
    fn compute_content_range(&self) -> (String, usize, usize) {
        let screen = self.vt_parser.screen().contents();
        let lines: Vec<&str> = screen.lines().collect();
        if lines.is_empty() {
            return (String::new(), 0, 0);
        }

        // Skip the Claude Code ASCII art banner at the top.  The banner is a
        // contiguous block of lines where the mascot art (block-drawing characters)
        // sits on the left, sometimes with text labels on the right.  We skip all
        // leading lines that are either blank or contain ANY block-drawing character.
        // Once we hit a non-empty line with NO block chars, the banner is over —
        // subsequent content may freely contain stray block chars without being
        // stripped.
        let start = lines
            .iter()
            .position(|line| {
                let t = line.trim();
                !t.is_empty() && !has_block_chars(line)
            })
            .unwrap_or(0);

        // Detect status bar: last non-blank block (≤3 lines) preceded by a blank line.
        let status_start = detect_status_block(&lines, start);
        let content_end = status_start.unwrap_or(lines.len());

        // Trim trailing blank lines from the content area.
        let mut trimmed_end = content_end;
        while trimmed_end > start && lines[trimmed_end - 1].trim().is_empty() {
            trimmed_end -= 1;
        }

        if trimmed_end <= start {
            return (String::new(), start, start);
        }

        (lines[start..trimmed_end].join("\n"), start, trimmed_end)
    }

    /// Build content text with a visible cursor block character at positions
    /// rendered with inverse video (SGR 7).  Claude Code hides the hardware
    /// cursor and draws its own cursor by inverting the cell under the caret.
    /// We detect those inverse-video cells and replace them with `CURSOR_BLOCK`
    /// so the cursor is visible in our plain-text rendering.
    fn compute_display_text(&self) -> String {
        let screen = self.vt_parser.screen();

        // Scan visible content rows for any inverse-video cell.  We only need
        // the first one — Claude Code only inverts the single cursor cell.
        let mut inverse_row: Option<usize> = None;
        let mut inverse_col: Option<u16> = None;

        for row in self.content_start_row..self.content_end_row {
            for col in 0..VT_COLS {
                if let Some(cell) = screen.cell(row as u16, col) {
                    if cell.inverse() {
                        inverse_row = Some(row);
                        inverse_col = Some(col);
                        break;
                    }
                }
            }
            if inverse_row.is_some() {
                break;
            }
        }

        let (Some(irow), Some(icol)) = (inverse_row, inverse_col) else {
            return self.content_cache.clone();
        };

        let content_row = irow - self.content_start_row;
        let ccol = icol as usize;
        let mut lines: Vec<String> = self.content_cache.lines().map(String::from).collect();

        if content_row < lines.len() {
            let chars: Vec<char> = lines[content_row].chars().collect();
            let mut new_line = String::with_capacity(chars.len() + 1);
            if ccol < chars.len() {
                new_line.extend(&chars[..ccol]);
                new_line.push(CURSOR_BLOCK);
                new_line.extend(&chars[ccol + 1..]);
            } else {
                new_line.push_str(&lines[content_row]);
                for _ in chars.len()..ccol {
                    new_line.push(' ');
                }
                new_line.push(CURSOR_BLOCK);
            }
            lines[content_row] = new_line;
        }

        lines.join("\n")
    }

    fn load_raw_log(&mut self) {
        let path = std::env::temp_dir().join(format!("seshat-slot-{}.log", self.id));
        self.raw_log_cache = std::fs::read_to_string(&path).unwrap_or_default();
    }

    fn status_text(&self) -> &str {
        &self.status_cache
    }

    fn compute_status_text(&self) -> String {
        let screen = self.vt_parser.screen().contents();
        let lines: Vec<&str> = screen.lines().collect();
        if lines.is_empty() {
            return String::new();
        }

        if let Some(start) = detect_status_block(&lines, 0) {
            let mut end = lines.len();
            while end > start && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            lines[start..end].join("\n")
        } else {
            String::new()
        }
    }

    fn launch(&mut self) -> Task<Message> {
        if self.status != AgentStatus::Idle {
            return Task::none();
        }
        self.output_log.clear();
        self.vt_parser = vt100::Parser::new(VT_ROWS, VT_COLS, VT_SCROLLBACK);
        self.display_cache.clear();
        self.content_start_row = 0;
        self.content_end_row = 0;
        self.log_file = std::fs::File::create(
            std::env::temp_dir().join(format!("seshat-slot-{}.log", self.id)),
        )
        .ok();
        self.status = AgentStatus::Pending;
        let mut cmd = self.cmd.clone();
        cmd.extend(["--model".into(), self.model_tier.model_flag().into()]);
        let mailbox = self.session_mailbox.clone();
        let slot = self.id;
        Task::perform(
            async move {
                let (tx, rx) = futures::channel::oneshot::channel::<()>();
                std::thread::spawn(move || {
                    let Ok(handle) = crate::session::spawn_sized(cmd, VT_COLS, VT_ROWS) else {
                        return;
                    };
                    if let Ok(first_chunk) = handle.output.recv() {
                        *mailbox.lock().unwrap() = Some((handle, first_chunk));
                        let _ = tx.send(());
                    }
                });
                rx.await.ok()
            },
            move |result| match result {
                Some(()) => Message::SessionSpawned(slot),
                None => Message::LaunchFailed(slot),
            },
        )
    }

    fn session_spawned(&mut self) -> Task<Message> {
        let entry = self.session_mailbox.lock().unwrap().take();
        if let Some((mut h, first_chunk)) = entry {
            let pid = h.pid().unwrap_or(0);
            let rx = h.take_output();
            self.append_output(&first_chunk);
            self.status = AgentStatus::Ready(pid);
            self.session = Some(h);
            let slot = self.id;

            Task::stream(iced::stream::channel(
                STREAM_BUFFER,
                move |mut sender: futures::channel::mpsc::Sender<Message>| async move {
                    let (done_tx, done_rx) = futures::channel::oneshot::channel::<()>();
                    std::thread::spawn(move || {
                        use futures::sink::SinkExt;
                        while let Ok(chunk) = rx.recv() {
                            if futures::executor::block_on(
                                sender.send(Message::OutputChunk { slot, data: chunk }),
                            )
                            .is_err()
                            {
                                break;
                            }
                        }
                        let _ = futures::executor::block_on(sender.send(Message::OutputDone(slot)));
                        let _ = done_tx.send(());
                    });
                    let _ = done_rx.await;
                },
            ))
        } else {
            self.status = AgentStatus::Idle;
            Task::none()
        }
    }

    fn kill(&mut self) {
        if let Some(ref mut session) = self.session {
            let _ = session.kill();
        }
        self.session = None;
        self.log_file = None;
        self.status = AgentStatus::Idle;
    }
}

/// Compute the split point for trailing control characters in PTY input.
///
/// Returns the byte index where trailing control chars (bytes < 0x20, excluding
/// tab) begin.  If there are no trailing control chars, returns `bytes.len()`.
fn ctrl_split_point(bytes: &[u8]) -> usize {
    bytes.len() - bytes.iter().rev().take_while(|&&b| b < 0x20 && b != b'\t').count()
}

/// Translate an Iced keyboard event into terminal byte sequence(s).
///
/// Returns `None` for GUI-reserved combos (Cmd+anything, Cmd+Alt+anything) and
/// modifier-only presses (bare Shift, Ctrl, Alt, CapsLock, etc.).  Returns
/// `Some(seq)` for everything the PTY should see.
fn key_to_terminal_seq(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    text: Option<&str>,
) -> Option<String> {
    use keyboard::key::Named;

    // Never forward Cmd combos — those belong to the GUI / OS.
    if modifiers.command() {
        return None;
    }

    // Ctrl+letter → control byte (0x01–0x1A).
    // Ctrl+Space → NUL (0x00), used by some terminal programs.
    if modifiers.control() {
        if let keyboard::Key::Character(c) = key {
            let ch = c.chars().next()?;
            if ch.is_ascii_lowercase() {
                let byte = (ch as u8) - b'a' + 1;
                return Some(String::from(byte as char));
            }
        }
        if let keyboard::Key::Named(keyboard::key::Named::Space) = key {
            return Some(String::from('\0'));
        }
    }

    // Named keys → ANSI escape sequences or single bytes.
    if let keyboard::Key::Named(named) = key {
        // Modifier-only keys produce no terminal output.
        match named {
            Named::Shift | Named::Control | Named::Alt | Named::Super
            | Named::CapsLock | Named::NumLock | Named::ScrollLock | Named::Fn
            | Named::Meta => return None,
            _ => {}
        }

        // Keys with known ANSI sequences return immediately.
        // Unrecognized named keys (e.g. Space) fall through to the
        // text-field check below, where winit provides the character.
        let seq: Option<&str> = match named {
            Named::Space => Some(" "),
            Named::Enter => Some("\r"),
            Named::Backspace => Some("\x7f"),
            Named::Tab if modifiers.shift() => Some("\x1b[Z"),
            Named::Tab => Some("\t"),
            Named::Escape => Some("\x1b"),
            Named::Insert => Some("\x1b[2~"),
            Named::Delete => Some("\x1b[3~"),
            Named::ArrowUp => Some("\x1b[A"),
            Named::ArrowDown => Some("\x1b[B"),
            Named::ArrowRight => Some("\x1b[C"),
            Named::ArrowLeft => Some("\x1b[D"),
            Named::Home => Some("\x1b[H"),
            Named::End => Some("\x1b[F"),
            Named::PageUp => Some("\x1b[5~"),
            Named::PageDown => Some("\x1b[6~"),
            Named::F1 => Some("\x1bOP"),
            Named::F2 => Some("\x1bOQ"),
            Named::F3 => Some("\x1bOR"),
            Named::F4 => Some("\x1bOS"),
            Named::F5 => Some("\x1b[15~"),
            Named::F6 => Some("\x1b[17~"),
            Named::F7 => Some("\x1b[18~"),
            Named::F8 => Some("\x1b[19~"),
            Named::F9 => Some("\x1b[20~"),
            Named::F10 => Some("\x1b[21~"),
            Named::F11 => Some("\x1b[23~"),
            Named::F12 => Some("\x1b[24~"),
            _ => None,
        };
        if let Some(s) = seq {
            return Some(s.into());
        }
        // Fall through to text field check for keys like Space.
    }

    // Printable characters — use the `text` field from winit (handles Shift,
    // AltGr, dead keys, non-Latin layouts).  Alt+key prefixes with ESC.
    if let Some(t) = text {
        if !t.is_empty() {
            return if modifiers.alt() {
                Some(format!("\x1b{t}"))
            } else {
                Some(t.to_owned())
            };
        }
    }

    None
}

/// Returns `true` if the line contains any block-drawing character from
/// `BANNER_BLOCK_CHARS`.  Used to detect the leading Claude Code banner: the
/// mascot art always uses block characters, while real content (prompts, output)
/// never does.
fn has_block_chars(line: &str) -> bool {
    line.chars().any(|c| BANNER_BLOCK_CHARS.contains(c))
}

/// Detect the status bar as the last non-blank block (≤3 lines) preceded by a
/// blank line.  Returns the starting line index of the status block, or `None`
/// if no such block exists.  `min_start` is the earliest line index to consider
/// (so banner lines are excluded).
fn detect_status_block(lines: &[&str], min_start: usize) -> Option<usize> {
    // Walk backwards to find the end of the last non-blank block.
    let mut end = lines.len();
    while end > min_start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    if end <= min_start {
        return None;
    }

    // Walk backwards through the non-blank block.
    let mut block_start = end;
    while block_start > min_start && !lines[block_start - 1].trim().is_empty() {
        block_start -= 1;
    }

    // The block must be preceded by a blank line (i.e. block_start > min_start)
    // and be at most 3 lines long.
    if block_start > min_start && (end - block_start) <= MAX_STATUS_LINES {
        Some(block_start)
    } else {
        None
    }
}

/// Permission mode detected from the Claude Code status bar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PermissionMode {
    Plan,
    AcceptEdits,
    BypassPermissions,
}

impl PermissionMode {
    fn label(self) -> &'static str {
        match self {
            Self::Plan => "PLAN MODE",
            Self::AcceptEdits => "AUTO-ACCEPT",
            Self::BypassPermissions => "BYPASS PERMISSIONS",
        }
    }

    fn color(self) -> iced::Color {
        match self {
            Self::Plan => MODE_PLAN_BG,
            Self::AcceptEdits => MODE_ACCEPT_BG,
            Self::BypassPermissions => MODE_BYPASS_BG,
        }
    }
}

/// Detect the active permission mode from the Claude Code status bar text.
fn detect_permission_mode(status: &str) -> Option<PermissionMode> {
    // Check most dangerous mode first so it always wins.
    if status.contains("bypass permissions on") {
        Some(PermissionMode::BypassPermissions)
    } else if status.contains("plan mode on") {
        Some(PermissionMode::Plan)
    } else if status.contains("accept edits on") {
        Some(PermissionMode::AcceptEdits)
    } else {
        None
    }
}

/// Filter the permission-mode line out of a status text block, so the badge
/// and the raw text don't duplicate information.
fn filter_mode_line(status: &str) -> String {
    status
        .lines()
        .filter(|l| {
            !l.contains("mode on")
                && !l.contains("permissions on")
                && !l.contains("edits on")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Outlined button style: transparent background, primary-color border.
/// Used for inactive slot selectors and toggle buttons.
fn outlined_style(
    theme: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let palette = theme.extended_palette();
    let border_color = palette.primary.base.color;
    let text_color = palette.primary.base.text;
    let mut style = iced::widget::button::Style {
        background: None,
        text_color: border_color,
        border: iced::Border {
            color: border_color,
            width: BORDER_WIDTH,
            radius: BORDER_RADIUS.into(),
        },
        ..Default::default()
    };
    if matches!(status, iced::widget::button::Status::Hovered) {
        style.background = Some(iced::Background::Color(
            border_color.scale_alpha(HOVER_ALPHA),
        ));
    }
    if matches!(status, iced::widget::button::Status::Disabled) {
        style.text_color = text_color.scale_alpha(DISABLED_ALPHA);
        style.border.color = text_color.scale_alpha(DISABLED_ALPHA);
    }
    style
}

/// Toggle button style: primary when `active`, outlined otherwise.
fn toggle_style(
    active: bool,
    theme: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    if active {
        iced::widget::button::primary(theme, status)
    } else {
        outlined_style(theme, status)
    }
}

// ── State ────────────────────────────────────────────────────────────────────

pub struct State {
    slots: Vec<AgentSlot>,
    panel: Option<PanelContent>,
    base_cmd: Vec<String>,
    next_slot_id: usize,
    test_state: Arc<Mutex<crate::test_harness::TestState>>,
    terrain_handle: image::Handle,
    villager_portrait_handle: image::Handle,
    shadow_female_handle: image::Handle,
    shadow_male_handle: image::Handle,
    civic_centre_handle: image::Handle,
    civic_centre_shadow_handle: image::Handle,
    kill_handle: image::Handle,
    filtered_handle: image::Handle,
    raw_handle: image::Handle,
    audio: crate::audio::AudioEngine,
    muted: bool,
    muted_handle: image::Handle,
    unmuted_handle: image::Handle,
    death_cries_enabled: bool,
    death_cries_handle: image::Handle,
    death_cries_off_handle: image::Handle,
    // Per-tier tinted sprite handles: [tier][gender] where gender 0=female, 1=male.
    tinted_sprites: [[image::Handle; 2]; 3],
}

/// Decode PNG bytes, multiply RGB channels by a tint colour, return an Iced image handle.
fn tint_png(png_bytes: &[u8], tint: [f32; 3]) -> image::Handle {
    let img = ::image::load_from_memory(png_bytes)
        .expect("embedded PNG should decode")
        .into_rgba8();
    let (w, h) = (img.width(), img.height());
    let mut pixels = img.into_raw();
    // Stride of 4 bytes per pixel (RGBA).
    for chunk in pixels.chunks_exact_mut(4) {
        chunk[0] = (chunk[0] as f32 * tint[0]).min(255.0) as u8;
        chunk[1] = (chunk[1] as f32 * tint[1]).min(255.0) as u8;
        chunk[2] = (chunk[2] as f32 * tint[2]).min(255.0) as u8;
        // alpha unchanged
    }
    image::Handle::from_rgba(w, h, pixels)
}

/// Map ModelTier to an index into the tinted_sprites array.
fn tier_index(tier: ModelTier) -> usize {
    match tier {
        ModelTier::Haiku => 0,
        ModelTier::Sonnet => 1,
        ModelTier::Opus => 2,
    }
}

impl State {
    pub fn new(cmd: Vec<String>) -> Self {
        let slots = (0..INITIAL_SLOTS)
            .map(|i| AgentSlot::new(i, cmd.clone(), ModelTier::Sonnet))
            .collect();
        Self {
            slots,
            panel: None,
            base_cmd: cmd,
            next_slot_id: INITIAL_SLOTS,
            test_state: Arc::new(Mutex::new(crate::test_harness::TestState::new())),
            terrain_handle: crate::terrain::generate(),
            villager_portrait_handle: image::Handle::from_bytes(
                include_bytes!("../assets/unit_villager.png").as_slice(),
            ),
            shadow_female_handle: image::Handle::from_bytes(
                include_bytes!("../assets/unit_villager_shadow.png").as_slice(),
            ),
            shadow_male_handle: image::Handle::from_bytes(
                include_bytes!("../assets/unit_villager_male_shadow.png").as_slice(),
            ),
            civic_centre_handle: image::Handle::from_bytes(
                include_bytes!("../assets/building_civic_centre.png").as_slice(),
            ),
            civic_centre_shadow_handle: image::Handle::from_bytes(
                include_bytes!("../assets/building_civic_centre_shadow.png").as_slice(),
            ),
            kill_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_kill.png").as_slice(),
            ),
            filtered_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_filtered.png").as_slice(),
            ),
            raw_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_raw.png").as_slice(),
            ),
            audio: crate::audio::AudioEngine::new(),
            muted: false,
            muted_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_muted.png").as_slice(),
            ),
            unmuted_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_unmuted.png").as_slice(),
            ),
            death_cries_enabled: false,
            death_cries_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_death_cries.png").as_slice(),
            ),
            death_cries_off_handle: image::Handle::from_bytes(
                include_bytes!("../assets/icon_death_cries_off.png").as_slice(),
            ),
            tinted_sprites: {
                let female_png = include_bytes!("../assets/unit_villager_iso.png").as_slice();
                let male_png = include_bytes!("../assets/unit_villager_male_iso.png").as_slice();
                let tiers = [ModelTier::Haiku, ModelTier::Sonnet, ModelTier::Opus];
                [
                    [tint_png(female_png, tiers[0].tint()), tint_png(male_png, tiers[0].tint())],
                    [tint_png(female_png, tiers[1].tint()), tint_png(male_png, tiers[1].tint())],
                    [tint_png(female_png, tiers[2].tint()), tint_png(male_png, tiers[2].tint())],
                ]
            },
        }
    }

    /// Return (iso_handle, shadow_handle) for the given slot based on its tier and gender.
    fn sprite_handles_for(&self, slot: &AgentSlot) -> (&image::Handle, &image::Handle) {
        let gender_idx = match slot.gender {
            crate::audio::Gender::Male => 1,
            crate::audio::Gender::Female => 0,
        };
        let shadow = match slot.gender {
            crate::audio::Gender::Male => &self.shadow_male_handle,
            crate::audio::Gender::Female => &self.shadow_female_handle,
        };
        (&self.tinted_sprites[tier_index(slot.model_tier)][gender_idx], shadow)
    }

    /// Helper to get the active agent slot index from the panel state.
    fn active_agent_slot(&self) -> Option<usize> {
        match &self.panel {
            Some(PanelContent::Agent(idx)) => Some(*idx),
            _ => None,
        }
    }

    fn sync_test_state(&self) {
        let mut ts = self.test_state.lock().unwrap();
        // Grow or shrink test state to match dynamic slot count.
        ts.slots.resize_with(self.slots.len(), || crate::test_harness::SlotState {
            status: AgentStatus::Idle,
            output_log: Vec::new(),
            content_text: String::new(),
            tier: ModelTier::Sonnet,
        });
        for (i, slot) in self.slots.iter().enumerate() {
            ts.slots[i].status = slot.status.clone();
            if ts.slots[i].output_log.len() != slot.output_log.len() {
                ts.slots[i].output_log = slot.output_log.clone();
            }
            ts.slots[i].content_text = slot.content_text().to_owned();
            ts.slots[i].tier = slot.model_tier;
        }
        ts.active_slot = self.active_agent_slot().unwrap_or(0);
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        // Bounds-check slot indices to prevent panics from malformed harness input.
        let slot_idx = match &message {
            Message::Launch(s)
            | Message::SessionSpawned(s)
            | Message::LaunchFailed(s)
            | Message::Kill(s)
            | Message::OutputDone(s)
            | Message::ToggleView(s)
            | Message::RemoveSlot(s) => Some(*s),
            Message::OutputChunk { slot, .. } => Some(*slot),
            Message::SendInput(s, _) => Some(*s),
            Message::SelectSlot(_) | Message::SelectTownCentre
            | Message::TrainUnit(_) | Message::ClosePanel
            | Message::SwitchSlot(_)
            | Message::SelectAnySlot | Message::PtyKeystroke(_)
            | Message::PtyPaste | Message::PtyPasteResult(_)
            | Message::KeyboardIgnored | Message::ToggleMute
            | Message::ToggleDeathCries | Message::Quit => None,
        };
        if let Some(idx) = slot_idx {
            if idx >= self.slots.len() {
                return Task::none();
            }
        }

        let task = match message {
            Message::Launch(slot) => self.slots[slot].launch(),
            Message::SessionSpawned(slot) => {
                let task = self.slots[slot].session_spawned();
                if matches!(self.slots[slot].status, AgentStatus::Ready(_)) && !self.muted {
                    self.audio.play_gendered(
                        crate::audio::SoundCategory::Acknowledge,
                        self.slots[slot].gender,
                    );
                }
                task
            }
            Message::LaunchFailed(slot) => {
                self.slots[slot].status = AgentStatus::Idle;
                Task::none()
            }
            Message::Kill(slot) => {
                let gender = self.slots[slot].gender;
                self.slots[slot].kill();
                // Close panel only if we're viewing this specific agent.
                if self.panel == Some(PanelContent::Agent(slot)) {
                    self.panel = None;
                }
                if !self.muted && self.death_cries_enabled {
                    self.audio.play_gendered(crate::audio::SoundCategory::Death, gender);
                }
                Task::none()
            }
            Message::OutputChunk { slot, data } => {
                self.slots[slot].append_output(&data);
                Task::none()
            }
            Message::OutputDone(slot) => {
                self.slots[slot].session = None;
                self.slots[slot].status = AgentStatus::Idle;
                Task::none()
            }
            Message::PtyPaste => clipboard::read().map(Message::PtyPasteResult),
            Message::PtyPasteResult(result) => {
                let Some(slot) = self.active_agent_slot() else {
                    return Task::none();
                };
                if self.slots[slot].session.is_none() {
                    return Task::none();
                }
                let bracketed =
                    self.slots[slot].vt_parser.screen().bracketed_paste();
                match result {
                    Some(text) if bracketed => {
                        let payload = format!(
                            "{BRACKETED_PASTE_START}{text}{BRACKETED_PASTE_END}"
                        );
                        Task::done(Message::SendInput(slot, payload))
                    }
                    Some(text) => Task::done(Message::SendInput(slot, text)),
                    // Empty bracketed paste — signals the child to check the
                    // system clipboard for non-text data (e.g. images).
                    None if bracketed => {
                        let payload = format!(
                            "{BRACKETED_PASTE_START}{BRACKETED_PASTE_END}"
                        );
                        Task::done(Message::SendInput(slot, payload))
                    }
                    None => Task::none(),
                }
            }
            Message::SendInput(slot, data) => {
                self.slots[slot].log_input(data.as_bytes());
                if let Some(ref session) = self.slots[slot].session {
                    // Split text from trailing control characters (bytes < 0x20
                    // except tab). A real terminal delivers keystrokes with
                    // natural timing gaps; raw-mode programs like Claude Code
                    // only recognize control chars (Enter, Ctrl-C, etc.) when
                    // they arrive as a separate read() event. Deferring the
                    // trailing control chars to the next Iced update cycle
                    // ensures the PTY flushes the text before the control
                    // char arrives — no sleeps, just event-loop yield.
                    let bytes = data.as_bytes();
                    let split = ctrl_split_point(bytes);
                    if split > 0 && split < bytes.len() {
                        let _ = session.send(&bytes[..split]);
                        let tail = String::from_utf8_lossy(&bytes[split..]).into_owned();
                        return Task::done(Message::SendInput(slot, tail));
                    }
                    let _ = session.send(bytes);
                }
                Task::none()
            }
            Message::SelectSlot(idx) => {
                if idx < self.slots.len() {
                    if self.panel == Some(PanelContent::Agent(idx)) {
                        self.panel = None;
                    } else {
                        self.panel = Some(PanelContent::Agent(idx));
                    }
                    // Auto-launch idle agents on selection.
                    if self.slots[idx].status == AgentStatus::Idle {
                        self.slots[idx].launch()
                    } else {
                        Task::none()
                    }
                } else {
                    Task::none()
                }
            }
            Message::SelectTownCentre => {
                if self.panel == Some(PanelContent::TownCentre) {
                    self.panel = None;
                } else {
                    self.panel = Some(PanelContent::TownCentre);
                    if !self.muted {
                        self.audio
                            .play(crate::audio::SoundCategory::BuildingSelect);
                    }
                }
                Task::none()
            }
            Message::TrainUnit(tier) => {
                let id = self.next_slot_id;
                self.next_slot_id += 1;
                let mut slot = AgentSlot::new(id, self.base_cmd.clone(), tier);
                let task = slot.launch();
                self.slots.push(slot);
                self.panel = Some(PanelContent::Agent(self.slots.len() - 1));
                task
            }
            Message::RemoveSlot(idx) => {
                if self.slots[idx].status != AgentStatus::Idle {
                    return Task::none();
                }
                self.slots.remove(idx);
                // Adjust panel index if needed.
                match &self.panel {
                    Some(PanelContent::Agent(i)) if *i == idx => {
                        self.panel = None;
                    }
                    Some(PanelContent::Agent(i)) if *i > idx => {
                        self.panel = Some(PanelContent::Agent(i - 1));
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::ClosePanel => {
                if self.panel.is_none() {
                    return Task::none();
                }
                self.panel = None;
                Task::none()
            }
            Message::PtyKeystroke(seq) => {
                if let Some(slot) = self.active_agent_slot() {
                    if self.slots[slot].session.is_some() {
                        Task::done(Message::SendInput(slot, seq))
                    } else {
                        Task::none()
                    }
                } else {
                    Task::none()
                }
            }
            Message::SwitchSlot(delta) => {
                let len = self.slots.len() as i32;
                if len == 0 {
                    return Task::none();
                }
                let current = self.active_agent_slot().unwrap_or(0) as i32;
                let new_idx = (current + delta).rem_euclid(len) as usize;
                Task::done(Message::SelectSlot(new_idx))
            }
            Message::SelectAnySlot => {
                if self.panel.is_none() {
                    let idx = self.active_agent_slot().unwrap_or(0);
                    Task::done(Message::SelectSlot(idx))
                } else {
                    Task::none()
                }
            }
            Message::ToggleView(slot) => {
                let s = &mut self.slots[slot];
                s.output_view = match s.output_view {
                    OutputView::Filtered => {
                        s.load_raw_log();
                        OutputView::Raw
                    }
                    OutputView::Raw => {
                        s.raw_log_cache.clear();
                        OutputView::Filtered
                    }
                };
                if !self.muted {
                    self.audio.play(crate::audio::SoundCategory::Ui);
                }
                Task::none()
            }
            Message::ToggleMute => {
                self.muted = !self.muted;
                Task::none()
            }
            Message::ToggleDeathCries => {
                self.death_cries_enabled = !self.death_cries_enabled;
                Task::none()
            }
            // KeyboardIgnored is a no-op: skip sync_test_state() to avoid
            // cloning output_log + parsing vt100 on every unhandled keystroke.
            Message::KeyboardIgnored => return Task::none(),
            Message::Quit => {
                // Kill all running sessions before exiting.
                for slot in &mut self.slots {
                    slot.kill();
                }
                iced::exit()
            }
        };
        self.sync_test_state();
        task
    }

    fn subscription(&self) -> Subscription<Message> {
        keyboard::listen().map(|event| match event {
            // ── GUI-reserved shortcuts (always intercepted) ─────────────
            // Cmd+Alt+Arrow → cycle slots.
            keyboard::Event::KeyPressed {
                key, modifiers, ..
            } if modifiers.command() && modifiers.alt() => match key {
                keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => {
                    Message::SwitchSlot(-1)
                }
                keyboard::Key::Named(keyboard::key::Named::ArrowRight) => {
                    Message::SwitchSlot(1)
                }
                _ => Message::KeyboardIgnored,
            },
            // Option+L → open/cycle slot panel.
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(ref c),
                modifiers,
                ..
            } if c.as_ref() == "l" && modifiers.alt() && !modifiers.command() => {
                Message::SelectAnySlot
            }
            // Cmd+. → close panel.
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(ref c),
                modifiers,
                ..
            } if c.as_ref() == "." && modifiers.command() => Message::ClosePanel,
            // Cmd+V → paste from clipboard.
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(ref c),
                modifiers,
                ..
            } if c.as_ref() == "v" && modifiers.command() => Message::PtyPaste,
            // Cmd+M → toggle mute.
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(ref c),
                modifiers,
                ..
            } if c.as_ref() == "m" && modifiers.command() => Message::ToggleMute,

            // ── PTY pass-through (everything else) ──────────────────────
            keyboard::Event::KeyPressed {
                ref key,
                modifiers,
                ref text,
                ..
            } => {
                if let Some(seq) = key_to_terminal_seq(key, modifiers, text.as_deref()) {
                    Message::PtyKeystroke(seq)
                } else {
                    Message::KeyboardIgnored
                }
            }
            _ => Message::KeyboardIgnored,
        })
    }

    fn view(&self) -> Element<'_, Message> {
        let mut content = row![self.view_map_panel()]
            .spacing(SPACING_NORMAL)
            .width(Length::Fill)
            .height(Length::Fill);

        match &self.panel {
            None => {}
            Some(PanelContent::Agent(idx)) => {
                let active = *idx;
                let slot = &self.slots[active];
                let right_panel = column![
                    self.view_tab_bar(active, slot),
                    self.view_toolbar(active, slot),
                    self.view_output(slot),
                    rule::horizontal(RULE_THICKNESS),
                    self.view_bottom_bar(slot),
                ]
                .spacing(SPACING_NORMAL)
                .width(Length::FillPortion(CHAT_PANEL_PORTION))
                .height(Length::Fill);

                content = content
                    .push(container(rule::vertical(RULE_THICKNESS)).height(Length::Fill))
                    .push(right_panel);
            }
            Some(PanelContent::TownCentre) => {
                let right_panel = self.view_production_panel();
                content = content
                    .push(container(rule::vertical(RULE_THICKNESS)).height(Length::Fill))
                    .push(right_panel);
            }
        }

        column![
            self.view_top_bar(),
            rule::horizontal(RULE_THICKNESS),
            content,
        ]
        .spacing(SPACING_NORMAL)
        .padding(GLOBAL_PADDING)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_top_bar(&self) -> Element<'_, Message> {
        let idle_count = self
            .slots
            .iter()
            .filter(|s| s.status == AgentStatus::Idle)
            .count();
        let total = self.slots.len();

        let villager_icon = image(&self.villager_portrait_handle)
            .content_fit(ContentFit::Contain)
            .width(TOPBAR_ICON_SIZE)
            .height(TOPBAR_ICON_SIZE);

        let count_label = text(format!("{idle_count}/{total}")).size(FONT_TOPBAR);

        let unit_group = row![villager_icon, count_label]
            .spacing(SPACING_TIGHT)
            .align_y(iced::Alignment::Center);

        let mute_icon_handle = if self.muted {
            &self.muted_handle
        } else {
            &self.unmuted_handle
        };
        let mute_icon = image(mute_icon_handle)
            .content_fit(ContentFit::Contain)
            .width(TOPBAR_ICON_SIZE)
            .height(TOPBAR_ICON_SIZE);
        let mute_btn = button(mute_icon)
            .on_press(Message::ToggleMute)
            .style(|theme: &iced::Theme, status| outlined_style(theme, status))
            .padding(SPACING_TIGHT);

        let death_cry_icon_handle = if self.death_cries_enabled && !self.muted {
            &self.death_cries_handle
        } else {
            &self.death_cries_off_handle
        };
        let death_cry_icon = image(death_cry_icon_handle)
            .content_fit(ContentFit::Contain)
            .width(TOPBAR_ICON_SIZE)
            .height(TOPBAR_ICON_SIZE);
        let mut death_cry_btn = button(death_cry_icon)
            .style(|theme: &iced::Theme, status| outlined_style(theme, status))
            .padding(SPACING_TIGHT);
        if !self.muted {
            death_cry_btn = death_cry_btn.on_press(Message::ToggleDeathCries);
        }

        row![
            text("Seshat Swarm").size(FONT_TITLE),
            iced::widget::Space::new().width(Length::Fill),
            unit_group,
            death_cry_btn,
            mute_btn,
        ]
        .spacing(SPACING_NORMAL)
        .align_y(iced::Alignment::Center)
        .width(Length::Fill)
        .into()
    }

    fn view_map_panel(&self) -> Element<'_, Message> {
        let active_agent = self.active_agent_slot();
        let tc_active = self.panel == Some(PanelContent::TownCentre);

        // ── Civic centre (building) — clickable ─────────────────────────
        let building_shadow = image(&self.civic_centre_shadow_handle)
            .content_fit(ContentFit::Contain)
            .width(BUILDING_SPRITE_SIZE)
            .height(BUILDING_SPRITE_SIZE);
        let building_sprite = image(&self.civic_centre_handle)
            .content_fit(ContentFit::Contain)
            .width(BUILDING_SPRITE_SIZE)
            .height(BUILDING_SPRITE_SIZE);
        let building_stack = stack![building_shadow, building_sprite]
            .width(BUILDING_SPRITE_SIZE)
            .height(BUILDING_SPRITE_SIZE);

        let tc_border_width = if tc_active {
            UNIT_SELECTED_BORDER
        } else {
            UNIT_UNSELECTED_BORDER
        };
        let building = button(building_stack)
            .style(move |theme: &iced::Theme, status| {
                let palette = theme.extended_palette();
                let border_color = if tc_active {
                    palette.primary.base.color
                } else {
                    iced::Color::TRANSPARENT
                };
                let mut style = iced::widget::button::Style {
                    background: None,
                    border: iced::Border {
                        color: border_color,
                        width: tc_border_width,
                        radius: BORDER_RADIUS.into(),
                    },
                    ..Default::default()
                };
                if matches!(status, iced::widget::button::Status::Hovered) {
                    style.background = Some(iced::Background::Color(
                        palette.primary.base.color.scale_alpha(HOVER_ALPHA),
                    ));
                }
                style
            })
            .on_press(Message::SelectTownCentre);

        // ── Unit sprites (clustered below building, row-wrapped) ────────
        let mut unit_rows: Vec<Element<'_, Message>> = Vec::new();
        let mut current_row = row![].spacing(UNIT_SPRITE_SPACING);
        let mut row_count = 0;

        for (vec_idx, s) in self.slots.iter().enumerate() {
            let is_active = active_agent == Some(vec_idx);
            let border_width = if is_active {
                UNIT_SELECTED_BORDER
            } else {
                UNIT_UNSELECTED_BORDER
            };
            let sprite_size = s.model_tier.sprite_size();

            let (iso_handle, shadow_handle) = self.sprite_handles_for(s);

            let shadow = image(shadow_handle)
                .content_fit(ContentFit::Contain)
                .width(sprite_size)
                .height(sprite_size);
            let sprite = image(iso_handle)
                .content_fit(ContentFit::Contain)
                .width(sprite_size)
                .height(sprite_size);

            let unit_stack = stack![shadow, sprite]
                .width(sprite_size)
                .height(sprite_size);

            let unit_btn = button(unit_stack)
                .style(move |theme: &iced::Theme, status| {
                    let palette = theme.extended_palette();
                    let border_color = if is_active {
                        palette.primary.base.color
                    } else {
                        iced::Color::TRANSPARENT
                    };
                    let mut style = iced::widget::button::Style {
                        background: None,
                        border: iced::Border {
                            color: border_color,
                            width: border_width,
                            radius: BORDER_RADIUS.into(),
                        },
                        ..Default::default()
                    };
                    if matches!(status, iced::widget::button::Status::Hovered) {
                        style.background = Some(iced::Background::Color(
                            palette.primary.base.color.scale_alpha(HOVER_ALPHA),
                        ));
                    }
                    style
                })
                .on_press(Message::SelectSlot(vec_idx));

            current_row = current_row.push(unit_btn);
            row_count += 1;

            if row_count >= MAX_UNITS_PER_ROW {
                unit_rows.push(
                    current_row
                        .align_y(iced::Alignment::End)
                        .into(),
                );
                current_row = row![].spacing(UNIT_SPRITE_SPACING);
                row_count = 0;
            }
        }
        if row_count > 0 {
            unit_rows.push(
                current_row
                    .align_y(iced::Alignment::End)
                    .into(),
            );
        }

        let mut units_col = column![].spacing(UNIT_SPRITE_SPACING)
            .align_x(iced::Alignment::Center);
        for r in unit_rows {
            units_col = units_col.push(r);
        }

        // Building centered, units clustered below.
        let settlement = column![building, units_col]
            .spacing(BUILDING_UNIT_GAP)
            .align_x(iced::Alignment::Center);

        let content_layer = container(settlement)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::Alignment::Center)
            .align_y(iced::Alignment::Center);

        // Layer over terrain background.
        let terrain = image(&self.terrain_handle)
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(Length::Fill);

        let map = stack![terrain, content_layer]
            .width(Length::Fill)
            .height(Length::Fill);

        let map_width = if self.panel.is_some() {
            Length::FillPortion(MAP_PANEL_PORTION)
        } else {
            Length::Fill
        };

        mouse_area(
            container(map)
                .width(map_width)
                .height(Length::Fill),
        )
        .on_press(Message::ClosePanel)
        .into()
    }

    fn view_production_panel(&self) -> Element<'_, Message> {
        let title = text("Town Centre").size(FONT_TITLE);

        let tiers = [ModelTier::Opus, ModelTier::Sonnet, ModelTier::Haiku];
        let mut rows_col = column![].spacing(SPACING_WIDE);

        for &tier in &tiers {
            let icon = image(&self.tinted_sprites[tier_index(tier)][0])
                .content_fit(ContentFit::Contain)
                .width(PRODUCTION_ICON_SIZE)
                .height(PRODUCTION_ICON_SIZE);

            let labels = column![
                text(tier.unit_name()).size(FONT_BODY),
                text(tier.label()).size(FONT_TINY).color(tier.label_color()),
            ]
            .spacing(SPACING_TIGHT);

            let train_btn = button(text("Train").size(FONT_SMALL))
                .style(|theme, status| outlined_style(theme, status))
                .on_press(Message::TrainUnit(tier));

            let tier_row = row![
                icon,
                labels,
                iced::widget::Space::new().width(Length::Fill),
                train_btn,
            ]
            .spacing(SPACING_NORMAL)
            .align_y(iced::Alignment::Center);

            rows_col = rows_col.push(tier_row);
        }

        column![
            title,
            rule::horizontal(RULE_THICKNESS),
            rows_col,
        ]
        .spacing(SPACING_NORMAL)
        .width(Length::FillPortion(CHAT_PANEL_PORTION))
        .height(Length::Fill)
        .into()
    }

    fn view_toolbar(&self, active: usize, slot: &AgentSlot) -> Element<'_, Message> {
        let status_label = match &slot.status {
            AgentStatus::Idle => text("\u{2014}"),
            AgentStatus::Pending => text("Pending\u{2026}"),
            AgentStatus::Ready(_) => text("Ready"),
        };
        let kill_btn = button(
            image(&self.kill_handle)
                .content_fit(ContentFit::Contain)
                .width(KILL_ICON_SIZE)
                .height(KILL_ICON_SIZE),
        )
        .style(|_theme, status| {
            let red = KILL_BUTTON_COLOR;
            let mut style = iced::widget::button::Style {
                background: None,
                border: iced::Border {
                    color: red,
                    width: BORDER_WIDTH,
                    radius: BORDER_RADIUS.into(),
                },
                ..Default::default()
            };
            if matches!(status, iced::widget::button::Status::Hovered) {
                style.background = Some(iced::Background::Color(
                    red.scale_alpha(HOVER_ALPHA),
                ));
            }
            if matches!(status, iced::widget::button::Status::Disabled) {
                style.border.color = red.scale_alpha(DISABLED_ALPHA);
            }
            style
        })
        .on_press_maybe(
            matches!(slot.status, AgentStatus::Ready(_)).then_some(Message::Kill(active)),
        );
        row![status_label, iced::widget::Space::new().width(Length::Fill), kill_btn]
            .spacing(SPACING_WIDE)
            .into()
    }

    fn view_tab_bar(&self, active: usize, slot: &AgentSlot) -> Element<'_, Message> {
        let is_filtered = slot.output_view == OutputView::Filtered;
        let filtered_btn = button(
            row![
                image(&self.filtered_handle)
                    .content_fit(ContentFit::Contain)
                    .width(TAB_ICON_SIZE)
                    .height(TAB_ICON_SIZE),
                text("Filtered").size(FONT_SMALL),
            ]
            .spacing(SPACING_TIGHT)
            .align_y(iced::Alignment::Center),
        )
        .style(move |theme, status| toggle_style(is_filtered, theme, status))
        .on_press_maybe((!is_filtered).then_some(Message::ToggleView(active)));
        let raw_btn = button(
            row![
                image(&self.raw_handle)
                    .content_fit(ContentFit::Contain)
                    .width(TAB_ICON_SIZE)
                    .height(TAB_ICON_SIZE),
                text("Raw").size(FONT_SMALL),
            ]
            .spacing(SPACING_TIGHT)
            .align_y(iced::Alignment::Center),
        )
        .style(move |theme, status| toggle_style(!is_filtered, theme, status))
        .on_press_maybe(is_filtered.then_some(Message::ToggleView(active)));
        row![filtered_btn, raw_btn].spacing(SPACING_TIGHT).into()
    }

    fn view_output<'a>(&self, slot: &'a AgentSlot) -> Element<'a, Message> {
        let content: &str = match slot.output_view {
            OutputView::Filtered => &slot.display_cache,
            OutputView::Raw => &slot.raw_log_cache,
        };
        scrollable(text(content).size(FONT_BODY))
            .anchor_bottom()
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_bottom_bar<'a>(&self, slot: &'a AgentSlot) -> Element<'a, Message> {
        let status = slot.status_text();
        let mode = detect_permission_mode(&status);

        let byte_count = slot.output_log.len();
        let byte_label = if byte_count < KB {
            format!("[{byte_count} bytes received]")
        } else if byte_count < MB {
            format!("[{:.1} KB received]", byte_count as f64 / KB as f64)
        } else {
            format!("[{:.1} MB received]", byte_count as f64 / MB as f64)
        };
        let byte_indicator = text(byte_label).size(FONT_TINY);

        if let Some(pm) = mode {
            let remaining = filter_mode_line(&status);
            let remaining = remaining.trim();

            let badge = container(
                text(pm.label())
                    .size(MODE_BADGE_FONT)
                    .color(MODE_TEXT_COLOR),
            )
            .style(move |_theme: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(pm.color())),
                border: iced::Border {
                    radius: MODE_BADGE_RADIUS.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .padding(MODE_BADGE_PADDING);

            let hint = text("(Shift+Tab)").size(FONT_TINY);

            let mut bar = row![badge, hint]
                .spacing(SPACING_NORMAL)
                .align_y(iced::Alignment::Center);

            if !remaining.is_empty() {
                bar = bar.push(text(remaining.to_owned()).size(FONT_TINY));
            }

            bar = bar
                .push(iced::widget::Space::new().width(Length::Fill))
                .push(byte_indicator);

            bar.width(Length::Fill).into()
        } else {
            let status_bar = text(status).size(FONT_TINY);
            row![
                status_bar,
                iced::widget::Space::new().width(Length::Fill),
                byte_indicator
            ]
            .spacing(SPACING_NORMAL)
            .width(Length::Fill)
            .into()
        }
    }
}

pub fn run(cmd: Vec<String>) -> anyhow::Result<()> {
    let icon = load_window_icon();
    let mut win = iced::window::Settings::default();
    win.icon = icon;

    iced::application(
        move || {
            let state = State::new(cmd.clone());
            let harness_task = crate::test_harness::start(state.test_state.clone());
            (state, harness_task)
        },
        State::update,
        State::view,
    )
    .subscription(State::subscription)
    .title("Seshat Swarm")
    .window(win)
    .run()
    .map_err(|e| anyhow::anyhow!("iced: {e}"))
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let img = ::image::load_from_memory(include_bytes!("../assets/emblem_ptolemies.png"))
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    iced::window::icon::from_rgba(img.into_raw(), w, h).ok()
}

// ── Unit tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_launch_transitions_to_pending() {
        let mut state = State::new(vec!["echo".into(), "hi".into()]);
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        let _ = state.update(Message::Launch(0));
        assert_eq!(state.slots[0].status, AgentStatus::Pending);
    }

    #[test]
    fn session_spawned_transitions_to_ready() {
        let mut state = State::new(vec!["echo".into(), "hi".into()]);
        state.slots[0].status = AgentStatus::Pending;

        let handle = crate::session::spawn(vec!["echo".into(), "hello".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((handle, vec![]));

        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));
        assert!(state.slots[0].session.is_some());
    }

    #[test]
    fn launch_failed_returns_to_idle() {
        let mut state = State::new(vec!["echo".into()]);
        state.slots[0].status = AgentStatus::Pending;
        let _ = state.update(Message::LaunchFailed(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn kill_from_ready_returns_to_idle() {
        let mut state = State::new(vec!["cat".into()]);
        state.slots[0].status = AgentStatus::Pending;

        let handle = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((handle, vec![]));
        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));

        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        assert!(state.slots[0].session.is_none());
    }

    #[test]
    fn kill_from_idle_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn output_chunk_feeds_vt100_parser() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: b"\x1b[31mhello\x1b[0m".to_vec(),
        });
        // Verify through the display pipeline, not just raw screen.
        let content = state.slots[0].content_text();
        assert!(content.contains("hello"), "content_text should contain 'hello', got: {content:?}");
    }

    #[test]
    fn vt100_handles_cursor_movement() {
        let mut state = State::new(vec!["echo".into()]);
        // Write "AAAA", then cursor to row 1 col 1, overwrite with "BB"
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: b"AAAA\x1b[1;1HBB".to_vec(),
        });
        let content = state.slots[0].content_text();
        assert!(content.contains("BBAA"), "expected 'BBAA', got: {content:?}");
    }

    #[test]
    fn content_text_strips_banner_lines() {
        let mut state = State::new(vec!["echo".into()]);
        // Simulate a dense banner (>50% block chars) followed by real content.
        let data = "█▀▀▄▄▌▐░▒▓█▀\n▓▒░█▌▐▀▄█▓▒░\nActual content here\n";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let content = state.slots[0].content_text();
        assert!(
            !content.contains('█'),
            "banner block chars should be stripped, got: {content:?}"
        );
        assert!(
            content.contains("Actual content here"),
            "real content should remain, got: {content:?}"
        );
    }

    #[test]
    fn content_text_preserves_slash_command_output() {
        let mut state = State::new(vec!["echo".into()]);
        // After the banner, a clean prompt line ends the banner region.
        // Subsequent lines with stray block chars are content, not banner.
        let data =
            "▀▄█▌▐░▒▓▀▄█▌\n> run\nCost: $0.42 ░ total tokens: 1234\nContext: 5 files loaded\n";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let content = state.slots[0].content_text();
        assert!(
            content.contains("Cost: $0.42"),
            "slash command output should be preserved, got: {content:?}"
        );
        assert!(
            content.contains("Context: 5 files loaded"),
            "slash command output should be preserved, got: {content:?}"
        );
    }

    #[test]
    fn content_text_preserves_sparse_block_chars_after_banner() {
        let mut state = State::new(vec!["echo".into()]);
        // Dense banner at top, then a clean line ends the banner region.
        // A subsequent line with a stray block char is content, not banner.
        let data = "▀▄█▌▐░▒▓▀▄█▌\n> prompt\nReal output with ░ indicator\n";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let content = state.slots[0].content_text();
        assert!(
            content.contains("Real output with"),
            "content with sparse block chars should be preserved, got: {content:?}"
        );
    }

    #[test]
    fn status_text_detects_last_block() {
        let mut state = State::new(vec!["echo".into()]);
        // Simulate: content, blank line, then a 2-line status block.
        let data = "Main content\n\nStatus line 1\nStatus line 2";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let status = state.slots[0].status_text();
        assert!(
            status.contains("Status line 1"),
            "should contain status line 1, got: {status:?}"
        );
        assert!(
            status.contains("Status line 2"),
            "should contain status line 2, got: {status:?}"
        );
    }

    #[test]
    fn status_text_ignores_large_blocks() {
        let mut state = State::new(vec!["echo".into()]);
        // A block of 5 lines after a blank line should NOT be detected as status.
        let data = "Header\n\nLine1\nLine2\nLine3\nLine4\nLine5";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let status = state.slots[0].status_text();
        assert!(
            status.is_empty(),
            "large trailing block should not be status, got: {status:?}"
        );
    }

    #[test]
    fn content_text_excludes_status_block() {
        let mut state = State::new(vec!["echo".into()]);
        // Content followed by blank line followed by short status block.
        let data = "Main content here\n\nBottom status";
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: data.as_bytes().to_vec(),
        });
        let content = state.slots[0].content_text();
        let status = state.slots[0].status_text();
        assert!(
            content.contains("Main content"),
            "content should have main text, got: {content:?}"
        );
        assert!(
            !content.contains("Bottom status"),
            "content should NOT have status bar, got: {content:?}"
        );
        assert!(
            status.contains("Bottom status"),
            "status should have status text, got: {status:?}"
        );
    }

    #[test]
    fn has_block_chars_detects_banner() {
        // Any block char → banner.
        assert!(has_block_chars("█▀▀▄▄▌▐░▒▓"));
        assert!(has_block_chars("  ▀▄█▌▐░  "));
        assert!(has_block_chars("█▀▀ Logo Line"));
        assert!(has_block_chars("▓▓▒▒  ▓▓▓▓  Claude Code v2.1.61"));

        // No block chars → not banner.
        assert!(!has_block_chars("Hello world"));
        assert!(!has_block_chars("> What do you want?"));
        assert!(!has_block_chars(""));
        assert!(!has_block_chars("   "));
    }

    #[test]
    fn content_text_empty_when_idle() {
        let state = State::new(vec!["echo".into()]);
        assert!(
            state.slots[0].content_text().is_empty(),
            "idle slot should have empty content"
        );
        assert!(
            state.slots[0].status_text().is_empty(),
            "idle slot should have empty status"
        );
    }

    #[test]
    fn slots_are_independent() {
        let mut state = State::new(vec!["cat".into()]);

        // Launch slot 0.
        state.slots[0].status = AgentStatus::Pending;
        let h0 = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((h0, vec![]));
        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));

        // Launch slot 1.
        state.slots[1].status = AgentStatus::Pending;
        let h1 = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[1].session_mailbox.lock().unwrap() = Some((h1, vec![]));
        let _ = state.update(Message::SessionSpawned(1));
        assert!(matches!(state.slots[1].status, AgentStatus::Ready(_)));

        // Kill slot 0 — slot 1 is unaffected.
        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        assert!(matches!(state.slots[1].status, AgentStatus::Ready(_)));
    }

    #[test]
    fn select_slot_preserves_output() {
        let mut state = State::new(vec!["echo".into()]);
        // Mark both slots as Ready so SelectSlot doesn't auto-launch (which clears output).
        state.slots[0].status = AgentStatus::Ready(1);
        state.slots[1].status = AgentStatus::Ready(2);
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: b"slot0 output".to_vec(),
        });
        let _ = state.update(Message::OutputChunk {
            slot: 1,
            data: b"slot1 output".to_vec(),
        });

        let _ = state.update(Message::SelectSlot(1));
        assert_eq!(state.panel, Some(PanelContent::Agent(1)));
        assert!(state.slots[0].content_text().contains("slot0 output"));
        assert!(state.slots[1].content_text().contains("slot1 output"));
    }

    // ── ctrl_split_point tests ──────────────────────────────────────────

    #[test]
    fn ctrl_split_pure_text_no_split() {
        assert_eq!(ctrl_split_point(b"hello world"), 11);
    }

    #[test]
    fn ctrl_split_pure_control_chars() {
        // All control chars → split == 0 (caller sends as-is)
        assert_eq!(ctrl_split_point(b"\r\n"), 0);
        assert_eq!(ctrl_split_point(b"\x03"), 0); // Ctrl-C
    }

    #[test]
    fn ctrl_split_text_with_trailing_cr() {
        // "hello\r" → split at 5, text="hello", tail="\r"
        assert_eq!(ctrl_split_point(b"hello\r"), 5);
    }

    #[test]
    fn ctrl_split_text_with_trailing_cr_lf() {
        assert_eq!(ctrl_split_point(b"hello\r\n"), 5);
    }

    #[test]
    fn ctrl_split_tab_not_treated_as_control() {
        // Tab (0x09) is excluded from the control char set.
        assert_eq!(ctrl_split_point(b"hello\t"), 6);
        assert_eq!(ctrl_split_point(b"\t"), 1);
    }

    #[test]
    fn ctrl_split_tab_before_cr() {
        // "hello\t\r" → tab stops the reverse scan, so only \r is trailing.
        // Split at 6: send "hello\t", defer "\r".
        assert_eq!(ctrl_split_point(b"hello\t\r"), 6);
    }

    #[test]
    fn ctrl_split_empty_input() {
        assert_eq!(ctrl_split_point(b""), 0);
    }

    #[test]
    fn ctrl_split_multiple_trailing_control() {
        // Ctrl-C followed by CR
        assert_eq!(ctrl_split_point(b"text\x03\r"), 4);
    }

    // ── Negative / edge-case tests ──────────────────────────────────────

    #[test]
    fn out_of_bounds_slot_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        // All slot-targeted messages with an out-of-bounds index should be no-ops.
        let _ = state.update(Message::Launch(99));
        let _ = state.update(Message::Kill(99));
        let _ = state.update(Message::OutputChunk { slot: 99, data: vec![1] });
        let _ = state.update(Message::SendInput(99, "x".into()));
        // If we got here without panicking, bounds check works.
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn double_launch_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::Launch(0));
        assert_eq!(state.slots[0].status, AgentStatus::Pending);
        // Second launch while pending should be ignored.
        let _ = state.update(Message::Launch(0));
        assert_eq!(state.slots[0].status, AgentStatus::Pending);
    }

    #[test]
    fn session_spawned_without_mailbox_returns_to_idle() {
        let mut state = State::new(vec!["echo".into()]);
        state.slots[0].status = AgentStatus::Pending;
        // SessionSpawned with empty mailbox should fall back to idle.
        let _ = state.update(Message::SessionSpawned(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn send_input_without_session_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        // No session → send_input should not panic.
        let _ = state.update(Message::SendInput(0, "hello\r".into()));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn pty_keystroke_without_session_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        // No session → PtyKeystroke should not panic.
        let _ = state.update(Message::PtyKeystroke("\x03".into()));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn detect_permission_mode_parses_status_text() {
        assert_eq!(
            detect_permission_mode("▶▶ plan mode on (shift+tab to change)\n1234 tokens"),
            Some(PermissionMode::Plan),
        );
        assert_eq!(
            detect_permission_mode("▶▶ accept edits on (shift+tab)\n5678 tokens"),
            Some(PermissionMode::AcceptEdits),
        );
        assert_eq!(
            detect_permission_mode("▶▶ bypass permissions on (shift+tab)\n9999 tokens"),
            Some(PermissionMode::BypassPermissions),
        );
        // Default mode (no indicator) → None.
        assert_eq!(detect_permission_mode("1234 tokens"), None);
    }

    #[test]
    fn filter_mode_line_strips_only_mode_line() {
        let status = "▶▶ plan mode on (shift+tab to change)\n1234 tokens";
        let filtered = filter_mode_line(status);
        assert_eq!(filtered.trim(), "1234 tokens");
    }

    // ── Keyboard feature tests ──────────────────────────────────────────

    #[test]
    fn switch_slot_wraps_backward_from_zero() {
        let mut state = State::new(vec!["echo".into()]);
        let last = state.slots.len() - 1;
        // Mark both slots Ready to prevent auto-launch side effects.
        state.slots[0].status = AgentStatus::Ready(1);
        state.slots[last].status = AgentStatus::Ready(2);
        // Start at slot 0. SwitchSlot(-1) computes new_idx = last via
        // rem_euclid and returns Task::done(SelectSlot(new_idx)) without mutating
        // state. Drive the resulting SelectSlot manually, as Iced's executor would.
        let _ = state.update(Message::SwitchSlot(-1));
        let _ = state.update(Message::SelectSlot(last));
        assert_eq!(state.panel, Some(PanelContent::Agent(last)));
    }

    #[test]
    fn switch_slot_wraps_forward_from_last() {
        let mut state = State::new(vec!["echo".into()]);
        let last = state.slots.len() - 1;
        // Mark both slots Ready to prevent auto-launch side effects.
        state.slots[0].status = AgentStatus::Ready(1);
        state.slots[last].status = AgentStatus::Ready(2);
        // Place panel at the last slot; SwitchSlot(1) wraps to 0.
        state.panel = Some(PanelContent::Agent(last));
        let _ = state.update(Message::SwitchSlot(1));
        let _ = state.update(Message::SelectSlot(0));
        assert_eq!(state.panel, Some(PanelContent::Agent(0)));
    }

    #[test]
    fn select_slot_toggle_closes_panel() {
        let mut state = State::new(vec!["echo".into()]);
        // Mark slot 0 Ready to avoid auto-launch.
        state.slots[0].status = AgentStatus::Ready(1);
        // Open the panel on slot 0.
        state.panel = Some(PanelContent::Agent(0));
        // SelectSlot on the already-active open slot should close the panel.
        let _ = state.update(Message::SelectSlot(0));
        assert_eq!(state.panel, None, "panel should be closed after toggle-select on active slot");
    }

    #[test]
    fn close_panel_is_idempotent() {
        let mut state = State::new(vec!["echo".into()]);
        // panel is None at construction — ClosePanel should be a safe no-op.
        assert_eq!(state.panel, None);
        let _ = state.update(Message::ClosePanel);
        assert_eq!(state.panel, None, "ClosePanel on already-closed panel should leave state unchanged");
    }

    #[test]
    fn select_any_slot_opens_when_panel_closed() {
        let mut state = State::new(vec!["echo".into()]);
        // Mark slot 0 Ready to avoid auto-launch.
        state.slots[0].status = AgentStatus::Ready(1);
        state.panel = None;
        // SelectAnySlot returns Task::done(SelectSlot(0)) when the panel is closed.
        // Drive the resulting SelectSlot manually.
        let _ = state.update(Message::SelectAnySlot);
        let _ = state.update(Message::SelectSlot(0));
        assert_eq!(state.panel, Some(PanelContent::Agent(0)),
            "panel should be open after SelectAnySlot when previously closed");
    }

    #[test]
    fn select_any_slot_is_noop_when_panel_open() {
        let mut state = State::new(vec!["echo".into()]);
        // Mark slot 1 Ready so selecting it does not trigger auto-launch.
        state.slots[1].status = AgentStatus::Ready(2);
        // Open the panel on slot 1.
        state.panel = Some(PanelContent::Agent(1));
        // SelectAnySlot when panel is already open should return Task::none().
        let _ = state.update(Message::SelectAnySlot);
        assert_eq!(state.panel, Some(PanelContent::Agent(1)), "panel should remain open");
    }

    // ── key_to_terminal_seq tests ─────────────────────────────────────────

    fn named_key(named: keyboard::key::Named) -> keyboard::Key {
        keyboard::Key::Named(named)
    }

    fn char_key(c: &str) -> keyboard::Key {
        keyboard::Key::Character(c.into())
    }

    fn no_mods() -> keyboard::Modifiers {
        keyboard::Modifiers::empty()
    }

    #[test]
    fn key_enter() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Enter),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\r"));
    }

    #[test]
    fn key_backspace() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Backspace),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x7f"));
    }

    #[test]
    fn key_ctrl_c() {
        let seq = key_to_terminal_seq(
            &char_key("c"),
            keyboard::Modifiers::CTRL,
            Some("c"),
        );
        assert_eq!(seq.as_deref(), Some("\x03"));
    }

    #[test]
    fn key_ctrl_a() {
        let seq = key_to_terminal_seq(
            &char_key("a"),
            keyboard::Modifiers::CTRL,
            Some("a"),
        );
        assert_eq!(seq.as_deref(), Some("\x01"));
    }

    #[test]
    fn key_arrow_up() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::ArrowUp),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[A"));
    }

    #[test]
    fn key_arrow_down() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::ArrowDown),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[B"));
    }

    #[test]
    fn key_arrow_right() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::ArrowRight),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[C"));
    }

    #[test]
    fn key_arrow_left() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::ArrowLeft),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[D"));
    }

    #[test]
    fn key_escape() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Escape),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b"));
    }

    #[test]
    fn key_tab() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Tab),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\t"));
    }

    #[test]
    fn key_shift_tab() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Tab),
            keyboard::Modifiers::SHIFT,
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[Z"));
    }

    #[test]
    fn key_printable_char() {
        let seq = key_to_terminal_seq(
            &char_key("a"),
            no_mods(),
            Some("a"),
        );
        assert_eq!(seq.as_deref(), Some("a"));
    }

    #[test]
    fn key_printable_shifted() {
        // Shift+a produces "A" in the text field.
        let seq = key_to_terminal_seq(
            &char_key("a"),
            keyboard::Modifiers::SHIFT,
            Some("A"),
        );
        assert_eq!(seq.as_deref(), Some("A"));
    }

    #[test]
    fn key_alt_prefixes_with_esc() {
        let seq = key_to_terminal_seq(
            &char_key("x"),
            keyboard::Modifiers::ALT,
            Some("x"),
        );
        assert_eq!(seq.as_deref(), Some("\x1bx"));
    }

    #[test]
    fn key_cmd_combo_returns_none() {
        // Cmd+S should not produce terminal output.
        let seq = key_to_terminal_seq(
            &char_key("s"),
            keyboard::Modifiers::COMMAND,
            Some("s"),
        );
        assert!(seq.is_none(), "Cmd combos should be None");
    }

    #[test]
    fn key_modifier_only_returns_none() {
        // Bare Shift press produces no terminal output.
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Shift),
            keyboard::Modifiers::SHIFT,
            None,
        );
        assert!(seq.is_none(), "modifier-only keys should be None");
    }

    #[test]
    fn key_space() {
        // Space is Named::Space in winit — must fall through to the text field.
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Space),
            no_mods(),
            Some(" "),
        );
        assert_eq!(seq.as_deref(), Some(" "));
    }

    #[test]
    fn key_delete() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::Delete),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1b[3~"));
    }

    #[test]
    fn key_home_end() {
        assert_eq!(
            key_to_terminal_seq(&named_key(keyboard::key::Named::Home), no_mods(), None).as_deref(),
            Some("\x1b[H"),
        );
        assert_eq!(
            key_to_terminal_seq(&named_key(keyboard::key::Named::End), no_mods(), None).as_deref(),
            Some("\x1b[F"),
        );
    }

    #[test]
    fn key_f1() {
        let seq = key_to_terminal_seq(
            &named_key(keyboard::key::Named::F1),
            no_mods(),
            None,
        );
        assert_eq!(seq.as_deref(), Some("\x1bOP"));
    }

    #[test]
    fn pty_keystroke_requires_agent_panel() {
        let mut state = State::new(vec!["cat".into()]);
        state.slots[0].status = AgentStatus::Pending;
        let h = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((h, vec![]));
        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));

        // Panel closed → keystroke should be silently dropped.
        state.panel = None;
        let _ = state.update(Message::PtyKeystroke("a".into()));
        // No panic, no side effects — just confirm the session is still alive.
        assert!(state.slots[0].session.is_some());
    }

    // ── Production panel / dynamic slot tests ─────────────────────────────

    #[test]
    fn train_unit_creates_new_slot() {
        let mut state = State::new(vec!["echo".into()]);
        let initial_len = state.slots.len();
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        assert_eq!(state.slots.len(), initial_len + 1);
        assert_eq!(state.slots.last().unwrap().model_tier, ModelTier::Sonnet);
    }

    #[test]
    fn train_unit_auto_launches() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        let new_idx = state.slots.len() - 1;
        assert_eq!(state.slots[new_idx].status, AgentStatus::Pending);
        assert_eq!(state.slots[new_idx].model_tier, ModelTier::Sonnet);
    }

    #[test]
    fn remove_idle_slot() {
        let mut state = State::new(vec!["echo".into()]);
        let initial_len = state.slots.len();
        // Add a slot and keep it idle (manually reset from Pending).
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        state.slots.last_mut().unwrap().status = AgentStatus::Idle;
        assert_eq!(state.slots.len(), initial_len + 1);

        let remove_idx = state.slots.len() - 1;
        let _ = state.update(Message::RemoveSlot(remove_idx));
        assert_eq!(state.slots.len(), initial_len);
    }

    #[test]
    fn remove_active_slot_refuses() {
        let mut state = State::new(vec!["echo".into()]);
        // Set slot 0 to Ready — should not be removable.
        state.slots[0].status = AgentStatus::Ready(1);
        let initial_len = state.slots.len();
        let _ = state.update(Message::RemoveSlot(0));
        assert_eq!(state.slots.len(), initial_len, "non-idle slot should not be removed");
    }

    #[test]
    fn select_town_centre_toggles_panel() {
        let mut state = State::new(vec!["echo".into()]);
        assert_eq!(state.panel, None);

        let _ = state.update(Message::SelectTownCentre);
        assert_eq!(state.panel, Some(PanelContent::TownCentre));

        let _ = state.update(Message::SelectTownCentre);
        assert_eq!(state.panel, None);
    }

    #[test]
    fn switch_slot_wraps_dynamic() {
        let mut state = State::new(vec!["echo".into()]);
        // Add a third slot.
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        state.slots.last_mut().unwrap().status = AgentStatus::Ready(3);
        // Mark existing slots Ready too.
        state.slots[0].status = AgentStatus::Ready(1);
        state.slots[1].status = AgentStatus::Ready(2);

        // Start from slot 2, wrap forward to 0.
        state.panel = Some(PanelContent::Agent(2));
        let _ = state.update(Message::SwitchSlot(1));
        let _ = state.update(Message::SelectSlot(0));
        assert_eq!(state.panel, Some(PanelContent::Agent(0)));
    }

    #[test]
    fn remove_slot_adjusts_panel_index() {
        let mut state = State::new(vec!["echo".into()]);
        // Add two more slots.
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        state.slots.last_mut().unwrap().status = AgentStatus::Idle;
        let _ = state.update(Message::TrainUnit(ModelTier::Sonnet));
        state.slots.last_mut().unwrap().status = AgentStatus::Ready(3);

        // Panel points to slot 3 (index 3).
        state.panel = Some(PanelContent::Agent(3));

        // Remove slot 2 (index 2, which is idle).
        let _ = state.update(Message::RemoveSlot(2));

        // Panel should shift down by 1.
        assert_eq!(state.panel, Some(PanelContent::Agent(2)));
    }
}
