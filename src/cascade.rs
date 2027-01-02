mod custom;
mod fixups;

use custom::{Customs, compute_typed, customs, font_referenced, read_computed, scope};
pub(crate) use fixups::control_resets;
use fixups::{fixup, fixup_control_line, fixup_line_widths};

use crate::anchoring::Anchoring;
use crate::engine::Highlight;
use crate::hash::FastMap;
use std::cell::Cell;
use std::sync::Arc;

use crate::limits;
use crate::properties::block::parse_property_value;
use crate::properties::custom::CustomDeclaration;
use crate::properties::keywords::{Appearance, TextOrientation, WritingMode};
use crate::properties::registry::Registry;
use crate::properties::substitute::Substitution;
use crate::properties::{CssWide, Declaration, DeclarationBlock, Groups, LonghandId, LonghandSet, PropertyId, Unparsed, WritingAxes, apply, copy};
use crate::selectors::accepted_by_cues;
use crate::source::{AppliedSource, Trace, Won};
use crate::style::{AuthorBox, ComputedStyle};
use crate::stylesheets::Origin;
use crate::stylist::{
    Applied, CONTEXT_OWN, LEVEL_ANIMATION, LEVEL_AUTHOR_IMPORTANT, LEVEL_HINTS, LEVEL_INLINE_IMPORTANT, LEVEL_INLINE_NORMAL, LEVEL_POSITION_TRY,
    LEVEL_TRANSITION, LEVEL_UA_IMPORTANT, LEVEL_USER_IMPORTANT, Priority, context_important, declared_by_author, origin_of,
};
use crate::tree::NodeId;
use crate::values::color::canvas_text;
use crate::values::font::{ComputedFontSize, ComputedLineHeight, FontFace, FontMetrics, MetricsOf, MetricsQuery};
use crate::values::font_features::{AdjustOf, FontSizeAdjustOf};
use crate::values::{AbsoluteColor, Color, Context, Device, Display, ForegroundColor, Uses};

