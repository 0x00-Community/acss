use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::atom::{Atom, Atoms};
use crate::limits;
use crate::selectors::{Ctx, ParseContext, SelectorList, matches_list, parse_list};
use crate::tree::{Element, NodeId, State, Tree};

pub const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    UnknownNode,
    SlotTaken,
    HasParent,
    NoParent,
    NotChild,
    Cycle,
}

pub struct ElementFacts<'a> {
    pub namespace: &'a str,
    pub local: &'a str,
    pub id: Option<&'a str>,
    pub class: Option<&'a str>,
    pub attributes: Vec<(&'a str, &'a str)>,
    pub state: State,
    pub text_children: u32,
}

pub trait Host {
    fn document_element(&self) -> Option<NodeId>;
    fn elements(&self) -> Vec<NodeId>;
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>>;
    fn children(&self, node: NodeId) -> Vec<NodeId>;
    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InvalidSelector;

#[derive(Default)]
struct SelectorCache {
    parsed: HashMap<Box<str>, Arc<SelectorList>>,
    order: VecDeque<Box<str>>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Links {
    parent: Option<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
}

struct HostTree {
    nodes: Vec<NodeId>,
    links: HashMap<NodeId, Links>,
    in_document: HashSet<NodeId>,
    root: Option<NodeId>,
}

impl HostTree {
    fn read(host: &impl Host) -> Self {
        let nodes = host.elements();
        let known: HashSet<NodeId> = nodes.iter().copied().collect();
        let mut links: HashMap<NodeId, Links> = HashMap::with_capacity(nodes.len());
        for &node in &nodes {
            let kids: Vec<NodeId> = host.children(node).into_iter().filter(|k| known.contains(k)).collect();
            let entry = links.entry(node).or_default();
            entry.first_child = kids.first().copied();
            entry.last_child = kids.last().copied();
            let mut prev = None;
            let mut iter = kids.iter().copied().peekable();
            while let Some(kid) = iter.next() {
                let link = links.entry(kid).or_default();
                link.parent = Some(node);
                link.prev = prev;
                link.next = iter.peek().copied();
                prev = Some(kid);
            }
        }
        let root = host.document_element().filter(|r| known.contains(r));
        let mut in_document = HashSet::new();
        let mut stack: Vec<NodeId> = root.into_iter().collect();
        while let Some(node) = stack.pop() {
            if !in_document.insert(node) {
                continue;
            }
            let mut child = links.get(&node).and_then(|l| l.first_child);
            while let Some(c) = child {
                stack.push(c);
                child = links.get(&c).and_then(|l| l.next);
            }
        }
        HostTree { nodes, links, in_document, root }
    }

