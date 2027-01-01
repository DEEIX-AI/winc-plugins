use crate::flow::{self, Flow};
use crate::fonts::CJK;
use crate::map::{self, Anchor, Place, SourceMap};
use crate::night::Night;
use crate::raster::{Rect, Strips};
use crate::world::Project;
use std::cell::OnceCell;
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use typst::diag::SourceDiagnostic;
use typst::ecow::EcoVec;
use typst::introspection::PagedPosition;
use typst::layout::{Abs, Frame, FrameItem, PageRanges};
use typst::model::{Destination, Document};
use typst::syntax::{DiagSpan, FileId, Source};
use typst::{World, WorldExt};
use typst_html::{HtmlDocument, HtmlOptions};
use typst_ide::{Jump, jump_from_click};
use typst_layout::{Page, PagedDocument};
use typst_pdf::PdfOptions;
use typst_render::RenderOptions;
use typst_svg::SvgOptions;

pub type Cursor = (usize, usize);
pub struct Location {
    /// Whether the file is the document in the editor.
    pub document: bool,
    pub path: Option<PathBuf>,
    pub at: Cursor,
}
pub struct Diagnostic {
    pub location: Option<Location>,
    pub end: Option<Cursor>,
    pub message: String,
}

pub struct Snapshot {
    pub missing_cjk: bool,
    pub warnings: Vec<Diagnostic>,
    /// Set to show the pages on a dark background.
    pub night: Option<Night>,
    world: Project,
    doc: PagedDocument,
    map: OnceCell<SourceMap>,
    strips: Strips,
}

pub fn offset(text: &str, (line, column): Cursor) -> Option<usize> {
    let start = match line {
        0 => return None,
        1 => 0,
        n => text.match_indices('\n').nth(n - 2)?.0 + 1,
    };
    let row = text[start..].split('\n').next()?.trim_end_matches('\r');
    let mut chars = row.chars();
    for _ in 0..column.checked_sub(1)? {
        chars.next()?;
    }
    Some(start + row.len() - chars.as_str().len())
}

fn cursor(source: &Source, byte: usize) -> Option<Cursor> {
    let prefix = source.text().get(..byte)?;
    let col = prefix.rsplit('\n').next()?.chars().count();
    Some((prefix.matches('\n').count() + 1, col + 1))
}

fn location(world: &Project, file: FileId, byte: usize) -> Option<Location> {
    let document = file == world.document().id();
    let path = world.path(file);
    if !document && path.is_none() {
        return None;
    }
    let at = cursor(&world.source(file).ok()?, byte)?;
    Some(Location { document, path, at })
}

// An error inside a package is shown at the call that led to it.
fn diagnostic(world: &Project, problem: SourceDiagnostic) -> Diagnostic {
    let place = |span: DiagSpan| {
        let file = span.id()?;
        let range = world.range(span)?;
        let start = location(world, file, range.start)?;
        Some((start, cursor(&world.source(file).ok()?, range.end)))
    };
    let found = place(problem.span).or_else(|| {
        problem
            .trace
            .iter()
            .find_map(|call| place(call.span.into()))
    });
    let (location, end) = found.map_or((None, None), |(start, end)| (Some(start), end));
    let mut message = problem.message.to_string();
    for hint in problem
        .hints
        .iter()
        .filter(|hint| !hint.v.contains("--root"))
    {
        message.push_str(&format!(" ({})", hint.v));
    }
    Diagnostic {
        location,
        end,
        message: message.chars().take(1000).collect(),
    }
}

fn diagnostics(world: &Project, problems: EcoVec<SourceDiagnostic>) -> Vec<Diagnostic> {
    let problems = problems.into_iter().take(100);
    problems.map(|p| diagnostic(world, p)).collect()
}

