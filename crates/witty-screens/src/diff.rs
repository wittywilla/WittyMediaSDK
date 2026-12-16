// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changes between two renders of a page, so an app can update what it shows without losing its
//! place, and the ETag that says whether there are any.

use crate::{Document, Node, Props};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// What a patch does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PatchOp {
    /// Puts a node into its parent.
    Add,
    /// Takes a node away.
    Remove,
    /// Replaces a node, keeping its children, or one of the document's own fields.
    #[default]
    Replace,
    /// Moves a node among its parent's children.
    Move,
}

wire! {
    /// One change. `path` is `#id`, `#parent/children/n`, or `/field` for a field of the document.
    Patch {
        /// What it does.
        op: PatchOp,
        /// What it does it to.
        path: String,
        ;
        /// The node that moves: `#id`.
        from: String,
        /// The node to add or to replace with.
        node: Option<Box<Node>>,
        /// The field's new value; left out, the field goes.
        value: Option<Value>,
    }
}

/// Why a patch doesn't fit the document. The app then asks for the whole page.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("patch {index} ({path}): {reason}")]
pub struct DiffError {
    /// Which patch.
    pub index: usize,
    /// Its path.
    pub path: String,
    /// What is wrong with it.
    pub reason: String,
}

/// The document's own fields but its tree, without what changes on every render.
fn bare_document(doc: &Document) -> Document {
    Document {
        version: doc.version,
        page: doc.page.clone(),
        root: Node::default(),
        layout: doc.layout.clone(),
        theme: doc.theme.clone(),
        personal: doc.personal.clone(),
        regions: doc.regions.clone(),
        screen_time: doc.screen_time.clone(),
        meta: crate::Meta { generated_at: None, etag: String::new(), ..doc.meta.clone() },
    }
}

fn head(doc: &Document) -> Props {
    let Ok(Value::Object(mut m)) = serde_json::to_value(bare_document(doc)) else { return Props::new() };
    m.remove("root");
    m
}

/// Writes into a hash, so that nothing is built only to be hashed.
struct Hashed(Sha256);

impl std::io::Write for Hashed {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.update(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The first half of a value's SHA-256, in hexadecimal.
pub(crate) fn fingerprint(parts: &[&dyn erased::Json]) -> String {
    let mut out = std::io::BufWriter::new(Hashed(Sha256::new()));
    for p in parts {
        p.write(&mut out);
    }
    let sum = out.into_inner().map(|h| h.0.finalize()).unwrap_or_default();
    sum.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

pub(crate) mod erased {
    /// A value that can be written as JSON.
    pub(crate) trait Json {
        fn write(&self, out: &mut dyn std::io::Write);
    }

    impl<T: serde::Serialize> Json for T {
        fn write(&self, out: &mut dyn std::io::Write) {
            // Writing into a hash can't fail, and the model has no map whose keys aren't text.
            let _ = serde_json::to_writer(out, self);
        }
    }
}

/// A weak entity tag, the same for two renders that show the same page.
pub fn etag(doc: &Document) -> String {
    format!("W/\"sha256-{}\"", fingerprint(&[&bare_document(doc), &doc.root]))
}

/// The patches that turn one render into the next.
pub fn diff(old: &Document, new: &Document) -> Vec<Patch> {
    let (was, is) = (head(old), head(new));
    let mut out = Vec::new();
    let gone = was.keys().filter(|k| !is.contains_key(*k));
    for k in is.keys().chain(gone) {
        if was.get(k) != is.get(k) {
            out.push(Patch { path: format!("/{k}"), value: is.get(k).cloned(), ..Patch::default() });
        }
    }
    if old.root.id == new.root.id {
        // Everything that goes, goes first: a node that moves to another parent would otherwise be
        // there twice for a while, and the wrong one would be taken away.
        removed(&mut out, &old.root, &new.root);
        diff_node(&mut out, &old.root, &new.root);
    } else {
        out.push(Patch { path: "/root".into(), node: Some(new.root.clone().into()), ..Patch::default() });
    }
    out
}

fn bare(n: &Node) -> Node {
    Node { children: Vec::new(), ..n.clone() }
}

fn removed(out: &mut Vec<Patch>, old: &Node, new: &Node) {
    for c in &old.children {
        match new.children.iter().find(|n| n.id == c.id) {
            Some(n) => removed(out, c, n),
            None => out.push(Patch { op: PatchOp::Remove, path: format!("#{}", c.id), ..Patch::default() }),
        }
    }
}

fn diff_node(out: &mut Vec<Patch>, old: &Node, new: &Node) {
    let node = bare(new);
    if bare(old) != node {
        out.push(Patch { path: format!("#{}", new.id), node: Some(node.into()), ..Patch::default() });
    }
    let stays = |c: &&Node| new.children.iter().any(|n| n.id == c.id);
    let mut order: Vec<&str> = old.children.iter().filter(stays).map(|c| c.id.as_str()).collect();
    for (i, c) in new.children.iter().enumerate() {
        let path = format!("#{}/children/{i}", new.id);
        let Some(was) = old.children.iter().find(|o| o.id == c.id) else {
            out.push(Patch { op: PatchOp::Add, path, node: Some(c.clone().into()), ..Patch::default() });
            order.insert(i, &c.id);
            continue;
        };
        if order[i] != c.id {
            out.push(Patch { op: PatchOp::Move, path, from: format!("#{}", c.id), ..Patch::default() });
            order.retain(|id| *id != c.id);
            order.insert(i, &c.id);
        }
        diff_node(out, was, c);
    }
}

/// Applies patches in order. The document is the old one again when any of them doesn't fit.
pub fn apply(doc: &Document, patches: &[Patch]) -> Result<Document, DiffError> {
    let mut out = doc.clone();
    for (index, p) in patches.iter().enumerate() {
        apply_one(&mut out, p).map_err(|reason| DiffError { index, path: p.path.clone(), reason })?;
    }
    Ok(out)
}

fn find<'n>(n: &'n mut Node, id: &str) -> Option<&'n mut Node> {
    if n.id == id {
        return Some(n);
    }
    n.children.iter_mut().find_map(|c| find(c, id))
}

fn parent_of<'n>(n: &'n mut Node, id: &str) -> Option<(&'n mut Node, usize)> {
    if let Some(i) = n.children.iter().position(|c| c.id == id) {
        return Some((n, i));
    }
    n.children.iter_mut().find_map(|c| parent_of(c, id))
}

