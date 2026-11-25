mod animate;
mod cssom;
mod running;

use running::Key;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::atom::{Atom, AtomBase, Atoms};
use crate::cascade::{Animated, Inputs, ParentBox, cascade};
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::keywords::Direction;
use crate::properties::registry::{RegisterError, Registration};
use crate::properties::{DeclarationBlock, LonghandSet, ParseMode, PropertyId};
use crate::selectors::{Change, Ctx, NthCache, ParseContext, Pseudo, ROLE_OWN, ROLE_SIBLINGS, ROLE_SUBTREE, SelectorList, matches_element, parse_list};
use crate::source::{SourceKind, Trace, ValueSource, Won};
use crate::style::ComputedStyle;
use crate::stylesheets::keyframes::KeyframesRule;
use crate::stylesheets::{MediaList, Origin, Stylesheet};
use crate::stylist::{KeyCounts, RuleSet, SharedRules, SheetId, Spliced, Stylist, Subject, Targets};
use crate::tree::{
    CHILD_ANCHORS, CHILD_EDGE_SELF, CHILD_EDGE_SUBTREE, CHILD_POSITION_SELF, CHILD_POSITION_SUBTREE, CHILD_SIBLING_USES, CHILD_SIBLINGS_SELF,
    CHILD_SIBLINGS_SUBTREE, Element, MatchTable, NodeId, PseudoStyles, RESTYLE_ANIMATIONS, RESTYLE_APPENDED, RESTYLE_DECLARATIONS, RESTYLE_DESCENDANTS,
    RESTYLE_SELF, RESTYLE_SUBTREE, State, Tree,
};
use crate::values::font::{FontFace, FontMetrics};
use crate::values::{Device, Display, Uses};

pub const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";
pub const MATHML_NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";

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
    fn font_metrics(&self, _face: &FontFace, _size: f32) -> Option<FontMetrics> {
        None
    }

    fn container_size(&self, _node: NodeId) -> Option<(f32, f32)> {
        None
    }
    fn document_element(&self) -> Option<NodeId>;
    fn elements(&self) -> Vec<NodeId>;
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>>;
    fn children(&self, node: NodeId) -> Vec<NodeId>;
    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str>;
    fn in_xml_document(&self, _node: NodeId) -> bool {
        false
    }
    fn auto_direction(&self, _node: NodeId) -> Option<Direction> {
        None
    }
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

pub struct Engine {
    now: f64,
    running: crate::hash::FastMap<Key, running::Running>,
    derived: crate::hash::FastMap<NodeId, LonghandSet>,
    before_change: crate::hash::FastMap<Key, Arc<ComputedStyle>>,
    events: VecDeque<crate::animation::AnimationEvent>,
    events_dropped: bool,
    atoms: Atoms,
    ancestor_names: crate::selectors::AncestorAttrs,
    matched: MatchTable,
    tree: Tree,
    selectors: SelectorCache,
    broken: bool,
    dirty: bool,
    pending: bool,
    pending_sheets: Vec<crate::stylist::Targets>,
    marked: Vec<NodeId>,
    marked_all: bool,
    cache: CascadeCache,
    stats: RestyleStats,
    device: Device,
    initial: Option<Arc<ComputedStyle>>,
    stylist: Stylist,
    nth_cache: NthCache,
    key_counts: Option<Arc<KeyCounts>>,
    base: Option<Arc<url::Url>>,
    random_seed: u64,
    containers: crate::hash::FastMap<NodeId, Option<(f32, f32)>>,
    changes: Vec<StyleChange>,
    changes_complete: bool,
    shared_sheets: Vec<Option<SheetId>>,
}

type StoredStyles = (Option<Arc<ComputedStyle>>, Option<Box<PseudoStyles>>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StyleChange {
    pub node: NodeId,
    pub pseudo: Option<Pseudo>,
    pub impact: crate::properties::Affects,
}

fn impact_of(old: Option<&Arc<ComputedStyle>>, new: Option<&Arc<ComputedStyle>>) -> Option<crate::properties::Affects> {
    use crate::properties::Affects;
    match (old, new) {
        (None, None) => None,
        (Some(o), Some(n)) if Arc::ptr_eq(o, n) || **o == **n => None,
        (Some(o), Some(n)) => {
            let affects = o.groups.max_affects(&n.groups);
            let laid_out_again = o.effective_zoom() != n.effective_zoom()
                || o.establishes_fixed_containing_block() != n.establishes_fixed_containing_block()
                || o.establishes_absolute_containing_block() != n.establishes_absolute_containing_block();
            let affects = if laid_out_again { affects.max(Affects::Layout) } else { affects };
            Some(if o.original_display != n.original_display { Affects::Rebuild } else { affects })
        }
        _ => Some(Affects::Rebuild),
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::with_atoms(Atoms::default())
    }
}

impl Engine {
    fn with_atoms(mut atoms: Atoms) -> Self {
        let device = Device::default();
        let ancestor_names = crate::selectors::AncestorAttrs {
            lang: Some(atoms.intern("lang")),
            dir: Some(atoms.intern("dir")),
            input_type: Some(atoms.intern("type")),
            heading_offset: Some(atoms.intern("headingoffset")),
            heading_reset: Some(atoms.intern("headingreset")),
        };
        Engine {
            now: 0.0,
            running: Default::default(),
            derived: Default::default(),
            before_change: Default::default(),
            events: VecDeque::new(),
            events_dropped: false,
            atoms,
            ancestor_names,
            matched: MatchTable::default(),
            tree: Tree::default(),
            selectors: SelectorCache::default(),
            broken: false,
            dirty: true,
            pending: false,
            pending_sheets: Vec::new(),
            marked: Vec::new(),
            marked_all: false,
            cache: CascadeCache::default(),
            stats: RestyleStats::default(),
            initial: None,
            device,
            stylist: Stylist::default(),
            nth_cache: NthCache::default(),
            key_counts: None,
            base: None,
            random_seed: crate::values::random::document_seed(),
            containers: Default::default(),
            changes: Vec::new(),
            changes_complete: true,
            shared_sheets: Vec::new(),
        }
    }
}

fn initial_style(device: &Device) -> Option<Arc<ComputedStyle>> {
    static CACHE: std::sync::Mutex<Vec<(Device, Arc<ComputedStyle>)>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, style)) = cache.iter().find(|(d, _)| d == device) {
        return Some(style.clone());
    }
    let Some(style) = ComputedStyle::initial(device).map(Arc::new) else {
        log::error!("acss: an initial value in the property table does not parse; no styles will be computed");
        return None;
    };
    if cache.len() >= limits::INITIAL_STYLES {
        cache.remove(0);
    }
    cache.push((*device, style.clone()));
    Some(style)
}

type ElementBlocks = (Option<Arc<DeclarationBlock>>, Option<Arc<DeclarationBlock>>);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SheetStats {
    pub style_rules: usize,
    pub declarations: usize,
    pub pseudo_element_selectors: usize,
    pub nested_style_rules: usize,
    pub ignored_at_rules: usize,
    pub invalid_rules: usize,
}

fn parse_mode(origin: Origin) -> ParseMode {
    match origin {
        Origin::UserAgent => ParseMode::UserAgent,
        Origin::User | Origin::Author => ParseMode::Author,
    }
}

fn effective_box(style: &ComputedStyle, parent: Option<ParentBox>) -> Option<ParentBox> {
    if *style.groups.display() == Display::Contents { parent.or(Some(ParentBox::of(style))) } else { Some(ParentBox::of(style)) }
}

fn own_box(style: &ComputedStyle, above: impl FnOnce() -> Option<ParentBox>) -> Option<ParentBox> {
    if *style.groups.display() == Display::Contents { above() } else { Some(ParentBox::of(style)) }
}

pub struct Shared {
    texts: Vec<Arc<str>>,
    prepared: Option<Prepared>,
}

struct Prepared {
    atoms: Arc<AtomBase>,
    sheets: Vec<Arc<Stylesheet>>,
    rules: Arc<SharedRules>,
}

impl Shared {
    pub fn new(ua_sheets: &[&str]) -> Arc<Shared> {
        let texts: Vec<Arc<str>> = ua_sheets.iter().map(|text| Arc::from(*text)).collect();
        let prepared = Prepared::of(&texts);
        if prepared.is_none() {
            log::warn!("acss: the user-agent style sheets cannot be shared between documents; each document parses and indexes them itself");
        }
        Arc::new(Shared { texts, prepared })
    }

    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    pub fn is_prepared(&self) -> bool {
        self.prepared.is_some()
    }
}

