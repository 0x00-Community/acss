use std::collections::HashSet;
use std::sync::Arc;

use super::{Engine, Error, HTML_NAMESPACE};

use crate::atom::{Atom, Atoms};
use crate::selectors::{Change, Pseudo};
use crate::stylist::KeyCounts;
use crate::tree::{CHILD_ANCHORS, Element, NodeId, RESTYLE_DECLARATIONS, RESTYLE_SELF, RESTYLE_SUBTREE, State};

pub(super) fn split_classes(class: Option<&str>) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for name in class.unwrap_or("").split(|c: char| c.is_ascii_whitespace()).filter(|s| !s.is_empty()) {
        if seen.insert(name) {
            out.push(name);
        }
    }
    out
}

pub(super) fn class_atoms(atoms: &mut Atoms, class: Option<&str>) -> Vec<Atom> {
    let folded = class.map(|class| atoms.fold(class));
    split_classes(folded.as_deref()).into_iter().map(|name| atoms.intern(name)).collect()
}
impl Engine {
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
        let fragment = local == crate::DOCUMENT_FRAGMENT;
        let namespace = self.atoms.intern(namespace);
        let local = self.atoms.intern(local);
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
            xml: false,
            fragment,
            dom_id: None,
            classes: Vec::new(),
            attributes: Vec::new(),
            state: State::empty(),
            text_children: 0,
            in_document: false,
            style: None,
            pseudo_styles: None,
            inline: None,
            hints: None,
            restyle: 0,
            has_anchor: None,
            child_flags: 0,
            shadow_child: false,
        });
        Ok(())
    }

    pub fn insert(&mut self, node: NodeId, parent: NodeId, before: Option<NodeId>) -> Result<(), Error> {
        self.insert_in(node, parent, before, false)
    }

    pub fn attach_shadow(&mut self, host: NodeId) -> Result<(), Error> {
        let element = self.tree.get(host).ok_or(Error::UnknownNode)?;
        let in_document = element.in_document;
        if self.tree.attach_shadow(host) && in_document {
            let mut child = self.tree.get(host).and_then(|e| e.first_child);
            while let Some(current) = child {
                self.clear_styles(current, true);
                child = self.tree.get(current).and_then(|e| e.next);
            }
            self.mark(host, RESTYLE_SELF);
        }
        Ok(())
    }

    pub fn attach_overlay(&mut self, host: NodeId) -> Result<(), Error> {
        self.tree.get(host).ok_or(Error::UnknownNode)?;
        self.tree.attach_overlay(host);
        Ok(())
    }

    pub fn detach_overlay(&mut self, host: NodeId) -> Result<(), Error> {
        self.tree.get(host).ok_or(Error::UnknownNode)?;
        self.tree.detach_overlay(host);
        Ok(())
    }

    pub fn insert_shadow(&mut self, node: NodeId, host: NodeId, before: Option<NodeId>) -> Result<(), Error> {
        self.attach_shadow(host)?;
        self.insert_in(node, host, before, true)
    }

    pub fn set_assigned(&mut self, slot: NodeId, nodes: Option<&[NodeId]>) -> Result<(), Error> {
        self.tree.get(slot).ok_or(Error::UnknownNode)?;
        let old: Option<Vec<NodeId>> = self.tree.assigned(slot).map(<[NodeId]>::to_vec);
        if old.as_deref() == nodes {
            return Ok(());
        }
        let nodes = nodes.filter(|_| self.tree.shadow_host_of(slot, None).is_some());
        let new = self.tree.slottables(slot, nodes.unwrap_or_default());
        let before: Vec<Option<NodeId>> = new.iter().map(|n| self.tree.slot_of(*n)).collect();
        self.tree.assign(slot, nodes.map(|_| new.clone()));
        if old.is_some() != nodes.is_some() {
            let mut child = self.tree.get(slot).and_then(|e| e.first_child);
            while let Some(current) = child {
                if nodes.is_some() {
                    self.clear_styles(current, true);
                } else {
                    self.mark(current, RESTYLE_SUBTREE);
                }
                child = self.tree.get(current).and_then(|e| e.next);
            }
        }
        for node in old.unwrap_or_default() {
            if self.tree.slot_of(node).is_none() {
                self.clear_styles(node, true);
            }
        }
        for (node, was) in new.into_iter().zip(before) {
            if was != Some(slot) {
                self.mark(node, RESTYLE_SUBTREE);
            }
        }
        Ok(())
    }

    fn insert_in(&mut self, node: NodeId, parent: NodeId, before: Option<NodeId>, shadow: bool) -> Result<(), Error> {
        let child = self.tree.get(node).ok_or(Error::UnknownNode)?;
        if child.parent.is_some() || self.tree.document_element == Some(node) {
            return Err(Error::HasParent);
        }
        let parent_element = self.tree.get(parent).ok_or(Error::UnknownNode)?;
        let parent_in_document = parent_element.in_document;
        let was_lifted = child.in_document;
        if self.tree.is_inclusive_ancestor(node, parent) {
            return Err(Error::Cycle);
        }
        let prev = match before {
            Some(anchor) => {
                let anchor_element = self.tree.get(anchor).ok_or(Error::UnknownNode)?;
                if anchor_element.parent != Some(parent) || anchor_element.shadow_child != shadow {
                    return Err(Error::NotChild);
                }
                anchor_element.prev
            }
            None => self.tree.chain(parent, shadow).last,
        };
        self.link(node, parent, prev, before, shadow);
        if parent_in_document {
            self.mark_in_document(node, true);
            let next = self.tree.get(node).and_then(|e| e.next);
            self.invalidate_structure(parent, node, Some(node), next, shadow);
            if was_lifted {
                self.mark(node, RESTYLE_SUBTREE);
            }
        } else if was_lifted {
            self.mark_in_document(node, false);
        }
        Ok(())
    }

    pub fn remove(&mut self, node: NodeId) -> Result<(), Error> {
        self.take_out(node, false)
    }

    pub fn lift(&mut self, node: NodeId) -> Result<(), Error> {
        self.take_out(node, true)
    }

    fn take_out(&mut self, node: NodeId, lifted: bool) -> Result<(), Error> {
        let element = self.tree.get(node).ok_or(Error::UnknownNode)?;
        let Some(parent) = element.parent else { return Err(Error::NoParent) };
        let was_in_document = element.in_document;
        let (next, shadow) = (element.next, element.shadow_child);
        self.unlink(node);
        if was_in_document {
            if !lifted {
                self.mark_in_document(node, false);
            }
            self.invalidate_structure(parent, node, None, next, shadow);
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
        self.set_assigned(node, None)?;
        for shadow in [true, false] {
            while let Some(current) = self.tree.chain(node, shadow).first {
                let in_document = self.tree.get(current).is_some_and(|e| e.in_document);
                self.unlink(current);
                if in_document {
                    self.mark_in_document(current, false);
                }
            }
        }
        self.drop_scripted_animations(node);
        self.svg_effects.remove(&node);
        self.tree.take(node);
        Ok(())
    }

    pub fn set_document_element(&mut self, node: Option<NodeId>) -> Result<(), Error> {
        self.dirty = true;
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

    pub(super) fn key_counts(&mut self) -> Arc<KeyCounts> {
        let tree = &self.tree;
        self.key_counts.get_or_insert_with(|| Arc::new(KeyCounts::of(tree))).clone()
    }

    pub fn set_id(&mut self, node: NodeId, id: Option<&str>) -> Result<(), Error> {
        let old = self.tree.get(node).ok_or(Error::UnknownNode)?.dom_id;
        self.key_counts = None;
        let atom = id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern_folded(s));
        if let Some(element) = self.tree.get_mut(node) {
            element.dom_id = atom;
        }
        if old != atom {
            let changed: Vec<Atom> = old.into_iter().chain(atom).collect();
            self.invalidate_change(node, &Change::Id(&changed));
        }
        Ok(())
    }

    pub fn set_classes(&mut self, node: NodeId, class: Option<&str>) -> Result<(), Error> {
        self.tree.get(node).ok_or(Error::UnknownNode)?;
        self.key_counts = None;
        let classes = class_atoms(&mut self.atoms, class);
        let Some(element) = self.tree.get_mut(node) else { return Ok(()) };
        let old = std::mem::replace(&mut element.classes, classes);
        let new = &element.classes;
        let changed: Vec<Atom> = old.iter().filter(|c| !new.contains(c)).chain(new.iter().filter(|c| !old.contains(c))).copied().collect();
        if !changed.is_empty() {
            self.invalidate_change(node, &Change::Classes(&changed));
        }
        Ok(())
    }

    pub fn attribute_changed(&mut self, node: NodeId, namespace: &str, local: &str, _old: Option<&str>, new: Option<&str>) -> Result<(), Error> {
        if self.tree.get(node).is_none() {
            return Err(Error::UnknownNode);
        }
        let name = (self.atoms.intern(namespace), self.atoms.intern(local));
        self.key_counts = None;
        if let Some(element) = self.tree.get_mut(node) {
            match (element.attributes.binary_search(&name), new.is_some()) {
                (Err(at), true) => element.attributes.insert(at, name),
                (Ok(at), false) => {
                    element.attributes.remove(at);
                }
                _ => {}
            }
        }
        if namespace.is_empty() && self.tree.has_shadow() {
            match local {
                "part" => self.mark(node, RESTYLE_SELF),
                "exportparts" => self.mark(node, RESTYLE_SUBTREE),
                _ => {}
            }
        }
        self.invalidate_change(node, &Change::Attr(name.1));
        if self.stylist.containers_ask(&self.device, |needs| !needs.attributes.is_empty() && needs.attributes.contains(local.to_ascii_lowercase().as_str())) {
            self.mark(node, RESTYLE_SUBTREE);
        }
        let control = match local {
            "type" => Some("input"),
            "multiple" | "size" => Some("select"),
            _ => None,
        };
        if namespace.is_empty() && control.is_some() && self.tree.get(node).is_some_and(|e| e.html && self.atoms.name(e.local) == control) {
            self.mark(node, RESTYLE_DECLARATIONS);
        }
        Ok(())
    }

    pub fn direction_changed(&mut self, node: NodeId) -> Result<(), Error> {
        if self.tree.get(node).is_none() {
            return Err(Error::UnknownNode);
        }
        if let Some(dir) = self.ancestor_names.dir {
            self.invalidate_change(node, &Change::Attr(dir));
        }
        Ok(())
    }

    pub fn default_language_changed(&mut self) {
        if let (Some(root), Some(lang)) = (self.tree.document_element, self.ancestor_names.lang) {
            self.invalidate_change(root, &Change::Attr(lang));
        }
    }

    pub fn set_xml_document(&mut self, node: NodeId, xml: bool) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        if element.xml == xml {
            return Ok(());
        }
        element.xml = xml;
        let in_document = element.in_document;
        self.key_counts = None;
        if in_document {
            self.dirty = true;
        }
        Ok(())
    }

    pub fn set_state(&mut self, node: NodeId, state: State, on: bool) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let old = element.state;
        element.state.set(state, on);
        let changed = old.bits() ^ element.state.bits();
        if changed != 0 {
            self.invalidate_state(node, changed);
        }
        Ok(())
    }

    pub fn set_pseudo_state(&mut self, node: NodeId, pseudo: Pseudo, state: State, on: bool) -> Result<(), Error> {
        let element = self.tree.get(node).ok_or(Error::UnknownNode)?;
        let styled = element.pseudo_styles.is_some();
        let old = self.tree.pseudo_state(node, pseudo);
        let mut new = old;
        new.set(state, on);
        if new != old && pseudo.has_states() {
            self.tree.set_pseudo_state(node, pseudo, new);
            if styled {
                self.mark(node, RESTYLE_SELF);
            }
        }
        Ok(())
    }

    fn invalidate_state(&mut self, node: NodeId, changed: u64) {
        if State::from_bits(changed).intersects(State::TOP_LAYER) {
            self.mark(node, RESTYLE_SELF);
        }
        self.invalidate_change(node, &Change::State(changed));
    }

    pub fn replace_state(&mut self, node: NodeId, state: State) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let changed = element.state.bits() ^ state.bits();
        element.state = state;
        if changed != 0 {
            self.invalidate_state(node, changed);
        }
        Ok(())
    }

    pub fn set_text_children(&mut self, node: NodeId, count: u32) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.text_children = count;
        self.invalidate_around(node);
        Ok(())
    }

    fn link(&mut self, node: NodeId, parent: NodeId, prev: Option<NodeId>, next: Option<NodeId>, shadow: bool) {
        let mut anchored = false;
        if let Some(element) = self.tree.get_mut(node) {
            element.parent = Some(parent);
            element.prev = prev;
            element.next = next;
            element.shadow_child = shadow;
            anchored = element.has_anchor.is_some();
        }
        if anchored && let Some(p) = self.tree.get_mut(parent) {
            p.child_flags |= CHILD_ANCHORS;
        }
        self.set_next_of(parent, prev, Some(node), shadow);
        self.set_prev_of(parent, next, Some(node), shadow);
    }

    fn unlink(&mut self, node: NodeId) {
        let Some(element) = self.tree.get_mut(node) else { return };
        let (parent, prev, next) = (element.parent.take(), element.prev.take(), element.next.take());
        let shadow = std::mem::take(&mut element.shadow_child);
        self.tree.unslot(node);
        if let Some(parent) = parent {
            self.set_next_of(parent, prev, next, shadow);
            self.set_prev_of(parent, next, prev, shadow);
        }
        for slot in self.tree.assigned_slots_under(node) {
            let _ = self.set_assigned(slot, None);
        }
    }

    fn set_next_of(&mut self, parent: NodeId, sibling: Option<NodeId>, next: Option<NodeId>, shadow: bool) {
        let target = match sibling {
            Some(s) => self.tree.get_mut(s).map(|e| &mut e.next),
            None if shadow => self.tree.shadow_ends(parent).map(|c| &mut c.first),
            None => self.tree.get_mut(parent).map(|e| &mut e.first_child),
        };
        match target {
            Some(slot) => *slot = next,
            None => self.mark_broken("a sibling or parent link points at no element"),
        }
    }

    fn set_prev_of(&mut self, parent: NodeId, sibling: Option<NodeId>, prev: Option<NodeId>, shadow: bool) {
        let target = match sibling {
            Some(s) => self.tree.get_mut(s).map(|e| &mut e.prev),
            None if shadow => self.tree.shadow_ends(parent).map(|c| &mut c.last),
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

    pub(super) fn mark_in_document(&mut self, root: NodeId, in_document: bool) {
        self.key_counts = None;
        let nodes = self.tree.collect_subtree(root);
        if !in_document {
            self.cancel_running(&nodes);
        }
        for node in nodes {
            if let Some(element) = self.tree.get_mut(node) {
                element.in_document = in_document;
                if !in_document {
                    element.restyle = 0;
                    element.style = None;
                    element.pseudo_styles = None;
                }
            }
            if !in_document {
                self.matched.forget(node);
            }
        }
    }

    pub(super) fn attribute_atoms(&mut self, attributes: &[(&str, &str)]) -> Vec<(Atom, Atom)> {
        let mut names: Vec<(Atom, Atom)> = attributes.iter().map(|(ns, local)| (self.atoms.intern(ns), self.atoms.intern(local))).collect();
        names.sort();
        names.dedup();
        names
    }

    pub(crate) fn sweep_atoms(&mut self) {
        self.key_counts = None;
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
        self.stylist.atoms(&mut held);
        live.extend(held);
        let names = self.ancestor_names;
        live.extend([names.lang, names.dir, names.input_type, names.heading_offset, names.heading_reset].into_iter().flatten());
        let before = self.atoms.len();
        self.atoms.sweep(&live);
        log::debug!("acss: swept atoms {before} -> {}", self.atoms.len());
    }
}
