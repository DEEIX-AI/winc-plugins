//! Recognizes what a text or number stands for.

use crate::read;
use crate::value::{Kind, Node};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use jiff::Timestamp;
use jiff::civil::Date;
use std::net::{Ipv4Addr, Ipv6Addr};
use url::Url;

/// Unix times from 2001 to 2100 in seconds.
const UNIX: std::ops::Range<i64> = 1_000_000_000..4_102_444_800;
/// Characters of an embedded image, so that it fits in one message.
const MAX_IMAGE: usize = 2_500_000;
/// Bytes of a text inspected as a JWT or embedded JSON.
const MAX_EMBEDDED: usize = 64 * 1024;

pub enum Hint {
    Time(Timestamp),
    Date,
    /// A number or its text that is a Unix time in seconds or milliseconds.
    Unix(Timestamp),
    Url(Url),
    /// A color as `#rrggbb`.
    Color(String),
    Image {
        mime: String,
        data: String,
    },
    Token {
        header: Node,
        payload: Node,
    },
    Json(Node),
    Email,
    Uuid(char),
    Address,
}

pub fn hint(node: &Node) -> Option<Hint> {
    let text = match &node.kind {
        Kind::Number(n) => return unix(n).map(Hint::Unix),
        Kind::Text(text) => text.trim(),
        _ => return None,
    };
    if let Some(color) = color(text) {
        return Some(Hint::Color(color));
    }
    if let Some(rest) = text.strip_prefix("data:image/")
        && let Some((kind, data)) = rest.split_once(";base64,")
        && matches!(kind, "png" | "jpeg" | "gif" | "webp" | "svg+xml")
        && data.len() <= MAX_IMAGE
    {
        return Some(Hint::Image {
            mime: format!("image/{kind}"),
            data: data.to_owned(),
        });
    }
    if text.len() <= MAX_EMBEDDED {
        if text.starts_with("eyJ")
            && let [header, payload, _] = text.split('.').collect::<Vec<_>>()[..]
        {
            let part = |text: &str| {
                let bytes = BASE64_URL_SAFE_NO_PAD.decode(text).ok()?;
                read::json(std::str::from_utf8(&bytes).ok()?, false).ok()
            };
            if let (Some(header), Some(payload)) = (part(header), part(payload)) {
                return Some(Hint::Token { header, payload });
            }
        }
        if text.starts_with(['{', '['])
            && let Ok(node) = read::json(text, false)
            && node.len() > 0
        {
            return Some(Hint::Json(node));
        }
    }
    if let Some(time) = time(text) {
        return Some(Hint::Time(time));
    }
    match format(text) {
        Some("date") => Some(Hint::Date),
        Some("uri") => Url::parse(text).ok().map(Hint::Url),
        Some("email") => Some(Hint::Email),
        Some("uuid") => text.chars().nth(14).map(Hint::Uuid),
        Some(_) => Some(Hint::Address),
        None => unix(text).map(Hint::Unix),
    }
}

/// The JSON Schema format of `text`.
pub fn format(text: &str) -> Option<&'static str> {
    if text.len() > 2048 || text.contains(char::is_whitespace) {
        return None;
    }
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    if bytes.len() == 36 && [8, 13, 18, 23].iter().all(|i| bytes[*i] == b'-') {
        let hex = bytes.iter().filter(|b| b.is_ascii_hexdigit()).count();
        return (hex == 32).then_some("uuid");
    }
    if digit(0) && digit(3) && bytes.get(4) == Some(&b'-') {
        if bytes.len() == 10 {
            return text.parse::<Date>().is_ok().then_some("date");
        }
        let zone = text.ends_with('Z') || bytes.iter().rev().nth(2) == Some(&b':');
        let full = zone && bytes.get(16) == Some(&b':') && time(text).is_some();
        return full.then_some("date-time");
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        return Url::parse(text).is_ok().then_some("uri");
    }
    if text.parse::<Ipv4Addr>().is_ok() {
        return Some("ipv4");
    }
    if text.contains("::") || text.matches(':').count() == 7 {
        return text.parse::<Ipv6Addr>().is_ok().then_some("ipv6");
    }
    let (user, host) = text.split_once('@')?;
    let label = |c: char| c.is_alphanumeric() || c == '-';
    let labels = (host.split('.')).all(|part| !part.is_empty() && part.chars().all(label));
    let labels = labels && !host.ends_with(|c: char| c.is_ascii_digit());
    let email = !user.is_empty() && !user.contains(['/', ':']) && host.contains('.');
    (email && labels).then_some("email")
}

/// An RFC 3339 or RFC 2822 time with an offset.
fn time(text: &str) -> Option<Timestamp> {
    if !(10..=80).contains(&text.len()) || !text.contains(':') {
        return None;
    }
    if text.as_bytes()[0].is_ascii_digit() && text.as_bytes()[4] == b'-' {
        return text.parse().ok();
    }
    let zoned = jiff::fmt::rfc2822::parse(text).ok()?;
    Some(zoned.timestamp())
}

fn unix(digits: &str) -> Option<Timestamp> {
    let n: i64 = digits.parse().ok()?;
    if UNIX.contains(&n) {
        Timestamp::from_second(n).ok()
    } else if UNIX.contains(&(n / 1000)) {
        Timestamp::from_millisecond(n).ok()
    } else {
        None
    }
}

/// A CSS hex color as `#rrggbb`, without its opacity.
pub fn color(text: &str) -> Option<String> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 | 4 => {
            let wide = hex.chars().take(3).flat_map(|c| [c, c]);
            Some(std::iter::once('#').chain(wide).collect())
        }
        6 | 8 => Some(format!("#{}", &hex[..6])),
        _ => None,
    }
}
