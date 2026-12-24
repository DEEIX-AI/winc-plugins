use crate::fonts::{self, CATALOGUE};
use crate::protocol::tr;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, World};
use typst_kit::datetime::Time;
use typst_kit::packages::FsPackages;

pub const FILE_LIMIT: usize = 16 << 20;
const PROJECT_LIMIT: usize = 128 << 20;
pub type ReadFile = fn(&Path) -> FileResult<Bytes>;

// The latest text of every source. Editing it in place keeps the spans of unchanged nodes, so
// a compile reuses the results of the one before.
static LATEST: LazyLock<Mutex<HashMap<FileId, Source>>> = LazyLock::new(Mutex::default);

fn source(id: FileId, text: &str) -> Source {
    let mut latest = LATEST.lock().unwrap();
    let source = latest
        .entry(id)
        .and_modify(|source| {
            source.replace(text);
        })
        .or_insert_with(|| Source::new(id, text.to_owned()));
    source.clone()
}

pub struct Project {
    main: Source,
    folders: Option<Folders>,
    read: ReadFile,
    files: Mutex<HashMap<FileId, Loaded>>,
    time: Time,
}

// Absolute Typst paths start at the root. The folder of the main file is the second choice.
struct Folders {
    root: PathBuf,
    main: PathBuf,
}

struct Loaded {
    path: Option<PathBuf>,
    bytes: FileResult<Bytes>,
    source: Option<FileResult<Source>>,
}

impl Project {
    pub fn new(
        path: Option<&Path>,
        root: Option<&Path>,
        text: String,
        read: ReadFile,
    ) -> FileResult<Self> {
        let denied = |_| FileError::AccessDenied;
        let (name, folders) = match path.and_then(|path| Some((path, path.parent()?))) {
            Some((path, main)) => {
                let root = root.filter(|root| path.starts_with(root)).unwrap_or(main);
                let folders = Folders {
                    root: root.to_owned(),
                    main: main.to_owned(),
                };
                let name = VirtualPath::virtualize(root, path);
                (name.map_err(|_| FileError::AccessDenied)?, Some(folders))
            }
            None => (VirtualPath::new("untitled.typ").map_err(denied)?, None),
        };
        let id = RootedPath::new(VirtualRoot::Project, name).intern();
        Ok(Self {
            main: source(id, &text),
            folders,
            read,
            files: Mutex::default(),
            time: Time::system(),
        })
    }

    pub fn path(&self, id: FileId) -> Option<PathBuf> {
        if id.root() != &VirtualRoot::Project {
            return None;
        }
        if let Some(file) = self.files.lock().unwrap().get(&id) {
            return file.path.clone();
        }
        id.vpath().realize(&self.folders.as_ref()?.root).ok()
    }

    fn read(&self, id: FileId) -> FileResult<(PathBuf, Bytes)> {
        let other = |key: &str| FileError::Other(Some(tr(key).into()));
        let folders = self.folders.as_ref().ok_or_else(|| other("unsaved"))?;
        let load = |folder: &Path| {
            let path = id.vpath().realize(folder)?;
            if path.to_str().is_none() {
                return Err(FileError::AccessDenied);
            }
            let bytes = (self.read)(&path)?;
            Ok((path, bytes))
        };
        load(&folders.root).or_else(|error| {
            if folders.main == folders.root {
                return Err(error);
            }
            load(&folders.main).map_err(|_| error)
        })
    }

    fn file<T>(&self, id: FileId, use_file: impl FnOnce(&mut Loaded) -> T) -> T {
        let mut files = self.files.lock().unwrap();
        if !files.contains_key(&id) {
            let loaded = match id.root() {
                VirtualRoot::Package(_) => package(id).map(|bytes| (None, bytes)),
                VirtualRoot::Project => self.read(id).and_then(|(path, bytes)| {
                    let used: usize = files
                        .values()
                        .filter(|file| file.path.is_some())
                        .filter_map(|file| file.bytes.as_ref().ok())
                        .map(|bytes| bytes.len())
                        .sum();
                    if used + bytes.len() > PROJECT_LIMIT {
                        return Err(FileError::Other(Some(tr("files").into())));
                    }
                    Ok((Some(path), bytes))
                }),
            };
            let (path, bytes) = match loaded {
                Ok((path, bytes)) => (path, Ok(bytes)),
                Err(error) => (None, Err(error)),
            };
            files.insert(
                id,
                Loaded {
                    path,
                    bytes,
                    source: None,
                },
            );
        }
        use_file(files.get_mut(&id).unwrap())
    }
}

pub fn local(path: &Path) -> FileResult<Vec<u8>> {
    let io = |err| FileError::from_io(err, path);
    let large = || FileError::Other(Some(tr("files").into()));
    let meta = path.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(FileError::AccessDenied);
    }
    if meta.len() > FILE_LIMIT as u64 {
        return Err(large());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(io)?
        .take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > FILE_LIMIT {
        return Err(large());
    }
    Ok(bytes)
}

fn package(id: FileId) -> FileResult<Bytes> {
    let VirtualRoot::Package(spec) = id.root() else {
        return Err(FileError::AccessDenied);
    };
    for packages in [FsPackages::system_data(), FsPackages::system_cache()]
        .into_iter()
        .flatten()
    {
        if let Some(root) = packages.obtain(spec) {
            let checked = |p: &Path| p.canonicalize().map_err(|err| FileError::from_io(err, p));
            let dir = checked(root.path())?;
            let path = checked(&root.resolve(id.vpath())?)?;
            if !path.starts_with(dir) {
                return Err(FileError::AccessDenied);
            }
            return local(&path).map(Bytes::new);
        }
    }
    Err(FileError::Package(PackageError::NotFound(spec.clone())))
}

impl World for Project {
    fn library(&self) -> &LazyHash<Library> {
        &CATALOGUE.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &CATALOGUE.book
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main() {
            return Ok(self.main.clone());
        }
        self.file(id, |file| {
            let bytes = file.bytes.clone()?;
            file.source
                .get_or_insert_with(|| {
                    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
                    Ok(source(id, std::str::from_utf8(text)?))
                })
                .clone()
        })
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main() {
            Ok(Bytes::new(self.main.text().as_bytes().to_vec()))
        } else {
            self.file(id, |file| file.bytes.clone())
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        fonts::load(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

impl typst_ide::IdeWorld for Project {
    fn upcast(&self) -> &dyn World {
        self
    }
}
