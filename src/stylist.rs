use std::collections::BTreeSet;
use std::sync::Arc;

use crate::atom::{Atom, Atoms};
use crate::container::{BoxOf, chain_holds};
use crate::engine::Host;
use crate::font_rules::{FontRule, FontRules};
use crate::functions::{Function, Functions};
use crate::hash::{FastMap, FastSet};
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::registry::{RegisterError, Registration, Registry};
use crate::properties::substitute::Environment;
use crate::properties::{DeclarationBlock, LonghandId, WritingAxes};
use crate::selectors::{AncestorAttrs, DepSubject, HasDeps, NsMatch, Structural};
use crate::selectors::{
    Change, Combinator, Complex, Compound, Ctx, Deps, Nest, NthCache, PartHost, Pseudo, ROLE_ALL, ROLE_OWN, Scope, ScrollbarState, SelectorList, Simple,
    complex_css, matches_one, matches_part, matches_pseudo, matches_scoped, matches_slotted, start_element,
};
use crate::source::{AppliedSource, RuleCondition, RuleSource};
use crate::stylesheets::container::ContainerChain;
use crate::stylesheets::keyframes::KeyframesRule;
use crate::stylesheets::style_query::Needs;
use crate::stylesheets::{LayerName, MediaList, Origin, OtherKind, Rule, StyleRule, Stylesheet};
use crate::tree::{NodeId, Tree};
use crate::values::Device;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SheetId(u64);

impl SheetId {
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    pub const fn from_u64(v: u64) -> SheetId {
        SheetId(v)
    }
}

pub(crate) enum Spliced {
    Diff { removed: Vec<Rule>, added: std::ops::Range<usize> },
    Whole(Stylesheet),
    Missing,
}

pub(crate) enum RuleSet<'a> {
    Range(std::ops::Range<usize>),
    These(&'a [Rule]),
}

pub(crate) struct Placed {
    pub base: Option<Arc<url::Url>>,
    pub owner: Option<NodeId>,
    pub tree: Option<NodeId>,
    pub disabled: bool,
    pub captions: bool,
}

pub(crate) struct Sheet {
    pub id: SheetId,
    pub origin: Origin,
    pub sheet: Arc<Stylesheet>,
    pub shared: Option<usize>,
    pub media: MediaList,
    pub disabled: bool,
    pub bytes: usize,
    pub base: Option<Arc<url::Url>>,
    pub owner: Option<NodeId>,
    pub tree: Option<NodeId>,
    pub captions: bool,
}

pub(crate) const LEVEL_UA_NORMAL: u8 = 0;
pub(crate) const LEVEL_USER_NORMAL: u8 = 1;
pub(crate) const LEVEL_HINTS: u8 = 2;
pub(crate) const LEVEL_AUTHOR_NORMAL: u8 = 3;
pub(crate) const LEVEL_INLINE_NORMAL: u8 = 4;
pub(crate) const LEVEL_POSITION_TRY: u8 = 5;
pub(crate) const LEVEL_ANIMATION: u8 = 6;
pub(crate) const LEVEL_AUTHOR_IMPORTANT: u8 = 7;
pub(crate) const LEVEL_INLINE_IMPORTANT: u8 = 8;
pub(crate) const LEVEL_USER_IMPORTANT: u8 = 9;
pub(crate) const LEVEL_UA_IMPORTANT: u8 = 10;
pub(crate) const LEVEL_TRANSITION: u8 = 11;

pub(crate) fn origin_of(level: u8) -> Origin {
    match level {
        LEVEL_UA_NORMAL | LEVEL_UA_IMPORTANT => Origin::UserAgent,
        LEVEL_USER_NORMAL | LEVEL_USER_IMPORTANT => Origin::User,
        _ => Origin::Author,
    }
}

pub(crate) fn declared_by_author(level: u8) -> bool {
    origin_of(level) == Origin::Author && !matches!(level, LEVEL_HINTS | LEVEL_ANIMATION | LEVEL_TRANSITION)
}

fn levels(origin: Origin) -> (u8, u8) {
    match origin {
        Origin::UserAgent => (LEVEL_UA_NORMAL, LEVEL_UA_IMPORTANT),
        Origin::User => (LEVEL_USER_NORMAL, LEVEL_USER_IMPORTANT),
        Origin::Author => (LEVEL_AUTHOR_NORMAL, LEVEL_AUTHOR_IMPORTANT),
    }
}

const ANCESTOR_KEYS: usize = 4;

#[derive(Clone, Copy, Default)]
struct AncestorKey(u32, u32);

#[derive(Clone)]
struct AncestorFilter([u64; 16]);

impl AncestorFilter {
    fn bits(key: AncestorKey) -> (usize, usize) {
        let h = key.0.wrapping_mul(0x9e37_79b1) ^ key.1.wrapping_mul(0x85eb_ca6b);
        ((h & 1023) as usize, ((h >> 10) & 1023) as usize)
    }

    fn insert(&mut self, key: AncestorKey) {
        let (a, b) = AncestorFilter::bits(key);
        for bit in [a, b] {
            if let Some(word) = self.0.get_mut(bit / 64) {
                *word |= 1 << (bit % 64);
            }
        }
    }

    fn may_contain(&self, key: AncestorKey) -> bool {
        let (a, b) = AncestorFilter::bits(key);
        [a, b].into_iter().all(|bit| self.0.get(bit / 64).is_some_and(|w| w & (1 << (bit % 64)) != 0))
    }

    fn add_keys(&mut self, element: &crate::tree::Element) {
        self.insert(AncestorKey(3, element.local.raw()));
        if let Some(id) = element.dom_id {
            self.insert(AncestorKey(1, id.raw()));
        }
        for class in &element.classes {
            self.insert(AncestorKey(2, class.raw()));
        }
    }

    fn remembered(memo: &mut Option<FastMap<NodeId, Option<AncestorFilter>>>, tree: &Tree, node: NodeId) -> Option<AncestorFilter> {
        let Some(memo) = memo else { return AncestorFilter::of_ancestors(tree, node) };
        if let Some(found) = memo.get(&node) {
            return found.clone();
        }
        if memo.len() >= limits::ANCESTOR_FILTER_MEMO {
            memo.clear();
        }
        let parent = tree.get(node).and_then(|e| e.parent);
        let from_parent = match parent {
            None => Some(Some(AncestorFilter([0; 16]))),
            Some(p) => memo.get(&p).map(|found| {
                let mut filter = found.clone();
                if let (Some(f), Some(element)) = (filter.as_mut(), tree.get(p)) {
                    f.add_keys(element);
                }
                filter
            }),
        };
        if let Some(filter) = from_parent {
            memo.insert(node, filter.clone());
            return filter;
        }
        let mut chain = vec![node];
        let mut cursor = tree.get(node).and_then(|e| e.parent);
        let mut above: Option<Option<AncestorFilter>> = None;
        while let Some(current) = cursor {
            if let Some(found) = memo.get(&current) {
                let mut filter = found.clone();
                if let (Some(f), Some(element)) = (filter.as_mut(), tree.get(current)) {
                    f.add_keys(element);
                }
                above = Some(filter);
                break;
            }
            if chain.len() > limits::ANCESTOR_FILTER_DEPTH {
                return None;
            }
            chain.push(current);
            cursor = tree.get(current).and_then(|e| e.parent);
        }
        let mut filter = above.unwrap_or(Some(AncestorFilter([0; 16])));
        while let Some(current) = chain.pop() {
            memo.insert(current, filter.clone());
            if let (Some(f), Some(element)) = (filter.as_mut(), tree.get(current)) {
                f.add_keys(element);
            }
        }
        memo.get(&node).cloned().flatten()
    }

    fn of_ancestors(tree: &Tree, node: NodeId) -> Option<AncestorFilter> {
        let mut filter = AncestorFilter([0; 16]);
        let mut cursor = tree.get(node).and_then(|e| e.parent);
        let mut depth = 0;
        while let Some(current) = cursor {
            depth += 1;
            if depth > limits::ANCESTOR_FILTER_DEPTH {
                return None;
            }
            let element = tree.get(current)?;
            filter.add_keys(element);
            cursor = element.parent;
        }
        Some(filter)
    }
}

fn single_inner(simple: &Simple) -> Option<&Complex> {
    match simple {
        Simple::Is(list) | Simple::Where(list) => match list.0.as_slice() {
            [inner] if inner.relative.is_none() => Some(inner),
            _ => None,
        },
        _ => None,
    }
}

fn has_key(compound: &Compound) -> bool {
    compound.0.iter().any(|s| matches!(s, Simple::Id(..) | Simple::Class(..) | Simple::Attr(_) | Simple::Type(..)))
}

fn keyed_compound(compound: &Compound) -> &Compound {
    let mut current = compound;
    for _ in 0..limits::SELECTOR_NESTING {
        if has_key(current) {
            return current;
        }
        let Some(inner) = current.0.iter().find_map(|s| single_inner(s).and_then(|c| c.compounds.first())) else { break };
        current = inner;
    }
    if has_key(current) { current } else { compound }
}

fn ancestor_keys(complex: &Complex) -> [AncestorKey; ANCESTOR_KEYS] {
    let mut keys = [AncestorKey::default(); ANCESTOR_KEYS];
    let mut n = 0;
    add_ancestor_keys(complex, false, &mut keys, &mut n, 0, false);
    add_ancestor_keys(complex, false, &mut keys, &mut n, 0, true);
    keys
}

