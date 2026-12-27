//! Convert CommonMark item starts to Winc's one-based character positions.

use pulldown_cmark::{Event, Options, Parser, Tag};
use ropey::Rope;

// Winc stores at most this many ranges per plugin and document.
const MAX_MARKERS: usize = 500_000;

pub fn markers(text: &Rope) -> Vec<[usize; 4]> {
    let source = text.to_string();
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS;

    // Only a leading YAML block is metadata. Elsewhere, two thematic breaks
    // can surround a perfectly ordinary list.
    let mut start = 0;
    if source.starts_with("---") {
        let yaml = options | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
        if let Some((Event::Start(Tag::MetadataBlock(_)), span)) =
            Parser::new_ext(&source, yaml).into_offset_iter().next()
        {
            start = span.end;
        }
    }

    Parser::new_ext(&source[start..], options)
        .into_offset_iter()
        .filter_map(|(event, span)| {
            if !matches!(event, Event::Start(Tag::Item)) {
                return None;
            }
            // An item span includes optional indentation. A tab expanded by
            // the parser can even leave a quote prefix or newline in the span.
            let raw = &source.as_bytes()[start + span.start..start + span.end];
            let skip = raw
                .iter()
                .position(|b| !b.is_ascii_whitespace() && *b != b'>')?;
            let byte = start + span.start + skip;
            let item = &raw[skip..];
            let digits = item.iter().take_while(|c| c.is_ascii_digit()).count();
            let kind = match (digits, item.get(digits)?) {
                (0, b'-' | b'*' | b'+') => 0,
                (1..=9, b'.' | b')') => 1,
                _ => return None,
            };
            let line = text.byte_to_line(byte);
            let col = text.byte_to_char(byte) - text.line_to_char(line);
            Some([line + 1, col + 1, digits + 1, kind])
        })
        .take(MAX_MARKERS)
        .collect()
}
