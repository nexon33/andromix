use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::process::Command;

pub fn record_audio(duration_secs: u32) -> anyhow::Result<(String, String)> {
    let temp_dir = std::env::temp_dir();
    let file_path = temp_dir.join("andromix_voice.m4a");

    // Ensure any previous temp file is gone
    let _ = std::fs::remove_file(&file_path);

    let mut cmd = Command::new("termux-microphone-record");
    cmd.arg("-f")
        .arg(&file_path)
        .arg("-l")
        .arg(duration_secs.to_string());

    println!("🎙️ Recording for {} seconds...", duration_secs);

    let status = cmd.status()?;
    if !status.success() {
        anyhow::bail!("termux-microphone-record failed");
    }

    let data = std::fs::read(&file_path)?;
    let b64 = STANDARD.encode(&data);

    // Clean up
    let _ = std::fs::remove_file(&file_path);

    Ok((b64, "audio/mp4".to_string()))
}
