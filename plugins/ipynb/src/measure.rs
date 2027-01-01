//! 估算节点在页面上的高度，用来为输出选定固定的区域。

use serde_json::Value;

use winc_ipynb_charts::text_width;

use crate::native::NodeExt;

/// 输出中相邻两个节点的间距（逻辑像素）。
pub const GAP: f64 = 8.0;
/// 输出区域上下留白之和，以及左右留白之和。
pub const PAD: f64 = 16.0;
pub const INSET: f64 = 20.0;
/// 有语气的文字上下留白之和。
const TONE: f64 = 16.0;
/// 界面文字在默认界面字号（Winc 的 `UI_FONT`）下的字号。
const BASE_FONT: f64 = 13.0;
const MONO_CHAR: f64 = 7.0;
/// 等宽文字在默认界面字号下的字号，以及它与界面字号之比。
const BASE_CODE: f64 = 11.05;
const CODE_RATIO: f64 = 0.85;
const TEXT_CHAR: f64 = 7.5;
const TABLE_ROW: f64 = 28.5;
const TABLE_CHAR: f64 = 6.0;
/// 表格单元格换行后每多一行增加的高度，和单元格左右留白之和。
const TABLE_LINE: f64 = 16.5;
const TABLE_PADDING: f64 = 20.0;
const CONTROL: f64 = 28.0;
/// 界面文字的字号。
pub const FONT: f64 = BASE_FONT;
/// 没有写明 `gap` 时，一列中相邻两个节点的间距。
const COLUMN_GAP: f64 = 12.0;
/// 同一排中相邻两个节点的间距。
const ROW_GAP: f64 = 8.0;
/// 横排中平分宽度的节点最窄的宽度。
const FILL: f64 = 160.0;
const TAB: f64 = 30.0;
const ACCORDION_GAP: f64 = 4.0;
/// Winc 按界面字号算正文行高的比例（`plugin_page::text_line`）。
const TEXT_LINE_RATIO: f64 = 1.55;

/// 插件页面在当前界面字号下的排版度量。
///
/// Winc 通过 `winc/initialize` 与 `winc/appearanceChanged` 的 `appearance.uiFont.size` 和
/// `appearance.page` 告知界面字号、行高与代码字号；旧版 Winc 不带 `page` 时退回默认界面字号 13
/// 下的估算值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// 界面字号。
    pub font: f64,
    /// 等宽文字一行的高度。
    pub mono_line: f64,
    /// 等宽文字一个半角字符的估算宽度。
    pub mono_char: f64,
    /// 普通文字一行的高度。
    pub text_line: f64,
    /// 普通文字一个半角字符的估算宽度。
    pub text_char: f64,
    /// 相对默认界面字号的比例。
    pub scale: f64,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            font: BASE_FONT,
            mono_line: 16.0,
            mono_char: MONO_CHAR,
            text_line: 20.0,
            text_char: TEXT_CHAR,
            scale: 1.0,
        }
    }
}

impl Metrics {
    /// 由界面字号、正文行高、等宽字号和等宽行高得到估算度量。字符宽度按字号等比例放大。
    fn new(font: f64, text_line: f64, code_size: f64, code_line: f64) -> Self {
        let scale = (font / BASE_FONT).max(0.1);
        Self {
            font,
            mono_line: code_line,
            mono_char: MONO_CHAR * code_size / BASE_CODE,
            text_line,
            text_char: TEXT_CHAR * scale,
            scale,
        }
    }

    /// 从 `appearance` 中读取插件页面的度量；没有 `page` 字段（旧版 Winc）时返回 `None`。
    ///
    /// 界面字号在 `uiFont.size`；`page` 只有正文行高、代码字号和代码行高。Winc 先加入 `page`
    /// 再加入 `uiFont` 时按正文行高反推字号。
    pub fn from_appearance(appearance: &Value) -> Option<Self> {
        let page = &appearance["page"];
        let text_line = page["lineHeight"].as_f64().filter(|n| *n > 0.0)?;
        let code_line = page["codeLine"].as_f64().filter(|n| *n > 0.0)?;
        let font = appearance["uiFont"]["size"]
            .as_f64()
            .filter(|n| *n > 0.0)
            .unwrap_or(text_line / TEXT_LINE_RATIO);
        let code_size = number(&page["codeSize"]).unwrap_or(font * CODE_RATIO);
        Some(Self::new(font, text_line, code_size, code_line))
    }
}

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
fn formula(source: &str, m: &Metrics) -> f64 {
    (48.0 + 20.0 * source.matches(r"\\").count() as f64) * m.scale
}