    fn links(&self, node: NodeId) -> Links {
        self.links.get(&node).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Field {
    Missing,
    Extra,
    Parent,
    Siblings,
    Children,
    Name,
    Id,
    Classes,
    Attributes,
    State,
    TextChildren,
    InDocument,
    DocumentElement,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Missing => "missing",
            Field::Extra => "extra",
            Field::Parent => "parent",
            Field::Siblings => "siblings",
            Field::Children => "children",
            Field::Name => "name",
            Field::Id => "id",
            Field::Classes => "classes",
            Field::Attributes => "attributes",
            Field::State => "state",
            Field::TextChildren => "text-children",
            Field::InDocument => "in-document",
            Field::DocumentElement => "document-element",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mismatch {
    pub node: Option<NodeId>,
    pub field: Field,
}

#[derive(Default, Debug)]
pub struct Audit {
    pub elements: usize,
    pub mismatches: usize,
    pub by_field: HashMap<Field, usize>,
    pub examples: Vec<Mismatch>,
}

impl Audit {
    fn record(&mut self, node: Option<NodeId>, field: Field) {
        self.mismatches = self.mismatches.saturating_add(1);
        let count = self.by_field.entry(field).or_insert(0);
        *count = count.saturating_add(1);
        if self.examples.len() < limits::AUDIT_EXAMPLES {
            self.examples.push(Mismatch { node, field });
        }
    }
}

#[derive(Default)]
pub struct Engine {
    atoms: Atoms,
    tree: Tree,
    selectors: SelectorCache,
    broken: bool,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.len() == 0
    }

    pub fn atom_count(&self) -> usize {
        self.atoms.len()
    }

    pub fn contains(&self, node: NodeId) -> bool {
        self.tree.get(node).is_some()
    }

    pub fn is_in_document(&self, node: NodeId) -> bool {
        self.tree.get(node).is_some_and(|e| e.in_document)
    }

    pub fn needs_rebuild(&self) -> bool {
        self.broken
    }

    pub fn create(&mut self, node: NodeId, namespace: &str, local: &str) -> Result<(), Error> {
        if self.tree.slot_taken(node) {
            return Err(Error::SlotTaken);
        }
        let html = namespace == HTML_NAMESPACE;
        let namespace = self.atoms.intern(namespace);
        let local = self.intern_name(html, local);
        self.tree.put(Element {
            id: node,
            parent: None,
            first_child: None,
            last_child: None,
            prev: None,
            next: None,
            namespace,
            local,
            html,
            dom_id: None,
            classes: Vec::new(),
            attributes: Vec::new(),
            state: State::empty(),
            text_children: 0,
            in_document: false,
        });
        Ok(())
    }

    pub fn insert(&mut self, node: NodeId, parent: NodeId, before: Option<NodeId>) -> Result<(), Error> {
        let child = self.tree.get(node).ok_or(Error::UnknownNode)?;
        if child.parent.is_some() || self.tree.document_element == Some(node) {
            return Err(Error::HasParent);
        }
        let parent_element = self.tree.get(parent).ok_or(Error::UnknownNode)?;
        let parent_in_document = parent_element.in_document;
        if self.tree.is_inclusive_ancestor(node, parent) {
            return Err(Error::Cycle);
        }
        let prev = match before {
            Some(anchor) => {
                let anchor_element = self.tree.get(anchor).ok_or(Error::UnknownNode)?;
                if anchor_element.parent != Some(parent) {
                    return Err(Error::NotChild);
                }
                anchor_element.prev
            }
            None => parent_element.last_child,
        };
        self.link(node, parent, prev, before);
        if parent_in_document {
            self.mark_in_document(node, true);
        }
        Ok(())
    }

    pub fn remove(&mut self, node: NodeId) -> Result<(), Error> {
        let element = self.tree.get(node).ok_or(Error::UnknownNode)?;
        if element.parent.is_none() {
            return Err(Error::NoParent);
        }
        let was_in_document = element.in_document;
        self.unlink(node);
        if was_in_document {
            self.mark_in_document(node, false);
        }
        Ok(())
    }

    pub fn destroy(&mut self, node: NodeId) -> Result<(), Error> {
        let element = self.tree.get(node).ok_or(Error::UnknownNode)?;
        if element.parent.is_some() {
            self.remove(node)?;
        }
        if self.tree.document_element == Some(node) {
            self.set_document_element(None)?;
        }
        let mut child = self.tree.get(node).and_then(|e| e.first_child);
        while let Some(current) = child {
            child = self.tree.get(current).and_then(|e| e.next);
            self.unlink(current);
            self.mark_in_document(current, false);
        }
        self.tree.take(node);
        Ok(())
    }

    pub fn set_document_element(&mut self, node: Option<NodeId>) -> Result<(), Error> {
        if let Some(root) = node {
            let element = self.tree.get(root).ok_or(Error::UnknownNode)?;
            if element.parent.is_some() {
                return Err(Error::HasParent);
            }
        }
        if let Some(old) = self.tree.document_element.take() {
            self.mark_in_document(old, false);
        }
        self.tree.document_element = node;
        if let Some(root) = node {
            self.mark_in_document(root, true);
        }
        Ok(())
    }

    pub fn set_id(&mut self, node: NodeId, id: Option<&str>) -> Result<(), Error> {
        self.tree.get(node).ok_or(Error::UnknownNode)?;
        let atom = id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern(s));
        if let Some(element) = self.tree.get_mut(node) {
            element.dom_id = atom;
        }
        Ok(())
    }

    pub fn set_classes(&mut self, node: NodeId, class: Option<&str>) -> Result<(), Error> {
        self.tree.get(node).ok_or(Error::UnknownNode)?;
        let classes = class_atoms(&mut self.atoms, class);
        if let Some(element) = self.tree.get_mut(node) {
            element.classes = classes;
        }
        Ok(())
    }

    pub fn attribute_changed(&mut self, node: NodeId, namespace: &str, local: &str, _old: Option<&str>, new: Option<&str>) -> Result<(), Error> {
        let html = self.tree.get(node).ok_or(Error::UnknownNode)?.html;
        let name = (self.atoms.intern(namespace), self.intern_name(html && namespace.is_empty(), local));
        if let Some(element) = self.tree.get_mut(node) {
            match (element.attributes.binary_search(&name), new.is_some()) {
                (Err(at), true) => element.attributes.insert(at, name),
                (Ok(at), false) => {
                    element.attributes.remove(at);
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn set_state(&mut self, node: NodeId, state: State, on: bool) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.state.set(state, on);
        Ok(())
    }

    pub fn replace_state(&mut self, node: NodeId, state: State) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.state = state;
        Ok(())
    }

    pub fn set_text_children(&mut self, node: NodeId, count: u32) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.text_children = count;
        Ok(())
    }

    fn selector(&mut self, text: &str) -> Result<Arc<SelectorList>, InvalidSelector> {
        if let Some(list) = self.selectors.parsed.get(text) {
            return Ok(list.clone());
        }
        let list = Arc::new(parse_list(&mut ParseContext::new(&mut self.atoms), text).ok_or(InvalidSelector)?);
        if self.selectors.order.len() >= limits::SELECTOR_CACHE
            && let Some(oldest) = self.selectors.order.pop_front()
        {
            self.selectors.parsed.remove(&oldest);
        }
        self.selectors.order.push_back(text.into());
        self.selectors.parsed.insert(text.into(), list.clone());
        Ok(list)
    }

    pub fn selector_text(&mut self, text: &str) -> Result<String, InvalidSelector> {
        Ok(self.selector(text)?.to_css())
    }

    pub fn matches(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<bool, InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node));
        let result = matches_list(&mut ctx, &list, node);
        warn_exhausted(&ctx, selectors);
        Ok(result)
    }

