use crate::engine::Snapshot;
use std::collections::BTreeMap;
use typst::foundations::{Content, Smart, Str, StyleChain, Value};
use typst::introspection::{Location, PagedPosition, Tag};
use typst::layout::{Abs, Dir, Frame, FrameItem, GridCell, Point, RepeatElem, Transform};
use typst::math::EquationElem;
use typst::model::{Destination, TableCell};
use typst::syntax::Span;
use typst::text::{RawLine, TextItem};

pub type Quad = [f64; 8];

pub struct Run {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub rtl: bool,
    pub quad: Quad,
    pub clusters: Vec<(usize, f64, f64)>,
}

pub enum Target {
    Url(String),
    Page(PagedPosition),
}
pub struct Link {
    pub quad: Quad,
    pub target: Target,
}

#[derive(PartialEq)]
enum Inside {
    Equation,
    Repeat,
}

/// Column and row of a table cell.
type Cell = (usize, usize);

/// Left and right end of the text added last, its baseline and its font size.
#[derive(Clone, Copy)]
struct End {
    base: Point,
    from: Point,
    at: Point,
    size: Abs,
}

#[derive(Default)]
pub struct Layer {
    pub text: String,
    pub runs: Vec<Run>,
    pub links: Vec<Link>,
    count: usize,
    glyphs: usize,
    end: Option<End>,
    inside: Vec<(Location, Inside)>,
    equation_starts: bool,
    cell: Option<Cell>,
    next_cell: Option<Cell>,
    continuation: Option<(Span, u16)>,
    line: usize,
}

// Marks that are part of the typeset text but not of the words in it.
fn hidden(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{2060}' | '\u{202a}'..='\u{202e}')
}

fn is_rtl(item: &TextItem) -> bool {
    let rtl =
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}');
    match (item.glyphs.first(), item.glyphs.last()) {
        (Some(a), Some(b)) if a.range.start != b.range.start => a.range.start > b.range.start,
        _ => item.lang.dir() == Dir::RTL || item.text.chars().any(rtl),
    }
}

fn is_blank(item: &TextItem) -> bool {
    item.text.chars().all(char::is_whitespace)
}

// Whether the corners of a box differ in both x and y.
fn has_area(quad: &Quad) -> bool {
    [0, 1].into_iter().all(|axis| {
        let side = [0, 2, 4, 6].map(|i| quad[i + axis] as f32);
        side.iter().any(|v| *v > side[0]) || side.iter().any(|v| *v < side[0])
    })
}

fn corners(ts: Transform, top: Abs, bottom: Abs, width: Abs) -> Option<Quad> {
    let z = Abs::zero();
    let mut out = [0.0; 8];
    for (pair, (x, y)) in out.as_chunks_mut::<2>().0.iter_mut().zip([
        (z, top),
        (width, top),
        (width, bottom),
        (z, bottom),
    ]) {
        let p = Point::new(x, y).transform(ts);
        pair[0] = p.x.to_pt();
        pair[1] = p.y.to_pt();
    }
    out.iter().all(|v| v.is_finite()).then_some(out)
}

impl Layer {
    pub fn extract(doc: &Snapshot, index: usize) -> Option<Self> {
        let mut layer = Self::default();
        layer.walk(
            doc,
            &doc.pages().get(index)?.frame,
            Transform::identity(),
            0,
        )?;
        layer.join_graphemes()?;
        Some(layer)
    }