#[derive(Clone)]
pub(crate) struct Inputs<'a> {
    pub applied: Vec<Applied>,
    pub inline: Option<&'a Arc<DeclarationBlock>>,
    pub animation: Option<&'a Arc<DeclarationBlock>>,
    pub animated: Option<Animated<'a>>,
    pub hints: Option<&'a Arc<DeclarationBlock>>,
    pub parent: Option<&'a ComputedStyle>,
    pub root: Option<&'a ComputedStyle>,
    pub initial: &'a ComputedStyle,
    pub device: &'a Device,
    pub is_root: bool,
    pub html_table: bool,
    pub mathml: bool,
    pub legend: bool,
    pub top_layer: bool,
    pub control: Option<Control>,
    pub select_part: SelectPart,
    pub quirks: bool,
    pub parent_box: Option<ParentBox>,
    pub attr: &'a dyn Fn(&str, &str) -> Option<String>,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub calls: Option<&'a dyn crate::functions::Calls>,
    pub tree_of: &'a dyn Fn(AppliedSource) -> Option<NodeId>,
    pub registry: Option<&'a Arc<Registry>>,
    pub base: Option<&'a Arc<url::Url>>,
    pub pseudo: Option<crate::selectors::Pseudo>,
    pub metrics: crate::values::font::MetricsQuery<'a>,
    pub siblings: Option<&'a dyn Fn() -> (u32, u32)>,
    pub random: Option<&'a dyn Fn(crate::values::random::RandomName) -> f64>,
    pub trace: Option<&'a Trace>,
    pub parsed: Option<&'a std::cell::RefCell<ParseCache>>,
    pub container: Option<&'a dyn Fn(bool) -> Option<f32>>,
    pub anchored: Option<(&'a Anchoring<'a>, Option<&'a Arc<DeclarationBlock>>)>,
    pub highlight: Option<Option<&'a Highlight>>,
    pub keyframe: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Control {
    Checkbox,
    Radio,
    InputButton,
    DropDown,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SelectPart {
    Select,
    Picker,
    Inside,
}

impl SelectPart {
    fn is_base(self, parent: Option<&ComputedStyle>, groups: &Groups) -> bool {
        let parent = parent.is_some_and(|p| p.base_select);
        let asked = matches!(groups.appearance(), Appearance::Base | Appearance::BaseSelect);
        match self {
            SelectPart::Select => asked,
            SelectPart::Picker => parent && asked,
            SelectPart::Inside => parent,
        }
    }
}

impl Control {
    pub fn of<'t>(local: &str, attr: impl Fn(&str) -> Option<&'t str>) -> Option<Control> {
        match local {
            "button" | "meter" | "progress" | "textarea" => Some(Control::Other),
            "select" => {
                let is_list = attr("multiple").is_some() || attr("size").and_then(crate::selectors::html_non_negative_integer).is_some_and(|rows| rows > 1);
                Some(if is_list { Control::Other } else { Control::DropDown })
            }
            "input" => {
                const TYPES: [(&str, Option<Control>); 8] = [
                    ("checkbox", Some(Control::Checkbox)),
                    ("radio", Some(Control::Radio)),
                    ("button", Some(Control::InputButton)),
                    ("submit", Some(Control::InputButton)),
                    ("reset", Some(Control::InputButton)),
                    ("file", None),
                    ("hidden", None),
                    ("image", None),
                ];
                let kind = attr("type").unwrap_or_default();
                TYPES.iter().find(|(name, _)| kind.eq_ignore_ascii_case(name)).map_or(Some(Control::Other), |(_, control)| *control)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Animated<'a> {
    pub set: LonghandSet,
    pub groups: &'a Groups,
    pub over_important: LonghandSet,
    pub transitioned: Option<&'a Arc<DeclarationBlock>>,
}

impl Animated<'_> {
    fn wins(&self, id: LonghandId, pick: &Pick) -> bool {
        if self.over_important.contains(id) {
            return true;
        }
        self.set.contains(id) && !matches!(pick, Pick::Decided(item) if item.priority.level > LEVEL_ANIMATION)
    }
}

type Parsed = Option<Arc<[Declaration]>>;

type SubstitutionKey = (usize, Option<LonghandId>);

#[derive(Default)]
pub(crate) struct ParseCache {
    map: FastMap<(PropertyId, crate::properties::ParseMode, Box<str>), Parsed>,
    substituted: crate::hash::FastMap<SubstitutionKey, Vec<Substituted>>,
    substituted_len: usize,
    owned: crate::hash::FastMap<u64, Arc<Unparsed>>,
    registry: Option<Arc<Registry>>,
    #[cfg(test)]
    pub stats: SubstitutionStats,
}

#[cfg(test)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SubstitutionStats {
    pub hits: u64,
    pub misses: u64,
    pub rejected: u64,
    pub stored: u64,
    pub uncacheable: u64,
}

struct Substituted {
    _unparsed: Arc<Unparsed>,
    lookups: Vec<crate::properties::substitute::Lookup>,
    cost: usize,
    decls: Parsed,
}

impl ParseCache {
    pub fn clear(&mut self) {
        self.map.clear();
        self.substituted.clear();
        self.substituted_len = 0;
        self.owned.clear();
    }

    fn for_registry(&mut self, registry: Option<&Arc<Registry>>) {
        let same = match (registry, &self.registry) {
            (None, None) => true,
            (Some(now), Some(held)) => Arc::ptr_eq(now, held),
            _ => false,
        };
        if !same {
            self.clear();
            self.registry = registry.cloned();
        }
    }

    fn representative(&mut self, unparsed: &Arc<Unparsed>) -> Arc<Unparsed> {
        use std::hash::{Hash, Hasher};
        let namespaces = unparsed.namespaces.as_ref().map_or(0, |n| Arc::as_ptr(n) as usize);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&unparsed.css, unparsed.shorthand, unparsed.mode, namespaces).hash(&mut hasher);
        let key = hasher.finish();
        match self.owned.get(&key) {
            Some(found)
                if found.css == unparsed.css
                    && found.shorthand == unparsed.shorthand
                    && found.mode == unparsed.mode
                    && found.namespaces.as_ref().map_or(0, |n| Arc::as_ptr(n) as usize) == namespaces =>
            {
                found.clone()
            }
            Some(_) => unparsed.clone(),
            None => {
                if self.owned.len() >= limits::PARSE_CACHE {
                    self.owned.clear();
                }
                self.owned.insert(key, unparsed.clone());
                unparsed.clone()
            }
        }
    }

    fn store(&mut self, key: SubstitutionKey, entry: Option<Substituted>) {
        let Some(entry) = entry else {
            #[cfg(test)]
            {
                self.stats.uncacheable += 1;
            }
            return;
        };
        if self.substituted_len >= limits::SUBSTITUTION_CACHE {
            self.substituted.clear();
            self.substituted_len = 0;
        }
        let variants = self.substituted.entry(key).or_default();
        if variants.len() >= limits::SUBSTITUTION_VARIANTS {
            variants.remove(0);
        } else {
            self.substituted_len += 1;
        }
        variants.push(entry);
        #[cfg(test)]
        {
            self.stats.stored += 1;
        }
    }

    fn find(&mut self, key: &SubstitutionKey, budget: usize, agrees: impl Fn(&[crate::properties::substitute::Lookup]) -> bool) -> Option<(usize, Parsed)> {
        let variants = self.substituted.get(key);
        let hit = variants.and_then(|variants| variants.iter().find(|v| v.cost <= budget && agrees(&v.lookups))).map(|v| (v.cost, v.decls.clone()));
        #[cfg(test)]
        {
            self.stats.hits += u64::from(hit.is_some());
            self.stats.misses += u64::from(hit.is_none());
            self.stats.rejected += u64::from(variants.is_some() && hit.is_none());
        }
        hit
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Floor {
    Open,
    BelowOrigin(Origin),
    BelowLayer(Origin, u8, (u8, u32)),
    Below(Priority),
}

fn layer_rank(p: &Priority) -> (u8, u32) {
    match p.level {
        LEVEL_HINTS => (0, 0),
        LEVEL_INLINE_NORMAL | LEVEL_INLINE_IMPORTANT => (2, 0),
        LEVEL_POSITION_TRY => (3, 0),
        LEVEL_ANIMATION | LEVEL_TRANSITION => (4, 0),
        LEVEL_AUTHOR_IMPORTANT | LEVEL_USER_IMPORTANT | LEVEL_UA_IMPORTANT => (1, u32::MAX - p.layer),
        _ => (1, p.layer),
    }
}

impl Floor {
    fn accepts(self, p: &Priority) -> bool {
        match self {
            Floor::Open => true,
            Floor::BelowOrigin(o) => origin_of(p.level) < o,
            Floor::BelowLayer(o, context, rank) => {
                let origin = origin_of(p.level);
                origin < o || (origin == o && (p.tree_context() != context || layer_rank(p) < rank))
            }
            Floor::Below(rule) => *p < rule,
        }
    }
}

#[derive(Clone, Copy)]
enum Pick<'a> {
    Undecided(Floor),
    Decided(&'a Item<'a>),
    Unset,
}

impl<'a> Pick<'a> {
    fn below(wide: CssWide, p: &Priority) -> Pick<'a> {
        match wide {
            CssWide::RevertLayer => Pick::Undecided(Floor::BelowLayer(origin_of(p.level), p.tree_context(), layer_rank(p))),
            CssWide::RevertRule => Pick::Undecided(Floor::Below(*p)),
            _ => match origin_of(p.level) {
                Origin::UserAgent => Pick::Unset,
                origin => Pick::Undecided(Floor::BelowOrigin(origin)),
            },
        }
    }

    fn offer(&mut self, item: &'a Item<'a>) {
        let Pick::Undecided(floor) = *self else { return };
        if !floor.accepts(&item.priority) {
            return;
        }
        match item.decl {
            Declaration::Wide(_, wide @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule))
            | Declaration::Custom(_, CustomDeclaration::Wide(wide @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule))) => {
                *self = Pick::below(*wide, &item.priority)
            }
            _ => *self = Pick::Decided(item),
        }
    }

    fn get(self) -> Option<&'a Declaration> {
        match self {
            Pick::Decided(item) => Some(item.decl),
            _ => None,
        }
    }
}

