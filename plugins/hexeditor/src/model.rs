//! The document model: pending byte edits over cached disk blocks, the nibble
//! cursor and selection, undo and redo, paste parsing and save runs.

use std::collections::{BTreeMap, HashMap, VecDeque};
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

/// A run of consecutive replacement bytes starting at an offset of the saved file.
pub struct Run {
    pub offset: u64,
    pub data: Vec<u8>,
}

/// One recorded byte change: the offset, the value before and after, and
/// whether either side equals the byte on disk. Undo and redo use the flags
/// instead of consulting the block cache, which may have evicted the block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: u64,
    pub old: u8,
    pub new: u8,
    pub old_on_disk: bool,
    pub new_on_disk: bool,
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

/// A document opened from a file: the disk length, the pending edits and their
/// history, a small block cache, and the cursor and selection.
pub struct Document {
    /// The length of the file on disk at the version this document is based on.
    pub size: u64,
    /// Pending edits that differ from the disk, ascending by offset.
    pub edits: BTreeMap<u64, u8>,
    undo: VecDeque<Vec<Change>>,
    redo: VecDeque<Vec<Change>>,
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
        self.size = size;
        self.edits.clear();
        self.undo.clear();
        self.redo.clear();
        self.undo_len = 0;
        self.blocks.clear();
        self.lru.clear();
        self.join_typing = false;
        let last = size.saturating_sub(1);
        self.head = self.head.min(last);
        self.anchor = self.anchor.min(last);
    }

    /// The bytes shown from `start`, at most `out.len()` of them: the disk block
    /// cache overlaid with pending edits. Positions whose block is absent stay 0.
    pub fn shown(&self, start: u64, out: &mut [u8]) {
        out.fill(0);
        if out.is_empty() || self.size == 0 || start >= self.size {
            return;
        }
        let end = (start + out.len() as u64).min(self.size);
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
        for (&offset, &value) in self.edits.range(start..end) {
            out[(offset - start) as usize] = value;
        }
    }

    /// The first block the view of `range` still needs, if any.
    pub fn missing_block(&self, range: Range<u64>) -> Option<u64> {
        if self.size == 0 || range.start >= range.end {
            return None;
        }
        let end = range.end.min(self.size);
        let mut at = range.start;
        while at < end {
            let block = at / BLOCK;
            if !self.blocks.contains_key(&block) {
                return Some(block);
            }
            at = ((block + 1) * BLOCK).min(end);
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

    fn seal(&mut self, changes: Vec<Change>, join: bool) {
        if changes.is_empty() {
            return;
        }
        let added = changes.len();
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
                self.undo_len -= dropped.len();
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(changes) = self.undo.pop_back() else {
            return false;
        };
        self.undo_len = self.undo_len.saturating_sub(changes.len());
        for change in changes.iter().rev() {
            if change.old_on_disk {
                self.edits.remove(&change.at);
            } else {
                self.edits.insert(change.at, change.old);
            }
        }
        self.redo.push_back(changes);
        self.join_typing = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(changes) = self.redo.pop_back() else {
            return false;
        };
        for change in &changes {
            if change.new_on_disk {
                self.edits.remove(&change.at);
            } else {
                self.edits.insert(change.at, change.new);
            }
        }
        self.undo_len += changes.len();
        self.undo.push_back(changes);
        self.join_typing = false;
        true
    }

    /// The cached disk byte at `at`, if its block is loaded.
    fn disk_byte(&self, at: u64) -> Option<u8> {
        self.blocks
            .get(&(at / BLOCK))
            .and_then(|data| data.get((at % BLOCK) as usize))
            .copied()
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
            let Some(disk) = self.disk_byte(cursor) else {
                break;
            };
            let old = self.edits.get(&cursor).copied().unwrap_or(disk);
            let new = match half {
                Nibble::High => (old & 0x0F) | ((digit & 0x0F) << 4),
                Nibble::Low => (old & 0xF0) | (digit & 0x0F),
            };
            if old != new {
                if new == disk {
                    self.edits.remove(&cursor);
                } else {
                    self.edits.insert(cursor, new);
                }
                changes.push(Change {
                    at: cursor,
                    old,
                    new,
                    old_on_disk: old == disk,
                    new_on_disk: new == disk,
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
        self.seal(changes, join);
        self.join_typing = true;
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
            let Some(disk) = self.disk_byte(at) else {
                break;
            };
            let old = self.edits.get(&at).copied().unwrap_or(disk);
            if old != value {
                if value == disk {
                    self.edits.remove(&at);
                } else {
                    self.edits.insert(at, value);
                }
                changes.push(Change {
                    at,
                    old,
                    new: value,
                    old_on_disk: old == disk,
                    new_on_disk: value == disk,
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
        self.seal(changes, join);
        self.join_typing = true;
        written
    }

    /// Overwrites from `at` with `bytes`, one undo batch; values equal to the disk
    /// byte leave no edit. Returns the number of bytes written.
    pub fn overwrite(&mut self, at: u64, bytes: &[u8]) -> u64 {
        let capacity = (self.size.saturating_sub(at)).min(bytes.len() as u64) as usize;
        let mut changes = Vec::with_capacity(capacity);
        let mut done = 0u64;
        {
            let Document { blocks, edits, .. } = self;
            let mut block_id = u64::MAX;
            let mut block: Option<&Vec<u8>> = None;
            for (i, &value) in bytes.iter().take(capacity).enumerate() {
                let cursor = at + i as u64;
                let id = cursor / BLOCK;
                if id != block_id {
                    block_id = id;
                    block = blocks.get(&id);
                }
                let Some(disk) =
                    block.and_then(|data| data.get((cursor % BLOCK) as usize).copied())
                else {
                    break;
                };
                let old = edits.get(&cursor).copied().unwrap_or(disk);
                if old != value {
                    if value == disk {
                        edits.remove(&cursor);
                    } else {
                        edits.insert(cursor, value);
                    }
                    changes.push(Change {
                        at: cursor,
                        old,
                        new: value,
                        old_on_disk: old == disk,
                        new_on_disk: value == disk,
                    });
                }
                done += 1;
            }
        }
        self.seal(changes, false);
        self.join_typing = false;
        done
    }

    /// Clears one nibble to zero, recording a single change.
    pub fn clear_nibble(&mut self, at: u64, nibble: Nibble) -> bool {
        let Some(disk) = self.disk_byte(at) else {
            return false;
        };
        let old = self.edits.get(&at).copied().unwrap_or(disk);
        let new = match nibble {
            Nibble::High => old & 0x0F,
            Nibble::Low => old & 0xF0,
        };
        self.join_typing = false;
        if old == new {
            return true;
        }
        if new == disk {
            self.edits.remove(&at);
        } else {
            self.edits.insert(at, new);
        }
        self.seal(
            vec![Change {
                at,
                old,
                new,
                old_on_disk: old == disk,
                new_on_disk: new == disk,
            }],
            false,
        );
        true
    }

    /// Clears one byte to zero, recording a single change.
    pub fn clear_byte(&mut self, at: u64) -> bool {
        let Some(disk) = self.disk_byte(at) else {
            return false;
        };
        let old = self.edits.get(&at).copied().unwrap_or(disk);
        self.join_typing = false;
        if old == 0 {
            return true;
        }
        if disk == 0 {
            self.edits.remove(&at);
        } else {
            self.edits.insert(at, 0);
        }
        self.seal(
            vec![Change {
                at,
                old,
                new: 0,
                old_on_disk: old == disk,
                new_on_disk: disk == 0,
            }],
            false,
        );
        true
    }

    /// Clears `range` to zero as one undo batch. Returns the bytes cleared.
    pub fn clear_range(&mut self, range: Range<u64>) -> u64 {
        let end = range.end.min(self.size);
        let mut changes = Vec::new();
        let mut done = 0u64;
        {
            let Document { blocks, edits, .. } = self;
            let mut block_id = u64::MAX;
            let mut block: Option<&Vec<u8>> = None;
            for at in range.start..end {
                let id = at / BLOCK;
                if id != block_id {
                    block_id = id;
                    block = blocks.get(&id);
                }
                let Some(disk) = block.and_then(|data| data.get((at % BLOCK) as usize).copied())
                else {
                    break;
                };
                let old = edits.get(&at).copied().unwrap_or(disk);
                done += 1;
                if old == 0 {
                    continue;
                }
                if disk == 0 {
                    edits.remove(&at);
                } else {
                    edits.insert(at, 0);
                }
                changes.push(Change {
                    at,
                    old,
                    new: 0,
                    old_on_disk: old == disk,
                    new_on_disk: disk == 0,
                });
            }
        }
        self.seal(changes, false);
        self.join_typing = false;
        done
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

    /// The pending edits merged into consecutive runs, ascending and disjoint.
    pub fn runs(&self) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for (&at, &value) in &self.edits {
            match runs.last_mut() {
                Some(last) if at == last.offset + last.data.len() as u64 => {
                    last.data.push(value);
                }
                _ => runs.push(Run {
                    offset: at,
                    data: vec![value],
                }),
            }
        }
        runs
    }

    /// Drops the runs that were saved: each edit whose shown value equals the
    /// written value leaves. Edits that changed again while saving stay.
    pub fn mark_saved(&mut self, saved: &[Run]) {
        if saved.is_empty() {
            return;
        }
        self.edits.retain(|&at, &mut value| {
            let index = saved.partition_point(|run| run.offset <= at);
            if index == 0 {
                return true;
            }
            let run = &saved[index - 1];
            let offset = at - run.offset;
            !(offset < run.data.len() as u64 && run.data[offset as usize] == value)
        });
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
        assert_eq!(d.edits.get(&0), Some(&0x12));
        assert_eq!(d.edits.get(&1), Some(&0x34));

        d.undo();
        assert!(d.edits.is_empty());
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
        assert_eq!(d.edits.get(&0), Some(&0x3B));
        d.move_to(0, false);
        d.nibble = Nibble::High;
        d.type_nibbles(&digits("A"));
        assert!(!d.edits.contains_key(&0));
        d.undo();
        assert_eq!(d.edits.get(&0), Some(&0x3B));
        d.undo();
        assert!(!d.edits.contains_key(&0));
    }

    #[test]
    fn consecutive_typing_joins_one_undo_batch_and_moving_breaks_it() {
        let mut d = loaded(vec![0; 8]);
        d.type_nibbles(&digits("1"));
        d.type_nibbles(&digits("2"));
        d.type_bytes(b"Z");
        assert_eq!(d.undo.len(), 1);
        d.undo();
        assert!(d.edits.is_empty());

        d.type_nibbles(&digits("3"));
        d.move_to(4, false);
        d.type_nibbles(&digits("4"));
        assert_eq!(d.undo.len(), 2);
        d.undo();
        assert_eq!(d.edits.get(&4), None);
        assert_eq!(d.edits.get(&2), Some(&0x30));
    }

    #[test]
    fn typing_ascii_writes_bytes_and_advances() {
        let mut d = loaded(vec![0; 4]);
        let done = d.type_bytes(b"hi");
        assert_eq!(done, 2);
        assert_eq!(shown(&d, 0, 4), [b'h', b'i', 0, 0]);
        assert_eq!(d.head, 2);
        d.undo();
        assert!(d.edits.is_empty());
    }

    #[test]
    fn undo_and_redo_restore_the_disk_state_without_the_block_cache() {
        let mut d = loaded(vec![0xAB, 0xCD]);
        d.type_nibbles(&digits("12"));
        d.overwrite(1, &[0x99]);
        d.clear_cache();
        d.undo();
        assert_eq!(d.edits.get(&1), None);
        assert_eq!(d.edits.get(&0), Some(&0x12));
        d.undo();
        assert!(d.edits.is_empty());
        d.redo();
        d.redo();
        assert_eq!(d.edits.get(&0), Some(&0x12));
        assert_eq!(d.edits.get(&1), Some(&0x99));
    }

    #[test]
    fn overwrite_writes_until_the_end_of_the_file() {
        let mut d = loaded(vec![0xFF; 6]);
        let done = d.overwrite(4, &[1, 2, 3, 4]);
        assert_eq!(done, 2);
        assert_eq!(shown(&d, 4, 2), [1, 2]);
        assert_eq!(d.edits.len(), 2);
        // Writing the disk value back leaves no edit.
        d.overwrite(0, &[0xFF]);
        assert!(!d.edits.contains_key(&0));
    }

    #[test]
    fn clear_operations_are_single_undo_batches() {
        let mut d = loaded(vec![0xAB, 0xCD, 0xEF]);
        assert!(d.clear_nibble(0, Nibble::High));
        assert_eq!(shown(&d, 0, 3), [0x0B, 0xCD, 0xEF]);
        assert!(d.clear_byte(1));
        assert_eq!(shown(&d, 0, 3), [0x0B, 0x00, 0xEF]);
        let done = d.clear_range(0..3);
        assert_eq!(done, 3);
        assert_eq!(shown(&d, 0, 3), [0, 0, 0]);
        d.undo();
        assert_eq!(shown(&d, 0, 3), [0x0B, 0x00, 0xEF]);
        d.undo();
        assert_eq!(shown(&d, 0, 3), [0x0B, 0xCD, 0xEF]);
        d.undo();
        assert_eq!(shown(&d, 0, 3), [0xAB, 0xCD, 0xEF]);
        assert!(d.edits.is_empty());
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
    fn reset_clears_edits_history_and_cache_and_clamps_the_cursor() {
        let mut d = loaded(vec![1, 2, 3]);
        d.move_to(2, false);
        d.overwrite(2, &[9]);
        d.reset(2);
        assert!(d.edits.is_empty());
        assert_eq!(d.head, 1);
        assert_eq!(d.anchor, 1);
        assert!(!d.block_cached(0));
        assert!(!d.is_dirty());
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
    fn runs_merge_adjacent_edits_and_mark_saved_drops_written_ones() {
        let mut d = loaded(vec![0u8; 16]);
        d.type_nibbles(&digits("aa"));
        d.overwrite(3, &[0x55]);
        d.move_to(7, false);
        d.nibble = Nibble::Low;
        d.type_nibbles(&digits("9"));
        let runs = d.runs();
        let describe: Vec<(u64, Vec<u8>)> = runs
            .iter()
            .map(|run| (run.offset, run.data.clone()))
            .collect();
        assert_eq!(
            describe,
            [(0, vec![0xAA]), (3, vec![0x55]), (7, vec![0x09])]
        );
        d.mark_saved(&runs[..1]);
        assert!(!d.edits.contains_key(&0));
        assert!(d.edits.contains_key(&3));
        assert!(d.edits.contains_key(&7));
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
        assert!(d.edits.is_empty());
    }

    #[test]
    fn hex_text_formats_upper_case_pairs() {
        assert_eq!(hex_text(&[0x0a, 0xff, 0x00]), "0A FF 00");
        assert_eq!(hex_text(&[]), "");
    }
}
