use std::collections::HashSet;

use super::{Combinator, Complex, Nest, PartNames, Scope, SelectorList, Simple, Structural};
use crate::atom::Atom;
use crate::hash::{FastMap, FastSet};
use crate::limits;
use crate::tree::State;

pub(crate) const ROLE_OWN: u8 = 1;
pub(crate) const ROLE_SUBTREE: u8 = 1 << 1;
pub(crate) const ROLE_SIBLINGS: u8 = 1 << 2;
pub(crate) const ROLE_NTH: u8 = 1 << 3;
pub(crate) const ROLE_ALL: u8 = ROLE_OWN | ROLE_SUBTREE | ROLE_SIBLINGS | ROLE_NTH;

#[derive(Default, Debug)]
struct Keys {
    classes: FastSet<Atom>,
    ids: FastSet<Atom>,
    attrs: FastSet<Atom>,
    states: u64,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Hash)]
struct Need {
    classes: Vec<Atom>,
    ids: Vec<Atom>,
    states: u64,
    locals: Vec<Atom>,
}

impl Need {
    fn of(compound: &[Simple]) -> Need {
        let mut need = Need::default();
        need.add(compound, 0);
        need
    }

    fn items(&self) -> usize {
        self.classes.len() + self.ids.len() + self.locals.len()
    }

    fn with(mut self, outer: Option<&Need>) -> Need {
        let Some(outer) = outer else { return self };
        self.states |= outer.states;
        for (to, from) in [(&mut self.classes, &outer.classes), (&mut self.ids, &outer.ids), (&mut self.locals, &outer.locals)] {
            for item in from {
                if to.len() >= limits::DEP_NEED_ITEMS {
                    break;
                }
                to.push(*item);
            }
        }
        self
    }

    fn add(&mut self, compound: &[Simple], depth: usize) {
        for simple in compound {
            if self.items() >= limits::DEP_NEED_ITEMS {
                return;
            }
            match simple {
                Simple::Is(list) | Simple::Where(list) if depth < usize::from(limits::SELECTOR_NESTING) => {
                    if let [only] = list.0.as_slice()
                        && let Some(rightmost) = only.compounds.first()
                        && only.relative.is_none()
                    {
                        self.add(&rightmost.0, depth + 1);
                    }
                }
                Simple::Class(atom, _) => self.classes.push(*atom),
                Simple::Id(atom, _) => self.ids.push(*atom),
                Simple::State(_, state) => self.states |= state.bits(),
                Simple::Type(_, name) => {
                    self.locals.push(name.lower);
                    self.locals.push(name.original);
                }
                _ => {}
            }
        }
    }

    fn met(&self, e: &Facts) -> bool {
        self.classes.iter().all(|c| e.changed_classes.contains(c) || e.classes.contains(c))
            && self.ids.iter().all(|i| e.changed_ids.contains(i) || e.id == Some(*i))
            && (self.states & !e.changed_states) & !e.state == 0
            && (self.locals.is_empty() || self.locals.contains(&e.local))
    }
}

pub(crate) struct Subject<'a> {
    pub classes: &'a [Atom],
    pub id: Option<Atom>,
    pub state: u64,
    pub local: Atom,
}

pub(crate) enum Lookup<'a> {
    Few(&'a [Atom]),
    Sorted(Vec<Atom>),
}

impl<'a> Lookup<'a> {
    pub fn new(items: &'a [Atom]) -> Lookup<'a> {
        if items.len() <= limits::FACTS_LINEAR {
            return Lookup::Few(items);
        }
        let mut sorted = items.to_vec();
        sorted.sort_unstable();
        Lookup::Sorted(sorted)
    }

    fn contains(&self, atom: &Atom) -> bool {
        match self {
            Lookup::Few(items) => items.contains(atom),
            Lookup::Sorted(items) => items.binary_search(atom).is_ok(),
        }
    }
}

struct Facts<'a> {
    classes: Lookup<'a>,
    changed_classes: Lookup<'a>,
    id: Option<Atom>,
    changed_ids: Lookup<'a>,
    state: u64,
    changed_states: u64,
    local: Atom,
}

