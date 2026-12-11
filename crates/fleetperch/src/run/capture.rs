//! Turns raw terminal bytes into text worth storing: escape sequences stripped, carriage-return
//! redraws collapsed, output batched into size-capped chunks, and typed lines recovered from
//! keystrokes. Everything here is pure and incremental, because reads split sequences anywhere.

/// Most text kept per chunk; anything beyond is counted and dropped until the next chunk.
pub const MAX_CHUNK: usize = 32 * 1024;
/// A partial last line is held back (it may still be redrawn) until it is this old.
pub const HOLD_PARTIAL_TICKS: u8 = 3;
/// Longest prompt line kept.
const MAX_LINE: usize = 8 * 1024;

/// Escape-sequence parser state, shared by output and input.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Esc {
    #[default]
    Ground,
    /// After ESC.
    Escape,
    /// ESC [ … final byte.
    Csi,
    /// ESC ] … BEL or ST, and ESC P / X / ^ / _ … ST.
    String,
    /// ESC inside a string: `\` ends it.
    StringEscape,
    /// ESC ( B and friends: one more byte.
    Charset,
}

/// What a byte means once escape sequences are filtered out.
enum Byte {
    Text(u8),
    /// Swallowed (part of an escape sequence, or a control we don't keep).
    Skip,
}

impl Esc {
    fn step(&mut self, b: u8) -> Byte {
        match *self {
            Esc::Ground => {
                if b == 0x1b {
                    *self = Esc::Escape;
                    Byte::Skip
                } else {
                    Byte::Text(b)
                }
            }
            Esc::Escape => {
                *self = match b {
                    b'[' => Esc::Csi,
                    b']' | b'P' | b'X' | b'^' | b'_' => Esc::String,
                    b'(' | b')' | b'*' | b'+' | b'#' | b'%' => Esc::Charset,
                    _ => Esc::Ground,
                };
                Byte::Skip
            }
            Esc::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    *self = Esc::Ground;
                }
                Byte::Skip
            }
            Esc::String => {
                match b {
                    0x07 => *self = Esc::Ground,
                    0x1b => *self = Esc::StringEscape,
                    _ => {}
                }
                Byte::Skip
            }
            Esc::StringEscape => {
                *self = if b == b'\\' { Esc::Ground } else { Esc::String };
                Byte::Skip
            }
            Esc::Charset => {
                *self = Esc::Ground;
                Byte::Skip
            }
        }
    }
}

/// Accumulates terminal output as plain text until [`OutputCapture::take`] cuts a chunk.
#[derive(Debug, Default)]
pub struct OutputCapture {
    esc: Esc,
    /// A `\r` was seen; a following `\n` makes it a line break, anything else a redraw.
    pending_cr: bool,
    buf: Vec<u8>,
    /// Bytes dropped because the chunk was full.
    dropped: usize,
    /// Consecutive takes that held back the same partial last line.
    held: u8,
    /// When the first byte of the current chunk arrived (epoch ms).
    pub first_ts: Option<i64>,
}

impl OutputCapture {
    pub fn feed(&mut self, bytes: &[u8], now: i64) {
        for &b in bytes {
            let Byte::Text(b) = self.esc.step(b) else {
                continue;
            };
            if self.pending_cr {
                self.pending_cr = false;
                if b != b'\n' {
                    // Carriage return without newline: the line is being redrawn.
                    let start = self.line_start();
                    self.buf.truncate(start);
                }
            }
            match b {
                b'\r' => self.pending_cr = true,
                b'\n' => {
                    self.trim_line_end();
                    self.push(b'\n', now);
                }
                b'\t' => self.push(b'\t', now),
                // Backspace: drop the previous character (cursor-left redraws are best effort).
                0x08 => self.backspace(),
                0x00..=0x1f | 0x7f => {}
                _ => self.push(b, now),
            }
        }
    }