struct Item<'a> {
    decl: &'a Declaration,
    priority: Priority,
    base: Option<&'a url::Url>,
    from: u32,
}

struct Sequence<'a> {
    items: Vec<Item<'a>>,
    applied: &'a [Applied],
}

impl<'a> Sequence<'a> {
    fn new(applied: &'a [Applied], document: Option<&'a url::Url>) -> Sequence<'a> {
        let mut items = Vec::with_capacity(applied.iter().map(|a| a.block.entries().len()).sum());
        for (from, a) in applied.iter().enumerate() {
            let from = u32::try_from(from).unwrap_or(u32::MAX);
            let base = a.base.as_deref().or(document);
            let accepted = a.cue.then(accepted_by_cues);
            let accepts = |decl: &Declaration| accepted.is_none_or(|set| decl.longhand().is_none_or(|id| set.contains(id)));
            for entry in a.block.entries().iter().rev() {
                if entry.important == a.important && accepts(&entry.decl) {
                    items.push(Item { decl: &entry.decl, priority: a.priority, base, from });
                }
            }
        }
        Sequence { items, applied }
    }

    fn source_of(&self, item: &Item) -> AppliedSource {
        self.applied.get(item.from as usize).map_or(AppliedSource::INLINE, |a| a.source)
    }
}

pub(crate) struct Surroundings<'a> {
    pub device: &'a Device,
    pub parent: Option<&'a ComputedStyle>,
    pub root: Option<&'a ComputedStyle>,
    pub initial: Option<&'a ComputedStyle>,
    pub is_root: bool,
    pub quirks: bool,
    pub metrics: MetricsQuery<'a>,
    pub siblings: Option<&'a dyn Fn() -> (u32, u32)>,
    pub random: Option<&'a dyn Fn(crate::values::random::RandomName) -> f64>,
    pub container: Option<&'a dyn Fn(bool) -> Option<f32>>,
    pub anchors: Option<&'a Anchoring<'a>>,
}

impl<'a> Inputs<'a> {
    fn surroundings(&self) -> Surroundings<'a> {
        Surroundings {
            device: self.device,
            parent: self.parent,
            root: self.root,
            initial: Some(self.initial),
            is_root: self.is_root,
            quirks: self.quirks,
            metrics: self.metrics,
            siblings: self.siblings,
            random: self.random,
            container: self.container,
            anchors: self.anchored.map(|(anchors, _)| anchors),
        }
    }
}

pub(crate) fn settled<T>(around: &Surroundings, groups: &Groups, then: impl FnOnce(&Context) -> T) -> T {
    let source = Metrics::new(around, groups);
    let metrics = |which: MetricsOf| source.get(which);
    then(&context(around, groups, &metrics))
}

fn face(groups: &Groups) -> (FontFace, f32) {
    let variations = match &groups.font_variation_settings().0 {
        crate::values::font_features::SettingsOf::Normal => Vec::new(),
        crate::values::font_features::SettingsOf::List(list) => list.clone(),
    };
    let face = FontFace {
        family: groups.font_family().clone(),
        weight: groups.font_weight().0,
        style: *groups.font_style(),
        width: groups.font_width().0,
        variations,
        size_adjust: match groups.font_size_adjust() {
            FontSizeAdjustOf::Metric(metric, AdjustOf::Number(ratio)) => Some((metric, *ratio)),
            FontSizeAdjustOf::None | FontSizeAdjustOf::Metric(_, AdjustOf::FromFont) => None,
        },
    };
    (face, groups.font_size().px)
}

