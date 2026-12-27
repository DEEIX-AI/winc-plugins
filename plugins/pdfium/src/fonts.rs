//! Find an embeddable face and give PDFium only the requested Unicode mappings.

use crate::model::{Failure, Res, bound};
use memmap2::Mmap;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use ttf_parser::{Permissions, name_id};

/// A font file and the index of one face in it.
pub type Face = (PathBuf, u32);

pub fn families() -> [&'static str; 3] {
    if cfg!(target_os = "macos") {
        ["PingFang SC", "Hiragino Sans GB", "Songti SC"]
    } else if cfg!(windows) {
        ["Microsoft YaHei", "SimSun", "DengXian"]
    } else {
        [
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
        ]
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn locations() -> Vec<PathBuf> {
    let mut found = Vec::new();
    if cfg!(target_os = "macos") {
        found.push(PathBuf::from("/System/Library/Fonts"));
        found.push(PathBuf::from("/Library/Fonts"));
        found.extend(home().map(|h| h.join("Library/Fonts")));
        found.extend(asset_data(""));
    } else if cfg!(windows) {
        found.extend(std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")));
        found.extend(
            std::env::var_os("LOCALAPPDATA")
                .map(|l| PathBuf::from(l).join("Microsoft/Windows/Fonts")),
        );
    } else {
        let home = home();
        found.extend(home.as_ref().map(|h| h.join(".fonts")));
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".local/share")));
        found.extend(data.map(|d| d.join("fonts")));
        let roots = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        found.extend(
            roots
                .split(':')
                .map(Path::new)
                .filter(|r| r.is_absolute())
                .map(|r| r.join("fonts")),
        );
    }
    found
}

/// The `AssetData` folders of downloaded font collections, with `file` appended.
fn asset_data(file: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let entries = |dir: &Path| -> Vec<PathBuf> {
        let mut names: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        names.sort();
        names
    };
    for set in entries(Path::new("/System/Library/AssetsV2")) {
        if !set
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains("Font"))
        {
            continue;
        }
        for version in entries(&set) {
            let data = version.join("AssetData");
            if data.is_dir() {
                found.push(if file.is_empty() {
                    data
                } else {
                    data.join(file)
                });
            }
        }
    }
    found
}

/// Every file below `root`, folders in name order.
fn walk(root: PathBuf) -> impl Iterator<Item = PathBuf> {
    let mut pending = vec![root];
    let mut files: Vec<PathBuf> = Vec::new();
    std::iter::from_fn(move || {
        loop {
            if let Some(path) = files.pop() {
                return Some(path);
            }
            let dir = pending.pop()?;
            let mut entries: Vec<_> = fs::read_dir(&dir).into_iter().flatten().flatten().collect();
            entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
            for entry in entries {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                    _ => files.push(entry.path()),
                }
            }
        }
    })
}

fn candidates() -> impl Iterator<Item = PathBuf> {
    let mut first = Vec::new();
    if cfg!(target_os = "macos") {
        first.push(PathBuf::from("/System/Library/Fonts/Hiragino Sans GB.ttc"));
        first.push(PathBuf::from(
            "/System/Library/Fonts/Supplemental/Songti.ttc",
        ));
        first.extend(asset_data("PingFang.ttc"));
    }
    first
        .into_iter()
        .chain(locations().into_iter().flat_map(walk).filter(|path| {
            path.extension().is_some_and(|e| {
                matches!(
                    e.to_string_lossy().to_lowercase().as_str(),
                    "ttc" | "otc" | "ttf" | "otf"
                )
            })
        }))
}

fn long(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn mapped(path: &Path) -> Option<Mmap> {
    let file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size == 0 || size > 256 << 20 {
        return None;
    }
    // SAFETY: the mapping is read only and the font files are not modified while it is in use.
    unsafe { Mmap::map(&file) }.ok()
}

/// Calls `found(family, weight distance, face index)` for each usable face.
fn faces(data: &[u8], mut found: impl FnMut(String, u16, u32)) {
    for index in 0..ttf_parser::fonts_in_collection(data).unwrap_or(1).min(256) {
        let Ok(face) = ttf_parser::Face::parse(data, index) else {
            continue;
        };
        if face.permissions() == Some(Permissions::Restricted)
            || !face.is_subsetting_allowed()
            || !face.is_outline_embedding_allowed()
        {
            continue;
        }
        for name in face.names() {
            if matches!(name.name_id, name_id::FAMILY | name_id::TYPOGRAPHIC_FAMILY)
                && let Some(family) = name.to_string()
            {
                found(family, face.weight().to_number().abs_diff(400), index);
            }
        }
    }
}

/// The preferred installed faces in order of preference.
fn installed() -> &'static [Face] {
    static FACES: OnceLock<Vec<Face>> = OnceLock::new();
    FACES.get_or_init(|| {
        let order = families();
        let mut choices: HashMap<String, (u16, PathBuf, u32)> = HashMap::new();
        for path in candidates() {
            if let Some(data) = mapped(&path) {
                faces(&data, |family, weight, offset| {
                    if order.contains(&family.as_str())
                        && choices.get(&family).is_none_or(|c| weight < c.0)
                    {
                        choices.insert(family, (weight, path.clone(), offset));
                    }
                });
            }
            if cfg!(target_os = "macos") && choices.len() == order.len() {
                break;
            }
        }
        order
            .iter()
            .filter_map(|name| choices.remove(*name))
            .map(|(_, path, offset)| (path, offset))
            .collect()
    })
}

