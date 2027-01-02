use std::sync::{Arc, Mutex, PoisonError};

use super::animate::OwnedAround;
use super::restyle::{impact_of, keep_unchanged_custom, keep_unchanged_pseudos};
use super::running::Key;
use super::{
    AnimationLayer, Around, Eagerness, Engine, HTML_NAMESPACE, Highlight, HighlightOf, Highlighting, Host, MATHML_NAMESPACE, Restyled, StoredStyles,
    Surroundings, only_reset_values_differ,
};

use crate::anchoring::{AnchoredBox, Anchoring};
use crate::cascade::{Animated, Control, Inputs, ParentBox, SelectPart, cascade};
use crate::counters::CounterText;
use crate::limits;
use crate::properties::keywords::Overlay;
use crate::properties::{DeclarationBlock, LonghandId, LonghandSet, ParseMode, PropertyId};
use crate::scroll_state::Asked;
use crate::selectors::{PICKER, Pseudo, ScrollSide, ScrollbarState};
use crate::source::{AppliedSource, SourceKind, Trace, ValueSource, Won};
use crate::style::ComputedStyle;
use crate::stylist::{Subject, origin_of};
use crate::tree::{
    CHILD_ANCHORS, CHILD_SIBLING_USES, CHILDREN_MOVED, CHILDREN_MOVED_SHADOW, CHILDREN_QUEUED, CHILDREN_QUEUED_SHADOW, HasAnchors, NodeId, PseudoStyles,
};
use crate::values::anchor::TryFallback;
use crate::values::font::{FontFace, FontFamily, FontMetrics};
use crate::values::list::ListStyleType;
use crate::values::scroll::AutoOrOf;
use crate::values::{Device, Display, Uses};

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
    legend: bool,
    top_layer: bool,
    control: Option<Control>,
    select_part: SelectPart,
}

struct CacheEntry {
    _parent: Option<Arc<ComputedStyle>>,
    _root: Option<Arc<ComputedStyle>>,
    style: Arc<ComputedStyle>,
}

#[derive(Default)]
pub(super) struct CascadeCache {
    on: bool,
    map: crate::hash::FastMap<CacheKey, CacheEntry>,
    parsed: std::cell::RefCell<crate::cascade::ParseCache>,
    parsed_for: Option<Device>,
}

impl CascadeCache {
    pub(super) fn begin(&mut self, device: &Device) {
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

    pub(super) fn end(&mut self) {
        self.map.clear();
        self.on = false;
    }

    pub(super) fn forget_substitutions(&mut self) {
        self.parsed.get_mut().clear();
    }
}

type InitialKey = (Device, Option<FontFamily>);

fn initial_style(key: InitialKey) -> Option<Arc<ComputedStyle>> {
    static CACHE: Mutex<Vec<(InitialKey, Arc<ComputedStyle>)>> = Mutex::new(Vec::new());
    {
        let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, style)) = cache.iter().find(|(k, _)| *k == key) {
            return Some(style.clone());
        }
    }
    let (device, family) = &key;
    let Some(mut style) = ComputedStyle::initial(device) else {
        log::error!("acss: an initial value in the property table does not parse; no styles will be computed");
        return None;
    };
    if let Some(family) = family {
        Arc::make_mut(&mut style.groups.font).font_family = family.clone();
    }
    let style = Arc::new(style);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, existing)) = cache.iter().find(|(k, _)| *k == key) {
        return Some(existing.clone());
    }
    if cache.len() >= limits::INITIAL_STYLES {
        cache.remove(0);
    }
    cache.push((key, style.clone()));
    Some(style)
}

type AnswersOfChains = crate::hash::FastMap<*const crate::stylesheets::container::ContainerChain, bool>;

type AskedByCalls = (Vec<(NodeId, Asked)>, Vec<(NodeId, u16)>);

struct CallsOf<'a, 'n, H: Host> {
    functions: Arc<crate::functions::Functions>,
    stylist: &'a crate::stylist::Stylist,
    device: &'a Device,
    tree: &'a crate::tree::Tree,
    atoms: &'a crate::atom::Atoms,
    host: &'a H,
    nth: &'a std::cell::RefCell<&'n mut crate::selectors::NthCache>,
    node: NodeId,
    of: crate::container::BoxOf,
    asked: std::cell::RefCell<AskedByCalls>,
    answers: std::cell::RefCell<AnswersOfChains>,
    steps: std::cell::Cell<u32>,
    element_read: &'a std::cell::Cell<bool>,
}

impl<H: Host> crate::functions::Calls for CallsOf<'_, '_, H> {
    fn find(&self, tree: Option<NodeId>, name: &crate::properties::custom::Name) -> Option<Arc<crate::functions::Function>> {
        let mut scope = tree;
        loop {
            if let Some(function) = self.functions.get(scope, name) {
                return Some(function.clone());
            }
            scope = self.tree.shadow_host_of(scope?, None);
        }
    }

