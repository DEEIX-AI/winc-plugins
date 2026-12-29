//! The editor font: the family Winc reports in `appearance.font.family`, which
//! is either a font file path or a family name to look up in the system font
//! directories, falling back to the platform's own monospace font.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use ttf_parser::{Face as Parsed, GlyphId, name_id};

/// The monospace font each platform ships, used when the editor names none.
#[cfg(target_os = "macos")]
pub const SYSTEM_MONO: &str = "Menlo";
#[cfg(windows)]
pub const SYSTEM_MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
pub const SYSTEM_MONO: &str = "DejaVu Sans Mono";

/// One face of a font file: its collection index and its preference rank
/// (regular faces first).
#[derive(Clone, Debug)]
struct Candidate {
    path: PathBuf,
    index: u32,
    rank: u32,
}

/// Font files of a family, as the font engine reports it.
type Catalogue = HashMap<String, Vec<Candidate>>;

const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

/// A rasterized glyph at one subpixel position, relative to its pen cell.
pub struct Glyph {
    pub dx: i32,
    pub dy: i32,
    pub width: u32,
    pub coverage: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub id: u16,
    pub fx: u8,
    pub fy: u8,
}

pub const GLYPH_LIMIT: usize = 4096;

/// A face of a font file at a pixel size.
#[derive(Clone)]
pub struct Font {
    data: Arc<[u8]>,
    index: u32,
    scale: f32,
    pub cell: f32,
    pub line_height: f32,
    /// The baseline's height inside a row, in picture pixels.
    pub ascender: f32,
    pub glyphs: Arc<Mutex<HashMap<GlyphKey, Arc<Glyph>>>>,
}

/// The text of a name record. Unicode records decode as UTF-16; the Macintosh
/// records of the system fonts on macOS decode as Mac Roman, whose ASCII range
/// is plain ASCII, which is all a family name ever needs.
fn text_of(name: ttf_parser::name::Name) -> Option<String> {
    if name.is_unicode() {
        return name.to_string();
    }
    (name.platform_id == ttf_parser::PlatformId::Macintosh).then(|| {
        name.name
            .iter()
            .map(|&b| char::from(b))
            .collect::<String>()
            .trim()
            .to_owned()
    })
}

/// The family and style names of a face the way a font engine reports them.
fn names(face: &Parsed) -> Option<(String, String)> {
    let pick = |ids: [u16; 3]| {
        ids.into_iter().find_map(|id| {
            let mut found: Option<String> = None;
            for name in face.names() {
                if name.name_id != id {
                    continue;
                }
                if let Some(text) = text_of(name) {
                    let preferred = !name.is_unicode() || name.language_id == 0x0409;
                    if preferred || found.is_none() {
                        found = Some(text);
                    }
                    if preferred {
                        break;
                    }
                }
            }
            found
        })
    };
    Some((
        pick([21, name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY])?,
        pick([22, name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY])?,
    ))
}

fn load(path: &Path) -> Option<Arc<[u8]>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (bytes.len() as u64 <= MAX_FONT_BYTES).then(|| Arc::from(bytes))
}

fn collect(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect(&path, out),
            Ok(_) if is_font(&path) => out.push(path),
            _ => {}
        }
    }
}

fn is_font(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "ttf" | "otf" | "ttc" | "otc"
        )
    })
}

/// The font directories of this platform.
fn directories() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/System/Library/Fonts"));
        roots.push(PathBuf::from("/Library/Fonts"));
        roots.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join("Library/Fonts")));
    }
    #[cfg(windows)]
    {
        let windows = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR"));
        roots.extend(windows.map(|w| Path::new(&w).join("Fonts")));
        roots.extend(
            std::env::var_os("LOCALAPPDATA").map(|l| Path::new(&l).join("Microsoft/Windows/Fonts")),
        );
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let home = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")));
        let dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        roots.extend(
            home.into_iter()
                .chain(dirs.split(':').map(PathBuf::from))
                .filter(|d| d.is_absolute())
                .map(|d| d.join("fonts")),
        );
        roots.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join(".fonts")));
    }
    roots
}

/// The faces of every font file, read once on first use.
fn catalogue() -> &'static Mutex<Catalogue> {
    static CATALOGUE: OnceLock<Mutex<Catalogue>> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let mut files = Vec::new();
        for root in directories() {
            collect(&root, &mut files);
        }
        let mut found: Catalogue = HashMap::new();
        for path in files {
            let Some(data) = load(&path) else { continue };
            let collection = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttc" | "otc"));
            for index in 0..if collection { 64 } else { 1 } {
                let Ok(face) = Parsed::parse(&data, index) else {
                    break;
                };
                let Some((family, style)) = names(&face) else {
                    continue;
                };
                let regular = matches!(style.as_str(), "Regular" | "Book" | "Normal");
                found.entry(family).or_default().push(Candidate {
                    path: path.clone(),
                    index,
                    rank: if regular { 0 } else { 1 + index },
                });
            }
        }
        for faces in found.values_mut() {
            faces.sort_by_key(|candidate| candidate.rank);
        }
        Mutex::new(found)
    })
}