/// The mapping and the advance widths per thousand units of the face that has every letter.
pub struct Chosen {
    pub face: Face,
    pub glyphs: BTreeMap<char, u32>,
    pub widths: HashMap<char, f64>,
}

fn measure(face: &Face, letters: &BTreeSet<char>) -> Option<Chosen> {
    let data = mapped(&face.0)?;
    let parsed = ttf_parser::Face::parse(&data, face.1).ok()?;
    let units = f64::from(parsed.units_per_em());
    let (mut glyphs, mut widths) = (BTreeMap::new(), HashMap::new());
    for ch in letters {
        let id = parsed.glyph_index(*ch).filter(|id| id.0 != 0)?;
        let advance = f64::from(parsed.glyph_hor_advance(id)?);
        glyphs.insert(*ch, u32::from(id.0));
        widths.insert(*ch, (advance * 1000.0 / units).round_ties_even());
    }
    let distinct: BTreeSet<_> = glyphs.values().collect();
    if distinct.len() != glyphs.len() {
        return None;
    }
    Some(Chosen {
        face: face.clone(),
        glyphs,
        widths,
    })
}

/// The first installed face that has every letter, each with its own glyph.
pub fn choose(letters: &BTreeSet<char>) -> Res<Chosen> {
    let faces = installed();
    if faces.is_empty() {
        return Err(Failure::Font);
    }
    faces
        .iter()
        .find_map(|face| measure(face, letters))
        .ok_or(Failure::Glyph)
}

fn put_long(out: &mut [u8], at: usize, value: u32) -> Option<()> {
    out.get_mut(at..at + 4)?
        .copy_from_slice(&value.to_be_bytes());
    Some(())
}

/// A standalone font file of one face whose character map holds only `glyphs`. A collection
/// uses absolute table offsets, so the face is repacked. The restricted map keeps other
/// Unicode aliases from replacing the input in ToUnicode.
pub fn font_data(face: &Face, glyphs: &BTreeMap<char, u32>) -> Res<Vec<u8>> {
    let mut codes: Vec<(u32, u32)> = glyphs
        .iter()
        .map(|(ch, gid)| (u32::from(*ch), *gid))
        .collect();
    codes.sort();
    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 10] {
        cmap.extend(value.to_be_bytes());
    }
    for value in [
        12u32,
        12 << 16,
        16 + 12 * codes.len() as u32,
        0,
        codes.len() as u32,
    ] {
        cmap.extend(value.to_be_bytes());
    }
    for (code, gid) in &codes {
        for value in [*code, *code, *gid] {
            cmap.extend(value.to_be_bytes());
        }
    }
    let data = mapped(&face.0).ok_or(Failure::Failed)?;
    let failed = || Failure::Failed;
    let offset = if data.starts_with(b"ttcf") {
        long(&data, 12 + 4 * face.1 as usize).ok_or_else(failed)? as usize
    } else {
        0
    };
    let raw = ttf_parser::RawFace::parse(&data, face.1).map_err(|_| Failure::Failed)?;
    let records = raw.table_records;
    let mut result = data
        .get(offset..offset + 12 + 16 * usize::from(records.len()))
        .ok_or_else(failed)?
        .to_vec();
    let directory = result.len();
    let mut total: u32 = 0;
    let mut adjustment = None;
    for (i, record) in records.into_iter().enumerate() {
        let tag = record.tag.to_bytes();
        let at = 12 + 16 * i;
        let (start, mut length) = (record.offset as usize, record.length as usize);
        let mut checksum = long(&result, at + 4).ok_or_else(failed)?;
        bound(start + length <= data.len())?;
        if &tag == b"head" {
            adjustment = Some(result.len() + 8);
        }
        if &tag == b"cmap" {
            length = cmap.len();
            checksum = cmap
                .as_chunks::<4>()
                .0
                .iter()
                .fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w)));
        }
        bound(result.len() + length <= 128 << 20)?;
        total = total.wrapping_add(checksum);
        put_long(&mut result, at + 4, checksum).ok_or(Failure::Failed)?;
        let placed = result.len() as u32;
        put_long(&mut result, at + 8, placed).ok_or(Failure::Failed)?;
        put_long(&mut result, at + 12, length as u32).ok_or(Failure::Failed)?;
        if &tag == b"cmap" {
            result.extend_from_slice(&cmap);
        } else {
            result.extend_from_slice(&data[start..start + length]);
        }
        result.extend(std::iter::repeat_n(0, length.wrapping_neg() % 4));
    }
    for word in result[..directory - directory % 4].as_chunks::<4>().0 {
        total = total.wrapping_add(u32::from_be_bytes(*word));
    }
    let adjustment = adjustment.ok_or(Failure::Failed)?;
    put_long(&mut result, adjustment, 0xb1b0afba_u32.wrapping_sub(total)).ok_or(Failure::Failed)?;
    Ok(result)
}