fn stands(groups: &Groups) -> (WritingMode, TextOrientation) {
    (*groups.writing_mode(), *groups.text_orientation())
}

struct Metrics<'a> {
    own: (FontFace, f32),
    stands: (WritingMode, TextOrientation),
    parent: Option<&'a ComputedStyle>,
    root: Option<&'a ComputedStyle>,
    query: MetricsQuery<'a>,
    found: [Cell<Option<FontMetrics>>; 4],
}

impl<'a> Metrics<'a> {
    fn new(inputs: &Surroundings<'a>, groups: &Groups) -> Self {
        let root = if inputs.is_root { None } else { inputs.root };
        Metrics { own: face(groups), stands: stands(groups), parent: inputs.parent.or(inputs.initial), root, query: inputs.metrics, found: Default::default() }
    }

    fn get(&self, which: MetricsOf) -> FontMetrics {
        let (index, other) = match which {
            MetricsOf::Own => (0, None),
            MetricsOf::Parent => (1, Some(self.parent)),
            MetricsOf::Root => (2, self.root.map(Some)),
            MetricsOf::OwnUnadjusted => (3, None),
        };
        let Some(slot) = self.found.get(index) else { return FontMetrics::default() };
        if let Some(found) = slot.get() {
            return found;
        }
        let metrics = match other {
            None => {
                let (face, size) = &self.own;
                let found = match which {
                    MetricsOf::OwnUnadjusted => (self.query)(&FontFace { size_adjust: None, ..face.clone() }, *size),
                    _ => (self.query)(face, *size),
                };
                let found = found.unwrap_or_default();
                found.along_lines(self.own.1, self.stands.0, self.stands.1)
            }
            Some(None) => FontMetrics::default(),
            Some(Some(style)) => {
                let (face, size) = face(&style.groups);
                let (mode, orientation) = stands(&style.groups);
                (self.query)(&face, size).unwrap_or_default().along_lines(size, mode, orientation)
            }
        };
        slot.set(Some(metrics));
        metrics
    }
}

fn context<'a>(inputs: &Surroundings<'a>, groups: &Groups, metrics: &'a dyn Fn(MetricsOf) -> FontMetrics) -> Context<'a> {
    let (device, parent, root, is_root) = (inputs.device, inputs.parent, inputs.root, inputs.is_root);
    let parent_size = parent.map_or_else(|| ComputedFontSize::initial(&device.fonts), |p| *p.groups.font_size());
    let parent_lh = parent.map_or(ComputedLineHeight::Normal, |p| *p.groups.line_height());
    let font = *groups.font_size();
    let lh = *groups.line_height();
    let (root_font, root_lh) = match (is_root, root) {
        (true, _) | (false, None) => (font, lh),
        (false, Some(r)) => (*r.groups.font_size(), *r.groups.line_height()),
    };
    Context {
        device,
        font_size: font.px,
        parent_font_size: parent_size.px,
        root_font_size: root_font.px,
        em: font.specified,
        parent_em: parent_size.specified,
        rem: root_font.specified,
        line_height: lh,
        parent_line_height: parent_lh,
        root_line_height: root_lh,
        for_font_size: false,
        for_line_height: false,
        is_root: is_root || root.is_none(),
        dark: device.is_dark(groups.color_scheme()),
        parent_color: parent.map_or(crate::values::AbsoluteColor::BLACK, |p| *p.color()),
        font: crate::values::font::FontContext {
            parent_weight: parent.map_or(400.0, |p| p.groups.font_weight().0),
            parent_size,
            parent_monospace: parent.is_some_and(|p| p.groups.font_family().is_monospace()),
            monospace: groups.font_family().is_monospace(),
            parent_math_depth: parent.map_or(0, |p| p.groups.math_depth().0),
            parent_math_compact: parent.is_some_and(|p| *p.groups.math_style() == crate::properties::keywords::MathStyle::Compact),
            math_depth: groups.math_depth().0,
            quirks: inputs.quirks,
        },
        uses: Cell::new(Uses::default()),
        base: Cell::new(None),
        metrics: Some(metrics),
        siblings: inputs.siblings,
        random: inputs.random,
        axes: WritingAxes::new(*groups.writing_mode(), *groups.direction()),
        container: inputs.container,
        anchors: inputs.anchors,
    }
}

struct Applier<'a> {
    inputs: &'a Inputs<'a>,
    customs: &'a Customs<'a>,
    budget: usize,
    revert_steps: usize,
    uses: Uses,
    substituted: Option<(*const Unparsed, Parsed)>,
    source: AppliedSource,
    animation_tree: Option<NodeId>,
    author: AuthorBox,
}

impl Inputs<'_> {
    fn highlights(&self, target: LonghandId) -> bool {
        self.highlight.is_some() && self.pseudo.and_then(|p| p.accepted()).is_some_and(|accepted| accepted.contains(target))
    }

    fn inherit_highlight(&self, groups: &mut Groups, target: LonghandId) {
        let above = self.highlight.flatten();
        let from_text = target == LonghandId::Color && above.is_none_or(|h| h.color_from_text);
        if target == LonghandId::Color
            && let Some(trace) = self.trace
        {
            trace.color_from_text.set(from_text);
        }
        let from = match above {
            _ if from_text => self.parent.unwrap_or(self.initial),
            Some(above) => &above.style,
            None => self.initial,
        };
        copy(groups, target, &from.groups);
    }
}

