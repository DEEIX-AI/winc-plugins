//! The Winc session: page lifecycle, canvas frames, ranged reads and patched saves.

use crate::model::{self, Column, Document, Nibble, ROW, Run, ascii, hex_text};
use crate::render::{Colors, Frame, Layout, Scene, blank, draw};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use winc_plugin::{Call, Cancel, Fault, Handler, Host, Reply, RpcError, wire};

pub const PAGE: &str = "hex";
/// The canvas node's id within the page.
pub const NODE: &str = "view";

/// The host's conflict error code (`winc/readFile` and `winc/writeFile`).
const CONFLICT: i32 = -32011;
/// Raw bytes per chunk of a whole-file `winc/writeFile` stream (`MAX_CHUNK`).
const WRITE_CHUNK: usize = 512 << 10;
/// Headroom kept below the request body limit for the file fields and token.
const BODY_MARGIN: usize = 32 << 10;
/// The fallback request body limit when the host advertises none.
const DEFAULT_BODY_LIMIT: usize = 1 << 20;
/// The fallback file size a whole-file chunked write supports (16 MiB).
const DEFAULT_INLINE_FILE: u64 = 16 << 20;
/// The paste bytes the canvas accepts (`capabilities.canvas.limits.pasteBytes`).
const PASTE_BYTES: usize = 512 << 10;
/// The largest selection copied when the frame travels in its own staging file.
const COPY_BYTES: u64 = 256 << 10;
/// The largest selection copied when the frame shares the reply with the clipboard.
const INLINE_COPY_BYTES: u64 = 32 << 10;
/// Reply bytes reserved for the clipboard when the frame is inline.
const INLINE_CLIPBOARD_RESERVE: usize = 128 << 10;
/// Reply bytes reserved for the JSON framing around a frame.
const REPLY_OVERHEAD: usize = 8 << 10;
/// Font size when the host sends none.
const FONT_SIZE: f32 = 13.0;
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_INTERVAL: Duration = Duration::from_millis(200);

pub fn fault_key(fault: Fault) -> &'static str {
    match fault {
        Fault::Method => "unsupported",
        Fault::Invalid => "invalid",
        Fault::Readonly => "readonly",
        Fault::Limit => "limit",
        Fault::Stale => "conflictError",
        Fault::Busy => "busy",
        Fault::Target => "location",
        Fault::Failed => "failed",
        Fault::Cancelled => "cancelled",
    }
}

fn invalid() -> RpcError {
    Fault::Invalid.into()
}

fn stale() -> RpcError {
    Fault::Stale.into()
}

fn require(condition: bool) -> Result<(), RpcError> {
    if condition { Ok(()) } else { Err(invalid()) }
}

fn number(value: &Value) -> Result<u64, RpcError> {
    value.as_u64().ok_or_else(invalid)
}

/// The theme colours and font settings of the editor.
#[derive(Clone, Debug)]
struct Look {
    colors: Colors,
    font_size: f32,
    /// The host's line height in logical pixels, when it sent a usable one.
    line_height: Option<f32>,
    family: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            colors: Colors::default(),
            font_size: FONT_SIZE,
            line_height: None,
            family: None,
        }
    }
}

impl Look {
    fn parse(value: &Value) -> Self {
        let colors = Colors::from_appearance(&value["colors"]);
        let size = value["font"]["size"].as_f64().unwrap_or_default();
        let font_size = if (8.0..=72.0).contains(&size) {
            size as f32
        } else {
            FONT_SIZE
        };
        let line_height = value["font"]["lineHeight"]
            .as_f64()
            .filter(|h| h.is_finite())
            .map(|h| h as f32)
            .filter(|h| (font_size * 0.5..=font_size * 4.0).contains(h));
        let family = value["font"]["family"]
            .as_str()
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(str::to_owned);
        Self {
            colors,
            font_size,
            line_height,
            family,
        }
    }
}

/// The file location fields of a page message: `{path?, remote?}`.
fn location(params: &Value) -> Value {
    let mut file = json!({});
    if let Some(path) = params.get("path") {
        file["path"] = path.clone();
    }
    if let Some(remote) = params.get("remote") {
        file["remote"] = remote.clone();
    }
    file
}

/// One open file page.
struct Mount {
    /// The file location as the host addressed it: `{path?, remote?}`.
    file: Value,
    doc: Document,
    /// First row scrolled into view.
    line: u64,
    /// The file length on disk at the version this document is based on.
    disk: Option<u64>,
    /// Whether the canvas node holds keyboard focus. Winc grants it on the
    /// first press and reports changes through `winc/focused`.
    focused: bool,
    /// When the file was last probed for external changes.
    probed: Option<Instant>,
    /// The version reported through `winc/setDirty`.
    version: u64,
    /// The dirty flag of the last `winc/setDirty`.
    reported_dirty: bool,
    /// Whether the current dirty flag has been reported at all.
    reported: bool,
}