fn add_ancestor_keys(complex: &Complex, rightmost_is_ancestor: bool, keys: &mut [AncestorKey; ANCESTOR_KEYS], n: &mut usize, depth: u8, tags: bool) {
    if depth > limits::SELECTOR_NESTING || *n >= ANCESTOR_KEYS {
        return;
    }
    for (i, compound) in complex.compounds.iter().enumerate() {
        if i >= 1 && !matches!(complex.combinators.get(i - 1), Some(Combinator::Descendant | Combinator::Child)) {
            break;
        }
        let ancestor = i >= 1 || rightmost_is_ancestor;
        for simple in &compound.0 {
            let key = match simple {
                Simple::Id(atom, _) if ancestor && !tags => Some(AncestorKey(1, atom.raw())),
                Simple::Class(atom, _) if ancestor && !tags => Some(AncestorKey(2, atom.raw())),
                Simple::Type(_, name) if ancestor && tags && name.lower == name.original => Some(AncestorKey(3, name.lower.raw())),
                _ => None,
            };
            if let Some(key) = key
                && let Some(slot) = keys.get_mut(*n)
            {
                *slot = key;
                *n += 1;
            }
            if let Some(inner) = single_inner(simple) {
                add_ancestor_keys(inner, ancestor, keys, n, depth + 1, tags);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Slot {
    id: u32,
    revalidate: u8,
    starting: bool,
    ancestors: [AncestorKey; ANCESTOR_KEYS],
}

struct IndexEntry {
    ancestors: [AncestorKey; ANCESTOR_KEYS],
    selectors: Arc<SelectorList>,
    complex: usize,
    specificity: u64,
    normal: u8,
    important: u8,
    layer: u32,
    order: u32,
    block: Arc<DeclarationBlock>,
    base: Option<Arc<url::Url>>,
    nest: Option<Arc<Nest>>,
    scope: Option<Arc<Scope>>,
    containers: Option<Arc<ContainerChain>>,
    owner: Option<NodeId>,
    shadow: u8,
    revalidate: u8,
    starting: bool,
    base_select: bool,
}

const SHADOW_INNER: u8 = 1;
const SHADOW_SLOTTED: u8 = 1 << 1;
const SHADOW_PART: u8 = 1 << 2;
const SHADOW_CUE: u8 = 1 << 3;
const SHADOW_CAPTIONS: u8 = 1 << 4;
const PART_DEPTH_SHIFT: u32 = 24;

const REVALIDATE_ALWAYS: u8 = 1;
const REVALIDATE_FOR_COUSINS: u8 = 1 << 1;

pub(crate) const CONTEXT_OWN: u8 = 1;
const CONTEXT_CAPTIONS: u8 = u8::MAX;

pub(crate) const fn context_important(context: u8) -> u8 {
    u8::MAX - context
}

fn applied(entry: &IndexEntry, id: u32, proximity: u32, important: bool) -> Applied {
    let context = match entry.shadow {
        inner if inner & SHADOW_INNER != 0 => 0,
        part if part & SHADOW_PART != 0 => CONTEXT_OWN.saturating_add((proximity >> PART_DEPTH_SHIFT) as u8),
        _ => CONTEXT_OWN,
    };
    let context = match (important, entry.shadow & SHADOW_CAPTIONS != 0) {
        (_, true) => CONTEXT_CAPTIONS,
        (true, false) => context_important(context),
        (false, false) => context,
    };
    let priority = if important {
        Priority { level: entry.important, context, layer: u32::MAX - entry.layer, specificity: entry.specificity, proximity, order: entry.order }
    } else {
        Priority { level: entry.normal, context, layer: entry.layer, specificity: entry.specificity, proximity, order: entry.order }
    };
    Applied {
        priority,
        important,
        block: entry.block.clone(),
        base: entry.base.clone(),
        base_select: entry.base_select,
        cue: entry.shadow & SHADOW_CUE != 0,
        source: AppliedSource::rule(id),
    }
}

fn signature(e: &crate::tree::Element) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = crate::hash::FastHasher::default();
    (e.local, e.namespace, e.xml, e.dom_id, e.state.bits()).hash(&mut h);
    e.classes.hash(&mut h);
    e.attributes.hash(&mut h);
    h.finish()
}

fn part_list(mut names: Vec<Box<str>>) -> Arc<[Box<str>]> {
    names.sort_unstable();
    names.dedup();
    names.into()
}

fn exported(text: &str, names: &[Box<str>], left: &mut usize) -> Arc<[Box<str>]> {
    let mut out: Vec<Box<str>> = Vec::new();
    for mapping in text.split(',').take(*left) {
        *left = left.saturating_sub(1);
        let mut words = mapping.split(':').map(str::trim_ascii);
        let (inner, outer) = match (words.next(), words.next(), words.next()) {
            (Some(name), None, _) => (name, name),
            (Some(inner), Some(outer), None) => (inner, outer),
            _ => continue,
        };
        let word = |name: &str| !name.is_empty() && !name.contains(|c: char| c.is_ascii_whitespace());
        if word(inner) && word(outer) && names.binary_search_by(|n| (**n).cmp(inner)).is_ok() {
            out.push(outer.into());
        }
    }
    part_list(out)
}

fn look_alike(a: &crate::tree::Element, b: &crate::tree::Element) -> bool {
    a.local == b.local
        && a.namespace == b.namespace
        && a.xml == b.xml
        && a.dom_id == b.dom_id
        && a.state == b.state
        && a.classes == b.classes
        && a.attributes == b.attributes
}

struct Sharable {
    node: NodeId,
    signature: u64,
    revalidation: Vec<(u32, Option<u32>, u8)>,
    applied: Vec<Applied>,
}

#[derive(Default)]
struct Sharing {
    by_parent: FastMap<usize, Vec<Sharable>>,
    seen: FastMap<(usize, u64), ()>,
    len: usize,
}

fn same_ancestry(tree: &Tree, a: NodeId, b: NodeId) -> bool {
    let (mut a, mut b) = (tree.get(a).and_then(|e| e.parent), tree.get(b).and_then(|e| e.parent));
    for _ in 0..limits::SHARING_ANCESTRY {
        match (a, b) {
            (Some(x), Some(y)) if x == y => return true,
            (Some(x), Some(y)) => {
                let (Some(ex), Some(ey)) = (tree.get(x), tree.get(y)) else { return false };
                if !look_alike(ex, ey) {
                    return false;
                }
                (a, b) = (ex.parent, ey.parent);
            }
            _ => return false,
        }
    }
    false
}

#[derive(Default)]
struct Kinds {
    elements: Buckets,
    pseudo: [Buckets; Pseudo::COUNT],
    pseudo_content: [Buckets; Pseudo::COUNT],
}

impl Kinds {
    fn add(&mut self, complex: &Complex, slot: Slot, content: bool, keyed: bool) {
        let add = |buckets: &mut Buckets| if keyed { buckets.add(complex, slot) } else { buckets.add_plain(slot) };
        match complex.pseudo {
            Some(pseudo) => {
                if let Some(buckets) = self.pseudo.get_mut(pseudo.index()) {
                    add(buckets);
                }
                if content && let Some(buckets) = self.pseudo_content.get_mut(pseudo.index()) {
                    add(buckets);
                }
            }
            None => add(&mut self.elements),
        }
    }

    fn pick(&self, pseudo: Option<Pseudo>, content: bool) -> Option<&Buckets> {
        match pseudo {
            Some(pseudo) if content => self.pseudo_content.get(pseudo.of_rules().index()),
            Some(pseudo) => self.pseudo.get(pseudo.of_rules().index()),
            None => Some(&self.elements),
        }
    }

    fn has_pseudo(&self, pseudo: Pseudo, content: bool) -> bool {
        self.pick(Some(pseudo), content).is_some_and(|b| b.len > 0)
    }
}

#[derive(Default)]
struct TreeRules {
    inside: Kinds,
    host: Kinds,
    slotted: Kinds,
    parts: Kinds,
}

#[derive(Clone)]
struct Reach {
    node: NodeId,
    scope: Option<NodeId>,
    host: bool,
    slotted: Vec<(NodeId, NodeId)>,
    parts: Vec<PartHost>,
}

#[derive(Default)]
struct Rules {
    entries: Vec<IndexEntry>,
    contexts: Vec<(SheetId, Option<Arc<Conditions>>)>,
    wide: bool,
    starting: bool,
    siblings: bool,
    asked: Needs,
    asked_of: Option<Arc<crate::stylesheets::container::ContainerRule>>,
    deps: Deps,
    doc: Kinds,
    doc_parts: Kinds,
    parts: bool,
    browser_parts: BTreeSet<Box<str>>,
    slotted_parts: bool,
    lower_origins: bool,
    trees: FastMap<NodeId, TreeRules>,
    tree_entries: Vec<(u32, NodeId)>,
}

pub(crate) struct SharedRules {
    rules: Rules,
    requires: Vec<u64>,
    conditional: bool,
    media: Vec<Arc<MediaList>>,
    sheets: usize,
    registry: Vec<(Name, Arc<Registration>)>,
    keyframes: Vec<KeyframesOfTree>,
    order: u32,
}

#[derive(Default)]
struct Index {
    ua: Option<Arc<SharedRules>>,
    active: u64,
    first: u32,
    own: Rules,
    registry: Registry,
    shared: Option<Arc<Registry>>,
    keyframes: crate::hash::FastMap<Option<NodeId>, KeyframesByName>,
    common_keyframes: KeyframesByName,
    order: u32,
    functions: Option<Arc<Functions>>,
    author_root: u32,
    author_keyframes: usize,
    pending: Vec<(SheetId, usize)>,
}

type KeyframesOfTree = (Option<NodeId>, Arc<KeyframesRule>);

type KeyframesByName = crate::hash::FastMap<Box<str>, Arc<KeyframesRule>>;

type PositionTries = crate::hash::FastMap<Box<str>, Arc<DeclarationBlock>>;

struct PositionTryRule {
    name: Box<str>,
    block: Arc<DeclarationBlock>,
}

struct CounterStyleRule {
    tree: Option<NodeId>,
    name: Box<str>,
    rule: Arc<crate::counters::CounterRule>,
}

struct RuleAt {
    sheet: SheetId,
    base: Option<Arc<url::Url>>,
    owner: Option<NodeId>,
    tree: Option<NodeId>,
    normal: u8,
    important: u8,
    captions: bool,
}

impl RuleAt {
    fn of(sheet: &Sheet) -> RuleAt {
        let (normal, important) = levels(sheet.origin);
        RuleAt { sheet: sheet.id, base: sheet.base.clone(), owner: sheet.owner, tree: sheet.tree, normal, important, captions: sheet.captions }
    }
}

fn appendable(rules: &[Rule], depth: usize) -> bool {
    depth <= usize::from(limits::PARSE_NESTING)
        && rules.iter().all(|rule| match rule {
            Rule::Style(style) => appendable(&style.nested, depth + 1),
            Rule::Media { rules, .. }
            | Rule::Supports { rules, .. }
            | Rule::Scope { rules, .. }
            | Rule::Container { rules, .. }
            | Rule::StartingStyle { rules } => appendable(rules, depth + 1),
            Rule::Namespace { .. } | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::Margin { .. } | Rule::Other(_) | Rule::Keyframes(_) => true,
            Rule::LayerBlock { .. }
            | Rule::LayerStatement(_)
            | Rule::Import(_)
            | Rule::Property { .. }
            | Rule::Function { .. }
            | Rule::FunctionDeclarations(_) => false,
        })
}

impl Rules {
    fn asks(&mut self, chain: Option<&ContainerChain>) {
        let Some(chain) = chain else { return };
        if self.asked_of.as_ref().is_some_and(|last| Arc::ptr_eq(last, &chain.rule)) {
            return;
        }
        self.asked_of = Some(chain.rule.clone());
        let mut link = Some(chain);
        let mut depth = 0;
        while let Some(c) = link.filter(|_| depth <= limits::PARSE_NESTING) {
            self.asked.merge(&c.rule.needs);
            link = c.outer.as_deref();
            depth += 1;
        }
    }

    fn depends_on(&mut self, rule: &StyleRule) {
        let selectors = &rule.selectors;
        self.wide = self.wide
            || selectors.reaches_outside_parent_in(rule.nest.as_deref())
            || rule.nest.as_deref().is_some_and(Nest::reaches_outside_parent)
            || rule.scope.as_deref().is_some_and(Scope::reaches_outside_parent);
        self.deps.add_rule_list(selectors, ROLE_OWN, rule.nest.as_deref());
        if let Some(nest) = rule.nest.as_deref() {
            self.deps.add_nest(nest);
        }
        if let Some(scope) = rule.scope.as_deref() {
            self.deps.add_scope(scope);
        }
        self.siblings = self.siblings
            || selectors.looks_at_siblings()
            || rule.nest.as_deref().is_some_and(Nest::looks_at_siblings)
            || rule.scope.as_deref().is_some_and(Scope::looks_at_siblings);
    }

    fn add_rule(&mut self, rule: &StyleRule, layer: u32, context: RuleContext<'_>, at: &RuleAt, (first, order): (u32, u32)) {
        let RuleContext { conditions, containers, base, starting } = context;
        let (selectors, block) = (&rule.selectors, &rule.block);
        self.asks(containers.as_deref());
        if starting {
            self.starting = true;
        } else {
            self.depends_on(rule);
        }
        for (i, complex) in selectors.0.iter().enumerate() {
            let slotted = complex.slotted().is_some();
            let host = complex.host_subject();
            let part = complex.part().is_some();
            if let Some(parted) = complex.part() {
                self.browser_parts.extend(parted.names.iter().filter(|name| name.starts_with("::")).map(Box::from));
            }
            if complex.unknown_pseudo_element() || (at.tree.is_none() && (slotted || host)) || (host && !part && !complex.alone_as_host()) {
                continue;
            }
            let also_host = at.tree.is_some() && !slotted && !host && !part && complex.alone_as_host();
            for host in [host, true].into_iter().take(1 + usize::from(also_host)) {
                let s = complex.specificity;
                let entry = IndexEntry {
                    ancestors: if slotted { [AncestorKey::default(); ANCESTOR_KEYS] } else { ancestor_keys(complex) },
                    selectors: selectors.clone(),
                    complex: i,
                    specificity: (u64::from(s.ids) << 32) | (u64::from(s.classes) << 16) | u64::from(s.types),
                    normal: at.normal,
                    important: at.important,
                    layer,
                    order,
                    block: block.clone(),
                    base: base.cloned().or_else(|| at.base.clone()),
                    nest: rule.nest.clone(),
                    scope: rule.scope.clone(),
                    containers: containers.clone(),
                    owner: at.owner,
                    shadow: if complex.part().is_some_and(|parted| parted.names.of_cue()) {
                        SHADOW_PART | SHADOW_CUE | if at.captions { SHADOW_CAPTIONS } else { 0 }
                    } else if part {
                        SHADOW_PART
                    } else if slotted {
                        SHADOW_INNER | SHADOW_SLOTTED
                    } else if host {
                        SHADOW_INNER
                    } else {
                        0
                    },
                    revalidate: if complex.subject_depends_on_surroundings()
                        || rule.scope.is_some()
                        || containers.is_some()
                        || rule.nest.as_deref().is_some_and(Nest::depends_on_surroundings)
                    {
                        REVALIDATE_ALWAYS
                    } else if complex.ancestors_depend_on_surroundings() {
                        REVALIDATE_FOR_COUSINS
                    } else {
                        0
                    },
                    starting,
                    base_select: complex.asks_base_select(),
                };
                let id = first.saturating_add(self.entries.len() as u32);
                let slot = Slot { id, revalidate: entry.revalidate, starting, ancestors: entry.ancestors };
                self.entries.push(entry);
                self.contexts.push((at.sheet, conditions.clone()));
                if let Some(tree) = at.tree {
                    self.tree_entries.push((id, tree));
                }
                let content = !starting && complex.pseudo.is_some() && block.longhands().contains(LonghandId::Content);
                self.lower_origins |= at.tree.is_none() && at.normal < LEVEL_AUTHOR_NORMAL;
                self.parts |= part;
                self.slotted_parts |= part && slotted;
                match at.tree {
                    None if part => self.doc_parts.add(complex, slot, content, false),
                    None => self.doc.add(complex, slot, content, true),
                    Some(tree) => {
                        let rules = self.trees.entry(tree).or_default();
                        match (slotted, host) {
                            _ if part => rules.parts.add(complex, slot, content, false),
                            (true, _) => rules.slotted.add(complex, slot, content, false),
                            (false, true) => rules.host.add(complex, slot, content, false),
                            (false, false) => rules.inside.add(complex, slot, content, true),
                        }
                    }
                }
            }
        }
    }

    fn visit(
        &self,
        e: &crate::tree::Element,
        is_root: bool,
        (pseudo, content): (Option<Pseudo>, bool),
        reach: &Reach,
        lower: &std::cell::Cell<bool>,
        visit: &mut impl FnMut(&[Slot]),
    ) {
        match reach.scope {
            None => {
                if let Some(buckets) = self.doc.pick(pseudo, content) {
                    buckets.each_list(e, is_root, visit);
                }
            }
            Some(scope) => {
                if self.lower_origins
                    && let Some(buckets) = self.doc.pick(pseudo, content)
                {
                    lower.set(true);
                    buckets.each_list(e, is_root, visit);
                    lower.set(false);
                }
                if let Some(buckets) = self.trees.get(&scope).and_then(|t| t.inside.pick(pseudo, content)) {
                    buckets.each_list(e, false, visit);
                }
            }
        }
        if reach.host
            && let Some(buckets) = self.trees.get(&reach.node).and_then(|t| t.host.pick(pseudo, content))
        {
            buckets.each_list(e, false, visit);
        }
        for (host, _) in &reach.slotted {
            if let Some(buckets) = self.trees.get(host).and_then(|t| t.slotted.pick(pseudo, content)) {
                buckets.each_list(e, false, visit);
            }
        }
        if !reach.parts.is_empty() && self.parts {
            let trees = reach.parts.iter().filter_map(|at| self.trees.get(&at.host)).map(|t| &t.parts);
            for kinds in trees.chain(std::iter::once(&self.doc_parts)) {
                if let Some(buckets) = kinds.pick(pseudo, content) {
                    buckets.each_list(e, false, visit);
                }
            }
            for (tree, _) in reach.parts.iter().flat_map(|at| &at.slotted) {
                if let Some(buckets) = self.trees.get(tree).and_then(|t| t.parts.pick(pseudo, content)) {
                    buckets.each_list(e, false, visit);
                }
            }
        }
    }

    fn has_pseudo(&self, pseudo: Pseudo, content: bool) -> bool {
        let in_tree = |t: &TreeRules| [&t.inside, &t.host, &t.slotted, &t.parts].iter().any(|kinds| kinds.has_pseudo(pseudo, content));
        self.doc.has_pseudo(pseudo, content) || self.doc_parts.has_pseudo(pseudo, content) || self.trees.values().any(in_tree)
    }
}

impl PartHost {
    fn is_slotted_in(&self, tree: NodeId) -> bool {
        !self.names.is_empty() && self.slotted.iter().any(|(of, _)| *of == tree)
    }
}

impl Reach {
    fn part_depth(&self, tree: Option<NodeId>) -> Option<usize> {
        match tree {
            Some(tree) => self.parts.iter().position(|at| at.host == tree || at.is_slotted_in(tree)),
            None => (!self.parts.is_empty()).then_some(self.parts.len()),
        }
    }
}

impl IndexEntry {
    fn reaches(&self, tree: Option<NodeId>, reach: &Reach) -> bool {
        match tree {
            _ if self.shadow & SHADOW_PART != 0 => reach.part_depth(tree).is_some(),
            None => reach.scope.is_none() || self.normal < LEVEL_AUTHOR_NORMAL,
            Some(tree) if self.shadow & SHADOW_SLOTTED != 0 => reach.slotted.iter().any(|(host, _)| *host == tree),
            Some(tree) if self.shadow & SHADOW_INNER != 0 => reach.host && reach.node == tree,
            Some(tree) => reach.scope == Some(tree),
        }
    }
}

impl Index {
    fn add_rule(&mut self, rule: &StyleRule, layer: u32, context: RuleContext<'_>, at: &RuleAt) {
        if self.len() >= limits::RULES || rule.block.is_empty() {
            return;
        }
        self.own.add_rule(rule, layer, context, at, (self.first, self.order));
        self.order = self.order.saturating_add(1);
    }

    fn len(&self) -> usize {
        self.first as usize + self.own.entries.len()
    }

    fn layers(&self) -> impl Iterator<Item = &Rules> {
        self.ua.iter().map(|ua| &ua.rules).chain(std::iter::once(&self.own))
    }

    fn is_active(&self, id: u32) -> bool {
        id >= self.first || self.ua.as_ref().is_none_or(|ua| !ua.conditional || ua.requires.get(id as usize).is_none_or(|needs| needs & !self.active == 0))
    }

    fn entry(&self, id: u32) -> Option<&IndexEntry> {
        match id.checked_sub(self.first) {
            Some(own) => self.own.entries.get(own as usize),
            None => self.ua.as_ref()?.rules.entries.get(id as usize),
        }
    }

    fn active_entry(&self, id: u32) -> Option<&IndexEntry> {
        if self.is_active(id) { self.entry(id) } else { None }
    }

    fn context(&self, id: u32) -> Option<&(SheetId, Option<Arc<Conditions>>)> {
        match id.checked_sub(self.first) {
            Some(own) => self.own.contexts.get(own as usize),
            None => self.ua.as_ref()?.rules.contexts.get(id as usize),
        }
    }

    fn starting(&self) -> bool {
        self.layers().any(|rules| rules.starting)
    }

    fn wide(&self) -> bool {
        self.layers().any(|rules| rules.wide)
    }

    fn siblings(&self) -> bool {
        self.layers().any(|rules| rules.siblings)
    }

    fn any_deps(&self, test: impl Fn(&Deps) -> bool) -> bool {
        self.layers().any(|rules| test(&rules.deps))
    }

    fn reach(&self, change: &Change, ancestors: &AncestorAttrs, subject: &DepSubject) -> u8 {
        self.layers().fold(0, |reach, rules| reach | rules.deps.reach(change, ancestors, subject))
    }

    fn sibling_reach(&self) -> Option<u32> {
        self.layers().try_fold(0, |reach, rules| rules.deps.sibling_reach().map(|r| reach.max(r)))
    }

    fn has_list(&self, key: usize) -> Option<&HasDeps> {
        self.layers().find_map(|rules| rules.deps.has_list(key))
    }

    fn has_pseudo(&self, pseudo: Pseudo, content: bool) -> bool {
        self.layers().any(|rules| rules.has_pseudo(pseudo, content))
    }

    fn shadowed(&self) -> bool {
        !self.own.trees.is_empty()
    }

    fn tree_of(&self, id: u32) -> Option<NodeId> {
        let entries = &self.own.tree_entries;
        entries.binary_search_by_key(&id, |(entry, _)| *entry).ok().and_then(|i| entries.get(i)).map(|(_, tree)| *tree)
    }

    fn shadow_host(&self, id: u32, reach: &Reach) -> Option<NodeId> {
        match reach.scope {
            None if self.own.tree_entries.is_empty() => None,
            _ if self.entry(id).is_some_and(|entry| entry.shadow & SHADOW_PART != 0) => self.tree_of(id),
            scope => self.tree_of(id).or(scope),
        }
    }

    fn parts_of<H: Host>(&self, tree: &Tree, host: &H, reach: &mut Reach, mut hosts: Option<&mut FastMap<NodeId, Option<NodeId>>>) {
        if !self.layers().any(|rules| rules.parts) {
            return;
        }
        let slotted = self.layers().any(|rules| rules.slotted_parts);
        let attr = |node: NodeId, name: &str| host.attr(node, Some(""), name).filter(|text| text.len() <= limits::PART_TEXT);
        let mut at = reach.scope;
        let mut left = limits::PART_NAMES;
        let mut names = part_list(attr(reach.node, "part").into_iter().flat_map(str::split_ascii_whitespace).take(left).map(Box::from).collect());
        left = left.saturating_sub(names.len());
        while let Some(current) = at.filter(|_| !names.is_empty()) {
            if reach.parts.len() >= limits::PART_TREES {
                reach.parts.clear();
                return;
            }
            let forwarded = attr(current, "exportparts").map(|text| exported(text, &names, &mut left)).unwrap_or_default();
            let slotted = if slotted { self.slots_around(tree, current, hosts.as_deref_mut()) } else { Vec::new() };
            reach.parts.push(PartHost { host: current, names: std::mem::replace(&mut names, forwarded), slotted });
            at = tree.shadow_host_of(current, hosts.as_deref_mut());
        }
        while let Some(current) = at {
            if reach.parts.len() >= limits::PART_TREES {
                reach.parts.clear();
                return;
            }
            reach.parts.push(PartHost { host: current, names: Arc::clone(&names), slotted: Vec::new() });
            at = tree.shadow_host_of(current, hosts.as_deref_mut());
        }
    }

    fn reach_of(&self, tree: &Tree, node: NodeId, mut hosts: Option<&mut FastMap<NodeId, Option<NodeId>>>) -> Reach {
        if !tree.has_shadow() && !self.shadowed() {
            return Reach { node, scope: None, host: false, slotted: Vec::new(), parts: Vec::new() };
        }
        let slotted = self.slots_around(tree, node, hosts.as_deref_mut());
        Reach { node, scope: tree.shadow_host_of(node, hosts), host: self.own.trees.contains_key(&node), slotted, parts: Vec::new() }
    }

    fn slots_around(&self, tree: &Tree, node: NodeId, mut hosts: Option<&mut FastMap<NodeId, Option<NodeId>>>) -> Vec<(NodeId, NodeId)> {
        let mut slotted = Vec::new();
        let mut nested = 0;
        let mut slot = tree.slot_of(node);
        while let Some(current) = slot {
            if let Some(host) = tree.shadow_host_of(current, hosts.as_deref_mut()).filter(|h| self.own.trees.contains_key(h)) {
                slotted.push((host, current));
            }
            nested += 1;
            slot = tree.slot_of(current).filter(|_| nested < crate::limits::NESTED_SLOTS);
        }
        slotted
    }

    fn visit(
        &self,
        e: &crate::tree::Element,
        is_root: bool,
        kind: (Option<Pseudo>, bool),
        reach: &Reach,
        lower: &std::cell::Cell<bool>,
        visit: &mut impl FnMut(&[Slot]),
    ) {
        for rules in self.layers() {
            rules.visit(e, is_root, kind, reach, lower, visit);
        }
    }
}

#[derive(Default)]
struct Buckets {
    ids: FastMap<Atom, Vec<Slot>>,
    classes: FastMap<Atom, Vec<Slot>>,
    attrs: FastMap<Atom, Vec<Slot>>,
    tags: FastMap<Atom, Vec<Slot>>,
    root: Vec<Slot>,
    states: Vec<(crate::tree::State, Vec<Slot>)>,
    namespaces: FastMap<Atom, Vec<Slot>>,
    universal: Vec<Slot>,
    len: usize,
}

#[derive(Clone, Copy)]
enum BucketKey {
    Id(Atom),
    Class(Atom),
    Attr(Atom, Atom),
    Tag(Atom, Atom),
    Root,
    State(crate::tree::State),
    Namespace(Atom),
}

#[derive(Default)]
struct Marks {
    stamps: Vec<u32>,
    now: u32,
}

impl Marks {
    fn begin(&mut self, entries: usize) {
        if self.stamps.len() != entries {
            self.stamps = vec![0; entries];
            self.now = 0;
        }
        self.now = self.now.wrapping_add(1);
        if self.now == 0 {
            self.stamps.fill(0);
            self.now = 1;
        }
    }

    fn first(&mut self, id: u32) -> bool {
        match self.stamps.get_mut(id as usize) {
            Some(stamp) if *stamp != self.now => {
                *stamp = self.now;
                true
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Priority {
    pub level: u8,
    pub context: u8,
    pub layer: u32,
    pub specificity: u64,
    pub proximity: u32,
    pub order: u32,
}

impl Priority {
    pub(crate) fn tree_context(&self) -> u8 {
        if self.level > LEVEL_ANIMATION { context_important(self.context) } else { self.context }
    }

    fn rank(&self) -> (u8, u8, u8, u32, u64, u32, u32) {
        let sheets = match self.level {
            LEVEL_INLINE_NORMAL => LEVEL_AUTHOR_NORMAL,
            LEVEL_INLINE_IMPORTANT => LEVEL_AUTHOR_IMPORTANT,
            level => level,
        };
        (sheets, self.context, self.level, self.layer, self.specificity, self.proximity, self.order)
    }
}

impl Ord for Priority {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for Priority {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone)]
pub(crate) struct Applied {
    pub priority: Priority,
    pub important: bool,
    pub block: Arc<DeclarationBlock>,
    pub base: Option<Arc<url::Url>>,
    pub base_select: bool,
    pub cue: bool,
    pub source: AppliedSource,
}

#[derive(Default)]
struct LayerTree {
    names: Vec<Vec<(Box<str>, usize)>>,
    anonymous: usize,
}

impl LayerTree {
    fn new() -> LayerTree {
        LayerTree { names: vec![Vec::new()], anonymous: 0 }
    }

    fn child(&mut self, parent: usize, segment: &str) -> usize {
        if let Some((_, idx)) = self.names.get(parent).and_then(|c| c.iter().find(|(n, _)| &**n == segment)) {
            return *idx;
        }
        if self.names.len() >= limits::LAYERS {
            return parent;
        }
        let idx = self.names.len();
        self.names.push(Vec::new());
        if let Some(children) = self.names.get_mut(parent) {
            children.push((Box::from(segment), idx));
        }
        idx
    }

    fn path(&mut self, parent: usize, name: &LayerName) -> usize {
        let mut node = parent;
        for segment in name {
            node = self.child(node, segment);
        }
        node
    }

    fn anonymous(&mut self, parent: usize) -> usize {
        self.anonymous += 1;
        let segment = format!("\u{0}{}", self.anonymous);
        self.child(parent, &segment)
    }

    fn ranks(&self) -> Vec<u32> {
        let mut ranks = vec![0u32; self.names.len()];
        let mut counter = 0u32;
        let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
        while let Some((node, next)) = stack.pop() {
            let children = self.names.get(node).map(Vec::as_slice).unwrap_or(&[]);
            if let Some((_, child)) = children.get(next) {
                stack.push((node, next + 1));
                stack.push((*child, 0));
            } else {
                if let Some(r) = ranks.get_mut(node) {
                    *r = counter;
                }
                counter = counter.saturating_add(1);
            }
        }
        ranks
    }
}

pub(crate) struct Stylist {
    sheets: Vec<Sheet>,
    shared: Option<Arc<SharedRules>>,
    next_id: u64,
    index: Option<Box<Index>>,
    registered: Registry,
    pub skipped_imports: usize,
    filters: Option<FastMap<NodeId, Option<AncestorFilter>>>,
    hosts: Option<FastMap<NodeId, Option<NodeId>>>,
    pub shortcuts: bool,
    pub has_anchors: Vec<(NodeId, u8, usize)>,
    pub button_axes: WritingAxes,
    pub child_flags: Vec<(NodeId, u16)>,
    pub queried_containers: Vec<(NodeId, crate::scroll_state::Asked)>,
    sharing: Option<Sharing>,
    marks: Marks,
    last_registry: Option<Arc<Registry>>,
    position_tries: PositionTries,
    position_tries_version: u64,
    counters: crate::counters::CounterStyles,
    fonts: Arc<FontRules>,
    generation: u64,
    pub environment: Environment,
}

impl Default for Stylist {
    fn default() -> Self {
        Stylist {
            sheets: Vec::new(),
            shared: None,
            next_id: 1,
            index: None,
            registered: Registry::new(),
            skipped_imports: 0,
            filters: None,
            hosts: None,
            shortcuts: true,
            has_anchors: Vec::new(),
            button_axes: WritingAxes::default(),
            queried_containers: Vec::new(),
            environment: Environment::default(),
            child_flags: Vec::new(),
            sharing: None,
            marks: Marks::default(),
            last_registry: None,
            position_tries: PositionTries::default(),
            position_tries_version: 0,
            counters: crate::counters::CounterStyles::default(),
            fonts: Arc::default(),
            generation: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct RuleContext<'a> {
    conditions: &'a Option<Arc<Conditions>>,
    containers: &'a Option<Arc<ContainerChain>>,
    base: Option<&'a Arc<url::Url>>,
    starting: bool,
}

type Emit<'e> = dyn FnMut(&StyleRule, u32, RuleContext<'_>, u64) + 'e;

enum Condition {
    Media(Arc<MediaList>),
    Supports(Arc<str>),
    Layer(Option<String>),
    Scope,
    Container(Arc<crate::stylesheets::container::ContainerRule>),
}

impl Condition {
    fn public(&self) -> RuleCondition {
        match self {
            Condition::Media(media) => RuleCondition::Media(media.to_css()),
            Condition::Supports(text) => RuleCondition::Supports(text.to_string()),
            Condition::Layer(name) => RuleCondition::Layer(name.clone()),
            Condition::Scope => RuleCondition::Scope,
            Condition::Container(rule) => RuleCondition::Container(rule.text.to_string()),
        }
    }
}

struct Conditions {
    condition: Condition,
    outer: Option<Arc<Conditions>>,
}

struct Walk<'a> {
    device: Option<&'a Device>,
    requires: u64,
    next_bit: u32,
    media: Vec<Arc<MediaList>>,
    unshareable: bool,
    layers: LayerTree,
    registering: bool,
    layer_of_node: Vec<u32>,
    properties: Vec<(Name, Arc<Registration>, usize)>,
    keyframes: Vec<(KeyframesOfTree, usize)>,
    position_tries: Vec<(PositionTryRule, usize)>,
    counter_styles: Vec<(CounterStyleRule, usize)>,
    functions: Vec<(Arc<Function>, usize)>,
    font_rules: Vec<(FontRule, usize)>,
    tree: Option<NodeId>,
    conditions: Option<Arc<Conditions>>,
    containers: Option<Arc<ContainerChain>>,
    starting: bool,
    base: Option<Arc<url::Url>>,
    imports: usize,
    depth: usize,
}

impl Stylist {
    pub fn fits(&self, bytes: usize, replacing: Option<SheetId>) -> bool {
        if replacing.is_none() && self.sheets.len() >= limits::SHEETS {
            return false;
        }
        let others: usize = self.sheets.iter().filter(|s| Some(s.id) != replacing).map(|s| s.bytes).sum();
        others.saturating_add(bytes) <= limits::SHEET_BYTES
    }

    pub fn add(&mut self, sheet: Stylesheet, origin: Origin, media: MediaList, bytes: usize, before: Option<SheetId>, placed: Placed) -> Option<SheetId> {
        if !self.fits(bytes, None) {
            return None;
        }
        let id = SheetId(self.next_id);
        self.next_id += 1;
        let Placed { base, owner, tree, disabled, captions } = placed;
        let entry = Sheet { id, origin, sheet: Arc::new(sheet), shared: None, media, disabled, bytes, base, owner, tree, captions };
        match before.and_then(|b| self.sheets.iter().position(|s| s.id == b)) {
            Some(i) => self.sheets.insert(i, entry),
            None => self.sheets.push(entry),
        }
        self.index_appended(id, 0);
        Some(id)
    }

    #[cfg(test)]
    pub(crate) fn indexes_with_shared_rules(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_some_and(|index| index.ua.is_some())
    }

    pub fn use_shared(&mut self, rules: Arc<SharedRules>) {
        self.shared = Some(rules);
        self.index = None;
    }

    pub fn add_shared(&mut self, sheet: Arc<Stylesheet>, position: usize, bytes: usize) -> Option<SheetId> {
        if !self.fits(bytes, None) {
            return None;
        }
        let id = SheetId(self.next_id);
        self.next_id += 1;
        let shared = (u64::try_from(position).ok().and_then(|p| p.checked_add(1)) == Some(id.0)).then_some(position);
        self.sheets.push(Sheet {
            id,
            origin: Origin::UserAgent,
            sheet,
            shared,
            media: MediaList::default(),
            disabled: false,
            bytes,
            base: None,
            owner: None,
            tree: None,
            captions: false,
        });
        self.index = None;
        Some(id)
    }

    pub fn remove(&mut self, id: SheetId) -> bool {
        let before = self.sheets.len();
        self.sheets.retain(|s| s.id != id);
        self.index = None;
        before != self.sheets.len()
    }

    pub fn is_before(&self, id: SheetId, before: Option<SheetId>) -> Option<bool> {
        let at = self.sheets.iter().position(|s| s.id == id)?;
        let before = before.filter(|b| self.sheets.iter().any(|s| s.id == *b));
        Some(before == Some(id) || self.sheets.get(at + 1).map(|s| s.id) == before)
    }

    pub fn move_before(&mut self, id: SheetId, before: Option<SheetId>) {
        let Some(at) = self.sheets.iter().position(|s| s.id == id) else { return };
        let sheet = self.sheets.remove(at);
        match before.and_then(|b| self.sheets.iter().position(|s| s.id == b)) {
            Some(i) => self.sheets.insert(i, sheet),
            None => self.sheets.push(sheet),
        }
        self.index = None;
    }

    pub fn replace(&mut self, id: SheetId, sheet: Stylesheet, bytes: usize) -> bool {
        if !self.fits(bytes, Some(id)) {
            return false;
        }
        match self.sheets.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.sheet = Arc::new(sheet);
                s.shared = None;
                s.bytes = bytes;
                self.index = None;
                true
            }
            None => false,
        }
    }

    pub fn set_media(&mut self, id: SheetId, media: MediaList) -> bool {
        match self.sheets.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.media = media;
                self.index = None;
                true
            }
            None => false,
        }
    }

    pub fn disabled(&self, id: SheetId) -> Option<bool> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.disabled)
    }

    pub fn set_disabled(&mut self, id: SheetId, disabled: bool) -> bool {
        match self.sheets.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.disabled = disabled;
                self.index = None;
                true
            }
            None => false,
        }
    }

    pub fn registry(&mut self, device: &Device) -> Option<Arc<Registry>> {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.shared.clone())
    }

    pub fn functions(&mut self, device: &Device) -> Option<Arc<Functions>> {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.functions.clone())
    }

    pub fn tree_of_rule(&self, id: u32) -> Option<NodeId> {
        self.index.as_ref()?.tree_of(id)
    }

    pub fn keyframes(&mut self, device: &Device, tree: &Tree, scope: Option<NodeId>, name: &str) -> Option<Arc<KeyframesRule>> {
        self.ensure_index(device);
        let index = self.index.as_ref()?;
        let mut at = scope;
        loop {
            if let Some(rule) = index.keyframes.get(&at).and_then(|rules| rules.get(name)) {
                return Some(rule.clone());
            }
            let Some(host) = at else { return index.common_keyframes.get(name).cloned() };
            at = tree.shadow_host_of(host, None);
        }
    }

    pub fn position_try(&mut self, device: &Device, name: &str) -> Option<Arc<DeclarationBlock>> {
        self.ensure_index(device);
        self.position_tries.get(name).cloned()
    }

    pub fn font_rules(&mut self, device: &Device) -> Arc<FontRules> {
        self.ensure_index(device);
        self.fonts.clone()
    }

    pub fn counter_styles(&mut self, device: &Device) -> &mut crate::counters::CounterStyles {
        self.ensure_index(device);
        &mut self.counters
    }

    pub fn position_tries_version(&mut self, device: &Device) -> u64 {
        self.ensure_index(device);
        self.position_tries_version
    }

    pub fn register(&mut self, name: Name, registration: Registration) -> Result<(), RegisterError> {
        if self.registered.contains_key(&name) {
            return Err(RegisterError::AlreadyRegistered);
        }
        if self.registered.len() >= limits::REGISTRATIONS {
            return Err(RegisterError::TooMany);
        }
        self.registered.insert(name, Arc::new(registration));
        self.index = None;
        Ok(())
    }

    pub fn set_base(&mut self, id: SheetId, base: Option<Arc<url::Url>>) -> bool {
        let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) else { return false };
        sheet.base = base;
        sheet.shared = None;
        self.index = None;
        true
    }

    pub fn set_owner(&mut self, id: SheetId, owner: Option<NodeId>) -> bool {
        let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) else { return false };
        if sheet.owner != owner {
            sheet.owner = owner;
            sheet.shared = None;
            self.index = None;
        }
        true
    }

    pub fn set_tree(&mut self, id: SheetId, tree: Option<NodeId>) -> bool {
        let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) else { return false };
        if sheet.tree != tree {
            sheet.tree = tree;
            sheet.shared = None;
            self.index = None;
        }
        true
    }

    pub fn sheet_tree(&self, id: SheetId) -> Option<Option<NodeId>> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.tree)
    }

    pub fn has_document_sheets(&self) -> bool {
        self.sheets.iter().any(|s| s.origin != Origin::UserAgent)
    }

    pub fn sheet_origin(&self, id: SheetId) -> Option<Origin> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.origin)
    }

    pub fn splice(&mut self, id: SheetId, mut new: Stylesheet, bytes: usize) -> Spliced {
        let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) else { return Spliced::Missing };
        let Some(old) = Arc::get_mut(&mut s.sheet) else { return Spliced::Whole(new) };
        s.shared = None;
        let (old_len, new_len) = (old.rules.len(), new.rules.len());
        if old.sources.len() != old_len || new.sources.len() != new_len {
            return Spliced::Whole(new);
        }
        let same = |a: Option<&u128>, b: Option<&u128>| a.is_some() && a == b;
        let mut prefix = 0;
        while prefix < old_len.min(new_len) && same(old.sources.get(prefix), new.sources.get(prefix)) {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < (old_len - prefix).min(new_len - prefix) && same(old.sources.get(old_len - 1 - suffix), new.sources.get(new_len - 1 - suffix)) {
            suffix += 1;
        }
        let added: Vec<Rule> = new.rules.drain(prefix..new_len - suffix).collect();
        let added_len = added.len();
        let removed: Vec<Rule> = old.rules.splice(prefix..old_len - suffix, added).collect();
        let sources: Vec<u128> = new.sources.drain(prefix..new_len - suffix).collect();
        old.sources.splice(prefix..old_len - suffix, sources);
        old.stats = new.stats;
        old.namespaces = std::mem::take(&mut new.namespaces);
        s.bytes = bytes.saturating_add(crate::stylesheets::imported_bytes(&old.rules));
        match (removed.is_empty(), added_len, suffix) {
            (true, 0, _) => {}
            (true, _, 0) => self.index_appended(id, prefix),
            _ => self.index = None,
        }
        Spliced::Diff { removed, added: prefix..prefix + added_len }
    }

    pub fn rules_targets(&self, id: SheetId, device: &Device, rules: RuleSet) -> Option<Targets> {
        let mut targets = Targets::default();
        let Some(sheet) = self.sheets.iter().find(|s| s.id == id) else { return Some(targets) };
        if sheet.disabled || !sheet.media.matches(device) {
            return Some(targets);
        }
        if sheet.tree.is_some() {
            return Some(Targets { tree: sheet.tree, ..Targets::default() });
        }
        let rules = match rules {
            RuleSet::Range(range) => sheet.sheet.rules.get(range)?,
            RuleSet::These(rules) => rules,
        };
        targets.add_rules(rules, 0).then_some(targets)
    }

    pub fn sheet_targets(&self, id: SheetId, device: &Device) -> Option<Targets> {
        let mut targets = Targets::default();
        let Some(sheet) = self.sheets.iter().find(|s| s.id == id) else { return Some(targets) };
        if sheet.disabled || !sheet.media.matches(device) {
            return Some(targets);
        }
        if sheet.tree.is_some() {
            return Some(Targets { tree: sheet.tree, ..Targets::default() });
        }
        targets.add_rules(&sheet.sheet.rules, 0).then_some(targets)
    }

    pub fn sheet(&self, id: SheetId) -> Option<&Stylesheet> {
        self.sheets.iter().find(|s| s.id == id).map(|s| &*s.sheet)
    }

    pub fn applied_sheet(&self, id: SheetId, device: &Device) -> Option<&Stylesheet> {
        self.sheets.iter().find(|s| s.id == id && !s.disabled && s.media.matches(device)).map(|s| &*s.sheet)
    }

    pub fn invalidate(&mut self) {
        self.index = None;
    }

    pub fn sheet_mut(&mut self, id: SheetId) -> Option<&mut Stylesheet> {
        let s = self.sheets.iter_mut().find(|s| s.id == id)?;
        let sheet = Arc::get_mut(&mut s.sheet)?;
        s.shared = None;
        Some(sheet)
    }

    pub fn sheet_base(&self, id: SheetId) -> Option<Option<Arc<url::Url>>> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.base.clone())
    }

    pub fn sheet_owner(&self, id: SheetId) -> Option<Option<NodeId>> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.owner)
    }

    pub fn sheet_bytes(&self, id: SheetId) -> Option<usize> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.bytes)
    }

    pub fn set_sheet_bytes(&mut self, id: SheetId, bytes: usize) {
        if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) {
            sheet.bytes = bytes;
        }
    }

    pub fn rules_edited(&mut self, id: SheetId, appended_from: Option<usize>) {
        match appended_from {
            Some(from) => self.index_appended(id, from),
            None => self.index = None,
        }
    }

    pub fn media_flip_targets(&self, old: &Device, new: &Device) -> Option<Option<(Targets, Targets)>> {
        struct Flips<'d> {
            old: &'d Device,
            new: &'d Device,
            off: Targets,
            on: Targets,
            flipped: bool,
        }
        impl Flips<'_> {
            fn list(&mut self, media: &MediaList, rules: &[Rule], depth: usize, imports: usize) -> bool {
                match (media.matches(self.old), media.matches(self.new)) {
                    (true, true) => self.walk(rules, depth, imports),
                    (false, false) => true,
                    (true, false) => {
                        self.flipped = true;
                        self.off.add_rules(rules, depth)
                    }
                    (false, true) => {
                        self.flipped = true;
                        self.on.add_rules(rules, depth)
                    }
                }
            }
            fn walk(&mut self, rules: &[Rule], depth: usize, imports: usize) -> bool {
                if depth > usize::from(limits::PARSE_NESTING) {
                    return false;
                }
                rules.iter().all(|rule| match rule {
                    Rule::Style(s) => self.walk(&s.nested, depth + 1, imports),
                    Rule::Media { media, rules } => self.list(media, rules, depth + 1, imports),
                    Rule::Supports { enabled: false, .. } => true,
                    Rule::Container { rule, .. }
                        if rule.conditions.iter().any(|c| c.query.as_ref().is_some_and(crate::stylesheets::media::Condition::sized_by_viewport)) =>
                    {
                        false
                    }
                    Rule::Supports { rules, .. }
                    | Rule::LayerBlock { rules, .. }
                    | Rule::Scope { rules, .. }
                    | Rule::Container { rules, .. }
                    | Rule::Function { rules, .. }
                    | Rule::StartingStyle { rules } => self.walk(rules, depth + 1, imports),
                    Rule::Import(import) => match import.loaded() {
                        Some(loaded) if import.enabled() && imports < limits::IMPORT_DEPTH => {
                            self.list(&import.media, &loaded.sheet.rules, depth + 1, imports + 1)
                        }
                        _ => true,
                    },
                    _ => true,
                })
            }
        }
        let mut flips = Flips { old, new, off: Targets::default(), on: Targets::default(), flipped: false };
        for sheet in self.sheets.iter().filter(|s| !s.disabled) {
            if !flips.list(&sheet.media, &sheet.sheet.rules, 0, 0) {
                return None;
            }
        }
        Some(flips.flipped.then_some((flips.off, flips.on)))
    }

    pub fn atoms(&self, out: &mut Vec<Atom>) {
        fn walk(rules: &[Rule], out: &mut Vec<Atom>, depth: usize) {
            if depth > usize::from(limits::PARSE_NESTING) {
                return;
            }
            for r in rules {
                match r {
                    Rule::Style(s) => {
                        s.selectors.atoms(out);
                        let mut scope = s.scope.as_deref();
                        while let Some(current) = scope {
                            for list in [&current.start, &current.end].into_iter().flatten() {
                                list.atoms(out);
                            }
                            scope = current.parent.as_deref();
                        }
                        walk(&s.nested, out, depth + 1);
                    }
                    Rule::Media { rules, .. }
                    | Rule::Supports { rules, .. }
                    | Rule::LayerBlock { rules, .. }
                    | Rule::Container { rules, .. }
                    | Rule::StartingStyle { rules } => walk(rules, out, depth + 1),
                    Rule::Scope { scope, rules, .. } => {
                        scope_atoms(scope, out);
                        walk(rules, out, depth + 1);
                    }
                    Rule::Import(import) => {
                        if let Some(loaded) = import.loaded() {
                            namespace_atoms(&loaded.sheet.namespaces, out);
                            walk(&loaded.sheet.rules, out, depth + 1);
                        }
                    }
                    Rule::LayerStatement(_)
                    | Rule::Namespace { .. }
                    | Rule::Property { .. }
                    | Rule::Keyframes(_)
                    | Rule::FontFace(_)
                    | Rule::PositionTry { .. }
                    | Rule::Function { .. }
                    | Rule::FunctionDeclarations(_)
                    | Rule::Margin { .. }
                    | Rule::Other(_) => {}
                }
            }
        }
        fn scope_atoms(scope: &Scope, out: &mut Vec<Atom>) {
            let mut scope = Some(scope);
            while let Some(current) = scope {
                for list in [&current.start, &current.end].into_iter().flatten() {
                    list.atoms(out);
                }
                scope = current.parent.as_deref();
            }
        }
        fn namespace_atoms(namespaces: &crate::selectors::Namespaces, out: &mut Vec<Atom>) {
            out.extend(namespaces.default.iter().map(|(atom, _)| *atom));
            out.extend(namespaces.prefixes.values().map(|(atom, _)| *atom));
        }
        for s in self.sheets.iter().filter(|s| s.shared.is_none()) {
            namespace_atoms(&s.sheet.namespaces, out);
            walk(&s.sheet.rules, out, 0);
        }
    }

    fn ensure_index(&mut self, device: &Device) {
        let Stylist { index, sheets, position_tries, position_tries_version, counters, fonts, .. } = self;
        if let Some(index) = index {
            for (id, from) in std::mem::take(&mut index.pending) {
                let Some(sheet) = sheets.iter().find(|s| s.id == id && !s.disabled && s.media.matches(device)) else { continue };
                let mut walk = Walk::new(Some(device), false);
                walk.layer_of_node = vec![index.author_root];
                let at = RuleAt::of(sheet);
                let rules = sheet.sheet.rules.get(from..).unwrap_or_default();
                walk.rules(rules, 0, &mut |rule, layer, context, _| index.add_rule(rule, layer, context, &at), &mut 0);
                let mut named = Walk::new(Some(device), true);
                named.tree = sheet.tree;
                named.rules(rules, 0, &mut |_, _, _, _| {}, &mut 0);
                for ((tree, rule), _) in named.keyframes.into_iter().take(limits::RULES.saturating_sub(index.author_keyframes)) {
                    index.author_keyframes += 1;
                    index.keyframes.entry(tree).or_default().insert(rule.name.clone(), rule);
                }
                for (rule, _) in named.position_tries {
                    if position_tries.len() < limits::RULES {
                        *position_tries_version += 1;
                        position_tries.insert(rule.name, rule.block);
                    }
                }
                for (style, _) in named.counter_styles {
                    counters.add(style.tree, &style.name, style.rule);
                }
                for (rule, _) in named.font_rules {
                    Arc::make_mut(fonts).add(rule);
                }
            }
            return;
        }
        let mut index = Index::default();
        let mut skipped_imports = 0;
        let mut tries = PositionTries::default();
        let mut styles = crate::counters::CounterRules::default();
        let mut fonts = FontRules::default();
        let mut functions = Functions::default();
        let active = |origin: Origin| -> Vec<&Sheet> { self.sheets.iter().filter(|s| s.origin == origin && !s.disabled && s.media.matches(device)).collect() };
        let ua = self.shared.as_ref().filter(|shared| {
            let sheets = active(Origin::UserAgent);
            sheets.len() == shared.sheets && sheets.iter().enumerate().all(|(i, s)| s.shared == Some(i))
        });
        if let Some(ua) = ua {
            index.active =
                ua.media.iter().enumerate().filter(|(_, media)| media.matches(device)).fold(0, |bits, (i, _)| bits | 1u64.checked_shl(i as u32).unwrap_or(0));
            for (name, registration) in &ua.registry {
                index.registry.insert(name.clone(), registration.clone());
            }
            for (_, rule) in &ua.keyframes {
                index.common_keyframes.insert(rule.name.clone(), rule.clone());
            }
            index.first = ua.rules.entries.len() as u32;
            index.order = ua.order;
            index.ua = Some(ua.clone());
        }
        for origin in [Origin::UserAgent, Origin::User, Origin::Author] {
            if origin == Origin::UserAgent && index.ua.is_some() {
                continue;
            }
            let sheets: Vec<(&Stylesheet, RuleAt)> = active(origin).into_iter().map(|s| (&*s.sheet, RuleAt::of(s))).collect();
            let walked = walk_origin(Some(device), &sheets, &mut |rule, layer, context, at, _| index.add_rule(rule, layer, context, at));
            skipped_imports += walked.skipped_imports;
            for (name, registration) in walked.properties {
                index.registry.insert(name, registration);
            }
            if origin == Origin::Author {
                index.author_root = walked.root;
                index.author_keyframes = walked.keyframes.len();
            }
            tries.extend(walked.position_tries.into_iter().map(|rule| (rule.name, rule.block)));
            styles.extend(walked.counter_styles.into_iter().map(|style| ((style.tree, style.name), style.rule)));
            for function in walked.functions {
                for block in &function.body {
                    index.own.asks(block.containers.as_deref());
                }
                functions.add(function);
            }
            walked.font_rules.into_iter().for_each(|rule| fonts.add(rule));
            for (tree, rule) in walked.keyframes {
                let rules = if origin == Origin::Author { index.keyframes.entry(tree).or_default() } else { &mut index.common_keyframes };
                rules.insert(rule.name.clone(), rule);
            }
        }
        index.functions = (!functions.is_empty()).then(|| Arc::new(functions));
        self.skipped_imports = skipped_imports;
        self.counters.set(styles);
        if fonts != *self.fonts {
            self.fonts = Arc::new(fonts);
        }
        if tries != self.position_tries {
            self.position_tries = tries;
            self.position_tries_version += 1;
        }
        for (name, registration) in &self.registered {
            index.registry.insert(name.clone(), registration.clone());
        }
        index.shared = match self.last_registry.take() {
            _ if index.registry.is_empty() => None,
            Some(last) if *last == index.registry => Some(last),
            _ => Some(Arc::new(index.registry.clone())),
        };
        self.last_registry = index.shared.clone();
        self.index = Some(Box::new(index));
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn matched_at(&mut self, device: &Device) -> (u64, u32) {
        self.ensure_index(device);
        self.matched_now()
    }

    pub fn matched_now(&self) -> (u64, u32) {
        (self.generation, self.index.as_ref().map_or(0, |i| i.len() as u32))
    }

    pub fn restore(&self, rules: &[(u32, bool, u32)], spare: usize) -> Option<Vec<Applied>> {
        let index = self.index.as_ref()?;
        let mut out = Vec::with_capacity(rules.len() + spare);
        for &(id, important, proximity) in rules {
            out.push(applied(index.entry(id)?, id, proximity, important));
        }
        Some(out)
    }

    fn index_appended(&mut self, id: SheetId, from: usize) {
        let last_author = self.sheets.iter().rev().find(|s| s.origin == Origin::Author).map(|s| s.id);
        let appendable = self.shortcuts
            && last_author == Some(id)
            && self.sheets.iter().find(|s| s.id == id).and_then(|s| s.sheet.rules.get(from..)).is_some_and(|rules| appendable(rules, 0));
        match self.index.as_mut() {
            Some(index) if appendable => {
                if !index.pending.iter().any(|(pending, _)| *pending == id) {
                    index.pending.push((id, from));
                }
            }
            _ => self.index = None,
        }
    }

    pub fn collect<H: Host>(&mut self, device: &Device, tree: &Tree, atoms: &Atoms, host: &H, nth: &mut NthCache, subject: Subject) -> Vec<Applied> {
        self.ensure_index(device);
        let Stylist { index, filters, hosts, sharing, shortcuts, has_anchors, child_flags, marks, queried_containers, environment, button_axes, .. } = self;
        let shortcuts = *shortcuts;
        let Some(index) = index.as_ref() else { return Vec::new() };
        let from = match subject {
            Subject::Appended(_, from) => Some(from),
            _ => None,
        };
        let (node, pseudo) = match subject {
            Subject::Element(node) => (node, None),
            Subject::Pseudo(node, pseudo) | Subject::Scrollbar(node, pseudo, _) => (node, Some(pseudo)),
            Subject::Highlight(node, _) => (node, Some(Pseudo::Highlight)),
            Subject::Appended(node, _) => (node, None),
            Subject::Starting(node, pseudo) => (node, pseudo),
        };
        let starting = matches!(subject, Subject::Starting(..));
        let Some(e) = tree.get(node) else { return Vec::new() };
        let mut reach = index.reach_of(tree, node, hosts.as_mut());
        index.parts_of(tree, host, &mut reach, hosts.as_mut());
        let shadowed = tree.has_shadow() || index.shadowed();
        let mut ctx = Ctx::new(tree, atoms, host, None, nth);
        ctx.recording = !starting;
        if let Subject::Scrollbar(_, _, state) = subject {
            ctx.scrollbar = state;
        }
        if let Subject::Highlight(_, name) = subject {
            ctx.highlight = name;
        }
        if let Some(pseudo) = pseudo {
            ctx.ask_for(pseudo, node, *button_axes);
        }
        ctx.device = Some(device);
        ctx.environment = Some(environment);
        ctx.slotted.clone_from(&reach.slotted);
        ctx.parts.clone_from(&reach.parts);
        start_element(&mut ctx);
        let mut filters = Filters { filter: None, memo: filters, shortcuts };
        let parent = tree
            .flat_parent(node)
            .and_then(|p| tree.get(p))
            .and_then(|p| p.style.as_ref())
            .map(|style| Arc::as_ptr(style) as usize)
            .filter(|_| from.is_none() && !starting && pseudo.is_none() && e.dom_id.is_none() && sharing.is_some() && tree.document_element != Some(node))
            .filter(|_| !reach.host && reach.slotted.is_empty() && reach.parts.is_empty());
        let signature = parent.map(|_| signature(e));
        if let (Some(parent), Some(signature), Some(sharing)) = (parent, &signature, sharing.as_ref())
            && let Some(list) = sharing.by_parent.get(&parent)
        {
            for candidate in list.iter().filter(|c| {
                c.signature == *signature
                    && tree.get(c.node).is_some_and(|other| look_alike(other, e))
                    && same_ancestry(tree, c.node, node)
                    && (!shadowed || tree.shadow_host_of(c.node, hosts.as_mut()) == reach.scope)
            }) {
                let cousin = tree.get(candidate.node).and_then(|c| c.parent) != e.parent;
                let same = candidate.revalidation.iter().filter(|(_, _, why)| cousin || why & REVALIDATE_ALWAYS != 0).all(|(id, expected, _)| {
                    index.active_entry(*id).and_then(|entry| match_entry(entry, &mut ctx, &mut filters, tree, node, None, index.shadow_host(*id, &reach)))
                        == *expected
                });
                if same && !ctx.exhausted {
                    has_anchors.append(&mut ctx.anchors);
                    child_flags.append(&mut ctx.child_flags);
                    queried_containers.extend(ctx.containers.drain());
                    return candidate.applied.clone();
                }
            }
        }
        let keep = match (parent, signature, sharing.as_mut()) {
            (Some(parent), Some(signature), Some(sharing)) => {
                if sharing.seen.len() >= limits::SHARING_CACHE {
                    sharing.seen.clear();
                }
                sharing.seen.insert((parent, signature), ()).is_some().then_some((parent, signature))
            }
            _ => None,
        };
        marks.begin(index.len());
        let mut out = Vec::new();
        let mut revalidation = Vec::new();
        let lower = std::cell::Cell::new(false);
        let trees = !index.own.tree_entries.is_empty();
        let mut visit = |list: &[Slot]| {
            let list = match from {
                Some(from) => list.get(list.partition_point(|slot| slot.id < from)..).unwrap_or_default(),
                None => list,
            };
            for slot in list {
                let id = slot.id;
                if slot.starting && !starting || from.is_some_and(|from| id < from) || !marks.first(id) || !index.is_active(id) {
                    continue;
                }
                if filters.rejects(&slot.ancestors, tree, node) {
                    if slot.revalidate != 0 && keep.is_some() {
                        revalidation.push((id, None, slot.revalidate));
                    }
                    continue;
                }
                let Some(entry) = index.entry(id) else { continue };
                let shadow_host = match reach.scope {
                    None if !trees => None,
                    Some(_) if lower.get() && entry.normal >= LEVEL_AUTHOR_NORMAL => continue,
                    _ if entry.shadow & SHADOW_PART != 0 => index.tree_of(id),
                    scope => index.tree_of(id).or(scope),
                };
                let matched = match_unfiltered(entry, &mut ctx, node, pseudo, shadow_host);
                if entry.revalidate != 0 && keep.is_some() {
                    revalidation.push((id, matched, entry.revalidate));
                }
                let Some(proximity) = matched else { continue };
                out.push(applied(entry, id, proximity, false));
                if entry.block.has_important() {
                    out.push(applied(entry, id, proximity, true));
                }
            }
        };
        if shortcuts {
            index.visit(e, tree.document_element == Some(node), (pseudo, false), &reach, &lower, &mut visit);
        } else {
            let all: Vec<Slot> = (0..index.len() as u32)
                .filter_map(|id| {
                    let entry = index.entry(id)?;
                    let complex = entry.selectors.0.get(entry.complex)?;
                    (complex.pseudo == pseudo.map(Pseudo::of_rules) && entry.reaches(index.tree_of(id), &reach)).then_some(Slot {
                        id,
                        revalidate: entry.revalidate,
                        starting: entry.starting,
                        ancestors: entry.ancestors,
                    })
                })
                .collect();
            visit(&all);
        }
        out.sort_unstable_by_key(|a| (a.source.raw(), a.important));
        if ctx.exhausted {
            log::warn!("acss: selector matching ran out of steps on an element; some rules were treated as not matching");
        } else if let (Some((parent, signature)), Some(sharing)) = (keep, sharing.as_mut()) {
            if sharing.len >= limits::SHARING_CACHE {
                sharing.by_parent.clear();
                sharing.seen.clear();
                sharing.len = 0;
            }
            let list = sharing.by_parent.entry(parent).or_default();
            if list.len() >= limits::SHARING_PER_PARENT {
                list.remove(0);
            } else {
                sharing.len += 1;
            }
            list.push(Sharable { node, signature, revalidation, applied: out.clone() });
        }
        has_anchors.append(&mut ctx.anchors);
        child_flags.append(&mut ctx.child_flags);
        queried_containers.extend(ctx.containers.drain());
        out
    }

    pub fn container_needs(&self) -> impl Iterator<Item = &Needs> {
        self.index.iter().flat_map(|index| index.layers()).map(|rules| &rules.asked)
    }

    pub fn containers_ask(&mut self, device: &Device, what: impl Fn(&Needs) -> bool) -> bool {
        self.ensure_index(device);
        self.container_needs().any(what)
    }

    pub fn styles_part(&mut self, device: &Device, prefix: &str) -> bool {
        self.ensure_index(device);
        self.index.iter().flat_map(|index| index.layers()).any(|rules| rules.browser_parts.iter().any(|name| name.starts_with(prefix)))
    }

    pub fn has_starting_rules(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_some_and(|i| i.starting())
    }

    pub fn may_generate<H: Host>(
        &mut self,
        device: &Device,
        tree: &Tree,
        atoms: &Atoms,
        host: &H,
        nth: &mut NthCache,
        (node, pseudo): (NodeId, Pseudo),
    ) -> bool {
        self.ensure_index(device);
        let Stylist { index, filters, hosts, shortcuts, has_anchors, child_flags, marks, environment, button_axes, .. } = self;
        if !*shortcuts {
            return true;
        }
        let (Some(index), Some(e)) = (index.as_ref(), tree.get(node)) else { return true };
        if !index.has_pseudo(pseudo, true) {
            return false;
        }
        let mut ctx = Ctx::new(tree, atoms, host, None, nth);
        ctx.recording = true;
        ctx.device = Some(device);
        ctx.environment = Some(environment);
        ctx.ask_for(pseudo, node, *button_axes);
        start_element(&mut ctx);
        let mut filters = Filters { filter: None, memo: filters, shortcuts: true };
        marks.begin(index.len());
        let mut found = false;
        let mut reach = index.reach_of(tree, node, hosts.as_mut());
        index.parts_of(tree, host, &mut reach, hosts.as_mut());
        ctx.slotted.clone_from(&reach.slotted);
        ctx.parts.clone_from(&reach.parts);
        let lower = std::cell::Cell::new(false);
        index.visit(e, tree.document_element == Some(node), (Some(pseudo), true), &reach, &lower, &mut |list: &[Slot]| {
            for slot in list {
                if found {
                    return;
                }
                if slot.starting || !marks.first(slot.id) || !index.is_active(slot.id) || filters.rejects(&slot.ancestors, tree, node) {
                    continue;
                }
                let Some(entry) = index.entry(slot.id) else { continue };
                if lower.get() && entry.normal >= LEVEL_AUTHOR_NORMAL {
                    continue;
                }
                found = match_unfiltered(entry, &mut ctx, node, Some(pseudo), index.shadow_host(slot.id, &reach)).is_some();
            }
        });
        has_anchors.append(&mut ctx.anchors);
        child_flags.append(&mut ctx.child_flags);
        found || ctx.exhausted
    }

    pub fn rule_source(&self, id: u32, important: bool, value: String) -> Option<RuleSource> {
        let index = self.index.as_ref()?;
        let entry = index.entry(id)?;
        let (sheet, conditions) = index.context(id)?;
        let complex = entry.selectors.0.get(entry.complex)?;
        let level = if important { entry.important } else { entry.normal };
        let mut chain = Vec::new();
        let mut cursor = conditions.as_deref();
        while let Some(link) = cursor {
            chain.push(link.condition.public());
            cursor = link.outer.as_deref();
        }
        chain.reverse();
        Some(RuleSource { sheet: *sheet, origin: origin_of(level), important, selector: complex_css(complex), value, conditions: chain })
    }

    pub fn reach(&mut self, device: &Device, change: &Change, ancestors: &AncestorAttrs, subject: &DepSubject) -> u8 {
        self.ensure_index(device);
        self.index.as_ref().map_or(ROLE_ALL, |i| i.reach(change, ancestors, subject))
    }

    pub fn structure(&mut self, device: &Device) -> (bool, bool) {
        self.ensure_index(device);
        self.index.as_ref().map_or((true, true), |i| (i.any_deps(Deps::positional), i.any_deps(Deps::uses_empty)))
    }

    pub fn nth_reads_empty(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.any_deps(Deps::nth_reads_empty))
    }

    pub fn has_info(&mut self, device: &Device) -> (bool, bool) {
        self.ensure_index(device);
        self.index.as_ref().map_or((true, true), |i| (i.any_deps(Deps::has_any), i.any_deps(Deps::has_sibling)))
    }

    pub fn has_deps(&self, key: usize) -> Option<&HasDeps> {
        self.index.as_ref()?.has_list(key)
    }

    pub fn has_list_live(&self, key: usize) -> bool {
        key != 0 && self.index.as_ref().is_some_and(|i| i.has_list(key).is_some())
    }

    pub fn has_unlisted(&self) -> bool {
        self.index.as_ref().is_none_or(|i| i.any_deps(Deps::has_unlisted))
    }

    pub fn has_hit(&mut self, device: &Device, change: &Change, ancestors: &AncestorAttrs) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.any_deps(|deps| deps.has_hit(change, ancestors)))
    }

    pub fn sibling_reach(&mut self, device: &Device) -> Option<u32> {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.sibling_reach())
    }

    pub fn looks_at_siblings(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.siblings())
    }

    pub fn reaches_outside_parent(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.wide())
    }

    pub fn begin_pass(&mut self) {
        self.filters = Some(FastMap::default());
        self.hosts = Some(FastMap::default());
        self.sharing = self.shortcuts.then(Sharing::default);
    }

    pub fn end_pass(&mut self) {
        self.filters = None;
        self.hosts = None;
        self.sharing = None;
    }

    pub fn page_styles(&mut self, device: &Device, pseudo: Pseudo) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_some_and(|i| i.own.has_pseudo(pseudo, false))
    }

    pub fn has_pseudo_rules(&mut self, device: &Device, pseudo: Pseudo) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_some_and(|i| i.has_pseudo(pseudo, false))
    }
}

