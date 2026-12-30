use std::sync::Arc;

use crate::atom::Atom;
use crate::hash::{FastMap, FastSet};
use crate::properties::DeclarationBlock;
use crate::style::ComputedStyle;

pub type PseudoStyles = [Option<Arc<ComputedStyle>>; crate::selectors::Pseudo::STORED];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(u64);

impl NodeId {
    pub const fn from_u64(value: u64) -> Self {
        NodeId(value)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }

    fn slot(self) -> usize {
        (self.0 & 0xffff_ffff) as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct State(u64);

impl State {
    pub const HOVER: State = State(1);
    pub const ACTIVE: State = State(1 << 1);
    pub const FOCUS: State = State(1 << 2);
    pub const FOCUS_VISIBLE: State = State(1 << 3);
    pub const FOCUS_WITHIN: State = State(1 << 4);
    pub const CHECKED: State = State(1 << 5);
    pub const INDETERMINATE: State = State(1 << 6);
    pub const DISABLED: State = State(1 << 7);
    pub const ENABLED: State = State(1 << 8);
    pub const LINK: State = State(1 << 9);
    pub const TARGET: State = State(1 << 10);
    pub const MODAL: State = State(1 << 11);
    pub const POPOVER_OPEN: State = State(1 << 12);
    pub const OPEN: State = State(1 << 13);
    pub const PLACEHOLDER_SHOWN: State = State(1 << 14);
    pub const REQUIRED: State = State(1 << 15);
    pub const OPTIONAL: State = State(1 << 16);
    pub const VALID: State = State(1 << 17);
    pub const INVALID: State = State(1 << 18);
    pub const READ_ONLY: State = State(1 << 19);
    pub const READ_WRITE: State = State(1 << 20);
    pub const DEFAULT: State = State(1 << 21);
    pub const AUTOFILL: State = State(1 << 22);
    pub const FULLSCREEN: State = State(1 << 23);
    pub const DEFINED: State = State(1 << 24);
    pub const IN_RANGE: State = State(1 << 25);
    pub const OUT_OF_RANGE: State = State(1 << 26);
    pub const USER_VALID: State = State(1 << 27);
    pub const USER_INVALID: State = State(1 << 28);
    pub const LIST_BOX: State = State(1 << 29);
    pub const PAST: State = State(1 << 30);
    pub const FUTURE: State = State(1 << 31);
    pub const PLAYING: State = State(1 << 32);
    pub const PAUSED: State = State(1 << 33);
    pub const SEEKING: State = State(1 << 34);
    pub const BUFFERING: State = State(1 << 35);
    pub const MUTED: State = State(1 << 36);
    pub const VIEW_TRANSITION: State = State(1 << 37);
    pub const TARGET_CURRENT: State = State(1 << 38);
    pub const TARGET_BEFORE: State = State(1 << 39);
    pub const TARGET_AFTER: State = State(1 << 40);

    pub const fn empty() -> Self {
        State(0)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub const fn from_bits(bits: u64) -> Self {
        State(bits)
    }

    pub(crate) const TOP_LAYER: State = State::MODAL.union(State::POPOVER_OPEN).union(State::FULLSCREEN);

    pub(crate) const fn intersects(self, other: State) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn contains(self, other: State) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: State) -> State {
        State(self.0 | other.0)
    }

    pub fn set(&mut self, other: State, on: bool) {
        if on {
            self.0 |= other.0;
        } else {
            self.0 &= !other.0;
        }
    }
}

pub struct Element {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev: Option<NodeId>,
    pub next: Option<NodeId>,
    pub namespace: Atom,
    pub local: Atom,
    pub html: bool,
    pub xml: bool,
    pub fragment: bool,
    pub dom_id: Option<Atom>,
    pub classes: Vec<Atom>,
    pub attributes: Vec<(Atom, Atom)>,
    pub state: State,
    pub text_children: u32,
    pub in_document: bool,
    pub style: Option<Arc<ComputedStyle>>,
    pub pseudo_styles: Option<Box<PseudoStyles>>,
    pub inline: Option<Arc<DeclarationBlock>>,
    pub hints: Option<Arc<DeclarationBlock>>,
    pub restyle: u8,
    pub has_anchor: Option<Box<HasAnchors>>,
    pub child_flags: u16,
    pub shadow_child: bool,
}

pub enum HasAnchors {
    One((usize, u8)),
    Many(Vec<(usize, u8)>),
}

impl HasAnchors {
    pub fn as_slice(&self) -> &[(usize, u8)] {
        match self {
            Self::One(anchor) => std::slice::from_ref(anchor),
            Self::Many(lists) => lists,
        }
    }
}

pub struct Matched {
    pub node: NodeId,
    pub generation: u64,
    pub watermark: u32,
    pub rules: Vec<(u32, bool, u32)>,
}

#[derive(Default)]
pub struct MatchTable {
    slots: Vec<Option<Matched>>,
}

impl MatchTable {
    pub fn get(&self, node: NodeId) -> Option<&Matched> {
        self.slots.get(node.slot())?.as_ref().filter(|m| m.node == node)
    }

    pub fn record(&mut self, node: NodeId, generation: u64, watermark: u32, rules: impl IntoIterator<Item = (u32, bool, u32)>) {
        let slot = node.slot();
        if self.slots.len() <= slot {
            self.slots.resize_with(slot.saturating_add(1), || None);
        }
        let Some(cell) = self.slots.get_mut(slot) else { return };
        match cell {
            Some(m) => {
                m.node = node;
                m.generation = generation;
                m.watermark = watermark;
                m.rules.clear();
                m.rules.extend(rules);
            }
            None => *cell = Some(Matched { node, generation, watermark, rules: rules.into_iter().collect() }),
        }
    }

    pub fn take(&mut self, node: NodeId) -> Option<Matched> {
        self.slots.get_mut(node.slot())?.take_if(|m| m.node == node)
    }

    pub fn put(&mut self, node: NodeId, matched: Option<Matched>) {
        if let Some(cell) = self.slots.get_mut(node.slot()) {
            *cell = matched;
        }
    }

    pub fn forget(&mut self, node: NodeId) {
        if let Some(cell) = self.slots.get_mut(node.slot())
            && cell.as_ref().is_some_and(|m| m.node == node)
        {
            *cell = None;
        }
    }
}

impl Element {
    pub fn folds_case(&self) -> bool {
        self.html && !self.xml
    }

    pub fn attribute_name<'n>(&self, namespace: &str, name: &'n str) -> std::borrow::Cow<'n, str> {
        if self.folds_case() && namespace.is_empty() && name.bytes().any(|b| b.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(name.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(name)
        }
    }
}

pub const RESTYLE_SELF: u8 = 1;
pub const RESTYLE_SUBTREE: u8 = 1 << 1;
pub const RESTYLE_DESCENDANTS: u8 = 1 << 2;
pub const RESTYLE_ANIMATIONS: u8 = 1 << 3;
pub const RESTYLE_APPENDED: u8 = 1 << 4;
pub const RESTYLE_DECLARATIONS: u8 = 1 << 5;

pub const CHILD_POSITION_SELF: u16 = 1;
pub const CHILD_POSITION_SUBTREE: u16 = 1 << 1;
pub const CHILD_SIBLINGS_SELF: u16 = 1 << 2;
pub const CHILD_SIBLINGS_SUBTREE: u16 = 1 << 3;
pub const CHILD_EDGE_SELF: u16 = 1 << 4;
pub const CHILD_EDGE_SUBTREE: u16 = 1 << 5;
pub const CHILD_ANCHORS: u16 = 1 << 6;
pub const CHILD_SIBLING_USES: u16 = 1 << 7;
pub const CHILD_NTH_OF_SELF: u16 = 1 << 8;
pub const CHILD_NTH_OF_SUBTREE: u16 = 1 << 9;
pub const CHILDREN_QUEUED: u16 = 1 << 10;
pub const CHILDREN_QUEUED_SHADOW: u16 = 1 << 11;
pub const FROM_HERE_ON_SELF: u16 = 1 << 12;
pub const FROM_HERE_ON_SUBTREE: u16 = 1 << 13;
pub const CHILDREN_MOVED: u16 = 1 << 14;
pub const CHILDREN_MOVED_SHADOW: u16 = 1 << 15;

pub struct Place {
    parent: Option<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
}

#[derive(Default)]
pub struct Tree {
    slots: Vec<Option<Element>>,
    len: usize,
    detached: Option<(NodeId, Option<NodeId>)>,
    pub document_element: Option<NodeId>,
    shadows: FastMap<NodeId, Chain>,
    overlays: FastSet<NodeId>,
    pseudo_states: FastMap<(NodeId, usize), State>,
    placed: FastMap<NodeId, NodeId>,
    assigned: FastMap<NodeId, Vec<NodeId>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Chain {
    pub first: Option<NodeId>,
    pub last: Option<NodeId>,
}

impl Tree {
    pub fn get(&self, node: NodeId) -> Option<&Element> {
        self.slots.get(node.slot()).and_then(|s| s.as_ref()).filter(|e| e.id == node)
    }