impl Prepared {
    fn of(texts: &[Arc<str>]) -> Option<Prepared> {
        let bytes = texts.iter().map(|text| text.len()).fold(0usize, usize::saturating_add);
        if texts.len() > limits::SHEETS || bytes > limits::SHEET_BYTES {
            return None;
        }
        let mut atoms = Atoms::default();
        let sheets: Vec<Arc<Stylesheet>> = texts.iter().map(|text| Arc::new(Stylesheet::parse(text, &mut atoms, ParseMode::UserAgent))).collect();
        let rules = SharedRules::build(&sheets.iter().map(|sheet| &**sheet).collect::<Vec<_>>())?;
        Some(Prepared { atoms: atoms.freeze()?, sheets, rules: Arc::new(rules) })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Eagerness {
    Stored,
    OnDemand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RestyleStats {
    pub full: u64,
    pub marked: u64,
    pub elements: u64,
    pub reused_matches: u64,
}

enum HasCause<'a> {
    Key(&'a Change<'a>),
    Nodes(NodeId),
    Text,
}

#[derive(PartialEq, Eq, Hash)]
struct CacheKey {
    parent: usize,
    root: usize,
    rules: Vec<(u32, bool, u32)>,
    pseudo: Option<usize>,
    parent_box: Option<ParentBox>,
    is_root: bool,
    html_table: bool,
    mathml: bool,
}

struct CacheEntry {
    _parent: Option<Arc<ComputedStyle>>,
    _root: Option<Arc<ComputedStyle>>,
    style: Arc<ComputedStyle>,
}

#[derive(Default)]
struct CascadeCache {
    on: bool,
    map: crate::hash::FastMap<CacheKey, CacheEntry>,
    parsed: std::cell::RefCell<crate::cascade::ParseCache>,
    parsed_for: Option<Device>,
}

impl CascadeCache {
    fn begin(&mut self, device: &Device) {
        self.map.clear();
        let parsed = self.parsed.get_mut();
        if self.parsed_for.as_ref() != Some(device) {
            parsed.clear();
            self.parsed_for = Some(*device);
        }
        #[cfg(test)]
        {
            parsed.stats = Default::default();
        }
        self.on = true;
    }

    fn end(&mut self) {
        self.map.clear();
        self.on = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SheetRules {
    Old,
    New,
}

fn container_changed(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    let container = |s: &ComputedStyle| s.groups.container_type().size.is_some() || !s.groups.container_name().0.is_empty();
    old.groups.container_type() != new.groups.container_type()
        || old.groups.container_name() != new.groups.container_name()
        || ((container(old) || container(new))
            && (old.axes != new.axes
                || old.font_size() != new.font_size()
                || old.groups.line_height() != new.groups.line_height()
                || old.groups.display() != new.groups.display()
                || old.effective_zoom() != new.effective_zoom()))
}

fn only_reset_values_differ(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    old.groups.display() == new.groups.display()
        && old.groups.justify_items() == new.groups.justify_items()
        && old.axes == new.axes
        && old.effective_zoom() == new.effective_zoom()
        && old.groups.same_inherited(&new.groups)
        && (Arc::ptr_eq(&old.custom, &new.custom) || old.custom == new.custom)
        && crate::style::same_shared(&old.custom_own, &new.custom_own)
        && crate::style::same_shared(&old.custom_taint, &new.custom_taint)
        && crate::style::same_shared(&old.registry, &new.registry)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Force {
    None,
    Animations,
    ParentReset,
    Cascade,
    Subtree,
}

#[derive(Clone, Copy)]
enum AnimationLayer<'a> {
    Declarations(&'a Arc<DeclarationBlock>),
    Computed(Animated<'a>),
    Both(&'a Arc<DeclarationBlock>, Animated<'a>),
}

#[derive(Clone, Copy)]
struct Around<'a> {
    parent: Option<&'a Arc<ComputedStyle>>,
    root: Option<&'a Arc<ComputedStyle>>,
    parent_box: Option<ParentBox>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_shared(shared: &Shared) -> Self {
        let Some(prepared) = &shared.prepared else {
            let mut engine = Self::default();
            engine.shared_sheets = shared.texts.iter().map(|text| engine.add_sheet(text, Origin::UserAgent, "", None)).collect();
            return engine;
        };
        let mut engine = Self::with_atoms(Atoms::with_base(prepared.atoms.clone()));
        engine.stylist.use_shared(prepared.rules.clone());
        engine.shared_sheets = (0..)
            .zip(prepared.sheets.iter().zip(&shared.texts))
            .map(|(position, (sheet, text))| engine.stylist.add_shared(sheet.clone(), position, text.len()))
            .collect();
        engine
    }

    pub fn shared_sheets(&self) -> &[Option<SheetId>] {
        &self.shared_sheets
    }

    #[cfg(test)]
    pub(crate) fn uses_shared_rules(&mut self) -> bool {
        self.stylist.indexes_with_shared_rules(&self.device)
    }

    #[cfg(test)]
    pub(crate) fn initial_style_for_tests(&self) -> Option<Arc<ComputedStyle>> {
        self.initial.clone()
    }

    pub fn set_device(&mut self, device: Device) -> bool {
        if device == self.device {
            return false;
        }
        let resized = Device { width: self.device.width, height: self.device.height, ..device } == self.device;
        let old = std::mem::replace(&mut self.device, device);
        let flips = if resized { self.stylist.media_flip_targets(&old, &self.device) } else { None };
        let Some(flipped) = flips else {
            self.initial = None;
            self.stylist.invalidate();
            self.dirty = true;
            return true;
        };
        let rules_changed = flipped.is_some();
        if let Some((off, on)) = flipped {
            self.stylist.invalidate();
            self.invalidate_targets(Some(off), SheetRules::Old);
            self.invalidate_targets(Some(on), SheetRules::New);
        }
        self.mark_viewport_users();
        rules_changed
    }

    fn mark_viewport_users(&mut self) {
        let sized = Uses::VIEWPORT.union(Uses::CONTAINER);
        let users: Vec<NodeId> = self
            .tree
            .iter()
            .filter(|e| e.in_document && e.style.iter().chain(e.pseudo_styles.iter().flat_map(|p| p.iter().flatten())).any(|s| s.uses.intersects(sized)))
            .map(|e| e.id)
            .collect();
        for node in users {
            self.mark(node, RESTYLE_DECLARATIONS);
        }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn add_sheet(&mut self, text: &str, origin: Origin, media: &str, before: Option<SheetId>) -> Option<SheetId> {
        if !self.stylist.fits(text.len(), None) {
            log::warn!("acss: a style sheet was refused: the document is at its sheet count or source size limit");
            return None;
        }
        let sheet = Stylesheet::parse(text, &mut self.atoms, parse_mode(origin));
        let id = self.stylist.add(sheet, origin, MediaList::parse_text(media), text.len(), before)?;
        self.invalidate_sheet(id, SheetRules::New);
        Some(id)
    }

    pub fn remove_sheet(&mut self, id: SheetId) -> bool {
        self.invalidate_sheet(id, SheetRules::Old);
        self.stylist.remove(id)
    }

    pub fn set_sheet_text(&mut self, id: SheetId, text: &str) -> bool {
        if !self.stylist.fits(text.len(), Some(id)) {
            log::warn!("acss: new style sheet text was refused: the document is at its source size limit");
            return false;
        }
        let Some(origin) = self.stylist.sheet_origin(id) else { return false };
        let sheet = Stylesheet::parse(text, &mut self.atoms, parse_mode(origin));
        match self.stylist.splice(id, sheet, text.len()) {
            Spliced::Diff { removed, added } => {
                let old = self.stylist.rules_targets(id, &self.device, RuleSet::These(&removed));
                self.invalidate_targets(old, SheetRules::Old);
                let new = self.stylist.rules_targets(id, &self.device, RuleSet::Range(added));
                self.invalidate_targets(new, SheetRules::New);
                true
            }
            Spliced::Whole(sheet) => {
                self.invalidate_sheet(id, SheetRules::Old);
                let replaced = self.stylist.replace(id, sheet, text.len());
                self.invalidate_sheet(id, SheetRules::New);
                replaced
            }
            Spliced::Missing => false,
        }
    }

    pub fn set_sheet_media(&mut self, id: SheetId, media: &str) -> bool {
        self.invalidate_sheet(id, SheetRules::Old);
        let set = self.stylist.set_media(id, MediaList::parse_text(media));
        self.invalidate_sheet(id, SheetRules::New);
        set
    }

    pub fn sheet_disabled(&self, id: SheetId) -> Option<bool> {
        self.stylist.disabled(id)
    }

    pub fn set_sheet_disabled(&mut self, id: SheetId, disabled: bool) -> bool {
        self.invalidate_sheet(id, SheetRules::Old);
        let set = self.stylist.set_disabled(id, disabled);
        self.invalidate_sheet(id, SheetRules::New);
        set
    }

    fn invalidate_sheet(&mut self, id: SheetId, rules: SheetRules) {
        if self.dirty {
            return;
        }
        let targets = self.stylist.sheet_targets(id, &self.device);
        self.invalidate_targets(targets, rules);
    }

    fn invalidate_targets(&mut self, targets: Option<Targets>, rules: SheetRules) {
        if self.dirty {
            return;
        }
        let Some(mut targets) = targets else {
            self.dirty = true;
            return;
        };
        if targets.is_empty() {
            return;
        }
        if rules == SheetRules::Old {
            if targets.all {
                if let Some(root) = self.tree.document_element {
                    self.mark(root, RESTYLE_SUBTREE);
                }
                return;
            }
            let counts = self.key_counts();
            targets.resolve(&counts);
            let hit: Vec<NodeId> = match counts.elements(&targets) {
                Some(nodes) => nodes,
                None => self.tree.iter().filter(|e| e.in_document && targets.matches(e)).map(|e| e.id).collect(),
            };
            for node in hit {
                self.mark(node, RESTYLE_SELF);
            }
            return;
        }
        if self.pending_sheets.len() >= limits::PENDING_SHEET_CHANGES {
            self.dirty = true;
            return;
        }
        self.pending_sheets.push(targets);
        self.pending = true;
    }

    fn apply_pending_sheets(&mut self, host: &impl Host) {
        let mut pending = std::mem::take(&mut self.pending_sheets);
        if pending.is_empty() || self.dirty {
            return;
        }
        let counts = self.key_counts();
        for targets in &mut pending {
            targets.resolve(&counts);
        }
        if pending.iter().any(|t| t.all && !t.confirmable()) {
            if let Some(root) = self.tree.document_element {
                self.mark(root, RESTYLE_SUBTREE);
            }
            return;
        }
        let mut nodes: Vec<NodeId> = Vec::new();
        let mut seen = crate::hash::FastMap::default();
        let mut whole = false;
        for targets in &pending {
            match counts.elements(targets) {
                Some(list) => {
                    for node in list {
                        if seen.insert(node, ()).is_none() {
                            nodes.push(node);
                        }
                    }
                }
                None => whole = true,
            }
        }
        if whole {
            nodes = self.tree.iter().filter(|e| e.in_document && pending.iter().any(|t| t.matches(e))).map(|e| e.id).collect();
        }
        let keyed = nodes.len();
        let selectors: usize = pending.iter().map(|t| t.selector_count()).sum();
        if keyed.saturating_mul(selectors) > limits::CONFIRM_WORK {
            if let Some(root) = self.tree.document_element {
                self.mark(root, RESTYLE_SUBTREE);
            }
            return;
        }
        self.nth_cache.clear();
        let mut hits = Vec::new();
        let anchors = {
            let mut ctx = Ctx::new(&self.tree, &self.atoms, host, None, &mut self.nth_cache);
            ctx.recording = true;
            for element in nodes.iter().filter_map(|n| self.tree.get(*n)) {
                crate::selectors::start_element(&mut ctx);
                if pending.iter().any(|t| t.matches(element) && t.confirms(&mut ctx, element.id)) {
                    hits.push(element.id);
                }
            }
            (std::mem::take(&mut ctx.anchors), std::mem::take(&mut ctx.child_flags))
        };
        self.record_has_anchors(&anchors.0);
        self.record_child_flags(&anchors.1);
        for node in hits {
            self.mark(node, RESTYLE_APPENDED);
        }
    }

    pub fn register_property(&mut self, name: &str, syntax: &str, inherits: bool, initial: Option<&str>) -> Result<(), RegisterError> {
        if !crate::properties::custom::is_custom_name(name) {
            return Err(RegisterError::Syntax);
        }
        let registration = Registration::new(syntax, inherits, initial)?;
        self.stylist.register(Name::new(name), registration)?;
        self.dirty = true;
        Ok(())
    }

    pub fn set_base_url(&mut self, url: Option<&str>) {
        let parsed = url.and_then(|u| url::Url::parse(u).ok()).map(Arc::new);
        if parsed != self.base {
            self.base = parsed;
            self.dirty = true;
        }
    }

    pub fn set_sheet_base_url(&mut self, id: SheetId, url: Option<&str>) -> bool {
        let parsed = url.and_then(|u| url::Url::parse(u).ok()).map(Arc::new);
        self.dirty = true;
        self.stylist.set_base(id, parsed)
    }

    pub fn set_sheet_scope_root(&mut self, id: SheetId, root: Option<NodeId>) -> bool {
        self.dirty = true;
        self.stylist.set_owner(id, root)
    }

    pub fn keyframes(&mut self, name: &str) -> Option<Arc<KeyframesRule>> {
        self.stylist.keyframes(&self.device, name)
    }

    pub fn sheet_stats(&self, id: SheetId) -> Option<SheetStats> {
        self.stylist.sheet(id).map(|s| SheetStats {
            style_rules: s.style_rule_count(),
            declarations: s.declaration_count(),
            pseudo_element_selectors: s.stats.pseudo_element_selectors,
            nested_style_rules: s.stats.nested_style_rules,
            ignored_at_rules: s.stats.ignored_at_rules,
            invalid_rules: s.stats.invalid_rules,
        })
    }

    pub fn sheet_imports(&self, id: SheetId) -> Vec<String> {
        self.stylist.sheet(id).map(Stylesheet::imports).unwrap_or_default()
    }

    pub fn supports(&mut self, condition: &str) -> bool {
        let atoms = &mut self.atoms;
        crate::stylesheets::supports::parse_condition_text(condition, &mut |text| crate::selectors::supports_selector(atoms, None, text)).unwrap_or(false)
    }

    pub fn supports_declaration(&self, name: &str, value: &str) -> bool {
        crate::cssom::css_supports_declaration(name, value)
    }

    pub fn media_matches(&self, query: &str) -> bool {
        MediaList::parse_text(query).matches(&self.device)
    }

    pub fn media_text(&self, query: &str) -> String {
        MediaList::parse_text(query).to_css()
    }

    pub fn set_inline_style(&mut self, node: NodeId, text: Option<&str>) -> Result<(), Error> {
        let block = text.map(|t| Arc::new(DeclarationBlock::parse(t)));
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.inline = block.filter(|b| !b.is_empty());
        self.mark(node, RESTYLE_DECLARATIONS);
        Ok(())
    }

    pub fn inline_style(&self, node: NodeId) -> Option<&DeclarationBlock> {
        self.tree.get(node).and_then(|e| e.inline.as_deref())
    }

    pub fn set_inline_property(&mut self, node: NodeId, name: &str, value: &str, priority: &str) -> Result<bool, Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let mut block = element.inline.as_deref().cloned().unwrap_or_default();
        let changed = block.set_property(name, value, priority);
        if changed {
            element.inline = if block.is_empty() { None } else { Some(Arc::new(block)) };
            self.mark(node, RESTYLE_DECLARATIONS);
        }
        Ok(changed)
    }

    pub fn remove_inline_property(&mut self, node: NodeId, name: &str) -> Result<String, Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let Some(current) = element.inline.as_deref() else { return Ok(String::new()) };
        let mut block = current.clone();
        let old = block.remove_property(name);
        if block.len() != current.len() {
            element.inline = if block.is_empty() { None } else { Some(Arc::new(block)) };
            self.mark(node, RESTYLE_DECLARATIONS);
        }
        Ok(old)
    }

    pub fn set_hints(&mut self, node: NodeId, declarations: Option<&str>) -> Result<(), Error> {
        let block = declarations.map(|t| Arc::new(DeclarationBlock::parse_in(t, ParseMode::UserAgent)));
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.hints = block.filter(|b| !b.is_empty());
        self.mark(node, RESTYLE_DECLARATIONS);
        Ok(())
    }

    pub fn set_presentation_attributes(&mut self, node: NodeId, attributes: &[(&str, &str)]) -> Result<(), Error> {
        let block = DeclarationBlock::presentation_attributes(attributes);
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.hints = (!block.is_empty()).then(|| Arc::new(block));
        self.mark(node, RESTYLE_DECLARATIONS);
        Ok(())
    }

    pub fn style(&self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        self.tree.get(node).and_then(|e| e.style.clone())
    }

    pub fn computed_value(&mut self, host: &impl Host, node: NodeId, name: &str) -> Option<String> {
        if let Some(style) = self.tree.get(node).and_then(|e| e.style.clone()) {
            return style.value(name);
        }
        self.style_of_undisplayed(host, node)?.value(name)
    }

    pub fn style_of_undisplayed(&mut self, host: &impl Host, node: NodeId) -> Option<Arc<ComputedStyle>> {
        self.nth_cache.clear();
        let element = self.tree.get(node)?;
        if !element.in_document {
            return None;
        }
        if let Some(style) = &element.style {
            return Some(style.clone());
        }
        let mut chain = vec![node];
        let mut cursor = element.parent;
        let mut base: Option<Arc<ComputedStyle>> = None;
        while let Some(current) = cursor {
            let e = self.tree.get(current)?;
            if let Some(style) = &e.style {
                base = Some(style.clone());
                break;
            }
            chain.push(current);
            cursor = e.parent;
        }
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let mut parent = base;
        let mut parent_box = parent.as_ref().map(|p| ParentBox::of(p));
        while let Some(current) = chain.pop() {
            let style = self.compute(host, current, Around { parent: parent.as_ref(), root: root.as_ref(), parent_box }, None, None)?;
            parent_box = effective_box(&style, parent_box);
            parent = Some(style);
        }
        parent
    }

    fn record_child_flags(&mut self, flags: &[(NodeId, u8)]) {
        for &(parent, flag) in flags {
            if let Some(e) = self.tree.get_mut(parent) {
                e.child_flags |= flag;
            }
        }
    }

    fn record_has_anchors(&mut self, anchors: &[(NodeId, u8, usize)]) {
        for &(anchor, role, key) in anchors {
            let stylist = &self.stylist;
            let parent = self.tree.get(anchor).and_then(|e| e.parent);
            if let Some(p) = parent.and_then(|p| self.tree.get_mut(p)) {
                p.child_flags |= CHILD_ANCHORS;
            }
            let Some(e) = self.tree.get_mut(anchor) else { continue };
            let lists = &mut e.has_anchor;
            if let Some(entry) = lists.iter_mut().find(|(k, _)| *k == key) {
                entry.1 |= role;
                continue;
            }
            if lists.len() >= limits::HAS_ANCHOR_LISTS && !stylist.has_unlisted() {
                lists.retain(|(k, _)| stylist.has_list_live(*k));
            }
            if lists.len() < limits::HAS_ANCHOR_LISTS {
                lists.push((key, role));
            } else {
                let all = lists.iter().fold(role, |acc, (_, r)| acc | r);
                lists.clear();
                lists.push((0, all));
            }
        }
    }

    fn collect_element(&mut self, host: &impl Host, node: NodeId, reuse: bool) -> Vec<crate::stylist::Applied> {
        let reused = if reuse {
            let (generation, watermark) = self.stylist.matched_at(&self.device);
            let stylist = &self.stylist;
            self.matched
                .get(node)
                .filter(|m| m.generation == generation && m.watermark <= watermark)
                .and_then(|m| stylist.restore(&m.rules, 8).map(|old| (old, m.watermark)))
        } else {
            None
        };
        let applied = match reused {
            Some((mut old, from)) => {
                self.stats.reused_matches += 1;
                old.extend(self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, Subject::Appended(node, from)));
                #[cfg(test)]
                {
                    let full = self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, Subject::Element(node));
                    let ids = |list: &[crate::stylist::Applied]| list.iter().map(|a| (a.source.raw(), a.important, a.priority)).collect::<Vec<_>>();
                    assert_eq!(ids(&old), ids(&full), "reused match list differs from a full collect");
                }
                old
            }
            None => self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, Subject::Element(node)),
        };
        let (generation, watermark) = self.stylist.matched_now();
        self.matched.record(node, generation, watermark, applied.iter().map(|a| (a.source.raw(), a.important, a.priority.proximity)));
        applied
    }

    fn compute(
        &mut self,
        host: &impl Host,
        node: NodeId,
        around: Around,
        pseudo: Option<(Pseudo, Eagerness)>,
        trace: Option<&Trace>,
    ) -> Option<Arc<ComputedStyle>> {
        self.compute_with(host, node, around, pseudo, trace, None)
    }

    fn compute_with(
        &mut self,
        host: &impl Host,
        node: NodeId,
        around: Around,
        pseudo: Option<(Pseudo, Eagerness)>,
        trace: Option<&Trace>,
        layer: Option<AnimationLayer>,
    ) -> Option<Arc<ComputedStyle>> {
        self.compute_inner(host, node, around, (pseudo, trace), (layer, None), false)
    }

    fn compute_animated(
        &mut self,
        host: &impl Host,
        (node, pseudo): (NodeId, Option<(Pseudo, Eagerness)>),
        around: Around,
        animated: Animated,
        customs: Option<&Arc<DeclarationBlock>>,
    ) -> Option<(Arc<ComputedStyle>, LonghandSet)> {
        let mut important = LonghandSet::default();
        let layer = match customs {
            Some(block) => AnimationLayer::Both(block, animated),
            None => AnimationLayer::Computed(animated),
        };
        let style = self.compute_inner(host, node, around, (pseudo, None), (Some(layer), Some(&mut important)), false)?;
        Some((style, important))
    }

    fn compute_inner(
        &mut self,
        host: &impl Host,
        node: NodeId,
        around: Around,
        subject: (Option<(Pseudo, Eagerness)>, Option<&Trace>),
        animation: (Option<AnimationLayer>, Option<&mut LonghandSet>),
        reuse: bool,
    ) -> Option<Arc<ComputedStyle>> {
        let style = self.compute_style(host, node, around, subject, animation, reuse)?;
        if style.uses.contains(Uses::SIBLINGS)
            && let Some(p) = self.tree.get(node).and_then(|e| e.parent).and_then(|p| self.tree.get_mut(p))
        {
            p.child_flags |= CHILD_SIBLING_USES;
        }
        Some(style)
    }

    fn compute_style(
        &mut self,
        host: &impl Host,
        node: NodeId,
        around: Around,
        (pseudo, trace): (Option<(Pseudo, Eagerness)>, Option<&Trace>),
        (layer, important): (Option<AnimationLayer>, Option<&mut LonghandSet>),
        reuse: bool,
    ) -> Option<Arc<ComputedStyle>> {
        let (animation, animated) = match layer {
            Some(AnimationLayer::Declarations(block)) => (Some(block), None),
            Some(AnimationLayer::Computed(values)) => (None, Some(values)),
            Some(AnimationLayer::Both(block, values)) => (Some(block), Some(values)),
            None => (None, None),
        };
        let Around { parent, root, parent_box } = around;
        let eager = matches!(pseudo, Some((_, Eagerness::Stored)));
        let pseudo = pseudo.map(|(p, _)| p);
        if self.initial.is_none() {
            self.initial = initial_style(&self.device);
        }
        let initial = self.initial.clone()?;
        let subject = match pseudo {
            None => Subject::Element(node),
            Some(p) => Subject::Pseudo(node, p),
        };
        let generates = match pseudo {
            Some(p) if eager && p.generated() => self.stylist.may_generate(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, (node, p)),
            _ => true,
        };
        let applied = match (generates, pseudo) {
            (false, _) => Vec::new(),
            (true, Some(_)) => self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, subject),
            (true, None) => self.collect_element(host, node, reuse && self.stylist.shortcuts),
        };
        let anchors = std::mem::take(&mut self.stylist.has_anchors);
        self.record_has_anchors(&anchors);
        self.stylist.has_anchors = anchors;
        self.stylist.has_anchors.clear();
        let flags = std::mem::take(&mut self.stylist.child_flags);
        self.record_child_flags(&flags);
        self.stylist.child_flags = flags;
        self.stylist.child_flags.clear();
        for (container, size) in self.stylist.queried_containers.drain(..) {
            if self.containers.len() < limits::WATCHED_CONTAINERS || self.containers.contains_key(&container) {
                self.containers.insert(container, size);
            }
        }
        if pseudo.is_some() && applied.is_empty() {
            return None;
        }
        if eager && pseudo.is_some_and(Pseudo::generated) && !applied.iter().any(|a| a.block.longhands().contains(crate::properties::LonghandId::Content)) {
            return None;
        }
        let element = self.tree.get(node).filter(|_| pseudo.is_none());
        let inline = element.and_then(|e| e.inline.clone());
        let hints = element.and_then(|e| e.hints.clone());
        let is_root = pseudo.is_none() && self.tree.document_element == Some(node);
        let html_table = element.is_some_and(|e| self.atoms.name(e.namespace) == Some(HTML_NAMESPACE) && self.atoms.name(e.local) == Some("table"));
        let mathml = element.is_some_and(|e| self.atoms.name(e.namespace) == Some(MATHML_NAMESPACE));
        let key = (self.cache.on && trace.is_none() && inline.is_none() && hints.is_none() && animation.is_none() && animated.is_none()).then(|| CacheKey {
            parent: parent.map_or(0, |p| Arc::as_ptr(p) as usize),
            root: if is_root { 0 } else { root.map_or(0, |r| Arc::as_ptr(r) as usize) },
            rules: applied.iter().map(|a| (a.source.raw(), a.important, a.priority.proximity)).collect(),
            pseudo: pseudo.map(Pseudo::index),
            parent_box,
            is_root,
            html_table,
            mathml,
        });
        if let Some(found) = key.as_ref().and_then(|k| self.cache.map.get(k)) {
            return Some(found.style.clone());
        }
        let element_read = std::cell::Cell::new(false);
        let attr_read = std::cell::Cell::new(false);
        let attr = |namespace: &str, name: &str| {
            element_read.set(true);
            attr_read.set(true);
            host.attr(node, Some(namespace), name).map(str::to_owned)
        };
        let metrics = |face: &FontFace, size: f32| host.font_metrics(face, size);
        let registry = self.stylist.registry(&self.device);
        let nth = std::cell::RefCell::new(&mut self.nth_cache);
        let tree = &self.tree;
        let units = crate::container::UnitSizes::default();
        let container = |width: bool| units.get(tree, host, node, pseudo.is_some(), width);
        let seed = self.random_seed;
        let identity = crate::values::random::element_identity((node, pseudo.map(Pseudo::index)));
        let random = |key: crate::values::random::RandomName| {
            if key.element {
                element_read.set(true);
            }
            crate::values::random::base_value(seed, key, Some(identity))
        };
        let siblings = || {
            element_read.set(true);
            match nth.try_borrow_mut() {
                Ok(mut cache) => crate::selectors::sibling_position(tree, &mut cache, node),
                Err(_) => (1, 1),
            }
        };
        let declared_important = important.is_some().then(|| {
            let mut set = LonghandSet::default();
            let blocks = applied.iter().filter(|a| a.important).map(|a| &*a.block).chain(inline.as_deref().filter(|i| i.has_important()));
            for block in blocks {
                for id in block.entries().iter().filter(|e| e.important).filter_map(|e| e.decl.longhand()) {
                    set.insert(id);
                }
            }
            set
        });
        let mut style = cascade(Inputs {
            applied,
            inline: inline.as_ref(),
            animation,
            animated,
            hints: hints.as_ref(),
            parent: parent.map(|p| &**p),
            root: if is_root { None } else { root.map(|r| &**r) },
            initial: &initial,
            device: &self.device,
            is_root,
            html_table,
            mathml,
            parent_box,
            attr: &attr,
            registry: registry.as_ref(),
            base: self.base.as_ref(),
            pseudo,
            metrics: &metrics,
            siblings: Some(&siblings),
            random: Some(&random),
            trace,
            parsed: if self.cache.on { Some(&self.cache.parsed) } else { None },
            container: Some(&container),
        });
        if attr_read.get() {
            style.uses = style.uses.union(Uses::ATTR);
        }
        let style = Arc::new(style);
        for (container, size) in units.queried.into_inner() {
            if self.containers.len() < limits::WATCHED_CONTAINERS || self.containers.contains_key(&container) {
                self.containers.insert(container, size);
            }
        }
        if let Some(key) = key
            && !element_read.get()
        {
            if self.cache.map.len() >= limits::CASCADE_CACHE {
                self.cache.map.clear();
            }
            self.cache.map.insert(key, CacheEntry { _parent: parent.cloned(), _root: root.cloned(), style: style.clone() });
        }
        if let (Some(out), Some(declared)) = (important, declared_important) {
            for id in declared.iter() {
                out.insert(style.axes.to_physical(id));
            }
        }
        Some(style)
    }

