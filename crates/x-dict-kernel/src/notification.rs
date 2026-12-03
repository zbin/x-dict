//! Notification transport for the logged-in user.

use std::process::Command;

pub(crate) fn send(message: &str) -> Result<(), String> {
    let message = message.trim();
    if message.is_empty() || message.chars().count() > 240 || message.chars().any(char::is_control) {
        return Err("notification must contain 1–240 printable characters".to_owned());
    }
    let output = platform_command(message).output()
        .map_err(|error| format!("could not submit notification: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let detail = String::from_utf8_lossy(&output.stderr);
        Err(format!("notification was refused: {}", detail.trim()))
    }
}

#[cfg(target_os = "macos")]
fn platform_command(message: &str) -> Command {
    let mut command = Command::new("/usr/bin/osascript");
    command.args([
        "-e", "on run argv",
        "-e", "display notification (item 1 of argv) with title \"x-dict\"",
        "-e", "end run", "--", message,
    ]);
    command
}

#[cfg(not(target_os = "macos"))]
fn platform_command(message: &str) -> Command {
    let mut command = Command::new("notify-send");
    command.args(["--", "x-dict", message]);
    command
}
