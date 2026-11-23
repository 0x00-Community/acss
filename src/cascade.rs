use crate::hash::{FastMap, FastSet};
use std::cell::Cell;
use std::sync::Arc;

use crate::limits;
use crate::properties::block::parse_property_value;
use crate::properties::custom::{CustomDeclaration, Name};
use crate::properties::keywords::{Float, Position};
use crate::properties::registry::Registry;
use crate::properties::substitute::{Scope, Substitution, Taint, resolve_customs};
use crate::properties::{CssWide, Declaration, DeclarationBlock, Groups, LonghandId, LonghandSet, PropertyId, Unparsed, WritingAxes, apply, copy};
use crate::source::{AppliedSource, Trace, Won};
use crate::style::{ComputedStyle, CustomMap};
use crate::stylesheets::Origin;
use crate::stylist::{
    Applied, LEVEL_ANIMATION, LEVEL_AUTHOR_IMPORTANT, LEVEL_HINTS, LEVEL_INLINE_IMPORTANT, LEVEL_INLINE_NORMAL, LEVEL_UA_IMPORTANT, LEVEL_USER_IMPORTANT,
    Priority, origin_of,
};
use crate::values::display::Inside;
use crate::values::font::{ComputedLineHeight, FontFace, FontMetrics, MetricsOf, MetricsQuery};
use crate::values::{Context, Device, Display, Uses};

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
    pub parent_box: Option<ParentBox>,
    pub attr: &'a dyn Fn(&str, &str) -> Option<String>,
    pub registry: Option<&'a Arc<Registry>>,
    pub base: Option<&'a Arc<url::Url>>,
    pub pseudo: Option<crate::selectors::Pseudo>,
    pub metrics: crate::values::font::MetricsQuery<'a>,
    pub siblings: Option<&'a dyn Fn() -> (u32, u32)>,
    pub random: Option<&'a dyn Fn(crate::values::random::RandomName) -> f64>,
    pub trace: Option<&'a Trace>,
    pub parsed: Option<&'a std::cell::RefCell<ParseCache>>,
    pub container: Option<&'a dyn Fn(bool) -> Option<f32>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Animated<'a> {
    pub set: LonghandSet,
    pub groups: &'a Groups,
    pub over_important: LonghandSet,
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
    BelowLayer(Origin, (u8, u32)),
    Below(Priority),
}

fn layer_rank(p: &Priority) -> (u8, u32) {
    match p.level {
        LEVEL_HINTS => (0, 0),
        LEVEL_INLINE_NORMAL | LEVEL_INLINE_IMPORTANT => (2, 0),
        LEVEL_ANIMATION => (3, 0),
        LEVEL_AUTHOR_IMPORTANT | LEVEL_USER_IMPORTANT | LEVEL_UA_IMPORTANT => (1, u32::MAX - p.layer),
        _ => (1, p.layer),
    }
}

impl Floor {
    fn accepts(self, p: &Priority) -> bool {
        match self {
            Floor::Open => true,
            Floor::BelowOrigin(o) => origin_of(p.level) < o,
            Floor::BelowLayer(o, rank) => {
                let origin = origin_of(p.level);
                origin < o || (origin == o && layer_rank(p) < rank)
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
            CssWide::RevertLayer => Pick::Undecided(Floor::BelowLayer(origin_of(p.level), layer_rank(p))),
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
            for entry in a.block.entries().iter().rev() {
                if entry.important == a.important {
                    items.push(Item { decl: &entry.decl, priority: a.priority, base, from });
                }
            }
        }
        Sequence { items, applied }
    }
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
    };
    (face, groups.font_size().px)
}

struct Metrics<'a> {
    own: (FontFace, f32),
    parent: Option<&'a ComputedStyle>,
    root: Option<&'a ComputedStyle>,
    query: MetricsQuery<'a>,
    found: [Cell<Option<FontMetrics>>; 3],
}

impl<'a> Metrics<'a> {
    fn new(inputs: &Inputs<'a>, groups: &Groups) -> Self {
        let root = if inputs.is_root { None } else { inputs.root };
        Metrics { own: face(groups), parent: inputs.parent, root, query: inputs.metrics, found: Default::default() }
    }

