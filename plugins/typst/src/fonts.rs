use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use typst::foundations::{Bytes, Regex};
use typst::text::{Font, FontBook, FontFamily, FontList, TextElem};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt};
use typst_kit::fonts::{self, FontPath};

#[cfg(target_os = "macos")]
const FAMILIES: [&str; 3] = ["PingFang SC", "Hiragino Sans GB", "Songti SC"];
#[cfg(windows)]
const FAMILIES: [&str; 3] = ["Microsoft YaHei", "SimSun", "DengXian"];
#[cfg(not(any(target_os = "macos", windows)))]
const FAMILIES: [&str; 3] = [
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "WenQuanYi Micro Hei",
];

pub static CJK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]").unwrap());

enum Face {
    Embedded(Font),
    System(FontPath),
}

pub struct Catalogue {
    pub book: LazyHash<FontBook>,
    pub library: LazyHash<Library>,
    faces: Vec<Face>,
}

// The index of all fonts, built once per process.
pub static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    let mut book = FontBook::new();
    let mut faces = Vec::new();
    for (font, info) in fonts::embedded() {
        book.push(info);
        faces.push(Face::Embedded(font));
    }
    for (path, info) in fonts::system() {
        book.push(info);
        faces.push(Face::System(path));
    }
    let mut families = vec![FontFamily::new("Libertinus Serif")];
    families.extend(
        FAMILIES
            .iter()
            .map(|name| FontFamily::new(name))
            .filter(|family| book.contains_family(family.as_str())),
    );
    let mut library = Library::default();
    library.styles.set(TextElem::font, FontList(families));
    Catalogue {
        book: LazyHash::new(book),
        library: LazyHash::new(library),
        faces,
    }
});

#[derive(Default)]
struct Loaded {
    files: HashMap<PathBuf, Option<Bytes>>,
    faces: HashMap<usize, Option<Font>>,
}

static LOADED: LazyLock<Mutex<Loaded>> = LazyLock::new(Mutex::default);

// All layouts of a process share the loaded font files.
pub fn load(index: usize) -> Option<Font> {
    match CATALOGUE.faces.get(index)? {
        Face::Embedded(font) => Some(font.clone()),
        Face::System(source) => {
            let mut loaded = LOADED.lock().ok()?;
            let Loaded { files, faces } = &mut *loaded;
            faces
                .entry(index)
                .or_insert_with(|| {
                    let bytes = files
                        .entry(source.path.clone())
                        .or_insert_with(|| read(&source.path))
                        .clone()?;
                    Font::new(bytes, source.index)
                })
                .clone()
        }
    }
}

fn read(path: &Path) -> Option<Bytes> {
    if let Some(bytes) = mapping::system_font(path) {
        return Some(bytes);
    }
    std::fs::read(path).ok().map(Bytes::new)
}

// Map protected system collections only. User fonts can change in place and need an owned copy.
mod mapping {
    use super::*;
    use memmap2::Mmap;
    use std::fs::File;
    use std::hash::{DefaultHasher, Hash};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    // A read-only mapping. Typst hashes the bytes of every font it uses, which would read the
    // whole file. Until `ready` is set the bytes are an identity of the file, so the hash is
    // taken without touching the pages. Afterwards they are the file itself.
    struct Mapped {
        map: Mmap,
        identity: Vec<u8>,
        ready: Arc<AtomicBool>,
    }

    impl AsRef<[u8]> for Mapped {
        fn as_ref(&self) -> &[u8] {
            if self.ready.load(Relaxed) {
                &self.map
            } else {
                &self.identity
            }
        }
    }

    fn protected(path: &Path) -> bool {
        #[cfg(target_os = "macos")]
        let system = path.starts_with("/System/Library/Fonts")
            || path.starts_with("/System/Library/AssetsV2");
        #[cfg(target_os = "linux")]
        let system = path.starts_with("/usr/share/fonts");
        #[cfg(windows)]
        let system = std::env::var_os("WINDIR")
            .and_then(|dir| Path::new(&dir).join("Fonts").canonicalize().ok())
            .is_some_and(|dir| path.starts_with(dir));
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let system = false;
        system
    }

    fn writable_by_others(meta: &std::fs::Metadata) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            #[cfg(target_os = "linux")]
            if meta.uid() != 0 {
                return true;
            }
            meta.mode() & 0o022 != 0
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            false
        }
    }

    pub fn system_font(path: &Path) -> Option<Bytes> {
        let path = path.canonicalize().ok()?;
        if !protected(&path) {
            return None;
        }
        let file = File::open(&path).ok()?;
        let meta = file.metadata().ok()?;
        let len = usize::try_from(meta.len()).ok()?;
        if !meta.is_file() || writable_by_others(&meta) || len == 0 || len > isize::MAX as usize {
            return None;
        }
        // The mapping is read-only and the file lies in a folder only the system changes.
        let map = unsafe { Mmap::map(&file) }.ok()?;
        let identity =
            format!("{}\0{len}\0{:?}", path.display(), meta.modified().ok()).into_bytes();
        let ready = Arc::new(AtomicBool::new(false));
        let bytes = Bytes::new(Mapped {
            map,
            identity,
            ready: ready.clone(),
        });
        bytes.hash(&mut DefaultHasher::new());
        ready.store(true, Relaxed);
        Some(bytes)
    }
}