    fn compute_pseudos(
        &mut self,
        host: &impl Host,
        node: NodeId,
        (style, root): (&Arc<ComputedStyle>, Option<&Arc<ComputedStyle>>),
        tick: Option<&Arc<ComputedStyle>>,
    ) -> Option<Box<PseudoStyles>> {
        if style.is_display_none() {
            return None;
        }
        let parent_box = own_box(style, || self.parent_box(self.tree.get(node).and_then(|e| e.parent)));
        let around = Around { parent: Some(style), root, parent_box };
        let tick = tick.filter(|old| !old.is_display_none());
        if tick.is_some() && self.tree.get(node).is_some_and(|e| e.pseudo_styles.is_none()) {
            return None;
        }
        let mut out: Option<Box<PseudoStyles>> = None;
        for pseudo in Pseudo::EAGER {
            if !self.stylist.has_pseudo_rules(&self.device, pseudo) {
                continue;
            }
            let key = Key::pseudo(node, pseudo);
            let animates = pseudo.generated();
            let kept = match tick {
                Some(old) => {
                    let Some(previous) = self.pseudo_style(node, pseudo) else { continue };
                    let same_inputs = Arc::ptr_eq(old, style) || (only_reset_values_differ(old, style) && !previous.uses.contains(Uses::PARENT_RESET));
                    let base = if animates { self.animation_base(key) } else { None };
                    match (same_inputs, base) {
                        (true, Some(base)) => Some(self.animate_style(host, key, around, base, true)),
                        (true, None) => Some(previous),
                        (false, _) => None,
                    }
                }
                None => None,
            };
            let computed = match kept {
                Some(style) => style,
                None => {
                    let Some(computed) = self.compute(host, node, around, Some((pseudo, Eagerness::Stored)), None) else { continue };
                    if animates { self.animate_style(host, key, around, computed, false) } else { computed }
                }
            };
            if let Some(slot) = out.get_or_insert_with(Default::default).get_mut(pseudo.index()) {
                *slot = Some(computed);
            }
        }
        out
    }