    fn get(&self, which: MetricsOf) -> FontMetrics {
        let (index, other) = match which {
            MetricsOf::Own => (0, None),
            MetricsOf::Parent => (1, Some(self.parent)),
            MetricsOf::Root => (2, self.root.map(Some)),
        };
        let Some(slot) = self.found.get(index) else { return FontMetrics::default() };
        if let Some(found) = slot.get() {
            return found;
        }
        let metrics = match other {
            None => (self.query)(&self.own.0, self.own.1),
            Some(None) => None,
            Some(Some(style)) => {
                let (face, size) = face(&style.groups);
                (self.query)(&face, size)
            }
        }
        .unwrap_or_default();
        slot.set(Some(metrics));
        metrics
    }
}

fn context<'a>(inputs: &Inputs<'a>, groups: &Groups, metrics: &'a dyn Fn(MetricsOf) -> FontMetrics) -> Context<'a> {
    let (device, parent, root, is_root) = (inputs.device, inputs.parent, inputs.root, inputs.is_root);
    let parent_font = parent.map_or(crate::values::font::MEDIUM, ComputedStyle::font_size);
    let parent_lh = parent.map_or(ComputedLineHeight::Normal, |p| *p.groups.line_height());
    let font = groups.font_size().px;
    let lh = *groups.line_height();
    let (root_font, root_lh) = match (is_root, root) {
        (true, _) | (false, None) => (font, lh),
        (false, Some(r)) => (r.font_size(), *r.groups.line_height()),
    };
    Context {
        device,
        font_size: font,
        parent_font_size: parent_font,
        root_font_size: root_font,
        line_height: lh,
        parent_line_height: parent_lh,
        root_line_height: root_lh,
        for_font_size: false,
        for_line_height: false,
        dark: groups.color_scheme().is_dark(device.dark),
        parent_color: parent.map_or(crate::values::AbsoluteColor::BLACK, |p| *p.color()),
        font: crate::values::font::FontContext {
            parent_weight: parent.map_or(400.0, |p| p.groups.font_weight().0),
            parent_size: parent.map_or(crate::values::font::ComputedFontSize::INITIAL, |p| *p.groups.font_size()),
            parent_monospace: parent.is_some_and(|p| p.groups.font_family().is_monospace()),
            monospace: groups.font_family().is_monospace(),
            parent_math_depth: parent.map_or(0, |p| p.groups.math_depth().0),
            parent_math_compact: parent.is_some_and(|p| *p.groups.math_style() == crate::properties::keywords::MathStyle::Compact),
            math_depth: groups.math_depth().0,
        },
        uses: Cell::new(Uses::default()),
        base: Cell::new(None),
        metrics: Some(metrics),
        siblings: inputs.siblings,
        random: inputs.random,
        axes: WritingAxes::new(*groups.writing_mode(), *groups.direction()),
        container: inputs.container,
    }
}

struct Applier<'a> {
    inputs: &'a Inputs<'a>,
    customs: &'a Customs<'a>,
    budget: usize,
    revert_steps: usize,
    uses: Uses,
    substituted: Option<(*const Unparsed, Parsed)>,
    element_owned: bool,
}

