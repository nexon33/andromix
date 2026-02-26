use termimad::MadSkin;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

/// Render markdown text to the terminal
pub fn render_markdown(text: &str) {
    let skin = make_skin();
    skin.print_text(text);
}

/// Get a string with markdown rendered for terminal
pub fn render_markdown_to_string(text: &str) -> String {
    let skin = make_skin();
    skin.term_text(text).to_string()
}

fn make_skin() -> MadSkin {
    let mut skin = MadSkin::default();
    // Use terminal default colors for readability
    skin.bold.set_fg(termimad::crossterm::style::Color::White);
    skin.italic.set_fg(termimad::crossterm::style::Color::Cyan);
    skin.code_block
        .set_fg(termimad::crossterm::style::Color::Green);
    skin.inline_code
        .set_fg(termimad::crossterm::style::Color::Green);
    skin
}

// ---------------------------------------------------------------------------
// Ratatui-native markdown rendering
// ---------------------------------------------------------------------------

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static ThemeSet {
    static TS: OnceLock<ThemeSet> = OnceLock::new();
    TS.get_or_init(ThemeSet::load_defaults)
}

/// Convert markdown text into ratatui `Line` objects with proper styling.
///
/// Handles code fences, headers, blockquotes, lists, horizontal rules,
/// and inline formatting (`**bold**`, `*italic*`, `` `code` ``, `[link](url)`).
/// Tolerant of partial/malformed markdown for streaming use.
pub fn markdown_to_lines(text: &str, width: usize) -> Vec<Line<'static>> {
    let mut result: Vec<Line<'static>> = Vec::new();
    let mut in_code_block = false;
    let mut code_block_lang = String::new();
    let mut code_block_content: Vec<String> = Vec::new();

    for line in text.lines() {
        if in_code_block {
            if line.trim_start().starts_with("```") {
                // Closing fence — render the accumulated code block
                let rendered = highlight_code_block(&code_block_content, &code_block_lang, width);
                result.extend(rendered);
                in_code_block = false;
                code_block_lang.clear();
                code_block_content.clear();
            } else {
                code_block_content.push(line.to_string());
            }
        } else if line.trim_start().starts_with("```") {
            // Opening fence
            in_code_block = true;
            let trimmed = line.trim_start().trim_start_matches('`');
            code_block_lang = trimmed.trim().to_string();
            code_block_content.clear();
        } else {
            let lines = parse_markdown_line(line, width);
            result.extend(lines);
        }
    }

    // Unclosed code fence (streaming) — render what we have
    if in_code_block && !code_block_content.is_empty() {
        let rendered = highlight_code_block(&code_block_content, &code_block_lang, width);
        result.extend(rendered);
    }

    result
}

/// Parse a single non-code-block line of markdown into styled Lines.
fn parse_markdown_line(line: &str, width: usize) -> Vec<Line<'static>> {
    let trimmed = line.trim_start();

    // --- Headers ---
    if trimmed.starts_with('#') {
        let level = trimmed.chars().take_while(|&c| c == '#').count();
        if level >= 1 && level <= 6 {
            if let Some(rest) = trimmed.get(level..) {
                let header_text = rest.trim_start();
                if header_text.is_empty() && level <= 6 {
                    // bare `###` with no text — treat as empty header
                    return vec![Line::from("")];
                }
                let style = match level {
                    1 => Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                    2 => Style::default()
                        .fg(Color::Blue)
                        .add_modifier(Modifier::BOLD),
                    3 => Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                    _ => Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                };
                let mut out = Vec::with_capacity(2);
                out.push(Line::from(""));
                out.push(Line::from(Span::styled(header_text.to_string(), style)));
                return out;
            }
        }
    }

    // --- Blockquotes ---
    if trimmed.starts_with("> ") || trimmed == ">" {
        let content = if trimmed.len() > 2 { &trimmed[2..] } else { "" };
        let prefix = Span::styled(
            "\u{2502} ".to_string(),
            Style::default().fg(Color::DarkGray),
        );
        let text_span = Span::styled(
            content.to_string(),
            Style::default().add_modifier(Modifier::DIM),
        );
        return vec![Line::from(vec![prefix, text_span])];
    }

    // --- Horizontal rules ---
    if is_horizontal_rule(trimmed) {
        let rule_width = if width > 2 { width - 2 } else { width };
        let rule = "\u{2500}".repeat(rule_width);
        return vec![Line::from(Span::styled(
            rule,
            Style::default().fg(Color::DarkGray),
        ))];
    }

    // --- Bullet / numbered lists ---
    if let Some(content) = strip_list_marker(trimmed) {
        let prefix = Span::styled("  \u{2022} ".to_string(), Style::default().fg(Color::Cyan));
        let mut spans = vec![prefix];
        spans.extend(parse_inline_markdown(content));
        return wrap_spans_to_lines(spans, width);
    }

    // --- Regular paragraph ---
    let spans = parse_inline_markdown(line);
    wrap_spans_to_lines(spans, width)
}

