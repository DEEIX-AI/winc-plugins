//! Finds the main file of a document that is a part of a larger one.

use crate::world::{Version, version};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

fn links(file: &Path) -> Option<Links> {
    let version = version(file).filter(|(_, size)| *size <= SIZE_LIMIT)?;
    let mut known = LINKS.lock().unwrap();
    if let Some((at, links)) = known.get(file)
        && *at == version
    {
        return Some(links.clone());
    }
    let text = std::fs::read_to_string(file).ok()?;
    let mut links = Links {
        main: named(&text).map(str::to_owned),
        includes: vec![],
    };
    if text.contains("include") {
        includes(&parse(&text), &mut links.includes);
    }
    known.insert(file.into(), (version, links.clone()));
    Some(links)
}

/// The place of a path written in `file`. A leading `/` stands for the open folder.
fn resolve(file: &Path, root: Option<&Path>, path: &str) -> Option<PathBuf> {
    let folder = file.parent()?;
    let start = root.filter(|_| path.starts_with('/')).unwrap_or(folder);
    let mut out = start.to_owned();
    for part in path.split(std::path::is_separator) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    Some(out)
}

/// The folder of the document and those above it that are searched, up to the open folder.
pub fn folders<'a>(document: &'a Path, root: Option<&Path>) -> impl Iterator<Item = &'a Path> {
    let above = document.ancestors().skip(1).take(FOLDERS);
    let levels = above.clone().position(|folder| root == Some(folder));
    above.take(levels.map_or(FOLDERS, |level| level + 1))
}

/// Other sources in the searched folders.
fn sources(document: &Path, root: Option<&Path>) -> Vec<(PathBuf, Links)> {
    let mut out = vec![];
    for folder in folders(document, root) {
        let entries = folder.read_dir().into_iter().flatten().flatten();
        let mut files: Vec<_> = entries
            .map(|entry| entry.path())
            .filter(|file| file.extension().is_some_and(|e| e == "typ") && file != document)
            .collect();
        files.sort();
        out.extend(files.into_iter().filter_map(|file| {
            let links = links(&file)?;
            Some((file, links))
        }));
    }
    out
}

/// The main file of a document, unless that is the document itself. It is the file the first
/// lines name, or else the outermost file that includes the document. Folders on other hosts
/// are not searched.
pub fn main_of(document: &Path, text: &str, root: Option<&Path>, local: bool) -> Option<PathBuf> {
    let other = |main: PathBuf| (main != document).then_some(main);
    if let Some(path) = named(text) {
        return resolve(document, root, path).and_then(other);
    }
    if !local {
        return None;
    }
    let sources = sources(document, root);
    let mut chain = vec![document];
    while let Some((file, links)) = sources.iter().find(|(file, links)| {
        let part = chain[chain.len() - 1];
        let mut paths = links.includes.iter();
        !chain.contains(&file.as_path())
            && paths.any(|path| resolve(file, root, path).is_some_and(|to| to == part))
    }) {
        if let Some(path) = &links.main {
            return resolve(file, root, path).and_then(other);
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
    assert_eq!(main_of(&at("book/parts/two.typ"), named, None, false), main);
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