fn markdown(source: &str, width: f64, m: &Metrics) -> f64 {
    // `$$` 之间的内容是独立公式，前后各有段落间距。
    source
        .split("$$")
        .enumerate()
        .map(|(at, part)| {
            if at % 2 == 1 {
                return formula(part, m) + 16.0 * m.scale;
            }
            part.lines()
                .map(|line| match line.trim_start() {
                    "" => 8.0 * m.scale,
                    l if l.starts_with('|') => TABLE_ROW * m.scale,
                    l if l.starts_with('#') => 36.0 * m.scale,
                    l => lines(l, width / m.text_char) * m.text_line * 1.1,
                })
                .sum()
        })
        .sum()
}

/// 表格各行的总高度。各列放不下时按比例收窄，单元格中的文字随之换行。
fn table(node: &Value, width: f64, m: &Metrics) -> f64 {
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
    let char_width = TABLE_CHAR * m.scale;
    let mut columns: Vec<f64> = Vec::new();
    for row in &rows {
        for (at, text) in row.iter().enumerate() {
            let wide = cells(text) as f64 * char_width + TABLE_PADDING;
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
                        (column * scale - TABLE_PADDING).max(char_width) / char_width,
                    )
                })
                .fold(1.0, f64::max);
            (TABLE_ROW + TABLE_LINE * (most - 1.0)) * m.scale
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

/// `text` 按界面字号估算的宽度，略有富余。
pub fn label(text: &str) -> f64 {
    label_at(text, FONT)
}

/// `text` 在字号 `font` 下估算的宽度，略有富余。
fn label_at(text: &str, font: f64) -> f64 {
    (text_width(text, font) * 1.08).ceil()
}

fn button(node: &Value, width: f64, m: &Metrics) -> f64 {
    if node["compact"] == true {
        return CONTROL;
    }
    let icon = if node["icon"].is_string() { 22.0 } else { 0.0 };
    let text = label_at(node["text"].as_str().unwrap_or_default(), m.font);
    (text + icon + 28.0).max(72.0).min(width)
}

/// 宽 `width` 的控件左侧说明占的宽度，最多为整栏宽度 `row` 的 40%。
fn caption(node: &Value, width: f64, row: f64, m: &Metrics) -> f64 {
    match node["label"].as_str().unwrap_or_default() {
        "" => 0.0,
        text => (label_at(text, m.font) + 8.0).min(row * 0.4).min(width),
    }
}

/// 选项中最宽一项的宽度。
fn widest(node: &Value, m: &Metrics) -> f64 {
    let options = node["options"].as_array().into_iter().flatten();
    options
        .filter_map(Value::as_str)
        .map(|text| label_at(text, m.font))
        .fold(0.0, f64::max)
}

/// 分段按钮每一项的宽度和一排放下的项数。
fn segments(node: &Value, width: f64, row: f64, m: &Metrics) -> (f64, usize) {
    let slot = (widest(node, m) + 24.0).max(48.0);
    let count = node["options"].as_array().map_or(1, Vec::len).max(1);
    let room = width - caption(node, width, row, m);
    (slot, ((room / slot) as usize).clamp(1, count))
}

/// 横排中 `node` 的自然宽度，与同排其他节点平分剩余宽度时为 `None`。
fn natural(node: &Value, width: f64, m: &Metrics) -> Option<f64> {
    let own = match node["type"].as_str().unwrap_or_default() {
        "button" => return Some(button(node, width, m)),
        "image" | "svg" => number(&node["width"]).unwrap_or(width),
        "checkbox" if node["toggle"] == true => 40.0,
        "checkbox" => CONTROL,
        "play" if node["showRepeat"] == false => 116.0,
        "play" => 144.0,
        "slider" if node["vertical"] == true => 100.0,
        "slider" => 272.0,
        "select" => match node["kind"].as_str().unwrap_or("dropdown") {
            "dropdown" => (widest(node, m) + 44.0).max(112.0),
            "buttons" => {
                let (slot, columns) = segments(node, width, width, m);
                slot * columns as f64
            }
            _ => (widest(node, m) + 36.0).max(80.0),
        },
        "input" => 200.0,
        _ => return None,
    };
    Some((own + caption(node, width, width, m)).ceil().min(width))
}

/// 竖排的高度。相邻的按钮放得下时在同一排。
fn stacked(nodes: &[Value], width: f64, gap: Option<f64>, m: &Metrics) -> f64 {
    let mut total = 0.0;
    let mut right: Option<f64> = None;
    for (at, node) in nodes.iter().enumerate() {
        let wide = (node["type"] == "button").then(|| button(node, width, m));
        if let (Some(used), Some(wide)) = (right, wide)
            && used + ROW_GAP + wide <= width
        {
            right = Some(used + ROW_GAP + wide);
            continue;
        }
        if at > 0 {
            let both = right.is_some() && wide.is_some();
            total += gap.unwrap_or(if both { ROW_GAP } else { COLUMN_GAP });
        }
        total += height(node, width, m);
        right = wide;
    }
    total
}

