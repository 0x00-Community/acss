use std::collections::{HashMap, HashSet};

use super::{Combinator, Complex, Compound, Nest, Scope, SelectorList, Simple, Structural};
use crate::atom::Atom;
use crate::limits;

pub(crate) const ROLE_OWN: u8 = 1;
pub(crate) const ROLE_SUBTREE: u8 = 1 << 1;
pub(crate) const ROLE_SIBLINGS: u8 = 1 << 2;
pub(crate) const ROLE_ALL: u8 = ROLE_OWN | ROLE_SUBTREE | ROLE_SIBLINGS;

#[derive(Default, Debug)]
struct Keys {
    classes: HashSet<Atom>,
    ids: HashSet<Atom>,
    attrs: HashSet<Atom>,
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
    fn of(compound: &Compound) -> Need {
        let mut need = Need::default();
        need.add(compound, 0);
        need
    }

    fn add(&mut self, compound: &Compound, depth: usize) {
        let need = self;
        for simple in &compound.0 {
            match simple {
                Simple::Is(list) | Simple::Where(list) if depth < usize::from(limits::SELECTOR_NESTING) => {
                    if let [only] = list.0.as_slice()
                        && let [inner] = only.compounds.as_slice()
                        && only.relative.is_none()
                    {
                        need.add(inner, depth + 1);
                    }
                }
                Simple::Class(atom, _) => need.classes.push(*atom),
                Simple::Id(atom, _) => need.ids.push(*atom),
                Simple::State(_, state) => need.states |= state.bits(),
                Simple::Type(_, name) => {
                    need.locals.push(name.lower);
                    need.locals.push(name.original);
                }
                _ => {}
            }
        }
    }

    fn met(&self, e: &Subject, change: &Change) -> bool {
        let (classes, ids, states) = match change {
            Change::Classes(c) => (*c, &[][..], 0),
            Change::Id(i) => (&[][..], *i, 0),
            Change::State(bits) => (&[][..], &[][..], *bits),
            Change::Attr(_) => (&[][..], &[][..], 0),
        };
        self.classes.iter().all(|c| classes.contains(c) || e.classes.contains(c))
            && self.ids.iter().all(|i| ids.contains(i) || e.id == Some(*i))
            && (self.states & !states) & !e.state == 0
            && (self.locals.is_empty() || self.locals.contains(&e.local))
    }
}

pub(crate) struct Subject<'a> {
    pub classes: &'a [Atom],
    pub id: Option<Atom>,
    pub state: u64,
    pub local: Atom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Class(Atom),
    Id(Atom),
    Attr(Atom),
    State(u64),
}

#[derive(Default, Debug)]
struct Precise(HashMap<Key, HashSet<Need>>);

impl Precise {
    fn add(&mut self, key: Key, need: &Need) {
        let needs = self.0.entry(key).or_default();
        if !needs.contains(need) {
            needs.insert(need.clone());
        }
    }

    fn hit(&self, key: Key, e: &Subject, change: &Change) -> bool {
        self.0.get(&key).is_some_and(|needs| needs.iter().any(|n| n.met(e, change)))
    }

    fn reached(&self, e: &Subject, change: &Change) -> bool {
        match change {
            Change::Classes(changed) => changed.iter().any(|c| self.hit(Key::Class(*c), e, change)),
            Change::Id(changed) => changed.iter().any(|i| self.hit(Key::Id(*i), e, change)),
            Change::Attr(name) => self.hit(Key::Attr(*name), e, change),
            Change::State(bits) => (0..64).filter(|b| bits & (1u64 << b) != 0).any(|b| self.hit(Key::State(1u64 << b), e, change)),
        }
    }
}

#[derive(Default, Debug)]
struct Required {
    classes: Vec<Atom>,
    ids: Vec<Atom>,
    states: u64,
}

#[derive(Default, Debug)]
pub(crate) struct HasDeps {
    keys: Keys,
    lang: bool,
    every_key: bool,
    structural: bool,
    subjects: Vec<Required>,
}

