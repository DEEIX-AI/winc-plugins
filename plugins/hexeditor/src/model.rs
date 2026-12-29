//! The document model: pending patches over cached disk blocks, the nibble
//! cursor and selection, undo and redo, paste parsing and save runs.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;

/// Bytes per row of the hex view.
pub const ROW: u64 = 16;
/// Bytes per cached block read from the disk.
pub const BLOCK: u64 = 64 << 10;
/// Cached blocks kept per document.
pub const KEPT: usize = 64;
/// Bytes of recorded changes before the oldest undo batch is dropped.
pub const UNDO_CHANGES: usize = 256 << 10;
/// Undo batches kept before the oldest is dropped.
pub const UNDO_BATCHES: usize = 1024;
/// Bytes a single paste may write.
pub const EDIT_LIMIT: u64 = 256 << 10;

/// Which of the two hex digits of a byte the cursor sits on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Nibble {
    #[default]
    High,
    Low,
}

/// Which column keyboard input applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Hex,
    Ascii,
}

/// A pending replacement of `length` disk bytes at `offset` with `data`.
/// An insertion has `length` 0; a deletion has empty `data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub offset: u64,
    pub old_len: u64,
    pub data: Vec<u8>,
}

/// A patch ready to be sent to the host: the disk range it replaces and the
/// bytes that take its place.
pub struct Run {
    pub offset: u64,
    pub length: u64,
    pub data: Vec<u8>,
}

/// One recorded content edit: the position it applied at, the bytes removed
/// and inserted, and the disk offset of the removed range when it lay on
/// unpatched disk (so undoing it can drop the patch without the block cache).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Splice {
    at: u64,
    removed: Vec<u8>,
    inserted: Vec<u8>,
    disk: Option<u64>,
}

impl Splice {
    fn weight(&self) -> usize {
        self.removed.len().max(self.inserted.len())
    }
}

/// Where a content position sits in the patch map.
enum Site {
    /// Inside or at an edge of the patch `key`'s data, at `index`.
    Patch { key: u64, index: usize },
    /// In an unpatched disk region at disk offset `offset`.
    Disk { offset: u64 },
}

/// The byte `b` shows in the ASCII column: printable characters only.
pub fn ascii(b: u8) -> Option<char> {
    (b.is_ascii_graphic() || b == b' ').then_some(char::from(b))
}

/// Space-separated two-digit upper-case hex.
pub fn hex_text(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{b:02X}"));
    }
    out
}

fn intersect(a: (u64, u64), b: (u64, u64)) -> Option<(u64, u64)> {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    (lo < hi).then_some((lo, hi))
}

/// A document opened from a file: the disk length it is based on, the current
/// content length, the pending patches and their history, a small block cache,
/// and the cursor and selection.
pub struct Document {
    /// The length of the file on disk at the version this document is based on.
    pub disk_size: u64,
    /// The current content length: the disk length adjusted by the patches.
    pub size: u64,
    /// Pending patches, ascending by disk offset and non-overlapping.
    edits: BTreeMap<u64, Patch>,
    undo: VecDeque<Vec<Splice>>,
    redo: VecDeque<Vec<Splice>>,
    undo_len: usize,
    blocks: HashMap<u64, Vec<u8>>,
    lru: VecDeque<u64>,
    pub head: u64,
    pub anchor: u64,
    pub nibble: Nibble,
    pub column: Column,
    join_typing: bool,
}

impl Document {
    /// An empty document over a file of `size` bytes whose contents are not read yet.
    pub fn new(size: u64) -> Self {
        Self {
            disk_size: size,
            size,
            edits: BTreeMap::new(),
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            undo_len: 0,
            blocks: HashMap::new(),
            lru: VecDeque::new(),
            head: 0,
            anchor: 0,
            nibble: Nibble::High,
            column: Column::Hex,
            join_typing: false,
        }
    }

    /// Drops edits, history and cached blocks, and clamps the cursor to `size`.
    pub fn reset(&mut self, size: u64) {
        self.disk_size = size;
        self.size = size;
        self.edits.clear();
        self.undo.clear();
        self.redo.clear();
        self.undo_len = 0;
        self.blocks.clear();
        self.lru.clear();
        self.join_typing = false;
        self.clamp_cursor();
    }

