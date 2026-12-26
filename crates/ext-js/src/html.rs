//! Native Rust HTML5 DOM and Jsoup-compatible CSS selector engine for JS extension modules.
//!
//! Parsed documents stay in a flat arena owned by the module thread's `HtmlStore`, avoiding
//! tens of thousands of JS/TeaVM heap allocations and byte-by-byte HTML/regex interpretation.
//! Operations return `-2` (ints) or `None` (strings/ID arrays) whenever an exotic selector or
//! missing handle requires the Java shim to fall back to Jsoup.

use html5ever::interface::ElemName;
use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, LocalName, Namespace, ParseOpts, QualName, ns, parse_document, parse_fragment};
use regex::Regex;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use url::Url;

/// Maximum documents kept live per VM thread before evicting the oldest.
const MAX_DOCS: usize = 32;
/// Soft memory ceiling across live arenas per VM thread.
const MAX_STORE_BYTES: usize = 24 << 20;
/// Maximum compiled CSS selectors cached per VM thread.
const MAX_SELECTOR_CACHE: usize = 512;

/// Operation codes for `Imports::html_int`.
pub mod int_op {
    pub const SELECT_FIRST: i32 = 0;
    pub const PARENT: i32 = 1;
    pub const NEXT_ELEM_SIB: i32 = 2;
    pub const PREV_ELEM_SIB: i32 = 3;
    pub const BODY: i32 = 4;
    pub const HEAD: i32 = 5;
    pub const CHILD_AT: i32 = 6;
    pub const CHILDREN_SIZE: i32 = 7;
    pub const CHILD_NODE_SIZE: i32 = 8;
    pub const CLOSEST: i32 = 9;
    pub const GET_BY_ID: i32 = 10;
    pub const HAS_ATTR: i32 = 11;
    pub const HAS_CLASS: i32 = 12;
    pub const IS_BLOCK: i32 = 13;
    pub const IS_SELECTOR: i32 = 14;
    pub const HAS_TEXT: i32 = 15;
    pub const ELEM_SIB_INDEX: i32 = 16;
    pub const REMOVE: i32 = 17;
    pub const EMPTY: i32 = 18;
    pub const REMOVE_ATTR: i32 = 19;
    pub const ADD_CLASS: i32 = 20;
    pub const REMOVE_CLASS: i32 = 21;
    pub const TOGGLE_CLASS: i32 = 22;
    pub const UNWRAP: i32 = 23;
    pub const APPEND_ELEMENT: i32 = 24;
    pub const PREPEND_ELEMENT: i32 = 25;
}

/// Operation codes for `Imports::html_ids`.
pub mod ids_op {
    pub const SELECT: i32 = 0;
    pub const CHILDREN: i32 = 1;
    pub const PARENTS: i32 = 2;
    pub const PREV_ELEM_SIBS: i32 = 3;
    pub const NEXT_ELEM_SIBS: i32 = 4;
    pub const SIBLING_ELEMS: i32 = 5;
    pub const BY_TAG: i32 = 6;
    pub const BY_CLASS: i32 = 7;
    pub const BY_ATTR: i32 = 8;
    pub const BY_ATTR_VAL: i32 = 9;
    pub const CONTAINING_TEXT: i32 = 10;
    pub const CONTAINING_OWN_TEXT: i32 = 11;
    pub const NOT_SELECTOR: i32 = 12;
    pub const NEXT_MATCHING: i32 = 13;
    pub const PREV_MATCHING: i32 = 14;
    pub const ALL_ELEMENTS: i32 = 15;
}

/// Operation codes for `Imports::html_str`.
pub mod str_op {
    pub const ATTR: i32 = 0;
    pub const ABS_URL: i32 = 1;
    pub const TEXT: i32 = 2;
    pub const OWN_TEXT: i32 = 3;
    pub const WHOLE_TEXT: i32 = 4;
    pub const WHOLE_OWN_TEXT: i32 = 5;
    pub const DATA: i32 = 6;
    pub const INNER_HTML: i32 = 7;
    pub const OUTER_HTML: i32 = 8;
    pub const TAG_NAME: i32 = 9;
    pub const NORMAL_NAME: i32 = 10;
    pub const ID: i32 = 11;
    pub const CLASS_NAME: i32 = 12;
    pub const VAL: i32 = 13;
    pub const TITLE: i32 = 14;
    pub const LOCATION: i32 = 15;
    pub const BASE_URI: i32 = 16;
    pub const SET_ATTR: i32 = 17;
    pub const SET_TEXT: i32 = 18;
    pub const SET_HTML: i32 = 19;
    pub const APPEND_HTML: i32 = 20;
    pub const PREPEND_HTML: i32 = 21;
    pub const BEFORE_HTML: i32 = 22;
    pub const AFTER_HTML: i32 = 23;
    pub const ATTRS_SERIALIZED: i32 = 24;
    pub const CHILD_NODES_SERIALIZED: i32 = 25;
    pub const NEXT_SIBLING_SERIALIZED: i32 = 26;
    pub const PREV_SIBLING_SERIALIZED: i32 = 27;
    pub const UNESCAPE_ENTITIES: i32 = 28;
    pub const SET_BASE_URI: i32 = 29;
    pub const SET_TAG_NAME: i32 = 30;
    pub const SET_VAL: i32 = 31;
}

#[derive(Clone, Debug)]
enum NodeKind {
    Document,
    Element {
        qual: QualName,
        tag: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
    Comment(String),
    DocType(String),
}

#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    parent: Option<u32>,
    first_child: Option<u32>,
    last_child: Option<u32>,
    prev_sibling: Option<u32>,
    next_sibling: Option<u32>,
}

impl Node {
    fn new(kind: NodeKind) -> Self {
        Self { kind, parent: None, first_child: None, last_child: None, prev_sibling: None, next_sibling: None }
    }
}

pub struct HtmlDoc {
    nodes: Vec<Node>,
    location: String,
    base_uri: String,
    approx_bytes: usize,
}

impl HtmlDoc {
    fn new(base_uri: &str) -> Self {
        Self {
            nodes: vec![Node::new(NodeKind::Document)],
            location: base_uri.to_string(),
            base_uri: base_uri.to_string(),
            approx_bytes: base_uri.len() * 2 + 128,
        }
    }

    fn alloc(&mut self, kind: NodeKind) -> u32 {
        let extra = match &kind {
            NodeKind::Document => 0,
            NodeKind::Element { tag, attrs, .. } => {
                tag.len() + attrs.iter().map(|(k, v)| k.len() + v.len() + 32).sum::<usize>()
            }
            NodeKind::Text(s) | NodeKind::Comment(s) | NodeKind::DocType(s) => s.len(),
        };
        self.approx_bytes += std::mem::size_of::<Node>() + extra;
        let id = self.nodes.len() as u32;
        self.nodes.push(Node::new(kind));
        id
    }

    fn detach(&mut self, id: u32) {
        let idx = id as usize;
        if idx >= self.nodes.len() {
            return;
        }
        let parent = self.nodes[idx].parent.take();
        let prev = self.nodes[idx].prev_sibling.take();
        let next = self.nodes[idx].next_sibling.take();
        if let Some(p) = prev {
            self.nodes[p as usize].next_sibling = next;
        } else if let Some(par) = parent {
            self.nodes[par as usize].first_child = next;
        }
        if let Some(n) = next {
            self.nodes[n as usize].prev_sibling = prev;
        } else if let Some(par) = parent {
            self.nodes[par as usize].last_child = prev;
        }
    }

    fn append_child(&mut self, parent: u32, child: u32) {
        if parent == child {
            return;
        }
        self.detach(child);
        let prev_last = self.nodes[parent as usize].last_child;
        self.nodes[child as usize].parent = Some(parent);
        self.nodes[child as usize].prev_sibling = prev_last;
        self.nodes[child as usize].next_sibling = None;
        if let Some(last) = prev_last {
            self.nodes[last as usize].next_sibling = Some(child);
        } else {
            self.nodes[parent as usize].first_child = Some(child);
        }
        self.nodes[parent as usize].last_child = Some(child);
    }

    fn prepend_child(&mut self, parent: u32, child: u32) {
        if parent == child {
            return;
        }
        self.detach(child);
        let prev_first = self.nodes[parent as usize].first_child;
        self.nodes[child as usize].parent = Some(parent);
        self.nodes[child as usize].prev_sibling = None;
        self.nodes[child as usize].next_sibling = prev_first;
        if let Some(first) = prev_first {
            self.nodes[first as usize].prev_sibling = Some(child);
        } else {
            self.nodes[parent as usize].last_child = Some(child);
        }
        self.nodes[parent as usize].first_child = Some(child);
    }

    fn insert_before(&mut self, sibling: u32, new_node: u32) {
        if sibling == new_node {
            return;
        }
        let Some(parent) = self.nodes[sibling as usize].parent else {
            return;
        };
        self.detach(new_node);
        let prev = self.nodes[sibling as usize].prev_sibling;
        self.nodes[new_node as usize].parent = Some(parent);
        self.nodes[new_node as usize].prev_sibling = prev;
        self.nodes[new_node as usize].next_sibling = Some(sibling);
        self.nodes[sibling as usize].prev_sibling = Some(new_node);
        if let Some(p) = prev {
            self.nodes[p as usize].next_sibling = Some(new_node);
        } else {
            self.nodes[parent as usize].first_child = Some(new_node);
        }
    }

    fn insert_after(&mut self, sibling: u32, new_node: u32) {
        if sibling == new_node {
            return;
        }
        let Some(parent) = self.nodes[sibling as usize].parent else {
            return;
        };
        self.detach(new_node);
        let next = self.nodes[sibling as usize].next_sibling;
        self.nodes[new_node as usize].parent = Some(parent);
        self.nodes[new_node as usize].prev_sibling = Some(sibling);
        self.nodes[new_node as usize].next_sibling = next;
        self.nodes[sibling as usize].next_sibling = Some(new_node);
        if let Some(n) = next {
            self.nodes[n as usize].prev_sibling = Some(new_node);
        } else {
            self.nodes[parent as usize].last_child = Some(new_node);
        }
    }

    fn is_elem(&self, id: u32) -> bool {
        matches!(self.nodes.get(id as usize).map(|n| &n.kind), Some(NodeKind::Element { .. }))
    }

    fn elem_tag(&self, id: u32) -> Option<&str> {
        match &self.nodes.get(id as usize)?.kind {
            NodeKind::Element { tag, .. } => Some(tag.as_str()),
            _ => None,
        }
    }

    fn elem_attrs(&self, id: u32) -> Option<&[(String, String)]> {
        match &self.nodes.get(id as usize)?.kind {
            NodeKind::Element { attrs, .. } => Some(attrs.as_slice()),
            _ => None,
        }
    }