impl Applier<'_> {
    fn wide(&mut self, groups: &mut Groups, target: LonghandId, wide: CssWide) {
        let inherit = match wide {
            CssWide::Inherit => true,
            CssWide::Initial => false,
            _ => target.inherited(),
        };
        if inherit && !target.inherited() && self.inputs.parent.is_some() {
            self.uses = self.uses.union(Uses::PARENT_RESET);
        }
        let from = if inherit { self.inputs.parent.unwrap_or(self.inputs.initial) } else { self.inputs.initial };
        copy(groups, target, &from.groups);
    }

    fn substitute(&mut self, unparsed: &Arc<Unparsed>, declared: LonghandId, cx: &Context) -> Parsed {
        if let Some((key, decls)) = &self.substituted
            && std::ptr::eq(*key, &**unparsed)
        {
            return decls.clone();
        }
        let decls = self.substitute_all(unparsed, declared, cx);
        self.substituted = Some((Arc::as_ptr(unparsed), decls.clone()));
        decls
    }

    fn substitute_all(&mut self, unparsed: &Arc<Unparsed>, declared: LonghandId, cx: &Context) -> Parsed {
        let scope = scope(self.inputs);
        let resolve = |calc: &crate::values::calc::Calc| match calc.compute(cx) {
            crate::values::calc::Node::Leaf(leaf) if leaf.unit == crate::values::calc::Unit::Number => Some(leaf.value),
            _ => None,
        };
        let mut sub = Substitution::new(&self.customs.inherited, self.customs.own.as_deref(), &scope, self.budget, self.customs.taint.as_deref())
            .with_namespaces(unparsed.namespaces.as_deref())
            .with_resolver(&resolve)
            .recording();
        let cache = self.inputs.parsed;
        if let Some(Ok(mut cache)) = cache.map(|c| c.try_borrow_mut()) {
            cache.for_registry(self.inputs.registry);
        }
        let representative = match cache.map(|c| c.try_borrow_mut()) {
            Some(Ok(mut cache)) if self.element_owned => cache.representative(unparsed),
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
                let decls = self.substitute(u, *declared, cx);
                match decls.as_deref().and_then(|decls| decls.iter().find(|d| d.longhand() == Some(*declared))) {
                    Some(Declaration::Wide(_, w @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule))) => return Some(*w),
                    Some(Declaration::Wide(_, w)) => self.wide(groups, target, *w),
                    Some(Declaration::Unparsed(..)) | None => self.wide(groups, target, CssWide::Unset),
                    Some(d) if d.anchor_unresolvable() => self.wide(groups, target, CssWide::Unset),
                    Some(d) => apply(groups, target, d, cx),
                }
            }
            Declaration::Custom(..) => {}
            typed if typed.anchor_unresolvable() => self.wide(groups, target, CssWide::Unset),
            typed => apply(groups, target, typed, cx),
        }
        self.uses = self.uses.union(cx.uses.get());
        None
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
                    self.element_owned = seq.applied.get(item.from as usize).is_none_or(|a| a.source == AppliedSource::INLINE);
                    let Some(wide) = self.apply(groups, target, item.decl, cx) else {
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

struct Customs<'s> {
    inherited: Arc<CustomMap>,
    own: Option<Arc<CustomMap>>,
    taint: Option<Arc<Taint>>,
    typed: Vec<(Name, Option<&'s url::Url>)>,
    cycles: UnitCycles,
}

#[derive(Clone, Copy, Default)]
struct UnitCycles {
    font_size: bool,
    line_height: bool,
}

fn unit_edges(text: &str, is_root: bool) -> (bool, bool) {
    fn scan(input: &mut cssparser::Parser, is_root: bool, depth: u8, found: &mut (bool, bool)) {
        if depth > limits::PARSE_NESTING {
            return;
        }
        while let Ok(token) = input.next_including_whitespace_and_comments() {
            match token.clone() {
                cssparser::Token::Dimension { unit, .. } => {
                    let unit = unit.to_ascii_lowercase();
                    let font = matches!(unit.as_str(), "em" | "ex" | "cap" | "ch" | "ic")
                        || (is_root && matches!(unit.as_str(), "rem" | "rex" | "rcap" | "rch" | "ric"));
                    let line = unit == "lh" || (is_root && unit == "rlh");
                    found.0 |= font;
                    found.1 |= line;
                }
                cssparser::Token::Function(_)
                | cssparser::Token::ParenthesisBlock
                | cssparser::Token::SquareBracketBlock
                | cssparser::Token::CurlyBracketBlock => {
                    let _ = input.parse_nested_block(|i| {
                        scan(i, is_root, depth.saturating_add(1), found);
                        Ok::<(), cssparser::ParseError<()>>(())
                    });
                }
                _ => {}
            }
        }
    }
    let mut found = (false, false);
    let mut parser = cssparser::Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    scan(&mut parser, is_root, 0, &mut found);
    found
}

fn referenced(pick: Pick) -> Vec<Name> {
    match pick.get() {
        Some(Declaration::Unparsed(_, u)) => crate::properties::substitute::references(&u.css),
        _ => Vec::new(),
    }
}

fn unit_cycles<'s>(
    seq: &'s Sequence<'s>,
    order: &[&Name],
    picks: &FastMap<&Name, Pick<'s>>,
    map: &CustomMap,
    scope: &Scope,
    is_root: bool,
) -> Option<(Vec<Name>, UnitCycles)> {
    let (mut font, mut line) = (Pick::Undecided(Floor::Open), Pick::Undecided(Floor::Open));
    for item in &seq.items {
        match item.decl.longhand() {
            Some(LonghandId::FontSize) => font.offer(item),
            Some(LonghandId::LineHeight) => line.offer(item),
            _ => {}
        }
    }
    let (font_refs, line_refs) = (referenced(font), referenced(line));
    if !font_refs.iter().chain(&line_refs).any(|n| picks.contains_key(n)) {
        return None;
    }
    let index: FastMap<&Name, usize> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let declared = |names: &[Name]| -> Vec<usize> { names.iter().filter_map(|n| index.get(n).copied()).collect() };
    let (font_node, line_node) = (order.len(), order.len() + 1);
    let mut edges: Vec<Vec<usize>> = Vec::with_capacity(order.len() + 2);
    for name in order {
        let mut out = match picks.get(name).and_then(|p| p.get()) {
            Some(Declaration::Custom(_, CustomDeclaration::Value(v))) => declared(&v.names),
            _ => Vec::new(),
        };
        if scope.registration(name).is_some_and(|r| !r.syntax.is_universal())
            && let Some(Some(text)) = map.get(name)
        {
            let (to_font, to_line) = unit_edges(text, is_root);
            if to_font {
                out.push(font_node);
            }
            if to_line {
                out.push(line_node);
            }
        }
        edges.push(out);
    }
    edges.push(declared(&font_refs));
    edges.push(declared(&line_refs));
    let mut backward: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            if let Some(list) = backward.get_mut(to) {
                list.push(from);
            }
        }
    }
    let reach = |graph: &[Vec<usize>], start: usize| -> Vec<bool> {
        let mut seen = vec![false; graph.len()];
        let mut stack: Vec<usize> = graph.get(start).cloned().unwrap_or_default();
        while let Some(v) = stack.pop() {
            match seen.get_mut(v) {
                Some(s) if !*s => *s = true,
                _ => continue,
            }
            stack.extend(graph.get(v).into_iter().flatten().copied());
        }
        seen
    };
    let mut members = vec![false; edges.len()];
    for node in [font_node, line_node] {
        let (forward, back) = (reach(&edges, node), reach(&backward, node));
        for (i, m) in members.iter_mut().enumerate() {
            *m |= forward.get(i).copied().unwrap_or(false) && back.get(i).copied().unwrap_or(false);
        }
    }
    let cycles = UnitCycles { font_size: members.get(font_node).copied().unwrap_or(false), line_height: members.get(line_node).copied().unwrap_or(false) };
    let names: Vec<Name> = order.iter().enumerate().filter(|(i, _)| members.get(*i).copied().unwrap_or(false)).map(|(_, n)| (*n).clone()).collect();
    (cycles.font_size || cycles.line_height).then_some((names, cycles))
}

