use crossterm::style::Color;

pub const PROMPT_COLOR: Color = Color::Blue;
pub const TOOL_COLOR: Color = Color::Yellow;
pub const ERROR_COLOR: Color = Color::Red;
pub const INFO_COLOR: Color = Color::DarkGrey;
pub const SUCCESS_COLOR: Color = Color::Green;
pub const WARNING_COLOR: Color = Color::Yellow;

/// Print colored text to stderr (for UI elements)
pub fn print_colored(text: &str, color: Color) {
    use crossterm::style::{Print, ResetColor, SetForegroundColor};
    use crossterm::ExecutableCommand;
    let mut stderr = std::io::stderr();
    let _ = stderr.execute(SetForegroundColor(color));
    let _ = stderr.execute(Print(text));
    let _ = stderr.execute(ResetColor);
}

/// Print a line with color to stderr
pub fn eprintln_colored(text: &str, color: Color) {
    print_colored(text, color);
    eprintln!();
}

/// Print a line with color to stdout
pub fn println_colored(text: &str, color: Color) {
    use crossterm::style::{Print, ResetColor, SetForegroundColor};
    use crossterm::ExecutableCommand;
    let mut stdout = std::io::stdout();
    let _ = stdout.execute(SetForegroundColor(color));
    let _ = stdout.execute(Print(text));
    let _ = stdout.execute(ResetColor);
    println!();
}