/// Check if a trimmed line is a horizontal rule (---, ***, ___ with 3+ chars).
fn is_horizontal_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let first = chars[0];
    if first != '-' && first != '*' && first != '_' {
        return false;
    }
    chars.iter().all(|&c| c == first || c == ' ')
        && chars.iter().filter(|&&c| c == first).count() >= 3
}

/// Strip a list marker and return the remaining content, or None.
fn strip_list_marker(trimmed: &str) -> Option<&str> {
    // Unordered: - , * , +
    for prefix in &["- ", "* ", "+ "] {
        if trimmed.starts_with(prefix) {
            return Some(&trimmed[prefix.len()..]);
        }
    }
    // Ordered: 1. , 2. , etc.
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && trimmed.get(i..i + 2) == Some(". ") {
        return Some(&trimmed[i + 2..]);
    }
    None
}

// ---------------------------------------------------------------------------
// Inline markdown parser
// ---------------------------------------------------------------------------

/// Find a closing single-character marker (e.g. `*`, `` ` ``, `_`).
fn find_closing(chars: &[char], start: usize, marker: char) -> Option<usize> {
    for i in start..chars.len() {
        if chars[i] == marker {
            return Some(i);
        }
    }
    None
}

/// Find a closing double marker (e.g. `**`, `__`).
fn find_double_closing(chars: &[char], start: usize, marker: char) -> Option<usize> {
    if chars.len() < 2 {
        return None;
    }
    for i in start..chars.len() - 1 {
        if chars[i] == marker && chars[i + 1] == marker {
            return Some(i);
        }
    }
    None
}

/// Parse inline markdown formatting into styled Spans.
///
/// Handles: **bold**, *italic*, __bold__, _italic_, `code`, [text](url).
/// Unmatched markers are emitted as literal text.
pub fn parse_inline_markdown(text: &str) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    while i < len {
        let ch = chars[i];

        // --- Bold: ** or __ ---
        if (ch == '*' || ch == '_') && i + 1 < len && chars[i + 1] == ch {
            if let Some(close) = find_double_closing(&chars, i + 2, ch) {
                // Flush buffer
                if !buf.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut buf)));
                }
                let inner: String = chars[i + 2..close].iter().collect();
                spans.push(Span::styled(
                    inner,
                    Style::default().add_modifier(Modifier::BOLD),
                ));
                i = close + 2;
                continue;
            }
        }

        // --- Italic with * ---
        if ch == '*' {
            if let Some(close) = find_closing(&chars, i + 1, '*') {
                if close > i + 1 {
                    if !buf.is_empty() {
                        spans.push(Span::raw(std::mem::take(&mut buf)));
                    }
                    let inner: String = chars[i + 1..close].iter().collect();
                    spans.push(Span::styled(
                        inner,
                        Style::default().add_modifier(Modifier::ITALIC),
                    ));
                    i = close + 1;
                    continue;
                }
            }
        }

        // --- Italic with _ (only when not within a word) ---
        if ch == '_' {
            let prev_is_word = i > 0 && chars[i - 1].is_alphanumeric();
            if !prev_is_word {
                if let Some(close) = find_closing(&chars, i + 1, '_') {
                    let next_is_word = close + 1 < len && chars[close + 1].is_alphanumeric();
                    if close > i + 1 && !next_is_word {
                        if !buf.is_empty() {
                            spans.push(Span::raw(std::mem::take(&mut buf)));
                        }
                        let inner: String = chars[i + 1..close].iter().collect();
                        spans.push(Span::styled(
                            inner,
                            Style::default().add_modifier(Modifier::ITALIC),
                        ));
                        i = close + 1;
                        continue;
                    }
                }
            }
        }

        // --- Inline code ---
        if ch == '`' {
            if let Some(close) = find_closing(&chars, i + 1, '`') {
                if !buf.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut buf)));
                }
                let inner: String = chars[i + 1..close].iter().collect();
                spans.push(Span::styled(
                    inner,
                    Style::default().fg(Color::Green).bg(Color::Rgb(30, 40, 30)),
                ));
                i = close + 1;
                continue;
            }
        }

        // --- Links: [text](url) ---
        if ch == '[' {
            if let Some(close_bracket) = find_closing(&chars, i + 1, ']') {
                if close_bracket + 1 < len && chars[close_bracket + 1] == '(' {
                    if let Some(close_paren) = find_closing(&chars, close_bracket + 2, ')') {
                        if !buf.is_empty() {
                            spans.push(Span::raw(std::mem::take(&mut buf)));
                        }
                        let link_text: String = chars[i + 1..close_bracket].iter().collect();
                        spans.push(Span::styled(
                            link_text,
                            Style::default()
                                .fg(Color::Blue)
                                .add_modifier(Modifier::UNDERLINED),
                        ));
                        i = close_paren + 1;
                        continue;
                    }
                }
            }
        }

        // --- Literal character ---
        buf.push(ch);
        i += 1;
    }

    // Flush remaining buffer
    if !buf.is_empty() {
        spans.push(Span::raw(buf));
    }

    spans
}

// ---------------------------------------------------------------------------
// Syntax-highlighted code blocks
// ---------------------------------------------------------------------------

