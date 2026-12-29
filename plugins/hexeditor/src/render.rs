//! Drawing the hex view into an RGBA frame: offset, hex and ASCII columns with
//! selection, cursor and theme colours, in the editor font.

use crate::font::{Font, GLYPH_LIMIT, Glyph, GlyphKey};
use crate::model::{Column, Nibble, ROW, ascii};
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use std::ops::Range;
use std::sync::{Arc, PoisonError};
use ttf_parser::{Face as Parsed, GlyphId, OutlineBuilder};

/// The colours of the theme as RGB triples.
#[derive(Clone, Debug)]
pub struct Colors {
    pub background: [u8; 3],
    pub text: [u8; 3],
    pub text_dim: [u8; 3],
    pub text_muted: [u8; 3],
    pub selection: [u8; 3],
    pub caret: [u8; 3],
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: [255, 255, 255],
            text: [0, 0, 0],
            text_dim: [136, 136, 136],
            text_muted: [176, 176, 176],
            selection: [179, 215, 255],
            caret: [0, 0, 0],
        }
    }
}

fn channel(value: &str) -> [u8; 3] {
    let hex = value.trim_start_matches('#');
    let digits = if hex.len() >= 6 { &hex[..6] } else { "000000" };
    let number = u32::from_str_radix(digits, 16).unwrap_or(0);
    [(number >> 16) as u8, (number >> 8) as u8, number as u8]
}

impl Colors {
    /// The colours named by the `colors` object of the appearance.
    pub fn from_appearance(colors: &serde_json::Value) -> Self {
        let pick = |name: &str, fallback: [u8; 3]| {
            colors
                .get(name)
                .and_then(|v| v.as_str())
                .map(channel)
                .unwrap_or(fallback)
        };
        let plain = Self::default();
        Self {
            background: pick("background", plain.background),
            text: pick("text", plain.text),
            text_dim: pick("textDim", plain.text_dim),
            text_muted: pick("textMuted", plain.text_muted),
            selection: pick("selection", plain.selection),
            caret: pick("caret", plain.caret),
        }
    }
}

/// Offset column digits: at least 8, enough for the largest offset.
pub fn offset_digits(size: u64) -> usize {
    format!("{size:x}").len().max(8)
}

const PAD: f32 = 8.0;

impl Font {
    /// Draws `text` with the baseline origin at `(x, y)`, one cell per character.
    pub fn draw(
        &self,
        face: &Parsed,
        frame: &mut Frame,
        x: f32,
        y: f32,
        text: &str,
        colour: [u8; 3],
    ) {
        for (index, c) in text.chars().enumerate() {
            let pen = x + index as f32 * self.cell;
            let base_x = pen.floor();
            let base_y = y.floor();
            let fx = (((pen - base_x) * 4.0).round().clamp(0.0, 3.0)) as u8;
            let fy = (((y - base_y) * 4.0).round().clamp(0.0, 3.0)) as u8;
            let id = face.glyph_index(c).unwrap_or(GlyphId(0));
            let key = GlyphKey { id: id.0, fx, fy };
            let cached = self
                .glyphs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
                .cloned();
            let glyph = cached.unwrap_or_else(|| {
                let glyph = Arc::new(rasterize(face, self, id, base_x, base_y, fx, fy));
                let mut cache = self.glyphs.lock().unwrap_or_else(PoisonError::into_inner);
                if cache.len() < GLYPH_LIMIT {
                    cache.insert(key, glyph.clone());
                }
                glyph
            });
            if glyph.width == 0 {
                continue;
            }
            let ox = base_x as i32 + glyph.dx;
            let oy = base_y as i32 + glyph.dy;
            let width = glyph.width as usize;
            for (i, &coverage) in glyph.coverage.iter().enumerate() {
                if coverage == 0 {
                    continue;
                }
                let px = ox + (i % width) as i32;
                let py = oy + (i / width) as i32;
                if px >= 0 && py >= 0 {
                    frame.blend(px as usize, py as usize, colour, coverage);
                }
            }
        }
    }
}

