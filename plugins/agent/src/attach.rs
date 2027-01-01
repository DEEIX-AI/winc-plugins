//! Images the user attaches to a message. An image comes from the clipboard, from files dropped on
//! the input, from the system file chooser, or from the file tree or tab menu entry, which sends
//! the path of the file. Where Winc offers no chooser, the path is typed in a dialog. Files are
//! read through Winc.

use std::path::{MAIN_SEPARATOR, Path};

use serde_json::Value;
use winc_plugin::{Cancel, wire};

use crate::pictures::{self, MAX_BYTES};
use crate::state::{Attachment, Ctx, Dirty, Phase, State, Workspace};
use crate::text::*;
use crate::{context, page, winc};

/// The most images in one message.
pub const MAX_ATTACHED: usize = 5;
/// The extensions of the image files that can be attached.
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// Lets the user choose files or images and attaches them. Winc without a file chooser gets a
/// dialog for the path of one file.
pub fn pick(ctx: &Ctx) {
    if winc::supports(&ctx.host, winc::REV_IMAGES) {
        let reply = winc::choose_file(
            &ctx.host,
            &Cancel::default(),
            &ctx.tr(UI_ATTACH),
            (&[], true),
        );
        match reply {
            Ok(paths) if !paths.is_empty() => dropped(ctx, &Workspace::local(""), &paths, &[]),
            Ok(_) => {}
            Err(error) => winc::notify(
                &ctx.host,
                &ctx.format(ATTACH_FAILED, &[("message", &error.message)]),
                true,
            ),
        }
        return;
    }
    let Some(root) = ctx.lock().workspace.clone() else {
        return;
    };
    let reply = winc::show_input(
        &ctx.host,
        &Cancel::default(),
        (&ctx.tr(UI_ATTACH), &ctx.tr(ATTACH_PLACEHOLDER)),
        "",
    );
    if let Ok(Some(text)) = reply {
        let text = text.trim().trim_matches(['"', '\'']);
        if !text.is_empty() {
            dropped(ctx, &Workspace::local(""), &[root.join(text)], &[]);
        }
    }
}

/// Attaches the images dropped on the panel or the input and adds dropped text files to the
/// message. The text gets the names of the files, and the relative paths of `folders` and other
/// items.
pub fn dropped(ctx: &Ctx, place: &Workspace, paths: &[String], folders: &[String]) {
    let root = ctx.lock().workspace.clone();
    let root = root.filter(|root| root.host == place.host);
    let (images, files): (Vec<String>, Vec<String>) = match root {
        Some(_) => paths.iter().cloned().partition(|path| is_image(path)),
        // The agent cannot open items of another machine.
        None => ([paths, folders].concat(), Vec::new()),
    };
    if !images.is_empty() && accepts(ctx) {
        attach_all(ctx, place, &images);
    }
    let mut named = Vec::new();
    if let Some(root) = root {
        if !files.is_empty() {
            named = context::add_files(ctx, &root, &files);
        }
        named.extend(folders.iter().map(|path| folder_name(&root, path)));
    }
    if !named.is_empty() {
        append(ctx, &named);
    }
    focus(ctx);
}

/// Adds `names` to the message being written like [`append`] and puts the caret in the input.
pub fn insert(ctx: &Ctx, names: &[String]) {
    if names.is_empty() {
        return;
    }
    append(ctx, names);
    focus(ctx);
}

/// Gives the input the keyboard focus. An input that has it keeps the place of its caret.
fn focus(ctx: &Ctx) {
    if !ctx.chats().typing {
        let _ = winc::focus_input(&ctx.host, &Cancel::default(), page::INPUT);
    }
}

/// Adds `names` at the caret of the message being written, each followed by a space. They go to
/// the end when the input is not shown or Winc only replaces its whole text.
pub fn append(ctx: &Ctx, names: &[String]) {
    let mut state = ctx.lock();
    let mut text = String::new();
    if !state.input.is_empty() && !state.input.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    for name in names {
        text.push_str(name);
        text.push(' ');
    }
    let shown = ctx.shows(&state);
    if shown
        && !page::covered(&state)
        && page::composer_writable(&state)
        && winc::lists(&ctx.host, "fields", "winc/setInput", "insert")
    {
        winc::insert_input(&ctx.host, page::INPUT, &text);
        return;
    }
    state.input.push_str(&text);
    if shown {
        winc::set_input(&ctx.host, page::INPUT, &state.input);
    }
    drop(state);
    page::touch(ctx, &[Dirty::Commands]);
}