impl Applier<'_> {
    fn wide(&mut self, groups: &mut Groups, target: LonghandId, wide: CssWide) {
        if self.inputs.highlights(target) {
            if wide != CssWide::Initial {
                return self.inputs.inherit_highlight(groups, target);
            }
            if let Some(trace) = self.inputs.trace.filter(|_| target == LonghandId::Color) {
                trace.color_from_text.set(false);
            }
        }
        let inherit = match wide {
            CssWide::Inherit => true,
            CssWide::Initial => false,
            _ => target.inherited(),
        };
        if target == LonghandId::Color && (!inherit || self.inputs.parent.is_none()) {
            self.initial_color(groups);
            return;
        }
        if inherit && !target.inherited() && self.inputs.parent.is_some() {
            self.uses = self.uses.union(Uses::PARENT_RESET);
        }
        let from = if inherit { self.inputs.parent.unwrap_or(self.inputs.initial) } else { self.inputs.initial };
        if target == LonghandId::AnimationName {
            self.animation_tree = from.animation_tree;
        }
        copy(groups, target, &from.groups);
    }

    fn initial_color(&mut self, groups: &mut Groups) {
        self.uses = self.uses.union(Uses::COLOR_SCHEME);
        let color = canvas_text(self.inputs.device.is_dark(groups.color_scheme()));
        if *groups.color() != color {
            Arc::make_mut(&mut groups.inherited_text).color = color;
        }
    }

    fn substitute(&mut self, unparsed: &Arc<Unparsed>, declared: LonghandId, cx: &Context, color: &AbsoluteColor) -> Parsed {
        if let Some((key, decls)) = &self.substituted
            && std::ptr::eq(*key, &**unparsed)
        {
            return decls.clone();
        }
        let decls = self.substitute_all(unparsed, declared, cx, color);
        self.substituted = Some((Arc::as_ptr(unparsed), decls.clone()));
        decls
    }

    fn substitute_all(&mut self, unparsed: &Arc<Unparsed>, declared: LonghandId, cx: &Context, color: &AbsoluteColor) -> Parsed {
        let scope = scope(self.inputs);
        let resolve = |calc: &crate::values::calc::Calc| match calc.compute(cx) {
            crate::values::calc::Node::Leaf(leaf) if leaf.unit == crate::values::calc::Unit::Number => Some(leaf.value),
            _ => None,
        };
        let measure = |then: &mut dyn FnMut(&Context, &AbsoluteColor)| then(cx, color);
        let mut sub = Substitution::new(&self.customs.inherited, self.customs.own.as_deref(), &scope, self.budget, self.customs.taint.as_deref())
            .with_namespaces(unparsed.namespaces.clone())
            .called_from(self.inputs.calls.and_then(|_| (self.inputs.tree_of)(self.source)))
            .declared_by(unparsed.shorthand.map_or(declared.name(), |s| s.name()))
            .with_resolver(&resolve)
            .measured_by(&measure)
            .recording();
        let cache = self.inputs.parsed;
        if let Some(Ok(mut cache)) = cache.map(|c| c.try_borrow_mut()) {
            cache.for_registry(self.inputs.registry);
        }
        let representative = match cache.map(|c| c.try_borrow_mut()) {
            Some(Ok(mut cache)) if self.source == AppliedSource::INLINE => cache.representative(unparsed),
            _ => unparsed.clone(),
        };
        let key = (Arc::as_ptr(&representative) as usize, unparsed.shorthand.is_none().then_some(declared));
        if let Some(cache) = cache
            && let Ok(mut cache) = cache.try_borrow_mut()
            && let Some((cost, decls)) = cache.find(&key, self.budget, |lookups| sub.agrees_with(lookups))
        {
            self.budget -= cost;
            return decls;
        }
        let text = sub.run(&unparsed.css);
        self.uses = self.uses.union(cx.uses.get());
        let cost = self.budget.saturating_sub(sub.budget);
        self.budget = sub.budget;
        let text = text?;
        let decls = if sub.taints_a_url(&text) { None } else { self.parse_substituted(unparsed, declared, &text) };
        if let Some(cache) = cache
            && let Ok(mut cache) = cache.try_borrow_mut()
        {
            let cacheable = sub.cacheable() && text.len() <= limits::PARSE_CACHE_TEXT;
            let entry = sub.lookups.take().filter(|_| cacheable).map(|lookups| Substituted { _unparsed: representative, lookups, cost, decls: decls.clone() });
            cache.store(key, entry);
        }
        decls
    }

    fn parse_substituted(&self, unparsed: &Unparsed, declared: LonghandId, text: &str) -> Parsed {
        let id = match unparsed.shorthand {
            Some(s) => PropertyId::Shorthand(s),
            None => PropertyId::Longhand(declared),
        };
        let parse = |text: &str| -> Parsed {
            let mut parser = cssparser::Parser::new(text);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            parser.parse_entirely(|p| parse_property_value(&id, p, unparsed.mode)).ok().map(Arc::from)
        };
        let Some(cache) = self.inputs.parsed.filter(|_| text.len() <= limits::PARSE_CACHE_TEXT) else { return parse(text) };
        let Ok(mut cache) = cache.try_borrow_mut() else { return parse(text) };
        let key = (id.clone(), unparsed.mode, Box::<str>::from(text));
        if let Some(found) = cache.map.get(&key) {
            return found.clone();
        }
        let parsed = parse(text);
        if cache.map.len() >= limits::PARSE_CACHE {
            cache.map.clear();
        }
        cache.map.insert(key, parsed.clone());
        parsed
    }

    fn apply(&mut self, groups: &mut Groups, target: LonghandId, decl: &Declaration, cx: &Context) -> Option<CssWide> {
        match decl {
            Declaration::Wide(_, w) => self.wide(groups, target, *w),
            Declaration::Unparsed(declared, u) => {
                let decls = self.substitute(u, *declared, cx, groups.color());
                match decls.as_deref().and_then(|decls| decls.iter().find(|d| d.longhand() == Some(*declared))) {
                    Some(Declaration::Wide(_, w @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule))) => return Some(*w),
                    Some(Declaration::Wide(_, w)) => self.wide(groups, target, *w),
                    Some(Declaration::Unparsed(..)) | None => self.wide(groups, target, CssWide::Unset),
                    Some(d) if d.anchor_unresolvable(cx) => self.wide(groups, target, CssWide::Unset),
                    Some(d) => self.typed(groups, target, d, cx),
                }
            }
            Declaration::Custom(..) => {}
            typed if typed.anchor_unresolvable(cx) => self.wide(groups, target, CssWide::Unset),
            typed => self.typed(groups, target, typed, cx),
        }
        self.uses = self.uses.union(cx.uses.get());
        None
    }

    fn typed(&mut self, groups: &mut Groups, target: LonghandId, decl: &Declaration, cx: &Context) {
        if let Some(trace) = self.inputs.trace.filter(|_| target == LonghandId::Color) {
            trace.color_from_text.set(matches!(decl, Declaration::Color(ForegroundColor(Color::CurrentColor))));
        }
        if target == LonghandId::AnimationName {
            self.animation_tree = (self.inputs.tree_of)(self.source);
        }
        apply(groups, target, decl, cx);
    }

    fn settle<'s>(
        &mut self,
        groups: &mut Groups,
        target: LonghandId,
        mut pick: Pick<'s>,
        seq: &'s Sequence<'s>,
        aims: &dyn Fn(&Declaration) -> bool,
        cx: &Context<'s>,
    ) -> bool {
        let mut reverts = 0;
        loop {
            match pick {
                Pick::Decided(item) => {
                    cx.base.set(item.base);
                    self.source = seq.source_of(item);
                    let Some(wide) = self.apply(groups, target, item.decl, cx) else {
                        if declared_by_author(item.priority.level) {
                            self.author.note(target);
                        }
                        if let Some(trace) = self.inputs.trace
                            && let Some(applied) = seq.applied.get(item.from as usize)
                        {
                            let mut value = String::new();
                            item.decl.value_css(&mut value);
                            trace.record(target, Won { source: applied.source, important: applied.important, value });
                        }
                        return true;
                    };
                    if reverts == limits::VAR_REVERTS || self.revert_steps < seq.items.len() {
                        self.wide(groups, target, CssWide::Unset);
                        return true;
                    }
                    reverts += 1;
                    self.revert_steps -= seq.items.len();
                    pick = Pick::below(wide, &item.priority);
                    for candidate in seq.items.iter().filter(|i| aims(i.decl)) {
                        pick.offer(candidate);
                    }
                }
                Pick::Unset => {
                    self.wide(groups, target, CssWide::Unset);
                    return false;
                }
                Pick::Undecided(_) => return false,
            }
        }
    }
}

