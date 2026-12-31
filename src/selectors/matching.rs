use super::deps::{ROLE_ALL, ROLE_NTH, ROLE_OWN, ROLE_SIBLINGS, ROLE_SUBTREE, has_key};
use super::{
    AttrOp, CaseFlag, Combinator, Complex, Compound, Nest, NsMatch, Nth, NthKind, PartNames, Pseudo, Scope, ScrollSide, ScrollbarState, SelectorList, Simple,
    Structural,
};
use crate::atom::Atoms;
use crate::engine::Host;
use crate::limits;
use crate::properties::WritingAxes;
use crate::properties::keywords::Direction;
use crate::tree::{
    CHILD_EDGE_SELF, CHILD_EDGE_SUBTREE, CHILD_NTH_OF_SELF, CHILD_NTH_OF_SUBTREE, CHILD_POSITION_SELF, CHILD_POSITION_SUBTREE, CHILD_SIBLINGS_SELF,
    CHILD_SIBLINGS_SUBTREE, Element, NodeId, State, Tree,
};

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

#[derive(Default)]
pub(crate) struct NthCache {
    indices: crate::hash::FastMap<(NodeId, u8), i64>,
    langs: crate::hash::FastMap<NodeId, Option<std::sync::Arc<str>>>,
    directions: crate::hash::FastMap<NodeId, Direction>,
    heading_offsets: crate::hash::FastMap<NodeId, i32>,
}

impl NthCache {
    pub fn clear(&mut self) {
        self.indices.clear();
        self.langs.clear();
        self.directions.clear();
        self.heading_offsets.clear();
    }
}

#[derive(Clone)]
pub(crate) struct PartHost {
    pub host: NodeId,
    pub names: std::sync::Arc<[Box<str>]>,
    pub slotted: Vec<(NodeId, NodeId)>,
}

pub(crate) struct Ctx<'a, H: Host> {
    pub tree: &'a Tree,
    pub atoms: &'a Atoms,
    pub host: &'a H,
    pub scope: Option<NodeId>,
    pub shadow_host: Option<NodeId>,
    pub slotted: Vec<(NodeId, NodeId)>,
    pub parts: Vec<PartHost>,
    nth: &'a mut NthCache,
    element_steps: u32,
    step_limit: u32,
    has_steps: u32,
    has_limit: u32,
    over_budget: bool,
    pub exhausted: bool,
    pseudo: bool,
    cue_root: bool,
    pub scrollbar: ScrollbarState,
    pub pseudo_state: State,
    pub scroll_button: Option<(ScrollSide, WritingAxes)>,
    pub highlight: &'a str,
    in_has: bool,
    pub nesting: Option<&'a Nest>,
    role: u8,
    pub recording: bool,
    pub anchors: Vec<(NodeId, u8, usize)>,
    pub child_flags: Vec<(NodeId, u16)>,
    pub device: Option<&'a crate::values::Device>,
    pub environment: Option<&'a crate::properties::substitute::Environment>,
    pub containers: crate::hash::FastMap<NodeId, crate::scroll_state::Asked>,
}

impl<'a, H: Host> Ctx<'a, H> {
    pub fn new(tree: &'a Tree, atoms: &'a Atoms, host: &'a H, scope: Option<NodeId>, nth: &'a mut NthCache) -> Self {
        Ctx {
            tree,
            atoms,
            host,
            scope,
            shadow_host: None,
            slotted: Vec::new(),
            parts: Vec::new(),
            nth,
            element_steps: 0,
            step_limit: limits::MATCH_STEPS,
            has_steps: 0,
            has_limit: limits::HAS_STEPS,
            over_budget: false,
            exhausted: false,
            pseudo: false,
            cue_root: false,
            scrollbar: ScrollbarState::default(),
            pseudo_state: State::default(),
            scroll_button: None,
            highlight: "",
            in_has: false,
            nesting: None,
            role: ROLE_OWN,
            recording: false,
            anchors: Vec::new(),
            child_flags: Vec::new(),
            device: None,
            environment: None,
            containers: Default::default(),
        }
    }

    #[cfg(test)]
    pub fn steps(&self) -> (u32, u32) {
        (self.element_steps, self.has_steps)
    }

    pub fn ask_for(&mut self, pseudo: Pseudo, node: NodeId, axes: WritingAxes) {
        if pseudo.has_states() {
            self.pseudo_state = self.tree.pseudo_state(node, pseudo);
        }
        if let Pseudo::ScrollButton(side) = pseudo {
            self.scroll_button = Some((side, axes));
            let enabled = !self.pseudo_state.intersects(State::DISABLED);
            self.pseudo_state.set(State::ENABLED, enabled);
        }
    }

    fn begin_match(&mut self) {
        self.over_budget = false;
        self.step_limit = self.element_steps.saturating_add(limits::MATCH_STEPS).min(limits::ELEMENT_MATCH_STEPS);
        self.has_limit = limits::HAS_STEPS;
    }

    #[cold]
    fn give_up(&mut self) -> bool {
        self.over_budget = true;
        self.exhausted = true;
        self.step_limit = 0;
        self.has_limit = 0;
        false
    }

    fn tick(&mut self) -> bool {
        if self.in_has {
            return self.tick_has();
        }
        self.element_steps = self.element_steps.saturating_add(1);
        self.element_steps <= self.step_limit || self.give_up()
    }

    fn tick_has(&mut self) -> bool {
        self.has_steps = self.has_steps.saturating_add(1);
        self.has_steps <= self.has_limit || self.give_up()
    }

