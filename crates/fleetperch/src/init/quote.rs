//! Quoting the binary's path into the hook commands agents run through a shell, so any path
//! works: spaces, quotes, `$`, backticks.

use std::path::Path;

/// POSIX single-quoting: safe for any path, including spaces, `$` and quotes.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// PowerShell single-quoting (literal string; `'` doubles).
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// A hook command for agents that run it with the platform's default shell: `sh` on Unix;
/// `cmd.exe` or Git Bash on Windows, which both take a double-quoted program path (a Windows
/// path cannot contain `"`).
pub fn shell_command(exe: &Path, args: &str, windows: bool) -> String {
    let exe = exe.to_string_lossy();
    if windows {
        format!("\"{exe}\" {args}")
    } else {
        format!("{} {args}", sh_quote(&exe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_per_shell() {
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
        assert_eq!(ps_quote(r"C:\it's"), r"'C:\it''s'");
        assert_eq!(
            shell_command(
                Path::new("/home/x/$HOME`id`/fleetperch"),
                "hook gemini",
                false
            ),
            "'/home/x/$HOME`id`/fleetperch' hook gemini"
        );
        assert_eq!(
            shell_command(
                Path::new(r"C:\Program Files\fleetperch.exe"),
                "hook gemini",
                true
            ),
            r#""C:\Program Files\fleetperch.exe" hook gemini"#
        );
    }
}
