//! 估算节点在页面上的高度，用来为输出选定固定的区域。

use serde_json::Value;

use crate::native::NodeExt;

/// 输出中相邻两个节点的间距（逻辑像素）。
pub const GAP: f64 = 8.0;
const MONO_LINE: f64 = 16.0;
const MONO_CHAR: f64 = 7.0;
const TEXT_LINE: f64 = 20.0;
const TEXT_CHAR: f64 = 7.5;
const TABLE_ROW: f64 = 28.5;
const TABLE_CHAR: f64 = 6.0;
/// 表格单元格换行后每多一行增加的高度，和单元格左右留白之和。
const TABLE_LINE: f64 = 16.5;
const TABLE_PADDING: f64 = 20.0;
const CONTROL: f64 = 28.0;

/// `text` 占用的半角字符数，全角字符算两个。
fn cells(text: &str) -> usize {
    text.chars().map(|c| 1 + usize::from(c >= '\u{1100}')).sum()
}

/// `text` 在每行 `room` 个半角字符时占用的行数。
fn lines(text: &str, room: f64) -> f64 {
    text.split('\n')
        .map(|line| (cells(line) as f64 / room.max(1.0)).ceil().max(1.0))
        .sum()
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| *n > 0.0)
}

/// 图片在宽度 `width` 中的高度，没有写明尺寸时为 `None`。
fn picture(node: &Value, width: f64) -> Option<f64> {
    let (w, h) = (number(&node["width"])?, number(&node["height"])?);
    Some(h * (width / w).min(1.0))
}

/// 独立公式的高度，矩阵等环境每多一行增高一些。
fn formula(source: &str) -> f64 {
    48.0 + 20.0 * source.matches(r"\\").count() as f64
}

fn markdown(source: &str, width: f64) -> f64 {
    // `$$` 之间的内容是独立公式，前后各有段落间距。
    source
        .split("$$")
        .enumerate()
        .map(|(at, part)| {
            if at % 2 == 1 {
                return formula(part) + 16.0;
            }
            part.lines()
                .map(|line| match line.trim_start() {
                    "" => 8.0,
                    l if l.starts_with('|') => TABLE_ROW,
                    l if l.starts_with('#') => 36.0,
                    l => lines(l, width / TEXT_CHAR) * 22.0,
                })
                .sum()
        })
        .sum()
}