fn rasterize(
    face: &Parsed,
    font: &Font,
    id: GlyphId,
    base_x: f32,
    base_y: f32,
    fx: u8,
    fy: u8,
) -> Glyph {
    let Some(b) = face.glyph_bounding_box(id) else {
        return Glyph {
            dx: 0,
            dy: 0,
            width: 0,
            coverage: Vec::new(),
        };
    };
    let scale = font.scale();
    let pen = base_x + f32::from(fx) / 4.0;
    let baseline = base_y + f32::from(fy) / 4.0;
    let left = (pen + f32::from(b.x_min) * scale).floor() - 1.0;
    let right = (pen + f32::from(b.x_max) * scale).ceil() + 1.0;
    let top = (baseline - f32::from(b.y_max) * scale).floor() - 1.0;
    let bottom = (baseline - f32::from(b.y_min) * scale).ceil() + 1.0;
    let width = (right - left).max(1.0) as u32;
    let height = (bottom - top).max(1.0) as u32;
    let mut raster = Rasterizer::new(width as usize, height as usize);
    let mut outline = Outline {
        raster: &mut raster,
        scale,
        origin: (pen - left, baseline - top),
        start: point(0.0, 0.0),
        last: point(0.0, 0.0),
    };
    face.outline_glyph(id, &mut outline);
    let mut coverage = vec![0u8; (width as usize) * (height as usize)];
    raster.for_each_pixel_2d(|px, py, value| {
        coverage[py as usize * width as usize + px as usize] =
            (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    });
    Glyph {
        dx: left as i32 - base_x as i32,
        dy: top as i32 - base_y as i32,
        width,
        coverage,
    }
}

struct Outline<'a> {
    raster: &'a mut Rasterizer,
    scale: f32,
    origin: (f32, f32),
    start: Point,
    last: Point,
}

impl Outline<'_> {
    fn at(&self, x: f32, y: f32) -> Point {
        point(
            self.origin.0 + x * self.scale,
            self.origin.1 - y * self.scale,
        )
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.at(x, y);
        self.last = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.at(x, y);
        self.raster.draw_line(self.last, to);
        self.last = to;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (control, to) = (self.at(x1, y1), self.at(x, y));
        self.raster.draw_quad(self.last, control, to);
        self.last = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.raster.draw_cubic(self.last, a, b, to);
        self.last = to;
    }

    fn close(&mut self) {
        let to = self.start;
        self.raster.draw_line(self.last, to);
        self.last = to;
    }
}

/// The layout of the view at its picture size and font metrics.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub offset_x: f32,
    pub hex_x: f32,
    pub ascii_x: f32,
    /// Width of one monospace cell.
    pub cell: f32,
    /// Baseline distance between rows; row `n` occupies `[n·line_height, (n+1)·line_height)`.
    pub line_height: f32,
    /// The baseline's height inside its row.
    pub ascender: f32,
    pub width: u32,
    pub height: u32,
}

impl Layout {
    /// The layout for a picture of `width` × `height` with the given metrics.
    pub fn fit(
        width: u32,
        height: u32,
        cell: f32,
        line_height: f32,
        ascender: f32,
        digits: usize,
    ) -> Self {
        let hex_x = PAD + digits as f32 * cell + PAD + cell;
        Self {
            offset_x: PAD,
            hex_x,
            ascii_x: hex_x + (ROW as f32 * 3.0 + 1.0) * cell + PAD,
            cell,
            line_height,
            ascender,
            width,
            height,
        }
    }

    /// The left edge of byte `i` in the hex column; an extra half cell between halves.
    pub fn hex_at(&self, i: u64) -> f32 {
        self.hex_x + (i % ROW * 3 + u64::from(i % ROW >= ROW / 2)) as f32 * self.cell
    }

