//! Plugins' queries over a buffer's syntax tree (WIT `syntax` interface).
//!
//! Walking a tree across the wasm boundary would be slow, so plugins hand
//! the host a tree-sitter query, written out or named after a file in
//! `<config>/queries/<language>/`, and get back what it captured. Compiled
//! queries are kept in a [`QueryCache`], so asking on every change is cheap.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use ropey::Rope;
use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

/// Most captures one query returns, so a query that matches everything in a
/// huge file can't build an enormous answer.
const MAX_CAPTURES: usize = 100_000;
/// Most compiled queries kept before the cache starts again.
const MAX_CACHED: usize = 256;

/// A buffer's latest tree, as the session last brought it up to date.
#[derive(Clone)]
pub struct SyntaxTree {
    pub tree: Tree,
    /// The language's name, as configured (`config.add-language`).
    pub language: String,
    /// The editor's revision the tree was parsed at; queries refuse to run
    /// on a tree the text has moved on from.
    pub revision: u64,
    /// Where `queries/<language>/<name>.scm` files are.
    pub dir: Arc<Path>,
    /// Characters whose nodes changed in the reparse that made this tree.
    pub changed: Arc<Vec<Range<usize>>>,
}

/// A node of a tree, by character position (end exclusive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSpan {
    pub start: usize,
    pub end: usize,
    pub kind: String,
    /// The field its parent holds it in, if any.
    pub field: Option<String>,
    pub named: bool,
    pub error: bool,
    pub missing: bool,
}

/// A node of a subtree: its depth below the top, and its parent's index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtreeNode {
    pub node: NodeSpan,
    pub depth: usize,
    pub parent: Option<usize>,
}

impl NodeSpan {
    fn of(node: Node, rope: &Rope) -> Self {
        Self::with_field(node, field_of(node), rope)
    }

    fn with_field(node: Node, field: Option<&str>, rope: &Rope) -> Self {
        let bytes = node.byte_range();
        Self {
            start: rope.byte_to_char(bytes.start),
            end: rope.byte_to_char(bytes.end),
            kind: node.kind().to_string(),
            field: field.map(str::to_string),
            named: node.is_named(),
            error: node.is_error(),
            missing: node.is_missing(),
        }
    }
}

/// The field `node`'s parent holds it in, if any.
fn field_of(node: Node<'_>) -> Option<&str> {
    let parent = node.parent()?;
    let mut cursor = parent.walk();
    let index = parent.children(&mut cursor).position(|child| child.id() == node.id())?;
    parent.field_name_for_child(index as u32)
}

/// Children of `node`, each with its field: the named ones, or all.
fn children_of<'t>(node: Node<'t>, named_only: bool) -> Vec<(Node<'t>, Option<&'t str>)> {
    (0..node.child_count() as u32)
        .filter_map(|i| Some((node.child(i)?, node.field_name_for_child(i))))
        .filter(|(child, _)| !named_only || child.is_named())
        .collect()
}

/// Most nodes `errors` lists.
const MAX_ERRORS: usize = 1000;

impl SyntaxTree {
    /// The smallest named node covering characters `chars`, or with
    /// `bigger`, the smallest that's bigger than `chars` (to grow a
    /// selection out one node). `None` when nothing bigger covers it.
    pub fn node_covering(&self, rope: &Rope, chars: Range<usize>, bigger: bool) -> Option<NodeSpan> {
        let bytes = byte_range(rope, chars);
        let mut node = self.tree.root_node().named_descendant_for_byte_range(bytes.start, bytes.end)?;
        // The node covers `bytes`; one exactly as big isn't a step out, so go
        // up to the first named ancestor that's bigger.
        while bigger && (node.byte_range() == bytes || !node.is_named()) {
            node = node.parent()?;
        }
        Some(NodeSpan::of(node, rope))
    }