    fn holds(&self, containers: &crate::stylesheets::container::ContainerChain) -> bool {
        self.element_read.set(true);
        let (Ok(mut nth), Ok(mut asked), Ok(mut answers)) = (self.nth.try_borrow_mut(), self.asked.try_borrow_mut(), self.answers.try_borrow_mut()) else {
            return false;
        };
        if let Some(answer) = answers.get(&std::ptr::from_ref(containers)) {
            return *answer;
        }
        let mut ctx = crate::selectors::Ctx::new(self.tree, self.atoms, self.host, None, &mut nth);
        ctx.device = Some(self.device);
        ctx.environment = Some(&self.stylist.environment);
        ctx.recording = true;
        let holds = crate::selectors::with_steps_of_element(&mut ctx, &self.steps, |ctx| crate::container::chain_holds(ctx, self.node, self.of, containers));
        answers.insert(std::ptr::from_ref(containers), holds);
        asked.0.extend(ctx.containers.drain());
        asked.1.append(&mut ctx.child_flags);
        holds
    }
}

fn effective_box(style: &ComputedStyle, parent: Option<ParentBox>) -> Option<ParentBox> {
    if *style.groups.display() == Display::Contents { parent.or(Some(ParentBox::of(style))) } else { Some(ParentBox::of(style)) }
}

impl Engine {
    #[cfg(test)]
    pub(crate) fn substitution_stats(&self) -> crate::cascade::SubstitutionStats {
        self.cache.parsed.try_borrow().map(|c| c.stats).unwrap_or_default()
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
        let document_element = self.tree.document_element;
        let mut cursor = self.tree.flat_parent(node);
        let mut base: Option<Arc<ComputedStyle>> = None;
        while let Some(current) = cursor {
            let e = self.tree.get(current)?;
            if let Some(style) = &e.style {
                base = Some(style.clone());
                break;
            }
            chain.push(current);
            cursor = self.tree.flat_parent(current);
        }
        if base.is_none() && chain.last().copied() != document_element {
            return None;
        }
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let mut parent = base;
        let mut parent_box = parent.as_ref().map(|p| ParentBox::of(p));
        while let Some(current) = chain.pop() {
            let around = Around { parent: parent.as_ref(), root: root.as_ref(), parent_box, device: None };
            let style = self.compute(host, current, around, None, None)?;
            let style = self.with_svg_effects(host, current, around, style);
            parent_box = effective_box(&style, parent_box);
            parent = Some(style);
        }
        parent
    }

    pub fn counter_styles_version(&mut self) -> u64 {
        self.stylist.counter_styles(&self.device).version()
    }

    pub fn counter_text(&mut self, node: NodeId, style: &ListStyleType, value: i32) -> CounterText {
        let mut scopes = Vec::new();
        let mut at = Some(node);
        while let Some(current) = at {
            at = self.tree.shadow_host_of(current, None);
            scopes.push(at);
        }
        self.stylist.counter_styles(&self.device).text(style, value, &scopes)
    }

    pub fn font_rules(&mut self) -> Arc<crate::font_rules::FontRules> {
        self.stylist.font_rules(&self.device)
    }

    pub fn position_tries_version(&mut self) -> u64 {
        self.stylist.position_tries_version(&self.device)
    }

    pub fn anchored_style(&mut self, host: &impl Host, (node, pseudo): (NodeId, Option<Pseudo>), anchored: &AnchoredBox) -> Option<Arc<ComputedStyle>> {
        let block = match anchored.fallback {
            Some(TryFallback::Rule { name: Some(name), .. }) => Some(self.stylist.position_try(&self.device, name)?),
            Some(TryFallback::Area(area)) => {
                let mut block = DeclarationBlock::default();
                block.set_property("position-area", &crate::values::ToCss::css(area), "");
                Some(Arc::new(block))
            }
            Some(TryFallback::Rule { name: None, .. }) | None => None,
        };
        self.nth_cache.clear();
        let element = self.tree.get(node)?;
        let own = element.style.clone()?;
        let (current, around) = match pseudo {
            None => (own, self.around(node)?),
            Some(pseudo) => {
                let current = element.pseudo_styles.as_ref()?.get(pseudo.index())?.clone()?;
                let parent_box = self.box_around(node, &own, pseudo);
                (current, OwnedAround { parent: Some(own), parent_box, ..self.around(node)? })
            }
        };
        let set = if pseudo.is_none() { self.derived.get(&node).copied().unwrap_or_default() } else { LonghandSet::default() };
        let (customs, transitioned) = self.moving_customs(node, pseudo);
        let animated = Animated { set, groups: &current.groups, over_important: LonghandSet::default(), transitioned: transitioned.as_ref() };
        let anchoring = Anchoring::new(anchored);
        let layer = AnimationLayer::Anchored { animated, anchoring: &anchoring, block: block.as_ref(), customs: customs.as_ref() };
        let subject = (pseudo.map(|p| (p, Eagerness::Stored)), None);
        self.compute_inner(host, node, around.borrow(), subject, (Some(layer), None), true)
    }