    fn line_start(&self) -> usize {
        self.buf
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |i| i + 1)
    }

    fn push(&mut self, b: u8, now: i64) {
        if self.buf.len() >= MAX_CHUNK {
            self.dropped += 1;
            return;
        }
        if self.buf.is_empty() && self.first_ts.is_none() {
            self.first_ts = Some(now);
        }
        self.buf.push(b);
    }

    fn backspace(&mut self) {
        if self.buf.last().is_some_and(|&c| c != b'\n') {
            // Remove a whole UTF-8 character, not one byte of it.
            while let Some(c) = self.buf.pop() {
                if c & 0xc0 != 0x80 {
                    break;
                }
            }
        }
    }

    fn trim_line_end(&mut self) {
        while self.buf.last().is_some_and(|&c| c == b' ' || c == b'\t') {
            self.buf.pop();
        }
    }

    /// Whether the chunk is full and should be cut now rather than at the next tick.
    pub fn is_full(&self) -> bool {
        self.buf.len() >= MAX_CHUNK
    }

    /// Cut the text gathered so far. A partial last line is held back for a few ticks (it may be
    /// a prompt or spinner still being drawn) unless `final_take` or the chunk is full.
    /// Returns `None` when there is nothing but whitespace.
    pub fn take(&mut self, final_take: bool) -> Option<String> {
        let mut cut = self.buf.len();
        if !final_take && !self.is_full() {
            let start = self.line_start();
            if start < self.buf.len() && self.held < HOLD_PARTIAL_TICKS {
                self.held += 1;
                cut = start;
            }
        }
        // Never split a UTF-8 character: keep an incomplete trailing sequence for next time.
        if !final_take {
            cut = utf8_boundary(&self.buf[..cut]);
        }
        if cut == 0 && !(final_take && self.dropped > 0) {
            return None;
        }
        let rest = self.buf.split_off(cut);
        let raw = std::mem::replace(&mut self.buf, rest);
        if self.buf.is_empty() {
            self.held = 0;
        }
        let dropped = std::mem::take(&mut self.dropped);
        let ts = self.first_ts.take();
        if !self.buf.is_empty() {
            self.first_ts = ts;
        }
        let mut text = tidy(&String::from_utf8_lossy(&raw));
        if dropped > 0 {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("[… {dropped} more bytes of output not recorded]"));
        }
        (!text.trim().is_empty()).then_some(text)
    }
}

/// Length of the longest prefix that does not end inside a UTF-8 character.
fn utf8_boundary(b: &[u8]) -> usize {
    match std::str::from_utf8(b) {
        Ok(_) => b.len(),
        // An error with no length means the input ended mid-character.
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => b.len(),
    }
}

/// Trim blank lines at both ends and collapse runs of blank lines to one.
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line.trim_end());
    }
    out
}

/// Recovers the lines a person typed from raw keystrokes (best effort: it follows printable
/// keys, backspace, Ctrl-U and Ctrl-C, not cursor movement or history recall).
#[derive(Debug, Default)]
pub struct LineCapture {
    esc: Esc,
    line: Vec<u8>,
    /// Typed while the terminal was not echoing (a password prompt): never reported.
    hidden: bool,
}

impl LineCapture {
    /// Feed keystrokes. `hidden` says the program is reading without echo right now.
    /// Returns the lines completed by Enter, excluding hidden and blank ones.
    pub fn feed(&mut self, bytes: &[u8], hidden: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if hidden {
            self.hidden = true;
        }
        for &b in bytes {
            let Byte::Text(b) = self.esc.step(b) else {
                continue;
            };
            match b {
                b'\r' | b'\n' => {
                    let line = std::mem::take(&mut self.line);
                    let was_hidden = std::mem::replace(&mut self.hidden, hidden);
                    let text = String::from_utf8_lossy(&line).trim().to_owned();
                    if !was_hidden && !text.is_empty() {
                        lines.push(text);
                    }
                }
                0x7f | 0x08 => {
                    while let Some(c) = self.line.pop() {
                        if c & 0xc0 != 0x80 {
                            break;
                        }
                    }
                }
                // Ctrl-C and Ctrl-U abandon the line.
                0x03 | 0x15 => {
                    self.line.clear();
                    self.hidden = hidden;
                }
                b'\t' => self.push(b' '),
                0x00..=0x1f => {}
                _ => self.push(b),
            }
        }
        lines
    }

    fn push(&mut self, b: u8) {
        if self.line.len() < MAX_LINE {
            self.line.push(b);
        }
    }
}

/// Combine two echo samples (before and after the keys were written). Hidden if either says so;
/// `None` (don't record) only when neither could be read.
pub fn hidden_either(before: Option<bool>, after: Option<bool>) -> Option<bool> {
    match (before, after) {
        (None, None) => None,
        (b, a) => Some(b == Some(true) || a == Some(true)),
    }
}