    /// The children of the smallest named node covering `chars`, in order:
    /// the named ones, or with `named_only` false, all of them. Empty ones
    /// (a node tree-sitter inserted to recover from an error) are left out
    /// of the named.
    pub fn node_children(&self, rope: &Rope, chars: Range<usize>, named_only: bool) -> Vec<NodeSpan> {
        let bytes = byte_range(rope, chars);
        let Some(node) = self.tree.root_node().named_descendant_for_byte_range(bytes.start, bytes.end) else {
            return Vec::new();
        };
        children_of(node, named_only)
            .into_iter()
            .filter(|(child, _)| !named_only || !child.byte_range().is_empty())
            .map(|(child, field)| NodeSpan::with_field(child, field, rope))
            .collect()
    }

    /// The named nodes under the smallest named node covering `chars`, it
    /// included, top-down in order: at most `max_depth` levels below it and
    /// `max_nodes` in all. In native code, so a plugin can draw a subtree
    /// without a call per node.
    pub fn subtree(&self, rope: &Rope, chars: Range<usize>, max_depth: usize, max_nodes: usize) -> Vec<SubtreeNode> {
        let bytes = byte_range(rope, chars);
        let Some(top) = self.tree.root_node().named_descendant_for_byte_range(bytes.start, bytes.end) else {
            return Vec::new();
        };
        let mut out = vec![SubtreeNode { node: NodeSpan::of(top, rope), depth: 0, parent: None }];
        // Breadth-first, so a cap cuts the deepest levels, not one branch.
        let mut queue = std::collections::VecDeque::from([(top, 0usize, 0usize)]);
        while let Some((node, depth, index)) = queue.pop_front() {
            if depth >= max_depth {
                continue;
            }
            for (child, field) in children_of(node, true) {
                if out.len() >= max_nodes {
                    return out;
                }
                out.push(SubtreeNode { node: NodeSpan::with_field(child, field, rope), depth: depth + 1, parent: Some(index) });
                queue.push_back((child, depth + 1, out.len() - 1));
            }
        }
        out
    }

    /// Every `ERROR` and `MISSING` node, in order (at most [`MAX_ERRORS`]).
    pub fn errors(&self, rope: &Rope) -> Vec<NodeSpan> {
        let mut found = Vec::new();
        if !self.tree.root_node().has_error() {
            return found;
        }
        let mut cursor = self.tree.walk();
        // Depth-first, only into nodes that hold an error somewhere.
        'walk: loop {
            let node = cursor.node();
            if node.is_error() || node.is_missing() {
                found.push(NodeSpan::with_field(node, cursor.field_name(), rope));
                if found.len() == MAX_ERRORS {
                    break;
                }
            }
            if node.has_error() && !node.is_error() && cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        found
    }

    /// The language's named node kinds, and its field names, sorted.
    pub fn kinds_and_fields(&self) -> (Vec<String>, Vec<String>) {
        let language = self.tree.language();
        let mut kinds: Vec<String> = (0..language.node_kind_count() as u16)
            .filter(|&id| language.node_kind_is_named(id) && language.node_kind_is_visible(id))
            .filter_map(|id| language.node_kind_for_id(id).map(str::to_string))
            .collect();
        kinds.sort();
        kinds.dedup();
        let mut fields: Vec<String> = (1..=language.field_count() as u16)
            .filter_map(|id| language.field_name_for_id(id).map(str::to_string))
            .collect();
        fields.sort();
        fields.dedup();
        (kinds, fields)
    }
}

/// Characters `chars` as bytes, clamped to the text.
fn byte_range(rope: &Rope, chars: Range<usize>) -> Range<usize> {
    let end = chars.end.min(rope.len_chars());
    let start = chars.start.min(end);
    rope.char_to_byte(start)..rope.char_to_byte(end)
}

/// One capture, by character position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub name: String,
    pub start: usize,
    pub end: usize,
    /// The pattern's `#set!` properties that apply to this capture.
    pub properties: Vec<(String, Option<String>)>,
}