struct Filters<'m> {
    filter: Option<Option<AncestorFilter>>,
    memo: &'m mut Option<FastMap<NodeId, Option<AncestorFilter>>>,
    shortcuts: bool,
}

impl Filters<'_> {
    #[inline(always)]
    fn rejects(&mut self, ancestors: &[AncestorKey; ANCESTOR_KEYS], tree: &Tree, node: NodeId) -> bool {
        if !self.shortcuts || ancestors.iter().all(|k| k.0 == 0) {
            return false;
        }
        let memo = &mut self.memo;
        let filter = self.filter.get_or_insert_with(|| AncestorFilter::remembered(memo, tree, node));
        filter.as_ref().is_some_and(|f| ancestors.iter().any(|k| k.0 != 0 && !f.may_contain(*k)))
    }
}

#[inline(always)]
fn match_entry<'a, H: Host>(
    entry: &'a IndexEntry,
    ctx: &mut Ctx<'a, H>,
    filters: &mut Filters,
    tree: &Tree,
    node: NodeId,
    pseudo: Option<Pseudo>,
    shadow_host: Option<NodeId>,
) -> Option<u32> {
    if filters.rejects(&entry.ancestors, tree, node) {
        return None;
    }
    match_unfiltered(entry, ctx, node, pseudo, shadow_host)
}

