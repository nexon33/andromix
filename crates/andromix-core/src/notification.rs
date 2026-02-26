use std::process::Command;

pub fn send_notification(title: &str, content: &str) {
    let mut cmd = Command::new("termux-notification");
    cmd.arg("--title")
        .arg(title)
        .arg("--content")
        .arg(content)
        .arg("--id")
        .arg("andromix")
        .arg("--priority")
        .arg("high");

    // Spawn in background, don't wait
    let _ = cmd.spawn();
}

pub fn clear_notification() {
    let mut cmd = Command::new("termux-notification-remove");
    cmd.arg("andromix");
    let _ = cmd.spawn();
}