struct Snapshot {
    data: Vec<u8>,
    missing: Vec<u8>,
    size: u64,
    selection: Range<u64>,
    head: u64,
    nibble: Nibble,
    column: Column,
    line: u64,
    focused: bool,
    report: Option<(u64, bool)>,
}

#[derive(Default)]
struct State {
    look: Arc<Look>,
    mounts: HashMap<u64, Mount>,
}

/// The plugin: one mutex over the whole state.
#[derive(Default)]
pub struct Plugin {
    state: Mutex<State>,
}

/// Sends the `winc/setDirty` state of a page.
fn report_dirty(host: &Host, tab: u64, version: u64, dirty: bool) {
    host.notify(
        "winc/setDirty",
        json!({"page": PAGE, "tab": tab, "version": version, "dirty": dirty}),
    );
}

/// Scales `width` × `height` down proportionally so the RGBA pixels fit `budget`
/// bytes. Returns the new size and the linear factor.
fn shrink_frame(width: u32, height: u32, budget: usize) -> (u32, u32, f32) {
    let pixels = u64::from(width) * u64::from(height);
    if pixels.saturating_mul(4) <= budget as u64 {
        return (width, height, 1.0);
    }
    let budget = budget.max(4) as f64;
    let factor = (budget / (pixels as f64 * 4.0)).sqrt().clamp(0.0, 1.0);
    let max_pixels = ((budget as u64) / 4).max(1);
    let mut w = ((f64::from(width) * factor).floor() as u32).max(1);
    let mut h = ((f64::from(height) * factor).floor() as u32).max(1);
    if u64::from(w) * u64::from(h) > max_pixels {
        h = (max_pixels / u64::from(w)).max(1) as u32;
        if u64::from(w) * u64::from(h) > max_pixels {
            w = (max_pixels / u64::from(h)).max(1) as u32;
        }
    }
    let factor = (f64::from(w) / f64::from(width)).min(f64::from(h) / f64::from(height)) as f32;
    (w, h, factor)
}

/// How a save delivers its edits to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveMode {
    /// One `winc/writeFile` request with the `edits` patch array.
    Patch,
    /// A whole-file stream in `winc/writeFile` chunks.
    Chunks,
    /// Neither path can carry the change set.
    TooLarge,
}

/// Chooses the save path. `body` is the JSON size of the patch request.
fn save_mode(body: usize, size: u64, body_limit: usize, inline_file: u64) -> SaveMode {
    if body <= body_limit.saturating_sub(BODY_MARGIN) {
        SaveMode::Patch
    } else if size <= inline_file {
        SaveMode::Chunks
    } else {
        SaveMode::TooLarge
    }
}

/// The disk blocks a content range spans, at most.
fn blocks_spanned(range: &Range<u64>) -> u64 {
    if range.start >= range.end {
        return 0;
    }
    (range.end - 1) / model::BLOCK - range.start / model::BLOCK + 1
}

/// The byte length of the JSON array `patch_edits` would produce.
fn patch_body_len(runs: &[Run]) -> usize {
    if runs.is_empty() {
        return 2;
    }
    let mut len = 2 + runs.len() - 1;
    for run in runs {
        let base64 = run.data.len().div_ceil(3) * 4;
        len += 33 + base64 + decimal_digits(run.length) + decimal_digits(run.offset);
    }
    len
}