fn is_image(path: &str) -> bool {
    let extension = Path::new(path).extension().unwrap_or_default();
    EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

/// `path` relative to the folder `root`, or as it is when it lies outside.
pub fn name_in(root: &Workspace, path: &str) -> String {
    root.resolve(path)
        .and_then(|file| {
            let name = Path::new(&file).strip_prefix(&root.path).ok()?;
            name.to_str().map(str::to_owned)
        })
        .unwrap_or_else(|| path.to_owned())
}

/// The folder `path` relative to the folder `root`, with a separator at the end.
fn folder_name(root: &Workspace, path: &str) -> String {
    let separator = if root.host.is_some() {
        '/'
    } else {
        MAIN_SEPARATOR
    };
    let name = name_in(root, path);
    let name = if name.is_empty() { "." } else { &name };
    format!("{}{separator}", name.trim_end_matches(separator))
}

/// Attaches an image pasted into the input. `data` is base64.
pub fn pasted(ctx: &Ctx, data: String) {
    if !accepts(ctx) {
        return;
    }
    match add(ctx, data, None) {
        Ok(name) => insert(ctx, name.as_slice()),
        Err(Full) => full(ctx),
    }
}

/// The name of an image in the text of a message.
pub fn name_of(number: usize) -> String {
    format!("[Image {number}]")
}

/// `text` without the names of images.
pub fn without_names(text: &str) -> String {
    (1..=MAX_ATTACHED).fold(text.to_owned(), |text, number| {
        without(&text, &name_of(number))
    })
}

/// Lets the images follow the text of the input: one that the text no longer names leaves the
/// message, and one that it names again comes back. The value tells whether an image did either.
pub fn follow(state: &mut State) -> bool {
    let input = &state.input;
    let changed = follow_names(
        (&mut state.attachments, &mut state.unnamed),
        MAX_ATTACHED,
        |image| input.contains(&name_of(image.number)),
        |image| &mut image.named,
    );
    state.attachments.sort_by_key(|image| image.number);
    changed
}

/// Moves the items of `held` that the text no longer names to `unnamed`, and those that it names
/// again back while `held` has fewer than `max`. `has` tells whether the text names an item, and
/// `named` is where an item keeps that it was named before. The value tells whether any moved.
pub fn follow_names<T>(
    (held, unnamed): (&mut Vec<T>, &mut Vec<T>),
    max: usize,
    has: impl Fn(&T) -> bool,
    named: impl Fn(&mut T) -> &mut bool,
) -> bool {
    let gone: Vec<T> = held
        .extract_if(.., |item| {
            let has = has(item);
            let named = named(item);
            *named |= has;
            *named && !has
        })
        .collect();
    let room = max.saturating_sub(held.len());
    let back: Vec<T> = unnamed
        .extract_if(.., |item| has(item))
        .take(room)
        .collect();
    let changed = !gone.is_empty() || !back.is_empty();
    held.extend(back);
    unnamed.extend(gone);
    changed
}

/// The text without `name`.
pub fn without(text: &str, name: &str) -> String {
    text.replace(&format!("{name} "), "").replace(name, "")
}

/// Removes all images and their names from the message being written. The value tells whether
/// there were any.
pub fn clear(state: &mut State) -> bool {
    state.unnamed.clear();
    let images = std::mem::take(&mut state.attachments);
    for image in &images {
        state.input = without(&state.input, &name_of(image.number));
    }
    !images.is_empty()
}

/// Takes the images of the message `text` that is about to be sent. They are numbered from 1 in
/// their order, in the text too.
pub fn take(state: &mut State, text: &mut String) -> Vec<Attachment> {
    state.input.clone_from(text);
    follow(state);
    state.unnamed.clear();
    let mut images = std::mem::take(&mut state.attachments);
    for (at, image) in images.iter_mut().enumerate() {
        let number = at + 1;
        if image.number != number {
            *text = text.replace(&name_of(image.number), &name_of(number));
            image.number = number;
        }
    }
    images
}

/// Attaches the files of the context of a menu entry.
pub fn from_menu(ctx: &Ctx, context: &Value) {
    if !accepts(ctx) {
        return;
    }
    let Some(root) = ctx.lock().workspace.clone() else {
        return;
    };
    attach_all(ctx, &root, &menu_paths(context));
}

/// Removes the attachment `id`.
pub fn remove(ctx: &Ctx, id: u64) {
    let text = {
        let mut state = ctx.lock();
        let Some(at) = state.attachments.iter().position(|image| image.id == id) else {
            return;
        };
        let image = state.attachments.remove(at);
        state.input = without(&state.input, &name_of(image.number));
        state.input.clone()
    };
    winc::set_input(&ctx.host, page::INPUT, &text);
    page::touch(ctx, &[Dirty::Attachments, Dirty::Actions]);
}

/// The paths of the file or files that a menu entry was chosen for.
fn menu_paths(context: &Value) -> Vec<String> {
    let path = |path: &Value, remote: &Value| {
        path.as_str()
            .or_else(|| remote["path"].as_str())
            .map(str::to_owned)
    };
    if let Some(one) = path(&context["path"], &context["remote"]) {
        return vec![one];
    }
    let list = |key: &str| context[key].as_array().cloned().unwrap_or_default();
    let (paths, remote) = (list("paths"), list("remote"));
    (0..paths.len())
        .filter_map(|at| path(&paths[at], remote.get(at).unwrap_or(&Value::Null)))
        .collect()
}

/// Whether images can be attached now. A notice says why not.
fn accepts(ctx: &Ctx) -> bool {
    let refused = {
        let state = ctx.lock();
        state.phase == Phase::Ready && !state.caps.image
    };
    if refused {
        winc::notify(&ctx.host, &ctx.tr(ATTACH_UNSUPPORTED), true);
    }
    !refused
}

/// The media type of the image that starts with `head`, from its first bytes.
fn sniff(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if head.starts_with(b"\xFF\xD8\xFF") {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Tells that a message holds no more images.
fn full(ctx: &Ctx) {
    let count = MAX_ATTACHED.to_string();
    winc::notify(
        &ctx.host,
        &ctx.format(ATTACH_LIMIT, &[("count", &count)]),
        true,
    );
}

/// Attaches the image files `paths` of the folder `place` in order. A notice tells why a file
/// cannot be added, once for each reason. Nothing is added after the limit is reached.
fn attach_all(ctx: &Ctx, place: &Workspace, paths: &[String]) {
    let mut reasons: Vec<String> = Vec::new();
    let mut names = Vec::new();
    for path in paths {
        if ctx.lock().attachments.len() >= MAX_ATTACHED {
            full(ctx);
            break;
        }
        match read(ctx, place, path) {
            Ok(data) => {
                let label = Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty());
                match add(ctx, data, label) {
                    Ok(name) => names.extend(name),
                    Err(Full) => {
                        full(ctx);
                        break;
                    }
                }
            }
            Err(reason) if !reasons.contains(&reason) => reasons.push(reason),
            Err(_) => {}
        }
    }
    insert(ctx, &names);
    for reason in reasons {
        winc::notify(&ctx.host, &reason, true);
    }
}

/// The base64 content of the file at `path`, or the notice that says why it cannot be read.
fn read(ctx: &Ctx, place: &Workspace, path: &str) -> Result<String, String> {
    match winc::read_base64(&ctx.host, &Cancel::default(), place, path) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Err(ctx.tr(ATTACH_NOT_IMAGE)),
        Err(error) => Err(ctx.format(ATTACH_FAILED, &[("message", &error.message)])),
    }
}

/// The message holds no more images.
struct Full;

/// Adds the base64 image `data` to the message being written. A notice tells why it is not an
/// image that can be added. The value is the name of an added image in the text.
fn add(ctx: &Ctx, data: String, name: Option<&str>) -> Result<Option<String>, Full> {
    let notify = |text: String| winc::notify(&ctx.host, &text, true);
    let head = wire::decode(data.get(..16).unwrap_or_default()).unwrap_or_default();
    let Some(mime) = sniff(&head).and_then(pictures::kind) else {
        notify(ctx.tr(ATTACH_NOT_IMAGE));
        return Ok(None);
    };
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    if bytes > MAX_BYTES {
        notify(ctx.tr(ATTACH_TOO_LARGE));
        return Ok(None);
    }
    let number = {
        let mut state = ctx.lock();
        if state.attachments.len() >= MAX_ATTACHED {
            return Err(Full);
        }
        let pic = state.pictures.admit(mime, data.clone(), bytes);
        if state.attachments.iter().any(|image| image.pic == pic) {
            return Ok(None);
        }
        state.next_id += 1;
        let id = state.next_id;
        let number = state.attachments.last().map_or(1, |image| image.number + 1);
        state.unnamed.retain(|image| image.number != number);
        state.attachments.push(Attachment {
            id,
            number,
            named: false,
            name: name.unwrap_or_default().to_owned(),
            pic,
            mime,
            data,
        });
        number
    };
    page::touch(ctx, &[Dirty::Attachments, Dirty::Actions]);
    Ok(Some(name_of(number)))
}