    fn raw_attr(&self, id: u32, key: &str) -> Option<&str> {
        let attrs = self.elem_attrs(id)?;
        attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    fn effective_base_uri(&self) -> &str {
        &self.base_uri
    }

    /// Detects `<base href="...">` inside `<head>` on parse, matching Jsoup `Node.baseUri()`.
    fn update_base_from_dom(&mut self) {
        if let Some(head) = self.find_first_tag(0, "head") {
            if let Some(base_el) = self.find_first_tag(head, "base") {
                if let Some(href) = self.raw_attr(base_el, "href") {
                    let href = href.trim();
                    if !href.is_empty() {
                        let resolved = resolve_url(&self.base_uri, href);
                        if !resolved.is_empty() {
                            self.base_uri = resolved;
                        }
                    }
                }
            }
        }
    }

    fn find_first_tag(&self, root: u32, tag: &str) -> Option<u32> {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if id != root && self.elem_tag(id) == Some(tag) {
                return Some(id);
            }
            let mut cur = self.nodes[id as usize].last_child;
            while let Some(c) = cur {
                if self.is_elem(c) {
                    stack.push(c);
                }
                cur = self.nodes[c as usize].prev_sibling;
            }
        }
        None
    }

    fn abs_url(&self, id: u32, key: &str) -> String {
        let Some(raw) = self.raw_attr(id, key) else {
            return String::new();
        };
        resolve_url(self.effective_base_uri(), raw)
    }

    fn attr(&self, id: u32, key: &str) -> String {
        if key.len() > 4 && key[..4].eq_ignore_ascii_case("abs:") {
            return self.abs_url(id, &key[4..]);
        }
        self.raw_attr(id, key).unwrap_or("").to_string()
    }

    fn has_attr(&self, id: u32, key: &str) -> bool {
        if key.len() > 4 && key[..4].eq_ignore_ascii_case("abs:") {
            let sub = &key[4..];
            return self.raw_attr(id, sub).is_some() && !self.abs_url(id, sub).is_empty();
        }
        self.raw_attr(id, key).is_some()
    }

    fn has_class(&self, id: u32, class_name: &str) -> bool {
        if class_name.is_empty() {
            return false;
        }
        let Some(val) = self.raw_attr(id, "class") else {
            return false;
        };
        val.split_ascii_whitespace().any(|tok| tok.eq_ignore_ascii_case(class_name))
    }

    /// Exact Jsoup `Element.text()` normalized text extraction.
    fn text(&self, root: u32) -> String {
        let mut out = String::new();
        self.collect_text(root, &mut out, false);
        trim_ascii_whitespace(&out).to_string()
    }

    fn collect_text(&self, id: u32, out: &mut String, preserve_ws: bool) {
        let mut cur = self.nodes[id as usize].first_child;
        let is_data_parent = self.elem_tag(id).is_some_and(is_data_tag);
        if is_data_parent {
            return;
        }
        let preserve = preserve_ws || self.elem_tag(id).is_some_and(preserves_whitespace);
        while let Some(c) = cur {
            match &self.nodes[c as usize].kind {
                NodeKind::Text(t) => {
                    if preserve {
                        out.push_str(t);
                    } else {
                        append_normalised_whitespace(out, t, last_char_is_whitespace(out));
                    }
                }
                NodeKind::Element { tag, .. } => {
                    if !is_data_tag(tag) {
                        if !out.is_empty() && (is_block_tag(tag) || tag == "br") && !last_char_is_whitespace(out) {
                            out.push(' ');
                        }
                        self.collect_text(c, out, preserve);
                        if !out.is_empty() && is_block_tag(tag) && !last_char_is_whitespace(out) {
                            out.push(' ');
                        }
                    }
                }
                _ => {}
            }
            cur = self.nodes[c as usize].next_sibling;
        }
    }

    /// Exact Jsoup `Element.ownText()`.
    fn own_text(&self, id: u32) -> String {
        if self.elem_tag(id).is_some_and(is_data_tag) {
            return String::new();
        }
        let preserve = self.elem_tag(id).is_some_and(preserves_whitespace);
        let mut out = String::new();
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            match &self.nodes[c as usize].kind {
                NodeKind::Text(t) => {
                    if preserve {
                        out.push_str(t);
                    } else {
                        let strip = last_char_is_whitespace(&out);
                        append_normalised_whitespace(&mut out, t, strip);
                    }
                }
                NodeKind::Element { tag, .. } if tag == "br" => {
                    if !out.is_empty() && !last_char_is_whitespace(&out) {
                        out.push(' ');
                    }
                }
                _ => {}
            }
            cur = self.nodes[c as usize].next_sibling;
        }
        trim_ascii_whitespace(&out).to_string()
    }

    fn whole_text(&self, root: u32) -> String {
        let mut out = String::new();
        self.collect_whole_text(root, &mut out);
        out
    }

    fn collect_whole_text(&self, id: u32, out: &mut String) {
        if self.elem_tag(id).is_some_and(is_data_tag) {
            return;
        }
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            match &self.nodes[c as usize].kind {
                NodeKind::Text(t) => out.push_str(t),
                NodeKind::Element { tag, .. } => {
                    if tag == "br" {
                        out.push('\n');
                    } else if !is_data_tag(tag) {
                        self.collect_whole_text(c, out);
                    }
                }
                _ => {}
            }
            cur = self.nodes[c as usize].next_sibling;
        }
    }

    fn whole_own_text(&self, id: u32) -> String {
        if self.elem_tag(id).is_some_and(is_data_tag) {
            return String::new();
        }
        let mut out = String::new();
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            match &self.nodes[c as usize].kind {
                NodeKind::Text(t) => out.push_str(t),
                NodeKind::Element { tag, .. } if tag == "br" => out.push('\n'),
                _ => {}
            }
            cur = self.nodes[c as usize].next_sibling;
        }
        out
    }

    fn data(&self, id: u32) -> String {
        let mut out = String::new();
        self.collect_data(id, &mut out);
        out
    }

    fn collect_data(&self, id: u32, out: &mut String) {
        let parent_is_data = self.elem_tag(id).is_some_and(is_data_tag);
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            match &self.nodes[c as usize].kind {
                NodeKind::Text(t) if parent_is_data => out.push_str(t),
                NodeKind::Element { .. } => self.collect_data(c, out),
                _ => {}
            }
            cur = self.nodes[c as usize].next_sibling;
        }
    }

    fn inner_html(&self, id: u32) -> String {
        let mut out = String::new();
        let parent_is_raw = self.elem_tag(id).is_some_and(is_rawtext_tag);
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            self.write_outer_html(c, &mut out, parent_is_raw);
            cur = self.nodes[c as usize].next_sibling;
        }
        out
    }

    fn outer_html(&self, id: u32) -> String {
        let mut out = String::new();
        let parent_is_raw = self.nodes[id as usize].parent.and_then(|p| self.elem_tag(p)).is_some_and(is_rawtext_tag);
        self.write_outer_html(id, &mut out, parent_is_raw);
        out
    }

    fn write_outer_html(&self, id: u32, out: &mut String, parent_is_raw: bool) {
        match &self.nodes[id as usize].kind {
            NodeKind::Document => {
                let mut cur = self.nodes[id as usize].first_child;
                while let Some(c) = cur {
                    self.write_outer_html(c, out, false);
                    cur = self.nodes[c as usize].next_sibling;
                }
            }
            NodeKind::DocType(name) => {
                out.push_str("<!doctype ");
                out.push_str(name);
                out.push('>');
            }
            NodeKind::Comment(c) => {
                out.push_str("<!--");
                out.push_str(c);
                out.push_str("-->");
            }
            NodeKind::Text(t) => {
                if parent_is_raw {
                    out.push_str(t);
                } else {
                    escape_html_text(t, out);
                }
            }
            NodeKind::Element { tag, attrs, .. } => {
                out.push('<');
                out.push_str(tag);
                for (k, v) in attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape_html_attr(v, out);
                    out.push('"');
                }
                out.push('>');
                if !is_void_tag(tag) {
                    let raw = is_rawtext_tag(tag);
                    let mut cur = self.nodes[id as usize].first_child;
                    while let Some(c) = cur {
                        self.write_outer_html(c, out, raw);
                        cur = self.nodes[c as usize].next_sibling;
                    }
                    out.push_str("</");
                    out.push_str(tag);
                    out.push('>');
                }
            }
        }
    }

    fn parent_elem(&self, id: u32) -> Option<u32> {
        let p = self.nodes.get(id as usize)?.parent?;
        if p == 0 { None } else { self.is_elem(p).then_some(p) }
    }

    fn parent_node_any(&self, id: u32) -> Option<u32> {
        self.nodes.get(id as usize)?.parent
    }

    fn next_elem_sibling(&self, id: u32) -> Option<u32> {
        let mut cur = self.nodes.get(id as usize)?.next_sibling;
        while let Some(c) = cur {
            if self.is_elem(c) {
                return Some(c);
            }
            cur = self.nodes[c as usize].next_sibling;
        }
        None
    }

    fn prev_elem_sibling(&self, id: u32) -> Option<u32> {
        let mut cur = self.nodes.get(id as usize)?.prev_sibling;
        while let Some(c) = cur {
            if self.is_elem(c) {
                return Some(c);
            }
            cur = self.nodes[c as usize].prev_sibling;
        }
        None
    }

    fn elem_sibling_index(&self, id: u32) -> i32 {
        let mut idx = 0i32;
        let mut cur = self.nodes[id as usize].prev_sibling;
        while let Some(c) = cur {
            if self.is_elem(c) {
                idx += 1;
            }
            cur = self.nodes[c as usize].prev_sibling;
        }
        idx
    }

    fn children_elems(&self, id: u32) -> Vec<i32> {
        let mut out = Vec::new();
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            if self.is_elem(c) {
                out.push(c as i32);
            }
            cur = self.nodes[c as usize].next_sibling;
        }
        out
    }

    fn serialize_node_ref(&self, id: u32, parent_is_data: bool) -> String {
        match &self.nodes[id as usize].kind {
            NodeKind::Element { .. } => format!("E{id}"),
            NodeKind::Text(t) => {
                if parent_is_data {
                    format!("D{t}")
                } else {
                    format!("T{t}")
                }
            }
            NodeKind::Comment(c) => format!("C{c}"),
            NodeKind::DocType(d) => format!("X{d}"),
            NodeKind::Document => format!("E{id}"),
        }
    }

    fn serialize_child_nodes(&self, id: u32) -> String {
        let parent_is_data = self.elem_tag(id).is_some_and(is_data_tag);
        let mut out = String::new();
        let mut cur = self.nodes[id as usize].first_child;
        while let Some(c) = cur {
            let item = self.serialize_node_ref(c, parent_is_data);
            push_len_prefixed(&mut out, &item);
            cur = self.nodes[c as usize].next_sibling;
        }
        out
    }

    fn serialize_attrs(&self, id: u32) -> String {
        let Some(attrs) = self.elem_attrs(id) else {
            return String::new();
        };
        let mut out = String::new();
        for (k, v) in attrs {
            push_len_prefixed(&mut out, k);
            push_len_prefixed(&mut out, v);
        }
        out
    }

    fn splice_fragment_html(&mut self, target: u32, html: &str, mode: i32) {
        let frag_doc = parse_html_fragment_raw(html);
        // Copy nodes from `frag_doc` under its first element (the synthetic `<html>` wrapper)
        let Some(wrapper) = frag_doc.nodes[0].first_child else {
            return;
        };
        let mut roots = Vec::new();
        let mut cur = frag_doc.nodes[wrapper as usize].first_child;
        while let Some(c) = cur {
            roots.push(self.clone_subtree_from(&frag_doc, c));
            cur = frag_doc.nodes[c as usize].next_sibling;
        }
        match mode {
            str_op::SET_HTML => {
                self.nodes[target as usize].first_child = None;
                self.nodes[target as usize].last_child = None;
                for r in roots {
                    self.append_child(target, r);
                }
            }
            str_op::APPEND_HTML => {
                for r in roots {
                    self.append_child(target, r);
                }
            }
            str_op::PREPEND_HTML => {
                for r in roots.into_iter().rev() {
                    self.prepend_child(target, r);
                }
            }
            str_op::BEFORE_HTML => {
                for r in roots {
                    self.insert_before(target, r);
                }
            }
            str_op::AFTER_HTML => {
                let mut anchor = target;
                for r in roots {
                    self.insert_after(anchor, r);
                    anchor = r;
                }
            }
            _ => {}
        }
    }

    fn clone_subtree_from(&mut self, src: &HtmlDoc, src_id: u32) -> u32 {
        let new_id = self.alloc(src.nodes[src_id as usize].kind.clone());
        let mut cur = src.nodes[src_id as usize].first_child;
        while let Some(c) = cur {
            let child_copy = self.clone_subtree_from(src, c);
            self.append_child(new_id, child_copy);
            cur = src.nodes[c as usize].next_sibling;
        }
        new_id
    }
}

