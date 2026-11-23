use std::sync::Arc;

use crate::atom::{Atom, Atoms};
use crate::engine::Host;
use crate::hash::{FastMap, FastSet};
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::registry::{RegisterError, Registration, Registry};
use crate::properties::{DeclarationBlock, LonghandId};
use crate::selectors::{AncestorAttrs, DepSubject, HasDeps, NsMatch, Structural};
use crate::selectors::{
    Change, Combinator, Complex, Compound, Ctx, Deps, Nest, NthCache, Pseudo, ROLE_OWN, ROLE_SIBLINGS, ROLE_SUBTREE, Scope, SelectorList, Simple, complex_css,
    matches_one, matches_pseudo, matches_scoped, start_element,
};
use crate::source::{AppliedSource, RuleCondition, RuleSource};
use crate::stylesheets::container::ContainerChain;
use crate::stylesheets::keyframes::KeyframesRule;
use crate::stylesheets::{LayerName, MediaList, Origin, Rule, StyleRule, Stylesheet};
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

pub(crate) struct Sheet {
    pub id: SheetId,
    pub origin: Origin,
    pub sheet: Stylesheet,
    pub media: MediaList,
    pub disabled: bool,
    pub bytes: usize,
    pub base: Option<Arc<url::Url>>,
    pub owner: Option<NodeId>,
}

pub(crate) const LEVEL_UA_NORMAL: u8 = 0;
pub(crate) const LEVEL_USER_NORMAL: u8 = 1;
pub(crate) const LEVEL_HINTS: u8 = 2;
pub(crate) const LEVEL_AUTHOR_NORMAL: u8 = 3;
pub(crate) const LEVEL_INLINE_NORMAL: u8 = 4;
pub(crate) const LEVEL_ANIMATION: u8 = 5;
pub(crate) const LEVEL_AUTHOR_IMPORTANT: u8 = 6;
pub(crate) const LEVEL_INLINE_IMPORTANT: u8 = 7;
pub(crate) const LEVEL_USER_IMPORTANT: u8 = 8;
pub(crate) const LEVEL_UA_IMPORTANT: u8 = 9;

pub(crate) fn origin_of(level: u8) -> Origin {
    match level {
        LEVEL_UA_NORMAL | LEVEL_UA_IMPORTANT => Origin::UserAgent,
        LEVEL_USER_NORMAL | LEVEL_USER_IMPORTANT => Origin::User,
        _ => Origin::Author,
    }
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
    revalidate: u8,
}

const REVALIDATE_ALWAYS: u8 = 1;
const REVALIDATE_FOR_COUSINS: u8 = 1 << 1;

fn applied(entry: &IndexEntry, id: u32, proximity: u32, important: bool) -> Applied {
    let priority = if important {
        Priority { level: entry.important, layer: u32::MAX - entry.layer, specificity: entry.specificity, proximity, order: entry.order }
    } else {
        Priority { level: entry.normal, layer: entry.layer, specificity: entry.specificity, proximity, order: entry.order }
    };
    Applied { priority, important, block: entry.block.clone(), base: entry.base.clone(), source: AppliedSource::rule(id) }
}

fn signature(e: &crate::tree::Element) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = crate::hash::FastHasher::default();
    (e.local, e.namespace, e.xml, e.dom_id, e.state.bits()).hash(&mut h);
    e.classes.hash(&mut h);
    e.attributes.hash(&mut h);
    h.finish()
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
struct Index {
    entries: Vec<IndexEntry>,
    wide: bool,
    siblings: bool,
    deps: Deps,
    contexts: Vec<(SheetId, Option<Arc<Conditions>>)>,
    registry: Registry,
    shared: Option<Arc<Registry>>,
    keyframes: crate::hash::FastMap<Box<str>, Arc<KeyframesRule>>,
    elements: Buckets,
    pseudo: [Buckets; Pseudo::COUNT],
    pseudo_content: [Buckets; Pseudo::COUNT],
    order: u32,
    author_root: u32,
    pending: Vec<(SheetId, usize)>,
}

struct RuleAt {
    sheet: SheetId,
    base: Option<Arc<url::Url>>,
    owner: Option<NodeId>,
    normal: u8,
    important: u8,
}

impl RuleAt {
    fn of(sheet: &Sheet) -> RuleAt {
        let (normal, important) = levels(sheet.origin);
        RuleAt { sheet: sheet.id, base: sheet.base.clone(), owner: sheet.owner, normal, important }
    }
}

