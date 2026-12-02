#![cfg(test)]

use std::borrow::Cow;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use std::path::Path;

use acss::{ElementFacts, Engine, HTML_NAMESPACE, Host, NodeId, Origin, Shared, State};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, ParseOpts, QualName, parse_document};

pub fn parse_html(text: &str) -> Vec<RawNode> {
    let sink = Sink { nodes: RefCell::new(vec![]) };
    sink.plain(None);
    parse_document(sink, ParseOpts::default()).one(StrTendril::from(text))
}

#[derive(Clone)]
pub struct RawNode {
    pub name: QualName,
    pub element: bool,
    pub attrs: Vec<(String, String, String)>,
    pub text: Option<String>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub template: Option<usize>,
}

pub struct Sink {
    pub nodes: RefCell<Vec<RawNode>>,
}

impl Sink {
    pub fn push(&self, node: RawNode) -> usize {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(node);
        nodes.len() - 1
    }

    pub fn plain(&self, text: Option<String>) -> usize {
        self.push(RawNode {
            name: QualName::new(None, "".into(), "".into()),
            element: false,
            attrs: vec![],
            text,
            parent: None,
            children: vec![],
            template: None,
        })
    }

    pub fn detach(&self, node: usize) {
        let mut nodes = self.nodes.borrow_mut();
        if let Some(parent) = nodes[node].parent.take() {
            nodes[parent].children.retain(|c| *c != node);
        }
    }

    pub fn insert(&self, parent: usize, index: Option<usize>, child: NodeOrText<usize>) {
        let id = match child {
            NodeOrText::AppendNode(n) => n,
            NodeOrText::AppendText(text) => {
                let last = {
                    let nodes = self.nodes.borrow();
                    let at = index.unwrap_or(nodes[parent].children.len());
                    at.checked_sub(1).and_then(|i| nodes[parent].children.get(i).copied()).filter(|c| nodes[*c].text.is_some() && !nodes[*c].element)
                };
                if let Some(prev) = last {
                    self.nodes.borrow_mut()[prev].text.as_mut().unwrap().push_str(&text);
                    return;
                }
                self.plain(Some(text.to_string()))
            }
        };
        self.detach(id);
        let mut nodes = self.nodes.borrow_mut();
        nodes[id].parent = Some(parent);
        let at = index.unwrap_or(nodes[parent].children.len());
        nodes[parent].children.insert(at, id);
    }
}

impl TreeSink for Sink {
    type Handle = usize;
    type Output = Vec<RawNode>;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Vec<RawNode> {
        self.nodes.into_inner()
    }
    fn parse_error(&self, _: Cow<'static, str>) {}
    fn get_document(&self) -> usize {
        0
    }
    fn elem_name<'a>(&'a self, target: &'a usize) -> Ref<'a, QualName> {
        Ref::map(self.nodes.borrow(), |n| &n[*target].name)
    }
    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> usize {
        let template = if flags.template { Some(self.plain(None)) } else { None };
        let attrs = attrs.into_iter().map(|a| (a.name.ns.to_string(), a.name.local.to_string(), a.value.to_string())).collect();
        self.push(RawNode { name, element: true, attrs, text: None, parent: None, children: vec![], template })
    }
    fn create_comment(&self, _: StrTendril) -> usize {
        self.plain(None)
    }
    fn create_pi(&self, _: StrTendril, _: StrTendril) -> usize {
        self.plain(None)
    }
    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        self.insert(*parent, None, child);
    }
    fn append_based_on_parent_node(&self, element: &usize, prev: &usize, child: NodeOrText<usize>) {
        if self.nodes.borrow()[*element].parent.is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev, child);
        }
    }
    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}
    fn get_template_contents(&self, target: &usize) -> usize {
        self.nodes.borrow()[*target].template.unwrap_or(*target)
    }
    fn same_node(&self, x: &usize, y: &usize) -> bool {
        x == y
    }
    fn set_quirks_mode(&self, _: QuirksMode) {}
    fn append_before_sibling(&self, sibling: &usize, child: NodeOrText<usize>) {
        let (parent, index) = {
            let nodes = self.nodes.borrow();
            let parent = nodes[*sibling].parent.unwrap();
            (parent, nodes[parent].children.iter().position(|c| c == sibling).unwrap())
        };
        self.insert(parent, Some(index), child);
    }
    fn add_attrs_if_missing(&self, target: &usize, attrs: Vec<Attribute>) {
        let mut nodes = self.nodes.borrow_mut();
        for a in attrs {
            let (ns, local) = (a.name.ns.to_string(), a.name.local.to_string());
            if !nodes[*target].attrs.iter().any(|(n, l, _)| *n == ns && *l == local) {
                nodes[*target].attrs.push((ns, local, a.value.to_string()));
            }
        }
    }
    fn remove_from_parent(&self, target: &usize) {
        self.detach(*target);
    }
    fn reparent_children(&self, node: &usize, new_parent: &usize) {
        let kids = std::mem::take(&mut self.nodes.borrow_mut()[*node].children);
        for k in kids {
            self.nodes.borrow_mut()[k].parent = None;
            self.append(new_parent, NodeOrText::AppendNode(k));
        }
    }
}