    /// The left edge of byte `i` in the ASCII column.
    pub fn ascii_at(&self, i: u64) -> f32 {
        self.ascii_x + (i % ROW) as f32 * self.cell
    }

    /// The number of rows that fit into the picture height.
    pub fn rows(&self) -> u64 {
        ((self.height as f32 / self.line_height).max(0.0) as u64).max(1)
    }

    /// The baseline of row `index` counted from the first visible row.
    pub fn baseline(&self, index: u64) -> f32 {
        (index as f32 + 1.0) * self.line_height - (self.line_height - self.ascender)
    }

    /// The top of the cell of row `index` counted from the first visible row.
    pub fn row_top(&self, index: u64) -> f32 {
        index as f32 * self.line_height
    }

    /// Whether the ASCII column fits into the picture.
    pub fn ascii_fits(&self) -> bool {
        self.ascii_x + ROW as f32 * self.cell + PAD <= self.width as f32
    }

    /// The byte under `(x, y)` when the view is scrolled `line` rows down, and
    /// which column it hit. Row `n` occupies `[n·line_height, (n+1)·line_height)`.
    pub fn byte_at(&self, x: f32, y: f32, line: u64, size: u64) -> Option<(u64, Column)> {
        if size == 0 || y < 0.0 {
            return None;
        }
        let row = line + (y / self.line_height) as u64;
        let ascii = self.ascii_fits() && x >= self.ascii_x - self.cell;
        let index = if ascii {
            (((x - self.ascii_x) / self.cell).floor().max(0.0) as u64).min(ROW - 1)
        } else {
            let cells = ((x - self.hex_x) / self.cell).max(0.0);
            let half = (ROW / 2 * 3) as f32;
            let cells = if cells >= half { cells - 1.0 } else { cells };
            ((cells / 3.0).floor().max(0.0) as u64).min(ROW - 1)
        };
        let column = if ascii { Column::Ascii } else { Column::Hex };
        Some(((row * ROW + index).min(size - 1), column))
    }

    /// Which hex digit of byte `at` the x coordinate hits.
    pub fn nibble_at(&self, x: f32, at: u64) -> Nibble {
        if (x - self.hex_at(at)) / self.cell < 1.0 {
            Nibble::High
        } else {
            Nibble::Low
        }
    }

    /// The cell the cursor occupies in its column, for a view scrolled `line`
    /// rows down: `(x, y, width, height)` of the glyph's cell on screen.
    pub fn cursor_rect(
        &self,
        at: u64,
        nibble: Nibble,
        column: Column,
        line: u64,
    ) -> (f32, f32, f32, f32) {
        let index = (at / ROW).saturating_sub(line);
        let y = self.row_top(index);
        let (x, width) = match column {
            Column::Hex => {
                let base = self.hex_at(at);
                match nibble {
                    Nibble::High => (base, self.cell),
                    Nibble::Low => (base + self.cell, self.cell),
                }
            }
            Column::Ascii => (self.ascii_at(at), self.cell),
        };
        (x, y, width, self.line_height)
    }

    /// The caret of a glyph cell `(x, y, width, height)`: a thin line across
    /// the cell's bottom, just under the baseline the glyph sits on.
    pub fn caret(&self, cell: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let (x, y, width, _) = cell;
        (x, y + self.ascender, width, 1.5)
    }
}

/// What one frame draws: the visible rows and the view parameters.
pub struct Scene<'a> {
    pub rows: &'a [u8],
    pub size: u64,
    pub selection: Range<u64>,
    pub head: u64,
    pub nibble: Nibble,
    pub colors: Colors,
    pub column: Column,
    pub line: u64,
    pub missing: &'a [u8],
    pub focused: bool,
}

/// One drawn frame.
pub struct Frame<'a> {
    pub rgba: &'a mut [u8],
    pub width: u32,
    pub height: u32,
}

