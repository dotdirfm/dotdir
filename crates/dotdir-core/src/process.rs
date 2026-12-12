//! Process launch helpers shared by app and storage services.

use std::path::Path;
use std::process::Command;

/// Build a command that never opens a console window on Windows.
pub fn background_command(path: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
