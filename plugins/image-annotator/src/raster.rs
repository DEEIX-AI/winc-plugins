//! Decode a bounded static PNG and sample regions in oriented pixel coordinates.

use crate::history::MIB;
use png::{BitDepth, ColorType, Transformations};
use std::io::Cursor;
use winc_plugin::{Cancel, Fault, RpcError};

const PIXELS: u64 = 32 * MIB;
const SIDE: u32 = 32768;
const FILTER_BITS: u32 = 22;
const RAW_PROFILE_LIMIT: usize = 256 * 1024;
const MAX_ICC_COMPRESSED: u64 = 2 * MIB;
const MAX_ICC_BYTES: usize = 4 * MIB as usize;

pub fn malformed() -> RpcError {
    RpcError::new(Fault::Failed.code(), "malformed")
}

fn unsupported() -> RpcError {
    RpcError::new(Fault::Failed.code(), "format")
}

/// A decoded image with the metadata a saved copy keeps.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub icc: Option<Vec<u8>>,
    /// Pixels per metre along both axes.
    pub density: Option<(u32, u32)>,
    pub srgb: Option<png::SrgbRenderingIntent>,
    pub gamma: Option<png::ScaledFloat>,
    pub chromaticities: Option<png::SourceChromaticities>,
    /// The body of a cICP chunk.
    pub cicp: Option<[u8; 4]>,
}

impl Image {
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
            + self.icc.as_ref().map_or(0, |p| p.len().div_ceil(4) as u64)
    }
}

struct Layout {
    width: u32,
    height: u32,
    exif: Option<Vec<u8>>,
}

fn be32(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// Checks the length of every chunk before the decoder allocates for any of them.
fn inspect(data: &[u8], available: u64, cancel: &Cancel) -> Result<Layout, RpcError> {
    if data.len() < 33 || data[..16] != *b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return Err(malformed());
    }
    let (width, height, depth) = (be32(data, 16), be32(data, 20), data[24]);
    if width == 0 || height == 0 {
        return Err(malformed());
    }
    if width.max(height) > SIDE || u64::from(width) * u64::from(height) > PIXELS.min(available) {
        return Err(RpcError::new(Fault::Limit.code(), "large"));
    }
    if depth > 8 {
        return Err(unsupported());
    }
    let (mut at, mut extra, mut exif) = (8usize, 0u64, None);
    for index in 0..65536 {
        cancel.check()?;
        if at + 8 > data.len() {
            return Err(malformed());
        }
        let (length, kind) = (be32(data, at), &data[at + 4..at + 8]);
        if matches!(kind, b"acTL" | b"fcTL" | b"fdAT") {
            return Err(unsupported());
        }
        if (kind == b"IHDR" && index > 0) || (kind == b"IEND" && length > 0) {
            return Err(malformed());
        }
        if u64::from(length) > 72 * MIB {
            return Err(Fault::Limit.into());
        }
        if kind == b"iCCP" && u64::from(length) > MAX_ICC_COMPRESSED {
            return Err(Fault::Limit.into());
        }
        if kind != b"IDAT" {
            extra += u64::from(length);
            if extra > 32 * MIB {
                return Err(Fault::Limit.into());
            }
        }
        let body = at + 8;
        let end = body + length as usize;
        if end + 4 > data.len() {
            return Err(malformed());
        }
        if kind == b"eXIf" {
            exif = Some(data[body..end].to_vec());
        }
        at = end + 4;
        if kind == b"IEND" {
            return Ok(Layout {
                width,
                height,
                exif,
            });
        }
    }
    Err(Fault::Limit.into())
}