#[inline(always)]
fn matches_subject<H: Host>(ctx: &mut Ctx<'_, H>, complex: &Complex, node: NodeId, pseudo: Option<Pseudo>) -> bool {
    match pseudo {
        Some(pseudo) => matches_pseudo(ctx, complex, node, pseudo),
        None => matches_one(ctx, complex, node),
    }
}

fn match_part<'a, H: Host>(entry: &'a IndexEntry, ctx: &mut Ctx<'a, H>, complex: &Complex, node: NodeId, pseudo: Option<Pseudo>) -> Option<u32> {
    let slotted = |tree: NodeId| complex.slotted().and_then(|_| ctx.parts.iter().find(|at| at.is_slotted_in(tree)).cloned());
    let slotted = ctx.shadow_host.and_then(slotted);
    let depth = match ctx.shadow_host {
        Some(tree) => ctx.parts.iter().position(|at| at.host == tree || slotted.is_some() && at.is_slotted_in(tree))?,
        None if entry.normal < LEVEL_AUTHOR_NORMAL => 1,
        None => ctx.parts.len(),
    };
    let of_host = slotted.or_else(|| depth.checked_sub(1).and_then(|at| ctx.parts.get(at)).cloned());
    let of_tree = ctx.shadow_host.and_then(|_| ctx.parts.get(depth)).cloned();
    let near = [of_host, of_tree].into_iter().flatten().find_map(|at| match &entry.scope {
        Some(scope) => matches_scoped(ctx, scope, entry.owner, at.host, |ctx| matches_part(ctx, complex, node, pseudo, &at))
            .map(|distance| (1 << PART_DEPTH_SHIFT) - 1 - distance.min((1 << PART_DEPTH_SHIFT) - 1)),
        None => matches_part(ctx, complex, node, pseudo, &at).then_some(0),
    })?;
    let held = entry.containers.as_ref().is_none_or(|chain| chain_holds(ctx, node, BoxOf::of(ctx.tree, node, pseudo), chain));
    held.then_some(((depth as u32) << PART_DEPTH_SHIFT) | near)
}