/// A frame buffer filled with `colour`.
pub fn blank(width: u32, height: u32, colour: [u8; 3]) -> Vec<u8> {
    let pixel = [colour[0], colour[1], colour[2], 255];
    vec![pixel; (width as usize) * (height as usize)].into_flattened()
}

impl Frame<'_> {
    fn blend(&mut self, x: usize, y: usize, colour: [u8; 3], coverage: u8) {
        if x >= self.width as usize || y >= self.height as usize || coverage == 0 {
            return;
        }
        let at = (y * self.width as usize + x) * 4;
        let alpha = u32::from(coverage);
        for (i, slot) in self.rgba[at..at + 3].iter_mut().enumerate() {
            let under = u32::from(*slot);
            let over = u32::from(colour[i]);
            *slot = ((under * (255 - alpha) + over * alpha + 127) / 255) as u8;
        }
        self.rgba[at + 3] = 255;
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, colour: [u8; 3]) {
        let (x0, y0) = (x.max(0.0) as usize, y.max(0.0) as usize);
        let x1 = ((x + w).ceil() as usize).min(self.width as usize);
        let y1 = ((y + h).ceil() as usize).min(self.height as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = self.width as usize * 4;
        for py in y0..y1 {
            let row = &mut self.rgba[py * stride + x0 * 4..py * stride + x1 * 4];
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel[..3].copy_from_slice(&colour);
                pixel[3] = 255;
            }
        }
    }
}