/// First non-blank line, shortened for a one-line summary.
pub fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    fleetperch_core::truncate_chars(line.trim(), max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(chunks: &[&[u8]]) -> Option<String> {
        let mut c = OutputCapture::default();
        for ch in chunks {
            c.feed(ch, 1);
        }
        c.take(true)
    }

    #[test]
    fn strips_colors_cursor_moves_and_titles() {
        let raw =
            b"\x1b[1;32mok\x1b[0m done\r\n\x1b]0;my title\x07\x1b[2K\x1b[?25lnext\x1b(B line\r\n";
        assert_eq!(capture(&[raw]).as_deref(), Some("ok done\nnext line"));
    }

    #[test]
    fn handles_sequences_split_across_reads() {
        let out = capture(&[
            b"a\x1b",
            b"[3",
            b"1mb\x1b]8;;http://x\x1b",
            b"\\link\x1b]8;;\x1b\\\n",
        ]);
        assert_eq!(out.as_deref(), Some("ablink"));
    }

    #[test]
    fn carriage_return_redraws_replace_the_line() {
        let out = capture(&[b"progress 10%\rprogress 50%\rprogress 100%\r\nnext\n"]);
        assert_eq!(out.as_deref(), Some("progress 100%\nnext"));
        // A CR at the end of one read and LF at the start of the next is still a line break.
        assert_eq!(capture(&[b"a\r", b"\nb\n"]).as_deref(), Some("a\nb"));
    }

    #[test]
    fn backspace_removes_whole_characters() {
        assert_eq!(capture(&["héé\x08x\n".as_bytes()]).as_deref(), Some("héx"));
    }

    #[test]
    fn collapses_blank_lines_and_trailing_spaces() {
        let out = capture(&[b"\n\n a  \n\n\n\nb\t\n\n"]);
        assert_eq!(out.as_deref(), Some(" a\n\nb"));
        assert_eq!(capture(&[b"\x1b[2J\r\n  \n"]), None);
    }

    #[test]
    fn holds_a_partial_line_for_a_few_ticks() {
        let mut c = OutputCapture::default();
        c.feed(b"line one\nprompt> ", 5);
        assert_eq!(c.take(false).as_deref(), Some("line one"));
        for _ in 1..HOLD_PARTIAL_TICKS {
            assert_eq!(c.take(false), None);
        }
        assert_eq!(c.take(false).as_deref(), Some("prompt>"));
        assert_eq!(c.take(false), None);
    }

    #[test]
    fn keeps_utf8_split_across_reads() {
        let s = "€uro\n".as_bytes();
        let mut c = OutputCapture::default();
        c.feed(&s[..1], 1);
        assert_eq!(c.take(false), None);
        c.feed(&s[1..], 2);
        assert_eq!(c.take(false).as_deref(), Some("€uro"));
    }

    #[test]
    fn caps_chunk_size_and_says_so() {
        let mut c = OutputCapture::default();
        let big = vec![b'x'; MAX_CHUNK + 100];
        c.feed(&big, 1);
        assert!(c.is_full());
        let out = c.take(false).unwrap_or_default();
        assert!(out.len() < MAX_CHUNK + 100);
        assert!(out.ends_with("[… 100 more bytes of output not recorded]"));
        assert!(!c.is_full());
    }

    #[test]
    fn chunk_keeps_its_first_timestamp() {
        let mut c = OutputCapture::default();
        c.feed(b"a\n", 10);
        c.feed(b"b\n", 20);
        assert_eq!(c.first_ts, Some(10));
        assert!(c.take(false).is_some());
        assert_eq!(c.first_ts, None);
    }

    #[test]
    fn typed_lines_follow_editing_keys() {
        let mut l = LineCapture::default();
        assert!(l.feed(b"helo", false).is_empty());
        assert_eq!(l.feed(b"\x7flo world\r", false), vec!["hello world"]);
        assert_eq!(l.feed(b"junk\x15fix it\r", false), vec!["fix it"]);
        assert_eq!(l.feed(b"abc\x03\r", false), Vec::<String>::new());
        // Arrow keys and bracketed-paste markers are not text.
        assert_eq!(
            l.feed(b"\x1b[A\x1b[200~pasted\x1b[201~\r", false),
            vec!["pasted"]
        );
        assert_eq!(l.feed(b"  \r", false), Vec::<String>::new());
    }

    #[test]
    fn lines_typed_without_echo_are_never_reported() {
        let mut l = LineCapture::default();
        assert_eq!(l.feed(b"hunter2\r", true), Vec::<String>::new());
        // Echo was off for part of the line: still hidden.
        l.feed(b"sec", true);
        assert_eq!(l.feed(b"ret\r", false), Vec::<String>::new());
        assert_eq!(l.feed(b"visible\r", false), vec!["visible"]);
    }

    #[test]
    fn first_line_skips_blank_lines() {
        assert_eq!(first_line("\n  \n hello\nworld", 80), "hello");
        assert_eq!(first_line("abcdef", 3), "abc…");
    }

    #[test]
    fn hidden_if_either_echo_sample_says_so() {
        assert_eq!(hidden_either(None, None), None);
        assert_eq!(hidden_either(Some(false), Some(false)), Some(false));
        // Echo turned off right after the keys arrived (or just before).
        assert_eq!(hidden_either(Some(false), Some(true)), Some(true));
        assert_eq!(hidden_either(Some(true), Some(false)), Some(true));
        assert_eq!(hidden_either(None, Some(true)), Some(true));
        assert_eq!(hidden_either(Some(false), None), Some(false));
    }
}
