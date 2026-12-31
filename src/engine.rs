mod animate;
mod audit;
mod compute;
mod cssom;
mod dom;
mod invalidate;
mod restyle;
mod running;
mod script;
mod svg_effects;
mod timelines;
mod timing;

pub use audit::{Audit, Field, Mismatch};
use compute::CascadeCache;
use running::Key;
pub use script::{ease, parse_easing};
pub use timelines::{ScrollGeometry, StickyRoom};

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::atom::{AtomBase, Atoms};
use crate::cascade::{Animated, ParentBox};
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::keywords::Direction;
use crate::properties::registry::{RegisterError, Registration};
use crate::properties::{DeclarationBlock, LonghandSet, ParseMode};
use crate::scroll_state::{Asked, ScrollState};
use crate::selectors::{Ctx, NthCache, ParseContext, Pseudo, ScrollbarState, SelectorList, matches_element, parse_list};
use crate::style::ComputedStyle;
use crate::stylesheets::keyframes::KeyframesRule;
use crate::stylesheets::{MediaList, Origin, Stylesheet};
use crate::stylist::{KeyCounts, RuleSet, SharedRules, SheetId, Spliced, Stylist, Targets};
use crate::tree::{MatchTable, NodeId, PseudoStyles, RESTYLE_APPENDED, RESTYLE_DECLARATIONS, RESTYLE_SELF, RESTYLE_SUBTREE, State, Tree};
use crate::values::animation::AnimationName;
use crate::values::font::{Family, FontFace, FontFamily, FontMetrics};
use crate::values::{Device, Uses};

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

