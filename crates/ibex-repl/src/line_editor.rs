//! Interactive POSIX raw-mode line editor with persistent history, `Ctrl-R` search,
//! bracketed paste, multiline continuation, and Tab completion (with automatic non-TTY fallback).

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use crate::complete::CompletionResult;
#[cfg(unix)]
use crate::scan::highlight;

const MAX_HISTORY_ENTRIES: usize = 2000;
const MAX_HISTORY_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Persistent deduplicated command history (encodes newlines as `\n` on disk so multiline entries
/// round-trip cleanly across sessions).
#[derive(Clone, Debug, Default)]
pub struct History {
    entries: Vec<String>,
    path: Option<PathBuf>,
}

impl History {
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut entries = Vec::new();
        if let Some(ref p) = path
            && fs::metadata(p)
                .ok()
                .is_some_and(|m| m.len() <= MAX_HISTORY_FILE_BYTES)
            && let Ok(text) = fs::read_to_string(p)
        {
            for line in text.lines() {
                if !line.is_empty() {
                    entries.push(unescape_history_line(line));
                }
            }
            if entries.len() > MAX_HISTORY_ENTRIES {
                let drop_n = entries.len() - MAX_HISTORY_ENTRIES;
                entries.drain(..drop_n);
            }
        }
        Self { entries, path }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn push(&mut self, entry: &str) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.entries.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.entries.push(trimmed.to_string());
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            self.entries.remove(0);
        }
        if let Some(ref p) = self.path {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let mut opts = OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            if let Ok(mut f) = opts.open(p) {
                let _ = writeln!(f, "{}", escape_history_line(trimmed));
            }
        }
    }

    pub fn search_backward(&self, query: &str, start_idx: Option<usize>) -> Option<(usize, &str)> {
        if self.entries.is_empty() || query.is_empty() {
            return None;
        }
        let end = start_idx
            .map(|i| i.min(self.entries.len().saturating_sub(1)))
            .unwrap_or(self.entries.len() - 1);
        for i in (0..=end).rev() {
            if self.entries[i].contains(query) {
                return Some((i, &self.entries[i]));
            }
        }
        None
    }
}

fn escape_history_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape_history_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Outcome of reading one line from [`LineEditor`].
#[derive(Debug, Eq, PartialEq)]
pub enum ReadLineResult {
    Line(String),
    /// User pressed `Alt-Enter` / `Shift-Enter` to insert a literal newline and continue editing.
    ContinueLine(String),
    /// User pressed `Ctrl-C` to cancel the current buffer.
    Interrupted,
    /// `Ctrl-D` on empty line or EOF on stdin.
    Eof,
}

/// Interactive terminal line editor (raw mode on Unix TTYs, piped stdin fallback otherwise).
pub struct LineEditor {
    pub history: History,
    is_tty: bool,
    color: bool,
}

impl LineEditor {
    pub fn new(history_path: Option<PathBuf>, color: bool) -> Self {
        let is_tty = stdin_is_tty();
        Self {
            history: History::load(history_path),
            is_tty,
            color,
        }
    }

    pub fn is_tty(&self) -> bool {
        self.is_tty
    }

    pub fn save_session(&self, path: &Path, session_inputs: &[String]) -> io::Result<()> {
        let mut out = String::new();
        for item in session_inputs {
            out.push_str(item);
            if !item.ends_with('\n') {
                out.push('\n');
            }
        }
        fs::write(path, out)
    }

    /// Read a single line with prompt, editing, history navigation, and Tab completion. `context`
    /// has the earlier lines of the same input, because they can change the colors of this line.
    pub fn read_line<F>(
        &mut self,
        prompt: &str,
        context: &str,
        initial_indent: &str,
        mut completer: F,
    ) -> io::Result<ReadLineResult>
    where
        F: FnMut(&str, usize) -> CompletionResult,
    {
        if !self.is_tty {
            return read_piped_line();
        }
        #[cfg(unix)]
        {
            self.read_line_raw(prompt, context, initial_indent, &mut completer)
        }
        #[cfg(not(unix))]
        {
            let _ = (&prompt, &context, &initial_indent, &mut completer);
            read_piped_line()
        }
    }