#[inline(always)]
fn match_unfiltered<'a, H: Host>(
    entry: &'a IndexEntry,
    ctx: &mut Ctx<'a, H>,
    node: NodeId,
    pseudo: Option<Pseudo>,
    shadow_host: Option<NodeId>,
) -> Option<u32> {
    let complex = entry.selectors.0.get(entry.complex)?;
    ctx.nesting = entry.nest.as_deref();
    ctx.shadow_host = shadow_host;
    if entry.shadow & SHADOW_SLOTTED != 0 {
        return matches_slotted(ctx, complex, node, pseudo).then_some(0);
    }
    if entry.shadow & SHADOW_PART != 0 {
        return match_part(entry, ctx, complex, node, pseudo);
    }
    let proximity = match &entry.scope {
        Some(scope) => matches_scoped(ctx, scope, entry.owner, node, |ctx| matches_subject(ctx, complex, node, pseudo)).map(|distance| u32::MAX - distance),
        None => matches_subject(ctx, complex, node, pseudo).then_some(0),
    }?;
    match &entry.containers {
        Some(chain) => chain_holds(ctx, node, BoxOf::of(ctx.tree, node, pseudo), chain).then_some(proximity),
        None => Some(proximity),
    }
}

#[derive(Default)]
pub(crate) struct Targets {
    pub all: bool,
    pub tree: Option<NodeId>,
    unconfirmable: bool,
    lists: Vec<Arc<SelectorList>>,
    subjects: Vec<Box<[TargetKey]>>,
    ids: FastSet<Atom>,
    classes: FastSet<Atom>,
    attrs: FastSet<Atom>,
    tags: FastSet<Atom>,
    keyframes: FastSet<Box<str>>,
}