    // A font or style change can split a grapheme across shaped runs.
    // Extend its first cluster through the last scalar, retaining ligatures.
    fn join_graphemes(&mut self) -> Option<()> {
        if self.text.is_ascii() {
            return Some(());
        }
        let mut bounds = Vec::with_capacity(self.count + 1);
        bounds.push(0);
        for part in Str::from(self.text.as_str()).clusters().iter() {
            let Value::Str(s) = part else { return None };
            let n = s.as_str().chars().count();
            let end = bounds.len() - 1 + n;
            bounds.resize(end + 1, end);
        }
        self.runs.retain_mut(|run| {
            run.start = bounds[run.start];
            run.end = bounds[run.end];
            let mut kept = 0;
            for i in 0..run.clusters.len() {
                let (end, left, right) = run.clusters[i];
                if end <= run.start {
                    continue;
                }
                if kept > 0 && end <= run.clusters[kept - 1].0 {
                    let last = &mut run.clusters[kept - 1];
                    last.1 = last.1.min(left);
                    last.2 = last.2.max(right);
                } else {
                    run.clusters[kept] = (bounds[end], left, right);
                    kept += 1;
                }
            }
            run.clusters.truncate(kept);
            kept != 0
        });
        Some(())
    }

    fn walk(&mut self, doc: &Snapshot, frame: &Frame, ts: Transform, depth: usize) -> Option<()> {
        if depth > 96 {
            return None;
        }
        let items: Vec<_> = frame.items().collect();
        // Whether the text before an index ends where the text after it begins.
        let joins = |i: usize| {
            let is_item = |entry: &&&(Point, FrameItem)| !matches!(entry.1, FrameItem::Tag(_));
            let before = items[..i].iter().rev().find(is_item);
            match (before, items[i..].iter().find(is_item)) {
                (Some((a, FrameItem::Text(text))), Some((b, FrameItem::Text(_)))) => {
                    a.y == b.y && (a.x + text.width()).approx_eq(b.x)
                }
                _ => false,
            }
        };
        let mut next = 0;
        while let Some((pos, item)) = items.get(next) {
            let here = ts.pre_concat(Transform::translate(pos.x, pos.y));
            let first = next;
            next += 1;
            match item {
                FrameItem::Group(group) => {
                    self.walk(
                        doc,
                        &group.frame,
                        here.pre_concat(group.transform),
                        depth + 1,
                    )?;
                }
                FrameItem::Tag(tag) => self.tag(tag),
                FrameItem::Text(item) if is_rtl(item) || is_blank(item) => {
                    // The pieces of a text in several fonts lie from left to right. A blank
                    // without width ends a line on either side. A blank that touches the text around
                    // the pieces is not one of them.
                    let mut last = pos;
                    let mut rtl = is_rtl(item);
                    let alone = !rtl && joins(first);
                    while !alone
                        && let Some((pos, FrameItem::Text(item))) = items.get(next)
                        && (is_rtl(item) || is_blank(item) && item.width() > Abs::zero())
                        && pos.y == last.y
                        && pos.x >= last.x
                    {
                        last = pos;
                        rtl |= is_rtl(item);
                        next += 1;
                    }
                    while next > first + 1
                        && matches!(items[next - 1].1, FrameItem::Text(ref item) if is_blank(item))
                        && joins(next)
                    {
                        next -= 1;
                    }
                    if !rtl {
                        next = first + 1;
                    }
                    let start = Point::zero().transform(here);
                    let mut right = None;
                    for (pos, item) in items[first..next].iter().rev() {
                        if let FrameItem::Text(item) = item {
                            let here = ts.pre_concat(Transform::translate(pos.x, pos.y));
                            self.append(item, here, start)?;
                            right = right.or(self.end.map(|end| end.at));
                        }
                    }
                    if let (Some(end), Some(right)) = (&mut self.end, right) {
                        end.at = right;
                    }
                }
                FrameItem::Text(item) => {
                    self.append(item, here, Point::zero().transform(here))?;
                }
                FrameItem::Link(dest, size) => {
                    if self.links.len() >= 4096 {
                        return None;
                    }
                    let target = if let Destination::Url(url) = dest {
                        if url.chars().count() > 2048
                            || url.chars().any(char::is_control)
                            || !["https://", "http://", "mailto:"]
                                .iter()
                                .any(|scheme| url.starts_with(scheme))
                        {
                            continue;
                        }
                        Target::Url(url.as_str().to_owned())
                    } else if let Some(pos) = doc.resolve(dest) {
                        Target::Page(pos)
                    } else {
                        continue;
                    };
                    let quad = corners(here, Abs::zero(), size.y, size.x)?;
                    if has_area(&quad) {
                        self.links.push(Link { quad, target });
                    }
                }
                _ => {}
            }
        }
        Some(())
    }