    pub(crate) fn charge(&mut self, steps: usize) -> bool {
        let steps = u32::try_from(steps).unwrap_or(u32::MAX);
        if self.in_has {
            self.has_steps = self.has_steps.saturating_add(steps);
            self.has_steps <= self.has_limit || self.give_up()
        } else {
            self.element_steps = self.element_steps.saturating_add(steps);
            self.element_steps <= self.step_limit || self.give_up()
        }
    }

    fn element(&self, node: NodeId) -> Option<&'a Element> {
        self.tree.get(node)
    }

    pub(crate) fn sibling_position(&mut self, node: NodeId) -> (u32, u32) {
        sibling_position(self.tree, self.nth, node)
    }

    fn note_parent(&mut self, node: NodeId, own: u16, deep: u16, role: u8) {
        if !self.recording || self.in_has {
            return;
        }
        if let Some(parent) = self.tree.get(node).and_then(|e| e.parent) {
            self.child_flags.push((parent, if role & !ROLE_NTH == ROLE_OWN { own } else { deep }));
        }
    }
}

pub(crate) fn matches_element<H: Host>(ctx: &mut Ctx<'_, H>, list: &SelectorList, node: NodeId) -> bool {
    ctx.element_steps = 0;
    ctx.begin_match();
    let matched = matches_list(ctx, list, node);
    matched && !ctx.over_budget
}

pub(crate) fn start_element<H: Host>(ctx: &mut Ctx<'_, H>) {
    ctx.element_steps = 0;
}

pub(crate) fn with_steps_of_element<H: Host>(ctx: &mut Ctx<'_, H>, steps: &std::cell::Cell<u32>, ask: impl FnOnce(&mut Ctx<'_, H>) -> bool) -> bool {
    ctx.element_steps = steps.get();
    ctx.begin_match();
    let holds = ask(ctx);
    steps.set(ctx.element_steps);
    holds && !ctx.over_budget
}

pub(crate) fn matches_one<H: Host>(ctx: &mut Ctx<'_, H>, complex: &Complex, node: NodeId) -> bool {
    if ctx.element_steps > limits::ELEMENT_MATCH_STEPS {
        ctx.exhausted = true;
        return false;
    }
    ctx.begin_match();
    let matched = !complex.has_pseudo_element && matches_complex(ctx, complex, node, None);
    matched && !ctx.over_budget
}

pub(crate) fn matches_pseudo<H: Host>(ctx: &mut Ctx<'_, H>, complex: &Complex, node: NodeId, pseudo: Pseudo) -> bool {
    if complex.pseudo != Some(pseudo.of_rules()) {
        return false;
    }
    if ctx.element_steps > limits::ELEMENT_MATCH_STEPS {
        ctx.exhausted = true;
        return false;
    }
    ctx.begin_match();
    ctx.pseudo = true;
    let matched = matches_complex(ctx, complex, node, None);
    ctx.pseudo = false;
    matched && !ctx.over_budget
}

fn scoped_list<'a, H: Host>(ctx: &mut Ctx<'a, H>, list: &SelectorList, node: NodeId, root: Option<NodeId>, nest: Option<&'a Nest>) -> bool {
    let outer = (ctx.scope, ctx.nesting, std::mem::replace(&mut ctx.pseudo, false), std::mem::replace(&mut ctx.role, ROLE_ALL));
    ctx.scope = root;
    ctx.nesting = nest;
    let matched = matches_list(ctx, list, node);
    (ctx.scope, ctx.nesting, ctx.pseudo, ctx.role) = outer;
    matched
}

fn outside_limit<'a, H: Host>(ctx: &mut Ctx<'a, H>, scope: &'a Scope, root: NodeId, node: NodeId) -> bool {
    let Some(end) = &scope.end else { return true };
    let mut cursor = Some(node);
    while let Some(current) = cursor {
        if !ctx.tick() {
            return false;
        }
        if scoped_list(ctx, end, current, Some(root), Some(&scope.root_nest)) {
            return false;
        }
        if current == root {
            return true;
        }
        cursor = ctx.element(current).and_then(|e| e.parent);
    }
    true
}

fn is_scope_root<'a, H: Host>(ctx: &mut Ctx<'a, H>, scope: &'a Scope, owner: Option<NodeId>, candidate: NodeId, depth: u8) -> bool {
    if depth > limits::PARSE_NESTING {
        return false;
    }
    let Some(start) = &scope.start else {
        return match owner {
            Some(owner) => owner == candidate,
            None => ctx.tree.document_element == Some(candidate),
        };
    };
    let nest = scope.start_nest.as_deref();
    let Some(parent) = &scope.parent else {
        return scoped_list(ctx, start, candidate, None, nest);
    };
    let mut cursor = Some(candidate);
    while let Some(outer) = cursor {
        if !ctx.tick() {
            return false;
        }
        if is_scope_root(ctx, parent, owner, outer, depth.saturating_add(1))
            && outside_limit(ctx, parent, outer, candidate)
            && scoped_list(ctx, start, candidate, Some(outer), nest)
        {
            return true;
        }
        cursor = ctx.element(outer).and_then(|e| e.parent);
    }
    false
}