fn font_referenced(seq: &Sequence, custom: &Customs) -> FastSet<Name> {
    let mut found = FastSet::default();
    if custom.typed.is_empty() {
        return found;
    }
    let mut customs: FastMap<&Name, Pick> = FastMap::default();
    let mut fonts: FastMap<LonghandId, Pick> = FastMap::default();
    for item in &seq.items {
        match item.decl {
            Declaration::Custom(name, _) => customs.entry(name).or_insert(Pick::Undecided(Floor::Open)).offer(item),
            decl => {
                if let Some(id) = decl.longhand().filter(|id| id.name().starts_with("font-")) {
                    fonts.entry(id).or_insert(Pick::Undecided(Floor::Open)).offer(item);
                }
            }
        }
    }
    let mut todo: Vec<Name> = fonts.into_values().flat_map(referenced).collect();
    while let Some(name) = todo.pop() {
        if found.contains(&name) {
            continue;
        }
        if let Some(Declaration::Custom(_, CustomDeclaration::Value(v))) = customs.get(&name).and_then(|p| p.get()) {
            todo.extend(v.names.iter().filter(|n| !found.contains(*n)).cloned());
        }
        found.insert(name);
    }
    found
}

fn compute_typed<'s: 'c, 'c>(custom: &mut Customs<'s>, inputs: &Inputs, cx: &Context<'c>, color: &crate::values::AbsoluteColor, budget: &mut usize) {
    let Some(registry) = inputs.registry else { return };
    let scope = scope(inputs);
    for (name, base) in std::mem::take(&mut custom.typed) {
        cx.base.set(base);
        let Some(registration) = registry.get(&name) else { continue };
        let map = match (registration.inherits, custom.own.as_mut()) {
            (true, _) => &mut custom.inherited,
            (false, Some(own)) => own,
            (false, None) => continue,
        };
        let Some(Some(text)) = map.get(&name) else { continue };
        let simplified = if crate::values::random::may_contain_random(text) { crate::values::random::simplify_keys(text, name.as_str()) } else { None };
        let source: &str = simplified.as_deref().unwrap_or(text);
        let cost = registration.syntax.match_cost(source);
        let computed = if cost > *budget {
            None
        } else {
            *budget -= cost;
            match registration.syntax.compute(source, cx, color) {
                Ok(Some(computed)) if computed == **text => continue,
                Ok(Some(computed)) if computed.len() <= *budget => Some(computed),
                Ok(Some(_)) | Err(_) => None,
                Ok(None) => continue,
            }
        };
        match computed {
            Some(computed) => {
                *budget -= computed.len();
                Arc::make_mut(map).insert(name, Some(Arc::from(computed)));
            }
            None => scope.invalid_at_computed_value_time(Arc::make_mut(map), &name),
        }
    }
    cx.base.set(None);
}