/// Draws one frame into a buffer already filled with the background colour.
pub fn draw(frame: &mut Frame, scene: &Scene, font: &Font, line_height: f32) -> Layout {
    let digits = offset_digits(scene.size);
    let layout = Layout::fit(
        frame.width,
        frame.height,
        font.cell,
        line_height,
        font.ascender,
        digits,
    );
    let face = font.face();
    let selection = scene.selection.clone();
    let multi = selection.end - selection.start > 1;
    let last_row = scene.size.div_ceil(ROW).saturating_sub(1);
    let rows = layout.rows();
    let ascii_fits = layout.ascii_fits();
    let column = if ascii_fits {
        scene.column
    } else {
        Column::Hex
    };
    for row in scene.line..(scene.line + rows).min(last_row + 1) {
        let index = row - scene.line;
        if layout.row_top(index) >= frame.height as f32 {
            break;
        }
        let baseline = layout.baseline(index);
        let start = row * ROW;
        let count = ROW.min(scene.size.saturating_sub(start)) as usize;
        if count == 0 {
            break;
        }
        let from = (index * ROW) as usize;
        let bytes = &scene.rows[from..from + count];
        let offset = format!("{:0width$x}", start, width = digits);
        font.draw(
            &face,
            frame,
            layout.offset_x,
            baseline,
            &offset,
            scene.colors.text_muted,
        );
        for (i, &byte) in bytes.iter().enumerate() {
            let at = start + i as u64;
            let selected = selection.start <= at && at < selection.end;
            if selected && (scene.focused || multi) {
                let (sx, sw) = if column == Column::Hex {
                    (layout.hex_at(at), 2.0 * layout.cell)
                } else {
                    (layout.ascii_at(at), layout.cell)
                };
                frame.rect(
                    sx,
                    layout.row_top(index),
                    sw,
                    layout.line_height,
                    scene.colors.selection,
                );
                if ascii_fits {
                    let (other_x, other_w) = if column == Column::Hex {
                        (layout.ascii_at(at), layout.cell)
                    } else {
                        (layout.hex_at(at), 2.0 * layout.cell)
                    };
                    frame.rect(
                        other_x,
                        layout.row_top(index),
                        other_w,
                        layout.line_height,
                        scene.colors.selection,
                    );
                }
            }
            let missing = scene.missing.get(from + i).copied().unwrap_or(0) != 0;
            let colour = if missing {
                scene.colors.text_muted
            } else if ascii(byte).is_some() {
                scene.colors.text
            } else {
                scene.colors.text_dim
            };
            let mut pair_buf = [0u8; 2];
            let pair: &str = if missing {
                "··"
            } else {
                let digits = b"0123456789ABCDEF";
                pair_buf[0] = digits[(byte >> 4) as usize];
                pair_buf[1] = digits[(byte & 0x0f) as usize];
                std::str::from_utf8(&pair_buf).expect("hex digits")
            };
            font.draw(&face, frame, layout.hex_at(at), baseline, pair, colour);
            if ascii_fits {
                let glyph_buf = [byte];
                let glyph = if ascii(byte).is_some() {
                    std::str::from_utf8(&glyph_buf).expect("ASCII")
                } else {
                    "·"
                };
                font.draw(&face, frame, layout.ascii_at(at), baseline, glyph, colour);
            }
        }
    }
    if scene.focused {
        let head_row = scene.head / ROW;
        let last_visible = (scene.line + rows).min(last_row + 1);
        if head_row >= scene.line && head_row < last_visible {
            let cell = layout.cursor_rect(scene.head, scene.nibble, column, scene.line);
            let (cx, cy, cw, ch) = layout.caret(cell);
            frame.rect(cx, cy, cw, ch, scene.colors.caret);
        }
    }
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Document;

    fn font() -> Font {
        crate::font::font_at(None, 26.0).expect("the platform monospace font")
    }

    #[test]
    fn every_drawn_row_hit_tests_to_its_own_offset() {
        let font = font();
        let (width, height) = (1200u32, 420u32);
        let size = 16 * 40;
        let mut doc = Document::new(size);
        doc.store_block(0, vec![0x41; 1024]);
        let mut rows = vec![0u8; 1024];
        doc.shown(0, &mut rows);
        let colors = Colors::default();
        let mut rgba = blank(width, height, colors.background);
        let layout = {
            let mut frame = Frame {
                rgba: &mut rgba,
                width,
                height,
            };
            let scene = Scene {
                rows: &rows,
                size,
                selection: 0..1,
                head: 0,
                nibble: Nibble::High,
                colors,
                column: Column::Hex,
                line: 0,
                missing: &[],
                focused: true,
            };
            draw(&mut frame, &scene, &font, font.line_height)
        };
        // The ink rows of the picture: for each, hit-test the centre of the
        // hex cell of byte 3 and expect that row's offset.
        let ink = |y: usize| (0..width as usize).any(|x| rgba[(y * width as usize + x) * 4] != 255);
        let mut ink_rows: Vec<(usize, usize)> = Vec::new();
        let mut y = 0;
        while y < height as usize {
            if ink(y) {
                let start = y;
                while y < height as usize && ink(y) {
                    y += 1;
                }
                ink_rows.push((start, y - 1));
            } else {
                y += 1;
            }
        }
        assert!(
            ink_rows.len() >= 10,
            "expected many ink rows, saw {}",
            ink_rows.len()
        );
        for (index, (top, bottom)) in ink_rows.iter().enumerate() {
            let centre = (*top + *bottom) as f32 / 2.0;
            let x = layout.hex_at(3) + layout.cell * 0.5;
            let (at, column) = layout
                .byte_at(x, centre, 0, size)
                .expect("the centre of a drawn cell is inside the file");
            assert_eq!(column, Column::Hex);
            assert_eq!(
                at,
                index as u64 * ROW + 3,
                "ink row {index} spans y {top}..{bottom}"
            );
        }
    }

    #[test]
    fn the_hex_and_ascii_columns_map_to_the_same_byte() {
        let font = font();
        let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
        let size = 16 * 40;
        for i in 0..16u64 {
            let y = layout.baseline(2) - font.line_height * 0.3;
            let (hex_at, hex_column) = layout
                .byte_at(layout.hex_at(i) + layout.cell * 0.5, y, 0, size)
                .unwrap();
            let (ascii_at, ascii_column) = layout
                .byte_at(layout.ascii_at(i) + layout.cell * 0.5, y, 0, size)
                .unwrap();
            assert_eq!((hex_at, hex_column), (2 * ROW + i, Column::Hex));
            assert_eq!((ascii_at, ascii_column), (2 * ROW + i, Column::Ascii));
        }
    }

    #[test]
    fn a_scrolled_view_hit_tests_against_the_scrolled_offset() {
        let font = font();
        let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
        let size = 16 * 4000;
        let y = layout.baseline(0) - font.line_height * 0.3;
        let (at, _) = layout
            .byte_at(layout.hex_at(0) + layout.cell * 0.5, y, 100, size)
            .unwrap();
        assert_eq!(at, 100 * ROW);
    }

    #[test]
    fn the_caret_is_drawn_only_while_the_canvas_is_focused() {
        let font = font();
        let (width, height) = (600u32, 120u32);
        let mut doc = Document::new(64);
        doc.store_block(0, vec![0x41; 64]);
        let mut rows = vec![0u8; 64];
        doc.shown(0, &mut rows);
        let caret = [255, 0, 255];
        let draw_with = |focused: bool| {
            let colors = Colors {
                caret,
                ..Colors::default()
            };
            let mut rgba = blank(width, height, colors.background);
            let mut frame = Frame {
                rgba: &mut rgba,
                width,
                height,
            };
            let scene = Scene {
                rows: &rows,
                size: 64,
                selection: 0..1,
                head: 0,
                nibble: Nibble::High,
                colors,
                column: Column::Hex,
                line: 0,
                missing: &[],
                focused,
            };
            draw(&mut frame, &scene, &font, font.line_height);
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[..3] == caret)
        };
        assert!(!draw_with(false), "an unfocused canvas shows no caret");
        assert!(draw_with(true), "a focused canvas shows the caret");
    }

    #[test]
    fn the_caret_underlines_only_the_column_being_edited() {
        let font = font();
        let (width, height) = (1400u32, 120u32);
        let mut doc = Document::new(64);
        doc.store_block(0, vec![0x41; 64]);
        let mut rows = vec![0u8; 64];
        doc.shown(0, &mut rows);
        let caret = [255, 0, 255];
        let selection = [179, 215, 255];
        for column in [Column::Hex, Column::Ascii] {
            let colors = Colors {
                caret,
                ..Colors::default()
            };
            let mut rgba = blank(width, height, colors.background);
            let mut frame = Frame {
                rgba: &mut rgba,
                width,
                height,
            };
            let scene = Scene {
                rows: &rows,
                size: 64,
                selection: 0..1,
                head: 0,
                nibble: Nibble::High,
                colors,
                column,
                line: 0,
                missing: &[],
                focused: true,
            };
            let layout = draw(&mut frame, &scene, &font, font.line_height);
            let (mut hex_caret, mut ascii_caret) = (false, false);
            let (mut hex_selection, mut ascii_selection) = (false, false);
            let split = layout.ascii_x - 2.0;
            for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                let ascii_side = (i % width as usize) as f32 >= split;
                if pixel[..3] == caret {
                    if ascii_side {
                        ascii_caret = true;
                    } else {
                        hex_caret = true;
                    }
                }
                if pixel[..3] == selection {
                    if ascii_side {
                        ascii_selection = true;
                    } else {
                        hex_selection = true;
                    }
                }
            }
            assert!(
                hex_selection && ascii_selection,
                "{column:?}: both columns highlight"
            );
            match column {
                Column::Hex => {
                    assert!(hex_caret, "the hex column is underlined");
                    assert!(!ascii_caret, "the ASCII column is not underlined");
                }
                Column::Ascii => {
                    assert!(ascii_caret, "the ASCII column is underlined");
                    assert!(!hex_caret, "the hex column is not underlined");
                }
            }
        }
    }

    #[test]
    fn a_hidden_ascii_column_draws_the_selection_and_caret_in_hex() {
        let font = font();
        let (width, height) = (300u32, 120u32);
        let mut doc = Document::new(64);
        doc.store_block(0, vec![0x41; 64]);
        let mut rows = vec![0u8; 64];
        doc.shown(0, &mut rows);
        let caret = [255, 0, 255];
        let selection = [179, 215, 255];
        let colors = Colors {
            caret,
            ..Colors::default()
        };
        let mut rgba = blank(width, height, colors.background);
        let mut frame = Frame {
            rgba: &mut rgba,
            width,
            height,
        };
        let scene = Scene {
            rows: &rows,
            size: 64,
            selection: 0..1,
            head: 0,
            nibble: Nibble::High,
            colors,
            column: Column::Ascii,
            line: 0,
            missing: &[],
            focused: true,
        };
        let layout = draw(&mut frame, &scene, &font, font.line_height);
        assert!(!layout.ascii_fits());
        let (mut caret_seen, mut selection_seen) = (false, false);
        for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let x = (i % width as usize) as f32;
            if pixel[..3] == caret {
                caret_seen = true;
                assert!(x < layout.ascii_x);
            }
            if pixel[..3] == selection {
                selection_seen = true;
                assert!(x < layout.ascii_x);
            }
        }
        assert!(caret_seen && selection_seen);
    }
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    #[test]
    fn the_hex_column_cells_hit_their_own_bytes_at_both_scales() {
        // Exhaustive: for every byte index of a row, the centre of its hex cell
        // hit-tests back to that byte. Run at 1x and Retina sizes.
        for size in [13.0, 26.0] {
            let font = crate::font::font_at(None, size).expect("the platform monospace font");
            let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
            let doc_size = 16 * 40;
            for row in 0..20u64 {
                for i in 0..16u64 {
                    // Centre of the LOW nibble cell: the right half of the byte.
                    let x = layout.hex_at(i) + layout.cell * 1.5;
                    let y = layout.row_top(row) + layout.line_height * 0.5;
                    let (at, column) = layout.byte_at(x, y, 0, doc_size).unwrap();
                    assert_eq!(
                        (at, column),
                        (row * ROW + i, Column::Hex),
                        "size {size}: hex cell {i} of row {row} at ({x:.1}, {y:.1})"
                    );
                    // The nibble under the left half is the high one, under the
                    // right half the low one.
                    let at = row * ROW + i;
                    let hi = layout.hex_at(i) + layout.cell * 0.5;
                    assert_eq!(
                        layout.nibble_at(hi, at),
                        Nibble::High,
                        "size {size}: byte {at}"
                    );
                    assert_eq!(
                        layout.nibble_at(x, at),
                        Nibble::Low,
                        "size {size}: byte {at}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_ascii_column_cells_hit_their_own_bytes_at_both_scales() {
        for size in [13.0, 26.0] {
            let font = crate::font::font_at(None, size).expect("the platform monospace font");
            let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
            let doc_size = 16 * 40;
            assert!(layout.ascii_fits(), "size {size}: ASCII column must fit");
            for row in 0..20u64 {
                for i in 0..16u64 {
                    let x = layout.ascii_at(i) + layout.cell * 0.5;
                    let y = layout.row_top(row) + layout.line_height * 0.5;
                    let (at, column) = layout.byte_at(x, y, 0, doc_size).unwrap();
                    assert_eq!(
                        (at, column),
                        (row * ROW + i, Column::Ascii),
                        "size {size}: ASCII cell {i} of row {row} at ({x:.1}, {y:.1})"
                    );
                }
            }
            // Past the right edge of the column the hit stays in the row.
            let x = layout.ascii_x + layout.cell * 18.0;
            let y = layout.row_top(3) + layout.line_height * 0.5;
            let (at, column) = layout.byte_at(x, y, 0, doc_size).unwrap();
            assert_eq!(
                (at, column),
                (3 * ROW + ROW - 1, Column::Ascii),
                "size {size}: past the ASCII column at ({x:.1}, {y:.1})"
            );
        }
    }

    #[test]
    fn the_hex_block_is_not_mistaken_for_the_ascii_column() {
        // The rightmost hex cell (byte 15, low nibble) must still be Hex, and the
        // first ASCII cell (byte 0) must be Ascii: the gap between the columns is
        // wide enough at every scale.
        for size in [13.0, 26.0] {
            let font = crate::font::font_at(None, size).expect("the platform monospace font");
            let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
            let y = layout.row_top(3) + layout.line_height * 0.5;
            let (hex_last, c1) = layout
                .byte_at(layout.hex_at(15) + layout.cell * 1.5, y, 0, 640)
                .unwrap();
            let (ascii_first, c2) = layout
                .byte_at(layout.ascii_at(0) + layout.cell * 0.5, y, 0, 640)
                .unwrap();
            assert_eq!((hex_last, c1), (3 * ROW + 15, Column::Hex));
            assert_eq!((ascii_first, c2), (3 * ROW, Column::Ascii));
            assert!(layout.ascii_at(0) > layout.hex_at(15) + 2.0 * layout.cell);
        }
    }
}

#[cfg(test)]
mod caret_tests {
    use super::*;

    #[test]
    fn the_caret_is_on_the_cursor_row_at_the_baseline() {
        for size in [13.0, 26.0] {
            let font = crate::font::font_at(None, size).expect("the platform monospace font");
            let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
            for (row, i) in [(0, 0), (9, 1), (21, 5), (19, 15)] {
                let at = row * ROW + i;
                for (column, nibble) in [
                    (Column::Hex, Nibble::High),
                    (Column::Hex, Nibble::Low),
                    (Column::Ascii, Nibble::High),
                ] {
                    let (x, y, w, h) = layout.cursor_rect(at, nibble, column, 0);
                    // The cell is the glyph's row, full line height.
                    assert_eq!(y, layout.row_top(row), "size {size} {column:?} {at:x}");
                    assert_eq!(h, layout.line_height);
                    // And the cell's x is the glyph's own cell in its column.
                    let expected_x = match (column, nibble) {
                        (Column::Ascii, _) => layout.ascii_at(at),
                        (Column::Hex, Nibble::High) => layout.hex_at(at),
                        (Column::Hex, Nibble::Low) => layout.hex_at(at) + layout.cell,
                    };
                    assert_eq!(x, expected_x);
                    // The caret: on the baseline, inside the row, under the glyph.
                    let (cx, cy, cw, ch) = layout.caret((x, y, w, h));
                    assert_eq!((cx, cw), (x, w));
                    assert_eq!(cy, y + layout.ascender);
                    assert!(
                        cy > y && cy + ch <= y + h,
                        "caret {cy}..{} outside row {y}..{}",
                        cy + ch,
                        y + h
                    );
                    // Hit-testing the caret's position returns the cursor's byte.
                    let (hit, hit_column) =
                        layout.byte_at(cx + cw * 0.5, cy - 1.0, 0, 640).unwrap();
                    assert_eq!((hit, hit_column), (at, column));
                }
            }
        }
    }

    #[test]
    fn the_caret_follows_the_scrolled_view() {
        let font = crate::font::font_at(None, 26.0).expect("the platform monospace font");
        let layout = Layout::fit(1200, 420, font.cell, font.line_height, font.ascender, 8);
        // Document row 100, scrolled down 90 rows: screen row 10.
        let (x, y, _, _) = layout.cursor_rect(100 * ROW + 3, Nibble::Low, Column::Hex, 90);
        assert_eq!(y, layout.row_top(10));
        assert_eq!(x, layout.hex_at(100 * ROW + 3) + layout.cell);
        // The caret under that row hit-tests back to document row 100.
        let (_, cy, _, _) = layout.caret((x, y, 0.0, layout.line_height));
        let (hit, _) = layout.byte_at(x + 1.0, cy - 1.0, 90, 6400).unwrap();
        assert_eq!(hit, 100 * ROW + 3);
    }
}