pub(crate) fn matches_scoped<'a, H: Host>(
    ctx: &mut Ctx<'a, H>,
    scope: &'a Scope,
    owner: Option<NodeId>,
    node: NodeId,
    mut matches: impl FnMut(&mut Ctx<'a, H>) -> bool,
) -> Option<u32> {
    ctx.begin_match();
    let outer = ctx.scope;
    let mut cursor = Some(node);
    let mut distance = 0u32;
    let mut found = None;
    while let Some(candidate) = cursor {
        if !ctx.tick() {
            break;
        }
        if is_scope_root(ctx, scope, owner, candidate, 0) && outside_limit(ctx, scope, candidate, node) {
            ctx.scope = Some(candidate);
            let matched = matches(ctx);
            ctx.scope = outer;
            if matched {
                found = Some(distance);
                break;
            }
        }
        cursor = ctx.element(candidate).and_then(|e| e.parent);
        distance = distance.saturating_add(1);
    }
    found
}

fn matches_list<H: Host>(ctx: &mut Ctx<'_, H>, list: &SelectorList, node: NodeId) -> bool {
    list.0.iter().any(|c| !c.has_pseudo_element && matches_complex(ctx, c, node, None))
}

fn step(ctx: &mut Ctx<'_, impl Host>, comb: Combinator, node: NodeId) -> Option<NodeId> {
    let e = ctx.element(node)?;
    if ctx.shadow_host == Some(node) {
        return None;
    }
    match comb {
        Combinator::Descendant | Combinator::Child => e.parent,
        Combinator::NextSibling | Combinator::LaterSibling => e.prev,
    }
}

pub(crate) fn matches_slotted<H: Host>(ctx: &mut Ctx<'_, H>, complex: &Complex, node: NodeId, pseudo: Option<Pseudo>) -> bool {
    let Some(inner) = complex.slotted() else { return false };
    let Some(host) = ctx.shadow_host else { return false };
    if complex.pseudo != pseudo.map(Pseudo::of_rules) {
        return false;
    }
    if ctx.element_steps > limits::ELEMENT_MATCH_STEPS {
        ctx.exhausted = true;
        return false;
    }
    ctx.begin_match();
    ctx.shadow_host = None;
    let slotted = matches_compound(ctx, inner, node);
    ctx.shadow_host = Some(host);
    if !slotted {
        return false;
    }
    let Some(slot) = ctx.slotted.iter().find(|(tree, _)| *tree == host).map(|(_, slot)| *slot) else { return false };
    ctx.pseudo = pseudo.is_some();
    let matched = matches_complex(ctx, complex, slot, None);
    ctx.pseudo = false;
    matched && !ctx.over_budget
}

pub(crate) fn matches_part<H: Host>(ctx: &mut Ctx<'_, H>, complex: &Complex, node: NodeId, pseudo: Option<Pseudo>, at: &PartHost) -> bool {
    let Some(parted) = complex.part() else { return false };
    if ctx.element_steps > limits::ELEMENT_MATCH_STEPS {
        ctx.exhausted = true;
        return false;
    }
    ctx.begin_match();
    let named = complex.pseudo == pseudo.map(Pseudo::of_rules)
        && parted.names.iter().all(|name| ctx.charge(1) && at.names.binary_search_by(|known| (**known).cmp(name)).is_ok());
    if !named {
        return false;
    }
    let tree = ctx.shadow_host.take();
    ctx.pseudo = pseudo.is_some();
    ctx.cue_root = parted.names.of_cue() && at.names.binary_search_by(|known| (**known).cmp(super::CUE)).is_ok();
    let cue = match parted.names {
        PartNames::Given(_) => true,
        PartNames::Cue(list) => matches_list(ctx, list, node),
    };
    let part = cue && parted.part.iter().all(|s| matches_simple(ctx, s, node));
    ctx.pseudo = false;
    ctx.cue_root = false;
    ctx.shadow_host = tree;
    if !part {
        return false;
    }
    if let Some(Simple::Slotted(inner)) = parted.host.iter().find(|s| matches!(s, Simple::Slotted(_))) {
        ctx.shadow_host = None;
        let slotted = matches_compound(ctx, inner, at.host);
        ctx.shadow_host = tree;
        let slot = at.slotted.iter().find(|(of, _)| Some(*of) == tree).map(|(_, slot)| *slot);
        let Some(slot) = slot.filter(|_| slotted) else { return false };
        let outer = std::mem::replace(&mut ctx.role, ROLE_SUBTREE);
        let matched = parted.host.iter().all(|s| matches_simple(ctx, s, slot)) && matches_around(ctx, complex, slot, None, ROLE_SUBTREE);
        ctx.role = outer;
        return matched && !ctx.over_budget;
    }
    let outer = std::mem::replace(&mut ctx.role, ROLE_SUBTREE);
    let host = if tree == Some(at.host) { matches_featureless(ctx, parted.host, at.host) } else { parted.host.iter().all(|s| matches_simple(ctx, s, at.host)) };
    let matched = host && matches_around(ctx, complex, at.host, None, ROLE_SUBTREE);
    ctx.role = outer;
    matched && !ctx.over_budget
}

fn matches_complex<H: Host>(ctx: &mut Ctx<'_, H>, c: &Complex, node: NodeId, anchor: Option<NodeId>) -> bool {
    let outer = ctx.role;
    let matched = matches_complex_at(ctx, c, node, anchor, outer);
    ctx.role = outer;
    matched
}

const INLINE_PENDING: usize = 8;

#[derive(Default)]
struct Pending {
    inline: [Option<(usize, NodeId)>; INLINE_PENDING],
    len: usize,
    spill: Vec<(usize, NodeId)>,
}