#[derive(Clone, Copy)]
enum TargetKey {
    Id(Atom),
    Class(Atom),
    Attr(Atom, Atom),
    Tag(Atom, Atom),
}

#[derive(Default)]
pub(crate) struct KeyCounts {
    ids: FastMap<Atom, Vec<NodeId>>,
    classes: FastMap<Atom, Vec<NodeId>>,
    attrs: FastMap<Atom, Vec<NodeId>>,
    tags: FastMap<Atom, Vec<NodeId>>,
}

impl KeyCounts {
    pub fn of(tree: &Tree) -> KeyCounts {
        let mut counts = KeyCounts::default();
        for e in tree.iter().filter(|e| e.in_document) {
            if let Some(id) = e.dom_id {
                counts.ids.entry(id).or_default().push(e.id);
            }
            for class in &e.classes {
                counts.classes.entry(*class).or_default().push(e.id);
            }
            for (_, local) in &e.attributes {
                let list = counts.attrs.entry(*local).or_default();
                if list.last() != Some(&e.id) {
                    list.push(e.id);
                }
            }
            counts.tags.entry(e.local).or_default().push(e.id);
        }
        counts
    }

    pub fn elements(&self, targets: &Targets) -> Option<Vec<NodeId>> {
        if targets.all {
            return None;
        }
        let mut seen: FastMap<NodeId, ()> = FastMap::default();
        let mut out = Vec::new();
        let lists = [(&targets.ids, &self.ids), (&targets.classes, &self.classes), (&targets.attrs, &self.attrs), (&targets.tags, &self.tags)];
        for (wanted, by_key) in lists {
            for key in wanted {
                for node in by_key.get(key).into_iter().flatten() {
                    if seen.insert(*node, ()).is_none() {
                        out.push(*node);
                    }
                }
            }
        }
        Some(out)
    }

