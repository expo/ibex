//! A tolerant JS/TS scanner for text that the user still types. The Oxc parser gives no tokens for
//! a program that it cannot parse. The result only selects terminal colors and tells if an input
//! continues on the next line.

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[90m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const MAGENTA: &str = "\x1b[35m";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TokenKind {
    Keyword,
    /// A number, or a name such as `true` and `undefined`.
    Constant,
    Name,
    String,
    /// Template text up to and including the next `${` or the last backtick. The text after a
    /// substitution starts with its `}`.
    Template,
    Regex,
    Comment,
    Punctuator,
}

struct Token {
    kind: TokenKind,
    start: usize,
    end: usize,
}

struct Scan {
    tokens: Vec<Token>,
    is_open: bool,
}

/// Returns `true` if a bracket, a template, a block comment or a continued string has no end yet.
/// An input with a wrong bracket or an unterminated string is an error, so it is not open.
pub fn is_open(source: &str) -> bool {
    scan(source).is_open
}

/// Add terminal colors to `source[from..]`. The text before `from` can open a template or a
/// comment.
pub fn highlight(source: &str, from: usize) -> String {
    let mut out = String::with_capacity((source.len() - from) * 2);
    let mut done = from;
    for token in scan(source).tokens {
        let color = match token.kind {
            TokenKind::Keyword => MAGENTA,
            TokenKind::Constant => YELLOW,
            TokenKind::String | TokenKind::Template => GREEN,
            TokenKind::Regex => RED,
            TokenKind::Comment => DIM,
            TokenKind::Name | TokenKind::Punctuator => continue,
        };
        if token.end > from {
            let start = token.start.max(from);
            for part in [
                &source[done..start],
                color,
                &source[start..token.end],
                RESET,
            ] {
                out.push_str(part);
            }
            done = token.end;
        }
    }
    out.push_str(&source[done..]);
    out
}

fn scan(source: &str) -> Scan {
    let mut tokens: Vec<Token> = Vec::new();
    // The open brackets. A backtick stands for the `${` of a template.
    let mut brackets: Vec<u8> = Vec::new();
    let mut has_open_text = false;
    let mut has_error = false;
    let mut start = 0;
    while let Some(&first) = source.as_bytes().get(start) {
        if first.is_ascii_whitespace() {
            start += 1;
            continue;
        }
        let rest = &source[start..];
        let mut len = 1;
        let kind = match first {
            b'/' if rest.starts_with("//") => {
                len = rest.find('\n').unwrap_or(rest.len());
                TokenKind::Comment
            }
            b'/' if rest.starts_with("/*") => {
                let end = rest[2..].find("*/");
                has_open_text |= end.is_none();
                len = end.map_or(rest.len(), |end| end + 4);
                TokenKind::Comment
            }
            b'/' if can_start_expression(source, &tokens)
                && let Some(regex) = regex_len(rest) =>
            {
                len = regex;
                TokenKind::Regex
            }
            b'"' | b'\'' => {
                match find_unescaped(rest, |rest| rest[0] == first || rest[0] == b'\n') {
                    Some(end) if rest.as_bytes()[end] == first => len = end + 1,
                    Some(end) => {
                        has_error = true;
                        len = end;
                    }
                    None => {
                        has_open_text |= rest.ends_with('\\');
                        has_error |= !rest.ends_with('\\');
                        len = rest.len();
                    }
                }
                TokenKind::String
            }
            b'`' | b'}' if first == b'`' || brackets.last() == Some(&b'`') => {
                if first == b'}' {
                    brackets.pop();
                }
                match find_unescaped(rest, |rest| rest[0] == b'`' || rest.starts_with(b"${")) {
                    Some(end) if rest.as_bytes()[end] == b'`' => len = end + 1,
                    Some(end) => {
                        brackets.push(b'`');
                        len = end + 2;
                    }
                    None => {
                        has_open_text = true;
                        len = rest.len();
                    }
                }
                TokenKind::Template
            }
            b'(' | b'[' | b'{' => {
                brackets.push(first);
                TokenKind::Punctuator
            }
            b')' | b']' | b'}' => {
                let opener = match first {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                has_error |= brackets.pop() != Some(opener);
                TokenKind::Punctuator
            }
            b'0'..=b'9' => {
                let digit = |at: usize| rest.as_bytes().get(at).is_some_and(u8::is_ascii_digit);
                let is_part = |at: usize| match rest.as_bytes().get(at) {
                    Some(b'.') => digit(at + 1),
                    byte => byte.is_some_and(|&byte| is_name_byte(byte)),
                };
                while is_part(len) {
                    len += 1;
                }
                TokenKind::Constant
            }
            _ if is_name_byte(first) => {
                len = rest.bytes().take_while(|&byte| is_name_byte(byte)).count();
                if is_member(source, &tokens) {
                    TokenKind::Name
                } else {
                    name_kind(&rest[..len])
                }
            }
            _ => TokenKind::Punctuator,
        };
        tokens.push(Token {
            kind,
            start,
            end: start + len,
        });
        start += len;
    }
    let is_open = !has_error && (has_open_text || !brackets.is_empty());
    Scan { tokens, is_open }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'#' | b'@') || !byte.is_ascii()
}

fn name_kind(name: &str) -> TokenKind {
    match name {
        "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
        | "debugger" | "default" | "delete" | "do" | "else" | "enum" | "export" | "extends"
        | "finally" | "for" | "function" | "if" | "implements" | "import" | "in" | "instanceof"
        | "interface" | "let" | "new" | "of" | "return" | "static" | "super" | "switch"
        | "this" | "throw" | "try" | "typeof" | "var" | "void" | "while" | "with" | "yield" => {
            TokenKind::Keyword
        }
        "true" | "false" | "null" | "undefined" | "NaN" | "Infinity" => TokenKind::Constant,
        _ => TokenKind::Name,
    }
}

/// Returns `true` after the `.` of a member, but not after the `...` of a spread.
fn is_member(source: &str, tokens: &[Token]) -> bool {
    let before = tokens.last().map_or("", |token| &source[..token.end]);
    before.ends_with('.') && !before.ends_with("...")
}

/// Returns `true` if a `/` after `tokens` starts a regular expression and not a division.
fn can_start_expression(source: &str, tokens: &[Token]) -> bool {
    let Some(token) = tokens
        .iter()
        .rfind(|token| token.kind != TokenKind::Comment)
    else {
        return true;
    };
    let text = &source[token.start..token.end];
    match token.kind {
        TokenKind::Keyword => !matches!(text, "this" | "super"),
        TokenKind::Template => text.ends_with("${"),
        // A `/` after `<` is a JSX closing tag.
        TokenKind::Punctuator => !matches!(text, ")" | "]" | "}" | "<"),
        _ => false,
    }
}

/// The length of the regular expression at the start of `rest`, if it ends on its line.
fn regex_len(rest: &str) -> Option<usize> {
    let mut in_class = false;
    let end = find_unescaped(rest, |rest| {
        match rest[0] {
            b'[' => in_class = true,
            b']' => in_class = false,
            _ => {}
        }
        rest[0] == b'\n' || rest[0] == b'/' && !in_class
    })?;
    let flags = rest[end + 1..]
        .bytes()
        .take_while(|&byte| is_name_byte(byte))
        .count();
    (rest.as_bytes()[end] == b'/').then_some(end + 1 + flags)
}

/// The first position after the first byte where `matches` accepts the remaining bytes. A backslash
/// hides the next byte.
fn find_unescaped(rest: &str, mut matches: impl FnMut(&[u8]) -> bool) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        if bytes[at] == b'\\' {
            at += 2;
        } else if matches(&bytes[at..]) {
            return Some(at);
        } else {
            at += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colored parts of `source[from..]`, each with a letter for its color.
    fn colors(source: &str, from: usize) -> String {
        let mut text = highlight(source, from);
        assert_eq!(strip(&text), source[from..]);
        for (color, letter) in [
            (DIM, "c"),
            (RED, "r"),
            (GREEN, "s"),
            (YELLOW, "n"),
            (MAGENTA, "k"),
        ] {
            text = text.replace(color, &format!("{letter}<"));
        }
        text.replace(RESET, ">")
    }

    fn strip(text: &str) -> String {
        let mut parts = text.split("\x1b[");
        let first = parts.next().unwrap_or("").to_string();
        parts.fold(first, |out, part| out + part.split_once('m').unwrap().1)
    }

    #[test]
    fn highlight_colors_complete_and_incomplete_input() {
        for (source, expected) in [
            ("const x = 1.5e3;", "k<const> x = n<1.5e3>;"),
            ("return a.default?.new", "k<return> a.default?.new"),
            ("[...new Set([true])]", "[...k<new> Set([n<true>])]"),
            ("a / b / 2 // half", "a / b / n<2> c<// half>"),
            (
                "x.replace(/[/'\"]\\//gi, '')",
                "x.replace(r</[/'\"]\\//gi>, s<''>)",
            ),
            ("`a${b + `c${1}`}d", "s<`a${>b + s<`c${>n<1>s<}`>s<}d>"),
            ("'it\\'s' + \"ż", "s<'it\\'s'> + s<\"ż>"),
            ("/* open", "c</* open>"),
            ("<b>1</b>", "<b>n<1></b>"),
            ("5 .toFixed(1..x)", "n<5> .toFixed(n<1>..x)"),
            ("ąę = 'ś\\ó'", "ąę = s<'ś\\ó'>"),
            ("\\", "\\"),
        ] {
            assert_eq!(colors(source, 0), expected, "{source}");
        }
        assert_eq!(colors("`a\nb` + 1", 3), "s<b`> + n<1>");
        assert_eq!(colors("1\n2", 2), "n<2>");
    }

    #[test]
    fn is_open_waits_only_for_input_that_can_continue() {
        for source in [
            "f(",
            "{ a: [1, 2",
            "`a${",
            "`a${b}",
            "/* a",
            "'a\\",
            "if (/[)]/",
            "x = {\n'}'",
        ] {
            assert!(is_open(source), "{source}");
        }
        for source in [
            "",
            "f()",
            "`a${b}`",
            "/* a */",
            "'a",
            "(]",
            ")(",
            "x = /[(]/ y",
            "('a\n",
            "a // (",
        ] {
            assert!(!is_open(source), "{source}");
        }
    }
}