/// The image orientation of an Exif block, 1 when it names none.
fn orientation(block: &[u8]) -> Result<u32, RpcError> {
    let mut data = block;
    while let Some(rest) = data.strip_prefix(b"Exif\0\0") {
        data = rest;
    }
    if data.is_empty() {
        return Ok(1);
    }
    let little = match data.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") if data.len() >= 8 => false,
        _ => return Err(malformed()),
    };
    if data.len() < 8 {
        return Err(malformed());
    }
    let short = |at: usize| {
        let pair = [*data.get(at)?, *data.get(at + 1)?];
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let long = |at: usize| {
        let quad = [
            *data.get(at)?,
            *data.get(at + 1)?,
            *data.get(at + 2)?,
            *data.get(at + 3)?,
        ];
        Some(if little {
            u32::from_le_bytes(quad)
        } else {
            u32::from_be_bytes(quad)
        })
    };
    let Some(first) = long(4) else { return Ok(1) };
    let first = first as usize;
    let Some(count) = short(first) else {
        return Ok(1);
    };
    for entry in 0..count as usize {
        let at = first + 2 + entry * 12;
        let (Some(tag), Some(kind), Some(values)) = (short(at), short(at + 2), long(at + 4)) else {
            return Ok(1);
        };
        if tag == 0x0112 && values == 1 {
            return Ok(match kind {
                1 | 6 => data.get(at + 8).map_or(1, |v| u32::from(*v)),
                3 | 8 => short(at + 8).map_or(1, u32::from),
                4 | 9 => long(at + 8).unwrap_or(1),
                _ => 1,
            });
        }
    }
    Ok(1)
}

/// The Exif block of a raw profile held in a text chunk.
fn raw_profile(info: &png::Info, cancel: &Cancel) -> Result<Option<Vec<u8>>, RpcError> {
    const KEY: &str = "Raw profile type exif";
    cancel.check()?;
    let text = if let Some(chunk) = info.utf8_text.iter().rfind(|c| c.keyword == KEY) {
        let mut chunk = chunk.clone();
        chunk
            .decompress_text_with_limit(RAW_PROFILE_LIMIT)
            .map_err(|_| malformed())?;
        Some(chunk.get_text().map_err(|_| malformed())?)
    } else if let Some(chunk) = info
        .compressed_latin1_text
        .iter()
        .rfind(|c| c.keyword == KEY)
    {
        let mut chunk = chunk.clone();
        chunk
            .decompress_text_with_limit(RAW_PROFILE_LIMIT)
            .map_err(|_| malformed())?;
        Some(chunk.get_text().map_err(|_| malformed())?)
    } else if let Some(chunk) = info
        .uncompressed_latin1_text
        .iter()
        .rfind(|c| c.keyword == KEY)
    {
        if chunk.text.len() > RAW_PROFILE_LIMIT {
            return Err(malformed());
        }
        Some(chunk.text.clone())
    } else {
        None
    };
    let Some(text) = text else { return Ok(None) };
    if text.len() > RAW_PROFILE_LIMIT {
        return Err(malformed());
    }
    cancel.check()?;
    let digits: String = text.split('\n').skip(3).collect();
    if !digits.len().is_multiple_of(2) {
        return Err(malformed());
    }
    let mut bytes = Vec::with_capacity(digits.len() / 2);
    for pair in digits.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).map_err(|_| malformed())?;
        bytes.push(u8::from_str_radix(pair, 16).map_err(|_| malformed())?);
    }
    Ok(Some(bytes))
}