impl Font {
    fn open(data: Arc<[u8]>, index: u32, size: f32) -> Option<Font> {
        let face = Parsed::parse(&data, index).ok()?;
        let scale = size / f32::from(face.units_per_em());
        let advance = i32::from(face.glyph_hor_advance(GlyphId(39))?);
        let ascender = f32::from(face.ascender()) * scale;
        let line_height = ascender - f32::from(face.descender()) * scale;
        Some(Font {
            data,
            index,
            scale,
            cell: advance as f32 * scale,
            line_height,
            ascender,
            glyphs: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn face(&self) -> Parsed<'_> {
        Parsed::parse(&self.data, self.index).expect("the face parsed when the font opened")
    }

    /// Font units to picture pixels.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    fn from_path(path: &Path, size: f32) -> Option<Font> {
        Font::open(data_of(path)?, 0, size)
    }

    fn from_family(family: &str, size: f32) -> Option<Font> {
        let catalogue = catalogue();
        let faces = catalogue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(family)?
            .clone();
        // A collection's faces are opened by their own index, regular first.
        for candidate in &faces {
            let Some(data) = data_of(&candidate.path) else {
                continue;
            };
            if let Some(font) = Font::open(data, candidate.index, size) {
                return Some(font);
            }
        }
        None
    }
}

/// The bytes of a font file, from a cache of the four most recent files.
fn data_of(path: &Path) -> Option<Arc<[u8]>> {
    type DataCache = Vec<(PathBuf, Arc<[u8]>)>;
    static DATA: OnceLock<Mutex<DataCache>> = OnceLock::new();
    let mut cache = DATA
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(index) = cache.iter().position(|(kept, _)| kept == path) {
        let (_, data) = cache.remove(index);
        cache.push((path.to_path_buf(), data.clone()));
        return Some(data);
    }
    drop(cache);
    let data = load(path)?;
    let mut cache = DATA
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cache.len() >= 4 {
        cache.remove(0);
    }
    cache.push((path.to_path_buf(), data.clone()));
    Some(data)
}

/// Whether `family` names a font file rather than a family name.
fn is_path(family: &str) -> bool {
    let lower = family.to_ascii_lowercase();
    family.contains('/')
        || family.contains('\\')
        || lower.ends_with(".ttf")
        || lower.ends_with(".ttc")
        || lower.ends_with(".otf")
}

type Cache = Vec<((String, u32), Font)>;

/// The font of `family` at `size`. `None` selects the platform's monospace font.
pub fn font_at(family: Option<&str>, size: f32) -> Option<Font> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let key = (size * 2.0).round().max(1.0) as u32;
    let family = family
        .filter(|f| !f.trim().is_empty())
        .unwrap_or(SYSTEM_MONO);
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(index) = cache
        .iter()
        .position(|((name, k), _)| name == family && *k == key)
    {
        let entry = cache.remove(index);
        let font = entry.1.clone();
        cache.push(entry);
        return Some(font);
    }
    drop(cache);
    let font = if is_path(family) {
        Font::from_path(Path::new(family), size)
    } else {
        Font::from_family(family, size)
    }
    .or_else(|| Font::from_family(SYSTEM_MONO, size))?;
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cache.len() >= 4 {
        cache.remove(0);
    }
    cache.push(((family.to_owned(), key), font.clone()));
    Some(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_platform_monospace_font_resolves_and_is_monospaced() {
        let font = font_at(None, 26.0).expect("the platform monospace font");
        let face = font.face();
        // Every digit and letter of a hex view shares one advance.
        let advances: Vec<i32> = "0123456789ABCDEFabcdef·"
            .chars()
            .filter_map(|c| face.glyph_index(c))
            .filter_map(|id| face.glyph_hor_advance(id))
            .map(i32::from)
            .collect();
        assert!(
            advances.len() >= 22,
            "the font lacks hex glyphs: {advances:?}"
        );
        assert!(
            advances.windows(2).all(|w| w[0] == w[1]),
            "not monospaced: {advances:?}"
        );
        assert!((font.cell - advances[0] as f32 * font.scale()).abs() < 0.01);
        assert!(font.ascender > 0.0 && font.line_height > font.ascender);
    }

    #[test]
    fn a_family_named_with_macintosh_records_is_found() {
        // The macOS system fonts record their names as Mac Roman, not Unicode;
        // the catalogue must still find them by name.
        #[cfg(target_os = "macos")]
        for family in ["Menlo", "Monaco", "Courier New"] {
            assert!(
                font_at(Some(family), 16.0).is_some(),
                "{family} is an installed system font"
            );
        }
        // And the resolved face really is the one asked for.
        if let Some(font) = Font::from_family("Menlo", 16.0) {
            let face = font.face();
            let family = names(&face).map(|(family, _)| family);
            assert_eq!(family.as_deref(), Some("Menlo"));
        }
    }

    #[test]
    fn a_font_file_path_loads_directly() {
        // A path never consults the catalogue; it need not name an installed family.
        let path = directories()
            .into_iter()
            .chain([PathBuf::from("/System/Library/Fonts/Supplemental")])
            .find_map(|root| {
                let mut files = Vec::new();
                if root.is_dir() {
                    collect(&root, &mut files);
                }
                files
                    .into_iter()
                    .find(|f| f.extension().is_some_and(|e| e == "ttf"))
            });
        if let Some(path) = path {
            let font = font_at(path.to_str(), 20.0).expect("a font file loads by path");
            assert!(font.cell > 0.0);
        }
    }

    #[test]
    fn an_unknown_family_falls_back_to_the_platform_font() {
        let unknown = font_at(Some("No Such Family Here 12345"), 15.0).expect("a fallback");
        let system = font_at(None, 15.0).expect("the platform font");
        assert_eq!(
            (unknown.cell, unknown.line_height),
            (system.cell, system.line_height)
        );
    }
}
