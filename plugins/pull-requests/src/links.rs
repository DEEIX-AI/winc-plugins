//! Turns references such as `#12` in Markdown into links that the page handles, and images from the
//! web, which Winc does not load, into links to them.

/// Links made in one text.
const MAX_LINKS: usize = 200;

/// Where a reference leads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// An issue, or a pull request on GitHub, which counts both together.
    Issue(u64),
    /// A merge request of GitLab, written as `!12`.
    Merge(u64),
}

impl Goal {
    /// Reads `#12` or `!12`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.get(1..)?;
        let valid = digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
        let number = digits.parse().ok().filter(|_| valid)?;
        match text.as_bytes()[0] {
            b'#' => Some(Self::Issue(number)),
            b'!' => Some(Self::Merge(number)),
            _ => None,
        }
    }

    /// Reads the address of a link that [`link`] made.
    pub fn read(address: &str) -> Option<Self> {
        let (kind, number) = address.split_once(':')?;
        let number = number.parse().ok()?;
        match kind {
            "issue" => Some(Self::Issue(number)),
            "merge" => Some(Self::Merge(number)),
            _ => None,
        }
    }
}

/// The length of the fence that `line` starts with, and its character.
fn fence(line: &str) -> Option<(char, usize)> {
    let line = line.trim_start_matches([' ', '>']);
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let count = line.chars().take_while(|c| *c == mark).count();
    (count >= 3).then_some((mark, count))
}

/// The length of the code span, link, HTML tag or address at the start of `rest`, which stays as
/// it is.
fn skip(rest: &str) -> Option<usize> {
    let end = |from: usize, close: &str| Some(from + rest[from..].find(close)? + close.len());
    match rest.as_bytes()[0] {
        b'`' => {
            let count = rest.bytes().take_while(|b| *b == b'`').count();
            end(count, &rest[..count]).or(Some(count))
        }
        b'\\' => rest.chars().nth(1).map(|c| 1 + c.len_utf8()),
        b'[' => {
            let text = end(1, "]")?;
            match rest.as_bytes().get(text) {
                Some(b'(') => end(text, ")"),
                Some(b'[') => end(text, "]"),
                _ => None,
            }
        }
        b'<' => {
            let next = rest.as_bytes().get(1)?;
            (next.is_ascii_alphabetic() || *next == b'/').then(|| end(1, ">"))?
        }
        b'h' if rest.starts_with("https://") || rest.starts_with("http://") => {
            Some(rest.find([' ', ')', '>', '\n']).unwrap_or(rest.len()))
        }
        _ => None,
    }
}

/// Whether an HTML link is open at the end of `text`.
fn linked(text: &str) -> bool {
    text.rfind("<a ") > text.rfind("</a")
}

/// Escapes HTML special characters in `text`.
fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The attributes of an HTML tag before its closing `>`, ignoring `>` inside quotes.
fn close_tag(text: &str) -> Option<&str> {
    let mut quote: Option<u8> = None;
    for (i, &b) in text.as_bytes().iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            None if b == b'>' => return Some(&text[..i]),
            None => {}
        }
    }
    None
}

/// The value of HTML attribute `key` in `tag`, matching only complete attribute names separated by
/// whitespace.
fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag;
    let mut need_space = false;
    loop {
        if need_space && !rest.starts_with(char::is_whitespace) {
            let next = rest.find(char::is_whitespace)?;
            rest = &rest[next..];
        }
        rest = rest.trim_start();
        if rest.is_empty() || rest == "/" {
            return None;
        }
        let name_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '/'))
            .unwrap_or(rest.len());
        if name_end == 0 {
            let mut chars = rest.chars();
            chars.next();
            rest = chars.as_str();
            need_space = false;
            continue;
        }
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            need_space = false;
            continue;
        };
        rest = after_eq.trim_start();
        let (val, next) = if let Some(after_q) = rest.strip_prefix('"') {
            after_q.split_once('"')?
        } else if let Some(after_q) = rest.strip_prefix('\'') {
            after_q.split_once('\'')?
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        };
        if name.eq_ignore_ascii_case(key) {
            return Some(val);
        }
        rest = next;
        need_space = true;
    }
}

/// A link to the web image at the start of `rest`, and the length of the image. `before` is the
/// text before it.
fn image(before: &str, rest: &str) -> Option<(String, usize)> {
    let name = |text: &str| match text.trim() {
        "" => "image".to_owned(),
        text => text.to_owned(),
    };
    if let Some(after) = rest.strip_prefix("![") {
        let (text, after) = after.split_once("](")?;
        let (target, _) = after.split_once(')')?;
        let plain = !text.contains(['[', ']', '\n']) && !linked(before);
        return (plain && target.starts_with("https://")).then(|| {
            let length = "![](".len() + text.len() + target.len() + 1;
            (format!("[{}]({target})", name(text)), length)
        });
    }
    let tag = close_tag(rest.strip_prefix("<img ")?)?;
    let source = attr(tag, "src").filter(|source| {
        source.starts_with("https://")
            && !source
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
    })?;
    let name = escape_html(&name(attr(tag, "alt").unwrap_or_default()));
    let link = match linked(before) {
        true => name,
        false => format!("<a href=\"{source}\">{name}</a>"),
    };
    Some((link, "<img ".len() + tag.len() + 1))
}

/// `source` without its hidden comments and with links in place of the references and images
/// outside code and other links. With `merges`, `!12` is a reference too.
pub fn link(source: &str, merges: bool) -> String {
    let mut out = String::with_capacity(source.len());
    let mut open: Option<(char, usize)> = None;
    let mut links = 0;
    let mut rest = source;
    while !rest.is_empty() {
        if out.is_empty() || out.ends_with('\n') {
            let line = rest.split_inclusive('\n').next().unwrap_or(rest);
            let found = fence(line);
            let inside = open.is_some();
            match (open, found) {
                (None, Some(mark)) => open = Some(mark),
                (Some((mark, count)), Some((other, more))) if mark == other && more >= count => {
                    open = None;
                }
                _ => {}
            }
            if inside || found.is_some() {
                out += line;
                rest = &rest[line.len()..];
                continue;
            }
        }
        let hidden = rest.strip_prefix("<!--");
        if let Some((_, after)) = hidden.and_then(|text| text.split_once("-->")) {
            rest = after;
            continue;
        }
        if let Some((link, length)) = image(&out, rest) {
            out += &link;
            rest = &rest[length..];
            continue;
        }
        let reference = rest.starts_with('#') || merges && rest.starts_with('!');
        let before = out.chars().next_back();
        let free =
            before.is_none_or(|c| !c.is_ascii_alphanumeric() && !matches!(c, '/' | '&' | '_'));
        if reference && free && links < MAX_LINKS && !linked(&out) {
            let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
            let after = rest[1 + digits..].chars().next();
            let whole = after.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
            let address = match Goal::parse(&rest[..1 + digits]).filter(|_| whole) {
                Some(Goal::Issue(number)) => Some(format!("issue:{number}")),
                Some(Goal::Merge(number)) => Some(format!("merge:{number}")),
                None => None,
            };
            if let Some(address) = address {
                out += &format!("[{}]({address})", &rest[..1 + digits]);
                rest = &rest[1 + digits..];
                links += 1;
                continue;
            }
        }
        let next = rest.chars().next().map_or(1, char::len_utf8);
        let (kept, left) = rest.split_at(skip(rest).unwrap_or(next));
        out += kept;
        rest = left;
    }
    out
}
