//! Composite each mark once so overlapping samples share one opacity.

use crate::history::{Kind, Mark, Point};
use crate::lettering;
use crate::raster::Image;
use std::f64::consts::TAU;
use std::io::Write;
use winc_plugin::{Cancel, Fault, RpcError, io_fault};

/// The sides of the polygon that stands for an ellipse.
const ELLIPSE_SIDES: u32 = 256;

/// The coverage of the pixels of a rectangle, from 0 to 255.
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![0; width * height],
        }
    }

    /// A straight line with round ends. Where lines overlap the higher coverage stays.
    fn line(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64), width: f64) {
        let (radius, limit) = (width / 2.0 + 0.5, width.min(1.0));
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = dx.hypot(dy);
        // A row crosses the band around the line in at most this distance from its middle.
        let reach = radius * length / dy.abs();
        let clip = |v: f64, end: usize| v.clamp(0.0, end as f64) as usize;
        let rows =
            clip(y0.min(y1) - radius, self.height)..clip((y0.max(y1) + radius).ceil(), self.height);
        for row in rows {
            let y = row as f64 + 0.5;
            let (mut from, mut to) = (x0.min(x1) - radius, x0.max(x1) + radius);
            if reach.is_finite() {
                let middle = x0 + (y - y0) / dy * dx;
                (from, to) = (from.max(middle - reach), to.min(middle + reach));
            }
            for column in clip(from, self.width)..clip(to.ceil(), self.width) {
                let (px, py) = (column as f64 + 0.5 - x0, y - y0);
                let along = if length > 0.0 {
                    ((px * dx + py * dy) / (length * length)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let distance = (px - along * dx).hypot(py - along * dy);
                let cover = (radius - distance).clamp(0.0, limit);
                let cell = &mut self.data[row * self.width + column];
                *cell = (*cell).max((cover * 255.0).round() as u8);
            }
        }
    }
}

fn paint(
    mask: &mut Mask,
    mark: &Mark,
    left: i64,
    top: i64,
    cancel: &Cancel,
) -> Result<(), RpcError> {
    let (left, top) = (left as f64, top as f64);
    let points: Vec<Point> = match mark.rect {
        Some([x, y, ..]) if mark.kind == Kind::Text => {
            return lettering::draw(mask, mark, x - left, y - top, cancel);
        }
        Some([x, y, w, h]) if mark.kind == Kind::Rectangle => {
            [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]
                .map(|(x, y)| (x, y, None))
                .to_vec()
        }
        Some([x, y, w, h]) => (0..=ELLIPSE_SIDES)
            .map(|i| {
                let (sin, cos) = (f64::from(i) * TAU / f64::from(ELLIPSE_SIDES)).sin_cos();
                (x + (1.0 + cos) * w / 2.0, y + (1.0 + sin) * h / 2.0, None)
            })
            .collect(),
        None => mark.draw_points()?,
    };
    let at = |p: Point| (p.0 - left, p.1 - top);
    if let [point] = points[..] {
        mask.line(at(point), at(point), mark.width);
    }
    for pair in points.windows(2) {
        cancel.check()?;
        let pressure = match pair[1].2 {
            Some(pressure) if mark.kind == Kind::Pen => pressure.max(0.1),
            _ => 1.0,
        };
        mask.line(at(pair[0]), at(pair[1]), mark.width * pressure);
    }
    Ok(())
}

fn shift255(value: u32) -> u32 {
    ((value >> 8) + value) >> 8
}

/// Source over destination on non-premultiplied RGBA pixels.
fn composite(target: &mut [u8], colour: [u8; 3], alpha: u8) {
    if alpha == 0 {
        return;
    }
    let (src_a, dst_a) = (u32::from(alpha), u32::from(target[3]));
    let blend = dst_a * (255 - src_a);
    let out_a = src_a * 255 + blend;
    let first = src_a * 255 * 255 * 128 / out_a;
    let second = 255 * 128 - first;
    for c in 0..3 {
        let sum = u32::from(colour[c]) * first + u32::from(target[c]) * second;
        target[c] = (shift255(sum + (0x80 << 7)) >> 7) as u8;
    }
    target[3] = shift255(out_a + 0x80) as u8;
}

fn parse_colour(text: &str) -> [u8; 3] {
    let value = u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0);
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

/// Draws `marks` onto a copy of `base` and writes the result as a PNG.
pub fn flatten(
    base: &Image,
    marks: &[std::sync::Arc<Mark>],
    output: &mut impl Write,
    cancel: &Cancel,
) -> Result<(), RpcError> {
    let mut result = base.rgba.clone();
    let stride = base.width as usize * 4;
    for mark in marks {
        cancel.check()?;
        let (left, top, right, bottom) = mark.extent(base.size())?;
        let (w, h) = (
            (right - left).max(0) as usize,
            (bottom - top).max(0) as usize,
        );
        let mut mask = Mask::new(w, h);
        paint(&mut mask, mark, left, top, cancel)?;
        let colour = parse_colour(&mark.colour);
        let table: Vec<u8> = (0..=255u32)
            .map(|v| {
                if mark.opacity == 1.0 {
                    v as u8
                } else {
                    (f64::from(v) * mark.opacity).round_ties_even() as u8
                }
            })
            .collect();
        for (row, line) in mask.data.chunks_exact(w.max(1)).enumerate() {
            let start = (top as usize + row) * stride + left as usize * 4;
            for (column, value) in line.iter().enumerate() {
                let at = start + column * 4;
                composite(&mut result[at..at + 4], colour, table[usize::from(*value)]);
            }
        }
    }
    cancel.check()?;
    encode(base, &result, output)
}

fn encode(base: &Image, pixels: &[u8], output: &mut impl Write) -> Result<(), RpcError> {
    let failed = |error: png::EncodingError| match error {
        png::EncodingError::IoError(error) => io_fault(&error),
        _ => RpcError::from(Fault::Failed),
    };
    let opaque = pixels.chunks_exact(4).all(|p| p[3] == 255);
    let mut info = png::Info::with_size(base.width, base.height);
    info.color_type = if opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    };
    info.bit_depth = png::BitDepth::Eight;
    info.pixel_dims = base.density.map(|(x, y)| png::PixelDimensions {
        xppu: x,
        yppu: y,
        unit: png::Unit::Meter,
    });
    info.srgb = base.srgb;
    info.source_gamma = base.gamma;
    info.source_chromaticities = base.chromaticities;
    info.icc_profile = base.icc.as_deref().map(std::borrow::Cow::Borrowed);
    let mut encoder = png::Encoder::with_info(output, info).map_err(failed)?;
    encoder.set_deflate_compression(png::DeflateCompression::Level(2));
    encoder.set_filter(png::Filter::Adaptive);
    let mut writer = encoder.write_header().map_err(failed)?;
    if let Some(cicp) = &base.cicp {
        writer.write_chunk(png::chunk::cICP, cicp).map_err(failed)?;
    }
    if opaque {
        let rgb: Vec<u8> = pixels
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        writer.write_image_data(&rgb).map_err(failed)?;
    } else {
        writer.write_image_data(pixels).map_err(failed)?;
    }
    writer.finish().map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_cover_the_expected_pixels() {
        let mut mask = Mask::new(6, 5);
        mask.line((2.0, 2.5), (4.0, 2.5), 2.0);
        mask.line((4.0, 2.5), (2.0, 2.5), 2.0);
        assert_eq!(mask.data[12..18], [0, 255, 255, 255, 255, 0]);
        assert_eq!(mask.data[8..10], [128, 128]);
        assert_eq!(mask.data[..6], [0; 6]);
    }

    #[test]
    fn marks_blend_over_transparent_and_opaque_pixels() {
        let mut pixel = [10, 20, 30, 255];
        composite(&mut pixel, [255, 0, 0], 128);
        assert_eq!(pixel, [133, 10, 15, 255]);
        let mut pixel = [0, 0, 0, 0];
        composite(&mut pixel, [200, 100, 50], 128);
        assert_eq!(pixel, [200, 100, 50, 128]);
        let mut pixel = [1, 2, 3, 4];
        composite(&mut pixel, [9, 9, 9], 0);
        assert_eq!(pixel, [1, 2, 3, 4]);
    }
}