    fn of_key(&self, key: TargetKey) -> usize {
        let get = |map: &FastMap<Atom, Vec<NodeId>>, k: Atom| map.get(&k).map_or(0, Vec::len);
        let pair = |map: &FastMap<Atom, Vec<NodeId>>, a: Atom, b: Atom| if a == b { get(map, a) } else { get(map, a).saturating_add(get(map, b)) };
        match key {
            TargetKey::Id(a) => get(&self.ids, a),
            TargetKey::Class(a) => get(&self.classes, a),
            TargetKey::Attr(a, b) => pair(&self.attrs, a, b),
            TargetKey::Tag(a, b) => pair(&self.tags, a, b),
        }
    }
}

impl Targets {
    fn add_rules(&mut self, rules: &[Rule], depth: usize) -> bool {
        if depth > usize::from(limits::PARSE_NESTING) {
            return false;
        }
        rules.iter().all(|rule| match rule {
            Rule::Style(style) => {
                if style.nest.is_some() || style.scope.is_some() {
                    self.unconfirmable = true;
                } else {
                    self.lists.push(style.selectors.clone());
                }
                self.add_list(&style.selectors) && self.add_rules(&style.nested, depth + 1)
            }
            Rule::Media { rules, .. }
            | Rule::Supports { rules, .. }
            | Rule::Scope { rules, .. }
            | Rule::Container { rules, .. }
            | Rule::StartingStyle { rules } => self.add_rules(rules, depth + 1),
            Rule::Keyframes(rule) => {
                self.keyframes.insert(rule.name.clone());
                true
            }
            Rule::LayerBlock { .. } | Rule::LayerStatement(_) | Rule::Property { .. } | Rule::Function { .. } | Rule::FunctionDeclarations(_) => false,
            Rule::Import(import) => import.loaded().is_none_or(|loaded| self.add_rules(&loaded.sheet.rules, depth + 1)),
            Rule::Namespace { .. } | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::Margin { .. } | Rule::Other(_) => true,
        })
    }

    fn add_list(&mut self, list: &SelectorList) -> bool {
        for complex in &list.0 {
            if complex.part().is_some() {
                self.all = true;
                continue;
            }
            let Some(subject) = complex.compounds.first().map(keyed_compound) else { continue };
            let mut keys = Vec::new();
            let mut nesting = false;
            for simple in &subject.0 {
                match simple {
                    Simple::Id(atom, _) => keys.push(TargetKey::Id(*atom)),
                    Simple::Class(atom, _) => keys.push(TargetKey::Class(*atom)),
                    Simple::Attr(attr) => keys.push(TargetKey::Attr(attr.name.lower, attr.name.original)),
                    Simple::Type(_, name) => keys.push(TargetKey::Tag(name.lower, name.original)),
                    Simple::Structural(Structural::Nesting) => nesting = true,
                    _ => {}
                }
            }
            if keys.is_empty() {
                if nesting {
                    return false;
                }
                self.all = true;
            } else {
                self.subjects.push(keys.into_boxed_slice());
            }
        }
        true
    }

    pub fn resolve(&mut self, counts: &KeyCounts) {
        let rank = |key: &TargetKey| match key {
            TargetKey::Id(_) => 0u8,
            TargetKey::Class(_) => 1,
            TargetKey::Attr(..) => 2,
            TargetKey::Tag(..) => 3,
        };
        for keys in &self.subjects {
            let Some(best) = keys.iter().min_by_key(|k| (counts.of_key(**k), rank(k))) else { continue };
            match *best {
                TargetKey::Id(a) => {
                    self.ids.insert(a);
                }
                TargetKey::Class(a) => {
                    self.classes.insert(a);
                }
                TargetKey::Attr(a, b) => {
                    self.attrs.insert(a);
                    self.attrs.insert(b);
                }
                TargetKey::Tag(a, b) => {
                    self.tags.insert(a);
                    self.tags.insert(b);
                }
            }
        }
    }

    pub fn confirmable(&self) -> bool {
        !self.unconfirmable
    }

    pub fn selector_count(&self) -> usize {
        self.lists.iter().map(|l| l.0.len()).sum()
    }

    pub fn confirms<H: Host>(&self, ctx: &mut Ctx<'_, H>, node: NodeId) -> bool {
        if self.unconfirmable {
            return true;
        }
        for complex in self.lists.iter().flat_map(|l| l.0.iter()) {
            if complex.pseudo.is_some() || complex.has_pseudo_element {
                return true;
            }
            if matches_one(ctx, complex, node) || ctx.exhausted {
                return true;
            }
        }
        false
    }

    pub fn is_empty(&self) -> bool {
        !self.all && self.tree.is_none() && self.subjects.is_empty() && self.keyframes.is_empty()
    }

    pub fn take_keyframes(&mut self) -> FastSet<Box<str>> {
        std::mem::take(&mut self.keyframes)
    }

