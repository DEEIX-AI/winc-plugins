//! Lays a document out as one page without breaks, as wide as the preview.

use std::cell::Cell;
use typst::diag::SourceResult;
use typst::ecow::EcoVec;
use typst::engine::Engine;
use typst::foundations::{
    Content, Element, Field, NativeElement, Output, SequenceElem, Smart, StyleChain, StyledElem,
    Styles, Target,
};
use typst::introspection::Introspector;
use typst::layout::{Abs, Frame, FrameItem, Margin, PageElem, Point, Sides, Size};
use typst::model::Document;
use typst_layout::{Page, PagedDocument};

const MARGIN: f64 = 20.0;
/// A page that is taller or has more characters is cut.
const HEIGHT: f64 = 16000.0;
const CHARS: usize = 32768;

thread_local! {
    static WIDTH: Cell<f64> = const { Cell::new(0.0) };
}

pub struct Flow(PagedDocument);

pub fn set_width(points: f64) {
    WIDTH.set(points);
}

const fn index<E: NativeElement, const I: u8>(_: Field<E, I>) -> u8 {
    I
}

/// Removes all page settings but the fill.
fn unpaged(content: &Content) -> Content {
    if let Some(sequence) = content.to_packed::<SequenceElem>() {
        return Content::sequence(sequence.children.iter().map(unpaged));
    }
    if let Some(styled) = content.to_packed::<StyledElem>() {
        let page: Element = PageElem::ELEM;
        let mut kept = Styles::new();
        for style in styled.styles.as_slice() {
            let dropped = style
                .property()
                .is_some_and(|p| p.is_of(page) && !p.is(page, index(PageElem::fill)));
            if !dropped {
                kept.push((**style).clone());
            }
        }
        return unpaged(&styled.child).styled_with_map(kept);
    }
    content.clone()
}

impl Output for Flow {
    fn target() -> Target {
        Target::Paged
    }

    fn introspector(&self) -> &dyn Introspector {
        Output::introspector(&self.0)
    }

    fn create(engine: &mut Engine, content: &Content, styles: StyleChain) -> SourceResult<Self> {
        let mut own = Styles::new();
        let width = Abs::pt(WIDTH.get());
        own.set(PageElem::width, Smart::Custom(width.into()));
        own.set(PageElem::height, Smart::Auto);
        let margin = Sides::splat(Some(Smart::Custom(Abs::pt(MARGIN).into())));
        let margin = Margin {
            sides: margin,
            two_sided: None,
        };
        own.set(PageElem::margin, Smart::Custom(margin));
        typst_layout::layout_document(engine, &unpaged(content), styles.chain(&own)).map(Self)
    }
}

impl Flow {
    pub fn into_pages(self) -> PagedDocument {
        let pages = self.0.pages().chunk_by(|a, b| a.fill == b.fill);
        let pages: EcoVec<Page> = pages.map(stack).flat_map(|page| cut(&page)).collect();
        PagedDocument::new(pages, self.0.info().clone())
    }
}

/// Puts pages below each other.
fn stack(pages: &[Page]) -> Page {
    let height = pages.iter().map(|page| page.frame.height()).sum();
    let mut all = pages[0].clone();
    all.frame = Frame::hard(Size::new(all.frame.width(), height));
    let mut y = Abs::zero();
    for page in pages {
        all.frame.push_frame(Point::with_y(y), page.frame.clone());
        y += page.frame.height();
    }
    all
}

type Item = (Point, FrameItem);

/// The items of a page. Groups that are as tall as many pages are replaced by their items.
fn items(page: &Page) -> Vec<Item> {
    fn collect(frame: &Frame, at: Point, out: &mut Vec<Item>) {
        for (pos, item) in frame.items() {
            let pos = at + *pos;
            match item {
                FrameItem::Group(group)
                    if group.frame.height() > Abs::pt(HEIGHT / 8.0)
                        && group.clip.is_none()
                        && group.transform.is_identity() =>
                {
                    collect(&group.frame, pos, out)
                }
                _ => out.push((pos, item.clone())),
            }
        }
    }
    let mut out = vec![];
    collect(&page.frame, Point::zero(), &mut out);
    out
}

/// The upper and the lower edge.
fn extent((pos, item): &Item) -> (Abs, Abs) {
    let (above, below) = match item {
        FrameItem::Group(group) => (Abs::zero(), group.frame.height()),
        FrameItem::Text(text) => (text.size * -0.85, text.size * 0.25),
        FrameItem::Shape(shape, _) => {
            let area = shape.bbox(true);
            (area.min.y, area.max.y)
        }
        FrameItem::Image(_, size, _) | FrameItem::Link(_, size) => (Abs::zero(), size.y),
        FrameItem::Tag(_) => (Abs::zero(), Abs::zero()),
    };
    (pos.y + above, pos.y + below)
}

fn chars(item: &FrameItem) -> usize {
    match item {
        FrameItem::Text(text) => text.glyphs.len(),
        FrameItem::Group(group) => group.frame.items().map(|(_, item)| chars(item)).sum(),
        _ => 0,
    }
}

/// Heights between two items at which a page is cut.
fn cuts(items: &[Item]) -> Vec<Abs> {
    let mut rows: Vec<_> = items
        .iter()
        .map(|item| (extent(item), chars(&item.1)))
        .collect();
    rows.sort_by_key(|((top, _), _)| *top);
    let mut cuts = vec![];
    let (mut start, mut end, mut count) = (Abs::zero(), Abs::zero(), 0);
    for ((top, bottom), chars) in rows {
        if top >= end && (end - start > Abs::pt(HEIGHT) || count > CHARS) {
            start = (top + end) / 2.0;
            cuts.push(start);
            count = 0;
        }
        end.set_max(bottom);
        count += chars;
    }
    cuts
}

fn cut(page: &Page) -> Vec<Page> {
    let items = items(page);
    let cuts = cuts(&items);
    let edges = cuts.iter().copied().chain([page.frame.height()]);
    let mut top = Abs::zero();
    let mut pages: Vec<_> = edges
        .map(|bottom| {
            let mut part = page.clone();
            part.frame = Frame::hard(Size::new(page.frame.width(), bottom - top));
            top = bottom;
            part
        })
        .collect();
    for item in items {
        let part = cuts.partition_point(|edge| *edge <= extent(&item).0);
        let top = part.checked_sub(1).map_or(Abs::zero(), |i| cuts[i]);
        let pos = Point::new(item.0.x, item.0.y - top);
        pages[part].frame.push(pos, item.1);
    }
    pages
}