pub(crate) fn cascade(mut inputs: Inputs) -> ComputedStyle {
    if inputs.applied.iter().any(|a| a.base_select) {
        let applied = std::mem::take(&mut inputs.applied);
        let others = applied.iter().filter(|a| !a.base_select).cloned().collect();
        let is_base = match inputs.select_part {
            SelectPart::Inside => inputs.parent.is_some_and(|p| p.base_select),
            SelectPart::Select | SelectPart::Picker => cascade_applied(Inputs { applied: Vec::clone(&others), trace: None, ..inputs.clone() }).base_select,
        };
        inputs.applied = if is_base { applied } else { others };
    }
    cascade_applied(inputs)
}

fn cascade_applied(mut inputs: Inputs) -> ComputedStyle {
    if let Some(h) = inputs.hints {
        inputs.applied.push(Applied {
            priority: Priority { context: CONTEXT_OWN, level: LEVEL_HINTS, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: h.clone(),
            base: None,
            base_select: false,
            cue: false,
            source: AppliedSource::HINTS,
        });
    }
    if let Some(i) = inputs.inline {
        inputs.applied.push(Applied {
            priority: Priority { context: CONTEXT_OWN, level: LEVEL_INLINE_NORMAL, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: i.clone(),
            base: None,
            base_select: false,
            cue: false,
            source: AppliedSource::INLINE,
        });
        if i.has_important() {
            inputs.applied.push(Applied {
                priority: Priority { context: context_important(CONTEXT_OWN), level: LEVEL_INLINE_IMPORTANT, layer: 0, specificity: 0, proximity: 0, order: 0 },
                important: true,
                block: i.clone(),
                base: None,
                base_select: false,
                cue: false,
                source: AppliedSource::INLINE,
            });
        }
    }
    if let Some(a) = inputs.animation {
        inputs.applied.push(Applied {
            priority: Priority { context: CONTEXT_OWN, level: LEVEL_ANIMATION, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: a.clone(),
            base: None,
            base_select: false,
            cue: false,
            source: AppliedSource::ANIMATION,
        });
    }
    if let Some(block) = inputs.animated.and_then(|a| a.transitioned) {
        inputs.applied.push(Applied {
            priority: Priority { context: context_important(CONTEXT_OWN), level: LEVEL_TRANSITION, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: block.clone(),
            base: None,
            base_select: false,
            cue: false,
            source: AppliedSource::TRANSITION,
        });
    }
    if let Some((_, Some(block))) = inputs.anchored {
        inputs.applied.push(Applied {
            priority: Priority { context: CONTEXT_OWN, level: LEVEL_POSITION_TRY, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: block.clone(),
            base: None,
            base_select: false,
            cue: false,
            source: AppliedSource::POSITION_TRY,
        });
    }
    let mut applied = std::mem::take(&mut inputs.applied);
    applied.sort_by_key(|a| std::cmp::Reverse(a.priority));
    let mut seq = Sequence::new(&applied, inputs.base.map(|b| &**b));
    if let Some(accepted) = inputs.pseudo.and_then(|p| p.accepted()) {
        seq.items.retain(|item| item.decl.longhand().is_none_or(|id| accepted.contains(id)));
    }
    let around = inputs.surroundings();
    let mut inherited = inputs.initial.groups.clone();
    inherited.inherit_from(&inputs.parent.unwrap_or(inputs.initial).groups, &inputs.initial.groups);
    if inputs.highlight.is_some() {
        for id in inputs.pseudo.and_then(|p| p.accepted()).unwrap_or(&LonghandSet::EMPTY).iter() {
            inputs.inherit_highlight(&mut inherited, id);
        }
    }

    let mut early: [Pick; LonghandId::COUNT] = [Pick::Undecided(Floor::Open); LonghandId::COUNT];
    for item in &seq.items {
        if let Some(id) = item.decl.longhand()
            && LonghandSet::EARLY.contains(id)
            && let Some(slot) = early.get_mut(id.index())
        {
            slot.offer(item);
        }
    }
    let mut supposed = inherited.clone();
    let mut retried = false;
    let (mut custom, mut groups, mut state, mut typed_changed) = loop {
        let mut groups = inherited.clone();
        let mut budget = limits::VAR_ELEMENT;
        let (mut custom, asked, asked_uses) = {
            let (asked, uses) = (Cell::new(false), Cell::new(Uses::default()));
            let measure = |then: &mut dyn FnMut(&Context, &AbsoluteColor)| {
                asked.set(true);
                settled(&around, &supposed, |cx| {
                    then(cx, supposed.color());
                    uses.set(uses.get().union(cx.uses.get()));
                });
            };
            let custom = customs(&seq, &inputs, &mut budget, &measure);
            (custom, asked.get(), uses.get())
        };

        let mut font_uses = asked_uses;
        let mut typed_changed = false;
        let for_fonts = font_referenced(&seq, &custom, inputs.calls, inputs.tree_of);
        if !for_fonts.is_empty() {
            let (fonts, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut custom.typed).into_iter().partition(|(name, _)| for_fonts.contains(name));
            custom.typed = fonts;
            let source = Metrics::new(&around, &groups);
            let metrics = |which: MetricsOf| source.get(which);
            let mut cx = context(&around, &groups, &metrics);
            cx.for_font_size = true;
            let color = *groups.color();
            typed_changed = compute_typed(&mut custom, &inputs, &cx, &color, &mut budget);
            font_uses = font_uses.union(cx.uses.get());
            custom.typed = rest;
        }

        let mut applier = Applier {
            inputs: &inputs,
            customs: &custom,
            budget,
            revert_steps: limits::VAR_REVERT_STEPS,
            uses: font_uses,
            substituted: None,
            source: AppliedSource::INLINE,
            animation_tree: None,
            author: AuthorBox::default(),
        };
        for id in LonghandSet::EARLY.iter() {
            let pick = early.get(id.index()).copied().unwrap_or(Pick::Unset);
            if let Some(animated) = inputs.animated
                && animated.wins(id, &pick)
            {
                copy(&mut groups, id, animated.groups);
                continue;
            }
            if (id == LonghandId::FontSize && custom.cycles.font_size) || (id == LonghandId::LineHeight && custom.cycles.line_height) {
                applier.wide(&mut groups, id, CssWide::Unset);
                continue;
            }
            if matches!(pick, Pick::Undecided(_)) && id != LonghandId::FontSize {
                if id == LonghandId::Color && inputs.parent.is_none() {
                    applier.initial_color(&mut groups);
                }
                continue;
            }
            let source = Metrics::new(&around, &groups);
            let metrics = |which: MetricsOf| source.get(which);
            let mut cx = context(&around, &groups, &metrics);
            if id.name().starts_with("font-") {
                cx.for_font_size = true;
            }
            if id == LonghandId::FontSize {
                cx.font_size = cx.parent_font_size;
                cx.em = cx.parent_em;
            }
            if id == LonghandId::LineHeight {
                cx.for_line_height = true;
            }
            let applied = applier.settle(&mut groups, id, pick, &seq, &|d| d.longhand() == Some(id), &cx);
            if !applied && id == LonghandId::FontSize {
                let rebased = groups.font_size().rebased(&cx.font, &inputs.device.fonts);
                if rebased != *groups.font_size() {
                    Arc::make_mut(&mut groups.font).font_size = rebased;
                }
            }
        }
        let state = (applier.budget, applier.revert_steps, applier.uses);
        let measured_otherwise =
            asked && (groups.font != supposed.font || groups.line_height() != supposed.line_height() || groups.color() != supposed.color());
        if !measured_otherwise || retried {
            break (custom, groups, state, typed_changed);
        }
        retried = true;
        supposed = groups;
    };
    let axes = WritingAxes::new(*groups.writing_mode(), *groups.direction());
    if !custom.typed.is_empty() || typed_changed {
        let source = Metrics::new(&around, &groups);
        let metrics = |which: MetricsOf| source.get(which);
        let cx = context(&around, &groups, &metrics);
        let color = *groups.color();
        typed_changed |= compute_typed(&mut custom, &inputs, &cx, &color, &mut state.0);
        if typed_changed {
            read_computed(&mut custom, &inputs, &|then| then(&cx, &color));
        }
        state.2 = state.2.union(cx.uses.get());
    }
    let mut applier = Applier {
        inputs: &inputs,
        customs: &custom,
        budget: state.0,
        revert_steps: state.1,
        uses: state.2,
        substituted: None,
        source: AppliedSource::INLINE,
        animation_tree: None,
        author: AuthorBox::default(),
    };

    let mut rest: [Pick; LonghandId::COUNT] = [Pick::Undecided(Floor::Open); LonghandId::COUNT];
    let mut touched = LonghandSet::default();
    for item in &seq.items {
        let Some(id) = item.decl.longhand() else { continue };
        if LonghandSet::EARLY.contains(id) {
            continue;
        }
        let physical = axes.to_physical(id);
        if let Some(slot) = rest.get_mut(physical.index()) {
            slot.offer(item);
            touched.insert(physical);
        }
    }
    if let Some(animated) = inputs.animated {
        touched = touched.union(&animated.set).union(&animated.over_important);
    }
    let source = Metrics::new(&around, &groups);
    let metrics = |which: MetricsOf| source.get(which);
    let cx = context(&around, &groups, &metrics);
    let mut font_cx = context(&around, &groups, &metrics);
    font_cx.for_font_size = true;
    let first = [LonghandId::PositionAnchor, LonghandId::PositionArea];
    let anchors = inputs.anchored.map(|(anchors, _)| anchors);
    let in_order = first.into_iter().filter(|id| touched.contains(*id)).chain(touched.iter().filter(|id| !first.contains(id)));
    let mut placed = false;
    for id in in_order {
        if LonghandSet::EARLY.contains(id) || LonghandSet::LOGICAL.contains(id) {
            continue;
        }
        if let Some(anchors) = anchors {
            if !placed && !first.contains(&id) {
                placed = true;
                anchors.settle(&groups, axes);
            }
            anchors.aim(id);
        }
        let pick = rest.get(id.index()).copied().unwrap_or(Pick::Unset);
        let animated = inputs.animated.filter(|a| a.wins(id, &pick));
        if animated.is_none() || AuthorBox::tracks(id) {
            let cx = if id.name().starts_with("font-") { &font_cx } else { &cx };
            cx.uses.set(Uses::default());
            let aims = |d: &Declaration| d.longhand().is_some_and(|l| !LonghandSet::EARLY.contains(l) && axes.to_physical(l) == id);
            applier.settle(&mut groups, id, pick, &seq, &aims, cx);
        }
        if let Some(animated) = animated {
            copy(&mut groups, id, animated.groups);
        }
    }
    let (uses, author, animation_tree) = (applier.uses, applier.author, applier.animation_tree);

    if let Some(anchors) = anchors {
        anchors.flip(&mut groups);
    }
    let original_display = fixup(&mut groups, &inputs);
    fixup_control_line(&mut groups, inputs.control, author);
    let parent_zoom = inputs.parent.map_or(1.0, ComputedStyle::effective_zoom);
    if !inputs.keyframe {
        let zoom = crate::style::effective_zoom(parent_zoom, &groups);
        fixup_line_widths(&mut groups, zoom, inputs.device.dppx);
    }
    let dark = inputs.device.is_dark(groups.color_scheme());
    let base_select = inputs.select_part.is_base(inputs.parent, &groups);
    let in_ruby = groups.display().goes_on_with_ruby(inputs.parent_box.is_some_and(|b| b.in_ruby));
    ComputedStyle {
        groups,
        custom: custom.inherited,
        custom_own: custom.own,
        custom_taint: custom.taint,
        registry: inputs.registry.cloned(),
        axes,
        uses,
        parent_zoom,
        is_root: inputs.is_root,
        original_display,
        author,
        dark,
        base_select,
        in_ruby,
        animates: Default::default(),
        animation_tree,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ParentBox {
    pub display: Display,
    pub writing_mode: crate::properties::keywords::WritingMode,
    pub in_ruby: bool,
}

impl ParentBox {
    pub fn of(style: &ComputedStyle) -> ParentBox {
        ParentBox { display: *style.groups.display(), writing_mode: *style.groups.writing_mode(), in_ruby: style.in_ruby }
    }
}