#[derive(Clone)]
pub struct Node {
    pub element: bool,
    pub ns: String,
    pub local: String,
    pub attrs: Vec<(String, String, String)>,
    pub text: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub state: State,
}

pub struct Nodes {
    pub nodes: Vec<Node>,
    pub document: usize,
    pub templates: HashMap<usize, usize>,
}

pub struct Dom {
    pub tree: Nodes,
    pub engine: Engine,
}

impl Deref for Dom {
    type Target = Nodes;

    fn deref(&self) -> &Nodes {
        &self.tree
    }
}

impl DerefMut for Dom {
    fn deref_mut(&mut self) -> &mut Nodes {
        &mut self.tree
    }
}

pub fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

pub fn index(n: NodeId) -> usize {
    (n.as_u64() & 0xffff_ffff) as usize
}

impl Dom {
    pub fn load(raw: Vec<RawNode>) -> Dom {
        Dom::load_with(raw, Engine::new())
    }

    pub fn load_with(raw: Vec<RawNode>, engine: Engine) -> Dom {
        let nodes = raw
            .iter()
            .map(|r| Node {
                element: r.element,
                ns: r.name.ns.to_string(),
                local: r.name.local.to_string(),
                attrs: r.attrs.clone(),
                text: r.text.clone().unwrap_or_default(),
                parent: None,
                children: vec![],
                state: State::empty(),
            })
            .collect();
        let templates = raw.iter().enumerate().filter_map(|(i, r)| r.template.map(|t| (i, t))).collect();
        let mut dom = Dom { tree: Nodes { nodes, document: 0, templates }, engine };
        for (i, node) in raw.iter().enumerate() {
            if node.element {
                dom.created(i);
            }
        }
        let mut stack = vec![0usize];
        while let Some(parent) = stack.pop() {
            for &child in &raw[parent].children {
                dom.append(parent, child);
                stack.push(child);
            }
            if let Some(t) = raw[parent].template {
                stack.push(t);
            }
        }
        dom
    }

    pub fn restyle(&mut self) {
        self.engine.restyle(&self.tree);
    }

    pub fn created(&mut self, i: usize) {
        let n = self.nodes[i].clone();
        self.engine.create(id(i), &n.ns, &n.local).unwrap();
        for (ns, local, value) in &n.attrs {
            self.engine.attribute_changed(id(i), ns, local, None, Some(value)).unwrap();
        }
        let dom_id = self.attr_value(i, "", "id").map(str::to_owned);
        let class = self.attr_value(i, "", "class").map(str::to_owned);
        self.engine.set_id(id(i), dom_id.as_deref()).unwrap();
        self.engine.set_classes(id(i), class.as_deref()).unwrap();
    }

    pub fn append(&mut self, parent: usize, child: usize) {
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
        if self.is_element(child) {
            if self.is_element(parent) {
                self.engine.insert(id(child), id(parent), None).unwrap();
            } else if parent == self.document {
                self.engine.set_document_element(Some(id(child))).unwrap();
            }
        } else if self.is_element(parent) {
            let count = self.text_count(parent);
            self.engine.set_text_children(id(parent), count).unwrap();
        }
    }

    pub fn create(&mut self, ns: &str, local: &str) -> usize {
        self.nodes.push(Node {
            element: true,
            ns: ns.into(),
            local: local.into(),
            attrs: vec![],
            text: String::new(),
            parent: None,
            children: vec![],
            state: State::empty(),
        });
        let i = self.nodes.len() - 1;
        self.created(i);
        i
    }

