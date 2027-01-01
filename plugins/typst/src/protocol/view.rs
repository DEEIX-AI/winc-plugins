use super::*;
use crate::engine::{self, Diagnostic, Snapshot};
use crate::layer::{Layer, Target};
use crate::map::Place;
use crate::night::Night;
use crate::parts;
use crate::world::{FILE_LIMIT, Project, ReadFile, Version, version};
use std::path::PathBuf;
use std::sync::Mutex;
use typst::diag::{FileError, FileResult};
use typst::foundations::Bytes;
use typst::introspection::PagedPosition;
use typst::layout::{Abs, Point};
use typst_layout::Page;
use winc_plugin::TileRequest;

/// Anchors in one reply to a scroll request.
const ANCHORS: usize = 128;

// Binary files the last layouts read, with the state of the file on disk.
static FILES: LazyLock<Mutex<HashMap<PathBuf, (Version, Bytes)>>> = LazyLock::new(Mutex::default);

// Every file the current layout asked for, also those that are missing.
static USED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn include(path: &Path) -> FileResult<Bytes> {
    USED.lock().unwrap().push(path.into());
    let version = version(path);
    let mut files = FILES.lock().unwrap();
    if let Some((known, bytes)) = files.get(path)
        && Some(*known) == version
    {
        return Ok(bytes.clone());
    }
    let bytes = match read(path) {
        Err(_) if version.is_none() => return Err(FileError::NotFound(path.into())),
        result => result?,
    };
    let bytes = match bytes {
        Read::Text(bytes) => return Ok(bytes),
        Read::Binary(bytes) => bytes,
    };
    if let Some(version) = version
        && std::str::from_utf8(&bytes).is_err()
    {
        files.insert(path.into(), (version, bytes.clone()));
    }
    Ok(bytes)
}

fn remote_include(path: &Path) -> FileResult<Bytes> {
    USED.lock().unwrap().push(path.into());
    read(path).map(|(Read::Text(bytes) | Read::Binary(bytes))| bytes)
}

enum Read {
    Text(Bytes),
    Binary(Bytes),
}

fn read(path: &Path) -> FileResult<Read> {
    let denied = FileError::AccessDenied;
    wire::write(std::io::stdout().lock(), &json!({"read":path})).map_err(|_| denied.clone())?;
    let mut answer = wire::read(std::io::stdin().lock()).ok_or(denied.clone())?;
    if let Some(message) = answer["error"].as_str() {
        return Err(FileError::Other(Some(message.into())));
    }
    if let Value::String(text) = answer["text"].take() {
        return Ok(Read::Text(Bytes::new(text.into_bytes())));
    }
    match answer["base64"].as_str() {
        Some(data) if data.len() <= FILE_LIMIT.div_ceil(3) * 4 => {
            let bytes = wire::decode(data).ok_or(denied)?;
            Ok(Read::Binary(Bytes::new(bytes)))
        }
        _ => Err(denied),
    }
}

struct View {
    doc: Snapshot,
    spec: Value,
    caps: ViewCaps,
}

fn problem(host: &Value, problem: Diagnostic, severity: &str) -> Value {
    let (line, column) = problem.location.as_ref().map_or((1, 1), |l| l.at);
    let (end_line, end_column) = problem.end.unwrap_or((line, column));
    let mut message = problem.message;
    let path = problem.location.and_then(|location| {
        let name = location.path.as_ref().and_then(|path| path.file_name());
        if let Some(name) = name.filter(|_| severity == "error" && !location.document) {
            message = format!("{}: {message}", name.to_string_lossy());
        }
        location.path
    });
    let file = location(host, path.as_deref());
    json!({"path":file["path"],"remote":file["remote"],"line":line,"column":column,
        "endLine":end_line,"endColumn":end_column,"severity":severity,"message":message})
}

// With `shown` the message is the first error and its position.
pub fn compile_error(host: &Value, errors: Vec<Diagnostic>, shown: bool) -> RpcError {
    let list: Vec<_> = errors
        .into_iter()
        .map(|error| problem(host, error, "error"))
        .collect();
    let data = json!({"diagnostics":list});
    let error = match list.first().filter(|_| shown) {
        Some(first) => {
            let message = first["message"].as_str().unwrap_or_default();
            let message = format!("{}:{} {message}", first["line"], first["column"]);
            RpcError::from_value(json!({"code":Fault::Failed.code(),"message":message}))
        }
        None => RpcError::new(Fault::Failed.code(), "compile"),
    };
    error.with_data(data)
}