    #[cfg(unix)]
    fn read_line_raw<F>(
        &mut self,
        prompt: &str,
        context: &str,
        initial_indent: &str,
        completer: &mut F,
    ) -> io::Result<ReadLineResult>
    where
        F: FnMut(&str, usize) -> CompletionResult,
    {
        let _raw = RawModeGuard::enter()?;
        let mut stdout = io::stdout();
        let mut stdin = io::stdin();

        let mut buf = initial_indent.to_string();
        let mut cursor = buf.len();
        let mut hist_pos: Option<usize> = None;
        let mut saved_draft = String::new();
        let mut in_paste = false;
        let mut view = LineView { cursor_row: 0, context: self.color.then_some(context) };

        let mut byte = [0u8; 1];
        loop {
            if !in_paste {
                view.draw(&mut stdout, terminal_width(), prompt, &buf, cursor)?;
            }
            let n = stdin.read(&mut byte)?;
            if n == 0 {
                return Ok(ReadLineResult::Eof);
            }
            let b = byte[0];

            match b {
                // Enter / CR
                b'\r' | b'\n' => {
                    if in_paste {
                        buf.insert(cursor, '\n');
                        cursor += 1;
                        continue;
                    }
                    view.draw(&mut stdout, terminal_width(), prompt, &buf, buf.len())?;
                    write!(stdout, "\r\n")?;
                    stdout.flush()?;
                    return Ok(ReadLineResult::Line(buf));
                }
                // Ctrl-C
                0x03 => {
                    view.draw(&mut stdout, terminal_width(), prompt, &buf, buf.len())?;
                    write!(stdout, "^C\r\n")?;
                    stdout.flush()?;
                    return Ok(ReadLineResult::Interrupted);
                }
                // Ctrl-D
                0x04 => {
                    if buf.is_empty() {
                        write!(stdout, "\r\n")?;
                        stdout.flush()?;
                        return Ok(ReadLineResult::Eof);
                    }
                    if cursor < buf.len() {
                        let next = next_char_boundary(&buf, cursor);
                        buf.drain(cursor..next);
                    }
                }
                // Backspace / Ctrl-H
                0x7f | 0x08 => {
                    if cursor > 0 {
                        let prev = prev_char_boundary(&buf, cursor);
                        buf.drain(prev..cursor);
                        cursor = prev;
                    }
                }
                // Tab -> completion (or literal spaces during paste)
                b'\t' => {
                    if in_paste {
                        buf.insert_str(cursor, "  ");
                        cursor += 2;
                        continue;
                    }
                    let res = completer(&buf, cursor);
                    if res.candidates.len() == 1 {
                        let replacement = &res.candidates[0];
                        buf.replace_range(res.replace_start..cursor, replacement);
                        cursor = res.replace_start + replacement.len();
                    } else if res.candidates.len() > 1 {
                        let common = res.common_prefix();
                        let current_slice = &buf[res.replace_start..cursor];
                        if common.len() > current_slice.len() {
                            buf.replace_range(res.replace_start..cursor, &common);
                            cursor = res.replace_start + common.len();
                        } else {
                            // Print aligned completion table below current line
                            view.draw(&mut stdout, terminal_width(), prompt, &buf, buf.len())?;
                            write!(stdout, "\r\n")?;
                            print_completion_columns(&mut stdout, &res.candidates, self.color)?;
                            view.cursor_row = 0;
                        }
                    }
                }
                // Ctrl-A (start of line)
                0x01 => {
                    cursor = 0;
                }
                // Ctrl-E (end of line)
                0x05 => {
                    cursor = buf.len();
                }
                // Ctrl-B (back one char)
                0x02 => {
                    if cursor > 0 {
                        cursor = prev_char_boundary(&buf, cursor);
                    }
                }
                // Ctrl-F (forward one char)
                0x06 => {
                    if cursor < buf.len() {
                        cursor = next_char_boundary(&buf, cursor);
                    }
                }
                // Ctrl-K (kill to end of line)
                0x0b => {
                    buf.truncate(cursor);
                }
                // Ctrl-U (kill to start of line)
                0x15 => {
                    buf.drain(..cursor);
                    cursor = 0;
                }
                // Ctrl-W (delete previous word)
                0x17 => {
                    let prev = prev_word_boundary(&buf, cursor);
                    buf.drain(prev..cursor);
                    cursor = prev;
                }
                // Ctrl-L (clear screen)
                0x0c => {
                    write!(stdout, "\x1b[2J\x1b[H")?;
                    view.cursor_row = 0;
                }
                // Ctrl-R (reverse incremental history search)
                0x12 => {
                    if let Some(selected) = self.reverse_search(&mut stdin, &mut stdout, &mut view)? {
                        buf = selected;
                        cursor = buf.len();
                    }
                }
                // Ctrl-P (previous history)
                0x10 => {
                    history_prev(&self.history, &mut hist_pos, &mut saved_draft, &mut buf, &mut cursor);
                }
                // Ctrl-N (next history)
                0x0e => {
                    history_next(&self.history, &mut hist_pos, &saved_draft, &mut buf, &mut cursor);
                }
                // Escape sequences (arrows, Home/End, Alt-B/F/Enter, Delete, bracketed paste)
                0x1b => {
                    let mut seq = [0u8; 1];
                    if stdin.read(&mut seq)? == 0 {
                        continue;
                    }
                    match seq[0] {
                        b'\r' | b'\n' => {
                            // Alt-Enter -> force multiline continuation
                            view.draw(&mut stdout, terminal_width(), prompt, &buf, buf.len())?;
                            write!(stdout, "\r\n")?;
                            stdout.flush()?;
                            return Ok(ReadLineResult::ContinueLine(buf));
                        }
                        b'b' | b'B' => {
                            cursor = prev_word_boundary(&buf, cursor);
                        }
                        b'f' | b'F' => {
                            cursor = next_word_boundary(&buf, cursor);
                        }
                        0x7f | 0x08 => {
                            let prev = prev_word_boundary(&buf, cursor);
                            buf.drain(prev..cursor);
                            cursor = prev;
                        }
                        b'[' => {
                            let csi = read_csi_sequence(&mut stdin)?;
                            match csi.as_str() {
                                "A" => {
                                    history_prev(
                                        &self.history,
                                        &mut hist_pos,
                                        &mut saved_draft,
                                        &mut buf,
                                        &mut cursor,
                                    );
                                }
                                "B" => {
                                    history_next(
                                        &self.history,
                                        &mut hist_pos,
                                        &saved_draft,
                                        &mut buf,
                                        &mut cursor,
                                    );
                                }
                                "C" => {
                                    if cursor < buf.len() {
                                        cursor = next_char_boundary(&buf, cursor);
                                    }
                                }
                                "D" => {
                                    if cursor > 0 {
                                        cursor = prev_char_boundary(&buf, cursor);
                                    }
                                }
                                "H" | "1~" => {
                                    cursor = 0;
                                }
                                "F" | "4~" => {
                                    cursor = buf.len();
                                }
                                "3~" => {
                                    if cursor < buf.len() {
                                        let next = next_char_boundary(&buf, cursor);
                                        buf.drain(cursor..next);
                                    }
                                }
                                "1;5C" | "1;3C" => {
                                    cursor = next_word_boundary(&buf, cursor);
                                }
                                "1;5D" | "1;3D" => {
                                    cursor = prev_word_boundary(&buf, cursor);
                                }
                                "13;2u" | "27;2;13~" => {
                                    // Shift-Enter in Kitty/xterm-modifyOtherKeys terminals
                                    view.draw(
                                        &mut stdout,
                                        terminal_width(),
                                        prompt,
                                        &buf,
                                        buf.len(),
                                    )?;
                                    write!(stdout, "\r\n")?;
                                    stdout.flush()?;
                                    return Ok(ReadLineResult::ContinueLine(buf));
                                }
                                "200~" => {
                                    in_paste = true;
                                }
                                "201~" => {
                                    in_paste = false;
                                }
                                _ => {}
                            }
                        }
                        b'O' => {
                            let mut k = [0u8; 1];
                            if stdin.read(&mut k)? > 0 {
                                match k[0] {
                                    b'H' => {
                                        cursor = 0;
                                    }
                                    b'F' => {
                                        cursor = buf.len();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                // Printable ASCII or UTF-8 multi-byte sequence
                b if b >= 0x20 => {
                    let ch = read_utf8_char(b, &mut stdin)?;
                    buf.insert(cursor, ch);
                    cursor += ch.len_utf8();
                    hist_pos = None;
                }
                _ => {}
            }
        }
    }

    #[cfg(unix)]
    fn reverse_search(
        &self,
        stdin: &mut io::Stdin,
        stdout: &mut io::Stdout,
        view: &mut LineView,
    ) -> io::Result<Option<String>> {
        let mut query = String::new();
        let mut match_idx: Option<usize> = None;

        loop {
            let found = self.history.search_backward(&query, match_idx);
            let matched_text = found.map(|(_, s)| s).unwrap_or("");
            let prompt = format!("(reverse-i-search)`{query}': ");
            view.draw(stdout, terminal_width(), &prompt, matched_text, matched_text.len())?;

            let mut byte = [0u8; 1];
            if stdin.read(&mut byte)? == 0 {
                return Ok(None);
            }
            match byte[0] {
                b'\r' | b'\n' => {
                    return Ok(found.map(|(_, s)| s.to_string()));
                }
                0x03 | 0x07 | 0x1b => {
                    return Ok(None);
                }
                0x12 => {
                    // Ctrl-R again -> search older entry
                    if let Some((idx, _)) = found
                        && idx > 0
                    {
                        match_idx = Some(idx - 1);
                    }
                }
                0x7f | 0x08 => {
                    query.pop();
                    match_idx = None;
                }
                b if b >= 0x20 => {
                    let ch = read_utf8_char(b, stdin)?;
                    query.push(ch);
                    match_idx = None;
                }
                _ => {}
            }
        }
    }
}

fn read_piped_line() -> io::Result<ReadLineResult> {
    let stdin = io::stdin();
    let mut line = String::new();
    let n = stdin.lock().read_line(&mut line)?;
    if n == 0 {
        return Ok(ReadLineResult::Eof);
    }
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    Ok(ReadLineResult::Line(line))
}

fn history_prev(
    history: &History,
    hist_pos: &mut Option<usize>,
    saved_draft: &mut String,
    buf: &mut String,
    cursor: &mut usize,
) {
    let entries = history.entries();
    if entries.is_empty() {
        return;
    }
    let next_idx = match *hist_pos {
        None => {
            *saved_draft = buf.clone();
            entries.len() - 1
        }
        Some(0) => 0,
        Some(i) => i - 1,
    };
    *hist_pos = Some(next_idx);
    *buf = entries[next_idx].clone();
    *cursor = buf.len();
}

fn history_next(
    history: &History,
    hist_pos: &mut Option<usize>,
    saved_draft: &str,
    buf: &mut String,
    cursor: &mut usize,
) {
    let Some(cur) = *hist_pos else {
        return;
    };
    let entries = history.entries();
    if cur + 1 < entries.len() {
        let next_idx = cur + 1;
        *hist_pos = Some(next_idx);
        *buf = entries[next_idx].clone();
    } else {
        *hist_pos = None;
        *buf = saved_draft.to_string();
    }
    *cursor = buf.len();
}

/// The prompt and the edited text, which can fill several rows of the terminal.
#[cfg(unix)]
#[derive(Default)]
struct LineView<'a> {
    /// The row of the cursor, counted from the row of the prompt.
    cursor_row: usize,
    /// The input before the edited text, or `None` if the text gets no colors.
    context: Option<&'a str>,
}

#[cfg(unix)]
impl LineView<'_> {
    /// Replace the rows of the last call. `cursor` is a byte offset in `text`.
    fn draw(
        &mut self,
        out: &mut impl Write,
        width: usize,
        prompt: &str,
        text: &str,
        cursor: usize,
    ) -> io::Result<()> {
        let display = |text: &str| text.replace('\n', " ↵ ");
        let prompt_len = visible_char_len(prompt);
        let len = prompt_len + display(text).chars().count();
        let cursor = prompt_len + display(&text[..cursor]).chars().count();
        let up = |rows: usize| match rows {
            0 => String::new(),
            _ => format!("\x1b[{rows}A"),
        };

        let colored = match self.context {
            // A dot command is not JavaScript.
            Some(context) if !(context.is_empty() && text.starts_with('.')) => {
                highlight(&format!("{context}{text}"), context.len())
            }
            _ => text.to_string(),
        };
        write!(out, "{}\r\x1b[J{prompt}{}", up(self.cursor_row), display(&colored))?;
        // A terminal starts the next row only when it gets the next character.
        if len > 0 && len.is_multiple_of(width) {
            write!(out, "\r\n")?;
        }
        self.cursor_row = cursor / width;
        write!(out, "{}\r", up(len / width - self.cursor_row))?;
        if !cursor.is_multiple_of(width) {
            write!(out, "\x1b[{}C", cursor % width)?;
        }
        out.flush()
    }
}

#[cfg(unix)]
fn visible_char_len(s: &str) -> usize {
    let mut count = 0;
    let mut in_esc = false;
    for ch in s.chars() {
        if in_esc {
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
        } else if ch == '\x1b' {
            in_esc = true;
        } else {
            count += 1;
        }
    }
    count
}

#[cfg(unix)]
fn print_completion_columns(
    stdout: &mut io::Stdout,
    candidates: &[String],
    color: bool,
) -> io::Result<()> {
    let term_width = terminal_width().max(40);
    let max_len = candidates.iter().map(|c| c.len()).max().unwrap_or(1);
    let col_width = (max_len + 2).min(term_width);
    let cols = (term_width / col_width).max(1);
    let show = candidates.len().min(80);
    for (idx, item) in candidates.iter().take(show).enumerate() {
        if color {
            write!(stdout, "\x1b[36m{item:<col_width$}\x1b[0m")?;
        } else {
            write!(stdout, "{item:<col_width$}")?;
        }
        if (idx + 1) % cols == 0 || idx + 1 == show {
            write!(stdout, "\r\n")?;
        }
    }
    if candidates.len() > show {
        write!(
            stdout,
            "... and {} more\r\n",
            candidates.len() - show
        )?;
    }
    stdout.flush()
}

#[cfg(unix)]
fn read_csi_sequence(stdin: &mut io::Stdin) -> io::Result<String> {
    let mut out = String::new();
    let mut b = [0u8; 1];
    for _ in 0..16 {
        if stdin.read(&mut b)? == 0 {
            break;
        }
        let ch = b[0] as char;
        out.push(ch);
        if (0x40..=0x7e).contains(&b[0]) {
            break;
        }
    }
    Ok(out)
}

#[cfg(unix)]
fn read_utf8_char(first: u8, stdin: &mut io::Stdin) -> io::Result<char> {
    let width = if first < 0x80 {
        return Ok(first as char);
    } else if (first & 0xE0) == 0xC0 {
        2
    } else if (first & 0xF0) == 0xE0 {
        3
    } else if (first & 0xF8) == 0xF0 {
        4
    } else {
        return Ok('\u{FFFD}');
    };
    let mut bytes = [0u8; 4];
    bytes[0] = first;
    stdin.read_exact(&mut bytes[1..width])?;
    Ok(std::str::from_utf8(&bytes[..width])
        .ok()
        .and_then(|s| s.chars().next())
        .unwrap_or('\u{FFFD}'))
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.saturating_sub(1);
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = (idx + 1).min(s.len());
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn prev_word_boundary(s: &str, cursor: usize) -> usize {
    let bytes = s.as_bytes();
    let mut i = cursor;
    while i > 0 && !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        i -= 1;
    }
    while i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        i -= 1;
    }
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_word_boundary(s: &str, cursor: usize) -> usize {
    let bytes = s.as_bytes();
    let mut i = cursor;
    while i < bytes.len() && !(bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub fn stdin_is_tty() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::isatty(libc::STDIN_FILENO) != 0 && libc::isatty(libc::STDOUT_FILENO) != 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

#[cfg(unix)]
fn terminal_width() -> usize {
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 {
            ws.ws_col as usize
        } else {
            80
        }
    }
}

#[cfg(unix)]
struct RawModeGuard {
    orig: libc::termios,
}

#[cfg(unix)]
impl RawModeGuard {
    fn enter() -> io::Result<Self> {
        unsafe {
            let mut orig: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut orig) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut raw = orig;
            raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
            raw.c_cflag |= libc::CS8;
            raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            // Enable bracketed paste so multi-line pastes insert cleanly.
            let _ = io::stdout().write_all(b"\x1b[?2004h");
            let _ = io::stdout().flush();
            Ok(Self { orig })
        }
    }
}

#[cfg(unix)]
impl Drop for RawModeGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = io::stdout().write_all(b"\x1b[?2004l");
            let _ = io::stdout().flush();
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &self.orig);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn draw_replaces_all_rows_of_a_long_line() {
        let mut view = LineView::default();
        let mut draw = |text: &str, cursor: usize| {
            let mut out = Vec::new();
            view.draw(&mut out, 10, "\x1b[32m>\x1b[0m ", text, cursor).unwrap();
            String::from_utf8(out).unwrap().replace("\x1b[32m>\x1b[0m ", "> ")
        };
        assert_eq!(draw("abc", 3), "\r\x1b[J> abc\r\x1b[5C");
        // The text fills the first row, so the cursor is at the start of the second row.
        assert_eq!(draw("abcdefgh", 8), "\r\x1b[J> abcdefgh\r\n\r");
        assert_eq!(draw("abcdefghi", 9), "\x1b[1A\r\x1b[J> abcdefghi\r\x1b[1C");
        // The cursor moves back to the first row.
        assert_eq!(draw("abcdefghi", 1), "\x1b[1A\r\x1b[J> abcdefghi\x1b[1A\r\x1b[3C");
        assert_eq!(draw("é\nb", 3), "\r\x1b[J> é ↵ b\r\x1b[6C");
        assert_eq!(draw("", 0), "\r\x1b[J> \r\x1b[2C");
    }

    #[test]
    fn draw_colors_code_but_not_dot_commands() {
        let draw = |context: &str, text: &str| {
            let mut out = Vec::new();
            let mut view = LineView { cursor_row: 0, context: Some(context) };
            view.draw(&mut out, 20, "> ", text, text.len()).unwrap();
            String::from_utf8(out).unwrap()
        };
        // The colors do not move the cursor.
        assert_eq!(draw("", "x = 12"), "\r\x1b[J> x = \x1b[33m12\x1b[0m\r\x1b[8C");
        assert_eq!(draw("`a\n", "b`"), "\r\x1b[J> \x1b[32mb`\x1b[0m\r\x1b[4C");
        assert_eq!(draw("", ".load 1.js"), "\r\x1b[J> .load 1.js\r\x1b[12C");
    }
}