    pub fn fragment(&mut self) -> usize {
        self.nodes.push(Node {
            element: false,
            ns: String::new(),
            local: String::new(),
            attrs: vec![],
            text: String::new(),
            parent: None,
            children: vec![],
            state: State::empty(),
        });
        self.nodes.len() - 1
    }

    pub fn set_attr(&mut self, i: usize, ns: &str, local: &str, value: &str) {
        let attrs = &mut self.nodes[i].attrs;
        attrs.retain(|(n, l, _)| !(n == ns && l == local));
        attrs.push((ns.into(), local.into(), value.into()));
        self.engine.attribute_changed(id(i), ns, local, None, Some(value)).unwrap();
        if ns.is_empty() && local == "id" {
            self.engine.set_id(id(i), Some(value)).unwrap();
        }
        if ns.is_empty() && local == "class" {
            self.engine.set_classes(id(i), Some(value)).unwrap();
        }
    }

    pub fn remove_attr(&mut self, i: usize, ns: &str, local: &str) {
        let attrs = &mut self.nodes[i].attrs;
        let old = attrs.iter().position(|(n, l, _)| n == ns && l == local).map(|at| attrs.remove(at).2);
        self.engine.attribute_changed(id(i), ns, local, old.as_deref(), None).unwrap();
        if ns.is_empty() && local == "id" {
            self.engine.set_id(id(i), None).unwrap();
        }
        if ns.is_empty() && local == "class" {
            self.engine.set_classes(id(i), None).unwrap();
        }
    }

    pub fn set_state(&mut self, i: usize, state: State) {
        self.nodes[i].state = state;
        self.engine.replace_state(id(i), state).unwrap();
    }

    pub fn clone_tree(&mut self, i: usize) -> usize {
        let mut copy = self.nodes[i].clone();
        copy.parent = None;
        copy.children = vec![];
        let kids = self.nodes[i].children.clone();
        self.nodes.push(copy);
        let new = self.nodes.len() - 1;
        if self.nodes[new].element {
            self.created(new);
            let mut state = self.nodes[new].state;
            state.set(State::TARGET, false);
            self.set_state(new, state);
        }
        for k in kids {
            let c = self.clone_tree(k);
            self.append(new, c);
        }
        new
    }

    pub fn html_states(&mut self, root: usize) {
        let mut all = vec![root];
        self.descendants(root, &mut all);
        for i in all {
            if !self.is_element(i) || self.nodes[i].ns != HTML_NAMESPACE {
                continue;
            }
            let local = self.nodes[i].local.clone();
            let has = |d: &Dom, a: &str| d.attr_value(i, "", a).is_some();
            let mut state = State::empty();
            if matches!(local.as_str(), "a" | "area") && has(self, "href") {
                state = state.union(State::LINK);
            }
            if (local == "input"
                && has(self, "checked")
                && matches!(self.attr_value(i, "", "type"), Some(t) if t.eq_ignore_ascii_case("checkbox") || t.eq_ignore_ascii_case("radio")))
                || (local == "option" && has(self, "selected"))
            {
                state = state.union(State::CHECKED);
            }
            if matches!(local.as_str(), "details" | "dialog") && has(self, "open") {
                state = state.union(State::OPEN);
            }
            if matches!(local.as_str(), "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset") {
                state = state.union(if has(self, "disabled") || self.in_disabled_fieldset(i) { State::DISABLED } else { State::ENABLED });
            }
            self.set_state(i, state);
        }
    }
}

impl Nodes {
    pub fn is_element(&self, i: usize) -> bool {
        self.nodes.get(i).is_some_and(|n| n.element)
    }

    pub fn attr_value(&self, i: usize, ns: &str, local: &str) -> Option<&str> {
        self.nodes[i].attrs.iter().find(|(n, l, _)| n == ns && l == local).map(|(_, _, v)| v.as_str())
    }

    pub fn text_count(&self, i: usize) -> u32 {
        self.nodes[i].children.iter().filter(|c| !self.nodes[**c].element && !self.nodes[**c].text.is_empty()).count() as u32
    }

