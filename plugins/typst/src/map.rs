//! Relates lines of the document in the editor to places on the pages.

use crate::engine::Cursor;
use crate::world::Project;
use std::collections::HashMap;
use typst::World;
use typst::introspection::{Location, Tag};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::model::{HeadingElem, OutlineElem};
use typst::pdf::ArtifactElem;
use typst::syntax::{Source, Span, SyntaxKind, SyntaxNode};
use typst_layout::PagedDocument;

#[derive(Clone, Copy)]
pub struct Place {
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

impl Place {
    fn key(self) -> (usize, f64) {
        (self.page, self.y)
    }
}

/// `line` counts from zero.
#[derive(Clone, Copy)]
pub struct Anchor {
    pub line: usize,
    pub place: Place,
}

pub struct SourceMap {
    /// Start of every line of the source.
    lines: Vec<usize>,
    /// The first place of every source position, in the order of the source.
    spots: Vec<(usize, Place)>,
    /// The same for headers, footers and the outline.
    asides: Vec<(usize, Place)>,
    /// Lines whose places follow one another down the pages.
    anchors: Vec<Anchor>,
    /// Height of all earlier pages, for every page.
    tops: Vec<f64>,
    /// Where the document starts and ends on the pages.
    range: Option<(Place, Place)>,
}

/// The byte a span and an offset in its text refer to.
pub fn resolve(source: &Source, span: Span, offset: usize) -> Option<usize> {
    let node = source.find(span)?;
    let range = node.range();
    Some(match node.kind() {
        SyntaxKind::Text | SyntaxKind::MathText => (range.start + offset).min(range.end),
        _ => range.start,
    })
}

// The first and the last byte the text of every node can refer to.
fn ranges(node: &SyntaxNode, mut at: usize, out: &mut HashMap<Span, (usize, usize)>) {
    let end = match node.kind() {
        SyntaxKind::Text | SyntaxKind::MathText => at + node.len(),
        _ => at,
    };
    out.insert(node.span(), (at, end));
    for child in node.children() {
        ranges(child, at, out);
        at += child.len();
    }
}

struct Walk {
    ranges: HashMap<Span, (usize, usize)>,
    skipped: Vec<Location>,
    open_headings: Vec<Location>,
    page: usize,
    spots: Vec<(usize, Place)>,
    asides: Vec<(usize, Place)>,
    headings: Vec<(usize, Place)>,
    range: Option<(Place, Place)>,
}

impl Walk {
    fn add(&mut self, (span, offset): (Span, usize), point: Point, height: Abs) {
        let Some(&(start, end)) = self.ranges.get(&span) else {
            return;
        };
        let place = Place {
            page: self.page,
            x: point.x.to_pt(),
            y: point.y.to_pt(),
        };
        let list = if !self.skipped.is_empty() {
            &mut self.asides
        } else if !self.open_headings.is_empty() {
            &mut self.headings
        } else {
            &mut self.spots
        };
        list.push(((start + offset).min(end), place));
        if self.skipped.is_empty() {
            let bottom = Place {
                y: place.y + height.to_pt(),
                ..place
            };
            let (first, last) = self.range.get_or_insert((place, bottom));
            if place.key() < first.key() {
                *first = place;
            }
            if bottom.key() > last.key() {
                *last = bottom;
            }
        }
    }