/// Where a query comes from.
pub enum QuerySource<'a> {
    /// `<dir>/queries/<language>/<name>.scm`.
    File(&'a str),
    Text(&'a str),
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    File(String),
    Text(String),
}

/// Compiled queries by folder, language and source. A missing file is kept
/// as `None`, so it isn't looked for again.
#[derive(Default)]
pub struct QueryCache {
    compiled: HashMap<(Arc<Path>, String, Key), Option<Arc<Query>>>,
}

impl QueryCache {
    /// Run a query over `tree`, between characters `chars`. A missing query
    /// file captures nothing.
    pub fn captures(
        &mut self,
        tree: &SyntaxTree,
        rope: &Rope,
        source: QuerySource,
        chars: Range<usize>,
    ) -> Result<Vec<Capture>, String> {
        let Some(query) = self.compile(tree, source)? else {
            return Ok(Vec::new());
        };
        let end = chars.end.min(rope.len_chars());
        let start = chars.start.min(end);
        let bytes = rope.char_to_byte(start)..rope.char_to_byte(end);

        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(bytes);
        let text = |node: Node| rope.byte_slice(node.byte_range()).chunks().map(str::as_bytes);
        let mut matches = cursor.captures(&query, tree.tree.root_node(), text);
        let names = query.capture_names();
        let mut found = Vec::new();
        while let Some((matched, index)) = matches.next() {
            if found.len() == MAX_CAPTURES {
                break;
            }
            let capture = matched.captures()[*index];
            let range = capture.node.byte_range();
            let properties = query
                .property_settings(matched.pattern_index)
                .iter()
                .filter(|p| p.capture_id.is_none_or(|id| id == capture.index as usize))
                .map(|p| (p.key.to_string(), p.value.as_deref().map(str::to_string)))
                .collect();
            found.push(Capture {
                name: names[capture.index as usize].to_string(),
                start: rope.byte_to_char(range.start),
                end: rope.byte_to_char(range.end),
                properties,
            });
        }
        Ok(found)
    }

    /// Save `text` as `<dir>/queries/<language>/<name>.scm` for `tree`'s
    /// language, where `File` queries are read from, and forget the old one
    /// so the next query reads it again. A name, not a path. Returns where
    /// it went.
    pub fn save(&mut self, tree: &SyntaxTree, name: &str, text: &str) -> Result<std::path::PathBuf, String> {
        if name.is_empty() || name.contains(['/', '\\', '.']) {
            return Err(format!("`{name}` isn't a query name (like \"textobjects\")"));
        }
        let folder = tree.dir.join("queries").join(&tree.language);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let path = folder.join(format!("{name}.scm"));
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.compiled.retain(|(dir, language, key), _| {
            !(*dir == tree.dir && *language == tree.language && *key == Key::File(name.to_string()))
        });
        Ok(path)
    }

    /// The compiled query, compiling it the first time. `None` for a query
    /// file the language doesn't have.
    fn compile(&mut self, tree: &SyntaxTree, source: QuerySource) -> Result<Option<Arc<Query>>, String> {
        let key = match source {
            QuerySource::File(name) => Key::File(name.to_string()),
            QuerySource::Text(text) => Key::Text(text.to_string()),
        };
        let cache_key = (tree.dir.clone(), tree.language.clone(), key);
        if let Some(query) = self.compiled.get(&cache_key) {
            return Ok(query.clone());
        }
        let (source, origin) = match &cache_key.2 {
            Key::File(name) => {
                // A name, not a path: plugins can't read other files this way.
                if name.is_empty() || name.contains(['/', '\\', '.']) {
                    return Err(format!("`{name}` isn't a query name (like \"conceal\")"));
                }
                let path = tree.dir.join("queries").join(&tree.language).join(format!("{name}.scm"));
                match std::fs::read_to_string(&path) {
                    Ok(source) => (source, path.display().to_string()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        match super::bundled::query(&tree.language, name) {
                            Some(source) => (source.to_string(), format!("bundled {name}.scm")),
                            None => {
                                self.compiled.insert(cache_key, None);
                                return Ok(None);
                            }
                        }
                    }
                    Err(error) => return Err(format!("{}: {error}", path.display())),
                }
            }
            Key::Text(text) => (text.clone(), "query".to_string()),
        };
        let query = Query::new(&tree.tree.language(), &source)
            .map_err(|e| format!("{origin} line {}: {}", e.row + 1, e.message))?;
        if self.compiled.len() >= MAX_CACHED {
            self.compiled.clear();
        }
        let query = Some(Arc::new(query));
        self.compiled.insert(cache_key, query.clone());
        Ok(query)
    }
}