/// With a width in points the document has one page of that width instead of its own pages.
pub fn compile(world: Project, width: Option<f64>) -> Result<Snapshot, Vec<Diagnostic>> {
    let list = |problems| diagnostics(&world, problems);
    let (output, warnings) = match width {
        Some(width) => {
            flow::set_width(width);
            let result = typst::compile::<Flow>(&world);
            (result.output.map(Flow::into_pages), result.warnings)
        }
        None => {
            let result = typst::compile::<PagedDocument>(&world);
            (result.output, result.warnings)
        }
    };
    let doc = output.map_err(list)?;
    Ok(Snapshot {
        missing_cjk: doc.pages().iter().any(|page| missing_cjk(&page.frame)),
        warnings: list(warnings),
        night: None,
        world,
        doc,
        map: OnceCell::new(),
        strips: Strips::default(),
    })
}

/// Reads page ranges such as `1-3, 5, 8-`.
pub fn page_ranges(text: &str) -> Option<PageRanges> {
    let number = |text: &str| match text.trim() {
        "" => Some(None),
        text => text.parse::<NonZeroUsize>().ok().map(Some),
    };
    let ranges = text.split([',', '，']).map(|part| {
        let (start, end) = part.split_once('-').unwrap_or((part, part));
        let (start, end) = (number(start)?, number(end)?);
        let valid = match (start, end) {
            (Some(start), Some(end)) => start <= end,
            (start, end) => start.or(end).is_some(),
        };
        valid.then_some(start..=end)
    });
    ranges.collect::<Option<_>>().map(PageRanges::new)
}

/// The bytes of every file and the end of its name. PDF and HTML are one file, the other formats
/// have one for each page, or one with all pages below each other when `merged` is set. Without a
/// page in `ranges` there is no file.
pub fn export(
    world: &Project,
    format: &str,
    ranges: Option<PageRanges>,
    merged: bool,
) -> Result<Vec<(String, Vec<u8>)>, Vec<Diagnostic>> {
    let list = |problems| diagnostics(world, problems);
    if format == "html" {
        let doc = typst::compile::<HtmlDocument>(world).output.map_err(list)?;
        let html = typst_html::html(&doc, &HtmlOptions::default()).map_err(list)?;
        return Ok(vec![(String::new(), html.into_bytes())]);
    }
    let doc = typst::compile::<PagedDocument>(world)
        .output
        .map_err(list)?;
    let count = doc.pages().len();
    let included = |at: &usize| ranges.as_ref().is_none_or(|r| r.includes_page_index(*at));
    let mut pages = (0..count).filter(included).peekable();
    if pages.peek().is_none() {
        return Ok(vec![]);
    }
    if format == "pdf" {
        let options = PdfOptions {
            // Typst cannot tag a part of the pages.
            tagged: ranges.is_none(),
            page_ranges: ranges.clone(),
            ..Default::default()
        };
        let pdf = typst_pdf::pdf(&doc, &options).map_err(list)?;
        return Ok(vec![(String::new(), pdf)]);
    }
    if merged {
        let pages: EcoVec<Page> = pages.map(|at| doc.pages()[at].clone()).collect();
        let bytes = match format {
            "svg" => {
                let doc = PagedDocument::new(pages, doc.info().clone());
                typst_svg::svg_merged(&doc, &SvgOptions::default(), Abs::zero()).into_bytes()
            }
            _ => png(&pages),
        };
        return Ok(vec![(String::new(), bytes)]);
    }
    let digits = count.to_string().len();
    Ok(pages
        .map(|at| {
            let page = &doc.pages()[at];
            let bytes = match format {
                "svg" => typst_svg::svg(page, &SvgOptions::default()).into_bytes(),
                _ => png(std::slice::from_ref(page)),
            };
            let name = match count {
                1 => String::new(),
                _ => format!("-{:0digits$}", at + 1),
            };
            (name, bytes)
        })
        .collect())
}