/// 横排的高度。放不下的节点换到下一排，每一排与其中最高的节点同高。
fn side_by_side(nodes: &[Value], width: f64, gap: f64, m: &Metrics) -> f64 {
    let least = FILL.min(width);
    let own: Vec<Option<f64>> = nodes.iter().map(|node| natural(node, width, m)).collect();
    let mut lines: Vec<(f64, usize, usize)> = Vec::new();
    for (at, own) in own.iter().enumerate() {
        let need = own.unwrap_or(least);
        match lines.last_mut() {
            Some((used, _, end)) if *used + gap + need <= width => {
                *used += gap + need;
                *end = at + 1;
            }
            _ => lines.push((need, at, at + 1)),
        }
    }
    let gaps = gap * lines.len().saturating_sub(1) as f64;
    let heights = lines.iter().map(|&(used, start, end)| {
        let fills = own[start..end].iter().filter(|w| w.is_none()).count();
        let fill = least + (width - used) / fills.max(1) as f64;
        (start..end)
            .map(|at| match own[at] {
                Some(own) => height_in(&nodes[at], own, width, m),
                None => height(&nodes[at], fill, m),
            })
            .fold(0.0, f64::max)
    });
    heights.sum::<f64>() + gaps
}

/// 输出区域中各节点的总高度。
pub fn column(nodes: &[Value], width: f64, m: &Metrics) -> f64 {
    stacked(nodes, width, Some(GAP), m)
}

/// 标签组的高度：标签条或分节的各标题，以及打开的子节点。
fn tabs(node: &Value, children: &[Value], width: f64, m: &Metrics) -> f64 {
    if children.is_empty() {
        return 0.0;
    }
    let selected = node["selected"].as_u64().map(|at| at as usize);
    if node["kind"] == "accordion" {
        let heads = children.len() as f64;
        let open = selected.and_then(|at| children.get(at));
        return TAB * heads
            + ACCORDION_GAP * (heads - 1.0)
            + open.map_or(0.0, |c| ACCORDION_GAP + height(c, width, m));
    }
    let open = &children[selected.unwrap_or(0).min(children.len() - 1)];
    let (mut left, mut strips) = (0.0, 1.0);
    for title in node["titles"].as_array().into_iter().flatten() {
        let wide = (label_at(title.as_str().unwrap_or_default(), m.font) + 24.0).min(width);
        if left > 0.0 && left + wide > width {
            (left, strips) = (0.0, strips + 1.0);
        }
        left += wide;
    }
    TAB * strips + COLUMN_GAP + height(open, width, m)
}

/// `node` 在宽度 `width` 中的高度（逻辑像素）。
pub fn height(node: &Value, width: f64, m: &Metrics) -> f64 {
    height_in(node, width, width, m)
}

/// 同 [`height`]，`node` 在宽 `row` 的横排中按内容定宽。
fn height_in(node: &Value, width: f64, row: f64, m: &Metrics) -> f64 {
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
            let pad = if node["tone"].is_string() { TONE } else { 0.0 };
            let text = if node["mono"] == true {
                lines(&joined, width / m.mono_char) * m.mono_line
            } else {
                lines(&joined, width / m.text_char) * m.text_line
            };
            text + pad
        }
        "code" => {
            lines(
                node["text"].as_str().unwrap_or_default(),
                width / m.mono_char,
            ) * m.mono_line
                + 26.0
        }
        "markdown" => markdown(node["source"].as_str().unwrap_or_default(), width, m),
        "math" => {
            let source = node["latex"].as_str().unwrap_or_default();
            formula(source, m)
        }
        "table" => {
            let caption = if node["caption"].is_string() {
                m.text_line + GAP
            } else {
                0.0
            };
            table(node, width, m) + 4.0 + caption
        }
        "image" | "svg" => picture(node, width).unwrap_or(240.0),
        "animation" => {
            let first = &node["frames"][0];
            picture(node, width)
                .or_else(|| picture(first, width))
                .unwrap_or(240.0)
                + 40.0
        }
        "box" => {
            let gap = node["gap"].as_f64();
            if node["direction"] == "row" {
                side_by_side(children, width, gap.unwrap_or(ROW_GAP), m)
            } else {
                stacked(children, width, gap, m)
            }
        }
        "tabs" => tabs(node, children, width, m),
        "progress" => match node["text"].as_str().unwrap_or_default() {
            "" => 6.0,
            text => lines(text, width / m.text_char) * m.text_line + 12.0,
        },
        "input" if node["multiline"] == true => {
            let text = node["value"].as_str().unwrap_or_default();
            let room = width - caption(node, width, row, m) - 16.0;
            lines(text, room / m.text_char).clamp(3.0, 12.0) * m.text_line + 4.0
        }
        "slider" if node["vertical"] == true => 168.0 + CONTROL,
        "select" if node["kind"] == "buttons" => {
            let count = node["options"].as_array().map_or(1, Vec::len);
            CONTROL * count.div_ceil(segments(node, width, row, m).1) as f64
        }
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
