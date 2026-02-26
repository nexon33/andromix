use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{
        Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
    Terminal,
};
use std::io;
use tokio::sync::mpsc;
use tui_textarea::TextArea;

// ── Shared types (used by main.rs and agent.rs) ─────────────────────────────

#[derive(Debug, Clone)]
pub struct ConfigState {
    pub model: String,
    pub safe_mode: bool,
    pub temperature: f32,
}

impl Default for ConfigState {
    fn default() -> Self {
        Self {
            model: "auto".to_string(),
            safe_mode: false,
            temperature: 0.7,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub enum AgentUpdate {
    TextDelta(String),
    ToolStart {
        name: String,
        id: String,
    },
    ToolDone {
        name: String,
        id: String,
        input: Option<serde_json::Value>,
        result: Option<String>,
        is_error: bool,
    },
    MessageComplete,
    Error(String),
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    Text(String),
    Image(String),
    Config(ConfigState),
}

// ── Message model ────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ToolCallInfo {
    pub name: String,
    pub id: String,
    pub input: Option<serde_json::Value>,
    pub result: Option<String>,
    pub is_error: bool,
    pub completed: bool,
}

#[derive(Debug, Clone)]
pub struct MessageEntry {
    pub role: String,
    pub content: String,
    pub is_tool: bool,
    pub tool_info: Option<ToolCallInfo>,
    pub timestamp: std::time::Instant,
}

impl MessageEntry {
    fn new(role: impl Into<String>, content: impl Into<String>, is_tool: bool) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            is_tool,
            tool_info: None,
            timestamp: std::time::Instant::now(),
        }
    }

    fn new_tool(name: String, id: String) -> Self {
        Self {
            role: "Tool".into(),
            content: format!("Running: {}", name),
            is_tool: true,
            tool_info: Some(ToolCallInfo {
                name: name.clone(),
                id,
                input: None,
                result: None,
                is_error: false,
                completed: false,
            }),
            timestamp: std::time::Instant::now(),
        }
    }
}

// ── Modal state ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Modal {
    None,
    Config,
    Errors,
    Search,
}

// ── Main TUI application ────────────────────────────────────────────────────

use std::time::Instant;

pub struct TerminalApp<'a> {
    // Input
    pub textarea: TextArea<'a>,
    input_height: u16,
    last_key_event_time: Instant,

    // Messages
    pub messages: Vec<MessageEntry>,
    pub current_ai_message: String,
    pub is_processing: bool,
    pub active_tool: Option<String>,

    // Scroll state (line-level within rendered output)
    scroll_offset: usize,
    rendered_line_count: usize,
    viewport_height: usize,
    auto_scroll: bool, // snap to bottom when new content arrives

    // Search
    search_query: String,
    search_matches: Vec<usize>, // indices into messages
    search_cursor: usize,

    // Errors
    pub error_count: usize,
    pub last_error: Option<String>,
    error_log: Vec<String>,

    // Config
    pub config_state: ConfigState,
    config_selection: usize,

    // Nano editor state
    cut_buffer: Vec<String>,

    // UI state
    modal: Modal,
    pub should_quit: bool,
    tick_count: u64,

    // Channels
    pub tx: mpsc::UnboundedSender<UiEvent>,
    pub rx: mpsc::UnboundedReceiver<AgentUpdate>,
}

impl<'a> TerminalApp<'a> {
    pub fn new(
        tx: mpsc::UnboundedSender<UiEvent>,
        rx: mpsc::UnboundedReceiver<AgentUpdate>,
    ) -> Self {
        Self {
            textarea: Self::make_textarea(),
            input_height: 3,
            last_key_event_time: Instant::now(),
            messages: Vec::new(),
            current_ai_message: String::new(),
            is_processing: false,
            active_tool: None,
            scroll_offset: 0,
            rendered_line_count: 0,
            viewport_height: 0,
            auto_scroll: true,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_cursor: 0,
            error_count: 0,
            last_error: None,
            error_log: Vec::new(),
            config_state: ConfigState::default(),
            config_selection: 0,
            cut_buffer: Vec::new(),
            modal: Modal::None,
            should_quit: false,
            tick_count: 0,
            tx,
            rx,
        }
    }