impl Pending {
    fn push(&mut self, item: (usize, NodeId)) {
        match self.inline.get_mut(self.len) {
            Some(slot) if self.spill.is_empty() => {
                *slot = Some(item);
                self.len += 1;
            }
            _ => self.spill.push(item),
        }
    }

    fn pop(&mut self) -> Option<(usize, NodeId)> {
        if let Some(item) = self.spill.pop() {
            return Some(item);
        }
        self.len = self.len.checked_sub(1)?;
        self.inline.get_mut(self.len).and_then(Option::take)
    }
}

fn role_of(comb: Combinator, outer: u8) -> u8 {
    match comb {
        Combinator::Descendant | Combinator::Child => ROLE_SUBTREE,
        Combinator::NextSibling | Combinator::LaterSibling => ROLE_SIBLINGS | (outer & ROLE_NTH),
    }
}

fn matches_complex_at<H: Host>(ctx: &mut Ctx<'_, H>, c: &Complex, node: NodeId, anchor: Option<NodeId>, outer: u8) -> bool {
    let Some(first) = c.compounds.first() else { return false };
    matches_compound(ctx, first, node) && matches_around(ctx, c, node, anchor, outer)
}

fn matches_around<H: Host>(ctx: &mut Ctx<'_, H>, c: &Complex, node: NodeId, anchor: Option<NodeId>, outer: u8) -> bool {
    let n = c.compounds.len();
    let last = if anchor.is_some() { n } else { n.saturating_sub(1) };
    if last == 0 {
        return true;
    }
    let comb_at = |k: usize| -> Option<Combinator> { if k + 1 < n { c.combinators.get(k).copied() } else { c.relative } };
    let Some(comb) = comb_at(0) else { return false };
    if matches!(comb, Combinator::NextSibling | Combinator::LaterSibling) {
        ctx.note_parent(node, CHILD_SIBLINGS_SELF, CHILD_SIBLINGS_SUBTREE, outer);
    }
    let mut stack = Pending::default();
    match step(ctx, comb, node) {
        Some(next) => stack.push((0, next)),
        None => return false,
    }
    while let Some((k, candidate)) = stack.pop() {
        if !ctx.tick() {
            return false;
        }
        let Some(comb) = comb_at(k) else { return false };
        let level = k + 1;
        let matched = if level < n {
            match c.compounds.get(level) {
                Some(compound) => {
                    ctx.role = role_of(comb, outer);
                    let matched = matches_compound(ctx, compound, candidate);
                    ctx.role = outer;
                    matched
                }
                None => false,
            }
        } else {
            Some(candidate) == anchor
        };
        if matched {
            if matches!(comb, Combinator::Descendant | Combinator::LaterSibling)
                && let Some(alternative) = step(ctx, comb, candidate)
            {
                stack.push((k, alternative));
            }
            if level == last {
                return true;
            }
            let Some(next_comb) = comb_at(level) else { return false };
            if matches!(next_comb, Combinator::NextSibling | Combinator::LaterSibling) {
                ctx.note_parent(candidate, CHILD_SIBLINGS_SELF, CHILD_SIBLINGS_SUBTREE, role_of(comb, 0));
            }
            match step(ctx, next_comb, candidate) {
                Some(next) => stack.push((level, next)),
                None if matches!(next_comb, Combinator::Descendant | Combinator::Child) => return false,
                None => {}
            }
        } else {
            match comb {
                Combinator::Descendant => match step(ctx, comb, candidate) {
                    Some(parent) => stack.push((k, parent)),
                    None => return false,
                },
                Combinator::LaterSibling => {
                    if let Some(prev) = step(ctx, comb, candidate) {
                        stack.push((k, prev));
                    }
                }
                Combinator::Child | Combinator::NextSibling => {}
            }
        }
    }
    false
}

fn matches_compound<H: Host>(ctx: &mut Ctx<'_, H>, compound: &Compound, node: NodeId) -> bool {
    if ctx.element(node).is_none_or(|e| e.fragment) {
        return false;
    }
    if ctx.shadow_host == Some(node) {
        return matches_featureless(ctx, &compound.0, node);
    }
    compound.0.iter().all(|s| matches_simple(ctx, s, node))
}

fn matches_featureless<H: Host>(ctx: &mut Ctx<'_, H>, compound: &[Simple], node: NodeId) -> bool {
    super::may_be_host(compound) && compound.iter().all(|s| matches_simple(ctx, s, node))
}

fn matches_as_host<H: Host>(ctx: &mut Ctx<'_, H>, compound: &Compound, node: NodeId) -> bool {
    let outer = ctx.shadow_host.take();
    let matched = matches_compound(ctx, compound, node);
    ctx.shadow_host = outer;
    matched
}

fn namespace_ok(ctx: &Ctx<'_, impl Host>, ns: &NsMatch, e: &Element) -> bool {
    match ns {
        NsMatch::Unspecified | NsMatch::Any => true,
        NsMatch::NoNamespace => ctx.atoms.get("") == Some(e.namespace),
        NsMatch::Url { atom, .. } => *atom == e.namespace,
    }
}