    pub fn pseudo_style(&self, node: NodeId, pseudo: Pseudo) -> Option<Arc<ComputedStyle>> {
        self.tree.get(node)?.pseudo_styles.as_ref()?.get(pseudo.index())?.clone()
    }

    pub fn pseudo_style_of(&mut self, host: &impl Host, node: NodeId, pseudo: Pseudo) -> Option<Arc<ComputedStyle>> {
        if let Some(stored) = self.pseudo_style(node, pseudo) {
            return Some(stored);
        }
        let element = self.tree.get(node)?;
        let style = element.style.clone()?;
        let parent = element.parent;
        if !self.stylist.has_pseudo_rules(&self.device, pseudo) {
            return None;
        }
        self.nth_cache.clear();
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let parent_box = own_box(&style, || self.parent_box(parent));
        self.compute(host, node, Around { parent: Some(&style), root: root.as_ref(), parent_box }, Some((pseudo, Eagerness::OnDemand)), None)
    }

    pub fn anonymous_style(&mut self, parent: &ComputedStyle, display: Display) -> Option<Arc<ComputedStyle>> {
        if self.initial.is_none() {
            self.initial = initial_style(&self.device);
        }
        let initial = self.initial.clone()?;
        use crate::values::ToCss;
        let hints = Arc::new(DeclarationBlock::parse_in(&format!("display: {}", display.css()), ParseMode::UserAgent));
        let attr = |_: &str, _: &str| None;
        let metrics = |_: &FontFace, _: f32| None;
        let registry = self.stylist.registry(&self.device);
        let style = cascade(Inputs {
            applied: Vec::new(),
            inline: None,
            animation: None,
            animated: None,
            hints: Some(&hints),
            parent: Some(parent),
            root: None,
            initial: &initial,
            device: &self.device,
            is_root: false,
            html_table: false,
            mathml: false,
            parent_box: None,
            attr: &attr,
            registry: registry.as_ref(),
            base: self.base.as_ref(),
            pseudo: None,
            metrics: &metrics,
            siblings: None,
            random: None,
            trace: None,
            parsed: None,
            container: None,
        });
        Some(Arc::new(style))
    }