fn convert_row(color: ColorType, source: &[u8], target: &mut [u8]) {
    match color {
        ColorType::Rgba => target.copy_from_slice(&source[..target.len()]),
        ColorType::Rgb => {
            for (out, pixel) in target.chunks_exact_mut(4).zip(source.chunks_exact(3)) {
                out[..3].copy_from_slice(pixel);
                out[3] = 255;
            }
        }
        ColorType::GrayscaleAlpha => {
            for (out, pixel) in target.chunks_exact_mut(4).zip(source.chunks_exact(2)) {
                out.copy_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        _ => {
            for (out, gray) in target.chunks_exact_mut(4).zip(source) {
                out.copy_from_slice(&[*gray, *gray, *gray, 255]);
            }
        }
    }
}

pub fn decode(data: &[u8], available: u64, cancel: &Cancel) -> Result<Image, RpcError> {
    let layout = inspect(data, available, cancel)?;
    let limits = png::Limits { bytes: 128 << 20 };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(data), limits);
    decoder.set_transformations(Transformations::EXPAND);
    decoder.ignore_checksums(false);
    let mut reader = decoder.read_info().map_err(|_| malformed())?;
    let (width, height) = reader.info().size();
    if (width, height) != (layout.width, layout.height) {
        return Err(malformed());
    }
    let (color, depth) = reader.output_color_type();
    if depth != BitDepth::Eight {
        return Err(malformed());
    }
    let row = width as usize * 4;
    let mut rgba = vec![0u8; row * height as usize];
    if reader.info().interlaced {
        let mut buffer = vec![0u8; reader.output_buffer_size().ok_or_else(malformed)?];
        reader.next_frame(&mut buffer).map_err(|_| malformed())?;
        let line = reader.output_line_size(width).ok_or_else(malformed)?;
        for (target, source) in rgba.chunks_exact_mut(row).zip(buffer.chunks_exact(line)) {
            cancel.check()?;
            convert_row(color, source, target);
        }
    } else {
        for target in rgba.chunks_exact_mut(row) {
            cancel.check()?;
            let source = reader
                .next_row()
                .map_err(|_| malformed())?
                .ok_or_else(malformed)?;
            convert_row(color, source.data(), target);
        }
    }
    reader.finish().map_err(|_| malformed())?;
    cancel.check()?;
    let info = reader.info();
    let block = match layout.exif {
        Some(block) => Some(block),
        None => raw_profile(info, cancel)?,
    };
    let orient = block.map_or(1, |block| orientation(&block).unwrap_or(1));
    let density = info
        .pixel_dims
        .filter(|d| d.unit == png::Unit::Meter)
        .map(|d| (d.xppu, d.yppu));
    let icc = info
        .icc_profile
        .as_ref()
        .filter(|p| p.len() <= MAX_ICC_BYTES && p.get(16..20) == Some(b"RGB "))
        .map(|p| p.to_vec());
    let cicp = info.coding_independent_code_points.map(|c| {
        [
            c.color_primaries,
            c.transfer_function,
            c.matrix_coefficients,
            u8::from(c.is_video_full_range_image),
        ]
    });
    let mut image = Image {
        width,
        height,
        rgba,
        icc,
        density,
        srgb: info.srgb,
        gamma: info.gama_chunk,
        chromaticities: info.chrm_chunk,
        cicp,
    };
    transpose(&mut image, orient);
    Ok(image)
}

/// Applies the orientation of an Exif block so the pixels are upright.
fn transpose(image: &mut Image, orientation: u32) {
    let (w, h) = (image.width as usize, image.height as usize);
    let at = |x: usize, y: usize| (y * w + x) * 4;
    match orientation {
        2 => {
            for y in 0..h {
                for x in 0..w / 2 {
                    for c in 0..4 {
                        image.rgba.swap(at(x, y) + c, at(w - 1 - x, y) + c);
                    }
                }
            }
        }
        3 => {
            let pixels: &mut [[u8; 4]] = as_pixels(&mut image.rgba);
            pixels.reverse();
        }
        4 => {
            let row = w * 4;
            for y in 0..h / 2 {
                let (top, bottom) = image.rgba.split_at_mut((h - 1 - y) * row);
                top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]);
            }
        }
        5..=8 => {
            let mut out = vec![0u8; image.rgba.len()];
            // The destination of source pixel (x, y) in an image of height w and width h.
            let place = |x: usize, y: usize| match orientation {
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                _ => (y, w - 1 - x),
            };
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = place(x, y);
                    let to = (dy * h + dx) * 4;
                    out[to..to + 4].copy_from_slice(&image.rgba[at(x, y)..at(x, y) + 4]);
                }
            }
            image.rgba = out;
            std::mem::swap(&mut image.width, &mut image.height);
        }
        _ => {}
    }
}