fn matches_simple<H: Host>(ctx: &mut Ctx<'_, H>, simple: &Simple, node: NodeId) -> bool {
    if !ctx.charge(1) {
        return false;
    }
    let Some(e) = ctx.element(node) else { return false };
    match simple {
        Simple::Universal(ns) => namespace_ok(ctx, ns, e),
        Simple::Type(ns, name) => namespace_ok(ctx, ns, e) && e.local == if e.folds_case() { name.lower } else { name.original },
        Simple::Id(atom, _) => e.dom_id == Some(*atom),
        Simple::Class(atom, _) => e.classes.contains(atom),
        Simple::Attr(attr) if attr.op == AttrOp::CustomState => ctx.host.attr(node, Some(crate::CUSTOM_STATES), &attr.name.text).is_some(),
        Simple::Attr(attr) => {
            let ns = match &attr.ns {
                NsMatch::Unspecified | NsMatch::NoNamespace => Some(""),
                NsMatch::Any => None,
                NsMatch::Url { url, .. } => Some(&**url),
            };
            if !ctx.charge(attr.value.len() / limits::MATCH_BYTES_PER_STEP) {
                return false;
            }
            let folds = e.folds_case();
            let name: &str = if folds { &attr.html_name } else { &attr.name.text };
            let insensitive = |ns: &str| match attr.case {
                CaseFlag::Insensitive => true,
                CaseFlag::Sensitive => false,
                CaseFlag::Default => folds && ns.is_empty() && attr.html_insensitive,
            };
            match ns {
                Some(ns) => ctx.host.attr(node, Some(ns), name).is_some_and(|value| attribute_value(attr.op, value, &attr.value, insensitive(ns))),
                None if attr.op == AttrOp::Exists => ctx.host.attr(node, None, name).is_some(),
                None => {
                    let local = if folds { attr.name.lower } else { attr.name.original };
                    e.attributes
                        .iter()
                        .filter(|(_, l)| *l == local)
                        .filter_map(|(ns, _)| ctx.atoms.name(*ns))
                        .filter(|ns| *ns != crate::CUSTOM_STATES)
                        .any(|ns| ctx.host.attr(node, Some(ns), name).is_some_and(|value| attribute_value(attr.op, value, &attr.value, insensitive(ns))))
                }
            }
        }
        Simple::State(_, bits) => e.state.contains(*bits),
        Simple::Structural(s) => {
            let role = ctx.role;
            match s {
                Structural::FirstChild | Structural::LastChild | Structural::OnlyChild => ctx.note_parent(node, CHILD_EDGE_SELF, CHILD_EDGE_SUBTREE, role),
                Structural::FirstOfType | Structural::LastOfType | Structural::OnlyOfType => {
                    ctx.note_parent(node, CHILD_POSITION_SELF, CHILD_POSITION_SUBTREE, role)
                }
                Structural::Root | Structural::Empty | Structural::Scope | Structural::Nesting => {}
            }
            structural(ctx, *s, node, e)
        }
        Simple::Nth(nth) => {
            let role = ctx.role;
            ctx.note_parent(node, CHILD_POSITION_SELF, CHILD_POSITION_SUBTREE, role);
            if nth.of.is_some() {
                ctx.note_parent(node, CHILD_NTH_OF_SELF, CHILD_NTH_OF_SUBTREE, role);
            }
            ctx.role = role | ROLE_NTH;
            let matched = matches_nth(ctx, nth, node);
            ctx.role = role;
            matched
        }
        Simple::Is(list) | Simple::Where(list) => matches_list(ctx, list, node),
        Simple::Not(list) => {
            let inner = matches_list(ctx, list, node);
            !inner && !ctx.over_budget
        }
        Simple::Has(list) => {
            if ctx.recording {
                ctx.anchors.push((node, ctx.role, has_key(list)));
            }
            let outer = std::mem::replace(&mut ctx.in_has, true);
            let matched = matches_has(ctx, list, node);
            ctx.in_has = outer;
            matched
        }
        Simple::Lang(ranges) => matches_lang(ctx, ranges, node),
        Simple::Dir(wanted) => direction_of(ctx, node) == Some(*wanted),
        Simple::BaseSelect => true,
        Simple::Heading(levels) => {
            if !ctx.charge(levels.len()) {
                return false;
            }
            let level = ctx.atoms.name(e.local).and_then(|n| n.strip_prefix('h')).and_then(|d| d.parse::<i32>().ok()).filter(|l| (1..=6).contains(l));
            let Some(level) = level.filter(|_| e.html) else { return false };
            let Some(offset) = heading_offset(ctx, node) else { return false };
            let level = level.saturating_add(offset).min(MAX_HEADING_LEVEL);
            levels.is_empty() || levels.contains(&level)
        }
        Simple::PseudoElement(_) => ctx.pseudo,
        Simple::Highlight(name) => ctx.pseudo && name.as_deref().is_none_or(|name| name == ctx.highlight),
        Simple::Scrollbar(_, state) => ctx.scrollbar.contains(*state),
        Simple::PseudoState(_, state) => ctx.pseudo_state.contains(*state),
        Simple::ScrollButton(side) => {
            ctx.pseudo && ctx.scroll_button.is_some_and(|(asked, axes)| &**side == "*" || ScrollSide::read(side, axes) == Some(asked))
        }
        Simple::Host(inner) => ctx.shadow_host == Some(node) && inner.as_deref().is_none_or(|c| matches_as_host(ctx, c, node)),
        Simple::HostContext(inner) => {
            if ctx.shadow_host != Some(node) {
                return false;
            }
            let mut cursor = Some(node);
            while let Some(current) = cursor {
                if !ctx.tick() {
                    return false;
                }
                if matches_as_host(ctx, inner, current) {
                    return true;
                }
                cursor = ctx.element(current).and_then(|e| e.parent);
            }
            false
        }
        Simple::Slotted(_) => true,
        Simple::TransitionType(types) => {
            ctx.element(node).is_some_and(|e| e.state.contains(State::VIEW_TRANSITION))
                && types.iter().any(|one| ctx.host.attr(node, Some(crate::CUSTOM_STATES), &one.name.text).is_some())
        }
        Simple::Part(_) | Simple::Transition(_) | Simple::Cue(_) => false,
        Simple::Never(_) | Simple::Unmatchable | Simple::Unparsed(_) => false,
    }
}