impl HasDeps {
    fn new(list: &SelectorList) -> HasDeps {
        let mut deps = HasDeps::default();
        deps.add(list, 0);
        for complex in &list.0 {
            let mut required = Required::default();
            for simple in complex.compounds.first().map(|c| c.0.as_slice()).unwrap_or_default() {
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

    fn add(&mut self, list: &SelectorList, depth: usize) {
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
                    Simple::State(_, state) => self.keys.states |= state.bits(),
                    Simple::Lang(_) => self.lang = true,
                    Simple::Structural(_) => self.structural = true,
                    Simple::Is(inner) | Simple::Where(inner) | Simple::Not(inner) | Simple::Has(inner) => self.add(inner, depth + 1),
                    Simple::Nth(nth) => {
                        self.structural = true;
                        if let Some(inner) = &nth.of {
                            self.add(inner, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn hit(&self, change: &Change, lang_attr: Option<Atom>) -> bool {
        if self.every_key {
            return true;
        }
        match change {
            Change::Classes(changed) => changed.iter().any(|c| self.keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| self.keys.ids.contains(c)),
            Change::Attr(name) => self.keys.attrs.contains(name) || (self.lang && Some(*name) == lang_attr),
            Change::State(bits) => self.keys.states & bits != 0,
        }
    }

    pub fn structural(&self) -> bool {
        self.structural
    }

    pub fn may_match(&self, classes: &[Atom], id: Option<Atom>, state: u64) -> bool {
        self.subjects.iter().any(|r| r.classes.iter().all(|c| classes.contains(c)) && r.ids.iter().all(|i| Some(*i) == id) && state & r.states == r.states)
    }
}

pub(crate) fn has_key(list: &SelectorList) -> usize {
    std::ptr::from_ref(list) as usize
}

#[derive(Default, Debug)]
pub(crate) struct Deps {
    own: Keys,
    subtree: Precise,
    siblings: Precise,
    lang_roles: u8,
    later: bool,
    next_run: u32,
    positional: bool,
    empty: bool,
    has_any: bool,
    has_sibling: bool,
    has_lang: bool,
    has_every_key: bool,
    has_keys: Keys,
    has_lists: HashMap<usize, HasDeps>,
    has_unlisted: bool,
}

pub(crate) enum Change<'a> {
    Classes(&'a [Atom]),
    Id(&'a [Atom]),
    Attr(Atom),
    State(u64),
}

impl Deps {
    fn key(&mut self, role: u8, key: Key, need: &Need) {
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
                Key::State(bits) => self.own.states |= bits,
            }
        }
        if role & ROLE_SUBTREE != 0 {
            self.subtree.add(key, need);
        }
        if role & ROLE_SIBLINGS != 0 {
            self.siblings.add(key, need);
        }
    }

    pub fn add_list(&mut self, list: &SelectorList, rightmost: u8, depth: usize) {
        self.add_list_at(list, rightmost, 0, depth);
    }

    fn add_list_at(&mut self, list: &SelectorList, rightmost: u8, distance: u32, depth: usize) {
        if depth > usize::from(limits::SELECTOR_NESTING) {
            self.later = true;
            self.has_unlisted = true;
            return;
        }
        if rightmost & ROLE_SIBLINGS != 0 && rightmost != ROLE_SIBLINGS {
            self.later = true;
        }
        for complex in &list.0 {
            self.add_complex(complex, rightmost, distance, depth);
        }
    }

    fn add_complex(&mut self, complex: &Complex, rightmost: u8, distance: u32, depth: usize) {
        let mut previous = (rightmost, distance);
        for (i, compound) in complex.compounds.iter().enumerate() {
            let (role, distance) = match i.checked_sub(1).and_then(|j| complex.combinators.get(j)) {
                None => (rightmost, distance),
                Some(Combinator::NextSibling) => {
                    let run = if previous.0 == ROLE_SIBLINGS { previous.1.saturating_add(1) } else { 1 };
                    self.next_run = self.next_run.max(run);
                    (ROLE_SIBLINGS, run)
                }
                Some(Combinator::LaterSibling) => {
                    self.later = true;
                    (ROLE_SIBLINGS, u32::MAX)
                }
                Some(Combinator::Descendant | Combinator::Child) => (ROLE_SUBTREE, 0),
            };
            let need = if role & !ROLE_OWN != 0 { Need::of(compound) } else { Need::default() };
            for simple in &compound.0 {
                self.add_simple(simple, role, distance, depth, &need);
            }
            previous = (role, distance);
        }
    }

    fn add_simple(&mut self, simple: &Simple, role: u8, distance: u32, depth: usize, need: &Need) {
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
            Simple::Lang(_) => self.lang_roles |= role,
            Simple::Structural(Structural::Empty) => self.empty = true,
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
                self.has_lists.entry(has_key(list)).or_insert_with(|| HasDeps::new(list));
                self.add_has_list(list, depth + 1);
                self.add_list_at(list, role, distance, depth + 1);
            }
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => self.add_list_at(list, role, distance, depth + 1),
            Simple::Nth(nth) => {
                self.positional = true;
                if let Some(list) = &nth.of {
                    self.add_list_at(list, role, distance, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn add_has_list(&mut self, list: &SelectorList, depth: usize) {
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
                    Simple::State(_, state) => self.has_keys.states |= state.bits(),
                    Simple::Lang(_) => self.has_lang = true,
                    Simple::Is(inner) | Simple::Where(inner) | Simple::Not(inner) | Simple::Has(inner) => self.add_has_list(inner, depth + 1),
                    Simple::Nth(nth) => {
                        if let Some(inner) = &nth.of {
                            self.add_has_list(inner, depth + 1);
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

    pub fn has_hit(&self, change: &Change, lang_attr: Option<Atom>) -> bool {
        if self.has_every_key {
            return true;
        }
        let keys = &self.has_keys;
        match change {
            Change::Classes(changed) => changed.iter().any(|c| keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| keys.ids.contains(c)),
            Change::Attr(name) => keys.attrs.contains(name) || (self.has_lang && Some(*name) == lang_attr),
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
            self.add_list(&n.list, ROLE_ALL, 0);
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

    pub fn sibling_reach(&self) -> Option<u32> {
        if self.later { None } else { Some(self.next_run) }
    }

    pub fn reach(&self, change: &Change, lang_attr: Option<Atom>, subject: &Subject) -> u8 {
        let keys = &self.own;
        let own = match change {
            Change::Classes(changed) => changed.iter().any(|c| keys.classes.contains(c)),
            Change::Id(changed) => changed.iter().any(|c| keys.ids.contains(c)),
            Change::Attr(name) => keys.attrs.contains(name),
            Change::State(bits) => keys.states & bits != 0,
        };
        let mut role = if own { ROLE_OWN } else { 0 };
        if self.subtree.reached(subject, change) {
            role |= ROLE_SUBTREE;
        }
        if self.siblings.reached(subject, change) {
            role |= ROLE_SIBLINGS;
        }
        if let Change::Attr(name) = change {
            role |= ROLE_OWN;
            if self.lang_roles != 0 && Some(*name) == lang_attr {
                role |= ROLE_SUBTREE | (self.lang_roles & ROLE_SIBLINGS);
            }
        }
        role
    }
}