fn as_pixels(bytes: &mut [u8]) -> &mut [[u8; 4]] {
    bytes.as_chunks_mut::<4>().0
}

fn muldiv255(a: u32, b: u32) -> u32 {
    let tmp = a * b + 128;
    ((tmp >> 8) + tmp) >> 8
}

/// Convolution weights of one axis in fixed point, with the source range of each output.
struct Weights {
    size: usize,
    taps: Vec<i32>,
    bounds: Vec<(usize, usize)>,
}

fn bicubic(x: f64) -> f64 {
    const A: f64 = -0.5;
    let x = x.abs();
    if x < 1.0 {
        ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        (((x - 5.0) * x + 8.0) * x - 4.0) * A
    } else {
        0.0
    }
}

fn weights(input: usize, in0: f32, in1: f32, output: usize) -> Weights {
    let scale = f64::from(in1 - in0) / output as f64;
    let filter = scale.max(1.0);
    let support = 2.0 * filter;
    let size = support.ceil() as usize * 2 + 1;
    let mut taps = vec![0i32; output * size];
    let mut bounds = Vec::with_capacity(output);
    let mut real = vec![0f64; size];
    for out in 0..output {
        let center = f64::from(in0) + (out as f64 + 0.5) * scale;
        let min = ((center - support + 0.5) as i32).max(0);
        let max = ((center + support + 0.5) as i32).min(input as i32) - min;
        let mut total = 0.0;
        real.fill(0.0);
        for x in 0..max.max(0) as usize {
            let w = bicubic((x as f64 + f64::from(min) - center + 0.5) / filter);
            real[x] = w;
            total += w;
        }
        for (x, w) in real.iter().enumerate().take(max.max(0) as usize) {
            let w = if total != 0.0 { w / total } else { *w };
            let fixed = w * f64::from(1u32 << FILTER_BITS);
            taps[out * size + x] = if w < 0.0 {
                (-0.5 + fixed) as i32
            } else {
                (0.5 + fixed) as i32
            };
        }
        bounds.push((min as usize, max.max(0) as usize));
    }
    Weights { size, taps, bounds }
}

fn clip(sum: i32) -> u8 {
    (sum >> FILTER_BITS).clamp(0, 255) as u8
}

fn premultiply(row: &[u8], out: &mut [u8]) {
    for (to, from) in out.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
        let alpha = u32::from(from[3]);
        for c in 0..3 {
            to[c] = muldiv255(u32::from(from[c]), alpha) as u8;
        }
        to[3] = from[3];
    }
}

fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for c in 0..3 {
                pixel[c] = ((255 * u32::from(pixel[c])) / alpha).min(255) as u8;
            }
        }
    }
}

/// Resamples the source rectangle `(left, top, right, bottom)` of `image` to `out_w` by `out_h`
/// pixels with a bicubic filter on premultiplied colour. `box_` is the sampled area relative to
/// the rectangle's corner.
fn resize(
    image: &Image,
    area: (usize, usize, usize, usize),
    box_: [f32; 4],
    out_w: usize,
    out_h: usize,
    cancel: &Cancel,
) -> Result<Vec<u8>, RpcError> {
    let (left, top, right, bottom) = area;
    let (part_w, part_h) = (right - left, bottom - top);
    let horizontal = weights(part_w, box_[0], box_[2], out_w);
    let vertical = weights(part_h, box_[1], box_[3], out_h);
    let mut out = resample(image, area, &horizontal, &vertical, out_w, out_h, cancel)?;
    unpremultiply(&mut out);
    Ok(out)
}