    pub fn value_source(&mut self, host: &impl Host, node: NodeId, pseudo: Option<Pseudo>, name: &str) -> Option<ValueSource> {
        let Some(PropertyId::Longhand(id)) = PropertyId::parse(name) else { return None };
        let element = self.tree.get(node)?;
        let parent_node = element.parent;
        let (style, parent, parent_box) = match pseudo {
            Some(p) => {
                let element_style = self.style_of_undisplayed(host, node)?;
                let style = self.pseudo_style_of(host, node, p)?;
                let parent_box = own_box(&element_style, || self.parent_box(parent_node));
                (style, Some(element_style), parent_box)
            }
            None => {
                let style = self.style_of_undisplayed(host, node)?;
                let parent = match parent_node {
                    Some(p) => self.style_of_undisplayed(host, p),
                    None => None,
                };
                (style, parent, self.parent_box(parent_node))
            }
        };
        let id = style.axes.to_physical(id);
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let trace = Trace::new(id);
        self.nth_cache.clear();
        let eagerness = pseudo.map(|p| (p, Eagerness::OnDemand));
        self.compute(host, node, Around { parent: parent.as_ref(), root: root.as_ref(), parent_box }, eagerness, Some(&trace))?;
        Some(match trace.take() {
            Some(Won { source, important, value }) => match source.kind() {
                SourceKind::Rule(rule) => ValueSource::Rule(self.stylist.rule_source(rule, important, value)?),
                SourceKind::Hints => ValueSource::Hints,
                SourceKind::Inline => ValueSource::Inline { important },
                SourceKind::Animation => ValueSource::Animation,
            },
            None if parent.is_some() && LonghandSet::INHERITED.contains(id) => ValueSource::Inherited,
            None => ValueSource::Initial,
        })
    }

    pub fn pseudo_computed_value(&mut self, host: &impl Host, node: NodeId, pseudo: Pseudo, name: &str) -> Option<String> {
        self.pseudo_style_of(host, node, pseudo)?.value(name)
    }

    fn recompute(&mut self, host: &impl Host) {
        self.stats.full += 1;
        self.containers.clear();
        self.marked.clear();
        self.marked_all = false;
        if self.stylist.shortcuts {
            self.cache.begin(&self.device);
        }
        self.stylist.begin_pass();
        self.recompute_all(host);
        self.stylist.end_pass();
        self.cache.end();
    }