fn eq(a: &str, b: &str, insensitive: bool) -> bool {
    if insensitive { a.eq_ignore_ascii_case(b) } else { a == b }
}

fn starts(haystack: &str, needle: &str, insensitive: bool) -> bool {
    haystack.get(..needle.len()).is_some_and(|h| eq(h, needle, insensitive))
}

fn ends(haystack: &str, needle: &str, insensitive: bool) -> bool {
    haystack.len() >= needle.len() && haystack.get(haystack.len() - needle.len()..).is_some_and(|h| eq(h, needle, insensitive))
}

fn attribute_value(op: AttrOp, value: &str, wanted: &str, insensitive: bool) -> bool {
    match op {
        AttrOp::Exists | AttrOp::CustomState => true,
        AttrOp::Equals => eq(value, wanted, insensitive),
        AttrOp::Includes => {
            !wanted.is_empty()
                && !wanted.contains(|c: char| c.is_ascii_whitespace())
                && value.split(|c: char| c.is_ascii_whitespace()).any(|w| eq(w, wanted, insensitive))
        }
        AttrOp::DashMatch => eq(value, wanted, insensitive) || (starts(value, wanted, insensitive) && value.as_bytes().get(wanted.len()) == Some(&b'-')),
        AttrOp::Prefix => !wanted.is_empty() && starts(value, wanted, insensitive),
        AttrOp::Suffix => !wanted.is_empty() && ends(value, wanted, insensitive),
        AttrOp::Substring => {
            !wanted.is_empty() && if insensitive { value.to_ascii_lowercase().contains(&wanted.to_ascii_lowercase()) } else { value.contains(wanted) }
        }
        AttrOp::HtmlNonzero => html_non_negative_integer(value) != Some(0),
    }
}

pub(crate) fn html_non_negative_integer(value: &str) -> Option<u64> {
    let rest = value.trim_start_matches(['\t', '\n', '\x0c', '\r', ' ']);
    let (negative, rest) = match rest.as_bytes().first() {
        Some(b'-') => (true, rest.get(1..)?),
        Some(b'+') => (false, rest.get(1..)?),
        _ => (false, rest),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).collect::<Vec<u8>>();
    if digits.is_empty() {
        return None;
    }
    let number = digits.iter().try_fold(0u64, |n, d| n.checked_mul(10)?.checked_add(u64::from(d - b'0')));
    match (negative, number) {
        (_, Some(0)) => Some(0),
        (true, _) => None,
        (false, number) => Some(number.unwrap_or(u64::MAX)),
    }
}

fn same_type(a: &Element, b: &Element) -> bool {
    a.local == b.local && a.namespace == b.namespace
}

fn structural<H: Host>(ctx: &mut Ctx<'_, H>, s: Structural, node: NodeId, e: &Element) -> bool {
    match s {
        Structural::Root => ctx.cue_root || ctx.tree.document_element == Some(node),
        Structural::Empty => e.first_child.is_none() && e.text_children == 0,
        Structural::Nesting if ctx.nesting.is_some() => {
            let Some(nest) = ctx.nesting else { return false };
            if (ctx.in_has && nest.has) || !ctx.tick() {
                return false;
            }
            ctx.nesting = nest.parent.as_deref();
            let pseudo = std::mem::replace(&mut ctx.pseudo, false);
            let role = std::mem::replace(&mut ctx.role, ROLE_ALL);
            let matched = matches_list(ctx, &nest.list, node);
            ctx.role = role;
            ctx.pseudo = pseudo;
            ctx.nesting = Some(nest);
            matched
        }
        Structural::Scope | Structural::Nesting => match ctx.scope {
            Some(scope) => scope == node,
            None => ctx.tree.document_element == Some(node),
        },
        Structural::FirstChild => e.prev.is_none(),
        Structural::LastChild => e.next.is_none(),
        Structural::OnlyChild => e.prev.is_none() && e.next.is_none(),
        Structural::FirstOfType => no_sibling_of_type(ctx, e, true),
        Structural::LastOfType => no_sibling_of_type(ctx, e, false),
        Structural::OnlyOfType => no_sibling_of_type(ctx, e, true) && no_sibling_of_type(ctx, e, false),
    }
}

fn no_sibling_of_type<H: Host>(ctx: &mut Ctx<'_, H>, e: &Element, before: bool) -> bool {
    let mut cursor = if before { e.prev } else { e.next };
    while let Some(node) = cursor {
        if !ctx.tick() {
            return false;
        }
        let Some(sibling) = ctx.element(node) else { return false };
        if same_type(sibling, e) {
            return false;
        }
        cursor = if before { sibling.prev } else { sibling.next };
    }
    true
}