    fn tag(&mut self, tag: &Tag) {
        let elem = match tag {
            Tag::Start(elem, _) => elem,
            Tag::End(location, ..) => {
                self.inside.retain(|(open, _)| open != location);
                return;
            }
        };
        let styles = StyleChain::default();
        let inline = |elem: &Content| {
            let equation = elem.to_packed::<EquationElem>();
            equation.is_some_and(|equation| !equation.block.get(styles))
        };
        if elem.is::<RepeatElem>() {
            let location = elem.location();
            self.inside.extend(location.map(|at| (at, Inside::Repeat)));
        } else if inline(elem) {
            let location = elem.location();
            self.inside
                .extend(location.map(|at| (at, Inside::Equation)));
            self.equation_starts = true;
        } else if let Some(cell) = elem.to_packed::<TableCell>() {
            self.enter(cell.x.get(styles), cell.y.get(styles));
        } else if let Some(cell) = elem.to_packed::<GridCell>() {
            self.enter(cell.x.get(styles), cell.y.get(styles));
        } else if let Some(line) = elem.to_packed::<RawLine>()
            && line.number > 1
            && !self.text.is_empty()
        {
            self.push('\n');
            self.line += 1;
            self.end = None;
            self.continuation = None;
        }
    }

    fn enter(&mut self, x: Smart<usize>, y: Smart<usize>) {
        if let (Smart::Custom(x), Smart::Custom(y)) = (x, y) {
            self.next_cell = Some((x, y));
        }
    }

    fn push(&mut self, c: char) {
        self.text.push(c);
        self.count += 1;
    }

    fn is_inside(&self, kind: Inside) -> bool {
        self.inside.iter().any(|(_, open)| *open == kind)
    }

    // Adds what stands between the text so far and the next item. Cells of a row are divided
    // by tabs, lines by a newline and distant items of a line by a space. The item is part of a
    // text that begins at `from` on the left.
    fn separate(&mut self, item: &TextItem, ts: Transform, from: Point) {
        let equation = self.is_inside(Inside::Equation);
        let scale = ts.sx.get().hypot(ts.ky.get());
        let base = Point::zero().transform(ts);
        let at = Point::new(item.width(), Abs::zero()).transform(ts);
        let size = item.size * scale;
        let along = |v: Point| (v.x * ts.sx.get() + v.y * ts.ky.get()) / scale;
        let across = |v: Point| ((v.y * ts.sx.get() - v.x * ts.ky.get()) / scale).abs();
        // Only the first part of an equation can start a line. It may be raised.
        let limit = match (equation, std::mem::take(&mut self.equation_starts)) {
            (true, false) => f64::INFINITY,
            (true, true) => 1.0,
            _ => 0.5,
        };
        let wrapped = self.end.is_some_and(|end| {
            across(base - end.base).to_pt() > size.max(end.size).to_pt() * limit
        });
        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let spaced = space(self.text.chars().next_back()) || space(item.text.chars().next());

        if wrapped {
            self.line += 1;
        }
        if let Some(cell) = self.next_cell.take() {
            let previous = self.cell.replace(cell).filter(|last| last.1 == cell.1);
            if let Some(last) = previous.filter(|last| last.0 < cell.0) {
                (last.0..cell.0).for_each(|_| self.push('\t'));
            } else {
                if !self.text.is_empty() {
                    self.push('\n');
                }
                (0..cell.0).for_each(|_| self.push('\t'));
            }
        } else if wrapped {
            // A visual wrap adds no separator to a sentence.
            let continued = item
                .glyphs
                .first()
                .is_some_and(|g| Some(g.span) == self.continuation);
            if !continued && !spaced {
                self.push('\n');
            }
        } else if let Some(end) = self.end
            && !equation
            && !spaced
            && along(from - end.at).max(along(end.from - at)) > size.max(end.size) * 0.2
        {
            self.push(' ');
        }
        self.continuation = item.glyphs.last().and_then(|g| {
            let (span, offset) = g.span;
            span.id()?;
            let end = offset.checked_add(g.range.end.checked_sub(g.range.start)?)?;
            Some((span, end))
        });
        self.end = match self.end {
            Some(end) if equation && !wrapped => Some(End { at, ..end }),
            _ => Some(End {
                base,
                from,
                at,
                size,
            }),
        };
    }