/// Render a code block with syntax highlighting into styled Lines.
fn highlight_code_block(lines: &[String], lang: &str, _width: usize) -> Vec<Line<'static>> {
    let ss = syntax_set();
    let ts = theme_set();
    let theme = &ts.themes["base16-ocean.dark"];
    let code_bg = Color::Rgb(25, 30, 40);

    let syntax = if lang.is_empty() {
        ss.find_syntax_plain_text()
    } else {
        ss.find_syntax_by_token(lang)
            .unwrap_or_else(|| ss.find_syntax_plain_text())
    };

    let mut result: Vec<Line<'static>> = Vec::new();

    // Top border with language label
    let label = if lang.is_empty() {
        "  \u{2504}\u{2504}\u{2504}\u{2504}\u{2504}".to_string()
    } else {
        format!("  \u{2504} {} \u{2504}", lang)
    };
    result.push(Line::from(Span::styled(
        label,
        Style::default().fg(Color::DarkGray).bg(code_bg),
    )));

    let mut highlighter = HighlightLines::new(syntax, theme);

    for line in lines {
        let regions = highlighter.highlight_line(line, ss).unwrap_or_default();

        let mut spans: Vec<Span<'static>> = Vec::new();
        // 2-space indent
        spans.push(Span::styled("  ".to_string(), Style::default().bg(code_bg)));

        for (style, text) in regions {
            let fg = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
            spans.push(Span::styled(
                text.to_string(),
                Style::default().fg(fg).bg(code_bg),
            ));
        }

        result.push(Line::from(spans));
    }

    // Bottom border
    result.push(Line::from(Span::styled(
        "  \u{2500}\u{2500}\u{2500}\u{2500}\u{2500}".to_string(),
        Style::default().fg(Color::DarkGray).bg(code_bg),
    )));

    result
}

// ---------------------------------------------------------------------------
// Word-wrap styled spans
// ---------------------------------------------------------------------------

/// Word-wrap a sequence of styled Spans to fit within max_width columns.
///
/// Breaks at spaces/hyphens when possible, hard-breaks words that exceed the width.
/// Returns at least one Line (possibly empty).
fn wrap_spans_to_lines(spans: Vec<Span<'static>>, max_width: usize) -> Vec<Line<'static>> {
    if max_width == 0 {
        return vec![Line::from("")];
    }

    // Flatten to (char, Style) pairs
    let mut flat: Vec<(char, Style)> = Vec::new();
    for span in &spans {
        let style = span.style;
        for ch in span.content.chars() {
            flat.push((ch, style));
        }
    }

    if flat.is_empty() {
        return vec![Line::from("")];
    }

    let mut result: Vec<Line<'static>> = Vec::new();
    let mut col = 0usize;
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut current_buf = String::new();
    let mut current_style: Option<Style> = None;

    // Flush the current text buffer into current_spans
    macro_rules! flush_buf {
        () => {
            if !current_buf.is_empty() {
                let s = current_style.unwrap_or_default();
                current_spans.push(Span::styled(std::mem::take(&mut current_buf), s));
            }
        };
    }

    // Emit the current line and start a new one
    macro_rules! emit_line {
        () => {
            flush_buf!();
            let line_spans = std::mem::take(&mut current_spans);
            result.push(Line::from(line_spans));
            col = 0;
            current_style = None;
        };
    }

    for &(ch, style) in &flat {
        // Track style changes
        if current_style.is_some() && current_style != Some(style) {
            flush_buf!();
        }
        current_style = Some(style);

        if ch == '\n' {
            emit_line!();
            continue;
        }

        if col >= max_width {
            // Try to find a word boundary to break at
            let break_pos = find_word_break(&current_buf);
            if let Some(pos) = break_pos {
                // Split the buffer at the break position
                let remainder = current_buf[pos..].to_string();
                current_buf.truncate(pos);
                // Remove trailing space at break point
                let trimmed = current_buf.trim_end().to_string();
                current_buf = trimmed;
                flush_buf!();
                let line_spans = std::mem::take(&mut current_spans);
                result.push(Line::from(line_spans));
                col = remainder.trim_start().len();
                current_buf = remainder.trim_start().to_string();
                current_style = Some(style);
            } else {
                // Hard break — no good word boundary
                emit_line!();
            }
        }

        current_buf.push(ch);
        col += 1;
    }

    // Flush whatever remains
    flush_buf!();
    if !current_spans.is_empty() {
        result.push(Line::from(current_spans));
    }

    if result.is_empty() {
        result.push(Line::from(""));
    }

    result
}

/// Find the last good word-break position in a buffer (space or after hyphen).
/// Returns byte offset to break at, or None if no good break found.
fn find_word_break(buf: &str) -> Option<usize> {
    let mut last_break = None;
    for (i, ch) in buf.char_indices() {
        if ch == ' ' {
            last_break = Some(i);
        } else if ch == '-' && i + 1 < buf.len() {
            last_break = Some(i + 1);
        }
    }
    // Only break if we'd leave at least a few chars on the first line
    if let Some(pos) = last_break {
        if pos > 0 {
            return Some(pos);
        }
    }
    None
}