pub const CUSTOM_STATES: &str = "acss:custom-states";
pub const DOCUMENT_FRAGMENT: &str = "#document-fragment";
pub const VIEW_TRANSITION_TYPE: &str = "::view-transition-type:";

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
    fn shadow_children(&self, _host: NodeId) -> Option<Vec<NodeId>> {
        None
    }
    fn assigned(&self, _slot: NodeId) -> Option<Vec<NodeId>> {
        None
    }
    fn auto_direction(&self, _node: NodeId) -> Option<Direction> {
        None
    }
    fn default_language(&self) -> Option<&str> {
        None
    }
    fn scroll_state(&self, _node: NodeId) -> ScrollState {
        ScrollState::default()
    }
    fn scroll_geometry(&self, _scroller: NodeId) -> Option<ScrollGeometry> {
        None
    }
    fn box_in_scroller(&self, _subject: NodeId, _scroller: NodeId) -> Option<[f32; 4]> {
        None
    }
    fn sticky_in_scroller(&self, _subject: NodeId, _scroller: NodeId, _vertical: bool) -> Vec<StickyRoom> {
        Vec::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InvalidSelector;

#[derive(Default)]
struct SelectorCache {
    parsed: HashMap<Box<str>, Arc<SelectorList>>,
    order: VecDeque<Box<str>>,
}

pub struct Engine {
    now: f64,
    running: crate::hash::FastMap<Key, running::Running>,
    scripted: crate::hash::FastMap<Key, Vec<script::Scripted>>,
    svg_effects: crate::hash::FastMap<NodeId, svg_effects::SvgEffects>,
    animation_ids: u64,
    generation: u64,
    derived: crate::hash::FastMap<NodeId, LonghandSet>,
    before_change: crate::hash::FastMap<Key, Arc<ComputedStyle>>,
    after_change: crate::hash::FastMap<NodeId, Arc<ComputedStyle>>,
    leads: bool,
    fresh: crate::hash::FastSet<Key>,
    settling: bool,
    events: Vec<crate::animation::AnimationEvent>,
    events_dropped: bool,
    atoms: Atoms,
    ancestor_names: crate::selectors::AncestorAttrs,
    matched: MatchTable,
    tree: Tree,
    selectors: SelectorCache,
    broken: bool,
    dirty: bool,
    registry: Option<Arc<crate::properties::registry::Registry>>,
    pending: bool,
    pending_sheets: Vec<crate::stylist::Targets>,
    marked: Vec<NodeId>,
    marked_all: bool,
    queued: Vec<(NodeId, bool)>,
    cache: CascadeCache,
    stats: RestyleStats,
    restyled: Restyled,
    device: Device,
    initial: Option<Arc<ComputedStyle>>,
    standard_family: Option<FontFamily>,
    stylist: Stylist,
    nth_cache: NthCache,
    custom_memo: restyle::CustomMemo,
    key_counts: Option<Arc<KeyCounts>>,
    base: Option<Arc<url::Url>>,
    random_seed: u64,
    containers: crate::hash::FastMap<NodeId, Asked>,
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
            scripted: Default::default(),
            svg_effects: Default::default(),
            animation_ids: 0,
            generation: 0,
            derived: Default::default(),
            before_change: Default::default(),
            after_change: Default::default(),
            leads: false,
            fresh: Default::default(),
            settling: false,
            events: Vec::new(),
            events_dropped: false,
            atoms,
            ancestor_names,
            matched: MatchTable::default(),
            tree: Tree::default(),
            selectors: SelectorCache::default(),
            broken: false,
            dirty: true,
            registry: None,
            pending: false,
            pending_sheets: Vec::new(),
            marked: Vec::new(),
            marked_all: false,
            queued: Vec::new(),
            cache: CascadeCache::default(),
            stats: RestyleStats::default(),
            restyled: Restyled::default(),
            initial: None,
            standard_family: None,
            device,
            stylist: Stylist::default(),
            nth_cache: NthCache::default(),
            custom_memo: restyle::CustomMemo::default(),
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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SheetStats {
    pub style_rules: usize,
    pub declarations: usize,
    pub pseudo_element_selectors: usize,
    pub nested_style_rules: usize,
    pub ignored_at_rules: usize,
    pub invalid_rules: usize,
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

#[derive(Clone, Copy)]
enum Eagerness<'a> {
    Stored,
    OnDemand,
    Highlight(Highlighting<'a>),
    Scrollbar(ScrollbarState),
    Ungenerated,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RestyleStats {
    pub full: u64,
    pub marked: u64,
    pub elements: u64,
    pub reused_matches: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restyled {
    All,
    These(Vec<NodeId>),
}

impl Default for Restyled {
    fn default() -> Self {
        Self::These(Vec::new())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SheetSetup<'a> {
    pub base_url: Option<&'a str>,
    pub scope_root: Option<NodeId>,
    pub tree: Option<NodeId>,
    pub disabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SheetRules {
    Old,
    New,
}

fn only_reset_values_differ(old: &ComputedStyle, new: &ComputedStyle, memo: &mut restyle::CustomMemo) -> bool {
    old.groups.display() == new.groups.display()
        && old.groups.justify_items() == new.groups.justify_items()
        && old.axes == new.axes
        && old.effective_zoom() == new.effective_zoom()
        && old.base_select == new.base_select
        && old.in_ruby == new.in_ruby
        && old.groups.same_inherited(&new.groups)
        && memo.same(&old.custom, &new.custom)
        && crate::style::same_shared(&old.custom_own, &new.custom_own)
        && crate::style::same_shared(&old.custom_taint, &new.custom_taint)
        && crate::style::same_shared(&old.registry, &new.registry)
}

#[derive(Clone, Copy)]
enum AnimationLayer<'a> {
    Declarations(&'a Arc<DeclarationBlock>),
    Computed(Animated<'a>),
    Both(&'a Arc<DeclarationBlock>, Animated<'a>),
    Starting,
    Anchored {
        animated: Animated<'a>,
        anchoring: &'a crate::anchoring::Anchoring<'a>,
        block: Option<&'a Arc<DeclarationBlock>>,
        customs: Option<&'a Arc<DeclarationBlock>>,
    },
}

#[derive(Clone, Copy)]
struct Around<'a> {
    parent: Option<&'a Arc<ComputedStyle>>,
    root: Option<&'a Arc<ComputedStyle>>,
    parent_box: Option<ParentBox>,
    device: Option<&'a Device>,
}

#[derive(Clone, Debug)]
pub struct Highlight {
    pub style: Arc<ComputedStyle>,
    pub background: bool,
    pub color: bool,
    pub shadow: bool,
    pub color_from_text: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HighlightOf<'a> {
    Selection,
    Custom(&'a str),
}

impl HighlightOf<'_> {
    pub fn pseudo(self) -> Pseudo {
        match self {
            HighlightOf::Selection => Pseudo::Selection,
            HighlightOf::Custom(_) => Pseudo::Highlight,
        }
    }
}

#[derive(Clone, Copy)]
struct Highlighting<'a> {
    of: HighlightOf<'a>,
    above: Option<&'a Highlight>,
    whole: bool,
}

#[derive(Clone, Copy)]
pub struct Surroundings<'a> {
    pub root: Option<&'a Arc<ComputedStyle>>,
    pub device: &'a Device,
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
        self.mark_users(Uses::VIEWPORT.union(Uses::CONTAINER).union(Uses::MEDIA));
        rules_changed
    }

    pub fn set_quirks_mode(&mut self, on: bool) -> bool {
        if on == self.atoms.quirks() {
            return true;
        }
        if !self.tree.is_empty() || self.stylist.has_document_sheets() {
            log::warn!("acss: the document mode was not changed: it has to be set before the first element and style sheet");
            return false;
        }
        self.atoms.set_quirks(on);
        self.selectors = SelectorCache::default();
        true
    }

    fn parse_mode(&self, origin: Origin) -> ParseMode {
        match origin {
            Origin::UserAgent => ParseMode::UserAgent,
            Origin::User | Origin::Author if self.atoms.quirks() => ParseMode::Quirks,
            Origin::User | Origin::Author => ParseMode::Author,
        }
    }

    pub fn quirks_mode(&self) -> bool {
        self.atoms.quirks()
    }

    pub fn set_standard_family(&mut self, name: Option<&str>) -> bool {
        let family = name.map(|name| {
            let families: Vec<Family> = if name.is_empty() { Vec::new() } else { vec![Family::Named(Arc::from(name))] };
            FontFamily(Arc::from(families))
        });
        if family == self.standard_family {
            return false;
        }
        self.standard_family = family;
        self.initial = None;
        self.dirty = true;
        true
    }

    pub fn set_environment(&mut self, name: &str, value: Option<&str>) -> bool {
        if !self.stylist.environment.set(name, value) {
            return false;
        }
        self.cache.forget_substitutions();
        self.mark_users(Uses::ENV);
        self.dirty |= self.stylist.containers_ask(&self.device, |needs| needs.environment);
        true
    }

    pub fn font_metrics_changed(&mut self) {
        self.mark_users(Uses::METRICS);
        self.dirty |= self.stylist.containers_ask(&self.device, |needs| needs.metrics);
    }

    fn mark_users(&mut self, uses: Uses) {
        let users: Vec<NodeId> = self
            .tree
            .iter()
            .filter(|e| e.in_document && e.style.iter().chain(e.pseudo_styles.iter().flat_map(|p| p.iter().flatten())).any(|s| s.uses.intersects(uses)))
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
        self.add_sheet_with(text, origin, media, before, SheetSetup::default())
    }

    pub fn add_sheet_with(&mut self, text: &str, origin: Origin, media: &str, before: Option<SheetId>, setup: SheetSetup<'_>) -> Option<SheetId> {
        if !self.stylist.fits(text.len(), None) {
            log::warn!("acss: a style sheet was refused: the document is at its sheet count or source size limit");
            return None;
        }
        let mode = self.parse_mode(origin);
        let sheet = Stylesheet::parse(text, &mut self.atoms, mode);
        let base = setup.base_url.and_then(|u| url::Url::parse(u).ok()).map(Arc::new);
        let placed = crate::stylist::Placed { base, owner: setup.scope_root, tree: setup.tree, disabled: setup.disabled, captions: false };
        let id = self.stylist.add(sheet, origin, MediaList::parse_text(media), text.len(), before, placed)?;
        self.invalidate_sheet(id, SheetRules::New);
        Some(id)
    }

    pub fn add_captions_sheet(&mut self, text: &str, track: &str) -> Option<SheetId> {
        if !self.stylist.fits(text.len(), None) {
            log::warn!("acss: the style of a caption file was refused: the document is at its sheet count or source size limit");
            return None;
        }
        let mode = self.parse_mode(Origin::Author);
        let sheet = Stylesheet::parse(text, &mut self.atoms, mode).of_captions(track);
        let placed = crate::stylist::Placed { base: None, owner: None, tree: None, disabled: false, captions: true };
        let id = self.stylist.add(sheet, Origin::Author, MediaList::default(), text.len(), None, placed)?;
        self.invalidate_sheet(id, SheetRules::New);
        Some(id)
    }

    pub fn remove_sheet(&mut self, id: SheetId) -> bool {
        self.invalidate_sheet(id, SheetRules::Old);
        self.stylist.remove(id)
    }

    pub fn move_sheet(&mut self, id: SheetId, before: Option<SheetId>) -> bool {
        match self.stylist.is_before(id, before) {
            None => return false,
            Some(true) => return true,
            Some(false) => {}
        }
        self.invalidate_sheet(id, SheetRules::Old);
        self.stylist.move_before(id, before);
        self.invalidate_sheet(id, SheetRules::New);
        true
    }

    pub fn set_sheet_text(&mut self, id: SheetId, text: &str) -> bool {
        if !self.stylist.fits(text.len(), Some(id)) {
            log::warn!("acss: new style sheet text was refused: the document is at its source size limit");
            return false;
        }
        let Some(origin) = self.stylist.sheet_origin(id) else { return false };
        let mode = self.parse_mode(origin);
        let sheet = Stylesheet::parse(text, &mut self.atoms, mode);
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

    pub fn sheet_tree(&self, id: SheetId) -> Option<Option<NodeId>> {
        self.stylist.sheet_tree(id)
    }

    pub fn set_sheet_tree(&mut self, id: SheetId, tree: Option<NodeId>) -> bool {
        match self.stylist.sheet_tree(id) {
            None => return false,
            Some(now) if now == tree => return true,
            Some(_) => {}
        }
        self.invalidate_sheet(id, SheetRules::Old);
        let set = self.stylist.set_tree(id, tree);
        self.invalidate_sheet(id, SheetRules::New);
        set
    }

    pub fn sheet_disabled(&self, id: SheetId) -> Option<bool> {
        self.stylist.disabled(id)
    }

    pub fn set_sheet_disabled(&mut self, id: SheetId, disabled: bool) -> bool {
        match self.stylist.disabled(id) {
            None => return false,
            Some(now) if now == disabled => return true,
            Some(_) => {}
        }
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
        let keyframes = targets.take_keyframes();
        self.restyle_keyframes_users(&keyframes);
        self.pending = true;
        if targets.is_empty() {
            return;
        }
        if let Some(host) = targets.tree {
            if self.tree.get(host).is_some_and(|e| e.in_document) {
                self.mark(host, RESTYLE_SUBTREE);
            }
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
    }

    pub(crate) fn restyle_keyframes_users(&mut self, names: &crate::hash::FastSet<Box<str>>) {
        if names.is_empty() || self.dirty {
            return;
        }
        let uses =
            |style: &ComputedStyle| style.groups.animation_name().0.iter().any(|n| matches!(n, AnimationName::Name(name) if names.contains(name.as_str())));
        let users: Vec<NodeId> = self
            .tree
            .iter()
            .filter(|e| e.in_document)
            .filter(|e| e.style.as_deref().is_some_and(uses) || e.pseudo_styles.as_deref().is_some_and(|all| all.iter().flatten().any(|s| uses(s))))
            .map(|e| e.id)
            .collect();
        for node in users {
            self.mark(node, RESTYLE_SELF);
        }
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

    pub fn registered_syntax(&mut self, name: &str) -> Option<Arc<str>> {
        self.stylist.registry(&self.device)?.get(&Name::new(name)).map(|r| r.syntax_text.clone())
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
        match self.stylist.sheet_base(id) {
            None => return false,
            Some(now) if now == parsed => return true,
            Some(_) => {}
        }
        self.dirty = true;
        self.stylist.set_base(id, parsed)
    }

    pub fn set_sheet_scope_root(&mut self, id: SheetId, root: Option<NodeId>) -> bool {
        match self.stylist.sheet_owner(id) {
            None => return false,
            Some(now) if now == root => return true,
            Some(_) => {}
        }
        self.dirty = true;
        self.stylist.set_owner(id, root)
    }

    pub fn keyframes(&mut self, name: &str) -> Option<Arc<KeyframesRule>> {
        self.stylist.keyframes(&self.device, &self.tree, None, name)
    }

    pub fn styles_part(&mut self, prefix: &str) -> bool {
        self.stylist.styles_part(&self.device, prefix)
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

    pub fn source_size(&self, sizes: &str, auto: Option<f32>) -> f32 {
        crate::stylesheets::sizes::source_size(sizes, auto, &self.device)
    }

    pub fn media_text(&self, query: &str) -> String {
        MediaList::parse_text(query).to_css()
    }

    pub fn set_inline_style(&mut self, node: NodeId, text: Option<&str>) -> Result<(), Error> {
        let mode = self.parse_mode(Origin::Author);
        let block = text.map(|t| Arc::new(DeclarationBlock::parse_in(t, mode)));
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        element.inline = block.filter(|b| !b.is_empty());
        self.mark(node, RESTYLE_DECLARATIONS);
        Ok(())
    }

    pub fn inline_style(&self, node: NodeId) -> Option<&DeclarationBlock> {
        self.tree.get(node).and_then(|e| e.inline.as_deref())
    }

    pub fn set_inline_property(&mut self, node: NodeId, name: &str, value: &str, priority: &str) -> Result<bool, Error> {
        let mode = self.parse_mode(Origin::Author);
        let element = self.tree.get_mut(node).ok_or(Error::UnknownNode)?;
        let mut block = element.inline.as_deref().cloned().unwrap_or_default();
        let changed = block.set_property_in(name, value, priority, mode);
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
        ctx.shadow_host = self.tree.shadow_host_of(node, None);
        let result = matches_element(&mut ctx, &list, node);
        warn_exhausted(&ctx, selectors);
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn match_steps(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<(bool, u32, u32), InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node), &mut nth);
        ctx.shadow_host = self.tree.shadow_host_of(node, None);
        let result = matches_element(&mut ctx, &list, node);
        let (steps, has_steps) = ctx.steps();
        Ok((result, steps, has_steps))
    }

    pub fn closest(&mut self, host: &impl Host, node: NodeId, selectors: &str) -> Result<Option<NodeId>, InvalidSelector> {
        let list = self.selector(selectors)?;
        let mut nth = NthCache::default();
        let mut ctx = Ctx::new(&self.tree, &self.atoms, host, Some(node), &mut nth);
        ctx.shadow_host = self.tree.shadow_host_of(node, None);
        let mut cursor = self.tree.get(node).map(|_| node);
        let mut found = None;
        while let Some(current) = cursor {
            if matches_element(&mut ctx, &list, current) {
                found = Some(current);
                break;
            }
            cursor = self.tree.get(current).filter(|e| !e.shadow_child).and_then(|e| e.parent);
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
            ctx.shadow_host = self.tree.shadow_host_of(*root, None);
            for node in self.tree.light_subtree(*root) {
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

    pub fn take_restyled(&mut self) -> Restyled {
        std::mem::take(&mut self.restyled)
    }

    fn count_restyled(&mut self, node: NodeId) {
        self.stats.elements += 1;
        if let Restyled::These(nodes) = &mut self.restyled {
            if nodes.len() < limits::RESTYLED {
                nodes.push(node);
            } else {
                self.restyled = Restyled::All;
            }
        }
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

    pub const CONTAINER_ROUNDS: u32 = limits::CONTAINER_ROUNDS;
}

fn warn_exhausted<H: Host>(ctx: &Ctx<'_, H>, selectors: &str) {
    if ctx.exhausted {
        log::warn!("acss: matching `{selectors}` ran out of its step budget; the rest counts as not matching");
    }
}