fn apply_one(d: &mut Document, p: &Patch) -> Result<(), String> {
    if let Some(field) = p.path.strip_prefix('/') {
        return if p.op == PatchOp::Replace { replace_field(d, field, p) } else { Err("a document's field can only be replaced".into()) };
    }
    let path = p.path.strip_prefix('#').ok_or("a path begins with # or /")?;
    let unknown = |id: &str| format!("there is no node {id:?}");
    let place = || -> Result<(&str, usize), String> {
        let (id, n) = path.split_once("/children/").ok_or("it needs a #parent/children/n path")?;
        Ok((id, n.parse().map_err(|_| "the place isn't a number")?))
    };
    let node = || p.node.as_deref().cloned().ok_or("it needs a node");
    match p.op {
        PatchOp::Add => {
            let (id, i) = place()?;
            let parent = find(&mut d.root, id).ok_or_else(|| unknown(id))?;
            if i > parent.children.len() {
                return Err(format!("place {i} is past the end"));
            }
            parent.children.insert(i, node()?);
        }
        PatchOp::Remove => {
            let (parent, i) = parent_of(&mut d.root, path).ok_or_else(|| unknown(path))?;
            parent.children.remove(i);
        }
        PatchOp::Replace => {
            let target = find(&mut d.root, path).ok_or_else(|| unknown(path))?;
            let children = std::mem::take(&mut target.children);
            *target = Node { children, ..node()? };
        }
        PatchOp::Move => {
            let (id, i) = place()?;
            let from = p.from.strip_prefix('#').ok_or("it needs a #id to move")?;
            let (parent, was) = parent_of(&mut d.root, from).ok_or_else(|| unknown(from))?;
            if parent.id != id {
                return Err("a node moves only within its parent".into());
            }
            if i >= parent.children.len() {
                return Err(format!("place {i} is past the end"));
            }
            let moved = parent.children.remove(was);
            parent.children.insert(i, moved);
        }
    }
    Ok(())
}

fn replace_field(d: &mut Document, field: &str, p: &Patch) -> Result<(), String> {
    if field == "root" {
        d.root = *p.node.clone().ok_or("it needs a node")?;
        return Ok(());
    }
    let mut all = head(d);
    match &p.value {
        Some(v) => all.insert(field.into(), v.clone()),
        None => all.remove(field),
    };
    all.insert("root".into(), serde_json::to_value(Node::default()).map_err(|e| e.to_string())?);
    let next: Document = serde_json::from_value(all.into()).map_err(|e| e.to_string())?;
    let (root, meta) = (std::mem::take(&mut d.root), std::mem::take(&mut d.meta));
    *d = Document { root, ..next };
    d.meta.generated_at = meta.generated_at;
    d.meta.etag = meta.etag;
    Ok(())
}