    fn append(&mut self, item: &TextItem, ts: Transform, from: Point) -> Option<()> {
        if self.is_inside(Inside::Repeat) || item.text.chars().all(hidden) {
            return Some(());
        }
        self.glyphs += item.glyphs.len();
        if self.glyphs > 65536 {
            return None;
        }
        self.separate(item, ts, from);
        if self.text.len() + item.text.len() > 262144 {
            return None;
        }
        let start = self.count;
        self.text.extend(item.text.chars().filter(|c| !hidden(*c)));
        let shown = |text: &str| text.chars().filter(|c| !hidden(*c)).count();
        self.count += shown(&item.text);
        let metrics = item.font.metrics();
        let mut top = -metrics.ascender.at(item.size);
        let mut bottom = -metrics.descender.at(item.size);
        // Some fonts give no height.
        if top == bottom {
            top = item.size * -0.8;
            bottom = item.size * 0.2;
        }
        let quad = corners(ts, top, bottom, item.width())?;
        let factor = ts.sx.get().hypot(ts.ky.get());
        let mut groups = BTreeMap::new();
        let mut x = 0.0;
        for glyph in &item.glyphs {
            let end = x + glyph.x_advance.at(item.size).to_pt() * factor;
            if !end.is_finite() {
                return None;
            }
            let range = glyph.range();
            item.text.get(range.clone())?;
            let group = groups.entry(range.start).or_insert((range.end, x, end));
            group.0 = group.0.max(range.end);
            group.2 = end;
            x = end;
        }
        let rtl = is_rtl(item);
        let mut clusters: Vec<(usize, f64, f64)> = vec![];
        let (mut byte, mut scalar) = (0, start);
        for (_, (end, left, right)) in groups {
            if end <= byte {
                continue;
            }
            let count = shown(item.text.get(byte..end)?);
            byte = end;
            if count == 0 {
                if let Some(last) = clusters.last_mut() {
                    last.1 = last.1.min(left);
                    last.2 = last.2.max(right);
                }
                continue;
            }
            scalar += count;
            clusters.push((scalar, left.min(right), left.max(right)));
        }
        if let Some(last) = clusters.last_mut()
            && has_area(&quad)
        {
            last.0 = self.count;
            self.runs.push(Run {
                start,
                end: self.count,
                line: self.line,
                rtl,
                quad,
                clusters,
            });
        }
        Some(())
    }
}

impl Link {
    pub fn range(&self, runs: &[Run]) -> Option<(usize, usize)> {
        let q = self.quad;
        let (ax, ay, bx, by) = (q[2] - q[0], q[3] - q[1], q[6] - q[0], q[7] - q[1]);
        let det = ax * by - ay * bx;
        let mut inside = runs.iter().filter(|r| {
            let x = (r.quad[0] + r.quad[4]) / 2.0 - q[0];
            let y = (r.quad[1] + r.quad[5]) / 2.0 - q[1];
            (0.0..=1.0).contains(&((x * by - y * bx) / det))
                && (0.0..=1.0).contains(&((y * ax - x * ay) / det))
        });
        let first = inside.next()?;
        Some((first.start, inside.next_back().unwrap_or(first).end))
    }
}