    fn recompute_all(&mut self, host: &impl Host) {
        self.nth_cache.clear();
        self.keep_before_change_styles();
        let mut previous: crate::hash::FastMap<NodeId, StoredStyles> = Default::default();
        for element in self.tree.iter_mut() {
            if element.style.is_some() {
                previous.insert(element.id, (element.style.take(), element.pseudo_styles.take()));
            }
            element.style = None;
            element.pseudo_styles = None;
            element.restyle = 0;
        }
        let Some(root) = self.tree.document_element else { return };
        let mut cursor = Some(root);
        let mut root_style: Option<Arc<ComputedStyle>> = None;
        while let Some(node) = cursor {
            let parent = self.tree.get(node).and_then(|e| e.parent);
            let parent_style = parent.and_then(|p| self.tree.get(p)).and_then(|e| e.style.clone());
            let parent_box = self.parent_box(parent);
            self.stats.elements += 1;
            let around = Around { parent: parent_style.as_ref(), root: root_style.as_ref(), parent_box };
            let Some(style) = self.compute(host, node, around, None, None) else {
                return;
            };
            let style = self.animate_style(host, Key::element(node), around, style, false);
            if Some(node) == self.tree.document_element {
                root_style = Some(style.clone());
            }
            let skip_children = style.is_display_none();
            if let Some(e) = self.tree.get_mut(node) {
                e.style = Some(style.clone());
            }
            let pseudo_styles = self.compute_pseudos(host, node, (&style, root_style.as_ref()), None);
            let (old, old_pseudos) = previous.remove(&node).unwrap_or((None, None));
            self.note_changes(node, (old.as_ref(), old_pseudos.as_deref()), (Some(&style), pseudo_styles.as_deref()), None);
            if let Some(e) = self.tree.get_mut(node) {
                e.pseudo_styles = pseudo_styles;
            }
            cursor = self.next_in_walk(node, root, skip_children);
        }
    }

    fn parent_box(&self, mut parent: Option<NodeId>) -> Option<ParentBox> {
        while let Some(p) = parent {
            let e = self.tree.get(p)?;
            let style = e.style.as_ref()?;
            if *style.groups.display() != Display::Contents {
                return Some(ParentBox::of(style));
            }
            parent = e.parent;
        }
        None
    }