fn scope<'a>(inputs: &'a Inputs) -> Scope<'a> {
    Scope {
        parent: inputs.parent.map(|p| &*p.custom),
        parent_own: inputs.parent.and_then(|p| p.custom_own.as_deref()),
        parent_taint: inputs.parent.and_then(|p| p.custom_taint.as_deref()),
        registry: inputs.registry.map(|r| &**r),
        attr: inputs.attr,
    }
}

fn customs<'s>(seq: &'s Sequence<'s>, inputs: &Inputs, budget: &mut usize) -> Customs<'s> {
    let parent_map = inputs.parent.map(|p| p.custom.clone()).unwrap_or_default();
    let scope = scope(inputs);
    let mut starts: FastMap<&Name, Pick> = FastMap::default();
    let mut rounds = 0;
    let mut forced: FastSet<Name> = FastSet::default();
    let mut cycles: Option<UnitCycles> = None;
    let start_budget = *budget;
    loop {
        let mut picks: FastMap<&Name, Pick> = FastMap::default();
        let mut order: Vec<&Name> = Vec::new();
        for item in &seq.items {
            if let Declaration::Custom(name, _) = item.decl {
                let pick = picks.entry(name).or_insert_with(|| {
                    order.push(name);
                    starts.get(name).copied().unwrap_or(Pick::Undecided(Floor::Open))
                });
                pick.offer(item);
            }
        }
        let mut taint: Taint = match scope.parent_taint {
            Some(parent) => parent.iter().filter(|n| scope.registration(n).is_none_or(|r| r.inherits)).cloned().collect(),
            None => Taint::new(),
        };
        let shared = |taint: Taint| match (inputs.parent.and_then(|p| p.custom_taint.as_ref()), taint.is_empty()) {
            (_, true) => None,
            (Some(parent), false) if **parent == taint => Some(parent.clone()),
            (_, false) => Some(Arc::new(taint)),
        };
        if order.is_empty() {
            return Customs { inherited: parent_map, own: None, taint: shared(taint), typed: Vec::new(), cycles: UnitCycles::default() };
        }
        let mut map = CustomMap::over(&parent_map);
        let mut pending = Vec::new();
        for name in &order {
            let Some(pick) = picks.get(name) else { continue };
            let keeps_parent = match pick.get() {
                Some(Declaration::Custom(_, CustomDeclaration::Wide(CssWide::Inherit))) => true,
                Some(Declaration::Custom(_, CustomDeclaration::Value(_) | CustomDeclaration::Wide(CssWide::Initial))) => false,
                _ => scope.registration(name).is_none_or(|r| r.inherits),
            };
            if !keeps_parent {
                taint.remove(*name);
            }
            if forced.contains(*name) {
                scope.invalid_at_computed_value_time(&mut map, name);
                continue;
            }
            match pick.get() {
                Some(Declaration::Custom(_, CustomDeclaration::Value(v))) if v.references => {
                    pending.push(((*name).clone(), v.clone()));
                }
                Some(Declaration::Custom(_, CustomDeclaration::Value(v))) => {
                    if scope.accepts(name, &v.css, budget) {
                        map.insert((*name).clone(), Some(v.css.clone()));
                    } else {
                        scope.invalid_at_computed_value_time(&mut map, name);
                    }
                }
                Some(Declaration::Custom(_, CustomDeclaration::Wide(CssWide::Initial))) => {
                    map.remove(name);
                }
                Some(Declaration::Custom(_, CustomDeclaration::Wide(CssWide::Inherit))) => scope.inherit(&mut map, name),
                _ => scope.unset(&mut map, name),
            }
        }
        let reverted = resolve_customs(&mut map, &scope, pending, budget, &mut taint);
        if reverted.is_empty() || rounds == limits::VAR_REVERTS {
            if cycles.is_none() {
                let found = unit_cycles(seq, &order, &picks, &map, &scope, inputs.is_root);
                cycles = Some(found.as_ref().map(|(_, c)| *c).unwrap_or_default());
                if let Some((names, _)) = found {
                    forced = names.into_iter().collect();
                    *budget = start_budget;
                    continue;
                }
            }
            let mut own = CustomMap::new();
            for name in &order {
                if scope.registration(name).is_some_and(|r| !r.inherits)
                    && let Some(value) = map.remove(name)
                {
                    own.insert((*name).clone(), value);
                }
            }
            let typed = order
                .iter()
                .filter(|n| scope.registration(n).is_some_and(|r| !r.syntax.is_universal()))
                .map(|n| {
                    let base = match picks.get(n) {
                        Some(Pick::Decided(item)) => item.base,
                        _ => None,
                    };
                    ((*n).clone(), base)
                })
                .collect();
            let inherited = if map.adds_nothing_to(&parent_map) { parent_map.clone() } else { Arc::new(map) };
            return Customs {
                inherited,
                own: if own.is_empty() { None } else { Some(Arc::new(own)) },
                taint: shared(taint),
                typed,
                cycles: cycles.unwrap_or_default(),
            };
        }
        rounds += 1;
        for (name, wide) in reverted {
            if let Some((name, Pick::Decided(item))) = picks.get_key_value(&name) {
                starts.insert(*name, Pick::below(wide, &item.priority));
            }
        }
    }
}