#[derive(Debug)]
struct OwnedElemName(QualName);

impl ElemName for OwnedElemName {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }
    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

struct ArenaSink {
    doc: RefCell<HtmlDoc>,
}

impl ArenaSink {
    fn new(base_uri: &str) -> Self {
        Self { doc: RefCell::new(HtmlDoc::new(base_uri)) }
    }
}

impl TreeSink for ArenaSink {
    type Handle = u32;
    type Output = HtmlDoc;
    type ElemName<'a> = OwnedElemName where Self: 'a;

    fn finish(self) -> HtmlDoc {
        self.doc.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> u32 {
        0
    }

    fn elem_name<'a>(&'a self, target: &'a u32) -> OwnedElemName {
        let doc = self.doc.borrow();
        match &doc.nodes[*target as usize].kind {
            NodeKind::Element { qual, .. } => OwnedElemName(qual.clone()),
            _ => OwnedElemName(QualName::new(None, ns!(html), LocalName::from(""))),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _flags: ElementFlags) -> u32 {
        let tag = (&*name.local).to_ascii_lowercase();
        let mut vec = Vec::with_capacity(attrs.len());
        for a in attrs {
            let k = (&*a.name.local).to_ascii_lowercase();
            if !vec.iter().any(|(ek, _): &(String, String)| ek == &k) {
                vec.push((k, a.value.to_string()));
            }
        }
        self.doc.borrow_mut().alloc(NodeKind::Element { qual: name, tag, attrs: vec })
    }

    fn create_comment(&self, text: StrTendril) -> u32 {
        self.doc.borrow_mut().alloc(NodeKind::Comment(text.to_string()))
    }

    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> u32 {
        self.doc.borrow_mut().alloc(NodeKind::Comment(data.to_string()))
    }

    fn append(&self, parent: &u32, child: NodeOrText<u32>) {
        let mut doc = self.doc.borrow_mut();
        match child {
            NodeOrText::AppendNode(id) => doc.append_child(*parent, id),
            NodeOrText::AppendText(text) => {
                if let Some(last) = doc.nodes[*parent as usize].last_child {
                    let appended = if let NodeKind::Text(existing) = &mut doc.nodes[last as usize].kind {
                        existing.push_str(&text);
                        true
                    } else {
                        false
                    };
                    if appended {
                        doc.approx_bytes += text.len();
                        return;
                    }
                }
                let id = doc.alloc(NodeKind::Text(text.to_string()));
                doc.append_child(*parent, id);
            }
        }
    }

    fn append_based_on_parent_node(&self, element: &u32, prev_element: &u32, child: NodeOrText<u32>) {
        let has_parent = self.doc.borrow().nodes[*element as usize].parent.is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {
        let mut doc = self.doc.borrow_mut();
        let id = doc.alloc(NodeKind::DocType(name.to_string()));
        doc.append_child(0, id);
    }

    fn get_template_contents(&self, target: &u32) -> u32 {
        // Match Jsoup: `<template>` children are direct children of `<template>`.
        *target
    }

    fn same_node(&self, x: &u32, y: &u32) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &u32, new_node: NodeOrText<u32>) {
        let mut doc = self.doc.borrow_mut();
        match new_node {
            NodeOrText::AppendNode(id) => doc.insert_before(*sibling, id),
            NodeOrText::AppendText(text) => {
                if let Some(prev) = doc.nodes[*sibling as usize].prev_sibling {
                    let appended = if let NodeKind::Text(existing) = &mut doc.nodes[prev as usize].kind {
                        existing.push_str(&text);
                        true
                    } else {
                        false
                    };
                    if appended {
                        doc.approx_bytes += text.len();
                        return;
                    }
                }
                let id = doc.alloc(NodeKind::Text(text.to_string()));
                doc.insert_before(*sibling, id);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &u32, attrs: Vec<Attribute>) {
        let mut doc = self.doc.borrow_mut();
        if let NodeKind::Element { attrs: existing, .. } = &mut doc.nodes[*target as usize].kind {
            for a in attrs {
                let k = (&*a.name.local).to_ascii_lowercase();
                if !existing.iter().any(|(ek, _)| ek == &k) {
                    existing.push((k, a.value.to_string()));
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &u32) {
        self.doc.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &u32, new_parent: &u32) {
        let mut doc = self.doc.borrow_mut();
        while let Some(c) = doc.nodes[*node as usize].first_child {
            doc.append_child(*new_parent, c);
        }
    }
}

fn parse_opts() -> ParseOpts {
    let mut opts = ParseOpts::default();
    opts.tree_builder.scripting_enabled = false;
    opts
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { bytes }
}

fn parse_html_fragment_raw(html: &str) -> HtmlDoc {
    let ctx = QualName::new(None, ns!(html), LocalName::from("body"));
    parse_fragment(ArenaSink::new(""), parse_opts(), ctx, vec![], false).one(html)
}

pub fn parse_html(input: &[u8], base_uri: &str, is_fragment: bool) -> HtmlDoc {
    let input = strip_bom(input);
    let mut doc = if is_fragment {
        let ctx = QualName::new(None, ns!(html), LocalName::from("body"));
        let frag = parse_fragment(ArenaSink::new(base_uri), parse_opts(), ctx, vec![], false)
            .from_utf8()
            .one(input);
        // Wrap fragment into standard <html><head></head><body>...</body></html> shell like Jsoup.parseBodyFragment.
        let mut shell = HtmlDoc::new(base_uri);
        let html_el = shell.alloc(NodeKind::Element {
            qual: QualName::new(None, ns!(html), LocalName::from("html")),
            tag: "html".into(),
            attrs: Vec::new(),
        });
        let head_el = shell.alloc(NodeKind::Element {
            qual: QualName::new(None, ns!(html), LocalName::from("head")),
            tag: "head".into(),
            attrs: Vec::new(),
        });
        let body_el = shell.alloc(NodeKind::Element {
            qual: QualName::new(None, ns!(html), LocalName::from("body")),
            tag: "body".into(),
            attrs: Vec::new(),
        });
        shell.append_child(0, html_el);
        shell.append_child(html_el, head_el);
        shell.append_child(html_el, body_el);
        if let Some(wrapper) = frag.nodes[0].first_child {
            let mut cur = frag.nodes[wrapper as usize].first_child;
            while let Some(c) = cur {
                let copy = shell.clone_subtree_from(&frag, c);
                shell.append_child(body_el, copy);
                cur = frag.nodes[c as usize].next_sibling;
            }
        }
        shell
    } else {
        parse_document(ArenaSink::new(base_uri), parse_opts()).from_utf8().one(input)
    };
    doc.update_base_from_dom();
    doc
}

/// Unescapes HTML entities via `html5ever` (exact HTML5 entity table).
pub fn unescape_entities(input: &str, in_attr: bool) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    if in_attr {
        let mut wrapped = String::with_capacity(input.len() + 16);
        wrapped.push_str("<i v=\"");
        for ch in input.chars() {
            if ch == '"' {
                wrapped.push_str("&quot;");
            } else {
                wrapped.push(ch);
            }
        }
        wrapped.push_str("\">");
        let doc = parse_html_fragment_raw(&wrapped);
        if let Some(i_el) = doc.find_first_tag(0, "i") {
            return doc.raw_attr(i_el, "v").unwrap_or("").to_string();
        }
        input.to_string()
    } else {
        // Parse inside `<textarea>` (RCDATA state: decodes entities without parsing tags!).
        let wrapped = format!("<textarea>{}</textarea>", input.replace("</", "&lt;/"));
        let doc = parse_html_fragment_raw(&wrapped);
        if let Some(ta) = doc.find_first_tag(0, "textarea") {
            return doc.whole_text(ta);
        }
        input.to_string()
    }
}

// ================================================================================================
// Jsoup-compatible CSS Selector Compiler & Evaluator
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Combinator {
    Descendant,      // A B
    Child,           // A > B
    AdjacentSibling, // A + B
    GeneralSibling,  // A ~ B
}

#[derive(Clone, Debug)]
enum AttrOp {
    Exists,
    Equals(String),
    NotEquals(String),
    StartsWith(String),
    EndsWith(String),
    Contains(String),
    Regex(Regex),
}

#[derive(Clone, Debug)]
enum SimpleSel {
    Any,
    Tag(String),
    Id(String),
    Class(String),
    Attr { key: String, op: AttrOp },
    AttrPrefix(String),
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    NthLastOfType(i32, i32),
    Eq(i32),
    Gt(i32),
    Lt(i32),
    Empty,
    Root,
    Contains(String),
    ContainsOwn(String),
    ContainsWholeText(String),
    ContainsWholeOwnText(String),
    ContainsData(String),
    Matches(Regex),
    MatchesOwn(Regex),
    MatchesWholeText(Regex),
    MatchesWholeOwnText(Regex),
    Not(Box<SelectorList>),
    Is(Box<SelectorList>),
    Has(Box<SelectorList>),
}

#[derive(Clone, Debug)]
struct CompoundSel {
    parts: Vec<SimpleSel>,
}

#[derive(Clone, Debug)]
struct ComplexSel {
    /// Leading combinator relative to query root (e.g. `> div` or `+ a`).
    leading: Option<Combinator>,
    /// Left-to-right chain: `first`, then `(combinator, next_compound)`...
    first: CompoundSel,
    rest: Vec<(Combinator, CompoundSel)>,
}

#[derive(Clone, Debug)]
struct SelectorList {
    items: Vec<ComplexSel>,
}

struct SelParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> SelParser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, bytes: src.as_bytes(), pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.pos > start
    }

    fn parse_list(&mut self) -> Result<SelectorList, ()> {
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            items.push(self.parse_complex()?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
                continue;
            }
            break;
        }
        if self.pos != self.bytes.len() || items.is_empty() {
            return Err(());
        }
        Ok(SelectorList { items })
    }

    fn parse_complex(&mut self) -> Result<ComplexSel, ()> {
        self.skip_ws();
        let leading = match self.peek() {
            Some(b'>') => { self.pos += 1; self.skip_ws(); Some(Combinator::Child) }
            Some(b'+') => { self.pos += 1; self.skip_ws(); Some(Combinator::AdjacentSibling) }
            Some(b'~') => { self.pos += 1; self.skip_ws(); Some(Combinator::GeneralSibling) }
            _ => None,
        };
        let first = self.parse_compound()?;
        let mut rest = Vec::new();
        loop {
            let had_ws = self.skip_ws();
            match self.peek() {
                None | Some(b',') => break,
                Some(b'>') => {
                    self.pos += 1;
                    self.skip_ws();
                    rest.push((Combinator::Child, self.parse_compound()?));
                }
                Some(b'+') => {
                    self.pos += 1;
                    self.skip_ws();
                    rest.push((Combinator::AdjacentSibling, self.parse_compound()?));
                }
                Some(b'~') => {
                    self.pos += 1;
                    self.skip_ws();
                    rest.push((Combinator::GeneralSibling, self.parse_compound()?));
                }
                Some(_) if had_ws => {
                    rest.push((Combinator::Descendant, self.parse_compound()?));
                }
                _ => return Err(()),
            }
        }
        Ok(ComplexSel { leading, first, rest })
    }

    fn parse_compound(&mut self) -> Result<CompoundSel, ()> {
        let mut parts = Vec::new();
        loop {
            let Some(b) = self.peek() else { break };
            match b {
                b'*' => {
                    self.pos += 1;
                    if self.peek() == Some(b'|') {
                        self.pos += 1;
                        if self.peek() == Some(b'*') {
                            self.pos += 1;
                            parts.push(SimpleSel::Any);
                        } else {
                            let tag = self.parse_ident()?.to_ascii_lowercase();
                            parts.push(SimpleSel::Tag(tag));
                        }
                    } else {
                        parts.push(SimpleSel::Any);
                    }
                }
                b'#' => {
                    self.pos += 1;
                    let id = self.parse_ident()?;
                    if id.is_empty() {
                        return Err(());
                    }
                    parts.push(SimpleSel::Id(id));
                }
                b'.' => {
                    self.pos += 1;
                    let cls = self.parse_ident()?;
                    if cls.is_empty() {
                        return Err(());
                    }
                    parts.push(SimpleSel::Class(cls));
                }
                b'[' => {
                    parts.push(self.parse_attr()?);
                }
                b':' => {
                    parts.push(self.parse_pseudo()?);
                }
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0C' | b',' | b'>' | b'+' | b'~' => break,
                _ => {
                    let tag = self.parse_tag_ident()?;
                    if tag.is_empty() {
                        return Err(());
                    }
                    parts.push(SimpleSel::Tag(tag.to_ascii_lowercase()));
                }
            }
        }
        if parts.is_empty() {
            return Err(());
        }
        Ok(CompoundSel { parts })
    }

    fn parse_tag_ident(&mut self) -> Result<String, ()> {
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'\\' {
                self.pos += 1;
                if let Some(ch) = self.rest().chars().next() {
                    out.push(ch);
                    self.pos += ch.len_utf8();
                } else {
                    return Err(());
                }
            } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'|' {
                out.push(b as char);
                self.pos += 1;
            } else if b >= 0x80 {
                let ch = self.rest().chars().next().ok_or(())?;
                out.push(ch);
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        // Namespace syntax `ns|tag`: match local tag name (`svg|path` -> `path`).
        if let Some((_, local)) = out.rsplit_once('|') {
            Ok(local.to_string())
        } else {
            Ok(out)
        }
    }

    fn parse_ident(&mut self) -> Result<String, ()> {
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'\\' {
                self.pos += 1;
                if let Some(ch) = self.rest().chars().next() {
                    out.push(ch);
                    self.pos += ch.len_utf8();
                } else {
                    return Err(());
                }
            } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                out.push(b as char);
                self.pos += 1;
            } else if b >= 0x80 {
                let ch = self.rest().chars().next().ok_or(())?;
                out.push(ch);
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        Ok(out)
    }

    fn parse_attr(&mut self) -> Result<SimpleSel, ()> {
        debug_assert_eq!(self.peek(), Some(b'['));
        self.pos += 1;
        self.skip_ws();
        // `[^prefix]` Jsoup attribute-prefix selector
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b == b']' || b.is_ascii_whitespace() {
                    break;
                }
                self.pos += 1;
            }
            let prefix = self.src[start..self.pos].to_ascii_lowercase();
            self.skip_ws();
            if self.peek() != Some(b']') || prefix.is_empty() {
                return Err(());
            }
            self.pos += 1;
            return Ok(SimpleSel::AttrPrefix(prefix));
        }
        // Attribute key (may contain `:`, `-`, `_`, `.`, etc.)
        let key_start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b']' | b'=' | b'!' | b'^' | b'$' | b'*' | b'~') || b.is_ascii_whitespace() {
                break;
            }
            self.pos += 1;
        }
        let key = self.src[key_start..self.pos].to_ascii_lowercase();
        if key.is_empty() {
            return Err(());
        }
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(SimpleSel::Attr { key, op: AttrOp::Exists });
        }
        // Operator: `=`, `!=`, `^=`, `$=`, `*=`, `~=`
        let op_byte = self.peek().ok_or(())?;
        let op_kind = if op_byte == b'=' {
            self.pos += 1;
            b'='
        } else if matches!(op_byte, b'!' | b'^' | b'$' | b'*' | b'~') {
            self.pos += 1;
            if self.peek() != Some(b'=') {
                return Err(());
            }
            self.pos += 1;
            op_byte
        } else {
            return Err(());
        };
        self.skip_ws();
        let (val, quoted) = self.parse_attr_val()?;
        self.skip_ws();
        if self.peek() != Some(b']') {
            return Err(());
        }
        self.pos += 1;
        let op = match op_kind {
            b'=' => AttrOp::Equals(if quoted { val } else { val.trim().to_string() }.to_ascii_lowercase()),
            b'!' => AttrOp::NotEquals(if quoted { val } else { val.trim().to_string() }.to_ascii_lowercase()),
            b'^' => AttrOp::StartsWith(val.to_ascii_lowercase()),
            b'$' => AttrOp::EndsWith(val.to_ascii_lowercase()),
            b'*' => AttrOp::Contains(val.to_ascii_lowercase()),
            b'~' => AttrOp::Regex(Regex::new(&val).map_err(|_| ())?),
            _ => return Err(()),
        };
        Ok(SimpleSel::Attr { key, op })
    }

    fn parse_attr_val(&mut self) -> Result<(String, bool), ()> {
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.pos += 1;
                let mut out = String::new();
                while self.pos < self.bytes.len() {
                    let b = self.bytes[self.pos];
                    if b == b'\\' {
                        self.pos += 1;
                        if let Some(ch) = self.rest().chars().next() {
                            out.push(ch);
                            self.pos += ch.len_utf8();
                        } else {
                            return Err(());
                        }
                    } else if b == q {
                        self.pos += 1;
                        return Ok((out, true));
                    } else {
                        let ch = self.rest().chars().next().ok_or(())?;
                        out.push(ch);
                        self.pos += ch.len_utf8();
                    }
                }
                Err(())
            }
            Some(_) => {
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if b == b']' {
                        break;
                    }
                    self.pos += 1;
                }
                Ok((self.src[start..self.pos].trim().to_string(), false))
            }
            None => Err(()),
        }
    }

    fn parse_paren_arg(&mut self) -> Result<String, ()> {
        if self.peek() != Some(b'(') {
            return Err(());
        }
        self.pos += 1;
        let mut depth = 1usize;
        let mut quote: Option<u8> = None;
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if let Some(q) = quote {
                if b == b'\\' {
                    self.pos = (self.pos + 2).min(self.bytes.len());
                    continue;
                }
                if b == q {
                    quote = None;
                }
                self.pos += 1;
                continue;
            }
            match b {
                b'\\' => {
                    self.pos = (self.pos + 2).min(self.bytes.len());
                }
                b'"' | b'\'' => {
                    quote = Some(b);
                    self.pos += 1;
                }
                b'(' => {
                    depth += 1;
                    self.pos += 1;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let s = self.src[start..self.pos].to_string();
                        self.pos += 1;
                        return Ok(s);
                    }
                    self.pos += 1;
                }
                _ => self.pos += 1,
            }
        }
        Err(())
    }

    fn parse_pseudo(&mut self) -> Result<SimpleSel, ()> {
        debug_assert_eq!(self.peek(), Some(b':'));
        self.pos += 1;
        // Double-colon pseudo-elements (unsupported in Jsoup DOM except if ignored -> fallback)
        if self.peek() == Some(b':') {
            return Err(());
        }
        let name = self.parse_ident()?.to_ascii_lowercase();
        match name.as_str() {
            "first-child" => Ok(SimpleSel::FirstChild),
            "last-child" => Ok(SimpleSel::LastChild),
            "only-child" => Ok(SimpleSel::OnlyChild),
            "first-of-type" => Ok(SimpleSel::FirstOfType),
            "last-of-type" => Ok(SimpleSel::LastOfType),
            "only-of-type" => Ok(SimpleSel::OnlyOfType),
            "empty" => Ok(SimpleSel::Empty),
            "root" => Ok(SimpleSel::Root),
            "nth-child" => {
                let (a, b) = parse_nth(&self.parse_paren_arg()?)?;
                Ok(SimpleSel::NthChild(a, b))
            }
            "nth-last-child" => {
                let (a, b) = parse_nth(&self.parse_paren_arg()?)?;
                Ok(SimpleSel::NthLastChild(a, b))
            }
            "nth-of-type" => {
                let (a, b) = parse_nth(&self.parse_paren_arg()?)?;
                Ok(SimpleSel::NthOfType(a, b))
            }
            "nth-last-of-type" => {
                let (a, b) = parse_nth(&self.parse_paren_arg()?)?;
                Ok(SimpleSel::NthLastOfType(a, b))
            }
            "eq" => Ok(SimpleSel::Eq(self.parse_paren_arg()?.trim().parse::<i32>().map_err(|_| ())?)),
            "gt" => Ok(SimpleSel::Gt(self.parse_paren_arg()?.trim().parse::<i32>().map_err(|_| ())?)),
            "lt" => Ok(SimpleSel::Lt(self.parse_paren_arg()?.trim().parse::<i32>().map_err(|_| ())?)),
            "contains" => Ok(SimpleSel::Contains(normalise_ws_lower(&unquote_pseudo_arg(&self.parse_paren_arg()?)))),
            "containsown" => Ok(SimpleSel::ContainsOwn(normalise_ws_lower(&unquote_pseudo_arg(&self.parse_paren_arg()?)))),
            "containswholetext" => Ok(SimpleSel::ContainsWholeText(unquote_pseudo_arg(&self.parse_paren_arg()?))),
            "containswholeowntext" => Ok(SimpleSel::ContainsWholeOwnText(unquote_pseudo_arg(&self.parse_paren_arg()?))),
            "containsdata" => Ok(SimpleSel::ContainsData(unquote_pseudo_arg(&self.parse_paren_arg()?).to_lowercase())),
            "matches" => Ok(SimpleSel::Matches(Regex::new(&self.parse_paren_arg()?).map_err(|_| ())?)),
            "matchesown" => Ok(SimpleSel::MatchesOwn(Regex::new(&self.parse_paren_arg()?).map_err(|_| ())?)),
            "matcheswholetext" => Ok(SimpleSel::MatchesWholeText(Regex::new(&self.parse_paren_arg()?).map_err(|_| ())?)),
            "matcheswholeowntext" => Ok(SimpleSel::MatchesWholeOwnText(Regex::new(&self.parse_paren_arg()?).map_err(|_| ())?)),
            "not" => {
                let sub = self.parse_paren_arg()?;
                Ok(SimpleSel::Not(Box::new(SelParser::new(&sub).parse_list()?)))
            }
            "is" => {
                let sub = self.parse_paren_arg()?;
                Ok(SimpleSel::Is(Box::new(SelParser::new(&sub).parse_list()?)))
            }
            "has" => {
                let sub = self.parse_paren_arg()?;
                Ok(SimpleSel::Has(Box::new(SelParser::new(&sub).parse_list()?)))
            }
            _ => Err(()),
        }
    }
}