    fn next_in_walk(&self, node: NodeId, root: NodeId, skip_children: bool) -> Option<NodeId> {
        let e = self.tree.get(node)?;
        if !skip_children && let Some(child) = e.first_child {
            return Some(child);
        }
        let mut current = node;
        loop {
            if current == root {
                return None;
            }
            let c = self.tree.get(current)?;
            if let Some(next) = c.next {
                return Some(next);
            }
            current = c.parent?;
        }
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
            has_anchor: Vec::new(),
            child_flags: 0,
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
            let next = self.tree.get(node).and_then(|e| e.next);
            self.invalidate_structure(parent, node, Some(node), next);
        }
        Ok(())
    }

    pub fn remove(&mut self, node: NodeId) -> Result<(), Error> {
        let element = self.tree.get(node).ok_or(Error::UnknownNode)?;
        let Some(parent) = element.parent else { return Err(Error::NoParent) };
        let was_in_document = element.in_document;
        let next = element.next;
        self.unlink(node);
        if was_in_document {
            self.mark_in_document(node, false);
            self.invalidate_structure(parent, node, None, next);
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

    fn key_counts(&mut self) -> Arc<KeyCounts> {
        let tree = &self.tree;
        self.key_counts.get_or_insert_with(|| Arc::new(KeyCounts::of(tree))).clone()
    }

    pub fn set_id(&mut self, node: NodeId, id: Option<&str>) -> Result<(), Error> {
        let old = self.tree.get(node).ok_or(Error::UnknownNode)?.dom_id;
        self.key_counts = None;
        let atom = id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern(s));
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
        self.invalidate_change(node, &Change::Attr(name.1));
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
            self.invalidate_change(node, &Change::State(changed));
        }
        Ok(())
    }

    pub fn replace_state(&mut self, node: NodeId, state: State) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let changed = element.state.bits() ^ state.bits();
        element.state = state;
        if changed != 0 {
            self.invalidate_change(node, &Change::State(changed));
        }
        Ok(())
    }

    pub fn set_text_children(&mut self, node: NodeId, count: u32) -> Result<(), Error> {
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.text_children = count;
        self.invalidate_around(node);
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
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node), &mut nth);
        let result = matches_element(&mut ctx, &list, node);
        warn_exhausted(&ctx, selectors);
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn match_steps(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<(bool, u32, u32), InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node), &mut nth);
        let result = matches_element(&mut ctx, &list, node);
        let (steps, has_steps) = ctx.steps();
        Ok((result, steps, has_steps))
    }

    pub fn closest(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<Option<NodeId>, InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node), &mut nth);
        let mut cursor = self.tree.get(node).map(|_| node);
        let mut found = None;
        while let Some(current) = cursor {
            if matches_element(&mut ctx, &list, current) {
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
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, scope, &mut nth);
        let mut found = Vec::new();
        'roots: for root in roots {
            for node in self.tree.subtree(*root) {
                if matches_element(&mut ctx, &list, node) {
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

    pub fn maintain(&mut self, host: &impl Host) {
        if self.broken {
            self.rebuild(host);
        }
        if self.atoms.needs_sweep() {
            self.sweep_atoms();
        }
    }

    pub fn restyle_stats(&self) -> RestyleStats {
        self.stats
    }

    #[cfg(test)]
    pub(crate) fn substitution_stats(&self) -> crate::cascade::SubstitutionStats {
        self.cache.parsed.try_borrow().map(|c| c.stats).unwrap_or_default()
    }

    pub fn set_shortcuts(&mut self, on: bool) {
        if self.stylist.shortcuts != on {
            self.stylist.invalidate();
        }
        self.stylist.shortcuts = on;
        self.dirty = true;
    }

    pub fn set_random_seed(&mut self, seed: u64) {
        if seed != self.random_seed {
            self.random_seed = seed;
            self.dirty = true;
        }
    }

    pub fn restyle(&mut self, host: &impl Host) {
        self.maintain(host);
        if self.dirty {
            self.recompute(host);
            self.dirty = false;
            self.pending = false;
        } else if self.pending {
            self.pending = false;
            self.apply_pending_sheets(host);
            if self.dirty {
                self.recompute(host);
                self.dirty = false;
            } else {
                self.restyle_marked(host);
            }
        }
        self.pending_sheets.clear();
        self.before_change.clear();
        self.forget_unstyled_animations();
    }

    pub const CONTAINER_ROUNDS: u32 = limits::CONTAINER_ROUNDS;

    pub fn take_changes(&mut self) -> (Vec<StyleChange>, bool) {
        let complete = std::mem::replace(&mut self.changes_complete, true);
        (std::mem::take(&mut self.changes), complete)
    }

    fn note_changes(
        &mut self,
        node: NodeId,
        old: (Option<&Arc<ComputedStyle>>, Option<&PseudoStyles>),
        new: (Option<&Arc<ComputedStyle>>, Option<&PseudoStyles>),
        own: Option<Option<crate::properties::Affects>>,
    ) {
        fn pseudo(styles: Option<&PseudoStyles>, p: Pseudo) -> Option<&Arc<ComputedStyle>> {
            styles.and_then(|s| s.get(p.index())).and_then(|s| s.as_ref())
        }
        let mut found = Vec::new();
        if let Some(impact) = own.unwrap_or_else(|| impact_of(old.0, new.0)) {
            found.push(StyleChange { node, pseudo: None, impact });
        }
        for p in [Pseudo::Before, Pseudo::After] {
            if let Some(impact) = impact_of(pseudo(old.1, p), pseudo(new.1, p)) {
                found.push(StyleChange { node, pseudo: Some(p), impact });
            }
        }
        for change in found {
            if self.changes.len() >= limits::STYLE_CHANGES {
                self.changes_complete = false;
                return;
            }
            self.changes.push(change);
        }
    }

    pub fn containers_changed(&mut self, host: &impl Host) -> bool {
        let mut changed = Vec::new();
        self.containers.retain(|node, last| {
            if self.tree.get(*node).is_none_or(|e| !e.in_document || e.style.is_none()) {
                return false;
            }
            let now = host.container_size(*node);
            if now != *last {
                *last = now;
                changed.push(*node);
            }
            true
        });
        for node in &changed {
            self.mark(*node, RESTYLE_SUBTREE);
        }
        !changed.is_empty()
    }

    fn mark(&mut self, node: NodeId, flag: u8) {
        if self.dirty || self.undisplayed(node) {
            return;
        }
        let Some(element) = self.tree.get_mut(node).filter(|e| e.in_document) else { return };
        let fresh = element.restyle & !RESTYLE_DESCENDANTS == 0;
        element.restyle |= flag;
        self.pending = true;
        if fresh {
            if self.marked.len() < limits::MARKED_STARTS {
                self.marked.push(node);
            } else {
                self.marked_all = true;
            }
        }
        let mut cursor = element.parent;
        let mut steps = 0usize;
        let limit = self.tree.len();
        while let Some(parent) = cursor {
            let Some(e) = self.tree.get_mut(parent) else { break };
            if e.restyle & RESTYLE_DESCENDANTS != 0 || steps > limit {
                break;
            }
            e.restyle |= RESTYLE_DESCENDANTS;
            steps += 1;
            cursor = e.parent;
        }
    }

    fn undisplayed(&self, node: NodeId) -> bool {
        let Some(element) = self.tree.get(node) else { return false };
        element.style.is_none()
            && element.parent.is_some_and(|p| self.tree.get(p).is_none_or(|parent| parent.style.as_deref().is_none_or(ComputedStyle::is_display_none)))
    }

    fn invalidate_around(&mut self, node: NodeId) {
        if self.dirty || !self.tree.get(node).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        self.mark(node, RESTYLE_SUBTREE);
        if self.stylist.looks_at_siblings(&self.device) {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
        self.invalidate_has(node, HasCause::Text);
    }

    fn invalidate_has(&mut self, node: NodeId, cause: HasCause) {
        if self.dirty {
            return;
        }
        let (any, sibling) = self.stylist.has_info(&self.device);
        if !any {
            return;
        }
        if let HasCause::Key(change) = &cause {
            let ancestors = self.ancestor_attrs();
            if !self.stylist.has_hit(&self.device, change, &ancestors) {
                return;
            }
        }
        let mut anchors = Vec::new();
        self.anchors_around(node, sibling, &mut anchors);
        if !anchors.is_empty() {
            self.mark_affected_anchors(&anchors, &cause);
        }
    }

    fn anchors_around(&self, node: NodeId, sibling: bool, out: &mut Vec<NodeId>) {
        let mut cursor = Some(node);
        let mut steps = 0usize;
        let limit = self.tree.len();
        while let Some(current) = cursor {
            steps += 1;
            if steps > limit {
                break;
            }
            let siblings_anchored =
                self.tree.get(current).and_then(|e| e.parent).and_then(|p| self.tree.get(p)).is_some_and(|p| p.child_flags & CHILD_ANCHORS != 0);
            if sibling && siblings_anchored {
                let mut previous = self.tree.get(current).and_then(|e| e.prev);
                while let Some(p) = previous {
                    let element = self.tree.get(p);
                    if element.is_some_and(|e| !e.has_anchor.is_empty()) {
                        out.push(p);
                    }
                    previous = element.and_then(|e| e.prev);
                }
            }
            let parent = self.tree.get(current).and_then(|e| e.parent);
            if let Some(p) = parent
                && self.tree.get(p).is_some_and(|e| !e.has_anchor.is_empty())
            {
                out.push(p);
            }
            cursor = parent;
        }
    }

    fn mark_affected_anchors(&mut self, anchors: &[NodeId], cause: &HasCause) {
        let ancestors = self.ancestor_attrs();
        let mut subtree_hits: crate::hash::FastMap<usize, bool> = Default::default();
        let mut budget = limits::HAS_INVALIDATION_WORK;
        let mut marks = Vec::new();
        for &anchor in anchors {
            let Some(lists) = self.tree.get(anchor).map(|e| e.has_anchor.as_slice()) else { continue };
            let mut role = 0;
            for &(key, list_role) in lists {
                if role & list_role == list_role {
                    continue;
                }
                let affected = match self.stylist.has_deps(key) {
                    None => key == 0 || self.stylist.has_unlisted(),
                    Some(deps) => match cause {
                        HasCause::Key(change) => deps.hit(change, &ancestors),
                        HasCause::Text => deps.structural(),
                        HasCause::Nodes(root) => {
                            deps.structural()
                                || *subtree_hits.entry(key).or_insert_with(|| {
                                    self.tree.subtree(*root).any(|n| {
                                        budget = budget.saturating_sub(1);
                                        budget == 0
                                            || self
                                                .tree
                                                .get(n)
                                                .is_some_and(|e| deps.may_match(&crate::selectors::Lookup::new(&e.classes), e.dom_id, e.state.bits()))
                                    })
                                })
                        }
                    },
                };
                if affected {
                    role |= list_role;
                }
            }
            if role != 0 {
                marks.push((anchor, role));
            }
        }
        for (anchor, role) in marks {
            self.mark_anchor(anchor, role);
        }
    }

    fn mark_anchor(&mut self, node: NodeId, role: u8) {
        if role & ROLE_SUBTREE != 0 {
            self.mark(node, RESTYLE_SUBTREE);
        } else if role & ROLE_OWN != 0 {
            self.mark(node, RESTYLE_SELF);
        }
        if role & ROLE_SIBLINGS != 0 {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
    }

    fn invalidate_change(&mut self, node: NodeId, change: &Change) {
        if self.dirty || !self.tree.get(node).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        if !self.undisplayed(node) {
            self.mark_for_change(node, change);
        }
        self.invalidate_has(node, HasCause::Key(change));
    }

    fn ancestor_attrs(&self) -> crate::selectors::AncestorAttrs {
        self.ancestor_names
    }

    fn mark_for_change(&mut self, node: NodeId, change: &Change) {
        let ancestors = self.ancestor_attrs();
        let Some(e) = self.tree.get(node) else { return };
        let subject = crate::selectors::DepSubject { classes: &e.classes, id: e.dom_id, state: e.state.bits(), local: e.local };
        let reads_attributes = matches!(change, Change::Attr(_))
            && (e.style.as_deref().is_some_and(|s| s.uses.contains(Uses::ATTR))
                || e.pseudo_styles.iter().flat_map(|p| p.iter()).flatten().any(|s| s.uses.contains(Uses::ATTR)));
        let mut role = self.stylist.reach(&self.device, change, &ancestors, &subject);
        if reads_attributes {
            role |= ROLE_OWN;
        }
        if role & ROLE_SUBTREE != 0 {
            self.mark(node, RESTYLE_SUBTREE);
        } else if role & ROLE_OWN != 0 {
            self.mark(node, RESTYLE_SELF);
        }
        if role & ROLE_SIBLINGS != 0 {
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark_later_siblings(node, reach);
        }
    }

    fn mark_later_siblings(&mut self, node: NodeId, reach: Option<u32>) {
        self.mark_later_siblings_with(node, reach, RESTYLE_SUBTREE);
    }

    fn mark_later_siblings_with(&mut self, node: NodeId, reach: Option<u32>, how: u8) {
        let mut sibling = self.tree.get(node).and_then(|e| e.next);
        let mut left = reach.unwrap_or(u32::MAX);
        while let Some(s) = sibling {
            if left == 0 {
                break;
            }
            left -= 1;
            self.mark(s, how);
            sibling = self.tree.get(s).and_then(|e| e.next);
        }
    }

    fn invalidate_structure(&mut self, parent: NodeId, moved: NodeId, inserted: Option<NodeId>, next: Option<NodeId>) {
        if self.dirty || !self.tree.get(parent).is_some_and(|e| e.in_document) {
            return;
        }
        if self.stylist.reaches_outside_parent(&self.device) {
            self.dirty = true;
            return;
        }
        let (has_any, has_sibling) = self.stylist.has_info(&self.device);
        if has_any {
            let mut anchors = vec![parent];
            self.anchors_around(parent, has_sibling, &mut anchors);
            if has_sibling && self.tree.get(parent).is_some_and(|p| p.child_flags & CHILD_ANCHORS != 0) {
                let mut child = self.tree.get(parent).and_then(|e| e.first_child);
                while let Some(c) = child {
                    let element = self.tree.get(c);
                    if element.is_some_and(|e| !e.has_anchor.is_empty()) {
                        anchors.push(c);
                    }
                    child = element.and_then(|e| e.next);
                }
            }
            self.mark_affected_anchors(&anchors, &HasCause::Nodes(moved));
        }
        let (_, empty) = self.stylist.structure(&self.device);
        let Some(p) = self.tree.get(parent) else { return };
        let flags = p.child_flags;
        let first = p.first_child;
        let only_child = first.is_some() && first == p.last_child;
        let emptiness_changed = p.text_children == 0 && if inserted.is_some() { only_child } else { first.is_none() };
        if empty && emptiness_changed {
            self.invalidate_around(parent);
        }
        if let Some(node) = inserted {
            self.mark(node, RESTYLE_SUBTREE);
        }
        let mut children = Vec::new();
        if flags & (CHILD_POSITION_SELF | CHILD_POSITION_SUBTREE | CHILD_SIBLING_USES) != 0 {
            let mut cursor = first;
            while let Some(c) = cursor {
                children.push(c);
                cursor = self.tree.get(c).and_then(|e| e.next);
            }
        }
        if flags & (CHILD_POSITION_SELF | CHILD_POSITION_SUBTREE) != 0 {
            let how = if flags & CHILD_POSITION_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
            for c in &children {
                self.mark(*c, how);
            }
        }
        if flags & (CHILD_EDGE_SELF | CHILD_EDGE_SUBTREE) != 0 {
            let how = if flags & CHILD_EDGE_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
            let (before, after) = match inserted {
                Some(node) => (self.tree.get(node).and_then(|e| e.prev), next),
                None => (
                    next.and_then(|n| self.tree.get(n))
                        .and_then(|e| e.prev)
                        .or_else(|| if next.is_none() { self.tree.get(parent).and_then(|e| e.last_child) } else { None }),
                    next,
                ),
            };
            if before.is_none()
                && let Some(n) = after
            {
                self.mark(n, how);
            }
            if after.is_none()
                && let Some(p) = before
            {
                self.mark(p, how);
            }
        }
        for c in children.iter().filter(|_| flags & CHILD_SIBLING_USES != 0) {
            let uses_siblings = self
                .tree
                .get(*c)
                .is_some_and(|e| e.style.iter().chain(e.pseudo_styles.iter().flat_map(|p| p.iter().flatten())).any(|s| s.uses.contains(Uses::SIBLINGS)));
            if uses_siblings {
                self.mark(*c, RESTYLE_SELF);
            }
        }
        if flags & (CHILD_SIBLINGS_SELF | CHILD_SIBLINGS_SUBTREE) != 0
            && let Some(start) = next
        {
            let how = if flags & CHILD_SIBLINGS_SUBTREE != 0 { RESTYLE_SUBTREE } else { RESTYLE_SELF };
            let reach = self.stylist.sibling_reach(&self.device);
            self.mark(start, how);
            self.mark_later_siblings_with(start, reach, how);
        }
    }

    fn restyle_marked(&mut self, host: &impl Host) {
        self.stats.marked += 1;
        if self.stylist.shortcuts {
            self.cache.begin(&self.device);
        }
        self.stylist.begin_pass();
        self.restyle_marked_walk(host);
        self.stylist.end_pass();
        self.cache.end();
    }

    fn restyle_marked_walk(&mut self, host: &impl Host) {
        self.nth_cache.clear();
        let Some(root) = self.tree.document_element else { return };
        for start in self.restyle_starts(root) {
            if start == root || self.tree.get(start).is_some_and(|e| e.restyle & !RESTYLE_DESCENDANTS != 0) {
                self.restyle_from(host, start, root);
            }
        }
    }

    fn restyle_starts(&mut self, root: NodeId) -> Vec<NodeId> {
        let marked = std::mem::take(&mut self.marked);
        if std::mem::take(&mut self.marked_all) {
            return vec![root];
        }
        let tree = &self.tree;
        let mut live = marked.into_iter().filter(|n| tree.get(*n).is_some_and(|e| e.in_document && e.restyle & !RESTYLE_DESCENDANTS != 0));
        match (live.next(), live.next()) {
            (Some(only), None) => vec![only],
            (None, _) => Vec::new(),
            (Some(_), Some(_)) => vec![root],
        }
    }

    fn restyle_from(&mut self, host: &impl Host, start: NodeId, root: NodeId) {
        let mut root_style = self.tree.get(root).and_then(|e| e.style.clone());
        let mut stack: Vec<(NodeId, Force)> = vec![(start, Force::None)];
        while let Some((node, force)) = stack.pop() {
            let Some(element) = self.tree.get_mut(node) else { continue };
            let force = match force {
                Force::ParentReset if element.style.as_deref().is_some_and(|s| !s.uses.contains(Uses::PARENT_RESET)) => Force::None,
                Force::ParentReset => Force::Cascade,
                other => other,
            };
            let flags = std::mem::take(&mut element.restyle);
            let reuse = force != Force::Subtree && flags & (RESTYLE_SELF | RESTYLE_SUBTREE) == 0;
            let own = if flags & RESTYLE_SUBTREE != 0 {
                Force::Subtree
            } else if flags & (RESTYLE_SELF | RESTYLE_APPENDED | RESTYLE_DECLARATIONS) != 0 {
                Force::Cascade
            } else if flags & RESTYLE_ANIMATIONS != 0 {
                Force::Animations
            } else {
                Force::None
            };
            let need = force.max(own);
            let mut children = if need == Force::Subtree { Force::Subtree } else { Force::None };
            if need != Force::None {
                let parent = element.parent;
                let old = element.style.clone();
                let parent_style = parent.and_then(|p| self.tree.get(p)).and_then(|p| p.style.clone());
                if parent.is_some() && parent_style.as_deref().is_none_or(ComputedStyle::is_display_none) {
                    self.clear_styles(node, true);
                    continue;
                }
                let parent_box = self.parent_box(parent);
                let around = Around { parent: parent_style.as_ref(), root: root_style.as_ref(), parent_box };
                self.stats.elements += 1;
                let tick = need == Force::Animations && self.stylist.shortcuts;
                let kept = if tick { self.animation_base(Key::element(node)) } else { None };
                let idle = tick && kept.is_none() && old.as_deref().is_some_and(|o| !o.is_display_none());
                let computed = match (idle, kept, old.clone()) {
                    (true, _, Some(old)) => old,
                    (_, Some(base), _) => self.animate_style(host, Key::element(node), around, base, true),
                    _ => {
                        let reuse = reuse && old.is_some();
                        let Some(computed) = self.compute_inner(host, node, around, (None, None), (None, None), reuse) else { continue };
                        self.animate_style(host, Key::element(node), around, computed, false)
                    }
                };
                let impact = impact_of(old.as_ref(), Some(&computed));
                let changed = impact.is_some();
                let style = match old.clone() {
                    Some(o) if !changed => o,
                    _ => computed,
                };
                if node == root {
                    root_style = Some(style.clone());
                    if changed {
                        children = Force::Subtree;
                    }
                }
                if *style.groups.display() == Display::Contents {
                    children = children.max(Force::Cascade);
                } else if changed {
                    let parent = self.stylist.shortcuts && self.tree.get(node).is_some_and(|e| e.first_child.is_some());
                    let reset_only = parent && old.as_deref().is_some_and(|o| only_reset_values_differ(o, &style));
                    children = children.max(if reset_only { Force::ParentReset } else { Force::Cascade });
                }
                if old.as_deref().is_none_or(ComputedStyle::is_display_none) || (changed && old.as_deref().is_some_and(|o| container_changed(o, &style))) {
                    children = Force::Subtree;
                }
                if let Some(e) = self.tree.get_mut(node) {
                    e.style = Some(style.clone());
                }
                let pseudo_styles = self.compute_pseudos(host, node, (&style, root_style.as_ref()), if tick { old.as_ref() } else { None });
                let none = style.is_display_none();
                let old_pseudos = self.tree.get_mut(node).and_then(|e| e.pseudo_styles.take());
                self.note_changes(node, (old.as_ref(), old_pseudos.as_deref()), (Some(&style), pseudo_styles.as_deref()), Some(impact));
                if let Some(e) = self.tree.get_mut(node) {
                    e.pseudo_styles = pseudo_styles;
                }
                if none {
                    self.clear_styles(node, false);
                    continue;
                }
            } else {
                match &element.style {
                    None => {
                        self.clear_styles(node, true);
                        continue;
                    }
                    Some(style) if style.is_display_none() => {
                        self.clear_styles(node, false);
                        continue;
                    }
                    Some(_) => {}
                }
            }
            if children == Force::None && flags & RESTYLE_DESCENDANTS == 0 {
                continue;
            }
            let mut child = self.tree.get(node).and_then(|e| e.last_child);
            while let Some(e) = child.and_then(|c| self.tree.get(c)) {
                if children != Force::None || e.restyle != 0 {
                    stack.push((e.id, children));
                }
                child = e.prev;
            }
        }
    }

    fn clear_styles(&mut self, node: NodeId, including: bool) {
        for current in self.tree.collect_subtree(node) {
            if current == node && !including {
                continue;
            }
            if let Some(e) = self.tree.get_mut(current) {
                e.style = None;
                e.pseudo_styles = None;
                e.restyle = 0;
            }
            self.matched.forget(current);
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
            let namespace = self.atoms.intern(facts.namespace);
            let local = self.atoms.intern(facts.local);
            let dom_id = facts.id.filter(|s| !s.is_empty()).map(|s| self.atoms.intern(s));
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
                has_anchor: Vec::new(),
                child_flags: 0,
            });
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
        if Some(element.namespace) != self.atoms.get(facts.namespace)
            || element.html != html
            || element.xml != xml
            || Some(element.local) != self.atoms.get(facts.local)
        {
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

    fn link(&mut self, node: NodeId, parent: NodeId, prev: Option<NodeId>, next: Option<NodeId>) {
        let mut anchored = false;
        if let Some(element) = self.tree.get_mut(node) {
            element.parent = Some(parent);
            element.prev = prev;
            element.next = next;
            anchored = !element.has_anchor.is_empty();
        }
        if anchored && let Some(p) = self.tree.get_mut(parent) {
            p.child_flags |= CHILD_ANCHORS;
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
        self.key_counts = None;
        for node in self.tree.collect_subtree(root) {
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

    fn attribute_atoms(&mut self, attributes: &[(&str, &str)]) -> Vec<(Atom, Atom)> {
        let mut names: Vec<(Atom, Atom)> = attributes.iter().map(|(ns, local)| (self.atoms.intern(ns), self.atoms.intern(local))).collect();
        names.sort();
        names.dedup();
        names
    }

    fn sweep_atoms(&mut self) {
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