    /// Takes the saved content as the new disk base: clears the patches and
    /// cached blocks, and keeps the cursor, content and undo history.
    pub fn rebase(&mut self) {
        self.disk_size = self.size;
        self.edits.clear();
        self.blocks.clear();
        self.lru.clear();
        self.join_typing = false;
        for batch in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for splice in batch {
                splice.disk = None;
            }
        }
    }

    fn clamp_cursor(&mut self) {
        let last = self.size.saturating_sub(1);
        self.head = self.head.min(last);
        self.anchor = self.anchor.min(last);
    }

    /// Where content position `pos` falls in the patch map.
    fn site(&self, pos: u64) -> Site {
        let mut content = 0u64;
        let mut disk = 0u64;
        for (&key, patch) in &self.edits {
            let content_start = content + (patch.offset - disk);
            if pos < content_start {
                return Site::Disk {
                    offset: disk + (pos - content),
                };
            }
            let data_len = patch.data.len() as u64;
            let patch_end = content_start + data_len;
            if data_len == 0 {
                if pos == content_start {
                    return Site::Patch { key, index: 0 };
                }
            } else if pos < patch_end {
                return Site::Patch {
                    key,
                    index: (pos - content_start) as usize,
                };
            }
            content = patch_end;
            disk = patch.offset + patch.old_len;
        }
        Site::Disk {
            offset: disk + (pos - content),
        }
    }

    /// The disk offset of the unpatched disk range behind content range
    /// `[at, at + len)`, if the whole range lies on disk.
    fn disk_span(&self, at: u64, len: u64) -> Option<u64> {
        if len == 0 {
            return None;
        }
        let end = at.checked_add(len)?;
        if end > self.size {
            return None;
        }
        let mut content = 0u64;
        let mut disk = 0u64;
        for patch in self.edits.values() {
            let content_start = content + (patch.offset - disk);
            let data_len = patch.data.len() as u64;
            let patch_end = content_start + data_len;
            if at < content_start {
                return (end <= content_start).then_some(disk + (at - content));
            }
            if at < patch_end {
                return None;
            }
            content = patch_end;
            disk = patch.offset + patch.old_len;
        }
        Some(disk + (at - content))
    }

    /// The current content byte at `at`, if its disk block is cached.
    fn content_byte(&self, at: u64) -> Option<u8> {
        if at >= self.size {
            return None;
        }
        let mut content = 0u64;
        let mut disk = 0u64;
        for patch in self.edits.values() {
            let content_start = content + (patch.offset - disk);
            if at < content_start {
                return self.disk_byte(disk + (at - content));
            }
            let data_len = patch.data.len() as u64;
            if at < content_start + data_len {
                return Some(patch.data[(at - content_start) as usize]);
            }
            content = content_start + data_len;
            disk = patch.offset + patch.old_len;
        }
        self.disk_byte(disk + (at - content))
    }

    fn copy_disk(&self, start: u64, end: u64, out: &mut [u8]) {
        let mut at = start;
        while at < end {
            let block = at / BLOCK;
            let block_end = ((block + 1) * BLOCK).min(end);
            if let Some(data) = self.blocks.get(&block) {
                let from = (at - block * BLOCK) as usize;
                if from < data.len() {
                    let take = (block_end - at).min((data.len() - from) as u64) as usize;
                    let to = (at - start) as usize;
                    out[to..to + take].copy_from_slice(&data[from..from + take]);
                    at += take as u64;
                    continue;
                }
            }
            at = block_end;
        }
    }

    /// The content bytes from `start`, at most `out.len()` of them: disk
    /// blocks overlaid with pending patches. Missing disk bytes stay 0.
    pub fn shown(&self, start: u64, out: &mut [u8]) {
        out.fill(0);
        if out.is_empty() || self.size == 0 || start >= self.size {
            return;
        }
        let end = (start + out.len() as u64).min(self.size);
        let mut content = 0u64;
        let mut disk = 0u64;
        for patch in self.edits.values() {
            let content_start = content + (patch.offset - disk);
            if let Some((lo, hi)) = intersect((content, content_start), (start, end)) {
                let d0 = disk + (lo - content);
                let d1 = disk + (hi - content);
                let slice = &mut out[(lo - start) as usize..(hi - start) as usize];
                self.copy_disk(d0, d1, slice);
            }
            let data_len = patch.data.len() as u64;
            let patch_end = content_start + data_len;
            if let Some((lo, hi)) = intersect((content_start, patch_end), (start, end)) {
                let from = (lo - content_start) as usize;
                let to = (hi - content_start) as usize;
                out[(lo - start) as usize..(hi - start) as usize]
                    .copy_from_slice(&patch.data[from..to]);
            }
            content = patch_end;
            disk = patch.offset + patch.old_len;
            if content >= end {
                return;
            }
        }
        if content < end {
            let lo = content.max(start);
            let d0 = disk + (lo - content);
            let d1 = disk + (end - content);
            let slice = &mut out[(lo - start) as usize..(end - start) as usize];
            self.copy_disk(d0, d1, slice);
        }
    }

    fn mark_missing(&self, start: u64, end: u64, out: &mut [u8]) {
        let mut cursor = start;
        while cursor < end {
            let block = cursor / BLOCK;
            let block_end = ((block + 1) * BLOCK).min(end);
            if !self.blocks.contains_key(&block) {
                let from = (cursor - start) as usize;
                let to = (block_end - start) as usize;
                out[from..to].fill(1);
            }
            cursor = block_end;
        }
    }

    /// Marks with 1 every byte of `out` whose content position comes from a
    /// disk block that is not cached; patched bytes are never missing.
    pub fn missing(&self, start: u64, out: &mut [u8]) {
        out.fill(0);
        if out.is_empty() || self.size == 0 || start >= self.size {
            return;
        }
        let end = (start + out.len() as u64).min(self.size);
        let mut content = 0u64;
        let mut disk = 0u64;
        for patch in self.edits.values() {
            let content_start = content + (patch.offset - disk);
            if let Some((lo, hi)) = intersect((content, content_start), (start, end)) {
                let d0 = disk + (lo - content);
                let d1 = disk + (hi - content);
                let slice = &mut out[(lo - start) as usize..(hi - start) as usize];
                self.mark_missing(d0, d1, slice);
            }
            let data_len = patch.data.len() as u64;
            content = content_start + data_len;
            disk = patch.offset + patch.old_len;
            if content >= end {
                return;
            }
        }
        if content < end {
            let lo = content.max(start);
            let d0 = disk + (lo - content);
            let d1 = disk + (end - content);
            let slice = &mut out[(lo - start) as usize..(end - start) as usize];
            self.mark_missing(d0, d1, slice);
        }
    }

    fn first_missing_block(&self, start: u64, end: u64) -> Option<u64> {
        if start >= end {
            return None;
        }
        let first = start / BLOCK;
        let last = (end - 1) / BLOCK;
        (first..=last).find(|block| !self.blocks.contains_key(block))
    }

    /// The first disk block that content range `range` still needs from disk,
    /// if any. Patched bytes need no block.
    pub fn missing_block(&self, range: Range<u64>) -> Option<u64> {
        if range.start >= range.end || self.size == 0 {
            return None;
        }
        let end = range.end.min(self.size);
        let start = range.start.min(end);
        let mut content = 0u64;
        let mut disk = 0u64;
        for patch in self.edits.values() {
            let content_start = content + (patch.offset - disk);
            if let Some((lo, hi)) = intersect((content, content_start), (start, end)) {
                let d0 = disk + (lo - content);
                let d1 = disk + (hi - content);
                if let Some(block) = self.first_missing_block(d0, d1) {
                    return Some(block);
                }
            }
            let data_len = patch.data.len() as u64;
            content = content_start + data_len;
            disk = patch.offset + patch.old_len;
            if content >= end {
                return None;
            }
        }
        if content < end {
            let lo = content.max(start);
            let d0 = disk + (lo - content);
            let d1 = disk + (end - content);
            if let Some(block) = self.first_missing_block(d0, d1) {
                return Some(block);
            }
        }
        None
    }

    /// Stores a block read from the disk, evicting the least recent beyond [`KEPT`].
    pub fn store_block(&mut self, block: u64, data: Vec<u8>) {
        self.blocks.insert(block, data);
        self.lru.retain(|kept| *kept != block);
        self.lru.push_back(block);
        while self.lru.len() > KEPT {
            if let Some(old) = self.lru.pop_front() {
                self.blocks.remove(&old);
            }
        }
    }

    /// Whether the disk block `block` is in the cache.
    #[cfg(test)]
    pub fn block_cached(&self, block: u64) -> bool {
        self.blocks.contains_key(&block)
    }

    /// Drops every cached block.
    #[cfg(test)]
    pub fn clear_cache(&mut self) {
        self.blocks.clear();
        self.lru.clear();
    }

    /// The selected range, always at least one byte; empty for an empty file.
    pub fn selection(&self) -> Range<u64> {
        if self.size == 0 {
            return 0..0;
        }
        let low = self.head.min(self.anchor);
        let high = self.head.max(self.anchor);
        low..(high + 1).min(self.size)
    }

    pub fn move_to(&mut self, at: u64, extend: bool) {
        self.head = at.min(self.size.saturating_sub(1));
        if !extend {
            self.anchor = self.head;
        }
        self.join_typing = false;
    }

    /// Moves the cursor by one hex digit, crossing into the neighbouring byte.
    pub fn step_nibble(&mut self, forward: bool, extend: bool) {
        if self.size == 0 {
            return;
        }
        let last = self.size - 1;
        if forward {
            if self.nibble == Nibble::High {
                self.nibble = Nibble::Low;
            } else if self.head < last {
                self.head += 1;
                self.nibble = Nibble::High;
            }
        } else if self.nibble == Nibble::Low {
            self.nibble = Nibble::High;
        } else if self.head > 0 {
            self.head -= 1;
            self.nibble = Nibble::Low;
        }
        if !extend {
            self.anchor = self.head;
        }
        self.join_typing = false;
    }

    pub fn select_all(&mut self) {
        if self.size == 0 {
            return;
        }
        self.anchor = 0;
        self.head = self.size - 1;
        self.join_typing = false;
    }

    pub fn is_dirty(&self) -> bool {
        !self.edits.is_empty()
    }

    fn seal(&mut self, changes: Vec<Splice>, join: bool) {
        if changes.is_empty() {
            return;
        }
        let added: usize = changes.iter().map(Splice::weight).sum();
        if join && let Some(last) = self.undo.back_mut() {
            last.extend(changes);
        } else {
            self.redo.clear();
            self.undo.push_back(changes);
        }
        self.undo_len += added;
        while self.undo.len() > 1
            && (self.undo_len > UNDO_CHANGES || self.undo.len() > UNDO_BATCHES)
        {
            if let Some(dropped) = self.undo.pop_front() {
                self.undo_len -= dropped.iter().map(Splice::weight).sum::<usize>();
            }
        }
    }

    /// Drops a patch that undo restored to the exact disk bytes.
    fn restore_clean(&mut self, disk: u64, removed: &[u8]) {
        let len = removed.len() as u64;
        if let Some(patch) = self.edits.get(&disk)
            && patch.old_len == len
            && patch.data == removed
        {
            self.edits.remove(&disk);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(batch) = self.undo.pop_back() else {
            return false;
        };
        self.undo_len -= batch.iter().map(Splice::weight).sum::<usize>();
        for splice in batch.iter().rev() {
            self.replace_content(splice.at, splice.inserted.len() as u64, &splice.removed);
            if let Some(disk) = splice.disk {
                self.restore_clean(disk, &splice.removed);
            }
        }
        self.redo.push_back(batch);
        self.join_typing = false;
        self.clamp_cursor();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(batch) = self.redo.pop_back() else {
            return false;
        };
        for splice in &batch {
            self.replace_content(splice.at, splice.removed.len() as u64, &splice.inserted);
        }
        self.undo_len += batch.iter().map(Splice::weight).sum::<usize>();
        self.undo.push_back(batch);
        self.join_typing = false;
        self.clamp_cursor();
        true
    }

    /// The cached disk byte at `at`, if its block is loaded.
    fn disk_byte(&self, at: u64) -> Option<u8> {
        self.blocks
            .get(&(at / BLOCK))
            .and_then(|data| data.get((at % BLOCK) as usize))
            .copied()
    }

    /// Replaces content range `[at, at + remove_len)` with `bytes`.
    fn replace_content(&mut self, at: u64, remove_len: u64, bytes: &[u8]) {
        let at = at.min(self.size);
        let end = (at + remove_len).min(self.size);
        let mut affected = BTreeSet::new();
        if end > at {
            self.remove_content(at, end, &mut affected);
        }
        if !bytes.is_empty()
            && let Some(key) = self.insert_content(at, bytes)
        {
            affected.insert(key);
        }
        for key in affected {
            self.trim_patch(key);
        }
    }

    fn remove_content(&mut self, at: u64, end: u64, affected: &mut BTreeSet<u64>) {
        let mut patch_edits: Vec<(u64, usize, usize)> = Vec::new();
        let mut disk_deletes: Vec<(u64, u64)> = Vec::new();
        let mut content = 0u64;
        let mut disk = 0u64;
        for (&key, patch) in &self.edits {
            let content_start = content + (patch.offset - disk);
            if let Some((lo, hi)) = intersect((content, content_start), (at, end)) {
                disk_deletes.push((disk + (lo - content), hi - lo));
            }
            let data_len = patch.data.len() as u64;
            if let Some((lo, hi)) = intersect((content_start, content_start + data_len), (at, end))
            {
                patch_edits.push((
                    key,
                    (lo - content_start) as usize,
                    (hi - content_start) as usize,
                ));
            }
            content = content_start + data_len;
            disk = patch.offset + patch.old_len;
        }
        if let Some((lo, hi)) = intersect((content, self.size), (at, end)) {
            disk_deletes.push((disk + (lo - content), hi - lo));
        }
        for (key, start, stop) in patch_edits {
            affected.insert(key);
            let remove = {
                let Some(patch) = self.edits.get_mut(&key) else {
                    continue;
                };
                patch.data.drain(start..stop);
                patch.old_len == 0 && patch.data.is_empty()
            };
            if remove {
                self.edits.remove(&key);
            }
        }
        for (offset, len) in disk_deletes {
            self.delete_disk(offset, len);
        }
        self.size -= end - at;
    }

    fn delete_disk(&mut self, offset: u64, len: u64) {
        if len == 0 {
            return;
        }
        if let Some(patch) = self.edits.get_mut(&offset) {
            debug_assert_eq!(patch.old_len, 0);
            patch.old_len += len;
        } else {
            self.edits.insert(
                offset,
                Patch {
                    offset,
                    old_len: len,
                    data: Vec::new(),
                },
            );
        }
    }

    fn insert_content(&mut self, at: u64, bytes: &[u8]) -> Option<u64> {
        if bytes.is_empty() {
            return None;
        }
        let key = match self.site(at) {
            Site::Patch { key, index } => {
                let patch = self.edits.get_mut(&key).expect("patch site");
                patch.data.splice(index..index, bytes.iter().copied());
                Some(key)
            }
            Site::Disk { offset } => {
                if let Some(patch) = self.edits.get_mut(&offset) {
                    debug_assert_eq!(patch.old_len, 0);
                    patch.data.extend_from_slice(bytes);
                    Some(offset)
                } else {
                    self.edits.insert(
                        offset,
                        Patch {
                            offset,
                            old_len: 0,
                            data: bytes.to_vec(),
                        },
                    );
                    None
                }
            }
        };
        self.size += bytes.len() as u64;
        key
    }

    /// Trims bytes of a patch that equal the disk bytes they replace, so a
    /// restored disk value leaves no edit behind.
    fn trim_patch(&mut self, key: u64) {
        let trimmed = {
            let Some(patch) = self.edits.get(&key) else {
                return;
            };
            let mut offset = patch.offset;
            let mut old_len = patch.old_len;
            let (mut start, mut end) = (0usize, patch.data.len());
            while start < end && old_len > 0 {
                let Some(disk) = self.disk_byte(offset) else {
                    break;
                };
                if disk != patch.data[start] {
                    break;
                }
                start += 1;
                offset += 1;
                old_len -= 1;
            }
            while start < end && old_len > 0 {
                let Some(disk) = self.disk_byte(offset + old_len - 1) else {
                    break;
                };
                if disk != patch.data[end - 1] {
                    break;
                }
                end -= 1;
                old_len -= 1;
            }
            if start == 0
                && end == patch.data.len()
                && offset == patch.offset
                && old_len == patch.old_len
            {
                return;
            }
            (offset, old_len, patch.data[start..end].to_vec())
        };
        let (offset, old_len, data) = trimmed;
        self.edits.remove(&key);
        if old_len == 0 && data.is_empty() {
            return;
        }
        if old_len == 0
            && let Some(next) = self.edits.get_mut(&offset)
        {
            next.data.splice(0..0, data);
            return;
        }
        self.edits.insert(
            offset,
            Patch {
                offset,
                old_len,
                data,
            },
        );
    }

    /// Inserts `bytes` at content position `at` as one undo batch.
    pub fn insert(&mut self, at: u64, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let at = at.min(self.size);
        self.replace_content(at, 0, bytes);
        self.seal(
            vec![Splice {
                at,
                removed: Vec::new(),
                inserted: bytes.to_vec(),
                disk: None,
            }],
            false,
        );
        self.join_typing = false;
        true
    }

    /// Deletes content range `range` as one undo batch. Returns whether any
    /// byte was removed.
    pub fn delete(&mut self, range: Range<u64>) -> bool {
        let start = range.start.min(self.size);
        let end = range.end.min(self.size);
        if end <= start {
            return false;
        }
        let len = (end - start) as usize;
        let mut removed = vec![0u8; len];
        self.shown(start, &mut removed);
        let disk = self.disk_span(start, len as u64);
        self.replace_content(start, len as u64, &[]);
        self.seal(
            vec![Splice {
                at: start,
                removed,
                inserted: Vec::new(),
                disk,
            }],
            false,
        );
        self.join_typing = false;
        self.clamp_cursor();
        true
    }

    /// Writes `digits` from the cursor, advancing it, as one undo batch that
    /// joins consecutive typing. Returns the number of digits written.
    pub fn type_nibbles(&mut self, digits: &[u8]) -> u64 {
        if self.size == 0 || digits.is_empty() {
            return 0;
        }
        let mut changes = Vec::new();
        let mut half = self.nibble;
        let mut cursor = self.head;
        let mut written = 0u64;
        for &digit in digits {
            let Some(old) = self.content_byte(cursor) else {
                break;
            };
            let new = match half {
                Nibble::High => (old & 0x0F) | ((digit & 0x0F) << 4),
                Nibble::Low => (old & 0xF0) | (digit & 0x0F),
            };
            if old != new {
                let disk = self.disk_span(cursor, 1);
                self.replace_content(cursor, 1, &[new]);
                changes.push(Splice {
                    at: cursor,
                    removed: vec![old],
                    inserted: vec![new],
                    disk,
                });
            }
            written += 1;
            match half {
                Nibble::High => half = Nibble::Low,
                Nibble::Low => {
                    if cursor >= self.size - 1 {
                        break;
                    }
                    cursor += 1;
                    half = Nibble::High;
                }
            }
        }
        if written == 0 {
            return 0;
        }
        self.head = cursor;
        self.anchor = cursor;
        self.nibble = half;
        let join = self.join_typing;
        let changed = !changes.is_empty();
        self.seal(changes, join);
        if changed {
            self.join_typing = true;
        }
        written
    }

    /// Writes `bytes` from the cursor, advancing it, as one undo batch that
    /// joins consecutive typing. Returns the number of bytes written.
    pub fn type_bytes(&mut self, bytes: &[u8]) -> u64 {
        if self.size == 0 || bytes.is_empty() {
            return 0;
        }
        let mut changes = Vec::new();
        let mut at = self.head;
        let mut written = 0u64;
        for &value in bytes {
            if at >= self.size {
                break;
            }
            let Some(old) = self.content_byte(at) else {
                break;
            };
            if old != value {
                let disk = self.disk_span(at, 1);
                self.replace_content(at, 1, &[value]);
                changes.push(Splice {
                    at,
                    removed: vec![old],
                    inserted: vec![value],
                    disk,
                });
            }
            at += 1;
            written += 1;
        }
        if written == 0 {
            return 0;
        }
        self.head = at.min(self.size - 1);
        self.anchor = self.head;
        let join = self.join_typing;
        let changed = !changes.is_empty();
        self.seal(changes, join);
        if changed {
            self.join_typing = true;
        }
        written
    }

    /// Overwrites from `at` with `bytes`, one undo batch; values equal to the disk
    /// byte leave no edit. Returns the number of bytes written.
    pub fn overwrite(&mut self, at: u64, bytes: &[u8]) -> u64 {
        let capacity = (self.size.saturating_sub(at)).min(bytes.len() as u64) as usize;
        if capacity == 0 {
            self.join_typing = false;
            return 0;
        }
        let mut old = vec![0u8; capacity];
        self.shown(at, &mut old);
        let new = &bytes[..capacity];
        if old.as_slice() != new {
            let disk = self.disk_span(at, capacity as u64);
            self.replace_content(at, capacity as u64, new);
            self.seal(
                vec![Splice {
                    at,
                    removed: old,
                    inserted: new.to_vec(),
                    disk,
                }],
                false,
            );
        }
        self.join_typing = false;
        capacity as u64
    }

    /// Clears one nibble to zero, recording a single change.
    pub fn clear_nibble(&mut self, at: u64, nibble: Nibble) -> bool {
        let Some(old) = self.content_byte(at) else {
            return false;
        };
        let new = match nibble {
            Nibble::High => old & 0x0F,
            Nibble::Low => old & 0xF0,
        };
        self.join_typing = false;
        if old == new {
            return true;
        }
        let disk = self.disk_span(at, 1);
        self.replace_content(at, 1, &[new]);
        self.seal(
            vec![Splice {
                at,
                removed: vec![old],
                inserted: vec![new],
                disk,
            }],
            false,
        );
        true
    }

    /// Clears one byte to zero, recording a single change.
    pub fn clear_byte(&mut self, at: u64) -> bool {
        let Some(old) = self.content_byte(at) else {
            return false;
        };
        self.join_typing = false;
        if old == 0 {
            return true;
        }
        let disk = self.disk_span(at, 1);
        self.replace_content(at, 1, &[0]);
        self.seal(
            vec![Splice {
                at,
                removed: vec![old],
                inserted: vec![0],
                disk,
            }],
            false,
        );
        true
    }

    /// Parses pasted text for `column`, at most `cap` bytes. Hex pairs allow
    /// whitespace; an unpaired digit rejects the whole paste. ASCII keeps the
    /// printable characters. Empty results also reject.
    pub fn parse_paste(content: &str, column: Column, cap: u64) -> Option<Vec<u8>> {
        let mut bytes = Vec::with_capacity(cap.min(content.len() as u64) as usize);
        match column {
            Column::Hex => {
                let mut high: Option<u8> = None;
                for c in content.chars() {
                    if c.is_whitespace() {
                        continue;
                    }
                    let digit = u8::try_from(c.to_digit(16)?).ok()?;
                    match high.take() {
                        Some(h) if bytes.len() < cap as usize => bytes.push((h << 4) | digit),
                        Some(_) => {}
                        None => high = Some(digit),
                    }
                }
                if high.is_some() {
                    return None;
                }
            }
            Column::Ascii => {
                for b in content.bytes() {
                    if ascii(b).is_none() {
                        continue;
                    }
                    if bytes.len() as u64 >= cap {
                        break;
                    }
                    bytes.push(b);
                }
            }
        }
        (!bytes.is_empty()).then_some(bytes)
    }

    /// The pending patches as runs for the host, ascending and disjoint.
    pub fn runs(&self) -> Vec<Run> {
        self.edits
            .values()
            .map(|patch| Run {
                offset: patch.offset,
                length: patch.old_len,
                data: patch.data.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(disk: Vec<u8>) -> Document {
        let mut doc = Document::new(disk.len() as u64);
        for (block, chunk) in disk.chunks(BLOCK as usize).enumerate() {
            doc.store_block(block as u64, chunk.to_vec());
        }
        doc
    }

    fn shown(doc: &Document, start: u64, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        doc.shown(start, &mut out);
        out
    }

    fn digits(text: &str) -> Vec<u8> {
        text.bytes()
            .filter_map(|b| char::from(b).to_digit(16).map(|d| d as u8))
            .collect()
    }

    #[test]
    fn the_cursor_moves_across_bytes_and_columns() {
        let mut d = Document::new(64);
        assert_eq!((d.head, d.nibble), (0, Nibble::High));
        d.step_nibble(true, false);
        assert_eq!((d.head, d.nibble), (0, Nibble::Low));
        d.step_nibble(true, false);
        assert_eq!((d.head, d.nibble), (1, Nibble::High));
        d.step_nibble(false, false);
        assert_eq!((d.head, d.nibble), (0, Nibble::Low));
        d.step_nibble(false, false);
        assert_eq!((d.head, d.nibble), (0, Nibble::High));
        d.step_nibble(false, false);
        assert_eq!((d.head, d.nibble), (0, Nibble::High));
        d.move_to(3, false);
        d.move_to(2, true);
        assert_eq!(d.selection(), 2..4);
        d.select_all();
        assert_eq!(d.selection(), 0..64);
    }

    #[test]
    fn typing_digits_writes_nibbles_and_advances() {
        let mut d = loaded(vec![0xAB; 4]);
        let done = d.type_nibbles(&digits("1234"));
        assert_eq!(done, 4);
        assert_eq!(shown(&d, 0, 4), [0x12, 0x34, 0xAB, 0xAB]);
        assert_eq!((d.head, d.nibble), (2, Nibble::High));

        d.undo();
        assert!(!d.is_dirty());
        assert_eq!(shown(&d, 0, 4), [0xAB; 4]);
        d.redo();
        assert_eq!(shown(&d, 0, 4)[0], 0x12);
    }

    #[test]
    fn typing_stops_at_the_last_byte() {
        let mut d = loaded(vec![0xAB, 0xCD]);
        d.move_to(1, false);
        d.nibble = Nibble::Low;
        let done = d.type_nibbles(&digits("1234"));
        assert_eq!(done, 1);
        assert_eq!(shown(&d, 0, 2), [0xAB, 0xC1]);
        assert_eq!((d.head, d.nibble), (1, Nibble::Low));
        d.type_nibbles(&digits("7"));
        assert_eq!(shown(&d, 0, 2), [0xAB, 0xC7]);
        assert_eq!((d.head, d.nibble), (1, Nibble::Low));
    }

    #[test]
    fn typing_the_disk_value_back_removes_the_edit() {
        let mut d = loaded(vec![0xAB, 0xCD]);
        d.type_nibbles(&digits("3"));
        assert_eq!(shown(&d, 0, 1), [0x3B]);
        d.move_to(0, false);
        d.nibble = Nibble::High;
        d.type_nibbles(&digits("A"));
        assert!(!d.is_dirty());
        d.undo();
        assert_eq!(shown(&d, 0, 1), [0x3B]);
        d.undo();
        assert!(!d.is_dirty());
        assert_eq!(shown(&d, 0, 1), [0xAB]);
    }

    #[test]
    fn consecutive_typing_joins_one_undo_batch_and_moving_breaks_it() {
        let mut d = loaded(vec![0; 8]);
        d.type_nibbles(&digits("1"));
        d.type_nibbles(&digits("2"));
        d.type_bytes(b"Z");
        assert_eq!(d.undo.len(), 1);
        d.undo();
        assert!(!d.is_dirty());

        d.type_nibbles(&digits("3"));
        d.move_to(4, false);
        d.type_nibbles(&digits("4"));
        assert_eq!(d.undo.len(), 2);
        assert_eq!(shown(&d, 4, 1), [0x04]);
        d.undo();
        assert_eq!(shown(&d, 4, 1), [0]);
        assert_eq!(shown(&d, 2, 1), [0x30]);
    }

    #[test]
    fn typing_ascii_writes_bytes_and_advances() {
        let mut d = loaded(vec![0; 4]);
        let done = d.type_bytes(b"hi");
        assert_eq!(done, 2);
        assert_eq!(shown(&d, 0, 4), [b'h', b'i', 0, 0]);
        assert_eq!(d.head, 2);
        d.undo();
        assert!(!d.is_dirty());
    }

    #[test]
    fn no_op_typing_does_not_join_or_keep_redo() {
        let mut d = loaded(vec![0; 2]);
        d.type_bytes(b"A");
        d.move_to(1, false);
        d.type_bytes(b"B");
        d.undo();
        assert_eq!(d.edits.len(), 1);
        d.move_to(0, false);
        assert_eq!(d.type_bytes(b"A"), 1);
        d.type_bytes(b"C");
        assert_eq!(d.undo.len(), 2);
        assert!(!d.redo());
    }

    #[test]
    fn undo_after_rebase_keeps_the_old_value_as_an_edit() {
        let mut d = loaded(vec![0xAA]);
        d.overwrite(0, &[0xBB]);
        d.rebase();
        d.undo();
        assert!(d.is_dirty());
        let runs = d.runs();
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].offset, runs[0].length), (0, 1));
        assert_eq!(runs[0].data, [0xAA]);
        assert_eq!(shown(&d, 0, 1), [0xAA]);
    }

    #[test]
    fn undo_and_redo_restore_the_disk_state_without_the_block_cache() {
        let mut d = loaded(vec![0xAB, 0xCD]);
        d.type_nibbles(&digits("12"));
        d.overwrite(1, &[0x99]);
        d.clear_cache();
        d.undo();
        let runs = d.runs();
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].offset, runs[0].length), (0, 1));
        assert_eq!(runs[0].data, [0x12]);
        d.undo();
        assert!(!d.is_dirty());
        d.redo();
        d.redo();
        let runs = d.runs();
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[1].offset, runs[1].length), (1, 1));
        assert_eq!(runs[1].data, [0x99]);
        d.store_block(0, vec![0xAB, 0xCD]);
        assert_eq!(shown(&d, 0, 2), [0x12, 0x99]);
    }

    #[test]
    fn overwrite_writes_until_the_end_of_the_file() {
        let mut d = loaded(vec![0xFF; 6]);
        let done = d.overwrite(4, &[1, 2, 3, 4]);
        assert_eq!(done, 2);
        assert_eq!(shown(&d, 4, 2), [1, 2]);
        assert_eq!(d.size, 6);
        // Writing the disk value back leaves no edit.
        d.overwrite(0, &[0xFF]);
        assert_eq!(d.runs().len(), 1);
        d.overwrite(4, &[0xFF, 0xFF]);
        assert!(!d.is_dirty());
    }

    #[test]
    fn clear_operations_are_single_undo_batches() {
        let mut d = loaded(vec![0xAB, 0xCD]);
        assert!(d.clear_nibble(0, Nibble::High));
        assert_eq!(shown(&d, 0, 2), [0x0B, 0xCD]);
        assert!(d.clear_byte(1));
        assert_eq!(shown(&d, 0, 2), [0x0B, 0x00]);
        d.undo();
        assert_eq!(shown(&d, 0, 2), [0x0B, 0xCD]);
        d.undo();
        assert_eq!(shown(&d, 0, 2), [0xAB, 0xCD]);
        assert!(!d.is_dirty());
    }

    #[test]
    fn insert_and_delete_change_the_content_length_and_undo() {
        let mut d = loaded(vec![0x11, 0x22, 0x33]);
        assert!(d.insert(1, &[0xAA, 0xBB]));
        assert_eq!(d.size, 5);
        assert_eq!(d.disk_size, 3);
        assert_eq!(shown(&d, 0, 5), [0x11, 0xAA, 0xBB, 0x22, 0x33]);
        assert_eq!(d.runs()[0].offset, 1);
        assert_eq!(d.runs()[0].length, 0);
        assert_eq!(d.runs()[0].data, [0xAA, 0xBB]);

        assert!(d.delete(1..3));
        assert_eq!(d.size, 3);
        assert_eq!(shown(&d, 0, 3), [0x11, 0x22, 0x33]);
        assert!(!d.is_dirty());

        d.undo();
        assert_eq!(shown(&d, 0, 5), [0x11, 0xAA, 0xBB, 0x22, 0x33]);
        d.undo();
        assert_eq!(d.size, 3);
        assert_eq!(shown(&d, 0, 3), [0x11, 0x22, 0x33]);
        assert!(!d.is_dirty());
        d.redo();
        d.redo();
        assert_eq!(shown(&d, 0, 3), [0x11, 0x22, 0x33]);
    }

    #[test]
    fn deleting_across_patches_and_disk_regions_keeps_the_content_in_order() {
        let mut d = loaded(vec![0, 1, 2, 3, 4, 5, 6, 7]);
        d.overwrite(1, &[0x10, 0x11]);
        d.insert(6, &[0x20]);
        assert_eq!(shown(&d, 0, 9), [0, 0x10, 0x11, 3, 4, 5, 0x20, 6, 7]);
        assert!(d.delete(2..7));
        assert_eq!(shown(&d, 0, 4), [0, 0x10, 6, 7]);
        d.undo();
        assert_eq!(shown(&d, 0, 9), [0, 0x10, 0x11, 3, 4, 5, 0x20, 6, 7]);
    }

    #[test]
    fn inserting_into_an_empty_document_starts_it() {
        let mut d = Document::new(0);
        assert!(!d.delete(0..1));
        assert!(d.insert(0, &[0]));
        assert_eq!(d.size, 1);
        assert_eq!(shown(&d, 0, 1), [0]);
        d.type_nibbles(&digits("41"));
        assert_eq!(shown(&d, 0, 1), [0x41]);
        d.undo();
        d.undo();
        assert_eq!(d.size, 0);
        assert!(!d.is_dirty());
    }

    #[test]
    fn a_block_boundary_is_crossed_without_losing_bytes() {
        let block = BLOCK as usize;
        let mut disk = vec![0xEE; block * 2];
        disk[block - 1] = 0x11;
        disk[block] = 0x22;
        let mut d = loaded(disk);
        d.move_to(block as u64 - 1, false);
        d.nibble = Nibble::Low;
        let done = d.type_nibbles(&digits("34"));
        assert_eq!(done, 2);
        assert_eq!(shown(&d, block as u64 - 1, 2), [0x13, 0x42]);
    }

    #[test]
    fn the_block_cache_evicts_the_least_recent_block() {
        let mut d = Document::new(BLOCK * (KEPT as u64 + 2));
        for block in 0..KEPT as u64 + 2 {
            d.store_block(block, vec![block as u8; BLOCK as usize]);
        }
        assert!(!d.block_cached(0));
        assert!(!d.block_cached(1));
        assert!(d.block_cached(2));
        assert_eq!(d.missing_block(0..BLOCK * 2), Some(0));
        assert_eq!(d.missing_block(2 * BLOCK..3 * BLOCK), None);
    }

    #[test]
    fn missing_blocks_are_reported_over_the_requested_range() {
        let mut d = Document::new(3 * BLOCK);
        d.store_block(1, vec![0; BLOCK as usize]);
        assert_eq!(d.missing_block(BLOCK..2 * BLOCK), None);
        assert_eq!(d.missing_block(BLOCK..2 * BLOCK + 1), Some(2));
        assert_eq!(d.missing_block(0..1), Some(0));
        assert_eq!(Document::new(0).missing_block(0..1), None);
    }

    #[test]
    fn patched_bytes_need_no_disk_block() {
        let mut d = Document::new(BLOCK);
        d.insert(0, &[0xAA; 4]);
        assert_eq!(d.missing_block(0..4), None);
        assert_eq!(d.missing_block(0..5), Some(0));
        d.store_block(0, vec![0x11; BLOCK as usize]);
        assert_eq!(d.missing_block(0..5), None);
        let mut marks = vec![0u8; 5];
        d.missing(0, &mut marks);
        assert_eq!(marks, [0, 0, 0, 0, 0]);
        d.clear_cache();
        d.missing(0, &mut marks);
        assert_eq!(marks, [0, 0, 0, 0, 1]);
    }

    #[test]
    fn reset_clears_edits_history_and_cache_and_clamps_the_cursor() {
        let mut d = loaded(vec![1, 2, 3]);
        d.move_to(2, false);
        d.overwrite(2, &[9]);
        d.reset(2);
        assert!(!d.is_dirty());
        assert_eq!((d.disk_size, d.size), (2, 2));
        assert_eq!(d.head, 1);
        assert_eq!(d.anchor, 1);
        assert!(!d.block_cached(0));
        d.reset(0);
        assert_eq!((d.head, d.anchor), (0, 0));
        assert_eq!(d.selection(), 0..0);
    }

    #[test]
    fn paste_parses_hex_pairs_and_rejects_stray_digits() {
        assert_eq!(
            Document::parse_paste("aa bb\ncd", Column::Hex, 100),
            Some(vec![0xAA, 0xBB, 0xCD])
        );
        assert_eq!(Document::parse_paste("abc", Column::Hex, 100), None);
        assert_eq!(Document::parse_paste("", Column::Hex, 100), None);
        assert_eq!(
            Document::parse_paste("a\nb", Column::Ascii, 100),
            Some(vec![b'a', b'b'])
        );
        assert_eq!(Document::parse_paste("\u{7f}", Column::Ascii, 100), None);
        assert_eq!(
            Document::parse_paste("aabbccdd", Column::Hex, 2),
            Some(vec![0xAA, 0xBB])
        );
    }

    #[test]
    fn runs_describe_patches_and_rebase_clears_them() {
        let mut d = loaded(vec![0u8; 16]);
        d.type_nibbles(&digits("aa"));
        d.overwrite(3, &[0x55]);
        d.insert(5, &[0x01, 0x02]);
        d.move_to(7, false);
        d.nibble = Nibble::Low;
        d.type_nibbles(&digits("9"));
        let runs = d.runs();
        let describe: Vec<(u64, u64, Vec<u8>)> = runs
            .iter()
            .map(|run| (run.offset, run.length, run.data.clone()))
            .collect();
        assert_eq!(
            describe,
            [
                (0, 1, vec![0xAA]),
                (3, 1, vec![0x55]),
                (5, 1, vec![0x01, 0x02]),
                (6, 0, vec![0x09]),
            ]
        );
        let size = d.size;
        d.rebase();
        assert!(!d.is_dirty());
        assert_eq!((d.disk_size, d.size), (size, size));
        assert!(!d.block_cached(0));
        d.undo();
        d.undo();
        assert_eq!(d.size, 16);
    }

    #[test]
    fn history_stays_within_its_limits() {
        let mut d = loaded(vec![0u8; 2048]);
        for i in 0..1100u64 {
            d.overwrite(i * 2, &[1]);
        }
        assert!(d.undo.len() <= UNDO_BATCHES);
        assert!(d.undo_len <= UNDO_CHANGES + 1);
        while d.undo() {}
        assert!(!d.is_dirty());
    }

    #[test]
    fn hex_text_formats_upper_case_pairs() {
        assert_eq!(hex_text(&[0x0a, 0xff, 0x00]), "0A FF 00");
        assert_eq!(hex_text(&[]), "");
    }
}