    fn make_textarea() -> TextArea<'a> {
        let mut ta = TextArea::default();
        ta.set_cursor_line_style(Style::default());
        ta.set_cursor_style(Style::default().add_modifier(Modifier::REVERSED));
        ta.set_placeholder_text("Type a message... (Enter=send, Shift+Enter=newline)");
        ta.set_block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(" Input "),
        );
        ta
    }

    // ── Event loop ───────────────────────────────────────────────────────

    pub async fn run(&mut self) -> io::Result<()> {
        // Install panic hook to restore terminal before printing the panic message.
        // Without this, a panic during TUI leaves the terminal in raw mode —
        // the shell becomes unusable until the user runs `reset`.
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Best-effort restore — ignore errors
            let _ = crossterm::terminal::disable_raw_mode();
            let _ = crossterm::execute!(
                std::io::stdout(),
                crossterm::event::DisableBracketedPaste,
                crossterm::cursor::Show,
                crossterm::terminal::LeaveAlternateScreen,
            );
            original_hook(info);
        }));

        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            crossterm::event::EnableBracketedPaste,
            crossterm::cursor::Hide,
        )?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;

        let result = self.event_loop(&mut terminal).await;

        // ALWAYS restore terminal state, even on error
        let _ = execute!(
            terminal.backend_mut(),
            crossterm::event::DisableBracketedPaste,
            crossterm::cursor::Show,
            LeaveAlternateScreen,
        );
        let _ = disable_raw_mode();

        result
    }

    async fn event_loop(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ) -> io::Result<()> {
        while !self.should_quit {
            terminal.draw(|f| self.ui(f))?;

            // Poll for events (non-blocking with short timeout for streaming)
            if event::poll(std::time::Duration::from_millis(16))? {
                match event::read()? {
                    Event::Key(key) => self.handle_key(key),
                    Event::Paste(content) => self.handle_paste(&content),
                    Event::Resize(_, _) => {
                        terminal.autoresize()?;
                    }
                    _ => {}
                }
            }

            // Drain agent updates
            while let Ok(update) = self.rx.try_recv() {
                self.handle_agent_update(update);
            }

            self.tick_count += 1;
        }
        Ok(())
    }

    // ── Key handling ─────────────────────────────────────────────────────

    fn handle_key(&mut self, key: KeyEvent) {
        // Modal-specific handling first
        match self.modal {
            Modal::Config => {
                self.handle_config_key(key);
                return;
            }
            Modal::Errors => {
                self.handle_errors_key(key);
                return;
            }
            Modal::Search => {
                self.handle_search_key(key);
                return;
            }
            Modal::None => {}
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        match key.code {
            // ── Nano keybindings ──
            KeyCode::Char('x') if ctrl => self.should_quit = true,
            KeyCode::Char('c') if ctrl => self.should_quit = true,
            KeyCode::Char('o') if ctrl => self.submit_input(),
            KeyCode::Char('k') if ctrl => self.cut_line(),
            KeyCode::Char('u') if ctrl => self.uncut_line(),
            KeyCode::Char('w') if ctrl => {
                self.modal = Modal::Search;
                self.search_query.clear();
            }

            // ── Submit / newline ──
            KeyCode::Enter if shift => {
                if !self.is_processing {
                    self.textarea.insert_newline();
                    self.adjust_input_height();
                }
            }
            KeyCode::Enter => {
                if !self.is_processing {
                    self.submit_input();
                }
            }

            // ── Chat scroll (PageUp/PageDown/Home/End for history) ──
            KeyCode::PageUp => {
                self.auto_scroll = false;
                self.scroll_offset = self
                    .scroll_offset
                    .saturating_sub(self.viewport_height.max(1));
            }
            KeyCode::PageDown => {
                self.scroll_offset = (self.scroll_offset + self.viewport_height.max(1))
                    .min(self.rendered_line_count.saturating_sub(1));
                if self.scroll_offset + self.viewport_height >= self.rendered_line_count {
                    self.auto_scroll = true;
                }
            }
            KeyCode::Home if ctrl => {
                self.scroll_offset = 0;
                self.auto_scroll = false;
            }
            KeyCode::End if ctrl => {
                self.auto_scroll = true;
            }

            // ── Arrow keys: scroll chat when not typing ──
            KeyCode::Up if ctrl => {
                self.auto_scroll = false;
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
            }
            KeyCode::Down if ctrl => {
                self.scroll_offset =
                    (self.scroll_offset + 1).min(self.rendered_line_count.saturating_sub(1));
                if self.scroll_offset + self.viewport_height >= self.rendered_line_count {
                    self.auto_scroll = true;
                }
            }

            // ── Function keys ──
            KeyCode::F(2) => self.modal = Modal::Config,
            KeyCode::F(12) => self.modal = Modal::Errors,

            // ── Esc: close modals or quit ──
            KeyCode::Esc => {
                if self.modal != Modal::None {
                    self.modal = Modal::None;
                } else {
                    self.should_quit = true;
                }
            }

            // ── Everything else goes to textarea ──
            _ => {
                if !self.is_processing {
                    let now = Instant::now();
                    let elapsed = now.duration_since(self.last_key_event_time);
                    self.last_key_event_time = now;

                    if elapsed < std::time::Duration::from_millis(10) {
                        // Likely a paste, treat enter as a newline
                        if key.code == KeyCode::Enter {
                            self.textarea.insert_newline();
                        } else {
                            self.textarea.input(key);
                        }
                    } else {
                        self.textarea.input(key);
                    }
                    self.adjust_input_height();
                }
            }
        }
    }

    fn handle_paste(&mut self, content: &str) {
        if self.is_processing || content.is_empty() {
            return;
        }

        const LARGE_PASTE_THRESHOLD: usize = 1_024 * 1_024; // 1MB

        if content.len() > LARGE_PASTE_THRESHOLD {
            // For very large pastes, reconstruct the textarea to avoid
            // O(n) insert into tui-textarea's Vec<String> backing store.
            let existing: String = self.textarea.lines().join("\n");
            let combined = if existing.trim().is_empty() {
                content.to_string()
            } else {
                format!("{}\n{}", existing, content)
            };
            let lines: Vec<String> = combined.lines().map(String::from).collect();
            self.textarea = TextArea::new(lines);
            // Re-apply styling after reconstruction
            self.textarea.set_cursor_line_style(Style::default());
            self.textarea
                .set_cursor_style(Style::default().add_modifier(Modifier::REVERSED));
            self.textarea.set_block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::DarkGray))
                    .title(" Input "),
            );
            self.textarea.move_cursor(tui_textarea::CursorMove::Bottom);
            self.textarea.move_cursor(tui_textarea::CursorMove::End);
        } else {
            // Single insert_str handles newlines internally — no need for
            // line-by-line loop. Disable undo history for medium pastes
            // to avoid recording one giant undo entry.
            let had_history = self.textarea.max_histories();
            if content.len() > 64 * 1024 {
                self.textarea.set_max_histories(0);
            }
            self.textarea.insert_str(content);
            if content.len() > 64 * 1024 {
                self.textarea.set_max_histories(had_history);
            }
        }

        self.adjust_input_height();
    }

    fn adjust_input_height(&mut self) {
        let lines = self.textarea.lines().len() as u16;
        self.input_height = lines.clamp(3, 12); // min 3, max 12 rows
    }

    // ── Nano operations ──────────────────────────────────────────────────

    fn cut_line(&mut self) {
        let (row, _) = self.textarea.cursor();
        let lines = self.textarea.lines();
        if row < lines.len() {
            let cut_line = lines[row].clone();
            self.cut_buffer.push(cut_line);
            self.textarea.move_cursor(tui_textarea::CursorMove::Head);
            self.textarea.delete_line_by_end();
            if self.textarea.lines().len() > 1 {
                self.textarea.delete_char();
            }
        }
    }

    fn uncut_line(&mut self) {
        // ^U = Paste: try system clipboard first (termux-clipboard-get),
        // fall back to nano cut-buffer if unavailable or empty.
        let sys = std::process::Command::new("termux-clipboard-get")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());

        if let Some(content) = sys.filter(|s| !s.trim().is_empty()) {
            self.textarea.insert_str(&content);
        } else {
            // Fallback: nano-style uncut from cut buffer
            for line in self.cut_buffer.clone() {
                self.textarea.insert_str(&line);
                self.textarea.insert_newline();
            }
        }
        self.adjust_input_height();
    }

    // ── Submit ───────────────────────────────────────────────────────────

    fn submit_input(&mut self) {
        if self.is_processing {
            return;
        }
        let input = self.textarea.lines().join("\n");
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return;
        }

        if trimmed.starts_with("/image ") {
            let path = trimmed.strip_prefix("/image ").unwrap().trim();
            self.messages.push(MessageEntry::new(
                "You",
                format!("[image: {}]", path),
                false,
            ));
            self.is_processing = true;
            self.current_ai_message.clear();
            let _ = self.tx.send(UiEvent::Image(path.to_string()));
        } else {
            self.messages.push(MessageEntry::new("You", trimmed, false));
            self.is_processing = true;
            self.current_ai_message.clear();
            let _ = self.tx.send(UiEvent::Text(input));
        }

        self.textarea = Self::make_textarea();
        self.input_height = 3;
        self.auto_scroll = true;
    }

    // ── Agent update handling ────────────────────────────────────────────

    fn handle_agent_update(&mut self, update: AgentUpdate) {
        match update {
            AgentUpdate::TextDelta(text) => {
                self.current_ai_message.push_str(&text);
            }
            AgentUpdate::ToolStart { name, id } => {
                self.active_tool = Some(name.clone());
                self.messages.push(MessageEntry::new_tool(name, id));
            }
            AgentUpdate::ToolDone {
                name,
                id,
                input,
                result,
                is_error,
            } => {
                self.active_tool = None;
                // Find matching tool entry by id
                if let Some(entry) =
                    self.messages.iter_mut().rev().find(|m| {
                        m.is_tool && m.tool_info.as_ref().map(|t| t.id.as_str()) == Some(&id)
                    })
                {
                    entry.content = if is_error {
                        format!("Error: {}", name)
                    } else {
                        format!("Done: {}", name)
                    };
                    if let Some(ref mut info) = entry.tool_info {
                        info.input = input;
                        info.result = result;
                        info.is_error = is_error;
                        info.completed = true;
                    }
                }
            }
            AgentUpdate::MessageComplete => {
                let msg = std::mem::take(&mut self.current_ai_message);
                if !msg.is_empty() {
                    self.messages.push(MessageEntry::new("Agent", msg, false));
                }
                self.is_processing = false;
                self.active_tool = None;
            }
            AgentUpdate::Error(err) => {
                self.error_count += 1;
                self.error_log.push(err.clone());
                self.last_error = Some(err.clone());
                self.messages.push(MessageEntry::new("Error", &err, false));
                self.is_processing = false;
                self.active_tool = None;
            }
        }
    }

    // ── Modal handlers ───────────────────────────────────────────────────

    fn handle_config_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::F(2) => self.modal = Modal::None,
            KeyCode::Up => {
                self.config_selection = if self.config_selection == 0 {
                    2
                } else {
                    self.config_selection - 1
                };
            }
            KeyCode::Down => {
                self.config_selection = if self.config_selection >= 2 {
                    0
                } else {
                    self.config_selection + 1
                };
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Enter => {
                self.cycle_config(key.code);
                let _ = self.tx.send(UiEvent::Config(self.config_state.clone()));
            }
            _ => {}
        }
    }

    fn handle_errors_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::F(12) => self.modal = Modal::None,
            _ => {}
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.modal = Modal::None;
                self.search_query.clear();
                self.search_matches.clear();
            }
            KeyCode::Enter => {
                self.execute_search();
                self.modal = Modal::None;
            }
            KeyCode::Backspace => {
                self.search_query.pop();
            }
            KeyCode::Char(c) => {
                self.search_query.push(c);
            }
            _ => {}
        }
    }

    fn execute_search(&mut self) {
        if self.search_query.is_empty() {
            return;
        }
        let query = self.search_query.to_lowercase();
        self.search_matches = self
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.content.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        self.search_cursor = 0;

        // Jump to first match
        if !self.search_matches.is_empty() {
            self.auto_scroll = false;
            // Rough estimate: scroll to message position
            let target_msg = self.search_matches[0];
            let approx_line = self.messages[..target_msg]
                .iter()
                .map(|m| m.content.lines().count() + 2)
                .sum::<usize>();
            self.scroll_offset = approx_line.saturating_sub(2);
        }
    }

    fn cycle_config(&mut self, code: KeyCode) {
        const MODELS: &[&str] = &[
            "auto",
            "claude",
            "gemini",
            "opus",
            "opus-4.6",
            "opus-4.6-ext",
        ];
        match self.config_selection {
            0 => {
                let idx = MODELS
                    .iter()
                    .position(|m| *m == self.config_state.model)
                    .unwrap_or(0);
                let next = if code == KeyCode::Left {
                    if idx == 0 {
                        MODELS.len() - 1
                    } else {
                        idx - 1
                    }
                } else {
                    (idx + 1) % MODELS.len()
                };
                self.config_state.model = MODELS[next].to_string();
            }
            1 => self.config_state.safe_mode = !self.config_state.safe_mode,
            2 => {
                if code == KeyCode::Left {
                    self.config_state.temperature = (self.config_state.temperature - 0.1).max(0.0);
                } else {
                    self.config_state.temperature = (self.config_state.temperature + 0.1).min(1.0);
                }
            }
            _ => {}
        }
    }

    // ── Rendering ────────────────────────────────────────────────────────

    fn ui(&mut self, f: &mut ratatui::Frame) {
        let area = f.area();

        // Main layout: [title] [chat+scrollbar] [input] [helpbar] [statusbar]
        let main_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),                 // Title bar
                Constraint::Min(4),                    // Chat area
                Constraint::Length(self.input_height), // Input area (dynamic)
                Constraint::Length(1),                 // Help bar
                Constraint::Length(1),                 // Status bar
            ])
            .split(area);

        self.render_title_bar(f, main_chunks[0]);
        self.render_chat(f, main_chunks[1]);
        self.render_input(f, main_chunks[2]);
        self.render_help_bar(f, main_chunks[3]);
        self.render_status_bar(f, main_chunks[4]);

        // Modals on top
        match self.modal {
            Modal::Config => self.render_config_modal(f, area),
            Modal::Errors => self.render_errors_modal(f, area),
            Modal::Search => self.render_search_modal(f, area),
            Modal::None => {}
        }

        // Tool execution indicator (non-blocking, inline in status bar)
    }

    fn render_title_bar(&self, f: &mut ratatui::Frame, area: Rect) {
        let model_display = match self.config_state.model.as_str() {
            "auto" => "Auto (Sonnet 4.6+Gemini)",
            "claude" => "Claude Sonnet 4.6",
            "gemini" => "Gemini 2.5 Pro",
            "opus" => "Claude Opus 4.6",
            "opus-4.6" => "Claude Opus 4.6",
            "opus-4.6-ext" => "Claude Opus 4.6",
            m => m,
        };

        let title_spans = vec![
            Span::styled(
                " Andromix ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("v{}", env!("CARGO_PKG_VERSION")),
                Style::default().fg(Color::DarkGray),
            ),
            Span::raw("  "),
            Span::styled(model_display, Style::default().fg(Color::Yellow)),
            Span::raw("  "),
            if self.is_processing {
                let spinner = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
                let idx = (self.tick_count / 2) as usize % spinner.len();
                Span::styled(
                    format!("{} Working...", spinner[idx]),
                    Style::default().fg(Color::Green),
                )
            } else {
                Span::styled("Ready", Style::default().fg(Color::DarkGray))
            },
        ];

        f.render_widget(
            Paragraph::new(Line::from(title_spans))
                .style(Style::default().bg(Color::Rgb(30, 30, 40))),
            area,
        );
    }

    fn render_chat(&mut self, f: &mut ratatui::Frame, area: Rect) {
        // Split area for chat content + scrollbar
        let chat_layout = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1), // scrollbar
            ])
            .split(area);

        let chat_area = chat_layout[0];
        let scrollbar_area = chat_layout[1];
        let content_width = chat_area.width.saturating_sub(2) as usize; // margin for padding
        self.viewport_height = chat_area.height as usize;

        // Build rendered lines with word wrap
        let mut lines: Vec<Line> = Vec::new();

        for (msg_idx, msg) in self.messages.iter().enumerate() {
            let is_search_hit = self.search_matches.contains(&msg_idx);

            // Role header
            let (role_style, prefix) = match msg.role.as_str() {
                "You" => (
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                    "You",
                ),
                "Agent" => (
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                    "Agent",
                ),
                "Tool" => (
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::DIM),
                    "Tool",
                ),
                "Error" => (
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    "Error",
                ),
                _ => (Style::default(), &*msg.role),
            };

            if msg.is_tool {
                if let Some(ref info) = msg.tool_info {
                    lines.extend(render_tool_call(info, content_width, self.tick_count));
                } else {
                    // Fallback for legacy tool messages without tool_info
                    let indicator = if msg.content.starts_with("Done:") {
                        "+"
                    } else {
                        ">"
                    };
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {} ", indicator),
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::DIM),
                        ),
                        Span::styled(msg.content.clone(), Style::default().fg(Color::DarkGray)),
                    ]));
                }
            } else {
                // Role label line
                let mut header_spans = vec![Span::styled(format!(" {} ", prefix), role_style)];
                if is_search_hit {
                    header_spans.push(Span::styled(
                        " [match]",
                        Style::default().fg(Color::Magenta),
                    ));
                }
                lines.push(Line::from(header_spans));

                // Content lines with word wrap
                let content_style = match msg.role.as_str() {
                    "You" => Style::default().fg(Color::White),
                    "Agent" => Style::default().fg(Color::White),
                    "Error" => Style::default().fg(Color::Red),
                    _ => Style::default(),
                };

                match msg.role.as_str() {
                    "Agent" => {
                        let md_lines = andromix_tui::markdown::markdown_to_lines(
                            &msg.content,
                            content_width.saturating_sub(4),
                        );
                        for md_line in md_lines {
                            let mut indented = vec![Span::raw("    ")];
                            for span in md_line.spans {
                                indented.push(Span::styled(span.content.to_string(), span.style));
                            }
                            lines.push(Line::from(indented));
                        }
                    }
                    _ => {
                        for content_line in msg.content.lines() {
                            let wrapped = word_wrap(content_line, content_width.saturating_sub(4));
                            for wl in wrapped {
                                lines.push(Line::from(Span::styled(
                                    format!("    {}", wl),
                                    content_style,
                                )));
                            }
                        }
                    }
                }

                // Spacer between messages
                lines.push(Line::from(""));
            }
        }

        // Streaming message
        if !self.current_ai_message.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(
                    " Agent ",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" (streaming)", Style::default().fg(Color::DarkGray)),
            ]));
            let md_lines = andromix_tui::markdown::markdown_to_lines(
                &self.current_ai_message,
                content_width.saturating_sub(4),
            );
            for md_line in md_lines {
                let mut indented = vec![Span::raw("    ")];
                for span in md_line.spans {
                    indented.push(Span::styled(span.content.to_string(), span.style));
                }
                lines.push(Line::from(indented));
            }
            // Blinking cursor
            let cursor = if self.tick_count % 6 < 3 { "_" } else { " " };
            lines.push(Line::from(Span::styled(
                format!("    {}", cursor),
                Style::default().fg(Color::Green),
            )));
        } else if self.is_processing {
            let spinner = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            let idx = (self.tick_count / 2) as usize % spinner.len();
            let tool_info = if let Some(ref tool) = self.active_tool {
                format!("  [{}]", tool)
            } else {
                String::new()
            };
            lines.push(Line::from(vec![
                Span::styled(
                    " Agent ",
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" {} thinking...{}", spinner[idx], tool_info),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
        }

        // Welcome message when empty
        if self.messages.is_empty() && !self.is_processing {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "    Welcome to Andromix",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "    Type a message below and press Enter to send.",
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(Span::styled(
                "    Shift+Enter for multi-line input.",
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(Span::styled(
                "    Ctrl+W to search, F2 for config, Esc to quit.",
                Style::default().fg(Color::DarkGray),
            )));
        }

        self.rendered_line_count = lines.len();

        // Auto-scroll: snap to bottom
        if self.auto_scroll {
            self.scroll_offset = self
                .rendered_line_count
                .saturating_sub(self.viewport_height);
        }

        // Clamp scroll
        let max_scroll = self
            .rendered_line_count
            .saturating_sub(self.viewport_height);
        if self.scroll_offset > max_scroll {
            self.scroll_offset = max_scroll;
        }

        let text = Text::from(lines);
        let para = Paragraph::new(text)
            .scroll((self.scroll_offset as u16, 0))
            .block(Block::default().borders(Borders::NONE));

        f.render_widget(para, chat_area);

        // Scrollbar
        if self.rendered_line_count > self.viewport_height {
            let mut scrollbar_state = ScrollbarState::new(self.rendered_line_count)
                .position(self.scroll_offset)
                .viewport_content_length(self.viewport_height);
            f.render_stateful_widget(
                Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .style(Style::default().fg(Color::DarkGray))
                    .begin_symbol(Some("^"))
                    .end_symbol(Some("v")),
                scrollbar_area,
                &mut scrollbar_state,
            );
        }
    }

    fn render_input(&self, f: &mut ratatui::Frame, area: Rect) {
        f.render_widget(&self.textarea, area);
    }

    fn render_help_bar(&self, f: &mut ratatui::Frame, area: Rect) {
        // Two-row nano-style shortcut bar (compressed to 1 row)
        let help_spans = vec![
            Span::styled(" ^X", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Exit "),
            Span::styled("Enter", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Send "),
            Span::styled("S+Ent", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Newline "),
            Span::styled("^K", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Cut "),
            Span::styled("^U", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Paste "),
            Span::styled("^W", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Search "),
            Span::styled("F2", Style::default().fg(Color::Black).bg(Color::White)),
            Span::raw(" Cfg "),
            Span::styled(
                "PgUp/Dn",
                Style::default().fg(Color::Black).bg(Color::White),
            ),
            Span::raw(" Scroll"),
        ];

        f.render_widget(
            Paragraph::new(Line::from(help_spans))
                .style(Style::default().bg(Color::Rgb(25, 25, 30))),
            area,
        );
    }

    fn render_status_bar(&self, f: &mut ratatui::Frame, area: Rect) {
        let cwd = std::env::current_dir()
            .map(|p| {
                let s = p.display().to_string();
                // Abbreviate home directory
                if let Ok(home) = std::env::var("HOME") {
                    if s.starts_with(&home) {
                        return format!("~{}", &s[home.len()..]);
                    }
                }
                s
            })
            .unwrap_or_else(|_| ".".to_string());

        let msg_count = self.messages.len();
        let scroll_pct = if self.rendered_line_count <= self.viewport_height {
            100
        } else {
            ((self.scroll_offset as f64 / (self.rendered_line_count - self.viewport_height) as f64)
                * 100.0) as usize
        };

        let left = format!(" {} ", cwd);
        let mid = if self.error_count > 0 {
            format!(" {} errors(F12) ", self.error_count)
        } else {
            String::new()
        };
        let right = format!(" {} msgs | {}% ", msg_count, scroll_pct);

        let left_len = left.len() as u16;
        let mid_len = mid.len() as u16;
        let right_len = right.len() as u16;
        let remaining = area.width.saturating_sub(left_len + mid_len + right_len);

        let status_layout = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_len.min(area.width / 2)),
                Constraint::Min(remaining),
                Constraint::Length(mid_len),
                Constraint::Length(right_len),
            ])
            .split(area);

        f.render_widget(
            Paragraph::new(left).style(
                Style::default()
                    .fg(Color::DarkGray)
                    .bg(Color::Rgb(20, 20, 25)),
            ),
            status_layout[0],
        );
        f.render_widget(
            Paragraph::new("").style(Style::default().bg(Color::Rgb(20, 20, 25))),
            status_layout[1],
        );
        if self.error_count > 0 {
            f.render_widget(
                Paragraph::new(mid).style(
                    Style::default()
                        .fg(Color::Red)
                        .bg(Color::Rgb(20, 20, 25))
                        .add_modifier(Modifier::BOLD),
                ),
                status_layout[2],
            );
        }
        f.render_widget(
            Paragraph::new(right)
                .style(Style::default().fg(Color::Cyan).bg(Color::Rgb(20, 20, 25))),
            status_layout[3],
        );
    }

    // ── Modals ───────────────────────────────────────────────────────────

    fn render_config_modal(&self, f: &mut ratatui::Frame, area: Rect) {
        let popup = centered_rect(50, 35, area);
        f.render_widget(Clear, popup);

        let block = Block::default()
            .title(" Configuration ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Blue));
        let inner = block.inner(popup);
        f.render_widget(block, popup);

        let items: Vec<ListItem> = vec![
            self.config_item(0, &format!("Model: {}", self.config_state.model)),
            self.config_item(
                1,
                &format!(
                    "Safe Mode: {}",
                    if self.config_state.safe_mode {
                        "ON"
                    } else {
                        "OFF"
                    }
                ),
            ),
            self.config_item(
                2,
                &format!("Temperature: {:.1}", self.config_state.temperature),
            ),
        ];

        let list = List::new(items).block(Block::default().borders(Borders::NONE));
        let list_area = inner.inner(Margin {
            vertical: 1,
            horizontal: 1,
        });
        f.render_widget(list, list_area);

        // Hint at bottom
        let hint_area = Rect::new(
            inner.x + 1,
            inner.bottom().saturating_sub(2),
            inner.width.saturating_sub(2),
            1,
        );
        f.render_widget(
            Paragraph::new(" Arrow keys to navigate, Enter to change, Esc to close")
                .style(Style::default().fg(Color::DarkGray)),
            hint_area,
        );
    }

    fn config_item(&self, idx: usize, label: &str) -> ListItem<'_> {
        let selected = self.config_selection == idx;
        let style = if selected {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        let arrow = if selected { " > " } else { "   " };
        ListItem::new(Line::from(vec![
            Span::styled(arrow, style),
            Span::styled(label.to_string(), style),
        ]))
    }

    fn render_errors_modal(&self, f: &mut ratatui::Frame, area: Rect) {
        let popup = centered_rect(70, 50, area);
        f.render_widget(Clear, popup);

        let block = Block::default()
            .title(format!(" Errors ({}) ", self.error_count))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Red));
        let inner = block.inner(popup);
        f.render_widget(block, popup);

        let error_text = if self.error_log.is_empty() {
            "No errors recorded.".to_string()
        } else {
            self.error_log
                .iter()
                .rev()
                .take(20)
                .enumerate()
                .map(|(i, e)| format!("{}. {}", i + 1, e))
                .collect::<Vec<_>>()
                .join("\n\n")
        };

        f.render_widget(
            Paragraph::new(error_text)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(Color::White)),
            inner.inner(Margin {
                vertical: 1,
                horizontal: 1,
            }),
        );
    }

    fn render_search_modal(&self, f: &mut ratatui::Frame, area: Rect) {
        let popup_width = 50u16.min(area.width.saturating_sub(4));
        let popup = Rect::new(
            (area.width - popup_width) / 2,
            area.height / 3,
            popup_width,
            3,
        );
        f.render_widget(Clear, popup);

        let block = Block::default()
            .title(" Search (Enter to find, Esc to cancel) ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Magenta));
        let inner = block.inner(popup);
        f.render_widget(block, popup);

        let cursor = if self.tick_count % 6 < 3 { "_" } else { " " };
        f.render_widget(
            Paragraph::new(format!("{}{}", self.search_query, cursor))
                .style(Style::default().fg(Color::White)),
            inner,
        );
    }
}

// ── Tool call renderer ───────────────────────────────────────────────────────

fn render_tool_call(info: &ToolCallInfo, width: usize, tick: u64) -> Vec<Line<'static>> {
    let mut lines = Vec::new();

    // Status icon
    let (icon, icon_style) = if !info.completed {
        let spinner = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let idx = (tick / 2) as usize % spinner.len();
        (spinner[idx].to_string(), Style::default().fg(Color::Yellow))
    } else if info.is_error {
        ("✗".to_string(), Style::default().fg(Color::Red))
    } else {
        ("✓".to_string(), Style::default().fg(Color::Green))
    };

    // Tool emoji
    let tool_icon = match info.name.as_str() {
        "Read" | "read" => "📖",
        "Write" | "write" => "📝",
        "Edit" | "edit" => "✏️",
        "Bash" | "bash" => "💻",
        "Glob" | "glob" => "🔍",
        "Grep" | "grep" => "🔎",
        "Git" | "git" => "📦",
        "Tree" | "tree" => "🌳",
        _ => "🔧",
    };

    // Header line: status_icon tool_icon ToolName
    lines.push(Line::from(vec![
        Span::styled(format!("  {} ", icon), icon_style),
        Span::raw(format!("{} ", tool_icon)),
        Span::styled(
            info.name.clone(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    // Input params (compact)
    if let Some(ref input) = info.input {
        if let serde_json::Value::Object(map) = input {
            for (k, v) in map.iter() {
                let v_display = match v {
                    serde_json::Value::String(s) => {
                        let max = width.saturating_sub(12).saturating_sub(k.len());
                        if s.chars().count() > max {
                            let truncated: String = s.chars().take(max.saturating_sub(4)).collect();
                            format!("\"{}...\"", truncated)
                        } else {
                            format!("\"{}\"", s)
                        }
                    }
                    other => {
                        let s = other.to_string();
                        if s.len() > 40 {
                            let end = s
                                .char_indices()
                                .take_while(|(i, _)| *i < 37)
                                .last()
                                .map(|(i, c)| i + c.len_utf8())
                                .unwrap_or(0);
                            format!("{}...", &s[..end])
                        } else {
                            s
                        }
                    }
                };
                lines.push(Line::from(vec![
                    Span::raw("      ".to_string()),
                    Span::styled(format!("{}: ", k), Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        v_display,
                        Style::default()
                            .fg(Color::DarkGray)
                            .add_modifier(Modifier::DIM),
                    ),
                ]));
            }
        }
    }

    // Result (max 3 lines, truncated)
    if let Some(ref result) = info.result {
        let result_style = if info.is_error {
            Style::default().fg(Color::Red).add_modifier(Modifier::DIM)
        } else {
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::DIM)
        };
        let total_lines = result.lines().count();
        for line in result.lines().take(3) {
            let max_chars = width.saturating_sub(8);
            let display = if line.chars().count() > max_chars {
                let truncated: String = line.chars().take(max_chars.saturating_sub(3)).collect();
                format!("{}...", truncated)
            } else {
                line.to_string()
            };
            lines.push(Line::from(vec![
                Span::raw("      ".to_string()),
                Span::styled(display, result_style),
            ]));
        }
        if total_lines > 3 {
            lines.push(Line::from(Span::styled(
                format!("      ... ({} more lines)", total_lines - 3),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )));
        }
    }

    lines
}

// ── Utilities ────────────────────────────────────────────────────────────────

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

/// Simple word wrap that breaks on whitespace boundaries.
fn word_wrap(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return vec![text.to_string()];
    }
    if text.is_empty() {
        return vec![String::new()];
    }

    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0;

    for word in text.split_whitespace() {
        let word_width = word.chars().count();

        if current_width == 0 {
            // First word on line
            current = word.to_string();
            current_width = word_width;
        } else if current_width + 1 + word_width <= max_width {
            // Fits on current line
            current.push(' ');
            current.push_str(word);
            current_width += 1 + word_width;
        } else {
            // Wrap to next line
            lines.push(current);
            current = word.to_string();
            current_width = word_width;
        }
    }

    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }

    lines
}