fn unquote_pseudo_arg(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    // Jsoup unescapes `\(` `\)` inside :contains(...)
    s.replace("\\(", "(").replace("\\)", ")").replace("\\\\", "\\")
}

fn parse_nth(raw: &str) -> Result<(i32, i32), ()> {
    let s: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
    if s == "odd" {
        return Ok((2, 1));
    }
    if s == "even" {
        return Ok((2, 0));
    }
    if let Some(n_pos) = s.find('n') {
        let a_str = &s[..n_pos];
        let a = match a_str {
            "" | "+" => 1,
            "-" => -1,
            _ => a_str.parse::<i32>().map_err(|_| ())?,
        };
        let b_str = &s[n_pos + 1..];
        let b = if b_str.is_empty() { 0 } else { b_str.parse::<i32>().map_err(|_| ())? };
        Ok((a, b))
    } else {
        Ok((0, s.parse::<i32>().map_err(|_| ())?))
    }
}

fn nth_matches(pos_1based: i32, a: i32, b: i32) -> bool {
    if a == 0 {
        pos_1based == b
    } else {
        let diff = pos_1based - b;
        (diff * a) >= 0 && (diff % a) == 0
    }
}

impl HtmlDoc {
    fn elem_pos_1based(&self, id: u32, same_type: bool, from_end: bool) -> (i32, i32) {
        let my_tag = if same_type { self.elem_tag(id) } else { None };
        let Some(parent) = self.nodes[id as usize].parent else {
            return (1, 1);
        };
        let mut total = 0i32;
        let mut pos = 0i32;
        let mut cur = self.nodes[parent as usize].first_child;
        while let Some(c) = cur {
            if self.is_elem(c) && (!same_type || self.elem_tag(c) == my_tag) {
                total += 1;
                if c == id {
                    pos = total;
                }
            }
            cur = self.nodes[c as usize].next_sibling;
        }
        let effective = if from_end { total - pos + 1 } else { pos };
        (effective, total)
    }