// Width and height of a page, at least one point each.
fn page_size(page: &Page) -> [f64; 2] {
    [page.frame.width(), page.frame.height()].map(|side| side.to_pt().max(1.0))
}

/// Whether the current layout asked for the file.
pub fn used(path: &Path) -> bool {
    let real = path.canonicalize().ok();
    let same = |file: &PathBuf| file == path || real.is_some() && file.canonicalize().ok() == real;
    USED.lock().unwrap().iter().any(same)
}

/// The document of a request and the path of its main file.
pub fn project(spec: &mut Value) -> Result<(Project, Option<PathBuf>), RpcError> {
    let Value::String(text) = spec["text"].take() else {
        return Err(invalid());
    };
    let root = spec["root"].as_str().map(Path::new);
    let local = !spec["remote"]["host"].is_string();
    let (path, read): (_, ReadFile) = if local {
        (&spec["path"], include)
    } else {
        (&spec["remote"]["path"], remote_include)
    };
    let path = path.as_str().map(Path::new);
    let main = path.and_then(|path| parts::main_of(path, &text, root, local));
    let project = Project::new(path, main.as_deref(), root, text, read).map_err(|_| invalid())?;
    let main = main.or_else(|| path.map(Path::to_owned));
    Ok((project, main))
}

fn open(mut spec: Value, shown: bool) -> Result<(View, Value), RpcError> {
    let (project, _) = project(&mut spec)?;
    let host = &spec["remote"]["host"];
    let caps = ViewCaps::from_value(&spec);
    let mut doc = engine::compile(project, spec["width"].as_f64())
        .map_err(|errors| compile_error(host, errors, shown))?;
    if doc.pages().len() > caps.limit("pages", 4096) as usize {
        return Err(RpcError::new(Fault::Failed.code(), "pages"));
    }
    doc.night = Night::read(&spec["night"]);
    let side = caps.limit("pageSide", 1_000_000) as f64;
    let mut pages = vec![];
    for page in doc.pages() {
        let [width, height] = page_size(page);
        if !(width <= side && height <= side) {
            return Err(RpcError::new(Fault::Failed.code(), "size"));
        }
        let mut entry = json!({"width":width,"height":height,"stamp":doc.stamp(page)});
        if let Some(night) = doc.night {
            entry["background"] = json!(night.background(page));
        }
        pages.push(entry);
    }
    let warnings: Vec<_> = std::mem::take(&mut doc.warnings)
        .into_iter()
        .filter(|warning| warning.location.is_some())
        .map(|warning| problem(host, warning, "warning"))
        .collect();
    let mut body = json!({"result":{"pages":pages,"version":0,"readOnly":true,"canUndo":false,
        "canRedo":false,"features":spec["features"]},"warnings":warnings});
    if doc.missing_cjk {
        body["fontWarning"] = json!(tr("glyphs"));
    }
    let view = View { doc, spec, caps };
    if let Some((start, end)) = view.doc.range() {
        let range = json!({"start":view.point(start),"end":view.point(end)});
        body["result"]["sourceRange"] = range;
    }
    Ok((view, body))
}

fn position(pos: PagedPosition) -> Value {
    json!({"index":pos.page.get()-1,"x":pos.point.x.to_pt(),"y":pos.point.y.to_pt()})
}

impl View {
    fn limit(&self, field: &str, ceiling: usize) -> usize {
        self.caps.limit(field, ceiling as u64) as usize
    }

    fn page(&self, p: &Value) -> Result<&Page, RpcError> {
        self.doc
            .pages()
            .get(number(&p["index"])? as usize)
            .ok_or_else(invalid)
    }