fn appendable(rules: &[Rule], depth: usize) -> bool {
    depth <= usize::from(limits::PARSE_NESTING)
        && rules.iter().all(|rule| match rule {
            Rule::Style(style) => appendable(&style.nested, depth + 1),
            Rule::Media { rules, .. } | Rule::Supports { rules, .. } | Rule::Scope { rules, .. } | Rule::Container { rules, .. } => {
                appendable(rules, depth + 1)
            }
            Rule::StartingStyle { .. } | Rule::Namespace { .. } | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::Margin { .. } | Rule::Other(_) => true,
            Rule::LayerBlock { .. } | Rule::LayerStatement(_) | Rule::Import(_) | Rule::Property { .. } | Rule::Keyframes(_) => false,
        })
}

impl Index {
    fn add_rule(&mut self, rule: &StyleRule, layer: u32, (conditions, containers, base): RuleContext<'_>, at: &RuleAt) {
        if self.entries.len() >= limits::RULES {
            return;
        }
        let (selectors, block) = (&rule.selectors, &rule.block);
        if block.is_empty() {
            return;
        }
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
        for (i, complex) in selectors.0.iter().enumerate() {
            if complex.has_pseudo_element && complex.pseudo.is_none() {
                continue;
            }
            let s = complex.specificity;
            let entry = IndexEntry {
                ancestors: ancestor_keys(complex),
                selectors: selectors.clone(),
                complex: i,
                specificity: (u64::from(s.ids) << 32) | (u64::from(s.classes) << 16) | u64::from(s.types),
                normal: at.normal,
                important: at.important,
                layer,
                order: self.order,
                block: block.clone(),
                base: base.cloned().or_else(|| at.base.clone()),
                nest: rule.nest.clone(),
                scope: rule.scope.clone(),
                containers: containers.clone(),
                owner: at.owner,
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
            };
            let id = self.entries.len() as u32;
            let slot = Slot { id, revalidate: entry.revalidate, ancestors: entry.ancestors };
            self.entries.push(entry);
            self.contexts.push((at.sheet, conditions.clone()));
            match complex.pseudo {
                Some(pseudo) => {
                    if let Some(buckets) = self.pseudo.get_mut(pseudo.index()) {
                        buckets.add(complex, slot);
                    }
                    if block.longhands().contains(LonghandId::Content)
                        && let Some(buckets) = self.pseudo_content.get_mut(pseudo.index())
                    {
                        buckets.add(complex, slot);
                    }
                }
                None => self.elements.add(complex, slot),
            }
        }
        self.order = self.order.saturating_add(1);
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct Priority {
    pub level: u8,
    pub layer: u32,
    pub specificity: u64,
    pub proximity: u32,
    pub order: u32,
}

#[derive(Clone)]
pub(crate) struct Applied {
    pub priority: Priority,
    pub important: bool,
    pub block: Arc<DeclarationBlock>,
    pub base: Option<Arc<url::Url>>,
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
    next_id: u64,
    index: Option<Box<Index>>,
    registered: Registry,
    pub skipped_imports: usize,
    filters: Option<FastMap<NodeId, Option<AncestorFilter>>>,
    pub shortcuts: bool,
    pub has_anchors: Vec<(NodeId, u8, usize)>,
    pub child_flags: Vec<(NodeId, u8)>,
    pub queried_containers: Vec<(NodeId, Option<(f32, f32)>)>,
    sharing: Option<Sharing>,
    marks: Marks,
    last_registry: Option<Arc<Registry>>,
    generation: u64,
}

impl Default for Stylist {
    fn default() -> Self {
        Stylist {
            sheets: Vec::new(),
            next_id: 1,
            index: None,
            registered: Registry::new(),
            skipped_imports: 0,
            filters: None,
            shortcuts: true,
            has_anchors: Vec::new(),
            queried_containers: Vec::new(),
            child_flags: Vec::new(),
            sharing: None,
            marks: Marks::default(),
            last_registry: None,
            generation: 0,
        }
    }
}

type RuleContext<'a> = (&'a Option<Arc<Conditions>>, &'a Option<Arc<ContainerChain>>, Option<&'a Arc<url::Url>>);

type Emit<'e> = dyn FnMut(&StyleRule, u32, &Option<Arc<Conditions>>, &Option<Arc<ContainerChain>>, Option<&Arc<url::Url>>) + 'e;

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
    device: &'a Device,
    layers: LayerTree,
    registering: bool,
    layer_of_node: Vec<u32>,
    properties: Vec<(Name, Arc<Registration>, usize)>,
    keyframes: Vec<(Arc<KeyframesRule>, usize)>,
    conditions: Option<Arc<Conditions>>,
    containers: Option<Arc<ContainerChain>>,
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