/// One output pixel of a horizontal pass: the taps weigh the pixels of `line` from `min` on.
fn horizontal_pixel(line: &[u8], min: usize, taps: &[i32]) -> [u8; 4] {
    let mut sum = [1i32 << (FILTER_BITS - 1); 4];
    for (source, tap) in line[min * 4..].chunks_exact(4).zip(taps) {
        for c in 0..4 {
            sum[c] += i32::from(source[c]) * tap;
        }
    }
    sum.map(clip)
}

/// One output row of a vertical pass over rows of `stride` bytes that start at `rows`.
fn vertical_row(rows: &[u8], stride: usize, width: usize, taps: &[i32], out: &mut [u8]) {
    let mut sum = vec![1i32 << (FILTER_BITS - 1); width];
    for (row, tap) in rows.chunks_exact(stride).zip(taps) {
        for (total, value) in sum.iter_mut().zip(&row[..width]) {
            *total += i32::from(*value) * tap;
        }
    }
    for (target, total) in out.iter_mut().zip(sum) {
        *target = clip(total);
    }
}

fn resample(
    image: &Image,
    area: (usize, usize, usize, usize),
    horizontal: &Weights,
    vertical: &Weights,
    out_w: usize,
    out_h: usize,
    cancel: &Cancel,
) -> Result<Vec<u8>, RpcError> {
    let (left, top, right, _) = area;
    let part_w = right - left;
    let first = vertical.bounds[0].0;
    let last = vertical.bounds[out_h - 1].0 + vertical.bounds[out_h - 1].1;
    let mut middle = vec![0u8; out_w * 4 * last.saturating_sub(first)];
    let mut line = vec![0u8; part_w * 4];
    let stride = image.width as usize * 4;
    for (index, target) in middle.chunks_exact_mut(out_w * 4).enumerate() {
        cancel.check()?;
        let start = (top + first + index) * stride + left * 4;
        premultiply(&image.rgba[start..start + part_w * 4], &mut line);
        for (x, pixel) in target.chunks_exact_mut(4).enumerate() {
            let (min, count) = horizontal.bounds[x];
            let taps = &horizontal.taps[x * horizontal.size..x * horizontal.size + count];
            pixel.copy_from_slice(&horizontal_pixel(&line, min, taps));
        }
    }
    let mut out = vec![0u8; out_w * out_h * 4];
    for (y, target) in out.chunks_exact_mut(out_w * 4).enumerate() {
        cancel.check()?;
        let (min, count) = vertical.bounds[y];
        let taps = &vertical.taps[y * vertical.size..y * vertical.size + count];
        let rows = &middle[(min - first) * out_w * 4..];
        vertical_row(rows, out_w * 4, out_w * 4, taps, target);
    }
    Ok(out)
}