/// A picture with 144 pixels per inch and the pages below each other. The space beside a narrower
/// page is transparent.
fn png(pages: &[Page]) -> Vec<u8> {
    let options = RenderOptions {
        pixel_per_pt: 2.0.into(),
        render_bleed: false,
    };
    let pixels = |side: Abs| (2.0 * side.to_pt() as f32).round().max(1.0) as u32;
    let sizes = || pages.iter().map(|page| page.frame.size());
    let width = sizes().map(|size| pixels(size.x)).max().unwrap_or(1);
    let height = sizes().map(|size| pixels(size.y)).sum();
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let mut stream = writer.stream_writer().unwrap();
    for page in pages {
        let picture = typst_render::render(page, &options);
        let row = picture.width() as usize * 4;
        let space = vec![0; width as usize * 4 - row];
        for line in picture.take_demultiplied().chunks(row) {
            stream.write_all(line).unwrap();
            stream.write_all(&space).unwrap();
        }
    }
    stream.finish().unwrap();
    drop(writer);
    bytes
}

impl Snapshot {
    pub fn pages(&self) -> &[Page] {
        self.doc.pages()
    }

    pub fn resolve(&self, dest: &Destination) -> Option<PagedPosition> {
        match dest {
            Destination::Position(pos) if pos.page.get() <= self.pages().len() => Some(*pos),
            Destination::Location(loc) => self.doc.introspector().position(*loc),
            _ => None,
        }
    }

    /// Identifies the pixels, text and links of a page.
    pub fn stamp(&self, page: &Page) -> String {
        fn targets(doc: &Snapshot, frame: &Frame, out: &mut Vec<(usize, [u64; 2])>) {
            for (_, item) in frame.items() {
                match item {
                    FrameItem::Group(group) => targets(doc, &group.frame, out),
                    FrameItem::Link(dest, _) => {
                        if let Some(at) = doc.resolve(dest) {
                            let point = [at.point.x, at.point.y].map(|v| v.to_pt().to_bits());
                            out.push((at.page.get(), point));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut links = vec![];
        targets(self, &page.frame, &mut links);
        let key = (&page.frame, page.fill_or_white(), links, self.night);
        format!("{:032x}", typst::utils::hash128(&key))
    }

    /// Straight RGBA pixels. Returns nothing when the images of the page are too large.
    pub fn tile(&self, index: usize, scale: f64, size: [u32; 2], rect: Rect) -> Option<Vec<u8>> {
        let page = self.pages().get(index)?;
        self.strips.tile(page, index, scale, size, rect, self.night)
    }

    fn map(&self) -> &SourceMap {
        self.map
            .get_or_init(|| SourceMap::new(&self.world, &self.doc))
    }

    pub fn reveal(&self, at: Cursor) -> Option<Place> {
        let text = self.world.document().text();
        self.map().jump(at, offset(text, at)?)
    }

    /// The start and the end of a document that is only a part of the pages.
    pub fn range(&self) -> Option<(Place, Place)> {
        let part = self.world.document().id() != self.world.main();
        part.then(|| self.map().range()).flatten()
    }

    pub fn place(&self, line: usize, anchors: usize) -> Option<(Place, &[Anchor])> {
        self.map().place(line, anchors)
    }

    pub fn line(&self, page: usize, y: f64) -> Option<usize> {
        self.map().line(page, y)
    }

    /// The source of what lies at a position, or of the text beside it.
    pub fn click(&self, pos: PagedPosition) -> Option<Location> {
        if let Some(Jump::File(id, byte)) = jump_from_click(&self.world, &self.doc, &pos)
            && let Some(found) = location(&self.world, id, byte)
        {
            return Some(found);
        }
        let page = self.pages().get(pos.page.get() - 1)?;
        map::beside(&page.frame, pos.point)
            .into_iter()
            .find_map(|(span, offset)| {
                let id = span.id()?;
                let byte = map::resolve(&self.world.source(id).ok()?, span, offset)?;
                location(&self.world, id, byte)
            })
    }
}

fn missing_cjk(frame: &Frame) -> bool {
    frame.items().any(|(_, item)| match item {
        FrameItem::Group(group) => missing_cjk(&group.frame),
        FrameItem::Text(text) => text
            .glyphs
            .iter()
            .any(|g| g.id == 0 && text.text.get(g.range()).is_some_and(|s| CJK.is_match(s))),
        _ => false,
    })
}