    fn walk(&mut self, frame: &Frame, ts: Transform) {
        for (pos, item) in frame.items() {
            let here = ts.pre_concat(Transform::translate(pos.x, pos.y));
            let origin = Point::zero().transform(here);
            match item {
                FrameItem::Group(group) => {
                    self.walk(&group.frame, here.pre_concat(group.transform));
                }
                FrameItem::Tag(Tag::Start(elem, _)) => {
                    if elem.is::<OutlineElem>() || elem.is::<ArtifactElem>() {
                        self.skipped.extend(elem.location());
                    } else if elem.is::<HeadingElem>() {
                        self.open_headings.extend(elem.location());
                    }
                }
                FrameItem::Tag(Tag::End(location, ..)) => {
                    self.skipped.retain(|open| open != location);
                    self.open_headings.retain(|open| open != location);
                }
                FrameItem::Text(text) => {
                    let metrics = text.font.metrics();
                    let ascender = metrics.ascender.at(text.size);
                    let height = ascender - metrics.descender.at(text.size);
                    let mut x = Abs::zero();
                    let mut last = None;
                    for glyph in &text.glyphs {
                        if last != Some(glyph.span.0) {
                            last = Some(glyph.span.0);
                            let span = (glyph.span.0, glyph.span.1.into());
                            self.add(span, Point::new(x, -ascender).transform(here), height);
                        }
                        x += glyph.x_advance.at(text.size);
                    }
                }
                FrameItem::Shape(shape, span) => {
                    let height = shape.geometry.bbox(None).max.y;
                    self.add((*span, 0), origin, height);
                }
                FrameItem::Image(_, size, span) => self.add((*span, 0), origin, size.y),
                FrameItem::Link(..) => {}
            }
        }
    }
}

fn first_places(mut list: Vec<(usize, Place)>) -> Vec<(usize, Place)> {
    list.sort_by_key(|(byte, _)| *byte);
    list.dedup_by_key(|(byte, _)| *byte);
    list
}

// The longest run of lines whose places move down the pages.
fn increasing(candidates: &[Anchor]) -> Vec<Anchor> {
    let before = |a: Place, b: Place| a.page < b.page || (a.page == b.page && a.y + 0.01 < b.y);
    let mut ends: Vec<usize> = vec![];
    let mut previous = vec![None; candidates.len()];
    for (i, anchor) in candidates.iter().enumerate() {
        let length = ends.partition_point(|&end| before(candidates[end].place, anchor.place));
        previous[i] = length.checked_sub(1).map(|n| ends[n]);
        if length == ends.len() {
            ends.push(i);
        } else {
            ends[length] = i;
        }
    }
    let mut out = vec![];
    let mut next = ends.last().copied();
    while let Some(i) = next {
        out.push(candidates[i]);
        next = previous[i];
    }
    out.reverse();
    out
}

impl SourceMap {
    pub fn new(world: &Project, doc: &PagedDocument) -> Self {
        let source = world.document();
        let mut walk = Walk {
            ranges: HashMap::new(),
            skipped: vec![],
            open_headings: vec![],
            page: 0,
            spots: vec![],
            asides: vec![],
            headings: vec![],
            range: None,
        };
        ranges(source.root(), 0, &mut walk.ranges);
        let mut tops = vec![];
        let mut top = 0.0;
        for (i, page) in doc.pages().iter().enumerate() {
            tops.push(top);
            top += page.frame.height().to_pt();
            walk.page = i;
            walk.walk(&page.frame, Transform::identity());
        }
        let places = walk.spots.iter().chain(&walk.headings);
        let lowest = places
            .filter(|(_, place)| place.page == walk.page)
            .fold(0.0, |y, (_, place)| place.y.max(y));
        let ends = source.text().match_indices('\n').map(|(i, _)| i + 1);
        let lines: Vec<_> = std::iter::once(0).chain(ends).collect();
        // The place in a heading comes before one where its text is repeated.
        let spots = first_places([walk.headings, walk.spots].concat());
        let asides = first_places(walk.asides);

        let mut candidates: Vec<Anchor> = vec![];
        for &(byte, mut place) in &spots {
            let line = lines.partition_point(|&start| start <= byte) - 1;
            if candidates.last().is_none_or(|last| last.line != line) {
                let height = doc.pages()[place.page].frame.height().to_pt();
                place.y = place.y.clamp(0.0, height);
                candidates.push(Anchor { line, place });
            }
        }
        let mut anchors = increasing(&candidates);
        // The ends of a part are not those of the pages.
        let whole = source.id() == world.main();
        let top = Place {
            page: 0,
            x: 0.0,
            y: 0.0,
        };
        if anchors
            .first()
            .is_some_and(|a| whole && a.line > 0 && a.place.key() > top.key())
        {
            anchors.insert(
                0,
                Anchor {
                    line: 0,
                    place: top,
                },
            );
        }
        if let (Some(last), Some(page)) = (anchors.last(), doc.pages().last()) {
            let place = Place {
                page: doc.pages().len() - 1,
                x: 0.0,
                y: lowest.min(page.frame.height().to_pt()),
            };
            let line = lines.len() - 1;
            if whole && line > last.line && place.key() > last.place.key() {
                anchors.push(Anchor { line, place });
            }
        }
        Self {
            lines,
            spots,
            asides,
            anchors,
            tops,
            range: walk.range,
        }
    }

