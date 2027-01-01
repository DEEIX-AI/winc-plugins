//! Draws strips of a page and cuts tiles from them.

use crate::night::{self, Night};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use typst::foundations::Smart;
use typst::layout::{Abs, Frame, FrameItem, Point, Size, Transform};
use typst::visualize::{Color, Geometry, ImageKind, Paint};
use typst_layout::Page;
use typst_render::RenderOptions;

const STRIP_HEIGHT: u32 = 1024;
const STRIP_PIXELS: u64 = 16 << 20;
const STRIPS: usize = 4;
const IMAGE_PIXELS: f64 = 48e6;
const EDGE: u32 = 4;

/// Position and size in pixels of the page.
pub type Rect = [u32; 4];

/// Premultiplied pixels of a part of a page. A gradient of the page fill is not included.
pub struct Strip {
    index: usize,
    scale: f64,
    area: Rect,
    origin: [u32; 2],
    width: u32,
    pixels: Vec<u8>,
    night: Option<Night>,
    /// How much of each pixel is a photo or another pixel image, when these keep their colors.
    photos: Vec<u8>,
}

impl Strip {
    /// Returns nothing when the images in the area are too large or the drawing fails.
    pub fn draw(
        page: &Page,
        index: usize,
        scale: f64,
        area: Rect,
        night: Option<Night>,
    ) -> Option<Self> {
        let [x, y, w, h] = area;
        // Keep antialiased edges away from the clip boundary of the canvas.
        let origin = [x.saturating_sub(EDGE), y.saturating_sub(EDGE)];
        let width = x + w + EDGE - origin[0];
        let height = y + h + EDGE - origin[1];
        let pt = |px: u32| Abs::pt(f64::from(px) / scale);

        let mut content = if has_images(&page.frame) {
            let bounds = [origin[0], origin[1], origin[0] + width, origin[1] + height];
            let bounds = bounds.map(|px| f64::from(px) / scale);
            let mut pixels = IMAGE_PIXELS;
            keep_visible(
                &page.frame,
                Transform::identity(),
                bounds,
                scale,
                &mut pixels,
            )?
        } else {
            page.frame.clone()
        };
        let swapped = night.is_some() && !night::is_dark(page);
        let photos = (swapped && has_images(&content)).then(|| photos(&content));
        let mut fill = page.fill_or_white();
        match &fill {
            Some(Paint::Tiling(_)) => content.fill(fill.take().unwrap()),
            Some(Paint::Gradient(_)) => fill = None,
            _ => {}
        }
        let render = |content, fill| {
            let mut frame = Frame::hard(Size::new(pt(width), pt(height)));
            frame.push_frame(Point::new(-pt(origin[0]), -pt(origin[1])), content);
            let mut part = page.clone();
            part.frame = frame;
            part.fill = Smart::Custom(fill);
            let options = RenderOptions {
                pixel_per_pt: scale.into(),
                render_bleed: false,
            };
            // Some tilings make the rasteriser panic at certain scales.
            let pixels =
                catch_unwind(AssertUnwindSafe(|| typst_render::render(&part, &options))).ok()?;
            ((pixels.width(), pixels.height()) == (width, height)).then(|| pixels.take())
        };
        let pixels = render(content, fill)?;
        let photos = match photos {
            Some(photos) => render(photos, None)?
                .into_iter()
                .skip(3)
                .step_by(4)
                .collect(),
            None => vec![],
        };
        Some(Self {
            index,
            scale,
            area,
            origin,
            width,
            pixels,
            night,
            photos,
        })
    }

    /// Straight RGBA pixels of a part of the strip. They are opaque on a dark background.
    pub fn cut(&self, page: &Page, [x, y, w, h]: Rect) -> Vec<u8> {
        let fill = page.fill_or_white();
        let gradient = match &fill {
            Some(Paint::Gradient(gradient)) => Some(gradient),
            _ => None,
        };
        let swapped = self.night.filter(|_| !night::is_dark(page));
        let size = page.frame.size();
        let whole = [size.x, size.y].map(|side| (side.to_pt() * self.scale).ceil() as f32);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for row in y..y + h {
            let start = (row - self.origin[1]) as usize * self.width as usize
                + (x - self.origin[0]) as usize;
            let line = &self.pixels[start * 4..(start + w as usize) * 4];
            for (column, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
                let mut pixel = pixel.map(u32::from);
                if let Some(gradient) = gradient
                    && pixel[3] != 255
                {
                    let at = ((x + column as u32) as f32, row as f32);
                    let color = gradient.sample_at(at, (whole[0], whole[1])).to_rgb();
                    let hidden = (255 - pixel[3]) as f32 * color.alpha;
                    for (value, part) in
                        pixel
                            .iter_mut()
                            .zip([color.red, color.green, color.blue, 1.0])
                    {
                        *value += (part * hidden).round() as u32;
                    }
                }
                if self.night.is_some() {
                    let [r, g, b, a] = pixel;
                    let color = [r, g, b].map(|value| (value + 255 - a).min(255) as u8);
                    let photo = self.photos.get(start + column).copied().unwrap_or(0);
                    let shown = match swapped {
                        Some(night) if photo != 255 => {
                            let shade = night.shade(color);
                            let part = u32::from(photo);
                            std::array::from_fn(|i| {
                                let [old, new] = [color[i], shade[i]].map(u32::from);
                                ((old * part + new * (255 - part)) / 255) as u8
                            })
                        }
                        _ => color,
                    };
                    out.extend(shown);
                    out.push(255);
                    continue;
                }
                let alpha = pixel[3];
                if alpha != 0 && alpha != 255 {
                    for value in &mut pixel[..3] {
                        *value = (*value * 255 + alpha / 2) / alpha;
                    }
                }
                out.extend(pixel.map(|value| value.min(255) as u8));
            }
        }
        out
    }

