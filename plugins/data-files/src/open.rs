//! Which containers of a tree are open, and which of their children have rows.

use crate::value::{Node, Path, Seg, show};
use std::collections::HashMap;
use std::ops::Range;

/// Children of a container that are added at a time.
pub const STEP: usize = 100;
/// Children of one container shown together.
const MAX_SHOWN: usize = 300;
/// Rows a document may take when it opens.
const OPEN_ROWS: usize = 60;

/// The open containers by path, with the children they show.
#[derive(Default)]
pub struct Open(HashMap<String, Range<usize>>);

/// The children that `shown` stands for in a container with `len` children.
fn window(shown: &Range<usize>, len: usize) -> Range<usize> {
    let end = shown.end.min(len);
    shown.start.min(end.saturating_sub(STEP))..end
}

impl Open {
    /// Opens the levels of `root` that fit on the page together, and always the top one. When it
    /// holds a single value, such as the root element of XML, that value counts as the top too.
    pub fn first(root: &Node) -> Self {
        let mut open = Self::default();
        let mut level = vec![(Path::new(), root)];
        let mut rows = 1;
        let top = usize::from(root.len() == 1);
        while !level.is_empty() {
            rows += level.iter().map(|(_, node)| node.len()).sum::<usize>();
            if rows > OPEN_ROWS && level[0].0.len() > top {
                break;
            }
            let mut next = Vec::new();
            for (path, node) in level {
                open.0.insert(show(&path), 0..STEP);
                for (seg, child) in node.children().take(STEP) {
                    if child.len() > 0 {
                        next.push(([path.as_slice(), &[seg]].concat(), child));
                    }
                }
            }
            level = next;
        }
        open
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Closes all containers.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Closes all containers but the top one.
    pub fn reset(&mut self) {
        self.0.clear();
        self.0.insert(show(&[]), 0..STEP);
    }

    /// The children of the container `node` at `path` that have rows, or `None` when it is closed.
    pub fn shown(&self, path: &[Seg], node: &Node) -> Option<Range<usize>> {
        let shown = self.0.get(&show(path))?;
        Some(window(shown, node.len()))
    }

    /// The levels below `node` at `path` that have rows.
    pub fn depth(&self, node: &Node, path: &mut Path) -> usize {
        let Some(shown) = self.shown(path, node) else {
            return 0;
        };
        let mut depth = 0;
        for (seg, child) in shown.filter_map(|i| node.child(i)) {
            path.push(seg);
            depth = depth.max(1 + self.depth(child, path));
            path.pop();
        }
        depth
    }

    /// Opens or closes the container `node` at `path`.
    pub fn toggle(&mut self, path: &[Seg], node: &Node) {
        let key = show(path);
        if node.len() > 0 && self.0.remove(&key).is_none() {
            self.0.insert(key, 0..STEP);
        }
    }

    /// Sets whether the container `node` at `path` is open. Returns whether its state changed.
    pub fn set(&mut self, path: &[Seg], node: &Node, open: bool) -> bool {
        let key = show(path);
        match open {
            true if node.len() > 0 && !self.0.contains_key(&key) => {
                self.0.insert(key, 0..STEP);
                true
            }
            false => self.0.remove(&key).is_some(),
            _ => false,
        }
    }

    /// Shows more children of the container `node` at `path`, or some `before` the first one
    /// shown. Returns the new ones.
    pub fn extend(&mut self, path: &[Seg], node: &Node, before: bool) -> Range<usize> {
        let shown = self.0.entry(show(path)).or_insert(0..STEP);
        let Range { start, end } = window(shown, node.len());
        if before {
            let first = start.saturating_sub(STEP);
            *shown = first..end.min(first + MAX_SHOWN);
            first..start
        } else {
            let end = end + STEP;
            *shown = start.max(end.saturating_sub(MAX_SHOWN))..end;
            end - STEP..end.min(node.len())
        }
    }

    /// Opens the containers around `path` as far as its row needs.
    pub fn uncover(&mut self, root: &Node, path: &[Seg]) {
        for depth in 0..path.len() {
            let (above, rest) = path.split_at(depth);
            let node = root.at_path(above);
            let index = node.and_then(|n| n.children().position(|(seg, _)| seg == rest[0]));
            let index = index.unwrap_or(0);
            let shown = self.0.entry(show(above)).or_insert(0..STEP);
            if !window(shown, node.map_or(0, Node::len)).contains(&index) {
                let end = (index / STEP + 1) * STEP;
                *shown = end.saturating_sub(MAX_SHOWN)..end;
            }
        }
    }
}