    fn map(&self, p: &Value) -> Reply {
        if !matches!(p["purpose"].as_str(), Some("scroll" | "jump"))
            || p.get("source").is_some() == p.get("position").is_some()
        {
            return Err(invalid());
        }
        if let Some(s) = p.get("source") {
            if s["document"] != self.spec["document"] || s["revision"] != self.spec["revision"] {
                return Err(stale());
            }
            let at = cursor(s)?;
            if p["purpose"] == "jump" {
                let place = self.doc.reveal(at);
                return Ok(place.map_or(Value::Null, |place| json!({"position":self.point(place)})));
            }
            let Some((place, anchors)) = self.doc.place(at.0 - 1, ANCHORS) else {
                return Ok(Value::Null);
            };
            let anchors: Vec<_> = anchors
                .iter()
                .map(|a| json!({"line":a.line+1,"column":1,"position":self.point(a.place)}))
                .collect();
            return Ok(json!({"position":self.point(place),"anchors":anchors}));
        }
        let q = &p["position"];
        let page = self.page(q)?;
        let index = number(&q["index"])? as usize;
        let x = q["x"].as_f64().ok_or_else(invalid)?;
        let y = q["y"].as_f64().ok_or_else(invalid)?;
        let [width, height] = page_size(page);
        if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
            return Err(invalid());
        }
        let source = |file: Value, document: bool, line: usize, column: usize| {
            json!({"source":{"path":file["path"],"remote":file["remote"],
                "document":document.then_some(&self.spec["document"]),
                "revision":document.then_some(&self.spec["revision"]),
                "line":line,"column":column}})
        };
        if p["purpose"] == "scroll" {
            let file = json!({"path":self.spec["path"],"remote":self.spec["remote"]});
            let line = self.doc.line(index, y);
            return Ok(line.map_or(Value::Null, |line| source(file, true, line + 1, 1)));
        }
        let pos = PagedPosition {
            page: (index + 1).try_into().map_err(|_| invalid())?,
            point: Point::new(Abs::pt(x), Abs::pt(y)),
        };
        let Some(loc) = self.doc.click(pos) else {
            return Ok(Value::Null);
        };
        let file = location(&self.spec["remote"]["host"], loc.path.as_deref());
        Ok(source(file, loc.document, loc.at.0, loc.at.1))
    }

    fn point(&self, place: Place) -> Value {
        let [width, height] = page_size(&self.doc.pages()[place.page]);
        json!({"index":place.page,"x":place.x.clamp(0.0, width),"y":place.y.clamp(0.0, height)})
    }

    fn tile(&self, p: &Value, pixels: &mut Vec<u8>) -> Reply {
        let page = self.page(p)?;
        let tile = TileRequest::parse(p, &self.caps)?;
        let size = page_size(page).map(|side| (side * tile.scale).round());
        if size != tile.size.map(f64::from) {
            return Err(invalid());
        }
        let bytes = self
            .doc
            .tile(tile.index as usize, tile.scale, tile.size, tile.rect)
            .ok_or_else(excessive)?;
        if tile.target.is_some() {
            *pixels = bytes;
            return Ok(Value::Null);
        }
        Ok(json!({"data":wire::encode(&bytes)}))
    }

    fn layer(&self, p: &Value) -> Reply {
        if p["kind"] != "text" {
            return Err(invalid());
        }
        self.page(p)?;
        let index = number(&p["index"])? as usize;
        let start = number(&p["start"])? as usize;
        let geometry = p["geometry"].as_bool().ok_or_else(invalid)?;
        let data = Layer::extract(&self.doc, index).ok_or_else(excessive)?;
        if data.text.len() > self.limit("pageTextBytes", 262144)
            || data.runs.iter().map(|r| r.clusters.len()).sum::<usize>()
                > self.limit("pageClusters", 65536)
            || data.links.len() > self.limit("pageLinks", 4096)
        {
            return Err(excessive());
        }
        let total = data.text.chars().count();
        if start > total
            || (start != 0 && start != total && !data.runs.iter().any(|r| r.start == start))
        {
            return Err(invalid());
        }
        let max = self.limit("layerBytes", 524288);
        let first = data.runs.partition_point(|r| r.start < start);
        let mut last = data.runs.len();
        loop {
            let end = data.runs.get(last).map_or(total, |r| r.start);
            let text: String = data.text.chars().skip(start).take(end - start).collect();
            let mut result = json!({"start":start,"text":text,"next":(end<total).then_some(end)});
            if geometry {
                let chunk = &data.runs[first..last];
                let runs:Vec<_> = chunk.iter().map(|r| json!({
                    "start":r.start,"end":r.end,"line":r.line,"level":u8::from(r.rtl),
                    "direction":if r.rtl {"rtl"} else {"ltr"},"quad":r.quad,"clusters":r.clusters
                })).collect();
                let mut links = vec![];
                if self.caps.has_feature("links") {
                    for link in &data.links {
                        let range = link.range(chunk);
                        if range.is_none() && (first != 0 || link.range(&data.runs).is_some()) {
                            continue;
                        }
                        let (a, b) = range.unwrap_or((start, start));
                        let target = match &link.target {
                            Target::Url(url) => json!({"kind":"url","url":url}),
                            Target::Page(pos) => {
                                let mut t = position(*pos);
                                t["kind"] = json!("page");
                                t
                            }
                        };
                        links.push(json!({"start":a,"end":b,"quad":link.quad,"target":target}));
                    }
                }
                result["runs"] = Value::Array(runs);
                result["links"] = Value::Array(links);
            }
            if serde_json::to_vec(&result).unwrap().len() <= max {
                return Ok(result);
            }
            if last <= first + 1 {
                return Err(excessive());
            }
            last = first + (last - first) / 2;
        }
    }

    fn request(&self, m: &Value, pixels: &mut Vec<u8>) -> Reply {
        let p = &m["params"];
        match m["method"].as_str() {
            Some(TILE) => self.tile(p, pixels),
            Some(LAYER) if self.caps.has_feature("text") => self.layer(p),
            Some(MAP) if self.caps.has_feature("sourceMap") => self.map(p),
            _ => Err(Fault::Method.into()),
        }
    }
}

