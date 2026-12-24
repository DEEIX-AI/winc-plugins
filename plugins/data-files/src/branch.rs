//! The part of a row before its name: the lines of the tree, the arrow and the icon of the type.

use crate::value::{Kind, Node};
use serde_json::{Value, json};

/// Logical pixels of a row, of a level, and of the arrow and the icon together.
const HEIGHT: usize = 28;
const STEP: usize = 14;
const ICON: usize = 32;
/// The least width of a level, and what Winc leaves to the name of a row.
const MIN_STEP: usize = 6;
const MIN_NAME: usize = 160;

/// The levels of a tree as they fit on a page.
#[derive(Clone, Copy)]
pub struct Grid {
    /// The width of a level.
    step: usize,
    /// How many levels are indented. The rows below them stay in the last one.
    levels: usize,
}

/// The icon of `node` in a square of 16.
fn icon(node: &Node) -> (&'static str, &'static str) {
    match node.kind {
        Kind::Map(_) => (
            "#d97706",
            "M6 2.5H5.5a2 2 0 0 0-2 2V6.5a1.5 1.5 0 0 1-1.5 1.5a1.5 1.5 0 0 1 1.5 \
             1.5v2a2 2 0 0 0 2 2H6M10 2.5h.5a2 2 0 0 1 2 2V6.5a1.5 1.5 0 0 0 1.5 \
             1.5a1.5 1.5 0 0 0-1.5 1.5v2a2 2 0 0 1-2 2H10",
        ),
        Kind::List(_) => ("#8b5cf6", "M5.5 2.5h-2v11h2M10.5 2.5h2v11h-2M6.5 8h3"),
        Kind::Text(_) => ("#16a34a", "M3.5 5V3.5h9V5M8 3.5v9M6.5 12.5h3"),
        Kind::Number(_) => ("#3b82f6", "M6.5 3l-1 10M10.5 3l-1 10M3.5 6.3h9.5M3 9.7h9.5"),
        Kind::Bool(_) => ("#d946ef", "M3 8.5l3.2 3.2L13 4.8"),
        Kind::Null => ("#808080", "M8 3a5 5 0 1 0 0 10a5 5 0 1 0 0-10M4.5 11.5l7-7"),
    }
}

impl Grid {
    /// Room for `depth` levels on a page of `width` logical pixels.
    pub fn new(width: usize, depth: usize) -> Self {
        let room = width.saturating_sub(MIN_NAME + ICON);
        let step = (room / depth.max(1)).clamp(MIN_STEP, STEP);
        Self {
            step,
            levels: room / step,
        }
    }

    /// The width of the part before the name of a row with `depth` lines.
    pub fn width(self, depth: usize) -> usize {
        self.step * depth.min(self.levels) + ICON
    }

    /// Draws the part of the row number `row` before its name. `open` is `None` without children.
    /// `lines` holds for each level above whether more rows of it follow, and last for the row
    /// itself. A click on the arrow has the identifier `a1` and one on the icon `i1`.
    pub fn draw(
        self,
        row: usize,
        node: Option<&Node>,
        open: Option<bool>,
        lines: &[bool],
    ) -> Value {
        let step = self.step;
        let lines = &lines[lines.len().saturating_sub(self.levels)..];
        let left = step * lines.len();
        let middle = HEIGHT / 2;
        let mut path = String::new();
        let line = |level: usize| step * level + 6;
        if let Some((more, above)) = lines.split_last() {
            for (level, _) in above.iter().enumerate().filter(|(_, more)| **more) {
                path += &format!("M{}.5 0V{HEIGHT}", line(level));
            }
            let x = line(above.len());
            let bottom = if *more { HEIGHT } else { middle };
            let end = if open.is_some() { left + 2 } else { left + 13 };
            path += &format!("M{x}.5 0V{bottom}M{x}.5 {middle}.5H{end}");
        }
        if open == Some(true) {
            path += &format!("M{}.5 {}V{HEIGHT}", left + 6, middle + 5);
        }
        let arrow = match open {
            Some(true) => format!("M{} {}l3 3l3-3", left + 3, middle - 1),
            Some(false) => format!("M{} {}l3 3l-3 3", left + 5, middle - 3),
            None => String::new(),
        };
        let (color, icon) = node.map_or(("none", ""), icon);
        let width = left + ICON;
        let source = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {width} {HEIGHT}' fill='none' \
         stroke-linecap='round' stroke-linejoin='round'>\
         <path d='{path}' stroke='currentColor' stroke-opacity='.22'/>\
         <path d='{arrow}' stroke='currentColor' stroke-opacity='.7' stroke-width='1.3'/>\
         <path d='{icon}' transform='translate({} {})' stroke='{color}' stroke-width='1.3'/></svg>",
            left + 14,
            middle - 8,
        );
        let mut hotspots = vec![json!({"x":left + 13,"y":0,"w":ICON - 13,"h":HEIGHT,
        "id":format!("i{row}")})];
        if open.is_some() {
            hotspots.push(json!({"x":left,"y":0,"w":13,"h":HEIGHT,"id":format!("a{row}")}));
        }
        json!({"type":"svg","source":source,"width":width,"height":HEIGHT,"hotspots":hotspots})
    }
}