    pub fn style_in(&mut self, host: &impl Host, node: NodeId, parent: &Arc<ComputedStyle>) -> Option<Arc<ComputedStyle>> {
        self.nth_cache.clear();
        let around = OwnedAround { parent: Some(parent.clone()), ..self.around(node)? };
        self.compute(host, node, around.borrow(), None, None)
    }

    pub fn style_under(&mut self, host: &impl Host, node: NodeId, parent: &Arc<ComputedStyle>, top: NodeId) -> Option<Arc<ComputedStyle>> {
        self.style_of_copy(host, node, parent, top, None)
    }

    pub fn style_elsewhere(
        &mut self,
        host: &impl Host,
        node: NodeId,
        parent: &Arc<ComputedStyle>,
        top: NodeId,
        there: Surroundings<'_>,
    ) -> Option<Arc<ComputedStyle>> {
        self.style_of_copy(host, node, parent, top, Some(there))
    }

    fn style_of_copy(
        &mut self,
        host: &impl Host,
        node: NodeId,
        parent: &Arc<ComputedStyle>,
        top: NodeId,
        there: Option<Surroundings<'_>>,
    ) -> Option<Arc<ComputedStyle>> {
        self.custom_memo.clear();
        let kept = self.matched.take(node);
        let place = match self.tree.shadow_host_of(node, None) {
            None => self.tree.detach(top),
            Some(_) => None,
        };
        let document_element = self.tree.document_element;
        let root = document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        self.tree.document_element = document_element.filter(|&root| root != top);
        self.nth_cache.clear();
        let style = self.style_in_copy(host, node, parent, root.as_ref(), kept.as_ref(), there);
        self.nth_cache.clear();
        self.tree.document_element = document_element;
        if let Some(place) = place {
            self.tree.reattach(top, place);
        }
        self.matched.put(node, kept);
        style
    }

    fn style_in_copy(
        &mut self,
        host: &impl Host,
        node: NodeId,
        parent: &Arc<ComputedStyle>,
        root: Option<&Arc<ComputedStyle>>,
        matched: Option<&crate::tree::Matched>,
        there: Option<Surroundings<'_>>,
    ) -> Option<Arc<ComputedStyle>> {
        let element = self.tree.get(node)?;
        if !element.in_document {
            return None;
        }
        let parent_box = ParentBox::of(parent);
        if let Some(Surroundings { root, device }) = there {
            let around = Around { parent: Some(parent), root, parent_box: Some(parent_box), device: Some(device) };
            let style = self.compute(host, node, around, None, None)?;
            return Some(self.with_svg_effects(host, node, around, style));
        }
        let own_parent = self.tree.flat_parent_in_document(node).and_then(|p| self.tree.get(p)).and_then(|p| p.style.clone());
        if let (Some(style), Some(own)) = (element.style.clone(), own_parent)
            && ParentBox::of(&own) == parent_box
            && (Arc::ptr_eq(&own, parent) || (only_reset_values_differ(&own, parent, &mut self.custom_memo) && !style.uses.contains(Uses::PARENT_RESET)))
            && self.matches_as_recorded(host, node, matched)
        {
            return Some(style);
        }
        let around = Around { parent: Some(parent), root, parent_box: Some(parent_box), device: None };
        let style = self.compute(host, node, around, None, None)?;
        Some(self.with_svg_effects(host, node, around, style))
    }

    fn matches_as_recorded(&mut self, host: &impl Host, node: NodeId, matched: Option<&crate::tree::Matched>) -> bool {
        let applied = self.collect_element(host, node, false);
        let (generation, _) = self.stylist.matched_now();
        matched.is_some_and(|m| {
            m.generation == generation && m.rules.iter().copied().eq(applied.iter().map(|a| (a.source.raw(), a.important, a.priority.proximity)))
        })
    }

    pub(super) fn record_child_flags(&mut self, flags: &[(NodeId, u16)]) {
        for &(parent, flag) in flags {
            if let Some(e) = self.tree.get_mut(parent) {
                e.child_flags |= flag;
            }
        }
    }

