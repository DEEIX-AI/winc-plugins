//! Finds the main file of a document that is a part of a larger one.

use crate::world::{Version, version};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use typst::syntax::{SyntaxNode, ast, parse};

/// Lines at the start of a file that can name its main file.
const LINES: usize = 20;
/// Folders searched for the main file, from the one of the document upwards.
const FOLDERS: usize = 3;
const SIZE_LIMIT: u64 = 1 << 20;

/// The paths of other files in a source, as written.
#[derive(Clone, Default)]
struct Links {
    main: Option<String>,
    includes: Vec<String>,
}

// The links of every file looked at, with the state of the file on disk.
static LINKS: LazyLock<Mutex<HashMap<PathBuf, (Version, Links)>>> = LazyLock::new(Mutex::default);

pub fn clear() {
    LINKS.lock().unwrap().clear();
}

/// Whether `path` stays inside `boundary`, checking canonical targets for local files.
pub(crate) fn within_root(boundary: &Path, path: &Path, local: bool) -> bool {
    if path
        .to_str()
        .is_none_or(|s| s.contains('\0') || s.split('/').any(|part| part == ".."))
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    if !local {
        return path.starts_with(boundary);
    }
    let Ok(real_boundary) = boundary.canonicalize() else {
        return path.starts_with(boundary);
    };
    if let Ok(real_path) = path.canonicalize() {
        return real_path.starts_with(&real_boundary);
    }
    if path.symlink_metadata().is_ok() {
        return false;
    }
    path.ancestors()
        .skip(1)
        .find_map(|ancestor| ancestor.canonicalize().ok())
        .is_some_and(|real_ancestor| real_ancestor.starts_with(&real_boundary))
}

/// The path in a line `// !TYPST main = path`.
fn named(text: &str) -> Option<&str> {
    text.lines().take(LINES).find_map(|line| {
        let line = line.trim_start().strip_prefix("//")?.trim_start();
        let (name, path) = line.strip_prefix("!TYPST")?.split_once('=')?;
        let path = path.trim();
        (name.trim() == "main" && !path.is_empty()).then_some(path)
    })
}

fn includes(node: &SyntaxNode, out: &mut Vec<String>) {
    if let Some(include) = node.cast::<ast::ModuleInclude>()
        && let ast::Expr::Str(path) = include.source()
    {
        out.push(path.get().into());
    }
    for child in node.children() {
        includes(child, out);
    }
}

fn links(file: &Path, boundary: &Path) -> Option<Links> {
    let real_boundary = boundary.canonicalize().ok()?;
    let real_file = file.canonicalize().ok()?;
    if !real_file.starts_with(&real_boundary) {
        return None;
    }
    let version = version(&real_file).filter(|(_, size)| *size <= SIZE_LIMIT)?;
    let mut known = LINKS.lock().unwrap();
    if let Some((at, links)) = known.get(&real_file)
        && *at == version
    {
        return Some(links.clone());
    }
    let text = std::fs::read_to_string(&real_file).ok()?;
    let mut links = Links {
        main: named(&text).map(str::to_owned),
        includes: vec![],
    };
    if text.contains("include") {
        includes(&parse(&text), &mut links.includes);
    }
    known.insert(real_file, (version, links.clone()));
    Some(links)
}

/// The place of a path written in `file`. A leading `/` stands for the open folder.
fn resolve(
    file: &Path,
    root: Option<&Path>,
    boundary: &Path,
    path: &str,
    local: bool,
) -> Option<PathBuf> {
    if path.contains('\0') {
        return None;
    }
    let folder = file.parent()?;
    let start = root.filter(|_| path.starts_with('/')).unwrap_or(folder);
    let mut out = start.to_owned();
    for part in path.split(std::path::is_separator) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => {
                let mut components = Path::new(part).components();
                if !matches!(
                    (components.next(), components.next()),
                    (Some(Component::Normal(_)), None)
                ) {
                    return None;
                }
                out.push(part);
            }
        }
    }
    within_root(boundary, &out, local).then_some(out)
}

/// The folder of the document and those above it that are searched, up to the open folder.
pub fn folders<'a>(document: &'a Path, root: Option<&Path>) -> impl Iterator<Item = &'a Path> {
    let max = match root {
        Some(r) if document.starts_with(r) => FOLDERS,
        _ => 1,
    };
    let above = document.ancestors().skip(1).take(max);
    let levels = above.clone().position(|folder| root == Some(folder));
    above.take(levels.map_or(max, |level| level + 1))
}

/// Other sources in the searched folders.
fn sources(document: &Path, root: Option<&Path>, boundary: &Path) -> Vec<(PathBuf, Links)> {
    let mut out = vec![];
    for folder in folders(document, root) {
        let entries = folder.read_dir().into_iter().flatten().flatten();
        let mut files: Vec<_> = entries
            .map(|entry| entry.path())
            .filter(|file| file.extension().is_some_and(|e| e == "typ") && file != document)
            .collect();
        files.sort();
        out.extend(files.into_iter().filter_map(|file| {
            let links = links(&file, boundary)?;
            Some((file, links))
        }));
    }
    out
}

