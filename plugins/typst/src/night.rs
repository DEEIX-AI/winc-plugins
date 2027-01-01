//! Light text on a dark background for the preview.

use serde_json::Value;
use typst::visualize::{Color, Paint};
use typst_layout::Page;

/// The colors shown for white and for black.
#[derive(Clone, Copy, Hash)]
pub struct Night {
    paper: [u8; 3],
    ink: [u8; 3],
}

impl Night {
    /// Reads the two colors `#rrggbb`, digits after these are ignored.
    pub fn read(colors: &Value) -> Option<Self> {
        let color = |value: &Value| {
            let digits = value.as_str()?.strip_prefix('#')?.get(..6)?;
            let [_, rgb @ ..] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
            Some(rgb)
        };
        Some(Self {
            paper: color(&colors[0])?,
            ink: color(&colors[1])?,
        })
    }

    /// Swaps light and dark and keeps the hue.
    pub fn shade(&self, rgb: [u8; 3]) -> [u8; 3] {
        let swap = 255 - 2 * luma(rgb);
        std::array::from_fn(|i| {
            let level = (i32::from(rgb[i]) + swap).clamp(0, 255);
            let [paper, ink] = [self.paper[i], self.ink[i]].map(i32::from);
            (paper + (ink - paper) * level / 255) as u8
        })
    }

    /// The color `#rrggbb` of the empty page.
    pub fn background(&self, page: &Page) -> String {
        let paper = paper(page);
        let [r, g, b] = if is_dark(page) {
            paper
        } else {
            self.shade(paper)
        };
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// Whether the document gives the page a dark fill. Such a page keeps its colors.
pub fn is_dark(page: &Page) -> bool {
    luma(paper(page)) < 128
}

/// The fill of the page on white. White for a gradient or a tiling.
fn paper(page: &Page) -> [u8; 3] {
    let color = match page.fill_or_white() {
        Some(Paint::Solid(color)) => color,
        _ => Color::WHITE,
    };
    let color = color.to_rgb();
    [color.red, color.green, color.blue]
        .map(|part| ((1.0 - (1.0 - part) * color.alpha) * 255.0).round() as u8)
}

/// The brightness from 0 to 255 the eye sees.
fn luma(rgb: [u8; 3]) -> i32 {
    let [r, g, b] = rgb.map(i32::from);
    (54 * r + 183 * g + 19 * b) / 256
}