pub(crate) fn cascade(mut inputs: Inputs) -> ComputedStyle {
    if let Some(h) = inputs.hints {
        inputs.applied.push(Applied {
            priority: Priority { level: LEVEL_HINTS, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: h.clone(),
            base: None,
            source: AppliedSource::HINTS,
        });
    }
    if let Some(i) = inputs.inline {
        inputs.applied.push(Applied {
            priority: Priority { level: LEVEL_INLINE_NORMAL, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: i.clone(),
            base: None,
            source: AppliedSource::INLINE,
        });
        if i.has_important() {
            inputs.applied.push(Applied {
                priority: Priority { level: LEVEL_INLINE_IMPORTANT, layer: 0, specificity: 0, proximity: 0, order: 0 },
                important: true,
                block: i.clone(),
                base: None,
                source: AppliedSource::INLINE,
            });
        }
    }
    if let Some(a) = inputs.animation {
        inputs.applied.push(Applied {
            priority: Priority { level: LEVEL_ANIMATION, layer: 0, specificity: 0, proximity: 0, order: 0 },
            important: false,
            block: a.clone(),
            base: None,
            source: AppliedSource::ANIMATION,
        });
    }
    let mut applied = std::mem::take(&mut inputs.applied);
    applied.sort_by_key(|a| std::cmp::Reverse(a.priority));
    let mut seq = Sequence::new(&applied, inputs.base.map(|b| &**b));
    if let Some(accepted) = inputs.pseudo.and_then(|p| p.accepted()) {
        seq.items.retain(|item| item.decl.longhand().is_none_or(|id| accepted.contains(id)));
    }
    let mut budget = limits::VAR_ELEMENT;
    let mut custom = customs(&seq, &inputs, &mut budget);

    let mut groups = inputs.initial.groups.clone();
    groups.inherit_from(&inputs.parent.unwrap_or(inputs.initial).groups, &inputs.initial.groups);

    let mut font_uses = Uses::default();
    let for_fonts = font_referenced(&seq, &custom);
    if !for_fonts.is_empty() {
        let (fonts, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut custom.typed).into_iter().partition(|(name, _)| for_fonts.contains(name));
        custom.typed = fonts;
        let source = Metrics::new(&inputs, &groups);
        let metrics = |which: MetricsOf| source.get(which);
        let mut cx = context(&inputs, &groups, &metrics);
        cx.for_font_size = true;
        let color = *groups.color();
        compute_typed(&mut custom, &inputs, &cx, &color, &mut budget);
        font_uses = cx.uses.get();
        custom.typed = rest;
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
    let mut state = (budget, limits::VAR_REVERT_STEPS, font_uses);
    let mut applier =
        Applier { inputs: &inputs, customs: &custom, budget: state.0, revert_steps: state.1, uses: state.2, substituted: None, element_owned: true };
    for id in LonghandId::ALL.into_iter().filter(|id| LonghandSet::EARLY.contains(*id)) {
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
            continue;
        }
        let source = Metrics::new(&inputs, &groups);
        let metrics = |which: MetricsOf| source.get(which);
        let mut cx = context(&inputs, &groups, &metrics);
        if id.name().starts_with("font-") {
            cx.for_font_size = true;
        }
        if id == LonghandId::FontSize {
            cx.font_size = cx.parent_font_size;
        }
        if id == LonghandId::LineHeight {
            cx.for_line_height = true;
        }
        let applied = applier.settle(&mut groups, id, pick, &seq, &|d| d.longhand() == Some(id), &cx);
        if !applied && id == LonghandId::FontSize {
            let monospace = groups.font_family().is_monospace();
            let parent_monospace = inputs.parent.is_some_and(|p| p.groups.font_family().is_monospace());
            let rebased = groups.font_size().rebased(parent_monospace, monospace);
            if rebased != *groups.font_size() {
                Arc::make_mut(&mut groups.font).font_size = rebased;
            }
        }
    }
    let axes = WritingAxes::new(*groups.writing_mode(), *groups.direction());
    state = (applier.budget, applier.revert_steps, applier.uses);
    if !custom.typed.is_empty() {
        let source = Metrics::new(&inputs, &groups);
        let metrics = |which: MetricsOf| source.get(which);
        let cx = context(&inputs, &groups, &metrics);
        let color = *groups.color();
        compute_typed(&mut custom, &inputs, &cx, &color, &mut state.0);
        state.2 = state.2.union(cx.uses.get());
    }
    let mut applier =
        Applier { inputs: &inputs, customs: &custom, budget: state.0, revert_steps: state.1, uses: state.2, substituted: None, element_owned: true };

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
    let source = Metrics::new(&inputs, &groups);
    let metrics = |which: MetricsOf| source.get(which);
    let cx = context(&inputs, &groups, &metrics);
    let mut font_cx = context(&inputs, &groups, &metrics);
    font_cx.for_font_size = true;
    for id in LonghandId::ALL {
        if !touched.contains(id) || LonghandSet::EARLY.contains(id) || LonghandSet::LOGICAL.contains(id) {
            continue;
        }
        let pick = rest.get(id.index()).copied().unwrap_or(Pick::Unset);
        if let Some(animated) = inputs.animated
            && animated.wins(id, &pick)
        {
            copy(&mut groups, id, animated.groups);
            continue;
        }
        let cx = if id.name().starts_with("font-") { &font_cx } else { &cx };
        cx.uses.set(Uses::default());
        let aims = |d: &Declaration| d.longhand().is_some_and(|l| !LonghandSet::EARLY.contains(l) && axes.to_physical(l) == id);
        applier.settle(&mut groups, id, pick, &seq, &aims, cx);
    }
    let uses = applier.uses;

    let original_display = fixup(&mut groups, &inputs);
    let parent_zoom = inputs.parent.map_or(1.0, ComputedStyle::effective_zoom);
    ComputedStyle {
        groups,
        custom: custom.inherited,
        custom_own: custom.own,
        custom_taint: custom.taint,
        registry: inputs.registry.cloned(),
        axes,
        uses,
        parent_zoom,
        original_display,
    }
}

fn fixup_overflow(groups: &mut Groups) {
    use crate::properties::keywords::Overflow;
    let (x, y) = (*groups.overflow_x(), *groups.overflow_y());
    let scrolls = |o: Overflow| matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto);
    let promote = |o: Overflow| if o == Overflow::Visible { Overflow::Auto } else { o };
    if scrolls(x) != scrolls(y) {
        let (nx, ny) = if scrolls(x) { (x, promote(y)) } else { (promote(x), y) };
        if (nx, ny) != (x, y) {
            let flow = Arc::make_mut(&mut groups.flow);
            flow.overflow_x = nx;
            flow.overflow_y = ny;
        }
    }
}

fn fixup_justify_items(groups: &mut Groups, inputs: &Inputs) {
    if groups.justify_items().value != "legacy" {
        return;
    }
    let inherited = inputs.parent.map(|p| *p.groups.justify_items()).filter(|v| v.value.starts_with("legacy "));
    let value = inherited.unwrap_or(crate::values::align::AlignValue { overflow: None, value: "normal" });
    Arc::make_mut(&mut groups.flex).justify_items = value;
}

fn fixup_text_align(groups: &mut Groups, inputs: &Inputs) {
    use crate::properties::keywords::{Direction, TextAlign};
    let own = *groups.text_align();
    if own != TextAlign::MatchParent && own != TextAlign::MozCenterOrInherit {
        return;
    }
    let (parent_align, parent_direction) = match inputs.parent {
        Some(p) => (*p.groups.text_align(), *p.groups.direction()),
        None if own == TextAlign::MatchParent => {
            Arc::make_mut(&mut groups.inherited_text).text_align = TextAlign::Start;
            return;
        }
        None => (TextAlign::Start, Direction::Ltr),
    };
    if own == TextAlign::MozCenterOrInherit {
        let value = if parent_align == TextAlign::Start { TextAlign::Center } else { parent_align };
        Arc::make_mut(&mut groups.inherited_text).text_align = value;
        return;
    }
    let rtl = parent_direction == Direction::Rtl;
    let value = match parent_align {
        TextAlign::Start => {
            if rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            }
        }
        TextAlign::End => {
            if rtl {
                TextAlign::Left
            } else {
                TextAlign::Right
            }
        }
        TextAlign::MatchParent => TextAlign::Left,
        other => other,
    };
    Arc::make_mut(&mut groups.inherited_text).text_align = value;
}