/// The main file of a document, unless that is the document itself. It is the file the first
/// lines name, or else the outermost file that includes the document. Folders on other hosts
/// are not searched.
pub fn main_of(document: &Path, text: &str, root: Option<&Path>, local: bool) -> Option<PathBuf> {
    let boundary = root.or_else(|| document.parent())?;
    let other =
        |main: PathBuf| (main != document && within_root(boundary, &main, local)).then_some(main);
    if let Some(path) = named(text) {
        return resolve(document, root, boundary, path, local).and_then(other);
    }
    if !local {
        return None;
    }
    let sources = sources(document, root, boundary);
    let mut chain = vec![document];
    while let Some((file, links)) = sources.iter().find(|(file, links)| {
        let part = chain[chain.len() - 1];
        let mut paths = links.includes.iter();
        !chain.contains(&file.as_path())
            && paths
                .any(|path| resolve(file, root, boundary, path, local).is_some_and(|to| to == part))
    }) {
        if let Some(path) = &links.main {
            return resolve(file, root, boundary, path, local).and_then(other);
        }
        chain.push(file);
    }
    chain.pop().map(Path::to_owned).and_then(other)
}

#[test]
fn the_main_file_is_named_or_includes_the_document() {
    let folder = std::env::temp_dir().join(format!("winc-typst-parts-{}", std::process::id()));
    let at = |path: &str| path.split('/').fold(folder.clone(), |a, b| a.join(b));
    std::fs::create_dir_all(at("book/parts/deep")).unwrap();
    for (path, text) in [
        ("outside.typ", "#include \"book/main.typ\""),
        (
            "book/main.typ",
            "#if true { include \"parts/one.typ\" }\n// #include \"parts/two.typ\"\n\
             #include \"/parts/deep/three.typ\"",
        ),
        ("book/parts/one.typ", "#include \"deep/leaf.typ\""),
        (
            "book/parts/two.typ",
            "#import \"one.typ\"\n#include \"two.typ\"",
        ),
        ("book/parts/loop.typ", "#include \"back.typ\""),
        ("book/parts/back.typ", "#include \"loop.typ\""),
    ] {
        std::fs::write(at(path), text).unwrap();
    }
    let root = at("book");
    let find = |path: &str, text: &str| main_of(&at(path), text, Some(&root), true);
    let main = Some(at("book/main.typ"));

    // Through other parts, from the open folder, but not beyond it.
    assert_eq!(find("book/parts/one.typ", ""), main);
    assert_eq!(find("book/parts/deep/leaf.typ", ""), main);
    assert_eq!(find("book/parts/deep/three.typ", ""), main);
    assert_eq!(find("book/main.typ", ""), None);
    // A comment and an import do not include a file, and a loop ends.
    assert_eq!(find("book/parts/two.typ", ""), None);
    assert_eq!(
        find("book/parts/loop.typ", ""),
        Some(at("book/parts/back.typ"))
    );

    // The first lines decide, also about files on another host.
    let named = "#let a = 1\n//  !TYPST main = ../main.typ \nText";
    assert_eq!(find("book/parts/two.typ", named), main);
    assert_eq!(
        main_of(&at("book/parts/two.typ"), named, Some(&root), false),
        main
    );
    // Without an open folder, `main` cannot leave the document's folder.
    assert_eq!(main_of(&at("book/parts/two.typ"), named, None, false), None);
    assert_eq!(
        find("book/parts/two.typ", "// !TYPST main = /main.typ"),
        main
    );
    assert_eq!(find("book/parts/one.typ", "// !TYPST main = one.typ"), None);
    assert_eq!(
        main_of(&at("book/parts/one.typ"), "", Some(&root), false),
        None
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn rejects_main_outside_root_and_symlinks() {
    let folder = std::env::temp_dir().join(format!("winc-typst-parts-sec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let at = |path: &str| path.split('/').fold(folder.clone(), |a, b| a.join(b));
    std::fs::create_dir_all(at("book/parts/deep")).unwrap();
    std::fs::write(at("outside.typ"), "#include \"two.typ\"").unwrap();
    std::fs::write(at("book/main.typ"), "ok").unwrap();
    std::fs::write(at("book/parts/two.typ"), "two").unwrap();
    let root = at("book");

    assert_eq!(
        main_of(
            &at("book/parts/two.typ"),
            "// !TYPST main = ../../../etc/passwd",
            Some(&root),
            true,
        ),
        None
    );
    assert_eq!(
        main_of(
            &at("book/parts/two.typ"),
            "// !TYPST main = ../../../etc/passwd",
            None,
            false,
        ),
        None
    );
    assert_eq!(
        main_of(
            &at("book/parts/two.typ"),
            "// !TYPST main = /../../../etc/passwd",
            Some(&root),
            true,
        ),
        None
    );
    assert_eq!(
        main_of(
            &at("book/parts/two.typ"),
            "// !TYPST main = ../../outside.typ",
            Some(&root),
            true,
        ),
        None
    );

    // Without an open folder, only the document's own parent folder is searched.
    let leaf = at("book/parts/deep/leaf.typ");
    let deep = at("book/parts/deep");
    let searched: Vec<_> = folders(&leaf, None).collect();
    assert_eq!(searched, vec![deep.as_path()]);

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(at("outside.typ"), at("book/parts/escape.typ")).unwrap();
        assert_eq!(
            main_of(
                &at("book/parts/two.typ"),
                "// !TYPST main = escape.typ",
                Some(&root),
                true,
            ),
            None
        );
        // `links()` refuses to follow symlinks pointing outside the boundary.
        assert_eq!(
            main_of(&at("book/parts/two.typ"), "", Some(&root), true),
            None
        );
    }

    let _ = std::fs::remove_dir_all(&folder);
}