// Unused results of earlier compiles and drawings are dropped above this size. A document that
// needs more keeps IDLE_LIMIT for such results.
const CACHE_LIMIT: usize = 700 << 20;
const IDLE_LIMIT: usize = 200 << 20;

fn trim(limit: usize) {
    if crate::memory::used() > limit {
        FILES.lock().unwrap().clear();
        crate::world::clear();
        parts::clear();
        typst::comemo::evict(0);
    }
}

pub fn worker() {
    crate::memory::restrict_worker();
    let mut views = HashMap::<u64, View>::new();
    let mut pages = Value::Null;
    // Memory in use right after the last document was replaced.
    let mut live = 0;
    loop {
        let Some(mut m) = wire::read(std::io::stdin().lock()) else {
            return;
        };
        if let Some(keep) = m["retain"].as_array() {
            views.retain(|id, _| keep.iter().any(|v| v == id));
            if views.is_empty() {
                crate::world::clear();
                parts::clear();
                trim(IDLE_LIMIT);
                pages = Value::Null;
            }
            live = live.min(crate::memory::used());
            continue;
        }
        if m["method"] == EXPORT {
            MESSAGES.select(m["spec"]["locale"].as_str().unwrap_or_default());
            let body = match export::write(m["spec"].take()) {
                Ok(result) => json!({"result":result}),
                Err(error) => json!({"error":error.to_value(&MESSAGES)}),
            };
            let _ = wire::write(std::io::stdout().lock(), &body);
            return;
        }
        let Some(snapshot) = m["params"]["snapshot"].as_u64() else {
            return;
        };
        let mut pixels = vec![];
        let layout = m["method"] == LAYOUT;
        let response = if layout {
            MESSAGES.select(m["spec"]["locale"].as_str().unwrap_or_default());
            open(m["spec"].take(), !views.is_empty()).map(|(view, body)| {
                views.insert(snapshot, view);
                body
            })
        } else {
            views
                .get(&snapshot)
                .ok_or_else(stale)
                .and_then(|v| v.request(&m, &mut pixels))
                .map(|result| json!({"result":result}))
        };
        let compiled = layout && response.is_ok();
        let mut body = response.unwrap_or_else(|e| json!({"error":e.to_value(&MESSAGES)}));
        if layout {
            body["files"] = json!(std::mem::take(&mut *USED.lock().unwrap()));
        }
        use std::io::Write;
        if !pixels.is_empty() {
            body["pixels"] = json!(pixels.len());
        }
        let mut out = std::io::stdout().lock();
        if wire::write(&mut out, &body).is_err()
            || out.write_all(&pixels).is_err()
            || out.flush().is_err()
        {
            return;
        }
        // A compile that fails or gives the same pages uses few results. Keep those of the one
        // before it. The replaced document stays in memory until the next `retain`.
        if compiled && body["result"]["pages"] != pages {
            pages = body["result"]["pages"].take();
            typst::comemo::evict(1);
            live = usize::MAX;
        } else {
            trim(CACHE_LIMIT.max(live.saturating_add(IDLE_LIMIT)));
        }
    }
}