    pub fn template_contents(&self, i: usize) -> Option<usize> {
        self.templates.get(&i).copied()
    }

    pub fn descendants(&self, i: usize, out: &mut Vec<usize>) {
        for &c in &self.nodes[i].children {
            out.push(c);
            self.descendants(c, out);
        }
    }

    pub fn by_id(&self, i: usize, wanted: &str) -> Option<usize> {
        let mut all = vec![i];
        self.descendants(i, &mut all);
        all.into_iter().find(|n| self.is_element(*n) && self.attr_value(*n, "", "id") == Some(wanted))
    }

    pub fn element_children(&self, i: usize) -> Vec<NodeId> {
        self.nodes[i].children.iter().copied().filter(|c| self.is_element(*c)).map(id).collect()
    }

    pub fn in_disabled_fieldset(&self, i: usize) -> bool {
        let mut child = i;
        let mut cursor = self.nodes[i].parent;
        while let Some(p) = cursor {
            if self.is_element(p) && self.nodes[p].local == "fieldset" && self.attr_value(p, "", "disabled").is_some() {
                let first_legend = self.nodes[p].children.iter().copied().find(|c| self.is_element(*c) && self.nodes[*c].local == "legend");
                return first_legend != Some(child);
            }
            child = p;
            cursor = self.nodes[p].parent;
        }
        false
    }
}

impl Host for Nodes {
    fn document_element(&self) -> Option<NodeId> {
        self.nodes[self.document].children.iter().copied().find(|c| self.is_element(*c)).map(id)
    }
    fn elements(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).filter(|i| self.is_element(*i)).map(id).collect()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let i = index(node);
        let n = self.nodes.get(i).filter(|n| n.element)?;
        Some(ElementFacts {
            namespace: &n.ns,
            local: &n.local,
            id: self.attr_value(i, "", "id"),
            class: self.attr_value(i, "", "class"),
            attributes: n.attrs.iter().map(|(ns, l, _)| (ns.as_str(), l.as_str())).collect(),
            state: n.state,
            text_children: self.text_count(i),
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.element_children(index(node))
    }
    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str> {
        self.nodes.get(index(node))?.attrs.iter().find(|(n, l, _)| l == local && namespace.is_none_or(|w| w == n)).map(|(_, _, v)| v.as_str())
    }
}

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

pub fn load_wpt_page(wpt: &Path, file: &Path, ua: Option<&Shared>) -> Option<(Dom, usize)> {
    load_wpt_page_into(wpt, file, ua.map_or_else(Engine::new, Engine::with_shared))
}

pub fn load_wpt_page_into(wpt: &Path, file: &Path, engine: Engine) -> Option<(Dom, usize)> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut dom = Dom::load_with(parse_html(&text), engine);
    let served = file.strip_prefix(wpt).ok().map(|p| format!("http://web-platform.test:8000/{}", p.to_string_lossy()));
    dom.engine.set_base_url(served.as_deref());
    let root = dom.document_element().map(index)?;
    dom.html_states(root);
    let mut all = vec![root];
    dom.descendants(root, &mut all);
    for i in all {
        if !dom.is_element(i) {
            continue;
        }
        let html = dom.nodes[i].ns == HTML_NAMESPACE;
        let local = dom.nodes[i].local.clone();
        if local == "style" && (html || dom.nodes[i].ns == SVG_NAMESPACE) {
            let css: String = dom.nodes[i].children.iter().map(|c| dom.nodes[*c].text.clone()).collect();
            let media = dom.attr_value(i, "", "media").unwrap_or("").to_owned();
            dom.engine.add_sheet(&css, Origin::Author, &media, None);
        } else if html
            && local == "link"
            && dom.attr_value(i, "", "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")))
            && let Some(href) = dom.attr_value(i, "", "href")
        {
            let path = if let Some(rest) = href.strip_prefix('/') { wpt.join(rest) } else { file.parent().map(|d| d.join(href)).unwrap_or_default() };
            if let Ok(css) = std::fs::read_to_string(&path) {
                dom.engine.add_sheet(&css, Origin::Author, "", None);
            }
        }
        if let Some(style) = dom.attr_value(i, "", "style").map(str::to_owned) {
            dom.engine.set_inline_style(id(i), Some(&style)).unwrap();
        }
    }
    Some((dom, root))
}