/// 表格各行的总高度。各列放不下时按比例收窄，单元格中的文字随之换行。
fn table(node: &Value, width: f64) -> f64 {
    let rows: Vec<Vec<&str>> = ["head", "body"]
        .iter()
        .flat_map(|name| node[name].as_array().into_iter().flatten())
        .map(|row| {
            row.as_array()
                .into_iter()
                .flatten()
                .map(|c| {
                    c.as_str()
                        .or_else(|| c["text"].as_str())
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    let mut columns: Vec<f64> = Vec::new();
    for row in &rows {
        for (at, text) in row.iter().enumerate() {
            let wide = cells(text) as f64 * TABLE_CHAR + TABLE_PADDING;
            match columns.get_mut(at) {
                Some(column) => *column = column.max(wide),
                None => columns.push(wide),
            }
        }
    }
    let scale = (width / columns.iter().sum::<f64>().max(1.0)).min(1.0);
    rows.iter()
        .map(|row| {
            let most = row
                .iter()
                .zip(&columns)
                .map(|(text, column)| {
                    lines(
                        text,
                        (column * scale - TABLE_PADDING).max(TABLE_CHAR) / TABLE_CHAR,
                    )
                })
                .fold(1.0, f64::max);
            TABLE_ROW + TABLE_LINE * (most - 1.0)
        })
        .sum()
}

/// SVG 根元素写明的尺寸（逻辑像素），没有可用的宽高时取 `viewBox`。
pub fn svg_size(source: &str) -> Option<(i64, i64)> {
    let start = source.find("<svg")?;
    let tag = &source[start..start + source[start..].find('>')?];
    let attribute = |name: &str| {
        let at = tag.match_indices(name).find(|(at, _)| {
            tag[..*at].ends_with(char::is_whitespace)
                && tag[at + name.len()..].trim_start().starts_with('=')
        })?;
        let rest = tag[at.0 + name.len()..].trim_start()[1..].trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest[1..].split(quote).next()
    };
    // 单位未知时外层为 `None`，由 Winc 决定尺寸。没有写明或写成百分比时内层为 `None`。
    let length = |name: &str| -> Option<Option<f64>> {
        let Some(value) = attribute(name).map(str::trim) else {
            return Some(None);
        };
        if value.ends_with('%') || value == "auto" {
            return Some(None);
        }
        let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let scale = match &value[digits.len()..] {
            "" | "px" => 1.0,
            "pt" => 4.0 / 3.0,
            "pc" => 16.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            _ => return None,
        };
        digits.trim().parse::<f64>().ok().map(|n| Some(n * scale))
    };
    let view = || {
        let numbers: Vec<f64> = attribute("viewBox")?
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter_map(|n| n.parse().ok())
            .collect();
        let (w, h) = (*numbers.get(2)?, *numbers.get(3)?);
        (w > 0.0 && h > 0.0).then_some((w, h))
    };
    let (width, height) = match (length("width")?, length("height")?) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => view().map(|(vw, vh)| (w, w * vh / vw))?,
        (None, Some(h)) => view().map(|(vw, vh)| (h * vw / vh, h))?,
        (None, None) => view()?,
    };
    (width >= 1.0 && height >= 1.0).then(|| (width.round() as i64, height.round() as i64))
}

pub fn column(nodes: &[Value], width: f64) -> f64 {
    let gaps = GAP * nodes.len().saturating_sub(1) as f64;
    nodes.iter().map(|n| height(n, width)).sum::<f64>() + gaps
}

/// `node` 在宽度 `width` 中的高度（逻辑像素）。
pub fn height(node: &Value, width: f64) -> f64 {
    let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
    match node["type"].as_str().unwrap_or_default() {
        "text" => {
            let spans = node["spans"].as_array().into_iter().flatten();
            let joined: String = spans
                .map(|s| {
                    s.as_str()
                        .or_else(|| s["text"].as_str())
                        .unwrap_or_default()
                })
                .chain(node["text"].as_str())
                .collect();
            if node["mono"] == true {
                lines(&joined, width / MONO_CHAR) * MONO_LINE
            } else {
                lines(&joined, width / TEXT_CHAR) * TEXT_LINE
            }
        }
        "code" => lines(node["text"].as_str().unwrap_or_default(), width / MONO_CHAR) * 16.0 + 26.0,
        "markdown" => markdown(node["source"].as_str().unwrap_or_default(), width),
        "math" => {
            let source = node["latex"].as_str().unwrap_or_default();
            formula(source)
        }
        "table" => {
            let caption = if node["caption"].is_string() {
                TEXT_LINE + GAP
            } else {
                0.0
            };
            table(node, width) + 4.0 + caption
        }
        "image" | "svg" => picture(node, width).unwrap_or(240.0),
        "animation" => {
            let first = &node["frames"][0];
            picture(node, width)
                .or_else(|| picture(first, width))
                .unwrap_or(240.0)
                + 40.0
        }
        "box" if node["direction"] == "row" => {
            let share = width / children.len().max(1) as f64;
            children
                .iter()
                .map(|c| height(c, share))
                .fold(0.0, f64::max)
        }
        "box" => column(children, width),
        "tabs" => {
            let open = node["selected"]
                .as_u64()
                .and_then(|at| children.get(at as usize));
            let heads = if node["kind"] == "accordion" {
                children.len()
            } else {
                1
            };
            30.0 * heads as f64 + open.map_or(0.0, |c| height(c, width) + GAP)
        }
        "input" if node["multiline"] == true => 72.0,
        "select" if node["kind"] != "dropdown" => {
            CONTROL * node["options"].as_array().map_or(1, Vec::len) as f64
        }
        _ => CONTROL,
    }
}

/// 把超过 `limit` 的图片等比缩小到这个高度，热点随之缩小。
pub fn fit(node: &mut Value, width: f64, limit: f64) {
    if !matches!(node["type"].as_str(), Some("image" | "svg")) {
        return;
    }
    let (Some(w), Some(h)) = (number(&node["width"]), number(&node["height"])) else {
        return;
    };
    if picture(node, width).is_none_or(|shown| shown <= limit) {
        return;
    }
    let scale = limit / h;
    node.set("width", (w * scale).round().max(1.0) as i64);
    node.set("height", limit as i64);
    for spot in node["hotspots"].as_array_mut().into_iter().flatten() {
        for side in ["x", "y", "w", "h"] {
            if let Some(n) = spot[side].as_f64() {
                spot.set(side, n * scale);
            }
        }
    }
}

/// PNG、GIF 或 JPEG 数据的显示尺寸（逻辑像素），与 Winc 一样按 PNG 写明的密度换算。
pub fn pixels(bytes: &[u8]) -> Option<(i64, i64)> {
    let be16 = |at: usize| {
        Some(i64::from(u16::from_be_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let be32 = |at: usize| {
        Some(i64::from(u32::from_be_bytes(
            bytes.get(at..at + 4)?.try_into().ok()?,
        )))
    };
    if bytes.starts_with(b"\x89PNG") {
        let (w, h) = (be32(16)?, be32(20)?);
        let mut at = 8;
        let mut density = 1;
        while let (Some(length), Some(kind)) = (be32(at), bytes.get(at + 4..at + 8)) {
            if kind == b"IDAT" {
                break;
            }
            if kind == b"pHYs" && bytes.get(at + 16) == Some(&1) {
                density = match (be32(at + 8)? as f64 * 0.0254).round() as i64 {
                    140..=150 => 2,
                    210..=222 => 3,
                    _ => 1,
                };
            }
            at += 12 + length as usize;
        }
        return Some((w / density, h / density));
    }
    if bytes.starts_with(b"GIF8") {
        let le16 = |at: usize| {
            Some(i64::from(u16::from_le_bytes(
                bytes.get(at..at + 2)?.try_into().ok()?,
            )))
        };
        return Some((le16(6)?, le16(8)?));
    }
    if bytes.starts_with(b"\xff\xd8") {
        let mut at = 2;
        while bytes.get(at) == Some(&0xff) {
            let kind = *bytes.get(at + 1)?;
            if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
                return Some((be16(at + 7)?, be16(at + 5)?));
            }
            at += 2 + be16(at + 2)? as usize;
        }
    }
    None
}