    pub fn add(&mut self, sheet: Stylesheet, origin: Origin, media: MediaList, bytes: usize, before: Option<SheetId>) -> Option<SheetId> {
        if !self.fits(bytes, None) {
            return None;
        }
        let id = SheetId(self.next_id);
        self.next_id += 1;
        let entry = Sheet { id, origin, sheet, media, disabled: false, bytes, base: None, owner: None };
        match before.and_then(|b| self.sheets.iter().position(|s| s.id == b)) {
            Some(i) => self.sheets.insert(i, entry),
            None => self.sheets.push(entry),
        }
        self.index_appended(id, 0);
        Some(id)
    }

    pub fn remove(&mut self, id: SheetId) -> bool {
        let before = self.sheets.len();
        self.sheets.retain(|s| s.id != id);
        self.index = None;
        before != self.sheets.len()
    }

    pub fn replace(&mut self, id: SheetId, sheet: Stylesheet, bytes: usize) -> bool {
        if !self.fits(bytes, Some(id)) {
            return false;
        }
        match self.sheets.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.sheet = sheet;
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

    pub fn keyframes(&mut self, device: &Device, name: &str) -> Option<Arc<KeyframesRule>> {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.keyframes.get(name).cloned())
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
        self.index = None;
        true
    }

    pub fn set_owner(&mut self, id: SheetId, owner: Option<NodeId>) -> bool {
        let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) else { return false };
        if sheet.owner != owner {
            sheet.owner = owner;
            self.index = None;
        }
        true
    }

    pub fn sheet_origin(&self, id: SheetId) -> Option<Origin> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.origin)
    }

    pub fn splice(&mut self, id: SheetId, mut new: Stylesheet, bytes: usize) -> Spliced {
        let Some(s) = self.sheets.iter_mut().find(|s| s.id == id) else { return Spliced::Missing };
        let old = &mut s.sheet;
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
        targets.add_rules(&sheet.sheet.rules, 0).then_some(targets)
    }

    pub fn sheet(&self, id: SheetId) -> Option<&Stylesheet> {
        self.sheets.iter().find(|s| s.id == id).map(|s| &s.sheet)
    }

    pub fn invalidate(&mut self) {
        self.index = None;
    }

    pub fn sheet_mut(&mut self, id: SheetId) -> Option<&mut Stylesheet> {
        self.sheets.iter_mut().find(|s| s.id == id).map(|s| &mut s.sheet)
    }

    pub fn sheet_base(&self, id: SheetId) -> Option<Option<Arc<url::Url>>> {
        self.sheets.iter().find(|s| s.id == id).map(|s| s.base.clone())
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
        for s in &self.sheets {
            namespace_atoms(&s.sheet.namespaces, out);
            walk(&s.sheet.rules, out, 0);
        }
    }

    fn ensure_index(&mut self, device: &Device) {
        let Stylist { index, sheets, .. } = self;
        if let Some(index) = index {
            for (id, from) in std::mem::take(&mut index.pending) {
                let Some(sheet) = sheets.iter().find(|s| s.id == id && !s.disabled && s.media.matches(device)) else { continue };
                let mut walk = Walk {
                    device,
                    layers: LayerTree::new(),
                    registering: false,
                    layer_of_node: vec![index.author_root],
                    properties: Vec::new(),
                    keyframes: Vec::new(),
                    conditions: None,
                    containers: None,
                    base: None,
                    imports: 0,
                    depth: 0,
                };
                let at = RuleAt::of(sheet);
                let rules = sheet.sheet.rules.get(from..).unwrap_or_default();
                walk.rules(rules, 0, &mut |rule, layer, conditions, containers, base| index.add_rule(rule, layer, (conditions, containers, base), &at), &mut 0);
            }
            return;
        }
        let mut index = Index::default();
        let mut skipped_imports = 0;
        for origin in [Origin::UserAgent, Origin::User, Origin::Author] {
            let active: Vec<&Sheet> = self.sheets.iter().filter(|s| s.origin == origin && !s.disabled && s.media.matches(device)).collect();
            let mut walk = Walk {
                device,
                layers: LayerTree::new(),
                registering: true,
                layer_of_node: Vec::new(),
                properties: Vec::new(),
                keyframes: Vec::new(),
                conditions: None,
                containers: None,
                base: None,
                imports: 0,
                depth: 0,
            };
            for sheet in &active {
                walk.rules(&sheet.sheet.rules, 0, &mut |_, _, _, _, _| {}, &mut skipped_imports);
            }
            walk.layer_of_node = walk.layers.ranks();
            let mut properties = std::mem::take(&mut walk.properties);
            properties.sort_by_key(|(_, _, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
            for (name, registration, _) in properties {
                index.registry.insert(name, registration);
            }
            let mut keyframes = std::mem::take(&mut walk.keyframes);
            keyframes.sort_by_key(|(_, layer)| walk.layer_of_node.get(*layer).copied().unwrap_or(u32::MAX));
            for (rule, _) in keyframes {
                index.keyframes.insert(rule.name.clone(), rule);
            }
            walk.registering = false;
            walk.layers.anonymous = 0;
            if origin == Origin::Author {
                index.author_root = walk.layer_of_node.first().copied().unwrap_or(0);
            }
            for sheet in &active {
                let at = RuleAt::of(sheet);
                walk.rules(
                    &sheet.sheet.rules,
                    0,
                    &mut |rule, layer, conditions, containers, base| index.add_rule(rule, layer, (conditions, containers, base), &at),
                    &mut 0,
                );
            }
        }
        self.skipped_imports = skipped_imports;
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
        (self.generation, self.index.as_ref().map_or(0, |i| i.entries.len() as u32))
    }

    pub fn restore(&self, rules: &[(u32, bool, u32)], spare: usize) -> Option<Vec<Applied>> {
        let index = self.index.as_ref()?;
        let mut out = Vec::with_capacity(rules.len() + spare);
        for &(id, important, proximity) in rules {
            out.push(applied(index.entries.get(id as usize)?, id, proximity, important));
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
        let Stylist { index, filters, sharing, shortcuts, has_anchors, child_flags, marks, queried_containers, .. } = self;
        let shortcuts = *shortcuts;
        let Some(index) = index.as_ref() else { return Vec::new() };
        let from = match subject {
            Subject::Appended(_, from) => Some(from),
            _ => None,
        };
        let (node, pseudo) = match subject {
            Subject::Element(node) => (node, None),
            Subject::Pseudo(node, pseudo) => (node, Some(pseudo)),
            Subject::Appended(node, _) => (node, None),
        };
        let Some(e) = tree.get(node) else { return Vec::new() };
        let mut ctx = Ctx::new(tree, atoms, host, None, nth);
        ctx.recording = true;
        ctx.device = Some(device);
        start_element(&mut ctx);
        let mut filters = Filters { filter: None, memo: filters, shortcuts };
        let parent = e
            .parent
            .and_then(|p| tree.get(p))
            .and_then(|p| p.style.as_ref())
            .map(|style| Arc::as_ptr(style) as usize)
            .filter(|_| from.is_none() && pseudo.is_none() && e.dom_id.is_none() && sharing.is_some() && tree.document_element != Some(node));
        let signature = parent.map(|_| signature(e));
        if let (Some(parent), Some(signature), Some(sharing)) = (parent, &signature, sharing.as_ref())
            && let Some(list) = sharing.by_parent.get(&parent)
        {
            for candidate in list
                .iter()
                .filter(|c| c.signature == *signature && tree.get(c.node).is_some_and(|other| look_alike(other, e)) && same_ancestry(tree, c.node, node))
            {
                let cousin = tree.get(candidate.node).and_then(|c| c.parent) != e.parent;
                let same = candidate.revalidation.iter().filter(|(_, _, why)| cousin || why & REVALIDATE_ALWAYS != 0).all(|(id, expected, _)| {
                    index.entries.get(*id as usize).and_then(|entry| match_entry(entry, &mut ctx, &mut filters, tree, node, None)) == *expected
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
        let buckets = match pseudo {
            Some(pseudo) => index.pseudo.get(pseudo.index()),
            None => Some(&index.elements),
        };
        marks.begin(index.entries.len());
        let mut out = Vec::new();
        let mut revalidation = Vec::new();
        let mut visit = |list: &[Slot]| {
            let list = match from {
                Some(from) => list.get(list.partition_point(|slot| slot.id < from)..).unwrap_or_default(),
                None => list,
            };
            for slot in list {
                let id = slot.id;
                if from.is_some_and(|from| id < from) || !marks.first(id) {
                    continue;
                }
                if filters.rejects(&slot.ancestors, tree, node) {
                    if slot.revalidate != 0 && keep.is_some() {
                        revalidation.push((id, None, slot.revalidate));
                    }
                    continue;
                }
                let Some(entry) = index.entries.get(id as usize) else { continue };
                let matched = match_unfiltered(entry, &mut ctx, node, pseudo);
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
            if let Some(buckets) = buckets {
                buckets.each_list(e, tree.document_element == Some(node), &mut visit);
            }
        } else {
            let all: Vec<Slot> = (0..index.entries.len() as u32)
                .filter_map(|id| {
                    let entry = index.entries.get(id as usize)?;
                    let complex = entry.selectors.0.get(entry.complex)?;
                    (complex.pseudo == pseudo).then_some(Slot { id, revalidate: entry.revalidate, ancestors: entry.ancestors })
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
        let Stylist { index, filters, shortcuts, has_anchors, child_flags, marks, .. } = self;
        if !*shortcuts {
            return true;
        }
        let (Some(index), Some(e)) = (index.as_ref(), tree.get(node)) else { return true };
        let Some(buckets) = index.pseudo_content.get(pseudo.index()) else { return true };
        if buckets.len == 0 {
            return false;
        }
        let mut ctx = Ctx::new(tree, atoms, host, None, nth);
        ctx.recording = true;
        start_element(&mut ctx);
        let mut filters = Filters { filter: None, memo: filters, shortcuts: true };
        marks.begin(index.entries.len());
        let mut found = false;
        buckets.each_list(e, tree.document_element == Some(node), &mut |list: &[Slot]| {
            for slot in list {
                if found {
                    return;
                }
                if !marks.first(slot.id) || filters.rejects(&slot.ancestors, tree, node) {
                    continue;
                }
                let Some(entry) = index.entries.get(slot.id as usize) else { continue };
                found = match_unfiltered(entry, &mut ctx, node, Some(pseudo)).is_some();
            }
        });
        has_anchors.append(&mut ctx.anchors);
        child_flags.append(&mut ctx.child_flags);
        found || ctx.exhausted
    }

    pub fn rule_source(&self, id: u32, important: bool, value: String) -> Option<RuleSource> {
        let index = self.index.as_ref()?;
        let entry = index.entries.get(id as usize)?;
        let (sheet, conditions) = index.contexts.get(id as usize)?;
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
        self.index.as_ref().map_or(ROLE_OWN | ROLE_SUBTREE | ROLE_SIBLINGS, |i| i.deps.reach(change, ancestors, subject))
    }

    pub fn structure(&mut self, device: &Device) -> (bool, bool) {
        self.ensure_index(device);
        self.index.as_ref().map_or((true, true), |i| (i.deps.positional(), i.deps.uses_empty()))
    }

    pub fn has_info(&mut self, device: &Device) -> (bool, bool) {
        self.ensure_index(device);
        self.index.as_ref().map_or((true, true), |i| (i.deps.has_any(), i.deps.has_sibling()))
    }

    pub fn has_deps(&self, key: usize) -> Option<&HasDeps> {
        self.index.as_ref()?.deps.has_list(key)
    }

    pub fn has_list_live(&self, key: usize) -> bool {
        key != 0 && self.index.as_ref().is_some_and(|i| i.deps.has_list(key).is_some())
    }

    pub fn has_unlisted(&self) -> bool {
        self.index.as_ref().is_none_or(|i| i.deps.has_unlisted())
    }

    pub fn has_hit(&mut self, device: &Device, change: &Change, ancestors: &AncestorAttrs) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.deps.has_hit(change, ancestors))
    }

    pub fn sibling_reach(&mut self, device: &Device) -> Option<u32> {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.deps.sibling_reach())
    }

    pub fn looks_at_siblings(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.siblings)
    }

    pub fn reaches_outside_parent(&mut self, device: &Device) -> bool {
        self.ensure_index(device);
        self.index.as_ref().is_none_or(|i| i.wide)
    }

    pub fn begin_pass(&mut self) {
        self.filters = Some(FastMap::default());
        self.sharing = self.shortcuts.then(Sharing::default);
    }

    pub fn end_pass(&mut self) {
        self.filters = None;
        self.sharing = None;
    }

    pub fn has_pseudo_rules(&mut self, device: &Device, pseudo: Pseudo) -> bool {
        self.ensure_index(device);
        self.index.as_ref().and_then(|i| i.pseudo.get(pseudo.index())).is_some_and(|b| b.len > 0)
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
) -> Option<u32> {
    if filters.rejects(&entry.ancestors, tree, node) {
        return None;
    }
    match_unfiltered(entry, ctx, node, pseudo)
}

#[inline(always)]
fn match_unfiltered<'a, H: Host>(entry: &'a IndexEntry, ctx: &mut Ctx<'a, H>, node: NodeId, pseudo: Option<Pseudo>) -> Option<u32> {
    let complex = entry.selectors.0.get(entry.complex)?;
    ctx.nesting = entry.nest.as_deref();
    let proximity = match &entry.scope {
        Some(scope) => matches_scoped(ctx, scope, entry.owner, complex, node, pseudo).map(|distance| u32::MAX - distance),
        None => {
            let matched = match pseudo {
                Some(pseudo) => matches_pseudo(ctx, complex, node, pseudo),
                None => matches_one(ctx, complex, node),
            };
            matched.then_some(0)
        }
    }?;
    match &entry.containers {
        Some(chain) => crate::container::chain_holds(ctx, node, pseudo.is_some(), chain).then_some(proximity),
        None => Some(proximity),
    }
}

#[derive(Default)]
pub(crate) struct Targets {
    pub all: bool,
    unconfirmable: bool,
    lists: Vec<Arc<SelectorList>>,
    subjects: Vec<Box<[TargetKey]>>,
    ids: FastSet<Atom>,
    classes: FastSet<Atom>,
    attrs: FastSet<Atom>,
    tags: FastSet<Atom>,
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
            Rule::Media { rules, .. } | Rule::Supports { rules, .. } | Rule::Scope { rules, .. } | Rule::Container { rules, .. } => {
                self.add_rules(rules, depth + 1)
            }
            Rule::LayerBlock { .. } | Rule::LayerStatement(_) | Rule::Property { .. } | Rule::Keyframes(_) => false,
            Rule::Import(import) => import.loaded().is_none_or(|loaded| self.add_rules(&loaded.sheet.rules, depth + 1)),
            Rule::StartingStyle { .. } | Rule::Namespace { .. } | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::Margin { .. } | Rule::Other(_) => true,
        })
    }

    fn add_list(&mut self, list: &SelectorList) -> bool {
        for complex in &list.0 {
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
        !self.all && self.subjects.is_empty()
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
pub(crate) enum Subject {
    Element(NodeId),
    Pseudo(NodeId, Pseudo),
    Appended(NodeId, u32),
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
                        emit(s, rank, &self.conditions, &self.containers, self.base.as_ref());
                    }
                    self.rules(&s.nested, layer, emit, skipped_imports);
                }
                Rule::Media { media, rules } => {
                    if media.matches(self.device) {
                        self.within(|| Condition::Media(media.clone()), rules, layer, emit, skipped_imports);
                    }
                }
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
                    let node = match name {
                        Some(n) => self.layers.path(layer, n),
                        None => self.layers.anonymous(layer),
                    };
                    self.within(|| Condition::Layer(name.as_ref().map(|n| n.join("."))), rules, node, emit, skipped_imports);
                }
                Rule::LayerStatement(names) => {
                    for n in names {
                        self.layers.path(layer, n);
                    }
                }
                Rule::Import(import) => match import.loaded() {
                    Some(loaded) if import.enabled() && self.imports < limits::IMPORT_DEPTH => {
                        if !import.media.matches(self.device) {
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
                    if self.registering && self.properties.len() < limits::REGISTRATIONS {
                        self.properties.push((name.clone(), registration.clone(), layer));
                    }
                }
                Rule::Keyframes(rule) => {
                    if self.registering && self.keyframes.len() < limits::RULES {
                        self.keyframes.push((rule.clone(), layer));
                    }
                }
                Rule::StartingStyle { .. } | Rule::Namespace { .. } | Rule::FontFace(_) | Rule::PositionTry { .. } | Rule::Margin { .. } | Rule::Other(_) => {}
            }
        }
    }
}
