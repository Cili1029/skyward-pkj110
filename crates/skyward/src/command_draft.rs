//! Hand a reviewed script to the interactive shell without feeding its contents
//! through the terminal's line editor (where, for example, Tab means completion).

use anyhow::{Context, Result};
use std::io::Write;
use std::path::Path;
use tempfile::{Builder, TempPath};

/// The runtime directory is in the recovery ramdisk. The shell opens the private
/// copy before unlinking it; the owner also cleans up if it never gets that far.
pub fn stage(dir: &Path, text: &str) -> Result<(TempPath, String)> {
    let mut file = Builder::new().prefix("terminal-").tempfile_in(dir).context("prepare terminal draft")?;
    let quoted = format!("'{}'", file.path().to_str().context("terminal draft path is not UTF-8")?.replace('\'', "'\\''"));
    writeln!(file, "command rm -f {quoted}").context("prepare draft cleanup")?;
    file.write_all(text.as_bytes()).context("write terminal draft")?;
    if !text.ends_with('\n') {
        file.write_all(b"\n").context("finish terminal draft")?;
    }
    Ok((file.into_temp_path(), format!(". {quoted}\r")))
}

// mksh excludes bytes between the Ctrl-A delimiters from its line width.
// OSC 133 A marks the primary prompt without changing the text on screen.
const MARK: &[u8] = b"\x1b]133;A\x07";
pub const PS1: &str = "\x01\r\x01\x1b]133;A\x07\x01${HOSTNAME}:${PWD:-?} # ";

/// Track the primary prompt configured by Shell::start, across PTY reads. A
/// foreground process group check alone also accepts shell builtins like `read`
/// and unfinished input at the continuation prompt.
pub struct Prompt {
    matched: usize,
    looking: bool,
    ready: bool,
}

impl Prompt {
    pub fn new() -> Self {
        Self { matched: 0, looking: true, ready: false }
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn input(&mut self, bytes: &[u8]) {
        self.ready = false;
        self.matched = 0;
        self.looking = matches!(bytes.last(), Some(b'\r' | b'\n' | 3 | 4));
    }

    pub fn output(&mut self, bytes: &[u8]) {
        if !self.looking {
            return;
        }
        for &byte in bytes {
            self.matched = if byte == MARK[self.matched] { self.matched + 1 } else { usize::from(byte == MARK[0]) };
            if self.matched == MARK.len() {
                self.ready = true;
                self.looking = false;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn only_a_fresh_primary_prompt_accepts_a_draft() {
        let mut prompt = Prompt::new();
        assert!(PS1.as_bytes().windows(MARK.len()).any(|w| w == MARK));
        prompt.output(&MARK[..3]);
        prompt.output(&MARK[3..]);
        assert!(prompt.ready());
        prompt.input(b"r");
        prompt.output(MARK); // Redrawing a partially typed line is not a new prompt.
        assert!(!prompt.ready());
        prompt.input(b"\r");
        prompt.output(b"\r\n> ");
        assert!(!prompt.ready());
        prompt.output(MARK);
        assert!(prompt.ready());
    }

    #[test]
    fn the_edit_runs_in_the_same_shell_and_the_private_copy_disappears() {
        let dir = tempfile::tempdir().unwrap();
        let (path, line) = stage(dir.path(), "  value='a b'\nprintf '%s\\n' \\\n\t\"$value\"\ncd /\nprintf last").unwrap();
        let command = format!("{}\nprintf '|%s|%s' \"$value\" \"$PWD\"", line.trim_end_matches('\r'));
        let output = Command::new("sh").arg("-c").arg(command).current_dir(dir.path()).output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(output.stdout, b"a b\nlast|a b|/");
        assert!(!path.exists());
    }
}