    /// Where a document that is only a part of the pages starts and ends on them.
    pub fn range(&self) -> Option<(Place, Place)> {
        self.range
    }

    fn offset(&self, page: usize, y: f64) -> f64 {
        self.tops[page] + y
    }

    /// The place for a position in the source, or the one level with its line.
    pub fn jump(&self, (line, _): Cursor, byte: usize) -> Option<Place> {
        let start = *self.lines.get(line - 1)?;
        let on_line = |list: &[(usize, Place)]| {
            let end = self.lines.get(line).copied().unwrap_or(usize::MAX);
            let after = list.partition_point(|(at, _)| *at <= byte);
            let before = after.checked_sub(1).map(|i| list[i]);
            let next = list.get(after).copied();
            before
                .filter(|(at, _)| *at >= start)
                .or(next.filter(|(at, _)| *at < end))
        };
        on_line(&self.spots)
            .or_else(|| on_line(&self.asides))
            .map(|(_, place)| place)
            .or_else(|| Some(self.place(line - 1, 0)?.0))
    }

    /// The place level with a line, and up to `count` anchors around it.
    pub fn place(&self, line: usize, count: usize) -> Option<(Place, &[Anchor])> {
        let after = self.anchors.partition_point(|a| a.line <= line);
        let i = after.saturating_sub(1);
        let anchor = self.anchors.get(i)?;
        let mut place = anchor.place;
        if let Some(next) = self.anchors.get(i + 1)
            && line > anchor.line
        {
            let part = (line - anchor.line) as f64 / (next.line - anchor.line) as f64;
            let start = self.offset(place.page, place.y);
            let end = self.offset(next.place.page, next.place.y);
            let y = start + (end - start) * part;
            place.page = self.tops.partition_point(|top| *top <= y) - 1;
            place.y = y - self.tops[place.page];
        }
        let first = i.saturating_sub(count / 2);
        let last = (first + count).min(self.anchors.len());
        Some((place, &self.anchors[first..last]))
    }

    /// The line level with a place.
    pub fn line(&self, page: usize, y: f64) -> Option<usize> {
        let after = self.anchors.partition_point(|a| a.place.key() <= (page, y));
        let i = after.saturating_sub(1);
        let anchor = self.anchors.get(i)?;
        let start = self.offset(anchor.place.page, anchor.place.y);
        let y = self.offset(page, y);
        if let Some(next) = self.anchors.get(i + 1)
            && y > start
        {
            let end = self.offset(next.place.page, next.place.y);
            let part = (y - start) / (end - start);
            return Some(anchor.line + ((next.line - anchor.line) as f64 * part) as usize);
        }
        Some(anchor.line)
    }
}

/// The glyphs whose line of text runs past the point, the closest first.
pub fn beside(frame: &Frame, point: Point) -> Vec<(Span, usize)> {
    fn visit(frame: &Frame, point: Point, found: &mut Vec<(f64, Span, usize)>) {
        for (pos, item) in frame.items() {
            let local = point - *pos;
            match item {
                FrameItem::Group(group) => {
                    if let Some(inverse) = group.transform.invert() {
                        visit(&group.frame, local.transform_inf(inverse), found);
                    }
                }
                FrameItem::Text(text) => {
                    let metrics = text.font.metrics();
                    let above = -metrics.ascender.at(text.size) - local.y;
                    let below = local.y + metrics.descender.at(text.size);
                    let dy = above.max(below).max(Abs::zero());
                    if dy > text.size * 0.5 {
                        continue;
                    }
                    let mut x = Abs::zero();
                    let mut best: Option<(Abs, Span, usize)> = None;
                    for glyph in &text.glyphs {
                        let end = x + glyph.x_advance.at(text.size);
                        let dx = (x - local.x).max(local.x - end).max(Abs::zero());
                        if best.is_none_or(|(distance, ..)| dx < distance) {
                            best = Some((dx, glyph.span.0, glyph.span.1.into()));
                        }
                        x = end;
                    }
                    if let Some((dx, span, offset)) = best {
                        found.push(((dy * 4.0 + dx).to_pt(), span, offset));
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = vec![];
    visit(frame, point, &mut found);
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
        .into_iter()
        .map(|(_, span, offset)| (span, offset))
        .collect()
}