fn fixup_outline(groups: &mut Groups) {
    use crate::properties::keywords::OutlineStyle;
    use crate::values::outline::AutoOr;
    if *groups.outline_style() == OutlineStyle::Auto || !matches!(groups.outline_color(), AutoOr::Auto) {
        return;
    }
    let outline = Arc::make_mut(&mut groups.outline);
    outline.outline_color = AutoOr::Color(crate::values::ComputedColor::CurrentColor);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ParentBox {
    pub display: Display,
    pub writing_mode: crate::properties::keywords::WritingMode,
}

impl ParentBox {
    pub fn of(style: &ComputedStyle) -> ParentBox {
        ParentBox { display: *style.groups.display(), writing_mode: *style.groups.writing_mode() }
    }
}

fn fixup(groups: &mut Groups, inputs: &Inputs) -> Display {
    if inputs.pseudo.is_some_and(|p| p.generated()) && *groups.content() == crate::values::content::ContentOf::Normal {
        Arc::make_mut(&mut groups.content).content = crate::values::content::ContentOf::None;
    }
    if inputs.pseudo.is_none() && *groups.content() == crate::values::content::ContentOf::None {
        Arc::make_mut(&mut groups.content).content = crate::values::content::ContentOf::Normal;
    }
    fixup_overflow(groups);
    fixup_outline(groups);
    fixup_text_align(groups, inputs);
    fixup_justify_items(groups, inputs);
    let specified = *groups.display();
    fixup_line_clamp(groups, specified);
    if !inputs.mathml
        && let Display::Pair { outside, inside: Inside::Math, list_item } = specified
    {
        Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::Flow, list_item };
    }
    let display = *groups.display();
    let position = *groups.position();
    let float = *groups.r#float();
    let out_of_flow = matches!(position, Position::Absolute | Position::Fixed);
    if out_of_flow && float != Float::None {
        Arc::make_mut(&mut groups.flow).r#float = Float::None;
    }
    let item = matches!(inputs.parent_box.map(|b| b.display), Some(Display::Pair { inside: Inside::Flex | Inside::Grid, .. }));
    let blockify = inputs.is_root || out_of_flow || (float != Float::None && !out_of_flow) || item;
    if blockify {
        let new = display.blockified(inputs.is_root);
        if new != display {
            Arc::make_mut(&mut groups.flow).display = new;
        }
    }
    let own = *groups.writing_mode();
    if *groups.display() == Display::INLINE && inputs.parent_box.is_some_and(|b| b.writing_mode != own) {
        Arc::make_mut(&mut groups.flow).display =
            Display::Pair { outside: crate::values::display::Outside::Inline, inside: Inside::FlowRoot, list_item: false };
    }
    if inputs.html_table {
        fixup_table_text_align(groups);
    }
    display
}

fn fixup_line_clamp(groups: &mut Groups, display: Display) {
    use crate::properties::keywords::{Continue, WebkitBoxOrient};
    let Display::Pair { outside, inside: Inside::WebkitBox, list_item } = display else { return };
    if *groups._webkit_box_orient() != WebkitBoxOrient::Vertical
        || !matches!(groups.r#continue(), Continue::Collapse | Continue::WebkitLegacy | Continue::Discard)
    {
        return;
    }
    Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::FlowRoot, list_item };
}

fn fixup_table_text_align(groups: &mut Groups) {
    use crate::properties::keywords::TextAlign;
    if *groups.display() == Display::None {
        return;
    }
    if matches!(groups.text_align(), TextAlign::WebkitLeft | TextAlign::WebkitRight | TextAlign::WebkitCenter) {
        Arc::make_mut(&mut groups.inherited_text).text_align = TextAlign::Start;
    }
}