    pub fn get_mut(&mut self, node: NodeId) -> Option<&mut Element> {
        self.slots.get_mut(node.slot()).and_then(|s| s.as_mut()).filter(|e| e.id == node)
    }

    pub fn detach(&mut self, node: NodeId) -> Option<Place> {
        let element = self.get_mut(node)?;
        let place = Place { parent: element.parent.take(), prev: element.prev.take(), next: element.next.take() };
        self.detached = Some((node, place.parent));
        Some(place)
    }

    pub fn reattach(&mut self, node: NodeId, place: Place) {
        self.detached = None;
        if let Some(element) = self.get_mut(node) {
            element.parent = place.parent;
            element.prev = place.prev;
            element.next = place.next;
        }
    }

    pub fn flat_parent_in_document(&self, node: NodeId) -> Option<NodeId> {
        match self.detached {
            Some((top, parent)) if top == node => parent,
            _ => self.flat_parent(node),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn slot_taken(&self, node: NodeId) -> bool {
        self.slots.get(node.slot()).is_some_and(|s| s.is_some())
    }

    pub fn put(&mut self, element: Element) {
        let slot = element.id.slot();
        if self.slots.len() <= slot {
            self.slots.resize_with(slot.saturating_add(1), || None);
        }
        if let Some(cell) = self.slots.get_mut(slot) {
            if cell.is_none() {
                self.len = self.len.saturating_add(1);
            }
            *cell = Some(element);
        }
    }

    pub fn take(&mut self, node: NodeId) -> Option<Element> {
        let cell = self.slots.get_mut(node.slot())?;
        if cell.as_ref().is_some_and(|e| e.id == node) {
            self.len = self.len.saturating_sub(1);
            let taken = cell.take();
            self.shadows.remove(&node);
            self.overlays.remove(&node);
            if !self.pseudo_states.is_empty() {
                self.pseudo_states.retain(|(of, _), _| *of != node);
            }
            taken
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.len = 0;
        self.document_element = None;
        self.shadows.clear();
        self.overlays.clear();
        self.pseudo_states.clear();
        self.placed.clear();
        self.assigned.clear();
    }

    pub fn has_shadow(&self) -> bool {
        !self.shadows.is_empty()
    }

    pub fn is_shadow_host(&self, node: NodeId) -> bool {
        self.shadows.contains_key(&node)
    }

    pub fn pseudo_state(&self, node: NodeId, pseudo: crate::selectors::Pseudo) -> State {
        self.pseudo_states.get(&(node, pseudo.index())).copied().unwrap_or_default()
    }

    pub fn set_pseudo_state(&mut self, node: NodeId, pseudo: crate::selectors::Pseudo, state: State) {
        if state == State::default() {
            self.pseudo_states.remove(&(node, pseudo.index()));
        } else {
            self.pseudo_states.insert((node, pseudo.index()), state);
        }
    }

    pub fn is_overlay_host(&self, node: NodeId) -> bool {
        self.overlays.contains(&node)
    }

    pub fn attach_overlay(&mut self, host: NodeId) {
        if self.attach_shadow(host) {
            self.overlays.insert(host);
        }
    }

    pub fn detach_overlay(&mut self, host: NodeId) {
        if self.shadows.get(&host).is_some_and(|chain| chain.first.is_none()) && self.overlays.remove(&host) {
            self.shadows.remove(&host);
        }
    }

    pub fn attach_shadow(&mut self, host: NodeId) -> bool {
        match self.shadows.entry(host) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(Chain::default());
                true
            }
        }
    }

    pub fn set_shadow(&mut self, host: NodeId, chain: Chain) {
        self.shadows.insert(host, chain);
    }

    pub fn chain(&self, parent: NodeId, shadow: bool) -> Chain {
        if shadow {
            return self.shadows.get(&parent).copied().unwrap_or_default();
        }
        self.get(parent).map_or(Chain::default(), |e| Chain { first: e.first_child, last: e.last_child })
    }

    pub fn first_shadow(&self, host: NodeId) -> Option<NodeId> {
        if self.shadows.is_empty() { None } else { self.shadows.get(&host).and_then(|c| c.first) }
    }

    pub fn shadow_ends(&mut self, host: NodeId) -> Option<&mut Chain> {
        self.shadows.get_mut(&host)
    }

    pub fn slot_of(&self, node: NodeId) -> Option<NodeId> {
        if self.placed.is_empty() { None } else { self.placed.get(&node).copied() }
    }

    pub fn assigned(&self, slot: NodeId) -> Option<&[NodeId]> {
        if self.assigned.is_empty() { None } else { self.assigned.get(&slot).map(Vec::as_slice) }
    }

    pub fn assign(&mut self, slot: NodeId, nodes: Option<Vec<NodeId>>) {
        for node in self.assigned.remove(&slot).unwrap_or_default() {
            if self.placed.get(&node) == Some(&slot) {
                self.placed.remove(&node);
            }
        }
        let Some(nodes) = nodes else { return };
        for &node in &nodes {
            if let Some(other) = self.placed.insert(node, slot)
                && let Some(list) = self.assigned.get_mut(&other)
            {
                list.retain(|n| *n != node);
            }
        }
        self.assigned.insert(slot, nodes);
    }

    pub fn slottables(&self, slot: NodeId, nodes: &[NodeId]) -> Vec<NodeId> {
        let Some(host) = self.shadow_host_of(slot, None) else { return Vec::new() };
        nodes.iter().copied().filter(|n| self.get(*n).is_some_and(|e| e.parent == Some(host) && !e.shadow_child)).collect()
    }

    pub fn assigned_slots_under(&self, root: NodeId) -> Vec<NodeId> {
        if self.assigned.is_empty() { Vec::new() } else { self.light_subtree(root).filter(|n| self.assigned.contains_key(n)).collect() }
    }

    pub fn unslot(&mut self, node: NodeId) {
        if let Some(slot) = self.placed.remove(&node)
            && let Some(list) = self.assigned.get_mut(&slot)
        {
            list.retain(|n| *n != node);
        }
    }

    pub fn flat_parent(&self, node: NodeId) -> Option<NodeId> {
        let element = self.get(node)?;
        let parent = element.parent;
        if self.shadows.is_empty() || element.shadow_child {
            return parent;
        }
        let above = parent?;
        if self.shadows.contains_key(&above) && !self.overlays.contains(&above) {
            return self.placed.get(&node).copied();
        }
        parent.filter(|p| !self.assigned.contains_key(p))
    }

    pub fn shadow_host_of(&self, node: NodeId, memo: Option<&mut FastMap<NodeId, Option<NodeId>>>) -> Option<NodeId> {
        if !self.has_shadow() {
            return None;
        }
        let mut walked = Vec::new();
        let mut cursor = Some(node);
        let found = loop {
            let Some(current) = cursor else { break None };
            if let Some(known) = memo.as_deref().and_then(|m| m.get(&current)) {
                break *known;
            }
            let Some(e) = self.get(current) else { break None };
            if walked.len() > self.len {
                break None;
            }
            walked.push(current);
            if e.shadow_child {
                break e.parent;
            }
            cursor = e.parent;
        };
        if let Some(memo) = memo {
            if memo.len().saturating_add(walked.len()) > crate::limits::ANCESTOR_FILTER_MEMO {
                memo.clear();
            }
            for n in walked {
                memo.insert(n, found);
            }
        }
        found
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.slots.iter_mut().filter_map(|s| s.as_mut())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Element> {
        self.slots.iter().filter_map(|s| s.as_ref())
    }

    pub fn is_inclusive_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut cursor = Some(node);
        while let Some(current) = cursor {
            if current == ancestor {
                return true;
            }
            cursor = self.get(current).and_then(|e| e.parent);
        }
        false
    }

    pub fn subtree(&self, root: NodeId) -> Subtree<'_> {
        Subtree { tree: self, root, next: self.get(root).map(|_| root), shadow: self.has_shadow() }
    }

    pub fn light_subtree(&self, root: NodeId) -> Subtree<'_> {
        Subtree { shadow: false, ..self.subtree(root) }
    }

    pub fn after(&self, node: NodeId, root: NodeId, shadow: bool) -> Option<NodeId> {
        let mut current = node;
        while current != root {
            let element = self.get(current)?;
            if element.next.is_some() {
                return element.next;
            }
            let parent = element.parent?;
            if shadow
                && element.shadow_child
                && let Some(light) = self.get(parent).and_then(|p| p.first_child)
            {
                return Some(light);
            }
            current = parent;
        }
        None
    }

    pub fn collect_subtree(&self, root: NodeId) -> Vec<NodeId> {
        self.subtree(root).collect()
    }
}

pub struct Subtree<'a> {
    tree: &'a Tree,
    root: NodeId,
    next: Option<NodeId>,
    shadow: bool,
}

impl Iterator for Subtree<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let current = self.next?;
        let element = self.tree.get(current)?;
        let inside = if self.shadow { self.tree.first_shadow(current) } else { None };
        self.next = inside.or(element.first_child).or_else(|| self.tree.after(current, self.root, self.shadow));
        Some(current)
    }
}