fn matches_nth<H: Host>(ctx: &mut Ctx<'_, H>, nth: &Nth, node: NodeId) -> bool {
    let Some(e) = ctx.element(node) else { return false };
    if let Some(of) = &nth.of
        && !matches_list(ctx, of, node)
    {
        return false;
    }
    let backwards = matches!(nth.kind, NthKind::LastChild | NthKind::LastOfType);
    let of_type = matches!(nth.kind, NthKind::OfType | NthKind::LastOfType);
    let key = match nth.kind {
        NthKind::Child => 0u8,
        NthKind::LastChild => 1,
        NthKind::OfType => 2,
        NthKind::LastOfType => 3,
    };
    let index = if nth.of.is_none() {
        match ctx.nth.indices.get(&(node, key)).copied() {
            Some(i) => i,
            None => match fill_sibling_indices(ctx, node, key, backwards, of_type) {
                Some(i) => i,
                None => return false,
            },
        }
    } else {
        let mut counted: i64 = 0;
        let mut cursor = if backwards { e.next } else { e.prev };
        while let Some(sibling_id) = cursor {
            if !ctx.tick() {
                return false;
            }
            let Some(sibling) = ctx.element(sibling_id) else { return false };
            if let Some(of) = &nth.of
                && matches_list(ctx, of, sibling_id)
            {
                counted = counted.saturating_add(1);
            }
            cursor = if backwards { sibling.next } else { sibling.prev };
        }
        counted.saturating_add(1)
    };
    let (a, b) = (i64::from(nth.a), i64::from(nth.b));
    if a == 0 {
        return index == b;
    }
    let diff = index - b;
    diff % a == 0 && diff / a >= 0
}

fn fill_sibling_indices<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId, key: u8, backwards: bool, of_type: bool) -> Option<i64> {
    let limit = ctx.tree.len();
    let mut start = node;
    for _ in 0..=limit {
        let e = ctx.element(start)?;
        match if backwards { e.next } else { e.prev } {
            Some(n) => start = n,
            None => break,
        }
    }
    let mut counts: std::collections::HashMap<(crate::atom::Atom, crate::atom::Atom), i64> = std::collections::HashMap::new();
    let mut plain: i64 = 0;
    let mut cursor = Some(start);
    let mut found = None;
    let mut visited = 0usize;
    while let Some(id) = cursor {
        visited += 1;
        if visited > limit {
            return None;
        }
        let e = ctx.element(id)?;
        let index = if of_type {
            let c = counts.entry((e.namespace, e.local)).or_insert(0);
            *c = c.saturating_add(1);
            *c
        } else {
            plain = plain.saturating_add(1);
            plain
        };
        ctx.nth.indices.insert((id, key), index);
        if id == node {
            found = Some(index);
        }
        cursor = if backwards { e.prev } else { e.next };
    }
    found
}

fn matches_has<H: Host>(ctx: &mut Ctx<'_, H>, list: &SelectorList, anchor: NodeId) -> bool {
    let tree = ctx.tree;
    let Some(a) = tree.get(anchor) else { return false };
    for complex in &list.0 {
        if !ctx.charge(1 + complex.combinators.len()) {
            return false;
        }
        let relative = complex.relative.unwrap_or(Combinator::Descendant);
        let siblings = matches!(relative, Combinator::NextSibling | Combinator::LaterSibling);
        let only_siblings = complex.combinators.iter().all(|c| matches!(c, Combinator::NextSibling | Combinator::LaterSibling));
        let shallow = (relative == Combinator::Child && complex.combinators.is_empty()) || (siblings && only_siblings);
        let mut root = match siblings {
            true if ctx.shadow_host == Some(anchor) => None,
            true => a.next,
            false if ctx.shadow_host == Some(anchor) => tree.first_shadow(anchor),
            false => a.first_child,
        };
        while let Some(current) = root {
            if shallow {
                if !ctx.tick_has() {
                    return false;
                }
                if matches_complex(ctx, complex, current, Some(anchor)) {
                    return true;
                }
            } else {
                for candidate in tree.light_subtree(current) {
                    if !ctx.tick_has() {
                        return false;
                    }
                    if matches_complex(ctx, complex, candidate, Some(anchor)) {
                        return true;
                    }
                }
            }
            if ctx.over_budget {
                return false;
            }
            root = tree.get(current).and_then(|e| e.next);
        }
    }
    false
}

const MAX_HEADING_LEVEL: i32 = 9;

fn heading_offset<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId) -> Option<i32> {
    let mut walked = Vec::new();
    let mut cursor = Some(node);
    let mut above = 0;
    while let Some(current) = cursor {
        if let Some(known) = ctx.nth.heading_offsets.get(&current) {
            above = *known;
            break;
        }
        if !ctx.charge(1) {
            return None;
        }
        let html = ctx.element(current).is_some_and(|e| e.html);
        let own = if html { ctx.host.attr(current, Some(""), "headingoffset").and_then(parse_non_negative_integer).unwrap_or(0) } else { 0 };
        let reset = html && ctx.host.attr(current, Some(""), "headingreset").is_some();
        walked.push((current, own, reset));
        if reset {
            break;
        }
        cursor = ctx.element(current).and_then(|e| e.parent);
    }
    for (n, own, reset) in walked.into_iter().rev() {
        above = if reset { own } else { own.saturating_add(above) }.min(MAX_HEADING_LEVEL);
        ctx.nth.heading_offsets.insert(n, above);
    }
    Some(above)
}