    fn matches_simple(&self, root: u32, id: u32, sel: &SimpleSel) -> bool {
        if !self.is_elem(id) {
            return false;
        }
        match sel {
            SimpleSel::Any => true,
            SimpleSel::Tag(t) => self.elem_tag(id) == Some(t.as_str()),
            SimpleSel::Id(want) => self.raw_attr(id, "id") == Some(want.as_str()),
            SimpleSel::Class(cls) => self.has_class(id, cls),
            SimpleSel::AttrPrefix(prefix) => self
                .elem_attrs(id)
                .is_some_and(|attrs| attrs.iter().any(|(k, _)| k.starts_with(prefix.as_str()))),
            SimpleSel::Attr { key, op } => match op {
                AttrOp::Exists => self.raw_attr(id, key).is_some(),
                AttrOp::Equals(v) => self.raw_attr(id, key).is_some_and(|got| got.trim().to_ascii_lowercase() == *v),
                AttrOp::NotEquals(v) => self.raw_attr(id, key).map_or(true, |got| got.trim().to_ascii_lowercase() != *v),
                AttrOp::StartsWith(v) => {
                    !v.is_empty() && self.raw_attr(id, key).is_some_and(|got| got.to_ascii_lowercase().starts_with(v.as_str()))
                }
                AttrOp::EndsWith(v) => {
                    !v.is_empty() && self.raw_attr(id, key).is_some_and(|got| got.to_ascii_lowercase().ends_with(v.as_str()))
                }
                AttrOp::Contains(v) => {
                    !v.is_empty() && self.raw_attr(id, key).is_some_and(|got| got.to_ascii_lowercase().contains(v.as_str()))
                }
                AttrOp::Regex(re) => self.raw_attr(id, key).is_some_and(|got| re.is_match(got)),
            },
            SimpleSel::FirstChild => self.parent_elem(id).is_some() && self.prev_elem_sibling(id).is_none(),
            SimpleSel::LastChild => self.parent_elem(id).is_some() && self.next_elem_sibling(id).is_none(),
            SimpleSel::OnlyChild => {
                self.parent_elem(id).is_some()
                    && self.prev_elem_sibling(id).is_none()
                    && self.next_elem_sibling(id).is_none()
            }
            SimpleSel::FirstOfType => {
                self.parent_elem(id).is_some() && self.elem_pos_1based(id, true, false).0 == 1
            }
            SimpleSel::LastOfType => {
                self.parent_elem(id).is_some() && self.elem_pos_1based(id, true, true).0 == 1
            }
            SimpleSel::OnlyOfType => {
                self.parent_elem(id).is_some() && self.elem_pos_1based(id, true, false).1 == 1
            }
            SimpleSel::NthChild(a, b) => {
                self.parent_elem(id).is_some() && nth_matches(self.elem_pos_1based(id, false, false).0, *a, *b)
            }
            SimpleSel::NthLastChild(a, b) => {
                self.parent_elem(id).is_some() && nth_matches(self.elem_pos_1based(id, false, true).0, *a, *b)
            }
            SimpleSel::NthOfType(a, b) => {
                self.parent_elem(id).is_some() && nth_matches(self.elem_pos_1based(id, true, false).0, *a, *b)
            }
            SimpleSel::NthLastOfType(a, b) => {
                self.parent_elem(id).is_some() && nth_matches(self.elem_pos_1based(id, true, true).0, *a, *b)
            }
            SimpleSel::Eq(n) => self.elem_sibling_index(id) == *n,
            SimpleSel::Gt(n) => self.elem_sibling_index(id) > *n,
            SimpleSel::Lt(n) => self.elem_sibling_index(id) < *n,
            SimpleSel::Empty => {
                let mut cur = self.nodes[id as usize].first_child;
                while let Some(c) = cur {
                    match &self.nodes[c as usize].kind {
                        NodeKind::Comment(_) | NodeKind::DocType(_) => {}
                        _ => return false,
                    }
                    cur = self.nodes[c as usize].next_sibling;
                }
                true
            }
            SimpleSel::Root => {
                if root == 0 {
                    self.nodes[id as usize].parent == Some(0)
                } else {
                    id == root
                }
            }
            SimpleSel::Contains(sub) => self.text(id).to_lowercase().contains(sub.as_str()),
            SimpleSel::ContainsOwn(sub) => self.own_text(id).to_lowercase().contains(sub.as_str()),
            SimpleSel::ContainsWholeText(sub) => self.whole_text(id).contains(sub.as_str()),
            SimpleSel::ContainsWholeOwnText(sub) => self.whole_own_text(id).contains(sub.as_str()),
            SimpleSel::ContainsData(sub) => self.data(id).to_lowercase().contains(sub.as_str()),
            SimpleSel::Matches(re) => re.is_match(&self.text(id)),
            SimpleSel::MatchesOwn(re) => re.is_match(&self.own_text(id)),
            SimpleSel::MatchesWholeText(re) => re.is_match(&self.whole_text(id)),
            SimpleSel::MatchesWholeOwnText(re) => re.is_match(&self.whole_own_text(id)),
            SimpleSel::Not(list) => !self.matches_list(root, id, list),
            SimpleSel::Is(list) => self.matches_list(root, id, list),
            SimpleSel::Has(list) => self.matches_has(id, list),
        }
    }

    fn matches_compound(&self, root: u32, id: u32, comp: &CompoundSel) -> bool {
        comp.parts.iter().all(|s| self.matches_simple(root, id, s))
    }

    fn matches_complex_at(&self, root: u32, id: u32, sel: &ComplexSel, idx: usize) -> bool {
        let comp = if idx == 0 { &sel.first } else { &sel.rest[idx - 1].1 };
        if !self.matches_compound(root, id, comp) {
            return false;
        }
        if idx == 0 {
            return match sel.leading {
                None => true,
                Some(Combinator::Child) => self.nodes[id as usize].parent == Some(root),
                Some(Combinator::Descendant) => {
                    let mut p = self.nodes[id as usize].parent;
                    while let Some(cur) = p {
                        if cur == root {
                            return true;
                        }
                        p = self.nodes[cur as usize].parent;
                    }
                    false
                }
                Some(Combinator::AdjacentSibling) => self.prev_elem_sibling(id) == Some(root),
                Some(Combinator::GeneralSibling) => {
                    let mut s = self.prev_elem_sibling(id);
                    while let Some(cur) = s {
                        if cur == root {
                            return true;
                        }
                        s = self.prev_elem_sibling(cur);
                    }
                    false
                }
            };
        }
        let comb = sel.rest[idx - 1].0;
        match comb {
            Combinator::Child => {
                if id == root {
                    return false;
                }
                self.parent_elem(id).is_some_and(|p| self.matches_complex_at(root, p, sel, idx - 1))
            }
            Combinator::Descendant => {
                if id == root {
                    return false;
                }
                let mut p = self.parent_elem(id);
                while let Some(cur) = p {
                    if self.matches_complex_at(root, cur, sel, idx - 1) {
                        return true;
                    }
                    if cur == root {
                        break;
                    }
                    p = self.parent_elem(cur);
                }
                false
            }
            Combinator::AdjacentSibling => {
                self.prev_elem_sibling(id).is_some_and(|s| self.matches_complex_at(root, s, sel, idx - 1))
            }
            Combinator::GeneralSibling => {
                let mut s = self.prev_elem_sibling(id);
                while let Some(cur) = s {
                    if self.matches_complex_at(root, cur, sel, idx - 1) {
                        return true;
                    }
                    s = self.prev_elem_sibling(cur);
                }
                false
            }
        }
    }