    pub fn matches(&self, element: &crate::tree::Element) -> bool {
        self.all
            || element.dom_id.is_some_and(|id| self.ids.contains(&id))
            || element.classes.iter().any(|c| self.classes.contains(c))
            || element.attributes.iter().any(|(_, local)| self.attrs.contains(local))
            || self.tags.contains(&element.local)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Subject<'a> {
    Element(NodeId),
    Pseudo(NodeId, Pseudo),
    Highlight(NodeId, &'a str),
    Scrollbar(NodeId, Pseudo, ScrollbarState),
    Appended(NodeId, u32),
    Starting(NodeId, Option<Pseudo>),
}

impl Buckets {
    fn each_list(&self, e: &crate::tree::Element, is_root: bool, visit: &mut impl FnMut(&[Slot])) {
        visit(&self.universal);
        if let Some(list) = e.dom_id.and_then(|id| self.ids.get(&id)) {
            visit(list);
        }
        for list in e.classes.iter().filter_map(|class| self.classes.get(class)) {
            visit(list);
        }
        for list in e.attributes.iter().filter_map(|(_, local)| self.attrs.get(local)) {
            visit(list);
        }
        if let Some(list) = self.tags.get(&e.local) {
            visit(list);
        }
        if let Some(list) = self.namespaces.get(&e.namespace) {
            visit(list);
        }
        if is_root {
            visit(&self.root);
        }
        for (state, list) in &self.states {
            if e.state.contains(*state) {
                visit(list);
            }
        }
    }

    fn strong_key(&self, compound: &Compound) -> Option<BucketKey> {
        if let Some(atom) = compound.0.iter().find_map(|s| if let Simple::Id(atom, _) = s { Some(*atom) } else { None }) {
            return Some(BucketKey::Id(atom));
        }
        let len = |map: &FastMap<Atom, Vec<Slot>>, k: Atom| map.get(&k).map_or(0, Vec::len);
        let mut best: Option<(usize, u8, BucketKey)> = None;
        for simple in &compound.0 {
            let candidate = match simple {
                Simple::Class(atom, _) => (len(&self.classes, *atom), 0u8, BucketKey::Class(*atom)),
                Simple::Attr(attr) => (len(&self.attrs, attr.name.lower), 1, BucketKey::Attr(attr.name.lower, attr.name.original)),
                Simple::Type(_, name) => (len(&self.tags, name.lower), 2, BucketKey::Tag(name.lower, name.original)),
                _ => continue,
            };
            if best.is_none_or(|b| (candidate.0, candidate.1) < (b.0, b.1)) {
                best = Some(candidate);
            }
        }
        best.map(|b| b.2)
    }

    fn weak_key(compound: &Compound) -> Option<BucketKey> {
        if compound.0.iter().any(|s| matches!(s, Simple::Structural(Structural::Root))) {
            return Some(BucketKey::Root);
        }
        if let Some(atom) = compound.0.iter().find_map(|s| match s {
            Simple::Universal(NsMatch::Url { atom, .. }) => Some(*atom),
            _ => None,
        }) {
            return Some(BucketKey::Namespace(atom));
        }
        compound.0.iter().find_map(|s| match s {
            Simple::State(_, bits) if *bits != crate::tree::State::default() => Some(BucketKey::State(*bits)),
            _ => None,
        })
    }

    fn keys(&self, compound: &Compound, depth: u8, out: &mut Vec<BucketKey>) -> bool {
        if let Some(key) = self.strong_key(compound) {
            out.push(key);
            return true;
        }
        if depth < limits::SELECTOR_NESTING {
            for simple in &compound.0 {
                let (Simple::Is(list) | Simple::Where(list)) = simple else { continue };
                let mark = out.len();
                let all = !list.0.is_empty()
                    && list.0.iter().all(|c| c.relative.is_none() && c.compounds.first().is_some_and(|first| self.keys(first, depth + 1, out)));
                if all {
                    return true;
                }
                out.truncate(mark);
            }
        }
        match Buckets::weak_key(compound) {
            Some(key) => {
                out.push(key);
                true
            }
            None => false,
        }
    }

    fn add_plain(&mut self, slot: Slot) {
        self.len += 1;
        self.universal.push(slot);
    }

    fn add(&mut self, complex: &Complex, slot: Slot) {
        self.len += 1;
        let mut keys = Vec::new();
        if !complex.compounds.first().is_some_and(|rightmost| self.keys(rightmost, 0, &mut keys)) {
            self.universal.push(slot);
            return;
        }
        let push_two = |map: &mut FastMap<Atom, Vec<Slot>>, a: Atom, b: Atom| {
            map.entry(a).or_default().push(slot);
            if a != b {
                map.entry(b).or_default().push(slot);
            }
        };
        for key in keys {
            match key {
                BucketKey::Id(atom) => self.ids.entry(atom).or_default().push(slot),
                BucketKey::Class(atom) => self.classes.entry(atom).or_default().push(slot),
                BucketKey::Attr(lower, original) => push_two(&mut self.attrs, lower, original),
                BucketKey::Tag(lower, original) => push_two(&mut self.tags, lower, original),
                BucketKey::Root => self.root.push(slot),
                BucketKey::Namespace(atom) => self.namespaces.entry(atom).or_default().push(slot),
                BucketKey::State(bits) => match self.states.iter_mut().find(|(s, _)| *s == bits) {
                    Some((_, list)) => list.push(slot),
                    None => self.states.push((bits, vec![slot])),
                },
            }
        }
    }
}

struct Walked {
    properties: Vec<(Name, Arc<Registration>)>,
    keyframes: Vec<KeyframesOfTree>,
    position_tries: Vec<PositionTryRule>,
    counter_styles: Vec<CounterStyleRule>,
    functions: Vec<Arc<Function>>,
    font_rules: Vec<FontRule>,
    root: u32,
    skipped_imports: usize,
    unshareable: bool,
    media: Vec<Arc<MediaList>>,
}

type EmitAt<'e> = dyn FnMut(&StyleRule, u32, RuleContext<'_>, &RuleAt, u64) + 'e;

fn walk_origin(device: Option<&Device>, sheets: &[(&Stylesheet, RuleAt)], emit: &mut EmitAt<'_>) -> Walked {
    let mut walk = Walk::new(device, true);
    let mut skipped_imports = 0;
    for (sheet, at) in sheets {
        walk.tree = at.tree;
        walk.rules(&sheet.rules, 0, &mut |_, _, _, _| {}, &mut skipped_imports);
    }
    walk.layer_of_node = walk.layers.ranks();
    let mut properties = std::mem::take(&mut walk.properties);
    properties.sort_by_key(|(_, _, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    let mut keyframes = std::mem::take(&mut walk.keyframes);
    keyframes.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    let mut position_tries = std::mem::take(&mut walk.position_tries);
    position_tries.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    let mut counter_styles = std::mem::take(&mut walk.counter_styles);
    counter_styles.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    let mut functions = std::mem::take(&mut walk.functions);
    functions.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    let mut font_rules = std::mem::take(&mut walk.font_rules);
    font_rules.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
    walk.registering = false;
    walk.layers.anonymous = 0;
    walk.next_bit = 0;
    let root = walk.layer_of_node.first().copied().unwrap_or(0);
    for (sheet, at) in sheets {
        walk.rules(&sheet.rules, 0, &mut |rule, layer, context, requires| emit(rule, layer, context, at, requires), &mut 0);
    }
    Walked {
        properties: properties.into_iter().map(|(name, registration, _)| (name, registration)).collect(),
        keyframes: keyframes.into_iter().map(|(rule, _)| rule).collect(),
        position_tries: position_tries.into_iter().map(|(rule, _)| rule).collect(),
        counter_styles: counter_styles.into_iter().map(|(rule, _)| rule).collect(),
        functions: functions.into_iter().map(|(function, _)| function).collect(),
        font_rules: font_rules.into_iter().map(|(rule, _)| rule).collect(),
        root,
        skipped_imports,
        unshareable: walk.unshareable,
        media: walk.media,
    }
}

impl SharedRules {
    pub(crate) fn build(sheets: &[&Stylesheet]) -> Option<SharedRules> {
        let (normal, important) = levels(Origin::UserAgent);
        let sheets: Vec<(&Stylesheet, RuleAt)> = (1u64..)
            .zip(sheets)
            .map(|(id, sheet)| (*sheet, RuleAt { sheet: SheetId(id), base: None, owner: None, tree: None, normal, important, captions: false }))
            .collect();
        let mut rules = Rules::default();
        let mut requires = Vec::new();
        let mut order = 0u32;
        let walked = walk_origin(None, &sheets, &mut |rule, layer, context, at, needs| {
            if rules.entries.len() >= limits::RULES || rule.block.is_empty() {
                return;
            }
            rules.add_rule(rule, layer, context, at, (0, order));
            requires.resize(rules.entries.len(), needs);
            order = order.saturating_add(1);
        });
        if walked.unshareable || walked.skipped_imports > 0 {
            return None;
        }
        Some(SharedRules {
            conditional: requires.iter().any(|needs| *needs != 0),
            rules,
            requires,
            media: walked.media,
            sheets: sheets.len(),
            registry: walked.properties,
            keyframes: walked.keyframes,
            order,
        })
    }
}

impl<'a> Walk<'a> {
    fn new(device: Option<&'a Device>, registering: bool) -> Walk<'a> {
        Walk {
            device,
            requires: 0,
            next_bit: 0,
            media: Vec::new(),
            unshareable: false,
            layers: LayerTree::new(),
            registering,
            layer_of_node: Vec::new(),
            properties: Vec::new(),
            keyframes: Vec::new(),
            position_tries: Vec::new(),
            counter_styles: Vec::new(),
            functions: Vec::new(),
            font_rules: Vec::new(),
            tree: None,
            conditions: None,
            containers: None,
            starting: false,
            base: None,
            imports: 0,
            depth: 0,
        }
    }
}

impl Walk<'_> {
    fn within(&mut self, condition: impl FnOnce() -> Condition, rules: &[Rule], layer: usize, emit: &mut Emit, skipped_imports: &mut usize) {
        if self.registering {
            self.rules(rules, layer, emit, skipped_imports);
            return;
        }
        let outer = self.conditions.take();
        self.conditions = Some(Arc::new(Conditions { condition: condition(), outer: outer.clone() }));
        self.rules(rules, layer, emit, skipped_imports);
        self.conditions = outer;
    }

    fn within_then(&mut self, condition: Condition, emit: &mut Emit, skipped_imports: &mut usize, inner: &mut dyn FnMut(&mut Self, &mut Emit, &mut usize)) {
        if self.registering {
            inner(self, emit, skipped_imports);
            return;
        }
        let outer = self.conditions.take();
        self.conditions = Some(Arc::new(Conditions { condition, outer: outer.clone() }));
        inner(self, emit, skipped_imports);
        self.conditions = outer;
    }

    fn rules(&mut self, rules: &[Rule], layer: usize, emit: &mut Emit, skipped_imports: &mut usize) {
        if self.depth > usize::from(limits::PARSE_NESTING) {
            return;
        }
        self.depth += 1;
        self.rules_at(rules, layer, emit, skipped_imports);
        self.depth -= 1;
    }

    fn rules_at(&mut self, rules: &[Rule], layer: usize, emit: &mut Emit, skipped_imports: &mut usize) {
        for rule in rules {
            match rule {
                Rule::Style(s) => {
                    if !self.registering {
                        let rank = self.layer_of_node.get(layer).copied().unwrap_or(0);
                        let context =
                            RuleContext { conditions: &self.conditions, containers: &self.containers, base: self.base.as_ref(), starting: self.starting };
                        emit(s, rank, context, self.requires);
                    }
                    self.rules(&s.nested, layer, emit, skipped_imports);
                }
                Rule::Media { media, rules } => match self.device {
                    Some(device) => {
                        if media.matches(device) {
                            self.within(|| Condition::Media(media.clone()), rules, layer, emit, skipped_imports);
                        }
                    }
                    None => {
                        let Some(bit) = 1u64.checked_shl(self.next_bit) else {
                            self.unshareable = true;
                            continue;
                        };
                        self.next_bit += 1;
                        if !self.registering {
                            self.media.push(media.clone());
                        }
                        let outer = self.requires;
                        self.requires |= bit;
                        self.within(|| Condition::Media(media.clone()), rules, layer, emit, skipped_imports);
                        self.requires = outer;
                    }
                },
                Rule::Supports { enabled, text, rules } => {
                    if *enabled {
                        self.within(|| Condition::Supports(text.clone()), rules, layer, emit, skipped_imports);
                    }
                }
                Rule::Scope { rules, .. } => self.within(|| Condition::Scope, rules, layer, emit, skipped_imports),
                Rule::Container { rule, rules } => {
                    let outer = self.containers.take();
                    self.containers = Some(Arc::new(ContainerChain { rule: rule.clone(), outer: outer.clone() }));
                    self.within(|| Condition::Container(rule.clone()), rules, layer, emit, skipped_imports);
                    self.containers = outer;
                }
                Rule::LayerBlock { name, rules } => {
                    self.unshareable |= self.requires != 0;
                    let node = match name {
                        Some(n) => self.layers.path(layer, n),
                        None => self.layers.anonymous(layer),
                    };
                    self.within(|| Condition::Layer(name.as_ref().map(|n| n.join("."))), rules, node, emit, skipped_imports);
                }
                Rule::LayerStatement(names) => {
                    self.unshareable |= self.requires != 0;
                    for n in names {
                        self.layers.path(layer, n);
                    }
                }
                Rule::Import(_) if self.device.is_none() => self.unshareable = true,
                Rule::Import(import) => match import.loaded() {
                    Some(loaded) if import.enabled() && self.imports < limits::IMPORT_DEPTH => {
                        if !self.device.is_some_and(|device| import.media.matches(device)) {
                            continue;
                        }
                        let base = match &loaded.url {
                            Some(url) => self.base.replace(url.clone()),
                            None => self.base.clone(),
                        };
                        self.imports += 1;
                        let rules = &loaded.sheet.rules;
                        let media = (!import.media.0.is_empty()).then(|| import.media.clone());
                        let supports = import.supports.as_ref().map(|(_, text)| Arc::<str>::from(&**text));
                        let mut inner = |walk: &mut Self, emit: &mut Emit, skipped: &mut usize| match &import.layer {
                            Some(name) => {
                                let node = match name {
                                    Some(n) => walk.layers.path(layer, n),
                                    None => walk.layers.anonymous(layer),
                                };
                                walk.within(|| Condition::Layer(name.as_ref().map(|n| n.join("."))), rules, node, emit, skipped);
                            }
                            None => walk.rules(rules, layer, emit, skipped),
                        };
                        match (media, supports) {
                            (Some(media), Some(text)) => self.within_then(Condition::Media(media), emit, skipped_imports, &mut |walk, emit, skipped| {
                                walk.within_then(Condition::Supports(text.clone()), emit, skipped, &mut inner)
                            }),
                            (Some(media), None) => self.within_then(Condition::Media(media), emit, skipped_imports, &mut inner),
                            (None, Some(text)) => self.within_then(Condition::Supports(text), emit, skipped_imports, &mut inner),
                            (None, None) => inner(self, emit, skipped_imports),
                        }
                        self.imports -= 1;
                        self.base = base;
                    }
                    _ => {
                        if self.registering && import.enabled() {
                            *skipped_imports += 1;
                        }
                    }
                },
                Rule::Property { name, registration, .. } => {
                    self.unshareable |= self.requires != 0;
                    if self.registering && self.properties.len() < limits::REGISTRATIONS {
                        self.properties.push((name.clone(), registration.clone(), layer));
                    }
                }
                Rule::Keyframes(rule) => {
                    self.unshareable |= self.requires != 0;
                    if self.registering && self.keyframes.len() < limits::RULES {
                        self.keyframes.push(((self.tree, rule.clone()), layer));
                    }
                }
                Rule::StartingStyle { rules } => {
                    let outer = std::mem::replace(&mut self.starting, true);
                    self.rules(rules, layer, emit, skipped_imports);
                    self.starting = outer;
                }
                Rule::Function { signature, rules } => {
                    self.unshareable = true;
                    if self.registering
                        && self.functions.len() < limits::RULES
                        && let Some(device) = self.device
                    {
                        self.functions.push((Arc::new(Function::new(signature, rules, self.tree, device)), layer));
                    }
                }
                Rule::FunctionDeclarations(_) => {}
                Rule::PositionTry { name, block } => {
                    self.unshareable |= self.requires != 0;
                    if self.registering && self.position_tries.len() < limits::RULES {
                        self.position_tries.push((PositionTryRule { name: name.clone(), block: block.clone() }, layer));
                    }
                }
                Rule::Other(other) if other.kind == crate::stylesheets::OtherKind::CounterStyle => {
                    self.unshareable |= self.requires != 0;
                    if self.registering
                        && self.counter_styles.len() < limits::RULES
                        && let Some(device) = self.device
                        && let Some(rule) = crate::counters::CounterRule::of(&other.descriptors, &crate::style::root_context(device))
                    {
                        let style = CounterStyleRule { tree: self.tree, name: crate::counters::style_name(&other.prelude), rule: Arc::new(rule) };
                        self.counter_styles.push((style, layer));
                    }
                }
                Rule::Other(other) if matches!(other.kind, OtherKind::FontFeatureValues | OtherKind::FontPaletteValues) => {
                    self.unshareable |= self.requires != 0;
                    if self.registering
                        && self.font_rules.len() < limits::RULES
                        && let Some(device) = self.device
                        && let Some(rule) = FontRule::of(other, &crate::style::root_context(device))
                    {
                        self.font_rules.push((rule, layer));
                    }
                }
                Rule::Namespace { .. } | Rule::FontFace(_) | Rule::Margin { .. } | Rule::Other(_) => {}
            }
        }
    }
}