fn decimal_digits(value: u64) -> usize {
    let mut digits = 1;
    let mut value = value;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// The `edits` array of a patch: patches ascending and disjoint, offsets
/// referring to the file before the save. `length` 0 inserts, empty data
/// deletes.
fn patch_edits(runs: &[Run]) -> Vec<Value> {
    runs.iter()
        .map(|run| {
            json!({
                "offset": run.offset,
                "length": run.length,
                "base64": wire::encode(&run.data),
            })
        })
        .collect()
}

/// The clipboard text of a selection: printable ASCII stays text in the ASCII
/// column, everything else is space-separated hex so no byte is lost.
fn clipboard_text(bytes: &[u8], column: Column) -> String {
    let printable = bytes.iter().all(|&b| ascii(b).is_some());
    if column == Column::Ascii && printable {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        hex_text(bytes)
    }
}

impl Plugin {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads `length` bytes at `offset` from the host. Returns the bytes, the
    /// file length the host saw, and whether the file changed since the page's
    /// earlier reads. Tagged with `tab` so the host tracks this page's disk
    /// version and refuses reads whose basis changed under a dirty page.
    fn read_range(
        &self,
        host: &Host,
        tab: u64,
        file: &Value,
        offset: u64,
        length: u64,
        cancel: &Cancel,
    ) -> Result<(Vec<u8>, u64, bool), RpcError> {
        let mut params = file.clone();
        params["tab"] = json!(tab);
        params["range"] = json!(true);
        params["offset"] = json!(offset);
        params["length"] = json!(length);
        let reply = host.request("winc/readFile", params, READ_TIMEOUT, cancel)?;
        let data =
            wire::decode(reply["base64"].as_str().ok_or_else(invalid)?).ok_or_else(invalid)?;
        let disk = number(&reply["length"]).unwrap_or(offset + data.len() as u64);
        Ok((data, disk, reply["changed"] == json!(true)))
    }

    /// Adopts the file as it is on disk now: drops edits, history and cached
    /// blocks, and tells the user when unsaved edits were lost.
    fn adopt(&self, host: &Host, tab: u64, mount: &mut Mount, length: u64) {
        let lost = mount.doc.is_dirty();
        mount.doc.reset(length);
        mount.disk = Some(length);
        let last_row = length.div_ceil(ROW).saturating_sub(1);
        mount.line = mount.line.min(last_row);
        if lost {
            host.notify(
                "winc/notify",
                json!({"message": host.tr("externalChange"), "level": "error"}),
            );
        }
        mount.version += 1;
        mount.reported_dirty = false;
        mount.reported = false;
        mount.probed = Some(Instant::now());
        report_dirty(host, tab, mount.version, false);
    }

    /// The host refused a read because the file changed under a dirty page:
    /// drop the edits, make the page clean so the host may rebase, and read the
    /// new file length.
    fn reconcile(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        let lost = mount.doc.is_dirty();
        mount.doc.reset(0);
        mount.disk = None;
        if lost {
            host.notify(
                "winc/notify",
                json!({"message": host.tr("externalChange"), "level": "error"}),
            );
        }
        mount.version += 1;
        mount.reported_dirty = false;
        mount.reported = false;
        report_dirty(host, tab, mount.version, false);
        let file = mount.file.clone();
        let (_, length, _) = self.read_range(host, tab, &file, 0, 1, cancel)?;
        mount.disk = Some(length);
        mount.doc.reset(length);
        let last_row = length.div_ceil(ROW).saturating_sub(1);
        mount.line = mount.line.min(last_row);
        mount.probed = Some(Instant::now());
        Ok(())
    }

    /// Loads disk block `block` into the cache, adopting external changes.
    fn load_block(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        block: u64,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        let offset = block * model::BLOCK;
        if offset >= mount.doc.disk_size {
            return Ok(());
        }
        let length = model::BLOCK.min(mount.doc.disk_size - offset);
        let reply = self.read_range(host, tab, &mount.file, offset, length, cancel);
        let (data, disk, changed) = match reply {
            Ok(reply) => reply,
            Err(e) if e.code() == CONFLICT => {
                self.reconcile(host, tab, mount, cancel)?;
                let offset = block * model::BLOCK;
                if offset >= mount.doc.disk_size {
                    return Ok(());
                }
                let length = model::BLOCK.min(mount.doc.disk_size - offset);
                let (data, disk, changed) =
                    self.read_range(host, tab, &mount.file, offset, length, cancel)?;
                if changed {
                    self.adopt(host, tab, mount, disk);
                    return Ok(());
                }
                mount.disk = Some(disk);
                mount.doc.store_block(block, data);
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        if changed {
            self.adopt(host, tab, mount, disk);
            return Ok(());
        }
        mount.disk = Some(disk);
        mount.doc.store_block(block, data);
        Ok(())
    }

    /// Loads every disk block the content range `range` needs.
    fn ensure_loaded(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        range: Range<u64>,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        let mut loads = 0usize;
        loop {
            let Some(block) = mount.doc.missing_block(range.clone()) else {
                return Ok(());
            };
            if loads >= model::KEPT {
                return Err(Fault::Limit.into());
            }
            self.load_block(host, tab, mount, block, cancel)?;
            loads += 1;
            cancel.check()?;
        }
    }

    /// Loads every block the view of `rows` starting at `mount.line` needs.
    fn load_visible(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        rows: u64,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        let first = mount.line * ROW;
        let end = (first + rows * ROW).min(mount.doc.size);
        self.ensure_loaded(host, tab, mount, first..end, cancel)
    }

    /// Reads `range` with edits overlaid, loading absent blocks.
    fn read_bytes(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        range: Range<u64>,
        cancel: &Cancel,
    ) -> Result<Vec<u8>, RpcError> {
        self.ensure_loaded(host, tab, mount, range.clone(), cancel)?;
        let end = range.end.min(mount.doc.size);
        let mut out = vec![0u8; end.saturating_sub(range.start) as usize];
        mount.doc.shown(range.start, &mut out);
        Ok(out)
    }

    /// Probes the file version with a one-byte read. Returns `true` when the
    /// document was reset because the file changed on disk.
    fn probe(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        cancel: &Cancel,
    ) -> Result<bool, RpcError> {
        if mount.disk.is_none() {
            return Ok(false);
        }
        if mount.probed.is_some_and(|at| at.elapsed() < PROBE_INTERVAL) {
            return Ok(false);
        }
        mount.probed = Some(Instant::now());
        let file = mount.file.clone();
        match self.read_range(host, tab, &file, 0, 1, cancel) {
            Ok((_, length, changed)) => {
                if changed {
                    self.adopt(host, tab, mount, length);
                    return Ok(true);
                }
                if mount.disk != Some(length) {
                    self.adopt(host, tab, mount, length);
                    return Ok(true);
                }
                Ok(false)
            }
            Err(e) if e.code() == CONFLICT => {
                self.reconcile(host, tab, mount, cancel)?;
                Ok(true)
            }
            Err(e) => Err(e),
        }
    }

    /// Types `text` at the cursor: nibble digits in the hex column, printable
    /// characters in the ASCII column; a multi-byte selection is overwritten.
    fn type_text(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        text: &str,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        if mount.doc.size == 0 {
            return Ok(());
        }
        let column = mount.doc.column;
        let range = mount.doc.selection();
        let selection = range.end - range.start;
        match column {
            Column::Hex => {
                let digits: Vec<u8> = text
                    .bytes()
                    .filter_map(|b| char::from(b).to_digit(16).map(|d| d as u8))
                    .collect();
                if digits.is_empty() {
                    return Ok(());
                }
                if selection > 1 {
                    if digits.len() == 1 {
                        let at = range.start;
                        self.ensure_loaded(host, tab, mount, at..at + 1, cancel)?;
                        mount.doc.move_to(at, false);
                        mount.doc.nibble = Nibble::High;
                        mount.doc.type_nibbles(&digits);
                        return Ok(());
                    }
                    let bytes: Vec<u8> = digits
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| (pair[0] << 4) | pair[1])
                        .collect();
                    if bytes.is_empty() {
                        return Ok(());
                    }
                    let written = selection.min(bytes.len() as u64);
                    self.ensure_loaded(
                        host,
                        tab,
                        mount,
                        range.start..range.start + written,
                        cancel,
                    )?;
                    let done = mount.doc.overwrite(range.start, &bytes[..written as usize]);
                    if done > 0 {
                        mount.doc.move_to(range.start + done - 1, false);
                        mount.doc.nibble = Nibble::High;
                    }
                } else {
                    let at = mount.doc.head;
                    self.ensure_loaded(host, tab, mount, at..at + 1, cancel)?;
                    mount.doc.type_nibbles(&digits);
                }
            }
            Column::Ascii => {
                let bytes: Vec<u8> = text.bytes().filter(|&b| ascii(b).is_some()).collect();
                if bytes.is_empty() {
                    return Ok(());
                }
                if selection > 1 {
                    let written = selection.min(bytes.len() as u64);
                    self.ensure_loaded(
                        host,
                        tab,
                        mount,
                        range.start..range.start + written,
                        cancel,
                    )?;
                    let done = mount.doc.overwrite(range.start, &bytes[..written as usize]);
                    if done > 0 {
                        mount.doc.move_to(range.start + done - 1, false);
                    }
                } else {
                    let at = mount.doc.head;
                    self.ensure_loaded(host, tab, mount, at..at + 1, cancel)?;
                    mount.doc.type_bytes(&bytes);
                }
            }
        }
        Ok(())
    }

    /// One key event of the canvas.
    fn key(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        event: &Value,
        rows: u64,
        cancel: &Cancel,
    ) -> Result<(), RpcError> {
        let key = event["key"].as_str().unwrap_or_default();
        let modifiers = event["modifiers"].as_array();
        let shift = modifiers.is_some_and(|m| m.iter().any(|v| v == "shift"));
        let command = modifiers.is_some_and(|m| {
            m.iter()
                .any(|v| matches!(v.as_str(), Some("ctrl" | "meta" | "alt")))
        });
        let extend = shift;
        let last = mount.doc.size.saturating_sub(1);
        let page = rows.max(1) * ROW;
        match key {
            "ArrowLeft" if mount.doc.column == Column::Hex => mount.doc.step_nibble(false, extend),
            "ArrowRight" if mount.doc.column == Column::Hex => mount.doc.step_nibble(true, extend),
            "ArrowLeft" => mount.doc.move_to(mount.doc.head.saturating_sub(1), extend),
            "ArrowRight" => mount.doc.move_to((mount.doc.head + 1).min(last), extend),
            "ArrowUp" => mount
                .doc
                .move_to(mount.doc.head.saturating_sub(ROW), extend),
            "ArrowDown" => mount.doc.move_to((mount.doc.head + ROW).min(last), extend),
            "PageUp" => mount
                .doc
                .move_to(mount.doc.head.saturating_sub(page), extend),
            "PageDown" => mount.doc.move_to((mount.doc.head + page).min(last), extend),
            "Home" => mount
                .doc
                .move_to(mount.doc.head - mount.doc.head % ROW, extend),
            "End" => mount.doc.move_to(
                (mount.doc.head - mount.doc.head % ROW + ROW - 1).min(last),
                extend,
            ),
            "Insert" => {
                if !command {
                    let at = mount.doc.head;
                    if mount.doc.insert(at, &[0]) {
                        mount.doc.move_to(at, false);
                        mount.doc.nibble = Nibble::High;
                    }
                }
            }
            "Backspace" | "Delete" if !command => {
                let backspace = key == "Backspace";
                let range = mount.doc.selection();
                if range.end - range.start > 1 {
                    if blocks_spanned(&range) > model::KEPT as u64 {
                        host.notify(
                            "winc/notify",
                            json!({"message": host.tr("deleteLarge"), "level": "error"}),
                        );
                        return Ok(());
                    }
                    let start = range.start;
                    self.ensure_loaded(host, tab, mount, range.clone(), cancel)?;
                    if mount.doc.delete(range) {
                        mount.doc.move_to(start, false);
                    }
                } else if mount.doc.size > 0 {
                    let head = mount.doc.head;
                    if backspace {
                        if head > 0 {
                            self.ensure_loaded(host, tab, mount, head - 1..head, cancel)?;
                            if mount.doc.delete(head - 1..head) {
                                mount.doc.move_to(head - 1, false);
                            }
                        }
                    } else {
                        self.ensure_loaded(host, tab, mount, head..head + 1, cancel)?;
                        if mount.doc.delete(head..head + 1) {
                            mount.doc.move_to(mount.doc.head, false);
                        }
                    }
                }
            }
            "Backspace" | "Delete" => {
                if mount.doc.size == 0 {
                    return Ok(());
                }
                let backspace = key == "Backspace";
                match mount.doc.column {
                    Column::Hex => {
                        let head = mount.doc.head;
                        let nibble = mount.doc.nibble;
                        let target = match (backspace, nibble) {
                            (true, Nibble::Low) => Some((head, Nibble::Low)),
                            (true, Nibble::High) if head > 0 => Some((head - 1, Nibble::Low)),
                            (true, _) => None,
                            (false, nibble) => Some((head, nibble)),
                        };
                        if let Some((at, nibble)) = target {
                            self.ensure_loaded(host, tab, mount, at..at + 1, cancel)?;
                            if mount.doc.clear_nibble(at, nibble) {
                                if backspace {
                                    mount.doc.move_to(at, false);
                                    mount.doc.nibble = nibble;
                                } else {
                                    mount.doc.step_nibble(true, false);
                                }
                            }
                        }
                    }
                    Column::Ascii => {
                        let head = mount.doc.head;
                        let at = if backspace && head > 0 {
                            head - 1
                        } else {
                            head
                        };
                        self.ensure_loaded(host, tab, mount, at..at + 1, cancel)?;
                        if mount.doc.clear_byte(at) {
                            if backspace {
                                mount.doc.move_to(at, false);
                            } else {
                                mount.doc.move_to((at + 1).min(last), false);
                            }
                        }
                    }
                }
            }
            "Space" => {
                if !command {
                    self.type_text(host, tab, mount, " ", cancel)?;
                }
            }
            _ if !command && key.chars().count() == 1 => {
                self.type_text(host, tab, mount, key, cancel)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// One edit command. Returns the clipboard text for copy and cut.
    fn edit(
        &self,
        host: &Host,
        tab: u64,
        mount: &mut Mount,
        event: &Value,
        copy_cap: u64,
        cancel: &Cancel,
    ) -> Result<Option<String>, RpcError> {
        let command = event["command"].as_str().unwrap_or_default();
        match command {
            "copy" | "cut" => {
                let range = mount.doc.selection();
                let len = range.end - range.start;
                if len == 0 {
                    return Ok(Some(String::new()));
                }
                if len > copy_cap {
                    host.notify(
                        "winc/notify",
                        json!({"message": host.tr("selectionLarge"), "level": "error"}),
                    );
                    return Ok(None);
                }
                let bytes = self.read_bytes(host, tab, mount, range.clone(), cancel)?;
                let text = clipboard_text(&bytes, mount.doc.column);
                if command == "cut" && mount.doc.delete(range.clone()) {
                    mount.doc.move_to(range.start, false);
                }
                Ok(Some(text))
            }
            "paste" => {
                let text = event["text"].as_str().unwrap_or_default();
                require(!text.is_empty() && text.len() <= PASTE_BYTES)?;
                let range = mount.doc.selection();
                let selection = range.end - range.start;
                let cap = if selection > 1 {
                    selection
                } else {
                    mount.doc.size.saturating_sub(range.start)
                }
                .min(model::EDIT_LIMIT);
                let Some(bytes) = Document::parse_paste(text, mount.doc.column, cap) else {
                    host.notify(
                        "winc/notify",
                        json!({"message": host.tr("pasteUnparsed"), "level": "error"}),
                    );
                    return Ok(None);
                };
                if selection > 1 {
                    let written = selection.min(bytes.len() as u64);
                    self.ensure_loaded(
                        host,
                        tab,
                        mount,
                        range.start..range.start + written,
                        cancel,
                    )?;
                    let done = mount.doc.overwrite(range.start, &bytes[..written as usize]);
                    if done > 0 {
                        mount.doc.move_to(range.start + done - 1, false);
                    }
                } else {
                    let end = range.start + bytes.len() as u64;
                    self.ensure_loaded(host, tab, mount, range.start..end, cancel)?;
                    let done = mount.doc.overwrite(range.start, &bytes);
                    if done > 0 {
                        mount.doc.move_to(range.start + done, false);
                    }
                }
                Ok(None)
            }
            "selectAll" => {
                mount.doc.select_all();
                Ok(None)
            }
            "undo" => {
                mount.doc.undo();
                Ok(None)
            }
            "redo" => {
                mount.doc.redo();
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Draws one `winc/canvasFrame` reply.
    fn frame(&self, host: &Host, tab: u64, params: &Value, cancel: &Cancel) -> Reply {
        let (width, height) = (number(&params["width"])?, number(&params["height"])?);
        require((1..=8192).contains(&width) && (1..=8192).contains(&height))?;
        // `rgbaFile` carries the picture through a staging file the host leases,
        // so the reply stays small whatever the picture size. `rgbaBase64` puts
        // the picture into the reply, which the host caps at 1 MiB: shrink the
        // picture proportionally, leaving room for clipboard text of a copy or cut.
        let format = params["format"].as_str().unwrap_or_default();
        let lease = match format {
            "rgbaFile" => Some(winc_plugin::Lease::parse(&params["target"])?),
            "rgbaBase64" => None,
            _ => return Err(invalid()),
        };
        let scale = params["scale"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(1.0) as f32;
        let events: &[Value] = params["events"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let copying = events
            .iter()
            .any(|event| matches!(event["command"].as_str(), Some("copy" | "cut")));
        let reply_limit = host.init().reply_limit();
        let (mut width, mut height, mut draw_scale) = (width as u32, height as u32, scale);
        if lease.is_none() {
            let reserve = if copying { INLINE_CLIPBOARD_RESERVE } else { 0 };
            let budget = reply_limit.saturating_sub(reserve + REPLY_OVERHEAD) * 3 / 4;
            let (w, h, factor) = shrink_frame(width, height, budget);
            width = w;
            height = h;
            draw_scale *= factor;
        }
        let copy_cap = if lease.is_none() {
            INLINE_COPY_BYTES
        } else {
            COPY_BYTES.min((reply_limit.saturating_sub(REPLY_OVERHEAD) / 3) as u64)
        };

        let look = self.lock().look.clone();
        let font = crate::font::font_at(look.family.as_deref(), look.font_size * draw_scale)
            .ok_or_else(|| RpcError::new(Fault::Failed.code(), "font"))?;
        let line_height = look
            .line_height
            .map(|lh| lh * draw_scale)
            .unwrap_or(font.line_height);
        let (snapshot, clipboard) = {
            let mut state = self.lock();
            let Some(mount) = state.mounts.get_mut(&tab) else {
                return Err(stale());
            };
            // The first frame sizes the document from the disk.
            if mount.disk.is_none() {
                let file = mount.file.clone();
                match self.read_range(host, tab, &file, 0, 1, cancel) {
                    Ok((_, length, _)) => {
                        mount.disk = Some(length);
                        mount.doc.reset(length);
                        mount.line = 0;
                        mount.probed = Some(Instant::now());
                    }
                    Err(e) if e.code() == CONFLICT => self.reconcile(host, tab, mount, cancel)?,
                    Err(e) => return Err(e),
                }
            } else {
                self.probe(host, tab, mount, cancel)?;
            }
            let fit = |size: u64| {
                Layout::fit(
                    width,
                    height,
                    font.cell,
                    line_height,
                    font.ascender,
                    crate::render::offset_digits(size),
                )
            };
            let mut layout = fit(mount.doc.size);
            let mut layout_size = mount.doc.size;
            let mut clipboard: Option<String> = None;
            let mut follow = false;
            for event in events {
                if mount.doc.size != layout_size {
                    layout_size = mount.doc.size;
                    layout = fit(layout_size);
                }
                let before = (mount.doc.head, mount.doc.size);
                match event["type"].as_str().unwrap_or_default() {
                    "down" => {
                        mount.focused = true;
                        // Event positions are logical pixels; the layout is in
                        // picture pixels.
                        let (x, y) = (
                            event["x"].as_f64().unwrap_or(0.0) as f32 * draw_scale,
                            event["y"].as_f64().unwrap_or(0.0) as f32 * draw_scale,
                        );
                        let line = mount.line;
                        let size = mount.doc.size;
                        if let Some((at, column)) = layout.byte_at(x, y, line, size) {
                            mount.doc.column = column;
                            mount.doc.move_to(at, false);
                            if column == Column::Hex {
                                mount.doc.nibble = layout.nibble_at(x, at);
                            }
                        }
                    }
                    "move" if event["buttons"].as_array().is_some_and(|b| !b.is_empty()) => {
                        let (x, y) = (
                            event["x"].as_f64().unwrap_or(0.0) as f32 * draw_scale,
                            event["y"].as_f64().unwrap_or(0.0) as f32 * draw_scale,
                        );
                        let line = mount.line;
                        let size = mount.doc.size;
                        if let Some((at, _)) = layout.byte_at(x, y, line, size) {
                            mount.doc.move_to(at, true);
                        }
                    }
                    "wheel" => {
                        let dy = event["dy"].as_f64().unwrap_or(0.0);
                        let shift = event["modifiers"]
                            .as_array()
                            .is_some_and(|m| m.iter().any(|v| v == "shift"));
                        if !shift {
                            let last = mount.doc.size.div_ceil(ROW).saturating_sub(1);
                            let delta = (dy / 40.0).round() as i64;
                            mount.line = (mount.line as i64 + delta).clamp(0, last as i64) as u64;
                        }
                    }
                    "pinch" => {}
                    "key" => self.key(host, tab, mount, event, layout.rows(), cancel)?,
                    "edit" => {
                        clipboard = self.edit(host, tab, mount, event, copy_cap, cancel)?;
                    }
                    "cancel" => {}
                    _ => {}
                }
                if (mount.doc.head, mount.doc.size) != before {
                    follow = true;
                }
                cancel.check()?;
            }
            let rows = layout.rows().max(1);
            if follow {
                let row = mount.doc.head / ROW;
                if row < mount.line {
                    mount.line = row;
                } else if row >= mount.line + rows {
                    mount.line = row + 1 - rows;
                }
            }
            let last_row = mount.doc.size.div_ceil(ROW).saturating_sub(1);
            mount.line = mount.line.min(last_row);
            self.load_visible(host, tab, mount, rows, cancel)?;
            let last_row = mount.doc.size.div_ceil(ROW).saturating_sub(1);
            mount.line = mount.line.min(last_row);

            let first = mount.line * ROW;
            let visible = rows.min(last_row.saturating_sub(mount.line) + 1).max(1);
            let mut data = vec![0u8; (visible * ROW) as usize];
            mount.doc.shown(first, &mut data);
            let mut missing = vec![0u8; data.len()];
            mount.doc.missing(first, &mut missing);
            let dirty = mount.doc.is_dirty();
            let report = if !mount.reported || dirty != mount.reported_dirty {
                mount.version += 1;
                mount.reported = true;
                mount.reported_dirty = dirty;
                Some((mount.version, dirty))
            } else {
                None
            };
            (
                Snapshot {
                    data,
                    missing,
                    size: mount.doc.size,
                    selection: mount.doc.selection(),
                    head: mount.doc.head,
                    nibble: mount.doc.nibble,
                    column: mount.doc.column,
                    line: mount.line,
                    focused: mount.focused,
                    report,
                },
                clipboard,
            )
        };
        if let Some((version, dirty)) = snapshot.report {
            report_dirty(host, tab, version, dirty);
        }
        let scene = Scene {
            rows: &snapshot.data,
            size: snapshot.size,
            selection: snapshot.selection,
            head: snapshot.head,
            nibble: snapshot.nibble,
            colors: look.colors.clone(),
            column: snapshot.column,
            line: snapshot.line,
            missing: &snapshot.missing,
            focused: snapshot.focused,
        };
        let mut rgba = blank(width, height, look.colors.background);
        let mut frame = Frame {
            rgba: &mut rgba,
            width,
            height,
        };
        draw(&mut frame, &scene, &font, line_height);
        let mut result = match lease {
            Some(lease) => {
                // The staging file the host leased: write the pixels in place
                // and answer with the token and byte count only.
                let written = lease.write_all(&rgba, &[], false, cancel)?;
                require(written == rgba.len() as u64)?;
                json!({"token": lease.token, "bytes": written, "width": width, "height": height})
            }
            None => json!({"data": wire::encode(&rgba), "width": width, "height": height}),
        };
        if let Some(text) = &clipboard {
            result["clipboard"] = json!(text);
        }
        Ok(result)
    }

    /// Saves through `winc/writeFile`. All edits go in one `edits` patch when
    /// they fit the request body limit; larger change sets stream the whole
    /// file in chunks when the file is within the host's inline limit.
    fn save(&self, host: &Host, params: &Value, cancel: &Cancel) -> Reply {
        require(params["page"] == json!(PAGE))?;
        let tab = number(&params["tab"])?;
        let token = params["saveToken"]
            .as_str()
            .filter(|t| (1..=64).contains(&t.len()))
            .ok_or_else(invalid)?
            .to_owned();
        let file = location(params);
        require(file["path"].is_string() || file["remote"].is_object())?;
        let limits = host.init().capabilities()["limits"].clone();
        let body_limit = limits["messageOther"]
            .as_u64()
            .map_or(DEFAULT_BODY_LIMIT, |n| n as usize);
        let inline_file = limits["inlineFileBytes"]
            .as_u64()
            .or_else(|| limits["documentBytes"].as_u64())
            .unwrap_or(DEFAULT_INLINE_FILE);

        let mut state = self.lock();
        let Some(mount) = state.mounts.get_mut(&tab) else {
            return Err(stale());
        };
        let runs = mount.doc.runs();
        let size = mount.doc.size;
        let file_body = serde_json::to_string(&file)
            .map(|text| text.len())
            .unwrap_or(0);
        let body = patch_body_len(&runs) + file_body + token.len() + 128;
        let mode = save_mode(body, size, body_limit, inline_file);
        match mode {
            SaveMode::Patch => {
                let mut write = file.clone();
                write["saveToken"] = json!(token);
                write["edits"] = Value::Array(patch_edits(&runs));
                let reply = host.request("winc/writeFile", write, WRITE_TIMEOUT, cancel);
                match reply {
                    Ok(_) => {}
                    Err(e) if e.code() == CONFLICT => {
                        self.abandon(host, tab, mount);
                        return Err(stale());
                    }
                    Err(e) => return Err(e),
                }
            }
            SaveMode::Chunks => {
                let mut offset = 0u64;
                loop {
                    let end = (offset + WRITE_CHUNK as u64).min(size);
                    let bytes = self.read_bytes(host, tab, mount, offset..end, cancel)?;
                    require(bytes.len() as u64 == end - offset)?;
                    let mut write = file.clone();
                    write["saveToken"] = json!(token);
                    write["offset"] = json!(offset);
                    write["length"] = json!(size);
                    write["base64"] = json!(wire::encode(&bytes));
                    let reply = host.request("winc/writeFile", write, WRITE_TIMEOUT, cancel);
                    match reply {
                        Ok(_) => {}
                        Err(e) if e.code() == CONFLICT => {
                            self.abandon(host, tab, mount);
                            return Err(stale());
                        }
                        Err(e) => return Err(e),
                    }
                    offset = end;
                    if offset >= size {
                        break;
                    }
                    cancel.check()?;
                }
            }
            SaveMode::TooLarge => {
                return Err(RpcError::new(Fault::Limit.code(), "saveTooLarge"));
            }
        }
        mount.doc.rebase();
        mount.disk = Some(mount.doc.size);
        mount.file = file;
        mount.reported = false;
        Ok(json!(true))
    }

    /// Drops the edits after a failed write because the file changed on disk.
    fn abandon(&self, host: &Host, tab: u64, mount: &mut Mount) {
        let lost = mount.doc.is_dirty();
        mount.doc.reset(0);
        mount.disk = None;
        mount.line = 0;
        mount.probed = None;
        if lost {
            host.notify(
                "winc/notify",
                json!({"message": host.tr("externalChange"), "level": "error"}),
            );
        }
        mount.version += 1;
        mount.reported_dirty = false;
        mount.reported = false;
        report_dirty(host, tab, mount.version, false);
    }
}

impl Handler for Plugin {
    fn notify(&self, host: &Host, method: &str, params: Value) {
        let mut state = self.lock();
        match method {
            "winc/initialize" => {
                state.look = Arc::new(Look::parse(&params["appearance"]));
            }
            "winc/appearanceChanged" => {
                state.look = Arc::new(Look::parse(&params));
            }
            "winc/pageOpened" => {
                let Ok(tab) = number(&params["tab"]) else {
                    return;
                };
                if params["page"].as_str() != Some(PAGE) || state.mounts.contains_key(&tab) {
                    return;
                }
                state.mounts.insert(
                    tab,
                    Mount {
                        file: location(&params),
                        doc: Document::new(0),
                        line: 0,
                        disk: None,
                        focused: false,
                        probed: None,
                        version: 0,
                        reported_dirty: false,
                        reported: false,
                    },
                );
                drop(state);
                // The canvas node only exists once the page has rendered.
                host.notify(
                    "winc/render",
                    json!({
                        "page": PAGE,
                        "tab": tab,
                        "nodes": [{
                            "type": "canvas",
                            "id": NODE,
                            "version": 1,
                            "formats": ["rgbaFile", "rgbaBase64"],
                            "edit": true,
                        }],
                    }),
                );
            }
            "winc/pageClosed" => {
                if let Ok(tab) = number(&params["tab"]) {
                    state.mounts.remove(&tab);
                }
            }
            "winc/pageMoved" => {
                if let Ok(tab) = number(&params["tab"])
                    && let Some(mount) = state.mounts.get_mut(&tab)
                {
                    mount.file = location(&params);
                }
            }
            "winc/focused" => {
                if params["page"].as_str() == Some(PAGE)
                    && let Ok(tab) = number(&params["tab"])
                    && let Some(mount) = state.mounts.get_mut(&tab)
                {
                    mount.focused = params["id"].as_str() == Some(NODE);
                }
            }
            _ => {}
        }
    }

    fn request(&self, host: &Host, call: &mut Call) -> Reply {
        let p = std::mem::take(&mut call.params);
        match call.method.as_str() {
            "winc/canvasFrame" => {
                require(p["page"] == json!(PAGE))?;
                require(p["id"].as_str() == Some(NODE))?;
                let tab = number(&p["tab"])?;
                self.frame(host, tab, &p, &call.cancel)
            }
            "winc/save" => self.save(host, &p, &call.cancel),
            _ => Err(Fault::Method.into()),
        }
    }
}