/// The pixels of `region` `(x, y, width, height)` of the image drawn at `size`.
pub fn tile(
    image: &Image,
    size: [u32; 2],
    region: [u32; 4],
    cancel: &Cancel,
) -> Result<Vec<u8>, RpcError> {
    let [x, y, width, height] = region.map(|v| v as usize);
    let stride = image.width as usize * 4;
    if size == [image.width, image.height] {
        let mut out = Vec::with_capacity(width * height * 4);
        for row in y..y + height {
            out.extend_from_slice(
                &image.rgba[row * stride + x * 4..row * stride + (x + width) * 4],
            );
        }
        return Ok(out);
    }
    let sx = f64::from(image.width) / f64::from(size[0]);
    let sy = f64::from(image.height) / f64::from(size[1]);
    // The full filter support is cropped before colour is premultiplied.
    let left = (x as f64 * sx - 2.0 * sx.max(1.0)).floor().max(0.0);
    let top = (y as f64 * sy - 2.0 * sy.max(1.0)).floor().max(0.0);
    let right = (((x + width) as f64 * sx + 2.0 * sx.max(1.0)).ceil()).min(f64::from(image.width));
    let bottom =
        (((y + height) as f64 * sy + 2.0 * sy.max(1.0)).ceil()).min(f64::from(image.height));
    let sample = [
        x as f64 * sx - left,
        y as f64 * sy - top,
        right.min((x + width) as f64 * sx) - left,
        bottom.min((y + height) as f64 * sy) - top,
    ];
    if sample[2] - sample[0] < 0.0 || sample[3] - sample[1] < 0.0 {
        return Err(Fault::Invalid.into());
    }
    let area = (left as usize, top as usize, right as usize, bottom as usize);
    resize(image, area, sample.map(|v| v as f32), width, height, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(body);
        out.extend_from_slice(&hasher.finalize().to_be_bytes());
        out
    }

    fn deflate(raw: &[u8]) -> Vec<u8> {
        // Stored blocks keep the fixture independent of the encoder.
        let mut out = vec![0x78, 0x01];
        let (mut a, mut b) = (1u32, 0u32);
        for byte in raw {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        let mut blocks = raw.chunks(65535).peekable();
        while let Some(block) = blocks.next() {
            out.push(u8::from(blocks.peek().is_none()));
            out.extend_from_slice(&(block.len() as u16).to_le_bytes());
            out.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
            out.extend_from_slice(block);
        }
        out.extend_from_slice(&((b << 16) | a).to_be_bytes());
        out
    }

    /// A non-interlaced PNG whose rows are given without filter bytes.
    fn png(
        width: u32,
        height: u32,
        depth: u8,
        color: u8,
        rows: &[&[u8]],
        before: &[Vec<u8>],
        after: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut header = width.to_be_bytes().to_vec();
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[depth, color, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend(chunk(b"IHDR", &header));
        for item in before {
            out.extend_from_slice(item);
        }
        let raw: Vec<u8> = rows
            .iter()
            .flat_map(|r| std::iter::once(0u8).chain(r.iter().copied()))
            .collect();
        out.extend(chunk(b"IDAT", &deflate(&raw)));
        for item in after {
            out.extend_from_slice(item);
        }
        out.extend(chunk(b"IEND", b""));
        out
    }

    fn open(data: &[u8]) -> Result<Image, RpcError> {
        decode(data, PIXELS, &Cancel::default())
    }

    fn tiff(orientation: u16) -> Vec<u8> {
        let mut out = b"II*\0".to_vec();
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0x0112u16.to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&orientation.to_le_bytes());
        out.extend_from_slice(&[0; 6]);
        out
    }

    #[test]
    fn palette_and_gray_pixels_expand_to_rgba() {
        let palette = chunk(b"PLTE", &[255, 0, 0, 0, 255, 0]);
        let trns = chunk(b"tRNS", &[100]);
        let image = open(&png(2, 1, 8, 3, &[&[0, 1]], &[palette, trns], &[])).unwrap();
        assert_eq!(image.rgba, [255, 0, 0, 100, 0, 255, 0, 255]);
        let image = open(&png(2, 1, 8, 0, &[&[7, 200]], &[], &[])).unwrap();
        assert_eq!(image.rgba, [7, 7, 7, 255, 200, 200, 200, 255]);
    }

    #[test]
    fn exif_orientation_turns_the_pixels_upright() {
        let exif = chunk(b"eXIf", &tiff(6));
        let rows: [&[u8]; 2] = [
            &[1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255],
            &[4, 4, 4, 255, 5, 5, 5, 255, 6, 6, 6, 255],
        ];
        let image = open(&png(3, 2, 8, 6, &rows, &[], &[exif])).unwrap();
        assert_eq!(image.size(), (2, 3));
        let firsts: Vec<u8> = image.rgba.chunks(4).map(|p| p[0]).collect();
        assert_eq!(firsts, [4, 1, 5, 2, 6, 3]);
        let broken = chunk(b"eXIf", b"not a tiff");
        let image = open(&png(3, 2, 8, 6, &rows, &[broken], &[])).unwrap();
        assert_eq!(image.size(), (3, 2));
    }

    #[test]
    fn damaged_deep_animated_and_oversized_files_are_refused() {
        let row: &[u8] = &[1, 2, 3, 255];
        let good = png(1, 1, 8, 6, &[row], &[], &[]);
        assert!(open(&good).is_ok());
        let mut flipped = good.clone();
        let at = good.len() - 20;
        flipped[at] ^= 1;
        assert_eq!(open(&flipped).err().unwrap().code(), Fault::Failed.code());
        let mut trailing = good.clone();
        trailing.push(0);
        assert!(open(&trailing).is_ok());
        let animated = png(1, 1, 8, 6, &[row], &[chunk(b"acTL", &[0; 8])], &[]);
        assert_eq!(open(&animated).err().unwrap().code(), Fault::Failed.code());
        let deep = png(1, 1, 16, 6, &[&[0; 8]], &[], &[]);
        assert_eq!(open(&deep).err().unwrap().code(), Fault::Failed.code());
        let wide = png(40000, 1, 8, 6, &[row], &[], &[]);
        assert_eq!(open(&wide).err().unwrap().code(), Fault::Limit.code());
        let large = png(6000, 6000, 8, 6, &[row], &[], &[]);
        assert_eq!(open(&large).err().unwrap().code(), Fault::Limit.code());
        assert_eq!(
            decode(&good, 0, &Cancel::default()).err().unwrap().code(),
            Fault::Limit.code()
        );
    }

    #[test]
    fn scaled_tiles_keep_their_resampled_values() {
        let rgba: Vec<u8> = (0..6)
            .flat_map(|y| {
                (0..7).flat_map(move |x| {
                    let gray = ((x * 37 + y * 91) % 256) as u8;
                    [gray, gray, gray, [255, 200, 128, 0, 90, 255][(x + y) % 6]]
                })
            })
            .collect();
        let image = Image {
            width: 7,
            height: 6,
            rgba,
            icc: None,
            density: None,
            srgb: None,
            gamma: None,
            chromaticities: None,
            cicp: None,
        };
        let cancel = Cancel::default();
        let same = tile(&image, [7, 6], [1, 1, 2, 2], &cancel).unwrap();
        assert_eq!(same[..4], image.rgba[(7 + 1) * 4..(7 + 1) * 4 + 4]);
        let small = tile(&image, [4, 3], [1, 0, 3, 3], &cancel).unwrap();
        assert_eq!(
            small,
            [
                71, 71, 71, 64, 162, 162, 162, 160, 129, 129, 129, 242, 90, 90, 90, 171, 116, 116,
                116, 230, 112, 112, 112, 107, 135, 135, 135, 230, 104, 104, 104, 88, 143, 143, 143,
                101
            ]
        );
        let tall: Vec<u8> = (0..20)
            .flat_map(|y| {
                (0..7).flat_map(move |x| {
                    let gray = ((x * 53 + y * 29) % 256) as u8;
                    [
                        gray,
                        gray,
                        gray,
                        [255, 200, 128, 0, 90, 255][(x * 3 + y) % 6],
                    ]
                })
            })
            .collect();
        let tall = Image {
            width: 7,
            height: 20,
            rgba: tall,
            icc: None,
            density: None,
            srgb: None,
            gamma: None,
            chromaticities: None,
            cicp: None,
        };
        let squeezed = tile(&tall, [7, 5], [0, 0, 7, 5], &cancel).unwrap();
        assert_eq!(
            squeezed[..16],
            [
                26, 26, 26, 143, 128, 128, 128, 159, 148, 148, 148, 143, 195, 195, 195, 159
            ]
        );
        assert_eq!(
            squeezed[squeezed.len() - 8..],
            [193, 193, 193, 121, 59, 59, 59, 183]
        );
        let large = tile(&image, [14, 12], [3, 2, 5, 4], &cancel).unwrap();
        assert_eq!(
            large[..16],
            [
                103, 103, 103, 121, 85, 85, 85, 45, 175, 175, 175, 16, 241, 241, 241, 37
            ]
        );
        assert_eq!(large[large.len() - 4..], [59, 59, 59, 255]);
    }

    fn raw_exif_text(orientation: u16) -> String {
        let bytes = tiff(orientation);
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!("\nexif\n{}\n{hex}\n", bytes.len())
    }

    fn ztxt(keyword: &[u8], compressed: &[u8]) -> Vec<u8> {
        let mut body = keyword.to_vec();
        body.push(0);
        body.push(0);
        body.extend_from_slice(compressed);
        chunk(b"zTXt", &body)
    }

    #[test]
    fn multiple_ztxt_chunks_use_only_last_and_bound_decompression() {
        let rows: [&[u8]; 2] = [
            &[1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255],
            &[4, 4, 4, 255, 5, 5, 5, 255, 6, 6, 6, 255],
        ];
        let key = b"Raw profile type exif";
        let broken = ztxt(key, b"not-valid-zlib");
        let valid = ztxt(key, &deflate(raw_exif_text(6).as_bytes()));
        let image = open(&png(3, 2, 8, 6, &rows, &[], &[broken.clone(), valid])).unwrap();
        assert_eq!(image.size(), (2, 3));

        let mut itxt_body = key.to_vec();
        itxt_body.extend_from_slice(&[0, 0, 0, 0, 0]);
        itxt_body.extend_from_slice(raw_exif_text(6).as_bytes());
        let itxt = chunk(b"iTXt", &itxt_body);
        let image = open(&png(3, 2, 8, 6, &rows, &[], &[broken, itxt])).unwrap();
        assert_eq!(image.size(), (2, 3));

        let oversized = ztxt(key, &deflate(&vec![b'0'; RAW_PROFILE_LIMIT + 1024]));
        let row: &[u8] = &[1, 2, 3, 255];
        assert_eq!(
            open(&png(1, 1, 8, 6, &[row], &[], &[oversized]))
                .err()
                .unwrap()
                .code(),
            Fault::Failed.code()
        );
    }

    #[test]
    fn oversized_iccp_chunks_are_bounded() {
        let row: &[u8] = &[1, 2, 3, 255];
        let mut raw_body = b"p\0\0".to_vec();
        raw_body.resize(MAX_ICC_COMPRESSED as usize + 16, 0);
        let raw_oversized = png(1, 1, 8, 6, &[row], &[chunk(b"iCCP", &raw_body)], &[]);
        assert_eq!(
            open(&raw_oversized).err().unwrap().code(),
            Fault::Limit.code()
        );

        let encode_with_icc = |profile: Vec<u8>| {
            let mut info = png::Info::with_size(1, 1);
            info.color_type = ColorType::Rgba;
            info.bit_depth = BitDepth::Eight;
            info.icc_profile = Some(std::borrow::Cow::Owned(profile));
            let mut encoded = Vec::new();
            let encoder = png::Encoder::with_info(&mut encoded, info).unwrap();
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(row).unwrap();
            writer.finish().unwrap();
            encoded
        };

        let mut huge = vec![0u8; MAX_ICC_BYTES + 64];
        huge[16..20].copy_from_slice(b"RGB ");
        let image = open(&encode_with_icc(huge)).unwrap();
        assert!(image.icc.is_none());
        assert_eq!(image.pixels(), 1);

        let mut small = vec![0u8; 400];
        small[16..20].copy_from_slice(b"RGB ");
        let image = open(&encode_with_icc(small.clone())).unwrap();
        assert_eq!(image.icc.as_deref(), Some(small.as_slice()));
        assert_eq!(image.pixels(), 1 + 100);
    }
}
