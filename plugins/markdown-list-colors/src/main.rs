//! Color Markdown list markers without replacing the editor's Markdown language.

mod markers;

use ropey::Rope;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{self, Write};
use winc_plugin::wire;

struct Document {
    revision: u64,
    text: Rope,
}

fn offset(text: &Rope, position: &Value) -> Option<usize> {
    let index = |key: &str| {
        usize::try_from(position[key].as_u64()?)
            .ok()?
            .checked_sub(1)
    };
    let line = index("line")?;
    let column = index("column")?;
    let row = text.get_line(line)?;
    (column <= row.len_chars()).then(|| text.line_to_char(line) + column)
}

impl Document {
    fn read(previous: Option<&Self>, params: &Value) -> Option<Self> {
        let revision = params["revision"].as_u64()?;
        let text = if let Some(full) = params["text"].as_str() {
            Rope::from_str(full)
        } else {
            let old = previous?;
            if params["baseRevision"].as_u64()? != old.revision {
                return None;
            }
            // Each edit is relative to the result of the previous edit.
            let mut text = old.text.clone();
            for change in params["changes"].as_array()? {
                let from = offset(&text, &change["start"])?;
                let to = offset(&text, &change["end"])?;
                if from > to {
                    return None;
                }
                text.remove(from..to);
                text.insert(from, change["text"].as_str()?);
            }
            text
        };
        Some(Self { revision, text })
    }

    fn paint(&self, id: u64, kinds: &[String; 2], out: &mut impl Write) -> io::Result<()> {
        let markers = markers::markers(&self.text);
        // Leave room for JSON framing and eight-digit positions within Winc's
        // 1 MiB notification limit. Never split a line between two batches.
        const BATCH: usize = 25_000;
        let mut start = 0;
        loop {
            let mut end = (start + BATCH).min(markers.len());
            while end < markers.len() && end > start && markers[end - 1][0] == markers[end][0] {
                end -= 1;
            }
            if end == start && end < markers.len() {
                // A pathologically deep list cannot fit on the wire in one piece.
                end = markers.partition_point(|m| m[0] <= markers[start][0]);
            }
            let data: Vec<_> = markers[start..end]
                .iter()
                .take(BATCH)
                .filter(|m| kinds[m[3]] != "off")
                .flatten()
                .copied()
                .collect();
            let mut params = json!({
                "document": id, "revision": self.revision, "kinds": kinds, "data": data,
            });
            // The first notification replaces the entire overlay, including
            // when the last list disappears. Later ones replace disjoint lines.
            if start > 0 {
                params["lines"] = json!({"start":markers[start][0], "end":markers[end-1][0]});
            }
            wire::write(
                &mut *out,
                &json!({
                    "jsonrpc":"2.0", "method":"winc/setColors", "params":params,
                }),
            )?;
            if end == markers.len() {
                break;
            }
            start = end;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Plugin {
    documents: BTreeMap<u64, Document>,
    kinds: [String; 2],
}

impl Plugin {
    fn handle(&mut self, message: &Value, out: &mut impl Write) -> io::Result<()> {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("winc/initialize" | "winc/settingsChanged") => {
                self.kinds =
                    [("unordered", "keyword"), ("ordered", "number")].map(|(key, default)| {
                        params["settings"][key]
                            .as_str()
                            .unwrap_or(default)
                            .to_owned()
                    });
                for (&id, doc) in &self.documents {
                    doc.paint(id, &self.kinds, out)?;
                }
            }
            Some("winc/documentOpened" | "winc/documentChanged") => {
                if let Some(id) = params["document"].as_u64()
                    && let Some(doc) = Document::read(self.documents.get(&id), params)
                {
                    doc.paint(id, &self.kinds, out)?;
                    self.documents.insert(id, doc);
                }
            }
            Some("winc/documentClosed") => {
                if let Some(id) = params["document"].as_u64() {
                    self.documents.remove(&id);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--selftest") {
        let text = Rope::from_str("- Bullet\n\n12. Step\n");
        assert_eq!(markers::markers(&text), [[1, 1, 1, 0], [3, 1, 3, 1]]);
        return Ok(());
    }
    let mut plugin = Plugin::default();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    while let Some(message) = wire::read(&mut input) {
        if message["method"] == "winc/exit" {
            break;
        }
        plugin.handle(&message, &mut output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
