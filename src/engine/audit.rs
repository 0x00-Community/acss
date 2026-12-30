use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::dom::{class_atoms, split_classes};
use super::{ElementFacts, Engine, HTML_NAMESPACE, Host};

use crate::atom::Atom;
use crate::limits;
use crate::properties::DeclarationBlock;
use crate::tree::{Chain, Element, NodeId};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Links {
    parent: Option<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    shadow: Option<Chain>,
    shadow_child: bool,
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
            let known_of = |list: Vec<NodeId>| list.into_iter().filter(|k| known.contains(k)).collect::<Vec<NodeId>>();
            let kids = known_of(host.children(node));
            let inside = host.shadow_children(node).map(known_of);
            let entry = links.entry(node).or_default();
            entry.first_child = kids.first().copied();
            entry.last_child = kids.last().copied();
            entry.shadow = inside.as_ref().map(|list| Chain { first: list.first().copied(), last: list.last().copied() });
            for (list, shadow_child) in [(kids, false), (inside.unwrap_or_default(), true)] {
                let mut prev = None;
                let mut iter = list.iter().copied().peekable();
                while let Some(kid) = iter.next() {
                    let link = links.entry(kid).or_default();
                    link.parent = Some(node);
                    link.shadow_child = shadow_child;
                    link.prev = prev;
                    link.next = iter.peek().copied();
                    prev = Some(kid);
                }
            }
        }
        let root = host.document_element().filter(|r| known.contains(r));
        let mut in_document = HashSet::new();
        let mut stack: Vec<NodeId> = root.into_iter().collect();
        while let Some(node) = stack.pop() {
            if !in_document.insert(node) {
                continue;
            }
            let Some(link) = links.get(&node) else { continue };
            for first in [link.first_child, link.shadow.and_then(|c| c.first)] {
                let mut child = first;
                while let Some(c) = child {
                    stack.push(c);
                    child = links.get(&c).and_then(|l| l.next);
                }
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
    ShadowChild,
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
            Field::ShadowChild => "shadow-child",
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

type ElementBlocks = (Option<Arc<DeclarationBlock>>, Option<Arc<DeclarationBlock>>);
impl Engine {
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
            for field in self.compare(element, &facts, tree.links(node), host.in_xml_document(node)) {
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
        self.key_counts = None;
        self.dirty = true;
        let kept: HashMap<NodeId, ElementBlocks> =
            self.tree.iter().filter(|e| e.inline.is_some() || e.hints.is_some()).map(|e| (e.id, (e.inline.clone(), e.hints.clone()))).collect();
        self.tree.clear();
        let tree = HostTree::read(host);
        for &node in &tree.nodes {
            let Some(facts) = host.element(node) else { continue };
            let links = tree.links(node);
            let html = facts.namespace == HTML_NAMESPACE;
            let xml = host.in_xml_document(node);
            let fragment = facts.local == crate::DOCUMENT_FRAGMENT;
            let namespace = self.atoms.intern(facts.namespace);
            let local = self.atoms.intern(facts.local);
            let dom_id = facts.id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern_folded(s));
            let classes = class_atoms(&mut self.atoms, facts.class);
            let attributes = self.attribute_atoms(&facts.attributes);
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
                xml,
                fragment,
                dom_id,
                classes,
                attributes,
                state: facts.state,
                text_children: facts.text_children,
                in_document: false,
                style: None,
                pseudo_styles: None,
                inline: kept.get(&node).and_then(|k| k.0.clone()),
                hints: kept.get(&node).and_then(|k| k.1.clone()),
                restyle: 0,
                has_anchor: None,
                child_flags: 0,
                shadow_child: links.shadow_child,
            });
            if let Some(chain) = links.shadow {
                self.tree.set_shadow(node, chain);
            }
        }
        for &node in &tree.nodes {
            if let Some(assigned) = host.assigned(node) {
                let assigned = self.tree.slottables(node, &assigned);
                self.tree.assign(node, Some(assigned));
            }
        }
        self.tree.document_element = tree.root.filter(|n| self.tree.get(*n).is_some());
        if let Some(root) = self.tree.document_element {
            self.mark_in_document(root, true);
        }
        self.broken = false;
        log::info!("acss: rebuilt the element table from the host ({} elements)", self.tree.len());
    }

    fn compare(&self, element: &Element, facts: &ElementFacts<'_>, links: Links, xml: bool) -> Vec<Field> {
        let mut fields = Vec::new();
        if element.shadow_child != links.shadow_child || links.shadow.is_some() != self.tree.is_shadow_host(element.id) {
            fields.push(Field::ShadowChild);
        }
        if element.parent != links.parent {
            fields.push(Field::Parent);
        }
        if element.prev != links.prev || element.next != links.next {
            fields.push(Field::Siblings);
        }
        if element.first_child != links.first_child
            || element.last_child != links.last_child
            || links.shadow.unwrap_or_default() != self.tree.chain(element.id, true)
        {
            fields.push(Field::Children);
        }
        let html = facts.namespace == HTML_NAMESPACE;
        if Some(element.namespace) != self.atoms.get(facts.namespace)
            || element.html != html
            || element.xml != xml
            || Some(element.local) != self.atoms.get(facts.local)
        {
            fields.push(Field::Name);
        }
        let id = facts.id.filter(|s| !s.is_empty()).map(|id| self.atoms.fold(id));
        if element.dom_id.and_then(|a| self.atoms.name(a)) != id.as_deref() {
            fields.push(Field::Id);
        }
        let classes: Vec<&str> = element.classes.iter().filter_map(|a| self.atoms.name(*a)).collect();
        let class = facts.class.map(|class| self.atoms.fold(class));
        if classes != split_classes(class.as_deref()) {
            fields.push(Field::Classes);
        }
        let mut host_attributes: Vec<(Option<Atom>, Option<Atom>)> =
            facts.attributes.iter().map(|(ns, local)| (self.atoms.get(ns), self.atoms.get(local))).collect();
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
}