fn parse_non_negative_integer(text: &str) -> Option<i32> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, text.get(1..)?),
        Some(b'+') => (false, text.get(1..)?),
        _ => (false, text),
    };
    let digits = digits.get(..digits.bytes().take_while(u8::is_ascii_digit).count())?;
    if digits.is_empty() {
        return None;
    }
    let value = digits.bytes().fold(0i32, |v, d| v.saturating_mul(10).saturating_add(i32::from(d - b'0')));
    (!negative || value == 0).then_some(value)
}

fn lang_of<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId) -> Option<std::sync::Arc<str>> {
    let mut walked = Vec::new();
    let mut cursor = Some(node);
    let found = loop {
        let Some(current) = cursor else { break ctx.host.default_language().map(std::sync::Arc::from) };
        if let Some(known) = ctx.nth.langs.get(&current) {
            break known.clone();
        }
        if !ctx.tick() {
            return None;
        }
        walked.push(current);
        if let Some(lang) = ctx.host.attr(current, Some(XML_NAMESPACE), "lang").or_else(|| ctx.host.attr(current, Some(""), "lang")) {
            break Some(std::sync::Arc::from(lang));
        }
        cursor = ctx.element(current).and_then(|e| e.parent);
    };
    for n in walked {
        ctx.nth.langs.insert(n, found.clone());
    }
    found
}

fn direction_of<H: Host>(ctx: &mut Ctx<'_, H>, node: NodeId) -> Option<Direction> {
    let mut walked = Vec::new();
    let mut cursor = Some(node);
    let found = loop {
        let Some(current) = cursor else { break Direction::Ltr };
        if let Some(known) = ctx.nth.directions.get(&current) {
            break *known;
        }
        if !ctx.tick() {
            return None;
        }
        walked.push(current);
        if let Some(own) = own_direction(ctx, current) {
            break own;
        }
        cursor = ctx.element(current).and_then(|e| e.parent);
    };
    for n in walked {
        ctx.nth.directions.insert(n, found);
    }
    Some(found)
}

fn own_direction<H: Host>(ctx: &Ctx<'_, H>, node: NodeId) -> Option<Direction> {
    let e = ctx.element(node).filter(|e| e.html)?;
    let auto = || ctx.host.auto_direction(node).unwrap_or(Direction::Ltr);
    match ctx.host.attr(node, Some(""), "dir") {
        Some(dir) if dir.eq_ignore_ascii_case("ltr") => return Some(Direction::Ltr),
        Some(dir) if dir.eq_ignore_ascii_case("rtl") => return Some(Direction::Rtl),
        Some(dir) if dir.eq_ignore_ascii_case("auto") => return Some(auto()),
        _ => {}
    }
    match ctx.atoms.name(e.local) {
        Some("bdi") => Some(auto()),
        Some("input") if ctx.host.attr(node, Some(""), "type").is_some_and(|t| t.eq_ignore_ascii_case("tel")) => Some(Direction::Ltr),
        _ => None,
    }
}

fn matches_lang<H: Host>(ctx: &mut Ctx<'_, H>, ranges: &[super::LangRange], node: NodeId) -> bool {
    let Some(lang) = lang_of(ctx, node) else { return false };
    for range in ranges {
        if !ctx.charge(1 + range.text.len() / limits::MATCH_BYTES_PER_STEP) {
            return false;
        }
        if extended_filter(&range.text, &lang) {
            return true;
        }
    }
    false
}

fn is_language_tag(lang: &str) -> bool {
    let is_subtag = |tag: &str| (1..=8).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_alphanumeric());
    lang.split('-').all(is_subtag) && !lang.split('-').take(1).any(|tag| tag.bytes().any(|b| b.is_ascii_digit()))
}

fn extended_filter(range: &str, lang: &str) -> bool {
    if !is_language_tag(lang) {
        return false;
    }
    let mut range = range.split('-');
    let mut tags = lang.split('-');
    match (range.next(), tags.next()) {
        (Some("*"), Some(_)) => {}
        (Some(r), Some(t)) if r.eq_ignore_ascii_case(t) => {}
        _ => return false,
    }
    for r in range {
        if r == "*" {
            continue;
        }
        loop {
            let Some(t) = tags.next() else { return false };
            if r.eq_ignore_ascii_case(t) {
                break;
            }
            if t.len() == 1 {
                return false;
            }
        }
    }
    true
}

pub(crate) fn sibling_position(tree: &Tree, cache: &mut NthCache, node: NodeId) -> (u32, u32) {
    let clamp = |v: i64| u32::try_from(v.max(1)).unwrap_or(u32::MAX);
    if let (Some(from_start), Some(from_end)) = (cache.indices.get(&(node, 0)).copied(), cache.indices.get(&(node, 1)).copied()) {
        return (clamp(from_start), clamp(from_start.saturating_add(from_end).saturating_sub(1)));
    }
    let limit = tree.len();
    let mut first = node;
    for _ in 0..=limit {
        match tree.get(first).and_then(|e| e.prev) {
            Some(prev) => first = prev,
            None => break,
        }
    }
    let mut siblings = Vec::new();
    let mut cursor = Some(first);
    while let Some(id) = cursor {
        if siblings.len() > limit {
            return (1, 1);
        }
        siblings.push(id);
        cursor = tree.get(id).and_then(|e| e.next);
    }
    let count = i64::try_from(siblings.len()).unwrap_or(i64::MAX);
    let mut own = (1, 1);
    for (position, id) in (1i64..).zip(siblings) {
        cache.indices.insert((id, 0), position);
        cache.indices.insert((id, 1), count - position + 1);
        if id == node {
            own = (clamp(position), clamp(count));
        }
    }
    own
}