impl<'a> Facts<'a> {
    fn of(e: &Subject<'a>, change: &Change<'a>) -> Facts<'a> {
        let (changed_classes, changed_ids, changed_states): (&[Atom], &[Atom], u64) = match change {
            Change::Classes(c) => (c, &[], 0),
            Change::Id(i) => (&[], i, 0),
            Change::State(bits) => (&[], &[], *bits),
            Change::Attr(_) => (&[], &[], 0),
        };
        Facts {
            classes: Lookup::new(e.classes),
            changed_classes: Lookup::new(changed_classes),
            id: e.id,
            changed_ids: Lookup::new(changed_ids),
            state: e.state,
            changed_states,
            local: e.local,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Class(Atom),
    Id(Atom),
    Attr(Atom),
    State(u64),
}

#[derive(Default, Debug)]
struct KeyNeeds {
    any: bool,
    needs: Vec<u32>,
}

#[derive(Default, Debug)]
struct Precise(FastMap<Key, KeyNeeds>);

impl Precise {
    fn add(&mut self, key: Key, need: u32) {
        let entry = self.0.entry(key).or_default();
        if entry.any || entry.needs.contains(&need) {
            return;
        }
        if entry.needs.len() >= limits::DEP_NEEDS_PER_KEY {
            entry.any = true;
            entry.needs = Vec::new();
            return;
        }
        entry.needs.push(need);
    }

    fn each_key(change: &Change, mut visit: impl FnMut(Key) -> bool) -> bool {
        match change {
            Change::Classes(changed) => changed.iter().any(|c| visit(Key::Class(*c))),
            Change::Id(changed) => changed.iter().any(|i| visit(Key::Id(*i))),
            Change::Attr(name) => visit(Key::Attr(*name)),
            Change::State(bits) => (0..64).filter(|b| bits & (1u64 << b) != 0).any(|b| visit(Key::State(1u64 << b))),
        }
    }

    fn reached(&self, needs: &[Need], facts: &Facts, change: &Change) -> bool {
        if self.0.is_empty() {
            return false;
        }
        Precise::each_key(change, |key| {
            self.0.get(&key).is_some_and(|k| k.any || k.needs.iter().any(|n| needs.get(*n as usize).is_none_or(|need| need.met(facts))))
        })
    }
}

#[derive(Default, Debug)]
struct Required {
    classes: Vec<Atom>,
    ids: Vec<Atom>,
    states: u64,
}

pub(crate) const READS_LANG: u8 = 1;
pub(crate) const READS_HEADING: u8 = 2;
pub(crate) const READS_DIR: u8 = 4;

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct AncestorAttrs {
    pub lang: Option<Atom>,
    pub dir: Option<Atom>,
    pub input_type: Option<Atom>,
    pub heading_offset: Option<Atom>,
    pub heading_reset: Option<Atom>,
}

impl AncestorAttrs {
    fn read_by(&self, name: Atom) -> u8 {
        let mut reads = 0;
        if Some(name) == self.lang {
            reads |= READS_LANG;
        }
        if Some(name) == self.dir || Some(name) == self.input_type {
            reads |= READS_DIR;
        }
        if Some(name) == self.heading_offset || Some(name) == self.heading_reset {
            reads |= READS_HEADING;
        }
        reads
    }
}

#[derive(Default, Debug)]
pub(crate) struct HasDeps {
    keys: Keys,
    ancestors: u8,
    every_key: bool,
    structural: bool,
    subjects: Vec<Required>,
}

impl HasDeps {
    fn new(list: &SelectorList, nest: Option<&Nest>) -> HasDeps {
        let mut deps = HasDeps::default();
        deps.add(list, 0, nest, &mut HashSet::new());
        for complex in &list.0 {
            let mut required = Required::default();
            for simple in complex.compounds.first().map(|c| c.0.as_slice()).unwrap_or_default() {
                if required.classes.len() + required.ids.len() >= limits::DEP_NEED_ITEMS {
                    break;
                }
                match simple {
                    Simple::Class(atom, _) => required.classes.push(*atom),
                    Simple::Id(atom, _) => required.ids.push(*atom),
                    Simple::State(_, state) => required.states |= state.bits(),
                    _ => {}
                }
            }
            deps.subjects.push(required);
        }
        deps
    }

