use andromix_tui::input::InputHandler;
use std::io;

fn main() -> io::Result<()> {
    println!("Paste Detection Test");
    println!("====================");
    println!("Instructions:");
    println!("1. Copy multi-line content to your clipboard");
    println!("2. Paste it when prompted - it should auto-enable multi-line mode");
    println!("3. Type 'quit' to exit");
    println!("");

    let mut handler = InputHandler::new();

    loop {
        println!("Enter some text (try pasting multi-line content):");
        match handler.read_input("> ")? {
            andromix_tui::input::InputResult::Text(text) => {
                println!("You entered:");
                println!("=============");
                println!("{}", text);
                println!("=============");
                println!("Character count: {}", text.chars().count());
                println!("Line count: {}", text.lines().count());

                if text.trim().eq_ignore_ascii_case("quit") {
                    break;
                }
            }
            andromix_tui::input::InputResult::Cancelled => {
                println!("Cancelled");
                break;
            }
            _ => {}
        }
        println!("");
    }

    Ok(())
}