    fn matches_complex(&self, root: u32, id: u32, sel: &ComplexSel) -> bool {
        self.matches_complex_at(root, id, sel, sel.rest.len())
    }

    fn matches_list(&self, root: u32, id: u32, list: &SelectorList) -> bool {
        list.items.iter().any(|c| self.matches_complex(root, id, c))
    }

    fn matches_has(&self, candidate: u32, list: &SelectorList) -> bool {
        for item in &list.items {
            match item.leading {
                Some(Combinator::AdjacentSibling) => {
                    if let Some(next) = self.next_elem_sibling(candidate) {
                        if self.matches_complex(candidate, next, item) {
                            return true;
                        }
                    }
                }
                Some(Combinator::GeneralSibling) => {
                    let mut s = self.next_elem_sibling(candidate);
                    while let Some(cur) = s {
                        if self.matches_complex(candidate, cur, item) {
                            return true;
                        }
                        s = self.next_elem_sibling(cur);
                    }
                }
                _ => {
                    // Check strict descendants of `candidate` (including direct children for `>`)
                    let mut stack = Vec::new();
                    let mut cur = self.nodes[candidate as usize].last_child;
                    while let Some(c) = cur {
                        if self.is_elem(c) {
                            stack.push(c);
                        }
                        cur = self.nodes[c as usize].prev_sibling;
                    }
                    while let Some(n) = stack.pop() {
                        if self.matches_complex(candidate, n, item) {
                            return true;
                        }
                        // For single-step leading `> comp`, only direct children can match.
                        if !(item.leading == Some(Combinator::Child) && item.rest.is_empty()) {
                            let mut ch = self.nodes[n as usize].last_child;
                            while let Some(c) = ch {
                                if self.is_elem(c) {
                                    stack.push(c);
                                }
                                ch = self.nodes[c as usize].prev_sibling;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn select_all(&self, root: u32, list: &SelectorList) -> Vec<i32> {
        let mut out = Vec::new();
        self.collect_matches(root, list, &mut out, false);
        out
    }

    fn select_first(&self, root: u32, list: &SelectorList) -> Option<u32> {
        let mut out = Vec::with_capacity(1);
        self.collect_matches(root, list, &mut out, true);
        out.first().map(|&id| id as u32)
    }

    fn collect_matches(&self, root: u32, list: &SelectorList, out: &mut Vec<i32>, first_only: bool) {
        // Fast path: if all items in the list have leading `>` and no rest, only check direct children of root.
        let direct_children_only = list
            .items
            .iter()
            .all(|it| it.leading == Some(Combinator::Child) && it.rest.is_empty());
        if direct_children_only {
            let mut cur = self.nodes[root as usize].first_child;
            while let Some(c) = cur {
                if self.is_elem(c) && self.matches_list(root, c, list) {
                    out.push(c as i32);
                    if first_only {
                        return;
                    }
                }
                cur = self.nodes[c as usize].next_sibling;
            }
            return;
        }
        // Check if any selector has leading sibling combinator (`+` or `~`): Jsoup evaluates sibling combinators
        // against following siblings of root.
        let has_leading_sib = list
            .items
            .iter()
            .any(|it| matches!(it.leading, Some(Combinator::AdjacentSibling | Combinator::GeneralSibling)));
        if has_leading_sib {
            let mut cur = self.next_elem_sibling(root);
            while let Some(s) = cur {
                // Visit `s` and its descendants (for e.g. `+ div a`)
                let mut stack = vec![s];
                while let Some(n) = stack.pop() {
                    if self.matches_list(root, n, list) {
                        out.push(n as i32);
                        if first_only {
                            return;
                        }
                    }
                    let mut ch = self.nodes[n as usize].last_child;
                    while let Some(c) = ch {
                        if self.is_elem(c) {
                            stack.push(c);
                        }
                        ch = self.nodes[c as usize].prev_sibling;
                    }
                }
                cur = self.next_elem_sibling(s);
            }
            return;
        }

        // Standard pre-order DFS from `root` (Jsoup includes `root` itself when `root` is an Element).
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            if self.is_elem(n) && self.matches_list(root, n, list) {
                out.push(n as i32);
                if first_only {
                    return;
                }
            }
            let mut ch = self.nodes[n as usize].last_child;
            while let Some(c) = ch {
                if self.is_elem(c) {
                    stack.push(c);
                }
                ch = self.nodes[c as usize].prev_sibling;
            }
        }
    }
}

// ================================================================================================
// Per-VM HtmlStore (bounded LRU of parsed docs + compiled selector cache)
// ================================================================================================

#[derive(Default)]
pub struct HtmlStore {
    next_id: i32,
    docs: HashMap<i32, HtmlDoc>,
    order: VecDeque<i32>,
    total_bytes: usize,
    selectors: HashMap<String, Option<SelectorList>>,
}

impl HtmlStore {
    pub fn parse(&mut self, input: &[u8], base_uri: &str, flags: i32) -> i32 {
        let doc = parse_html(input, base_uri, (flags & 1) != 0);
        let bytes = doc.approx_bytes;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.docs.insert(id, doc);
        self.order.push_back(id);
        self.total_bytes += bytes;
        self.evict_if_needed();
        id
    }

    fn evict_if_needed(&mut self) {
        while (self.order.len() > MAX_DOCS || (self.total_bytes > MAX_STORE_BYTES && self.order.len() > 2))
            && let Some(old_id) = self.order.pop_front()
        {
            if let Some(old) = self.docs.remove(&old_id) {
                self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
            }
        }
    }

    fn compile_selector(&mut self, css: &str) -> Option<SelectorList> {
        if let Some(cached) = self.selectors.get(css) {
            return cached.clone();
        }
        let parsed = SelParser::new(css).parse_list().ok();
        if self.selectors.len() >= MAX_SELECTOR_CACHE {
            self.selectors.clear();
        }
        self.selectors.insert(css.to_string(), parsed.clone());
        parsed
    }

    pub fn int_op(&mut self, doc_id: i32, node_id: i32, op: i32, arg: &str) -> i32 {
        if node_id < 0 {
            return -2;
        }
        let nid = node_id as u32;
        // Ops that need a compiled selector first (borrow split cleanly via cached clone)
        match op {
            int_op::SELECT_FIRST => {
                let Some(sel) = self.compile_selector(arg) else { return -2 };
                let Some(doc) = self.docs.get(&doc_id) else { return -2 };
                if (nid as usize) >= doc.nodes.len() {
                    return -2;
                }
                return doc.select_first(nid, &sel).map_or(-1, |id| id as i32);
            }
            int_op::CLOSEST => {
                let Some(sel) = self.compile_selector(arg) else { return -2 };
                let Some(doc) = self.docs.get(&doc_id) else { return -2 };
                if (nid as usize) >= doc.nodes.len() {
                    return -2;
                }
                let mut cur = Some(nid);
                while let Some(c) = cur {
                    if doc.is_elem(c) && doc.matches_list(0, c, &sel) {
                        return c as i32;
                    }
                    cur = doc.parent_elem(c);
                }
                return -1;
            }
            int_op::IS_SELECTOR => {
                let Some(sel) = self.compile_selector(arg) else { return -2 };
                let Some(doc) = self.docs.get(&doc_id) else { return -2 };
                if (nid as usize) >= doc.nodes.len() {
                    return -2;
                }
                return i32::from(doc.matches_list(0, nid, &sel));
            }
            _ => {}
        }

        let Some(doc) = self.docs.get_mut(&doc_id) else {
            return -2;
        };
        if (nid as usize) >= doc.nodes.len() {
            return -2;
        }
        match op {
            int_op::PARENT => doc.parent_elem(nid).map_or(-1, |p| p as i32),
            int_op::NEXT_ELEM_SIB => doc.next_elem_sibling(nid).map_or(-1, |s| s as i32),
            int_op::PREV_ELEM_SIB => doc.prev_elem_sibling(nid).map_or(-1, |s| s as i32),
            int_op::BODY => doc.find_first_tag(0, "body").map_or(-1, |b| b as i32),
            int_op::HEAD => doc.find_first_tag(0, "head").map_or(-1, |h| h as i32),
            int_op::CHILD_AT => {
                let Ok(want) = arg.parse::<usize>() else { return -2 };
                let mut idx = 0usize;
                let mut cur = doc.nodes[nid as usize].first_child;
                while let Some(c) = cur {
                    if doc.is_elem(c) {
                        if idx == want {
                            return c as i32;
                        }
                        idx += 1;
                    }
                    cur = doc.nodes[c as usize].next_sibling;
                }
                -1
            }
            int_op::CHILDREN_SIZE => {
                let mut n = 0i32;
                let mut cur = doc.nodes[nid as usize].first_child;
                while let Some(c) = cur {
                    if doc.is_elem(c) {
                        n += 1;
                    }
                    cur = doc.nodes[c as usize].next_sibling;
                }
                n
            }
            int_op::CHILD_NODE_SIZE => {
                let mut n = 0i32;
                let mut cur = doc.nodes[nid as usize].first_child;
                while let Some(c) = cur {
                    n += 1;
                    cur = doc.nodes[c as usize].next_sibling;
                }
                n
            }
            int_op::GET_BY_ID => {
                let mut stack = vec![nid];
                while let Some(cur) = stack.pop() {
                    if doc.raw_attr(cur, "id") == Some(arg) {
                        return cur as i32;
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                -1
            }
            int_op::HAS_ATTR => i32::from(doc.has_attr(nid, arg)),
            int_op::HAS_CLASS => i32::from(doc.has_class(nid, arg)),
            int_op::IS_BLOCK => i32::from(doc.elem_tag(nid).is_some_and(is_block_tag)),
            int_op::HAS_TEXT => i32::from(!doc.text(nid).is_empty()),
            int_op::ELEM_SIB_INDEX => doc.elem_sibling_index(nid),
            int_op::REMOVE => {
                doc.detach(nid);
                1
            }
            int_op::EMPTY => {
                doc.nodes[nid as usize].first_child = None;
                doc.nodes[nid as usize].last_child = None;
                1
            }
            int_op::REMOVE_ATTR => {
                if let NodeKind::Element { attrs, .. } = &mut doc.nodes[nid as usize].kind {
                    attrs.retain(|(k, _)| !k.eq_ignore_ascii_case(arg));
                }
                1
            }
            int_op::ADD_CLASS | int_op::REMOVE_CLASS | int_op::TOGGLE_CLASS => {
                let want = arg.trim();
                if !want.is_empty() {
                    if let NodeKind::Element { attrs, .. } = &mut doc.nodes[nid as usize].kind {
                        let existing = attrs
                            .iter()
                            .position(|(k, _)| k.eq_ignore_ascii_case("class"));
                        let mut classes: Vec<String> = existing
                            .map(|i| attrs[i].1.split_ascii_whitespace().map(str::to_string).collect())
                            .unwrap_or_default();
                        let pos = classes.iter().position(|c| c.eq_ignore_ascii_case(want));
                        match op {
                            int_op::ADD_CLASS => {
                                if pos.is_none() {
                                    classes.push(want.to_string());
                                }
                            }
                            int_op::REMOVE_CLASS => {
                                if let Some(p) = pos {
                                    classes.remove(p);
                                }
                            }
                            int_op::TOGGLE_CLASS => {
                                if let Some(p) = pos {
                                    classes.remove(p);
                                } else {
                                    classes.push(want.to_string());
                                }
                            }
                            _ => {}
                        }
                        let joined = classes.join(" ");
                        if let Some(i) = existing {
                            if joined.is_empty() {
                                attrs.remove(i);
                            } else {
                                attrs[i].1 = joined;
                            }
                        } else if !joined.is_empty() {
                            attrs.push(("class".into(), joined));
                        }
                    }
                }
                1
            }
            int_op::UNWRAP => {
                let Some(_) = doc.nodes[nid as usize].parent else { return -1 };
                let first_child = doc.nodes[nid as usize].first_child;
                while let Some(c) = doc.nodes[nid as usize].first_child {
                    doc.insert_before(nid, c);
                }
                doc.detach(nid);
                first_child.filter(|&c| doc.is_elem(c)).map_or(-1, |c| c as i32)
            }
            int_op::APPEND_ELEMENT | int_op::PREPEND_ELEMENT => {
                let tag = arg.to_ascii_lowercase();
                let new_el = doc.alloc(NodeKind::Element {
                    qual: QualName::new(None, ns!(html), LocalName::from(tag.as_str())),
                    tag,
                    attrs: Vec::new(),
                });
                if op == int_op::APPEND_ELEMENT {
                    doc.append_child(nid, new_el);
                } else {
                    doc.prepend_child(nid, new_el);
                }
                new_el as i32
            }
            _ => -2,
        }
    }

    pub fn ids_op(&mut self, doc_id: i32, nodes: &[i32], op: i32, arg: &str) -> Option<Vec<i32>> {
        if nodes.is_empty() {
            return Some(Vec::new());
        }
        match op {
            ids_op::SELECT => {
                let sel = self.compile_selector(arg)?;
                let doc = self.docs.get(&doc_id)?;
                if nodes.len() == 1 {
                    let nid = nodes[0];
                    if nid < 0 || (nid as usize) >= doc.nodes.len() {
                        return None;
                    }
                    return Some(doc.select_all(nid as u32, &sel));
                }
                // Multi-root `Elements.select(css)`: union deduplicated while preserving order.
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                for &nid in nodes {
                    if nid < 0 || (nid as usize) >= doc.nodes.len() {
                        return None;
                    }
                    for m in doc.select_all(nid as u32, &sel) {
                        if seen.insert(m) {
                            out.push(m);
                        }
                    }
                }
                return Some(out);
            }
            ids_op::NOT_SELECTOR => {
                let sel = self.compile_selector(arg)?;
                let doc = self.docs.get(&doc_id)?;
                let mut out = Vec::with_capacity(nodes.len());
                for &nid in nodes {
                    if nid < 0 || (nid as usize) >= doc.nodes.len() {
                        return None;
                    }
                    if !doc.matches_list(0, nid as u32, &sel) {
                        out.push(nid);
                    }
                }
                return Some(out);
            }
            ids_op::NEXT_MATCHING | ids_op::PREV_MATCHING => {
                let sel = if arg.is_empty() { None } else { Some(self.compile_selector(arg)?) };
                let doc = self.docs.get(&doc_id)?;
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                for &nid in nodes {
                    if nid < 0 || (nid as usize) >= doc.nodes.len() {
                        return None;
                    }
                    let sib = if op == ids_op::NEXT_MATCHING {
                        doc.next_elem_sibling(nid as u32)
                    } else {
                        doc.prev_elem_sibling(nid as u32)
                    };
                    if let Some(s) = sib {
                        if sel.as_ref().map_or(true, |l| doc.matches_list(0, s, l)) && seen.insert(s as i32) {
                            out.push(s as i32);
                        }
                    }
                }
                return Some(out);
            }
            _ => {}
        }

        let doc = self.docs.get(&doc_id)?;
        let nid = nodes[0];
        if nid < 0 || (nid as usize) >= doc.nodes.len() {
            return None;
        }
        let u = nid as u32;
        match op {
            ids_op::CHILDREN => Some(doc.children_elems(u)),
            ids_op::PARENTS => {
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                for &n in nodes {
                    if n < 0 || (n as usize) >= doc.nodes.len() {
                        return None;
                    }
                    let mut p = doc.parent_elem(n as u32);
                    while let Some(cur) = p {
                        if seen.insert(cur as i32) {
                            out.push(cur as i32);
                        }
                        p = doc.parent_elem(cur);
                    }
                }
                Some(out)
            }
            ids_op::PREV_ELEM_SIBS => {
                let mut out = Vec::new();
                let mut cur = doc.prev_elem_sibling(u);
                while let Some(s) = cur {
                    out.push(s as i32);
                    cur = doc.prev_elem_sibling(s);
                }
                Some(out)
            }
            ids_op::NEXT_ELEM_SIBS => {
                let mut out = Vec::new();
                let mut cur = doc.next_elem_sibling(u);
                while let Some(s) = cur {
                    out.push(s as i32);
                    cur = doc.next_elem_sibling(s);
                }
                Some(out)
            }
            ids_op::SIBLING_ELEMS => {
                let Some(parent) = doc.parent_node_any(u) else {
                    return Some(Vec::new());
                };
                let mut out = Vec::new();
                let mut cur = doc.nodes[parent as usize].first_child;
                while let Some(c) = cur {
                    if c != u && doc.is_elem(c) {
                        out.push(c as i32);
                    }
                    cur = doc.nodes[c as usize].next_sibling;
                }
                Some(out)
            }
            ids_op::BY_TAG => {
                let want = arg.to_ascii_lowercase();
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.is_elem(cur) && (want == "*" || doc.elem_tag(cur) == Some(want.as_str())) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::BY_CLASS => {
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.has_class(cur, arg) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::BY_ATTR => {
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.raw_attr(cur, arg).is_some() {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::BY_ATTR_VAL => {
                let (k, v) = arg.split_once('\x1f')?;
                let v_low = v.trim().to_ascii_lowercase();
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.raw_attr(cur, k).is_some_and(|got| got.trim().to_ascii_lowercase() == v_low) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::CONTAINING_TEXT => {
                let sub = normalise_ws_lower(arg);
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.is_elem(cur) && doc.text(cur).to_lowercase().contains(sub.as_str()) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::CONTAINING_OWN_TEXT => {
                let sub = normalise_ws_lower(arg);
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.is_elem(cur) && doc.own_text(cur).to_lowercase().contains(sub.as_str()) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            ids_op::ALL_ELEMENTS => {
                let mut out = Vec::new();
                let mut stack = vec![u];
                while let Some(cur) = stack.pop() {
                    if doc.is_elem(cur) {
                        out.push(cur as i32);
                    }
                    let mut ch = doc.nodes[cur as usize].last_child;
                    while let Some(c) = ch {
                        if doc.is_elem(c) {
                            stack.push(c);
                        }
                        ch = doc.nodes[c as usize].prev_sibling;
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    pub fn str_op(&mut self, doc_id: i32, node_id: i32, op: i32, arg1: &str, arg2: &str) -> Option<String> {
        if op == str_op::UNESCAPE_ENTITIES {
            return Some(unescape_entities(arg1, arg2 == "1"));
        }
        if node_id < 0 {
            return None;
        }
        let nid = node_id as u32;
        let doc = self.docs.get_mut(&doc_id)?;
        if (nid as usize) >= doc.nodes.len() {
            return None;
        }
        match op {
            str_op::ATTR => Some(doc.attr(nid, arg1)),
            str_op::ABS_URL => Some(doc.abs_url(nid, arg1)),
            str_op::TEXT => Some(doc.text(nid)),
            str_op::OWN_TEXT => Some(doc.own_text(nid)),
            str_op::WHOLE_TEXT => Some(doc.whole_text(nid)),
            str_op::WHOLE_OWN_TEXT => Some(doc.whole_own_text(nid)),
            str_op::DATA => Some(doc.data(nid)),
            str_op::INNER_HTML => Some(doc.inner_html(nid)),
            str_op::OUTER_HTML => Some(doc.outer_html(nid)),
            str_op::TAG_NAME => Some(if nid == 0 {
                "#root".into()
            } else {
                doc.elem_tag(nid).unwrap_or("").to_string()
            }),
            str_op::NORMAL_NAME => Some(if nid == 0 {
                "#root".into()
            } else {
                doc.elem_tag(nid).unwrap_or("").to_string()
            }),
            str_op::ID => Some(doc.raw_attr(nid, "id").unwrap_or("").to_string()),
            str_op::CLASS_NAME => Some(doc.raw_attr(nid, "class").unwrap_or("").trim().to_string()),
            str_op::VAL => {
                if doc.elem_tag(nid) == Some("textarea") {
                    Some(doc.text(nid))
                } else {
                    Some(doc.raw_attr(nid, "value").unwrap_or("").to_string())
                }
            }
            str_op::TITLE => Some(
                doc.find_first_tag(0, "title")
                    .map(|t| {
                        let raw = doc.text(t);
                        let mut out = String::with_capacity(raw.len());
                        append_normalised_whitespace(&mut out, &raw, true);
                        trim_ascii_whitespace(&out).to_string()
                    })
                    .unwrap_or_default(),
            ),
            str_op::LOCATION => Some(doc.location.clone()),
            str_op::BASE_URI => Some(doc.effective_base_uri().to_string()),
            str_op::SET_ATTR => {
                if let NodeKind::Element { attrs, .. } = &mut doc.nodes[nid as usize].kind {
                    if let Some((_, v)) = attrs.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(arg1)) {
                        *v = arg2.to_string();
                    } else {
                        attrs.push((arg1.to_ascii_lowercase(), arg2.to_string()));
                    }
                }
                Some(String::new())
            }
            str_op::SET_TEXT => {
                doc.nodes[nid as usize].first_child = None;
                doc.nodes[nid as usize].last_child = None;
                let t = doc.alloc(NodeKind::Text(arg1.to_string()));
                doc.append_child(nid, t);
                Some(String::new())
            }
            str_op::SET_HTML | str_op::APPEND_HTML | str_op::PREPEND_HTML | str_op::BEFORE_HTML | str_op::AFTER_HTML => {
                doc.splice_fragment_html(nid, arg1, op);
                Some(String::new())
            }
            str_op::ATTRS_SERIALIZED => Some(doc.serialize_attrs(nid)),
            str_op::CHILD_NODES_SERIALIZED => Some(doc.serialize_child_nodes(nid)),
            str_op::NEXT_SIBLING_SERIALIZED => {
                let next = doc.nodes[nid as usize].next_sibling?;
                let parent_is_data = doc.nodes[nid as usize].parent.and_then(|p| doc.elem_tag(p)).is_some_and(is_data_tag);
                Some(doc.serialize_node_ref(next, parent_is_data))
            }
            str_op::PREV_SIBLING_SERIALIZED => {
                let prev = doc.nodes[nid as usize].prev_sibling?;
                let parent_is_data = doc.nodes[nid as usize].parent.and_then(|p| doc.elem_tag(p)).is_some_and(is_data_tag);
                Some(doc.serialize_node_ref(prev, parent_is_data))
            }
            str_op::SET_BASE_URI => {
                doc.base_uri = arg1.to_string();
                Some(String::new())
            }
            str_op::SET_TAG_NAME => {
                let lower = arg1.to_ascii_lowercase();
                if let NodeKind::Element { qual, tag, .. } = &mut doc.nodes[nid as usize].kind {
                    *qual = QualName::new(None, ns!(html), LocalName::from(lower.as_str()));
                    *tag = lower;
                }
                Some(String::new())
            }
            str_op::SET_VAL => {
                if doc.elem_tag(nid) == Some("textarea") {
                    doc.nodes[nid as usize].first_child = None;
                    doc.nodes[nid as usize].last_child = None;
                    let t = doc.alloc(NodeKind::Text(arg1.to_string()));
                    doc.append_child(nid, t);
                } else if let NodeKind::Element { attrs, .. } = &mut doc.nodes[nid as usize].kind {
                    if let Some((_, v)) = attrs.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("value")) {
                        *v = arg1.to_string();
                    } else {
                        attrs.push(("value".into(), arg1.to_string()));
                    }
                }
                Some(String::new())
            }
            _ => None,
        }
    }
}

// ================================================================================================
// Text, URL, and HTML Tag Helpers (matching Jsoup semantics)
// ================================================================================================

fn push_len_prefixed(out: &mut String, s: &str) {
    use std::fmt::Write;
    let utf16_len = if s.is_ascii() { s.len() } else { s.encode_utf16().count() };
    let _ = write!(out, "{utf16_len}:");
    out.push_str(s);
}

fn strip_control_chars(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| b <= 0x1f) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if (ch as u32) > 0x1f {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

fn has_valid_uri_scheme(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(colon) = bytes.iter().position(|&b| b == b':') else {
        return false;
    };
    if colon == 0 || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    bytes[1..colon]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn resolve_url(base_uri: &str, rel_url: &str) -> String {
    let rel = strip_control_chars(rel_url.trim());
    let rel = rel.as_ref();
    if rel.is_empty() {
        return String::new();
    }
    let base = strip_control_chars(base_uri.trim());
    let base = base.as_ref();
    if base.is_empty() {
        return if has_valid_uri_scheme(rel) {
            Url::parse(rel).map(|u| u.into()).unwrap_or_else(|_| rel.to_string())
        } else {
            String::new()
        };
    }
    let Ok(base_parsed) = Url::parse(base) else {
        return if has_valid_uri_scheme(rel) {
            Url::parse(rel).map(|u| u.into()).unwrap_or_else(|_| rel.to_string())
        } else {
            String::new()
        };
    };
    // Jsoup workaround: `?query` resolves against the full base path, not stripping last segment (URL::join already does this!).
    base_parsed.join(rel).map(|u| u.into()).unwrap_or_default()
}

fn is_jsoup_ws(c: char) -> bool {
    // Matches Jsoup StringUtil.isActuallyWhitespace: ASCII whitespace + NBSP (U+00A0).
    matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r' | '\u{00A0}')
}

fn is_jsoup_invisible(c: char) -> bool {
    // Matches Jsoup StringUtil.isInvisibleChar: zero-width space (U+200B) and soft hyphen (U+00AD).
    matches!(c, '\u{200B}' | '\u{00AD}')
}

fn last_char_is_whitespace(s: &str) -> bool {
    s.chars().next_back().is_some_and(is_jsoup_ws)
}

fn trim_ascii_whitespace(s: &str) -> &str {
    s.trim_matches(is_jsoup_ws)
}

fn append_normalised_whitespace(out: &mut String, s: &str, strip_leading: bool) {
    let mut last_was_white = false;
    let mut reached_non_white = false;
    for ch in s.chars() {
        if is_jsoup_ws(ch) {
            if (strip_leading && !reached_non_white) || last_was_white {
                continue;
            }
            out.push(' ');
            last_was_white = true;
        } else if !is_jsoup_invisible(ch) {
            out.push(ch);
            last_was_white = false;
            reached_non_white = true;
        }
    }
}

fn normalise_ws_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    append_normalised_whitespace(&mut out, s, false);
    out.to_lowercase()
}

fn is_data_tag(tag: &str) -> bool {
    matches!(tag, "script" | "style")
}

fn is_rawtext_tag(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext")
}

fn preserves_whitespace(tag: &str) -> bool {
    matches!(tag, "pre" | "plaintext" | "title" | "textarea")
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input"
            | "link" | "meta" | "param" | "source" | "track" | "wbr"
    )
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html" | "head" | "body" | "frameset" | "script" | "noscript" | "style" | "meta" | "link" | "title"
            | "frame" | "noframes" | "section" | "nav" | "aside" | "hgroup" | "header" | "footer" | "p"
            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "pre" | "div" | "blockquote" | "hr"
            | "address" | "figure" | "figcaption" | "form" | "fieldset" | "ins" | "del" | "dl" | "dt" | "dd"
            | "li" | "table" | "caption" | "thead" | "tfoot" | "tbody" | "colgroup" | "col" | "tr" | "th"
            | "td" | "video" | "audio" | "canvas" | "details" | "menu" | "plaintext" | "template" | "article"
            | "main" | "svg" | "math" | "center" | "dir" | "applet" | "marquee" | "listing"
    )
}

fn escape_html_text(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{00A0}' => out.push_str("&nbsp;"),
            _ => out.push(ch),
        }
    }
}

fn escape_html_attr(s: &str, out: &mut String) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\u{00A0}' => out.push_str("&nbsp;"),
            _ => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_html5_noscript_script_and_whitespace() {
        let html = br#"<!doctype html>
        <html><head><title>  Hello   World </title></head>
        <body>
          <div class="Card active" id="main">
            <p>Line   one</p><p>Line&nbsp;two</p>
            <noscript><img data-src="/img/1.jpg" src="/lazy.png"></noscript>
            <script>var x = "a < b & c";</script>
            <a href="/chapters/123?foo=1">  Ch. 123 </a>
          </div>
        </body></html>"#;
        let mut store = HtmlStore::default();
        let doc = store.parse(html, "https://site.example/series/abc/", 0);
        assert_eq!(store.str_op(doc, 0, str_op::TITLE, "", "").as_deref(), Some("Hello World"));
        let main = store.int_op(doc, 0, int_op::SELECT_FIRST, "div.card#main");
        assert!(main > 0);
        // Script text is excluded from text() and returned by data(); &nbsp; normalizes to ' ' like Jsoup.
        assert_eq!(
            store.str_op(doc, main, str_op::TEXT, "", "").as_deref(),
            Some("Line one Line two Ch. 123")
        );
        let script = store.int_op(doc, 0, int_op::SELECT_FIRST, "script");
        assert_eq!(store.str_op(doc, script, str_op::DATA, "", "").as_deref(), Some("var x = \"a < b & c\";"));
        assert_eq!(store.str_op(doc, script, str_op::TEXT, "", "").as_deref(), Some(""));
        // Noscript children are real elements (scripting_enabled = false, matching Jsoup).
        let img = store.int_op(doc, 0, int_op::SELECT_FIRST, "noscript > img[data-src]");
        assert!(img > 0);
        assert_eq!(
            store.str_op(doc, img, str_op::ATTR, "abs:data-src", "").as_deref(),
            Some("https://site.example/img/1.jpg")
        );
        let a = store.int_op(doc, main, int_op::SELECT_FIRST, "a");
        assert_eq!(
            store.str_op(doc, a, str_op::ABS_URL, "href", "").as_deref(),
            Some("https://site.example/chapters/123?foo=1")
        );
    }

    #[test]
    fn jsoup_css_selectors_and_mutations() {
        let html = br#"
        <div id="list">
          <div class="row" data-num="10"><a href="/c/10"><span>Chapter 10</span></a><time datetime="2025-01-01">Jan</time></div>
          <div class="row" data-num="9"><a href="/c/9"><span>Chapter 9</span></a><time datetime="2024-12-31">Dec</time></div>
          <div class="row special" data-num="8"><a href="/c/8"><span>Extra Bonus</span></a></div>
        </div>"#;
        let mut store = HtmlStore::default();
        let doc = store.parse(html, "https://weebcentral.com/series/1/full-chapter-list", 0);

        let rows = store.ids_op(doc, &[0], ids_op::SELECT, "#list > div.row").unwrap();
        assert_eq!(rows.len(), 3);
        // Leading `>` relative to an element
        let direct_a = store.ids_op(doc, &[rows[0]], ids_op::SELECT, "> a").unwrap();
        assert_eq!(direct_a.len(), 1);
        // `:contains`, `:has`, `:not`, `[attr~=regex]`, `[^prefix]`, `:eq`, `:nth-child`
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row:contains(bonus)").unwrap().len(), 1);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row:has(> time[datetime])").unwrap().len(), 2);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row:not(.special)").unwrap().len(), 2);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div[data-num~=^\\d{2}$]").unwrap().len(), 1);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div[^data-]").unwrap().len(), 3);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row:eq(1)").unwrap(), vec![rows[1]]);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row:nth-child(odd)").unwrap(), vec![rows[0], rows[2]]);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "a + time").unwrap().len(), 2);
        // In-arena mutation: remove `.special`, verify remaining count
        assert_eq!(store.int_op(doc, rows[2], int_op::REMOVE, ""), 1);
        assert_eq!(store.ids_op(doc, &[0], ids_op::SELECT, "div.row").unwrap().len(), 2);
        // Unescape entities
        assert_eq!(
            store.str_op(-1, -1, str_op::UNESCAPE_ENTITIES, "A &amp; B &lt;3 &#x27;", "0").as_deref(),
            Some("A & B <3 '")
        );
    }

    #[test]
    fn parse_body_fragment_wraps_into_body() {
        let mut store = HtmlStore::default();
        let doc = store.parse(b"<p>Hello</p><a href=\"/x\">Link</a>", "https://ex.test/p/", 1);
        let body = store.int_op(doc, 0, int_op::BODY, "");
        assert!(body > 0);
        assert_eq!(store.str_op(doc, body, str_op::TEXT, "", "").as_deref(), Some("Hello Link"));
        let a = store.int_op(doc, body, int_op::SELECT_FIRST, "a");
        assert_eq!(store.str_op(doc, a, str_op::ATTR, "abs:href", "").as_deref(), Some("https://ex.test/x"));
    }
}