    fn add(&mut self, list: &SelectorList, depth: usize, nest: Option<&Nest>, expanded: &mut HashSet<usize>) {
        if depth > usize::from(limits::SELECTOR_NESTING) {
            self.every_key = true;
            self.structural = true;
            return;
        }
        for complex in &list.0 {
            if complex.combinators.iter().chain(complex.relative.iter()).any(|k| matches!(k, Combinator::NextSibling | Combinator::LaterSibling)) {
                self.structural = true;
            }
            for simple in complex.compounds.iter().flat_map(|c| c.0.iter()) {
                match simple {
                    Simple::Id(atom, _) => {
                        self.keys.ids.insert(*atom);
                    }
                    Simple::Class(atom, _) => {
                        self.keys.classes.insert(*atom);
                    }
                    Simple::Attr(attr) => {
                        self.keys.attrs.insert(attr.name.lower);
                        self.keys.attrs.insert(attr.name.original);
                    }
                    Simple::TransitionType(types) => {
                        self.keys.attrs.extend(types.iter().map(|one| one.name.original));
                        self.keys.states |= State::VIEW_TRANSITION.bits();
                    }
                    Simple::State(_, state) => self.keys.states |= state.bits(),
                    Simple::Lang(_) => self.ancestors |= READS_LANG,
                    Simple::Dir(_) => self.ancestors |= READS_DIR,
                    Simple::Heading(_) => self.ancestors |= READS_HEADING,
                    Simple::Structural(Structural::Nesting) => {
                        if let Some(parent) = nest
                            && expanded.insert(std::ptr::from_ref(parent) as usize)
                        {
                            self.add(&parent.list, depth + 1, parent.parent.as_deref(), expanded);
                        }
                    }
                    Simple::Structural(_) => self.structural = true,
                    Simple::Is(inner) | Simple::Where(inner) | Simple::Not(inner) | Simple::Has(inner) => self.add(inner, depth + 1, nest, expanded),
                    Simple::Nth(nth) => {
                        self.structural = true;
                        if let Some(inner) = &nth.of {
                            self.add(inner, depth + 1, nest, expanded);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn hit(&self, change: &Change, ancestors: &AncestorAttrs) -> bool {
        if self.every_key {
            return true;
        }
        match change {
            Change::Classes(changed) => changed.iter().any(|c| self.keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| self.keys.ids.contains(c)),
            Change::Attr(name) => self.keys.attrs.contains(name) || self.ancestors & ancestors.read_by(*name) != 0,
            Change::State(bits) => self.keys.states & bits != 0,
        }
    }

    pub fn structural(&self) -> bool {
        self.structural
    }

    pub fn may_match(&self, classes: &Lookup, id: Option<Atom>, state: u64) -> bool {
        self.subjects.iter().any(|r| r.classes.iter().all(|c| classes.contains(c)) && r.ids.iter().all(|i| Some(*i) == id) && state & r.states == r.states)
    }
}

pub(crate) fn has_key(list: &SelectorList) -> usize {
    std::ptr::from_ref(list) as usize
}

#[derive(Default, Debug)]
pub(crate) struct Deps {
    own: Keys,
    own_states: Precise,
    subtree: Precise,
    siblings: Precise,
    nth: Precise,
    needs: Vec<Need>,
    need_ids: FastMap<Need, u32>,
    lang_roles: u8,
    dir_roles: u8,
    heading_roles: u8,
    later: bool,
    next_run: u32,
    positional: bool,
    empty: bool,
    nth_empty: bool,
    has_any: bool,
    has_sibling: bool,
    has_ancestors: u8,
    has_every_key: bool,
    has_keys: Keys,
    has_lists: FastMap<usize, HasDeps>,
    has_unlisted: bool,
    has_expanded: HashSet<usize>,
}

pub(crate) enum Change<'a> {
    Classes(&'a [Atom]),
    Id(&'a [Atom]),
    Attr(Atom),
    State(u64),
}

impl Deps {
    fn intern(&mut self, compound: &[Simple], outer: Option<&Need>) -> u32 {
        let need = Need::of(compound).with(outer);
        if let Some(id) = self.need_ids.get(&need) {
            return *id;
        }
        let id = u32::try_from(self.needs.len()).unwrap_or(u32::MAX);
        self.needs.push(need.clone());
        self.need_ids.insert(need, id);
        id
    }

    fn key(&mut self, role: u8, key: Key, need: u32) {
        if role & ROLE_OWN != 0 {
            match key {
                Key::Class(a) => {
                    self.own.classes.insert(a);
                }
                Key::Id(a) => {
                    self.own.ids.insert(a);
                }
                Key::Attr(a) => {
                    self.own.attrs.insert(a);
                }
                Key::State(_) => self.own_states.add(key, need),
            }
        }
        if role & ROLE_SUBTREE != 0 {
            self.subtree.add(key, need);
        }
        if role & ROLE_SIBLINGS != 0 {
            self.siblings.add(key, need);
        }
        if role & ROLE_NTH != 0 {
            self.nth.add(key, need);
        }
    }

    pub fn add_list(&mut self, list: &SelectorList, rightmost: u8, depth: usize) {
        self.add_list_at(list, rightmost, 0, depth, None, None);
    }

    pub fn add_rule_list(&mut self, list: &SelectorList, rightmost: u8, nest: Option<&Nest>) {
        self.add_list_at(list, rightmost, 0, 0, nest, None);
    }

    fn add_list_at(&mut self, list: &SelectorList, rightmost: u8, distance: u32, depth: usize, nest: Option<&Nest>, outer: Option<&Need>) {
        if depth > usize::from(limits::SELECTOR_NESTING) {
            self.later = true;
            self.has_unlisted = true;
            return;
        }
        if rightmost & ROLE_SIBLINGS != 0 && rightmost & !ROLE_NTH != ROLE_SIBLINGS {
            self.later = true;
        }
        for complex in &list.0 {
            self.add_complex(complex, rightmost, distance, depth, nest, outer);
        }
    }

    fn add_complex(&mut self, complex: &Complex, rightmost: u8, distance: u32, depth: usize, nest: Option<&Nest>, outer: Option<&Need>) {
        let mut previous = (rightmost, distance);
        for (i, compound) in complex.compounds.iter().enumerate() {
            let (role, distance) = match i.checked_sub(1).and_then(|j| complex.combinators.get(j)) {
                None => (rightmost, distance),
                Some(Combinator::NextSibling | Combinator::LaterSibling) if previous.0 == ROLE_NTH => (ROLE_NTH, 0),
                Some(Combinator::NextSibling) => {
                    let run = if previous.0 & ROLE_SIBLINGS != 0 { previous.1.saturating_add(1) } else { 1 };
                    self.next_run = self.next_run.max(run);
                    (ROLE_SIBLINGS | (previous.0 & ROLE_NTH), run)
                }
                Some(Combinator::LaterSibling) => {
                    self.later = true;
                    (ROLE_SIBLINGS | (previous.0 & ROLE_NTH), u32::MAX)
                }
                Some(Combinator::Descendant | Combinator::Child) => (ROLE_SUBTREE, 0),
            };
            let outer = if i == 0 { outer } else { None };
            if let Some(parted) = compound.parted() {
                self.add_compound(parted.part, (role, distance), depth, nest, outer);
                if let PartNames::Cue(list) = parted.names {
                    self.add_list_at(list, role, distance, depth + 1, nest, None);
                }
                self.add_compound(parted.host, (ROLE_SUBTREE, 0), depth, nest, None);
                previous = (ROLE_SUBTREE, 0);
                continue;
            }
            self.add_compound(&compound.0, (role, distance), depth, nest, outer);
            previous = (role, distance);
        }
    }

    fn add_compound(&mut self, compound: &[Simple], (role, distance): (u8, u32), depth: usize, nest: Option<&Nest>, outer: Option<&Need>) {
        let state = compound.iter().any(|s| matches!(s, Simple::State(..)));
        let need = if role & !ROLE_OWN != 0 || state { self.intern(compound, outer) } else { u32::MAX };
        let lists = compound.iter().any(|s| matches!(s, Simple::Is(_) | Simple::Where(_) | Simple::Not(_) | Simple::Nth(_)));
        let inner = lists.then(|| Need::of(compound).with(outer));
        for simple in compound {
            self.add_simple(simple, role, distance, (depth, need), nest, inner.as_ref());
        }
    }

    fn add_simple(&mut self, simple: &Simple, role: u8, distance: u32, (depth, need): (usize, u32), nest: Option<&Nest>, inner: Option<&Need>) {
        match simple {
            Simple::Id(atom, _) => self.key(role, Key::Id(*atom), need),
            Simple::Class(atom, _) => self.key(role, Key::Class(*atom), need),
            Simple::Attr(attr) => {
                self.key(role, Key::Attr(attr.name.lower), need);
                self.key(role, Key::Attr(attr.name.original), need);
            }
            Simple::State(_, state) => {
                let bits = state.bits();
                for b in (0..64).filter(|b| bits & (1u64 << b) != 0) {
                    self.key(role, Key::State(1u64 << b), need);
                }
            }
            Simple::TransitionType(types) => {
                for one in types.iter() {
                    self.key(role, Key::Attr(one.name.original), need);
                }
                self.key(role, Key::State(State::VIEW_TRANSITION.bits()), need);
            }
            Simple::Lang(_) => self.lang_roles |= role,
            Simple::Dir(_) => self.dir_roles |= role,
            Simple::Heading(_) => self.heading_roles |= role,
            Simple::Structural(Structural::Empty) => {
                self.empty = true;
                self.nth_empty |= role & ROLE_NTH != 0;
            }
            Simple::Structural(
                Structural::FirstChild
                | Structural::LastChild
                | Structural::OnlyChild
                | Structural::FirstOfType
                | Structural::LastOfType
                | Structural::OnlyOfType,
            ) => self.positional = true,
            Simple::Has(list) => {
                self.has_any = true;
                self.has_lists.entry(has_key(list)).or_insert_with(|| HasDeps::new(list, nest));
                self.add_has_list(list, depth + 1, nest);
                self.add_list_at(list, role, distance, depth + 1, nest, None);
            }
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => self.add_list_at(list, role, distance, depth + 1, nest, inner),
            Simple::Host(Some(compound)) | Simple::Slotted(compound) => {
                for simple in &compound.0 {
                    self.add_simple(simple, role, distance, (depth + 1, need), nest, inner);
                }
            }
            Simple::HostContext(compound) => {
                for simple in &compound.0 {
                    self.add_simple(simple, role | ROLE_SUBTREE, distance, (depth + 1, need), nest, inner);
                }
            }
            Simple::Nth(nth) => {
                self.positional = true;
                if let Some(list) = &nth.of {
                    self.add_list_at(list, role, distance, depth + 1, nest, inner);
                    self.add_list_at(list, ROLE_NTH, 0, depth + 1, nest, None);
                }
            }
            _ => {}
        }
    }

    fn add_has_list(&mut self, list: &SelectorList, depth: usize, nest: Option<&Nest>) {
        if depth > usize::from(limits::SELECTOR_NESTING) {
            self.has_sibling = true;
            self.has_every_key = true;
            return;
        }
        for complex in &list.0 {
            if complex.combinators.iter().chain(complex.relative.iter()).any(|k| matches!(k, Combinator::NextSibling | Combinator::LaterSibling)) {
                self.has_sibling = true;
            }
            for simple in complex.compounds.iter().flat_map(|c| c.0.iter()) {
                match simple {
                    Simple::Id(atom, _) => {
                        self.has_keys.ids.insert(*atom);
                    }
                    Simple::Class(atom, _) => {
                        self.has_keys.classes.insert(*atom);
                    }
                    Simple::Attr(attr) => {
                        self.has_keys.attrs.insert(attr.name.lower);
                        self.has_keys.attrs.insert(attr.name.original);
                    }
                    Simple::TransitionType(types) => {
                        self.has_keys.attrs.extend(types.iter().map(|one| one.name.original));
                        self.has_keys.states |= State::VIEW_TRANSITION.bits();
                    }
                    Simple::State(_, state) => self.has_keys.states |= state.bits(),
                    Simple::Lang(_) => self.has_ancestors |= READS_LANG,
                    Simple::Dir(_) => self.has_ancestors |= READS_DIR,
                    Simple::Heading(_) => self.has_ancestors |= READS_HEADING,
                    Simple::Structural(Structural::Nesting) => {
                        if let Some(parent) = nest
                            && self.has_expanded.insert(std::ptr::from_ref(parent) as usize)
                        {
                            self.add_has_list(&parent.list, depth + 1, parent.parent.as_deref());
                        }
                    }
                    Simple::Is(inner) | Simple::Where(inner) | Simple::Not(inner) | Simple::Has(inner) => self.add_has_list(inner, depth + 1, nest),
                    Simple::Nth(nth) => {
                        if let Some(inner) = &nth.of {
                            self.add_has_list(inner, depth + 1, nest);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn has_any(&self) -> bool {
        self.has_any
    }

    pub fn has_list(&self, key: usize) -> Option<&HasDeps> {
        self.has_lists.get(&key)
    }

    pub fn has_unlisted(&self) -> bool {
        self.has_unlisted
    }

    pub fn has_sibling(&self) -> bool {
        self.has_sibling
    }

    pub fn has_hit(&self, change: &Change, ancestors: &AncestorAttrs) -> bool {
        if self.has_every_key {
            return true;
        }
        let keys = &self.has_keys;
        match change {
            Change::Classes(changed) => changed.iter().any(|c| keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| keys.ids.contains(c)),
            Change::Attr(name) => keys.attrs.contains(name) || self.has_ancestors & ancestors.read_by(*name) != 0,
            Change::State(bits) => keys.states & bits != 0,
        }
    }

    pub fn add_nest(&mut self, nest: &Nest) {
        let mut cursor = Some(nest);
        let mut depth = 0;
        while let Some(n) = cursor {
            if depth > limits::PARSE_NESTING {
                break;
            }
            self.add_list_at(&n.list, ROLE_ALL, 0, 0, n.parent.as_deref(), None);
            depth += 1;
            cursor = n.parent.as_deref();
        }
    }

    pub fn add_scope(&mut self, scope: &Scope) {
        let mut cursor = Some(scope);
        let mut depth = 0;
        while let Some(s) = cursor {
            if depth > limits::PARSE_NESTING {
                break;
            }
            for list in [s.start.as_deref(), s.end.as_deref()].into_iter().flatten() {
                self.add_list(list, ROLE_ALL, 0);
            }
            for nest in [s.start_nest.as_deref(), Some(&*s.root_nest)].into_iter().flatten() {
                self.add_nest(nest);
            }
            depth += 1;
            cursor = s.parent.as_deref();
        }
    }

    pub fn positional(&self) -> bool {
        self.positional
    }

    pub fn uses_empty(&self) -> bool {
        self.empty
    }

    pub fn nth_reads_empty(&self) -> bool {
        self.nth_empty
    }

    pub fn sibling_reach(&self) -> Option<u32> {
        if self.later { None } else { Some(self.next_run) }
    }

    pub fn reach(&self, change: &Change, ancestors: &AncestorAttrs, subject: &Subject) -> u8 {
        let keys = &self.own;
        let facts = Facts::of(subject, change);
        let own = match change {
            Change::Classes(changed) => changed.iter().any(|c| keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| keys.ids.contains(c)),
            Change::Attr(name) => keys.attrs.contains(name),
            Change::State(_) => self.own_states.reached(&self.needs, &facts, change),
        };
        let mut role = if own { ROLE_OWN } else { 0 };
        if self.subtree.reached(&self.needs, &facts, change) {
            role |= ROLE_SUBTREE;
        }
        if self.siblings.reached(&self.needs, &facts, change) {
            role |= ROLE_SIBLINGS;
        }
        if self.nth.reached(&self.needs, &facts, change) {
            role |= ROLE_NTH;
        }
        if let Change::Attr(name) = change {
            let reads = ancestors.read_by(*name);
            for (bit, roles) in [(READS_LANG, self.lang_roles), (READS_DIR, self.dir_roles), (READS_HEADING, self.heading_roles)] {
                if reads & bit != 0 && roles != 0 {
                    role |= ROLE_SUBTREE | (roles & (ROLE_SIBLINGS | ROLE_NTH));
                }
            }
        }
        role
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::Atoms;
    use crate::selectors::{ParseContext, parse_list};
    use crate::tests::growth;

    fn deps_of(atoms: &mut Atoms, css: &[String]) -> Deps {
        let mut deps = Deps::default();
        for text in css {
            let list = parse_list(&mut ParseContext::new(atoms), text).unwrap();
            deps.add_list(&list, ROLE_OWN, 0);
        }
        deps
    }

    #[test]
    fn huge_compounds_stay_linear() {
        growth::assert_linear(400, |size| {
            let mut atoms = Atoms::default();
            let compound: String = (0..size).map(|i| format!(".c{i}")).collect();
            let rules: Vec<String> = (0..100).map(|r| format!("{compound}:hover .x{r}")).collect();
            let (took, ()) = growth::timed(|| {
                let deps = deps_of(&mut atoms, &rules);
                assert_eq!(deps.needs.len(), 1);
                assert!(deps.needs.iter().all(|n| n.items() <= limits::DEP_NEED_ITEMS));
                let classes: Vec<Atom> = (0..size).map(|i| atoms.intern(&format!("c{i}"))).collect();
                let local = atoms.intern("div");
                let subject = Subject { classes: &classes, id: None, state: 0, local };
                for _ in 0..100 {
                    let role = deps.reach(&Change::Classes(&classes), &AncestorAttrs::default(), &subject);
                    assert_ne!(role & ROLE_SUBTREE, 0);
                }
            });
            took
        });
    }

    #[test]
    fn many_classes_times_many_needs_stay_fast() {
        let mut atoms = Atoms::default();
        let rules: Vec<String> = (0..64).map(|r| format!("{}:hover .x", (0..32).map(|c| format!(".g{r}-{c}")).collect::<String>())).collect();
        let deps = deps_of(&mut atoms, &rules);
        let mut classes: Vec<Atom> = (0..200_000).map(|i| atoms.intern(&format!("e{i}"))).collect();
        classes.extend((0..64).flat_map(|r| (0..31).map(move |c| (r, c))).map(|(r, c)| atoms.intern(&format!("g{r}-{c}"))));
        let local = atoms.intern("div");
        let hover = crate::tree::State::HOVER.bits();
        let subject = Subject { classes: &classes, id: None, state: hover, local };
        growth::assert_within(std::time::Duration::from_secs(2), || {
            let (took, ()) = growth::timed(|| {
                for _ in 0..if cfg!(debug_assertions) { 3 } else { 30 } {
                    assert_eq!(deps.reach(&Change::State(hover), &AncestorAttrs::default(), &subject) & ROLE_SUBTREE, 0);
                    assert_eq!(deps.reach(&Change::Classes(&classes[180_000..]), &AncestorAttrs::default(), &subject) & ROLE_SUBTREE, 0);
                }
            });
            took
        });
    }

    #[test]
    fn many_distinct_compounds_on_one_key_turn_coarse() {
        let mut atoms = Atoms::default();
        let rules: Vec<String> = (0..5000).map(|r| format!(".g{r}:hover .x")).collect();
        let deps = deps_of(&mut atoms, &rules);
        let hover = Key::State(crate::tree::State::HOVER.bits());
        let entry = deps.subtree.0.get(&hover).unwrap();
        assert!(entry.any && entry.needs.is_empty());
        let local = atoms.intern("div");
        let subject = Subject { classes: &[], id: None, state: crate::tree::State::HOVER.bits(), local };
        assert_ne!(deps.reach(&Change::State(crate::tree::State::HOVER.bits()), &AncestorAttrs::default(), &subject) & ROLE_SUBTREE, 0);
    }

    #[test]
    fn requirements_filter_subtree_marks() {
        let mut atoms = Atoms::default();
        let deps = deps_of(&mut atoms, &[":where(.peer):hover ~ .x".to_owned(), ".group:hover .y".to_owned()]);
        let local = atoms.intern("div");
        let hover = crate::tree::State::HOVER.bits();
        let plain = Subject { classes: &[], id: None, state: hover, local };
        assert_eq!(deps.reach(&Change::State(hover), &AncestorAttrs::default(), &plain) & (ROLE_SUBTREE | ROLE_SIBLINGS), 0);
        let group = [atoms.intern("group")];
        let grouped = Subject { classes: &group, id: None, state: hover, local };
        assert_eq!(deps.reach(&Change::State(hover), &AncestorAttrs::default(), &grouped) & (ROLE_SUBTREE | ROLE_SIBLINGS), ROLE_SUBTREE);
    }
}