    fn covers(&self, index: usize, scale: f64, [x, y, w, h]: Rect) -> bool {
        let [left, top, width, height] = self.area;
        self.index == index
            && self.scale == scale
            && x >= left
            && y >= top
            && x + w <= left + width
            && y + h <= top + height
    }
}

/// The strips drawn last. The tiles of one row and the next share a strip.
#[derive(Default)]
pub struct Strips(RefCell<VecDeque<Strip>>);

impl Strips {
    pub fn tile(
        &self,
        page: &Page,
        index: usize,
        scale: f64,
        size: [u32; 2],
        rect: Rect,
        night: Option<Night>,
    ) -> Option<Vec<u8>> {
        let mut strips = self.0.borrow_mut();
        if let Some(strip) = strips.iter().find(|s| s.covers(index, scale, rect)) {
            return Some(strip.cut(page, rect));
        }
        let [_, y, _, h] = rect;
        let top = y - y % STRIP_HEIGHT;
        let height = (y + h - top).max(STRIP_HEIGHT).min(size[1] - top);
        let area = if u64::from(size[0]) * u64::from(height) <= STRIP_PIXELS {
            [0, top, size[0], height]
        } else {
            rect
        };
        strips.truncate(STRIPS - 1);
        let strip = Strip::draw(page, index, scale, area, night)?;
        let tile = strip.cut(page, rect);
        strips.push_front(strip);
        Some(tile)
    }
}

fn has_images(frame: &Frame) -> bool {
    frame.items().any(|(_, item)| match item {
        FrameItem::Group(group) => has_images(&group.frame),
        FrameItem::Image(..) => true,
        _ => false,
    })
}

/// The areas of the pixel images of a frame.
fn photos(frame: &Frame) -> Frame {
    let mut areas = Frame::new(frame.size(), frame.kind());
    for (pos, item) in frame.items() {
        let area = match item {
            FrameItem::Group(group) if has_images(&group.frame) => {
                let mut group = group.clone();
                group.frame = photos(&group.frame);
                FrameItem::Group(group)
            }
            FrameItem::Image(image, size, span) if matches!(image.kind(), ImageKind::Raster(_)) => {
                FrameItem::Shape(Geometry::Rect(*size).filled(Color::BLACK), *span)
            }
            _ => continue,
        };
        areas.push(*pos, area);
    }
    areas
}

// The rasteriser scales every image of a frame to its full size, also outside the canvas.
// Drop the images outside `bounds` and count the pixels of the others.
fn keep_visible(
    frame: &Frame,
    ts: Transform,
    bounds: [f64; 4],
    scale: f64,
    pixels: &mut f64,
) -> Option<Frame> {
    let mut kept = Frame::new(frame.size(), frame.kind());
    for (pos, item) in frame.items() {
        let item = match item {
            FrameItem::Group(group) if has_images(&group.frame) => {
                let ts = ts
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                let mut group = group.clone();
                group.frame = keep_visible(&group.frame, ts, bounds, scale, pixels)?;
                FrameItem::Group(group)
            }
            FrameItem::Image(image, size, _) => {
                let z = Abs::zero();
                let corners = [(z, z), (size.x, z), (size.x, size.y), (z, size.y)]
                    .map(|(x, y)| Point::new(pos.x + x, pos.y + y).transform(ts));
                let xs = corners.map(|p| p.x.to_pt());
                let ys = corners.map(|p| p.y.to_pt());
                let min = |values: [f64; 4]| values.into_iter().fold(f64::INFINITY, f64::min);
                let max = |values: [f64; 4]| values.into_iter().fold(f64::NEG_INFINITY, f64::max);
                if max(xs) < bounds[0]
                    || max(ys) < bounds[1]
                    || min(xs) > bounds[2]
                    || min(ys) > bounds[3]
                {
                    continue;
                }
                let ratio = image.width() / image.height();
                let zoom = ts.sx.get().hypot(ts.ky.get()) * scale;
                let width = (zoom * size.x.to_pt().max(size.y.to_pt() * ratio)).ceil();
                *pixels -= width * (width / ratio).ceil();
                if !pixels.is_finite() || *pixels < 0.0 {
                    return None;
                }
                item.clone()
            }
            _ => item.clone(),
        };
        kept.push(*pos, item);
    }
    Some(kept)
}