    pub(super) fn record_has_anchors(&mut self, anchors: &[(NodeId, u8, usize)]) {
        for &(anchor, role, key) in anchors {
            let stylist = &self.stylist;
            let parent = self.tree.get(anchor).and_then(|e| e.parent);
            if let Some(p) = parent.and_then(|p| self.tree.get_mut(p)) {
                p.child_flags |= CHILD_ANCHORS;
            }
            let Some(e) = self.tree.get_mut(anchor) else { continue };
            let anchors = e.has_anchor.get_or_insert_with(|| Box::new(HasAnchors::One((key, role))));
            let lists = match anchors.as_mut() {
                HasAnchors::One(entry) if entry.0 == key => {
                    entry.1 |= role;
                    continue;
                }
                HasAnchors::One(entry) => {
                    let mut lists = Vec::with_capacity(4);
                    lists.extend([*entry, (key, role)]);
                    **anchors = HasAnchors::Many(lists);
                    continue;
                }
                HasAnchors::Many(lists) => lists,
            };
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

    pub(super) fn compute_with(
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

    pub(super) fn compute_animated(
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

    pub(super) fn compute_inner(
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

    fn initial(&mut self) -> Option<Arc<ComputedStyle>> {
        if self.initial.is_none() {
            self.initial = initial_style((self.device, self.standard_family.clone()));
        }
        self.initial.clone()
    }

    pub(super) fn control(&self, host: &impl Host, node: NodeId) -> Option<Control> {
        let element = self.tree.get(node).filter(|e| e.html)?;
        Control::of(self.atoms.name(element.local)?, |name| host.attr(node, Some(""), name))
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
        let starting = matches!(layer, Some(AnimationLayer::Starting));
        let (animation, animated) = match layer {
            Some(AnimationLayer::Declarations(block)) => (Some(block), None),
            Some(AnimationLayer::Computed(values)) => (None, Some(values)),
            Some(AnimationLayer::Both(block, values)) => (Some(block), Some(values)),
            Some(AnimationLayer::Anchored { animated, customs, .. }) => (customs, Some(animated)),
            Some(AnimationLayer::Starting) | None => (None, None),
        };
        let anchored = match layer {
            Some(AnimationLayer::Anchored { anchoring, block, .. }) => Some((anchoring, block)),
            _ => None,
        };
        let Around { parent, root, parent_box, device } = around;
        let eager = matches!(pseudo, Some((_, Eagerness::Stored)));
        let ungenerated = matches!(pseudo, Some((_, Eagerness::Ungenerated)));
        let scrollbar = match pseudo {
            Some((_, Eagerness::Scrollbar(state))) => Some(state),
            _ => None,
        };
        let highlighting = match pseudo {
            Some((_, Eagerness::Highlight(highlighting))) => Some(highlighting),
            _ => None,
        };
        let pseudo = pseudo.map(|(p, _)| p);
        let initial = self.initial()?;
        let subject = match pseudo {
            _ if starting => Subject::Starting(node, pseudo),
            None => Subject::Element(node),
            Some(p) => match (scrollbar, highlighting.map(|h| h.of)) {
                (Some(state), _) => Subject::Scrollbar(node, p, state),
                (None, Some(HighlightOf::Custom(name))) => Subject::Highlight(node, name),
                (None, _) => Subject::Pseudo(node, p),
            },
        };
        if let Some(axes) = parent.map(|p| p.axes).filter(|_| matches!(pseudo, Some(Pseudo::ScrollButton(_)))) {
            self.stylist.button_axes = axes;
        }
        let generates = match pseudo {
            Some(p) if eager && p.generated() => self.stylist.may_generate(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, (node, p)),
            _ => true,
        };
        let mut applied = match (generates, pseudo) {
            (false, _) => Vec::new(),
            (true, _) if starting => self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, subject),
            (true, Some(_)) => self.stylist.collect(&self.device, &self.tree, &self.atoms, host, &mut self.nth_cache, subject),
            (true, None) => self.collect_element(host, node, reuse && self.stylist.shortcuts),
        };
        if ungenerated && pseudo == Some(Pseudo::Backdrop) && parent.is_some_and(|p| *p.groups.overlay() != Overlay::Auto) {
            applied.retain(|a| origin_of(a.priority.level) != crate::Origin::UserAgent);
        }
        let anchors = std::mem::take(&mut self.stylist.has_anchors);
        self.record_has_anchors(&anchors);
        self.stylist.has_anchors = anchors;
        self.stylist.has_anchors.clear();
        let flags = std::mem::take(&mut self.stylist.child_flags);
        self.record_child_flags(&flags);
        self.stylist.child_flags = flags;
        self.stylist.child_flags.clear();
        for (container, asked) in self.stylist.queried_containers.drain(..) {
            if self.containers.len() < limits::WATCHED_CONTAINERS || self.containers.contains_key(&container) {
                self.containers.entry(container).or_default().merge(asked);
            }
        }
        let inherits = highlighting.is_some_and(|h| h.above.is_some_and(|above| h.whole || above.color_from_text));
        if pseudo.is_some() && !ungenerated && applied.is_empty() && !inherits {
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
        let legend = element.is_some_and(|e| e.html && self.atoms.name(e.local) == Some("legend"));
        let mathml = element.is_some_and(|e| self.atoms.name(e.namespace) == Some(MATHML_NAMESPACE));
        let top_layer = !is_root && element.is_some_and(|e| e.state.intersects(crate::tree::State::TOP_LAYER));
        let control = element.and_then(|_| self.control(host, node));
        let select_part = match element {
            Some(e) if e.html && self.atoms.name(e.local) == Some("select") => SelectPart::Select,
            Some(_) if parent.is_some_and(|p| p.base_select) && host.attr(node, Some(""), "part") == Some(PICKER) => SelectPart::Picker,
            _ => SelectPart::Inside,
        };
        let key =
            (self.cache.on && highlighting.is_none() && trace.is_none() && inline.is_none() && hints.is_none() && animation.is_none() && animated.is_none())
                .then(|| CacheKey {
                    parent: parent.map_or(0, |p| Arc::as_ptr(p) as usize),
                    root: if is_root { 0 } else { root.map_or(0, |r| Arc::as_ptr(r) as usize) },
                    rules: applied.iter().map(|a| (a.source.raw(), a.important, a.priority.proximity)).collect(),
                    pseudo: pseudo.map(Pseudo::index),
                    parent_box,
                    is_root,
                    html_table,
                    mathml,
                    legend,
                    top_layer,
                    control,
                    select_part,
                });
        if let Some(found) = key.as_ref().and_then(|k| self.cache.map.get(k)) {
            return Some(found.style.clone());
        }
        let element_read = std::cell::Cell::new(false);
        let attr_read = std::cell::Cell::new(false);
        let tree = &self.tree;
        let attr = |namespace: &str, name: &str| {
            element_read.set(true);
            attr_read.set(true);
            let name = tree.get(node)?.attribute_name(namespace, name);
            host.attr(node, Some(namespace), &name).map(str::to_owned)
        };
        let registry = self.stylist.registry(&self.device);
        let functions = self.stylist.functions(&self.device);
        let env_read = std::cell::Cell::new(false);
        let env = |name: &str| {
            env_read.set(true);
            self.stylist.environment.get(name)
        };
        let metrics = |face: &FontFace, size: f32| host.font_metrics(face, size);
        let nth = std::cell::RefCell::new(&mut self.nth_cache);
        let tree = &self.tree;
        let units = crate::container::UnitSizes::default();
        let of = crate::container::BoxOf::of(tree, node, pseudo);
        let container = |width: bool| units.get(tree, host, node, of, width);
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
        let stylist = &self.stylist;
        let tree_of = |source: AppliedSource| match source.kind() {
            SourceKind::Rule(id) => stylist.tree_of_rule(id),
            SourceKind::Hints | SourceKind::Inline | SourceKind::Animation => {
                if tree.has_shadow() {
                    element_read.set(true);
                }
                tree.shadow_host_of(node, None)
            }
        };
        let calls = functions.map(|functions| CallsOf {
            functions,
            stylist: &self.stylist,
            device: &self.device,
            tree,
            atoms: &self.atoms,
            host,
            nth: &nth,
            node,
            of,
            asked: std::cell::RefCell::default(),
            answers: std::cell::RefCell::default(),
            steps: std::cell::Cell::new(0),
            element_read: &element_read,
        });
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
            device: device.unwrap_or(&self.device),
            is_root,
            html_table,
            mathml,
            legend,
            top_layer,
            control,
            select_part,
            quirks: self.atoms.quirks(),
            parent_box,
            attr: &attr,
            env: &env,
            calls: calls.as_ref().map(|calls| calls as &dyn crate::functions::Calls),
            tree_of: &tree_of,
            registry: registry.as_ref(),
            base: self.base.as_ref(),
            pseudo,
            metrics: &metrics,
            siblings: Some(&siblings),
            random: Some(&random),
            trace,
            parsed: if self.cache.on { Some(&self.cache.parsed) } else { None },
            container: Some(&container),
            anchored,
            highlight: highlighting.map(|h| h.above),
            keyframe: matches!(layer, Some(AnimationLayer::Declarations(_))),
        });
        if attr_read.get() {
            style.uses = style.uses.union(Uses::ATTR);
        }
        if env_read.get() {
            style.uses = style.uses.union(Uses::ENV);
        }
        let style = Arc::new(style);
        let (asked, flags) = calls.map(|calls| calls.asked.into_inner()).unwrap_or_default();
        for (container, asked) in asked {
            if self.containers.len() < limits::WATCHED_CONTAINERS || self.containers.contains_key(&container) {
                self.containers.entry(container).or_default().merge(asked);
            }
        }
        self.record_child_flags(&flags);
        for (container, size) in units.queried.into_inner() {
            if self.containers.len() < limits::WATCHED_CONTAINERS || self.containers.contains_key(&container) {
                self.containers.entry(container).or_default().merge(Asked::size(size));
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

    pub(super) fn compute_pseudos(
        &mut self,
        host: &impl Host,
        node: NodeId,
        (style, root): (&Arc<ComputedStyle>, Option<&Arc<ComputedStyle>>),
        tick: Option<&Arc<ComputedStyle>>,
    ) -> Option<Box<PseudoStyles>> {
        if style.is_display_none() {
            return None;
        }
        let backdrop = *style.groups.overlay() == Overlay::Auto;
        let tick = tick.filter(|old| !old.is_display_none());
        let rises = backdrop && tick.is_some_and(|old| *old.groups.overlay() != Overlay::Auto);
        if tick.is_some() && !rises && self.tree.get(node).is_some_and(|e| e.pseudo_styles.is_none()) {
            return None;
        }
        let mut out: Option<Box<PseudoStyles>> = None;
        let display = *style.groups.display();
        let marker = display.is_list_item() && self.stylist.page_styles(&self.device, Pseudo::Marker);
        let block = display.is_block_container();
        let mut of_block = |pseudo| (block && self.stylist.page_styles(&self.device, pseudo)).then_some(pseudo);
        let of_page = [marker.then_some(Pseudo::Marker), of_block(Pseudo::FirstLine), of_block(Pseudo::FirstLetter), backdrop.then_some(Pseudo::Backdrop)];
        let of_scrolling = self.scroll_pseudos(style);
        for pseudo in Pseudo::EAGER.into_iter().chain(of_page.into_iter().flatten()).chain(of_scrolling) {
            if !self.stylist.has_pseudo_rules(&self.device, pseudo) {
                continue;
            }
            let around = Around { parent: Some(style), root, parent_box: self.box_around(node, style, pseudo), device: None };
            let key = Key::pseudo(node, pseudo);
            let animates = Pseudo::ANIMATED.contains(&pseudo);
            let kept = match tick.filter(|_| pseudo != Pseudo::Backdrop || !rises) {
                Some(old) => {
                    let Some(previous) = self.pseudo_style(node, pseudo) else { continue };
                    let same_inputs =
                        Arc::ptr_eq(old, style) || (only_reset_values_differ(old, style, &mut self.custom_memo) && !previous.uses.contains(Uses::PARENT_RESET));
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

    fn scroll_pseudos(&mut self, style: &ComputedStyle) -> Vec<Pseudo> {
        let mut found = Vec::new();
        if style.groups.scroll_marker_group().after.is_some() {
            found.push(Pseudo::ScrollMarkerGroup);
        }
        let mut styled = |pseudo| self.stylist.page_styles(&self.device, pseudo);
        if styled(Pseudo::ScrollMarker) {
            found.push(Pseudo::ScrollMarker);
        }
        if styled(Pseudo::ScrollButton(ScrollSide::BlockStart)) {
            found.extend(ScrollSide::ALL.map(Pseudo::ScrollButton));
        }
        let columns = [Pseudo::Column, Pseudo::ColumnMarker].map(|pseudo| styled(pseudo).then_some(pseudo));
        let automatic = *style.groups.column_count() == AutoOrOf::Auto && *style.groups.column_width() == AutoOrOf::Auto;
        if !automatic && style.groups.display().is_block_container() {
            found.extend(columns.into_iter().flatten());
        }
        found
    }

    pub fn pseudo_style(&self, node: NodeId, pseudo: Pseudo) -> Option<Arc<ComputedStyle>> {
        self.tree.get(node)?.pseudo_styles.as_ref()?.get(pseudo.index())?.clone()
    }

    pub fn pseudo_style_of(&mut self, host: &impl Host, node: NodeId, pseudo: Pseudo) -> Option<Arc<ComputedStyle>> {
        if let Some(stored) = self.pseudo_style(node, pseudo) {
            return Some(stored);
        }
        if pseudo == Pseudo::Selection {
            return self.whole_highlight_style(host, node, HighlightOf::Selection);
        }
        self.pseudo_style_traced(host, node, (pseudo, Eagerness::OnDemand), (None, None))
    }

    pub fn scrollbar_style(&mut self, host: &impl Host, node: NodeId, part: Pseudo, state: ScrollbarState) -> Option<Arc<ComputedStyle>> {
        self.pseudo_style_traced(host, node, (part, Eagerness::Scrollbar(state)), (None, None))
    }

    pub fn pseudo_style_in(&mut self, host: &impl Host, node: NodeId, pseudo: Pseudo, parent: &Arc<ComputedStyle>) -> Option<Arc<ComputedStyle>> {
        self.pseudo_style_traced(host, node, (pseudo, Eagerness::OnDemand), (Some(parent), None))
    }

    fn pseudo_style_traced(
        &mut self,
        host: &impl Host,
        node: NodeId,
        (pseudo, eagerness): (Pseudo, Eagerness),
        (inherited, trace): (Option<&Arc<ComputedStyle>>, Option<&Trace>),
    ) -> Option<Arc<ComputedStyle>> {
        let element = self.tree.get(node)?;
        let style = element.style.clone()?;
        if !self.stylist.has_pseudo_rules(&self.device, pseudo) {
            return None;
        }
        self.nth_cache.clear();
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let parent_box = self.box_around(node, &style, pseudo);
        let parent = Some(inherited.unwrap_or(&style));
        self.compute(host, node, Around { parent, root: root.as_ref(), parent_box, device: None }, Some((pseudo, eagerness)), trace)
    }

    pub fn highlight_style(&mut self, host: &impl Host, node: NodeId, of: HighlightOf, above: Option<&Highlight>) -> Option<Highlight> {
        self.highlight(host, node, Highlighting { of, above, whole: false }).or_else(|| above.cloned())
    }

    pub fn whole_highlight_style(&mut self, host: &impl Host, node: NodeId, of: HighlightOf) -> Option<Arc<ComputedStyle>> {
        if !self.has_rules_for(of.pseudo()) {
            return None;
        }
        let mut path = vec![node];
        while let Some(parent) = path.last().and_then(|at| self.tree.flat_parent(*at)) {
            path.push(parent);
        }
        let mut above: Option<Highlight> = None;
        for at in path.into_iter().rev().filter(|at| *at != node) {
            above = self.highlight_style(host, at, of, above.as_ref());
        }
        Some(self.highlight(host, node, Highlighting { of, above: above.as_ref(), whole: true })?.style)
    }

    fn highlight(&mut self, host: &impl Host, node: NodeId, highlighting: Highlighting) -> Option<Highlight> {
        let trace = Trace::of_all();
        let subject = (highlighting.of.pseudo(), Eagerness::Highlight(highlighting));
        let style = self.pseudo_style_traced(host, node, subject, (None, Some(&trace)))?;
        let declared = trace.declared.get();
        let above = highlighting.above;
        Some(Highlight {
            style,
            background: declared.contains(LonghandId::BackgroundColor) || above.is_some_and(|h| h.background),
            color: declared.contains(LonghandId::Color) || above.is_some_and(|h| h.color),
            shadow: declared.contains(LonghandId::TextShadow) || above.is_some_and(|h| h.shadow),
            color_from_text: trace.color_from_text.get(),
        })
    }

    pub fn has_rules_for(&mut self, pseudo: Pseudo) -> bool {
        self.stylist.has_pseudo_rules(&self.device, pseudo)
    }

    pub fn style_of_ungenerated(&mut self, host: &impl Host, node: NodeId, pseudo: Pseudo) -> Option<Arc<ComputedStyle>> {
        if let Some(stored) = self.pseudo_style(node, pseudo) {
            return Some(stored);
        }
        let style = self.style_of_undisplayed(host, node)?;
        self.nth_cache.clear();
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        let parent_box = self.box_around(node, &style, pseudo);
        let around = Around { parent: Some(&style), root: root.as_ref(), parent_box, device: None };
        let base = self.compute(host, node, around, Some((pseudo, Eagerness::Ungenerated)), None)?;
        Some(self.animate_ungenerated(host, Key::pseudo(node, pseudo), around, base))
    }

    pub fn anonymous_style(&mut self, parent: &ComputedStyle, display: Display) -> Option<Arc<ComputedStyle>> {
        use crate::values::ToCss;
        let declarations = Arc::new(DeclarationBlock::parse_in(&format!("display: {}", display.css()), ParseMode::UserAgent));
        self.style_of_nothing(&declarations, Some(parent), None, &|_, _| None)
    }

    pub fn detached_style(
        &mut self,
        declarations: &Arc<DeclarationBlock>,
        parent: Option<&ComputedStyle>,
        metrics: &dyn Fn(&FontFace, f32) -> Option<FontMetrics>,
    ) -> Option<Arc<ComputedStyle>> {
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|e| e.style.clone());
        self.style_of_nothing(declarations, parent, root.as_deref(), metrics)
    }

    fn style_of_nothing(
        &mut self,
        declarations: &Arc<DeclarationBlock>,
        parent: Option<&ComputedStyle>,
        root: Option<&ComputedStyle>,
        metrics: &dyn Fn(&FontFace, f32) -> Option<FontMetrics>,
    ) -> Option<Arc<ComputedStyle>> {
        let initial = self.initial()?;
        let attr = |_: &str, _: &str| None;
        let registry = self.stylist.registry(&self.device);
        let env = |name: &str| self.stylist.environment.get(name);
        let style = cascade(Inputs {
            applied: Vec::new(),
            inline: None,
            animation: None,
            animated: None,
            hints: Some(declarations),
            parent,
            root,
            initial: &initial,
            device: &self.device,
            is_root: false,
            html_table: false,
            mathml: false,
            legend: false,
            top_layer: false,
            control: None,
            select_part: SelectPart::Inside,
            quirks: self.atoms.quirks(),
            parent_box: None,
            attr: &attr,
            env: &env,
            calls: None,
            tree_of: &|_| None,
            registry: registry.as_ref(),
            base: self.base.as_ref(),
            pseudo: None,
            metrics: &metrics,
            siblings: None,
            random: None,
            trace: None,
            parsed: None,
            container: None,
            anchored: None,
            highlight: None,
            keyframe: false,
        });
        Some(Arc::new(style))
    }

    pub fn value_source(&mut self, host: &impl Host, node: NodeId, pseudo: Option<Pseudo>, name: &str) -> Option<ValueSource> {
        let Some(PropertyId::Longhand(id)) = PropertyId::parse(name) else { return None };
        self.tree.get(node)?;
        let parent_node = self.tree.flat_parent(node);
        let (style, parent, parent_box) = match pseudo {
            Some(p) => {
                let element_style = self.style_of_undisplayed(host, node)?;
                let style = self.pseudo_style_of(host, node, p)?;
                let parent_box = self.box_around(node, &element_style, p);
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
        self.compute(host, node, Around { parent: parent.as_ref(), root: root.as_ref(), parent_box, device: None }, eagerness, Some(&trace))?;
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

    pub(super) fn recompute(&mut self, host: &impl Host) {
        self.stats.full += 1;
        self.restyled = Restyled::All;
        self.containers.clear();
        self.marked.clear();
        self.marked_all = false;
        for (parent, _) in std::mem::take(&mut self.queued) {
            if let Some(parent) = self.tree.get_mut(parent) {
                parent.child_flags &= !(CHILDREN_QUEUED | CHILDREN_QUEUED_SHADOW | CHILDREN_MOVED | CHILDREN_MOVED_SHADOW);
            }
        }
        if self.stylist.shortcuts {
            self.cache.begin(&self.device);
        }
        self.stylist.begin_pass();
        self.recompute_all(host);
        self.stylist.end_pass();
        self.cache.end();
        self.custom_memo.clear();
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
            let parent = self.tree.flat_parent(node);
            let parent_style = parent.and_then(|p| self.tree.get(p)).and_then(|e| e.style.clone());
            if node != root && parent_style.as_deref().is_none_or(ComputedStyle::is_display_none) {
                cursor = self.tree.after(node, root, true);
                continue;
            }
            let parent_box = self.parent_box(parent);
            self.count_restyled(node);
            let around = Around { parent: parent_style.as_ref(), root: root_style.as_ref(), parent_box, device: None };
            let Some(style) = self.compute(host, node, around, None, None) else {
                return;
            };
            let computed = self.animate_style(host, Key::element(node), around, style, false);
            let (old, old_pseudos) = previous.remove(&node).unwrap_or((None, None));
            let computed = keep_unchanged_custom(old.as_ref(), computed, &mut self.custom_memo);
            let impact = impact_of(old.as_ref(), Some(&computed), &mut self.custom_memo);
            let style = match old.clone() {
                Some(o) if impact.is_none() => o,
                _ => computed,
            };
            if Some(node) == self.tree.document_element {
                root_style = Some(style.clone());
            }
            let skip_children = style.is_display_none();
            if let Some(e) = self.tree.get_mut(node) {
                e.style = Some(style.clone());
            }
            let mut pseudo_styles = self.compute_pseudos(host, node, (&style, root_style.as_ref()), None);
            keep_unchanged_pseudos(old_pseudos.as_deref(), &mut pseudo_styles, &mut self.custom_memo);
            self.note_changes(node, (old.as_ref(), old_pseudos.as_deref()), (Some(&style), pseudo_styles.as_deref()), Some(impact));
            if let Some(e) = self.tree.get_mut(node) {
                e.pseudo_styles = pseudo_styles;
            }
            cursor = if skip_children { None } else { self.tree.first_shadow(node).or_else(|| self.tree.get(node).and_then(|e| e.first_child)) }
                .or_else(|| self.tree.after(node, root, true));
        }
    }

    pub(super) fn box_around(&self, node: NodeId, style: &ComputedStyle, pseudo: Pseudo) -> Option<ParentBox> {
        let beside = pseudo.is_beside_element() && self.tree.document_element != Some(node);
        match pseudo {
            Pseudo::ScrollMarker | Pseudo::ColumnMarker => None,
            _ if beside || *style.groups.display() == Display::Contents => self.parent_box(self.tree.flat_parent(node)),
            _ => Some(ParentBox::of(style)),
        }
    }

    pub(super) fn parent_box(&self, mut parent: Option<NodeId>) -> Option<ParentBox> {
        while let Some(p) = parent {
            let e = self.tree.get(p)?;
            let style = e.style.as_ref()?;
            if *style.groups.display() != Display::Contents {
                return Some(ParentBox::of(style));
            }
            parent = self.tree.flat_parent(p);
        }
        None
    }
}