    pub fn closest(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<Option<NodeId>, InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node));
        let mut cursor = self.tree.get(node).map(|_| node);
        let mut found = None;
        while let Some(current) = cursor {
            ctx.reset_budget();
            if matches_list(&mut ctx, &list, current) {
                found = Some(current);
                break;
            }
            cursor = self.tree.get(current).and_then(|e| e.parent);
        }
        warn_exhausted(&ctx, selectors);
        Ok(found)
    }

    pub fn query_all(&mut self, host: &impl Host, roots: &[NodeId], scope: Option<NodeId>, selectors: &str) -> Result<Vec<NodeId>, InvalidSelector> {
        self.query(host, roots, scope, selectors, usize::MAX)
    }

    pub fn query_first(&mut self, host: &impl Host, roots: &[NodeId], scope: Option<NodeId>, selectors: &str) -> Result<Option<NodeId>, InvalidSelector> {
        Ok(self.query(host, roots, scope, selectors, 1)?.into_iter().next())
    }

    fn query(&mut self, host: &impl Host, roots: &[NodeId], scope: Option<NodeId>, selectors: &str, limit: usize) -> Result<Vec<NodeId>, InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, scope);
        let mut found = Vec::new();
        'roots: for root in roots {
            for node in self.tree.subtree(*root) {
                ctx.reset_budget();
                if matches_list(&mut ctx, &list, node) {
                    found.push(node);
                    if found.len() >= limit {
                        break 'roots;
                    }
                }
            }
        }
        warn_exhausted(&ctx, selectors);
        Ok(found)
    }

    pub fn restyle(&mut self, host: &impl Host) {
        if self.broken {
            self.rebuild(host);
        }
        if self.atoms.needs_sweep() {
            self.sweep_atoms();
        }
    }

    pub fn audit(&self, host: &impl Host) -> Audit {
        let mut audit = Audit::default();
        let tree = HostTree::read(host);
        if tree.root != self.tree.document_element {
            audit.record(None, Field::DocumentElement);
        }
        let mut seen = HashSet::new();
        for &node in &tree.nodes {
            seen.insert(node);
            audit.elements = audit.elements.saturating_add(1);
            let (Some(facts), Some(element)) = (host.element(node), self.tree.get(node)) else {
                audit.record(Some(node), Field::Missing);
                continue;
            };
            for field in self.compare(element, &facts, tree.links(node)) {
                audit.record(Some(node), field);
            }
            if element.in_document != tree.in_document.contains(&node) {
                audit.record(Some(node), Field::InDocument);
            }
        }
        for element in self.tree.iter() {
            if !seen.contains(&element.id) {
                audit.record(Some(element.id), Field::Extra);
            }
        }
        audit
    }

    pub fn rebuild(&mut self, host: &impl Host) {
        self.tree.clear();
        let tree = HostTree::read(host);
        for &node in &tree.nodes {
            let Some(facts) = host.element(node) else { continue };
            let links = tree.links(node);
            let html = facts.namespace == HTML_NAMESPACE;
            let namespace = self.atoms.intern(facts.namespace);
            let local = self.intern_name(html, facts.local);
            let dom_id = facts.id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern(s));
            let classes = class_atoms(&mut self.atoms, facts.class);
            let attributes = self.attribute_atoms(html, &facts.attributes);
            self.tree.put(Element {
                id: node,
                parent: links.parent,
                first_child: links.first_child,
                last_child: links.last_child,
                prev: links.prev,
                next: links.next,
                namespace,
                local,
                html,
                dom_id,
                classes,
                attributes,
                state: facts.state,
                text_children: facts.text_children,
                in_document: false,
            });
        }
        self.tree.document_element = tree.root.filter(|n| self.tree.get(*n).is_some());
        if let Some(root) = self.tree.document_element {
            self.mark_in_document(root, true);
        }
        self.broken = false;
        log::info!("acss: rebuilt the element table from the host ({} elements)", self.tree.len());
    }

    fn compare(&self, element: &Element, facts: &ElementFacts<'_>, links: Links) -> Vec<Field> {
        let mut fields = Vec::new();
        if element.parent != links.parent {
            fields.push(Field::Parent);
        }
        if element.prev != links.prev || element.next != links.next {
            fields.push(Field::Siblings);
        }
        if element.first_child != links.first_child || element.last_child != links.last_child {
            fields.push(Field::Children);
        }
        let html = facts.namespace == HTML_NAMESPACE;
        if Some(element.namespace) != self.atoms.get(facts.namespace) || element.html != html || Some(element.local) != self.lookup_name(html, facts.local) {
            fields.push(Field::Name);
        }
        let id = facts.id.filter(|s| !s.is_empty());
        if element.dom_id.and_then(|a| self.atoms.name(a)) != id {
            fields.push(Field::Id);
        }
        let classes: Vec<&str> = element.classes.iter().filter_map(|a| self.atoms.name(*a)).collect();
        if classes != split_classes(facts.class) {
            fields.push(Field::Classes);
        }
        let mut host_attributes: Vec<(Option<Atom>, Option<Atom>)> =
            facts.attributes.iter().map(|(ns, local)| (self.atoms.get(ns), self.lookup_name(html && ns.is_empty(), local))).collect();
        host_attributes.sort();
        host_attributes.dedup();
        let own: Vec<(Option<Atom>, Option<Atom>)> = element.attributes.iter().map(|(ns, local)| (Some(*ns), Some(*local))).collect();
        if own != host_attributes {
            fields.push(Field::Attributes);
        }
        if element.state != facts.state {
            fields.push(Field::State);
        }
        if element.text_children != facts.text_children {
            fields.push(Field::TextChildren);
        }
        fields
    }

    fn link(&mut self, node: NodeId, parent: NodeId, prev: Option<NodeId>, next: Option<NodeId>) {
        if let Some(element) = self.tree.get_mut(node) {
            element.parent = Some(parent);
            element.prev = prev;
            element.next = next;
        }
        self.set_next_of(parent, prev, Some(node));
        self.set_prev_of(parent, next, Some(node));
    }

    fn unlink(&mut self, node: NodeId) {
        let Some(element) = self.tree.get_mut(node) else { return };
        let (parent, prev, next) = (element.parent.take(), element.prev.take(), element.next.take());
        let Some(parent) = parent else { return };
        self.set_next_of(parent, prev, next);
        self.set_prev_of(parent, next, prev);
    }

    fn set_next_of(&mut self, parent: NodeId, sibling: Option<NodeId>, next: Option<NodeId>) {
        let target = match sibling {
            Some(s) => self.tree.get_mut(s).map(|e| &mut e.next),
            None => self.tree.get_mut(parent).map(|e| &mut e.first_child),
        };
        match target {
            Some(slot) => *slot = next,
            None => self.mark_broken("a sibling or parent link points at no element"),
        }
    }

    fn set_prev_of(&mut self, parent: NodeId, sibling: Option<NodeId>, prev: Option<NodeId>) {
        let target = match sibling {
            Some(s) => self.tree.get_mut(s).map(|e| &mut e.prev),
            None => self.tree.get_mut(parent).map(|e| &mut e.last_child),
        };
        match target {
            Some(slot) => *slot = prev,
            None => self.mark_broken("a sibling or parent link points at no element"),
        }
    }

    fn mark_broken(&mut self, what: &str) {
        log::error!("acss: element table invariant broken: {what}; rebuilding before the next restyle");
        self.broken = true;
        #[cfg(test)]
        crate::tests::invariant_broken(what);
    }

    fn mark_in_document(&mut self, root: NodeId, in_document: bool) {
        for node in self.tree.collect_subtree(root) {
            if let Some(element) = self.tree.get_mut(node) {
                element.in_document = in_document;
            }
        }
    }

    fn intern_name(&mut self, html: bool, name: &str) -> Atom {
        if html && name.bytes().any(|b| b.is_ascii_uppercase()) { self.atoms.intern(&name.to_ascii_lowercase()) } else { self.atoms.intern(name) }
    }

    fn lookup_name(&self, html: bool, name: &str) -> Option<Atom> {
        if html && name.bytes().any(|b| b.is_ascii_uppercase()) { self.atoms.get(&name.to_ascii_lowercase()) } else { self.atoms.get(name) }
    }

    fn attribute_atoms(&mut self, html: bool, attributes: &[(&str, &str)]) -> Vec<(Atom, Atom)> {
        let mut names: Vec<(Atom, Atom)> =
            attributes.iter().map(|(ns, local)| (self.atoms.intern(ns), self.intern_name(html && ns.is_empty(), local))).collect();
        names.sort();
        names.dedup();
        names
    }

    fn sweep_atoms(&mut self) {
        let mut live = HashSet::new();
        for element in self.tree.iter() {
            live.insert(element.namespace);
            live.insert(element.local);
            live.extend(element.dom_id);
            live.extend(element.classes.iter().copied());
            for (ns, local) in &element.attributes {
                live.insert(*ns);
                live.insert(*local);
            }
        }
        let mut held = Vec::new();
        for list in self.selectors.parsed.values() {
            list.atoms(&mut held);
        }
        live.extend(held);
        let before = self.atoms.len();
        self.atoms.sweep(&live);
        log::debug!("acss: swept atoms {before} -> {}", self.atoms.len());
    }
}

fn warn_exhausted<H: Host>(ctx: &Ctx<'_, H>, selectors: &str) {
    if ctx.exhausted {
        log::warn!("acss: matching `{selectors}` ran out of its step budget; the rest counts as not matching");
    }
}

fn split_classes(class: Option<&str>) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for name in class.unwrap_or("").split(|c: char| c.is_ascii_whitespace()).filter(|s| !s.is_empty()) {
        if seen.insert(name) {
            out.push(name);
        }
    }
    out
}

fn class_atoms(atoms: &mut Atoms, class: Option<&str>) -> Vec<Atom> {
    split_classes(class).into_iter().map(|name| atoms.intern(name)).collect()
}
