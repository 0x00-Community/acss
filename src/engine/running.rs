use std::collections::HashMap;
use std::sync::Arc;

use super::animate::{after_iterations, blend, composite_with, repeated};
use super::script::Scripted;
use super::timelines::{Driver as Driven, OwnRange, Progress};
use super::timing::{Converted, Overrides, Phase, Position, Seen, Timing, animation_events, by_scroll, cycle};
use super::{AnimationLayer, Around, Eagerness, Engine, Host};
use crate::animation::{AnimationEvent, AnimationId, Driver, EventKind, Playback};
use crate::cascade::Animated;
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::{Declaration, DeclarationBlock, Groups, LonghandId, LonghandSet, PropertyId};
use crate::selectors::Pseudo;
use crate::style::{Animates, ComputedStyle};
use crate::stylesheets::keyframes::KeyframesRule;
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::animate::{AnimateContext, Procedure, custom};
use crate::values::animation::{
    AnimationName, Composition, ComputedAnimationDuration, ComputedEasing, TimelineOf, TransitionBehavior, TransitionProperties, TransitionProperty,
};
use crate::values::{ToComputed, Uses};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Key {
    pub(crate) node: NodeId,
    pub(crate) pseudo: Option<Pseudo>,
}

impl std::hash::Hash for Key {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.node.hash(state);
        if let Some(p) = self.pseudo {
            state.write_usize(p.index());
        }
    }
}

impl Key {
    pub(crate) fn element(node: NodeId) -> Key {
        Key { node, pseudo: None }
    }

    pub(crate) fn pseudo(node: NodeId, pseudo: Pseudo) -> Key {
        Key { node, pseudo: Some(pseudo) }
    }

    pub(super) fn subject(self) -> Option<(Pseudo, Eagerness<'static>)> {
        self.pseudo.map(|p| (p, Eagerness::Ungenerated))
    }

    fn unrendered(self, style: &ComputedStyle) -> bool {
        self.pseudo.is_some() && *style.groups.content() == crate::values::content::ContentOf::None
    }
}

#[derive(Default)]
pub(crate) struct Running {
    pub(super) css: Vec<CssAnimation>,
    pub(super) transitions: Vec<Transition>,
    after: Option<Arc<ComputedStyle>>,
    base: Option<Arc<ComputedStyle>>,
    important: Option<LonghandSet>,
    customs: Option<Arc<DeclarationBlock>>,
    transitioned: Option<Arc<DeclarationBlock>>,
    scripted: LonghandSet,
    animated: LonghandSet,
}

#[derive(Default)]
struct Led {
    set: LonghandSet,
    sources: Vec<(LonghandId, Arc<ComputedStyle>)>,
}

impl Led {
    fn settle(&self, style: &Arc<ComputedStyle>, animated: &LonghandSet) -> Arc<ComputedStyle> {
        let mut out = style.clone();
        for (id, to) in self.sources.iter().filter(|(id, _)| !animated.contains(*id)) {
            crate::properties::copy(&mut Arc::make_mut(&mut out).groups, *id, &to.groups);
        }
        out
    }
}

type StateOfValues = (Option<LonghandSet>, Option<Arc<DeclarationBlock>>, LonghandSet);

impl Running {
    fn on_document_clock(&self) -> bool {
        !self.transitions.is_empty() || self.css.iter().any(|a| a.scroll.is_none())
    }

    pub(super) fn state_of_values(&mut self) -> StateOfValues {
        (self.important, self.customs.clone(), self.scripted)
    }

    pub(super) fn restore_state_of_values(&mut self, state: StateOfValues) {
        (self.important, self.customs, self.scripted) = state;
    }

    pub(super) fn has_scroll_driven(&self) -> bool {
        self.css.iter().any(|a| a.scroll.is_some())
    }

    pub(super) fn base_style(&self) -> Option<Arc<ComputedStyle>> {
        self.base.clone()
    }

    pub(super) fn scroll_driven(&self, new: bool) -> impl Iterator<Item = (usize, &Driven)> {
        let taken = move |s: &&ScrollDriven| new || s.progress.is_some();
        self.css.iter().enumerate().filter_map(move |(slot, a)| a.scroll.as_ref().filter(taken).map(|s| (slot, &s.driver)))
    }

    pub(super) fn set_progress(&mut self, wanted: &[(usize, Option<Progress>)]) -> bool {
        let mut changed = false;
        for (slot, progress) in wanted {
            if let Some(scroll) = self.css.get_mut(*slot).and_then(|a| a.scroll.as_mut())
                && scroll.progress != *progress
            {
                scroll.progress = *progress;
                changed = true;
            }
        }
        changed
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum TransitionOf {
    Longhand(LonghandId),
    Custom(Name),
}

impl TransitionOf {
    pub(super) fn name(&self) -> &str {
        match self {
            TransitionOf::Longhand(id) => id.name(),
            TransitionOf::Custom(name) => name.as_str(),
        }
    }

    pub(super) fn value(&self, style: &ComputedStyle) -> String {
        match self {
            TransitionOf::Longhand(id) => style.longhand_css(*id),
            TransitionOf::Custom(name) => style.custom_value(name).map(|v| v.to_string()).unwrap_or_default(),
        }
    }

    fn same(&self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
        match self {
            TransitionOf::Longhand(id) => crate::properties::same(&a.groups, &b.groups, *id),
            TransitionOf::Custom(name) => a.custom_value(name) == b.custom_value(name),
        }
    }
}

struct Moved<'a> {
    longhands: LonghandSet,
    customs: [Option<&'a Arc<DeclarationBlock>>; 2],
}

impl Moved<'_> {
    fn contains(&self, of: &TransitionOf) -> bool {
        match of {
            TransitionOf::Longhand(id) => self.longhands.contains(*id),
            TransitionOf::Custom(name) => self.customs.iter().flatten().any(|block| declares_custom(block, name)),
        }
    }
}

fn declares_custom(block: &DeclarationBlock, name: &Name) -> bool {
    block.entries().iter().any(|e| matches!(&e.decl, Declaration::Custom(n, _) if n == name))
}

pub(super) struct Transition {
    pub(super) animation: AnimationId,
    pub(super) generation: u64,
    pub(super) playback: Playback,
    pub(super) seen: Option<Phase>,
    told_until: f64,
    interval_start: f64,
    pub(super) of: TransitionOf,
    pub(super) from: Arc<ComputedStyle>,
    pub(super) to: Arc<ComputedStyle>,
    pub(super) delay: f64,
    pub(super) duration: f64,
    pub(super) easing: ComputedEasing,
    allow_discrete: bool,
    reversing: Arc<ComputedStyle>,
    shortening: f64,
}

impl Transition {
    fn active(&self, now: f64) -> f64 {
        self.playback.local(now).unwrap_or(0.0) - self.delay
    }

    pub(super) fn is_over(&self, now: f64) -> bool {
        if self.playback.rate < 0.0 { self.playback.local(now).unwrap_or(0.0) <= 0.0 } else { self.active(now) >= self.duration }
    }

    fn eased(&self, now: f64) -> f64 {
        let active = self.active(now);
        let progress = if self.duration > 0.0 { (active / self.duration).clamp(0.0, 1.0) } else { f64::from(active >= 0.0) };
        self.easing.apply(progress, active < 0.0)
    }
}

struct Wanted {
    of: TransitionOf,
    duration: f64,
    delay: f64,
    easing: ComputedEasing,
    allow_discrete: bool,
}

fn sample_at(t: &Transition, base: &ComputedStyle, now: f64, cx: &AnimateContext) -> ComputedStyle {
    let eased = t.eased(now);
    let driver = Driver::CssTransition { all: false, allow_discrete: t.allow_discrete };
    let cx = cx.allowing_keywords(super::animate::allows_keywords(&t.to));
    let mut out = base.clone();
    match &t.of {
        TransitionOf::Longhand(id) => blend(&t.from, &t.to, std::iter::once(*id), (eased, driver), &cx, (&mut out, &mut LonghandSet::default())),
        TransitionOf::Custom(name) => custom_between(t, name, eased, &cx).put(&mut out, name),
    }
    out
}

fn custom_between(t: &Transition, name: &Name, progress: f64, cx: &AnimateContext) -> MovingCustom {
    let (a, b) = (MovingCustom::of(&t.from, name), MovingCustom::of(&t.to, name));
    let registration = t.to.registry.as_ref().and_then(|r| r.get(name)).map(|r| &**r);
    match custom::animate(registration, a.value.as_deref(), b.value.as_deref(), t.to.color(), Procedure::Interpolate { progress }, cx) {
        Ok(value) => MovingCustom::joined(Some(value), &a, &b),
        Err(_) if progress < 0.5 && t.allow_discrete => a,
        Err(_) => b,
    }
}

fn declares_transitions(style: &ComputedStyle) -> bool {
    let g = &style.groups;
    let TransitionProperties::List(list) = g.transition_property() else { return false };
    let seconds = |v: Option<f64>| v.unwrap_or(0.0);
    (0..list.len()).any(|i| seconds(cycle(&g.transition_duration().0, i).map(|s| s.0)).max(0.0) + seconds(cycle(&g.transition_delay().0, i).map(|s| s.0)) > 0.0)
}

fn transition_params(style: &ComputedStyle) -> Vec<Wanted> {
    let g = &style.groups;
    let TransitionProperties::List(list) = g.transition_property() else { return Vec::new() };
    let seconds = |v: Option<f64>| v.unwrap_or(0.0) * 1000.0;
    let mut wanted: Vec<Wanted> = Vec::new();
    let mut seen = LonghandSet::default();
    let mut customs = std::collections::HashSet::new();
    let mut left = LonghandId::COUNT;
    for (index, entry) in list.iter().enumerate().rev() {
        if left == 0 && customs.len() >= limits::TRANSITIONS_PER_ELEMENT {
            break;
        }
        let mut custom = None;
        let ids: Vec<LonghandId> = match entry {
            TransitionProperty::All => {
                LonghandId::ALL.iter().copied().filter(|id| id.animation() != crate::properties::Animation::None && id.logical().is_none()).collect()
            }
            TransitionProperty::Ident(name) => match PropertyId::parse(name) {
                Some(PropertyId::Longhand(id)) => vec![style.axes.to_physical(id)],
                Some(PropertyId::Shorthand(id)) => id.longhands().iter().map(|l| style.axes.to_physical(*l)).collect(),
                Some(PropertyId::Custom(name)) => {
                    if customs.len() < limits::TRANSITIONS_PER_ELEMENT && customs.insert(name.clone()) {
                        custom = Some(name);
                    }
                    Vec::new()
                }
                None => Vec::new(),
            },
        };
        let duration = seconds(cycle(&g.transition_duration().0, index).map(|s| s.0)).max(0.0);
        let delay = seconds(cycle(&g.transition_delay().0, index).map(|s| s.0));
        let easing = cycle(&g.transition_timing_function().0, index).unwrap_or(ComputedEasing::Ease);
        let allow_discrete = cycle(&g.transition_behavior().0, index) == Some(TransitionBehavior::AllowDiscrete);
        for id in ids {
            if seen.contains(id) {
                continue;
            }
            seen.insert(id);
            left = left.saturating_sub(1);
            wanted.push(Wanted { of: TransitionOf::Longhand(id), duration, delay, easing: easing.clone(), allow_discrete });
        }
        if let Some(name) = custom {
            wanted.push(Wanted { of: TransitionOf::Custom(name), duration, delay, easing, allow_discrete });
        }
    }
    wanted
}

fn transitionable(
    of: &TransitionOf,
    (before, after): (&ComputedStyle, &ComputedStyle),
    allow_discrete: bool,
    cx: &AnimateContext,
    scratch: &mut Option<Groups>,
) -> bool {
    let id = match of {
        TransitionOf::Longhand(id) => *id,
        TransitionOf::Custom(name) => {
            let registration = after.registry.as_ref().and_then(|r| r.get(name)).map(|r| &**r);
            let (a, b) = (before.custom_value(name), after.custom_value(name));
            let halfway = Procedure::Interpolate { progress: 0.5 };
            return allow_discrete || custom::animate(registration, a.as_deref(), b.as_deref(), after.color(), halfway, cx).is_ok();
        }
    };
    if id.animation() == crate::properties::Animation::None {
        return false;
    }
    let scratch = scratch.get_or_insert_with(|| after.groups.clone());
    if crate::properties::animate(scratch, id, &before.groups, &after.groups, Procedure::Interpolate { progress: 0.5 }, cx) {
        return true;
    }
    if id == LonghandId::Visibility && (before.longhand_css(id) == "visible" || after.longhand_css(id) == "visible") {
        return true;
    }
    allow_discrete
}

pub(super) struct CssAnimation {
    pub(super) id: AnimationId,
    pub(super) generation: u64,
    pub(super) name: Arc<str>,
    pub(super) rule: Arc<KeyframesRule>,
    pub(super) playback: Playback,
    pub(super) timing: Timing,
    pub(super) overrides: Overrides,
    pub(super) own_keyframes: Option<(Arc<KeyframesRule>, Composition)>,
    pub(super) own_play_state: bool,
    pub(super) own_range: OwnRange,
    paused: bool,
    ticking: bool,
    applies: bool,
    pub(super) seen: Option<Seen>,
    told_until: f64,
    active_span: (f64, f64),
    pub(super) keyframe_styles: HashMap<usize, Arc<ComputedStyle>>,
    pub(super) scroll: Option<ScrollDriven>,
    placed: Option<Placed>,
}

pub(super) struct Placed {
    of: Arc<KeyframesRule>,
    by: Option<Progress>,
    rule: Arc<KeyframesRule>,
}

fn placed(rule: &Arc<KeyframesRule>, by: Option<Progress>, kept: &mut Option<Placed>, styles: &mut HashMap<usize, Arc<ComputedStyle>>) -> Arc<KeyframesRule> {
    if !rule.ranged() {
        return rule.clone();
    }
    let same = |old: Option<Progress>| match (&old, &by) {
        (Some(old), Some(now)) => old.same_ranges(now),
        (old, now) => old.is_none() && now.is_none(),
    };
    if let Some(kept) = kept.as_ref().filter(|kept| Arc::ptr_eq(&kept.of, rule) && same(kept.by)) {
        return kept.rule.clone();
    }
    styles.clear();
    let now = Arc::new(rule.placed(|range, at| by?.place(range, at)));
    *kept = Some(Placed { of: rule.clone(), by, rule: now.clone() });
    now
}

pub(super) struct ScrollDriven {
    pub(super) driver: Driven,
    pub(super) progress: Option<Progress>,
    pub(super) aligned: bool,
    pub(super) auto_duration: bool,
    pub(super) stands: bool,
    elapsed: f64,
}

impl ScrollDriven {
    pub(super) fn new(driver: Driven, aligned: bool, auto_duration: bool) -> ScrollDriven {
        ScrollDriven { driver, progress: None, aligned, auto_duration, stands: false, elapsed: 0.0 }
    }

    pub(super) fn converted(&self, t: &Timing, playback: Playback) -> Converted {
        let playback = Playback { hold: playback.hold.or(self.stands.then_some(0.0)), ..playback };
        by_scroll(t, self.auto_duration, self.progress, playback, self.aligned)
    }
}

struct Target<'a> {
    key: Key,
    around: Around<'a>,
    base: &'a Arc<ComputedStyle>,
}

struct Effect<'a> {
    rule: &'a KeyframesRule,
    timing: &'a Timing,
    at: Position,
    styles: &'a mut HashMap<usize, Arc<ComputedStyle>>,
}

type Segment<'a> = (Vec<LonghandId>, Vec<&'a Name>);

type Ends = (Option<usize>, Option<usize>, Option<usize>);

type MovingBlocks = (Option<Arc<DeclarationBlock>>, Option<Arc<DeclarationBlock>>);

pub(super) struct Stack<'a> {
    pub(super) out: &'a mut ComputedStyle,
    below: LonghandSet,
    pub(super) set: &'a mut LonghandSet,
    budget: usize,
    pub(super) uses: Uses,
    customs: MovingCustoms,
}

impl<'a> Stack<'a> {
    pub(super) fn new(out: &'a mut ComputedStyle, set: &'a mut LonghandSet) -> Stack<'a> {
        Stack { out, below: LonghandSet::default(), set, budget: limits::ANIMATION_WORK, uses: Uses::default(), customs: MovingCustoms::new() }
    }
}

type MovingCustoms = std::collections::BTreeMap<Name, MovingCustom>;

#[derive(Clone, Default)]
pub(super) struct MovingCustom {
    pub(super) value: Option<Arc<str>>,
    tainted: bool,
}

impl MovingCustom {
    pub(super) fn of(style: &ComputedStyle, name: &Name) -> MovingCustom {
        MovingCustom { value: style.custom_value(name), tainted: style.custom_taint.as_ref().is_some_and(|t| t.contains(name)) }
    }

    pub(super) fn joined(value: Option<Arc<str>>, a: &MovingCustom, b: &MovingCustom) -> MovingCustom {
        MovingCustom { value, tainted: a.tainted || b.tainted }
    }

    pub(super) fn put(self, style: &mut ComputedStyle, name: &Name) {
        custom::set(style, name, self.value, self.tainted);
    }
}

impl Stack<'_> {
    pub(super) fn charge(&mut self, cost: usize) -> bool {
        match self.budget.checked_sub(cost) {
            Some(left) => {
                self.budget = left;
                true
            }
            None => {
                self.budget = 0;
                false
            }
        }
    }
}

pub(super) fn with_uses(style: Arc<ComputedStyle>, uses: Uses) -> Arc<ComputedStyle> {
    if style.uses.contains(uses) {
        return style;
    }
    let mut style = style;
    let merged = style.uses.union(uses);
    Arc::make_mut(&mut style).uses = merged;
    style
}

fn is_current(phase: Phase, rate: f64) -> bool {
    match phase {
        Phase::Before => rate > 0.0,
        Phase::Active => true,
        Phase::After => rate < 0.0,
    }
}

fn with_animates(mut style: Arc<ComputedStyle>, animates: Animates) -> Arc<ComputedStyle> {
    if style.animates != animates {
        Arc::make_mut(&mut style).animates = animates;
    }
    style
}

impl Engine {
    pub fn set_time(&mut self, now: f64) {
        if !now.is_finite() || now <= self.now {
            if now < self.now {
                log::debug!("acss: set_time({now}) is earlier than the timeline's {}; the document timeline does not go back, ignored", self.now);
            }
            return;
        }
        self.now = now;
        let mut nodes: Vec<NodeId> = self.running.iter().filter(|(_, r)| r.on_document_clock()).map(|(k, _)| k.node).collect();
        nodes.extend(self.scripted.iter().filter(|(_, list)| list.iter().any(Scripted::advances)).map(|(k, _)| k.node));
        for node in nodes {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
    }

    pub fn time(&self) -> f64 {
        self.now
    }

    pub fn needs_tick(&self) -> bool {
        let now = self.now;
        let running =
            |r: &Running| r.css.iter().any(|a| a.ticking && a.playback.advances()) || r.transitions.iter().any(|t| t.playback.advances() && !t.is_over(now));
        self.running.values().any(running) || self.scripted.values().flatten().any(|a| a.applied && a.advances())
    }

    pub(super) fn forget_unstyled_animations(&mut self) {
        let tree = &self.tree;
        let styled = |key: &Key| {
            tree.get(key.node).is_some_and(|e| {
                e.in_document
                    && e.style.is_some()
                    && key.pseudo.is_none_or(|p| e.pseudo_styles.as_ref().and_then(|s| s.get(p.index())).is_some_and(Option::is_some))
            })
        };
        let gone: Vec<Key> = self.running.keys().copied().filter(|key| !styled(key)).collect();
        self.derived.retain(|node, _| tree.get(*node).is_some_and(|e| e.in_document && e.style.is_some()));
        for (key, list) in &mut self.scripted {
            if !styled(key) {
                list.iter_mut().for_each(|a| a.applied = false);
            }
        }
        for key in gone {
            self.cancel_all(key);
        }
    }

    fn cancel_all(&mut self, key: Key) {
        let Some(state) = self.running.remove(&key) else { return };
        for a in &state.css {
            self.cancel_animation(key, a);
        }
        for t in &state.transitions {
            self.cancel_transition(key, t);
        }
    }

    pub(super) fn cancel_running(&mut self, nodes: &[NodeId]) {
        if self.running.is_empty() && self.before_change.is_empty() {
            return;
        }
        for &node in nodes {
            for key in std::iter::once(Key::element(node)).chain(Pseudo::ANIMATED.into_iter().map(|p| Key::pseudo(node, p))) {
                self.before_change.remove(&key);
                self.cancel_all(key);
            }
        }
    }

    pub fn take_events(&mut self) -> Vec<AnimationEvent> {
        let mut events = std::mem::take(&mut self.events);
        AnimationEvent::sort(&mut events);
        events
    }

    fn queue_event(&mut self, key: Key, animation: AnimationId, (kind, name): (EventKind, Arc<str>), (elapsed, at): (f64, f64)) {
        if self.events.len() >= limits::ANIMATION_EVENTS {
            if !self.events_dropped {
                log::warn!("acss: the animation event queue is full; later events are dropped until the host takes them");
                self.events_dropped = true;
            }
            return;
        }
        self.events_dropped = false;
        let elapsed = if elapsed.is_finite() { elapsed } else { 0.0 };
        let at = if at.is_finite() { at } else { self.now };
        self.events.push(AnimationEvent { node: key.node, pseudo: key.pseudo, animation, kind, name, elapsed, at });
    }

    pub(super) fn cancel_animation(&mut self, key: Key, animation: &CssAnimation) {
        if matches!(animation.seen.map(|s| s.phase), Some(Phase::Before | Phase::Active)) {
            let now = self.now;
            let (delay, active_duration) = animation.active_span;
            let elapsed = match &animation.scroll {
                Some(scroll) => scroll.elapsed,
                None => (animation.playback.local(now).unwrap_or(0.0) - delay).min(active_duration).max(0.0) / 1000.0,
            };
            self.queue_event(key, animation.id, (EventKind::AnimationCancel, animation.name.clone()), (elapsed, now));
        }
    }

    pub(super) fn cancel_transition(&mut self, key: Key, transition: &Transition) {
        let now = self.now;
        if transition.seen.is_some() && !transition.is_over(now) {
            let elapsed = transition.active(now).min(transition.duration).max(0.0) / 1000.0;
            self.queue_event(key, transition.animation, (EventKind::TransitionCancel, Arc::from(transition.of.name())), (elapsed, now));
        }
    }

    pub(super) fn keep_before_change_styles(&mut self) {
        let mut kept = crate::hash::FastMap::default();
        for e in self.tree.iter() {
            let Some(style) = &e.style else { continue };
            kept.insert(Key::element(e.id), style.clone());
            for pseudo in Pseudo::ANIMATED {
                if let Some(s) = e.pseudo_styles.as_ref().and_then(|s| s.get(pseudo.index())).and_then(Option::clone) {
                    kept.insert(Key::pseudo(e.id, pseudo), s);
                }
            }
        }
        self.before_change = kept;
    }

    pub(super) fn animation_base(&self, key: Key) -> Option<Arc<ComputedStyle>> {
        if let Some(running) = self.running.get(&key) {
            return running.base.clone();
        }
        if !self.scripted.contains_key(&key) && !self.has_svg_effects(key) {
            return None;
        }
        let element = self.tree.get(key.node)?;
        match key.pseudo {
            None => element.style.clone(),
            Some(p) => element.pseudo_styles.as_ref()?.get(p.index())?.clone(),
        }
    }

    fn forget_transitions(&mut self, running: Option<&mut Running>) {
        for t in running.map(|r| std::mem::take(&mut r.transitions)).unwrap_or_default() {
            self.events.retain(|e| e.animation != t.animation);
        }
    }

    fn starting_style(&mut self, host: &impl Host, key: Key, around: Around) -> Option<Arc<ComputedStyle>> {
        if !self.stylist.has_starting_rules(&self.device) {
            return None;
        }
        let parent = match key.pseudo {
            Some(_) => Some(key.node),
            None => self.tree.flat_parent(key.node),
        };
        let settled = parent.and_then(|p| self.after_change_style(host, p, around));
        let around = Around { parent: settled.as_ref().or(around.parent), ..around };
        let style = self.compute_with(host, key.node, around, key.subject(), None, Some(AnimationLayer::Starting))?;
        (!style.is_display_none() && !key.unrendered(&style)).then_some(style)
    }

    fn after_change_style(&mut self, host: &impl Host, node: NodeId, around: Around) -> Option<Arc<ComputedStyle>> {
        let mut moving = Vec::new();
        let mut at = Some(node);
        let mut settled = None;
        while let Some(node) = at.filter(|n| self.derived.contains_key(n)) {
            settled = self.after_change.get(&node).cloned();
            if settled.is_some() {
                break;
            }
            moving.push(node);
            at = self.tree.flat_parent(node);
        }
        if moving.is_empty() {
            return settled;
        }
        let mut parent = settled.or_else(|| at.and_then(|n| self.tree.get(n)).and_then(|e| e.style.clone()));
        for node in moving.into_iter().rev() {
            let animated = self.running.get(&Key::element(node)).filter(|r| !r.css.is_empty() || !r.scripted.is_empty()).and_then(|r| r.after.clone());
            let style = match animated {
                Some(style) => style,
                None => {
                    let parent_box = self.parent_box(self.tree.flat_parent(node));
                    self.compute_with(host, node, Around { parent: parent.as_ref(), root: around.root, parent_box, device: None }, None, None, None)?
                }
            };
            self.after_change.insert(node, style.clone());
            parent = Some(style);
        }
        parent
    }

    pub(super) fn animate_style(&mut self, host: &impl Host, key: Key, around: Around, base: Arc<ComputedStyle>, ticking: bool) -> Arc<ComputedStyle> {
        let node = key.node;
        let inherited = self.inherited_derived(key, around, &base);
        let stored = self.tree.get(node).and_then(|e| match key.pseudo {
            None => e.style.clone(),
            Some(p) => e.pseudo_styles.as_ref().and_then(|s| s.get(p.index())).and_then(Option::clone),
        });
        let before = stored.or_else(|| self.before_change.remove(&key)).filter(|s| !s.is_display_none() && !key.unrendered(s));
        let mut running = self.running.remove(&key);
        let undisplayed = base.is_display_none() || key.unrendered(&base);
        let led = if undisplayed || !declares_transitions(&base) { Led::default() } else { self.led_by_transitions(key, &inherited) };
        let followed = match key.pseudo {
            None if running.is_none() && before.is_some() => self.derived.get(&node).copied().unwrap_or_default(),
            _ => LonghandSet::default(),
        };
        let before = match before {
            Some(_) if self.settling && self.fresh.contains(&key) => {
                self.forget_transitions(running.as_mut());
                None
            }
            None if !undisplayed && !self.containers.is_empty() => {
                self.fresh.insert(key);
                None
            }
            before => before,
        };
        let starts = before.is_none() && !undisplayed && declares_transitions(&base);
        let starting = if starts { self.starting_style(host, key, around) } else { None };
        let starts = starting.is_some();
        let before = before.or(starting);
        let names = !undisplayed && base.groups.animation_name().0.iter().any(|n| matches!(n, AnimationName::Name(_)));
        let transitions = before.is_some() && declares_transitions(&base);
        let scripted = self.scripted.contains_key(&key) || self.has_svg_effects(key);
        if !names && !transitions && !scripted && led.set.is_empty() && running.as_ref().is_none_or(|r| r.transitions.is_empty() && r.css.is_empty()) {
            self.record_derived(key, inherited);
            return base;
        }
        let previous_after = match &running {
            Some(r) if !starts => r.after.clone(),
            _ => before.clone(),
        };
        let mut running = running.unwrap_or_default();
        if !ticking {
            running.important = None;
            for a in &mut running.css {
                a.keyframe_styles.clear();
            }
            for a in self.scripted.get_mut(&key).into_iter().flatten() {
                a.keyframe_styles.clear();
            }
            self.forget_svg_styles(key);
        }
        let bare = base.clone();
        running.base = Some(base.clone());
        let scripted_before = std::mem::take(&mut running.scripted);
        let customs_before = running.customs.clone();
        let list = if undisplayed { Vec::new() } else { self.list_css_animations(key, &base, &mut running.css) };
        if undisplayed {
            for gone in std::mem::take(&mut running.css) {
                self.cancel_animation(key, &gone);
            }
        }
        let mut effects = self.scripted.remove(&key).unwrap_or_default();
        let (after, animated) = self.run_animations(host, (key, around, ticking), base, &list, (&mut running, &mut effects));
        if !effects.is_empty() {
            self.scripted.insert(key, effects);
        }
        let settled = led.settle(&after, &animated);
        match &before {
            Some(before) => {
                let own = animated.union(&scripted_before);
                let longhands = own.union(&inherited.without(&led.set.without(&followed)));
                let excluded = Moved { longhands, customs: [running.customs.as_ref(), customs_before.as_ref()] };
                self.update_transitions(key, (before, previous_after.as_ref()), (&settled, &bare), &excluded, &mut running.transitions);
            }
            None => {
                for t in std::mem::take(&mut running.transitions) {
                    self.cancel_transition(key, &t);
                }
            }
        }
        let now = self.now;
        let kept_rendered = running.transitions.iter().any(|t| t.of == TransitionOf::Longhand(LonghandId::Display) && !t.is_over(now));
        if (after.is_display_none() && !kept_rendered) || key.unrendered(&after) {
            for t in std::mem::take(&mut running.transitions) {
                self.cancel_transition(key, &t);
            }
        }
        let uses = after.uses;
        running.after = Some(settled);
        running.animated = animated;
        let customs = running.customs.clone();
        let (style, transitioned, moving) = self.apply_transitions(host, (key, around), (after, animated, customs.as_ref()), &mut running.transitions);
        running.transitioned = moving;
        let style = with_uses(style, uses);
        let style = with_animates(style, self.animates(key, &running));
        self.record_derived(key, animated.union(&transitioned).union(&inherited));
        if scripted || !running.css.is_empty() || !running.transitions.is_empty() || !led.set.is_empty() {
            self.running.insert(key, running);
        }
        style
    }

    fn animates(&self, key: Key, running: &Running) -> Animates {
        let mut out = Animates::default();
        for animation in running.css.iter().filter(|a| a.applies) {
            out = out.union(animation.rule.animates);
        }
        for animation in self.scripted.get(&key).into_iter().flatten().filter(|a| a.applies) {
            out = out.union(animation.rule.animates);
        }
        for t in &running.transitions {
            if let TransitionOf::Longhand(id) = t.of {
                out.note(id);
            }
        }
        out
    }

    pub(super) fn moving_customs(&self, node: NodeId, pseudo: Option<Pseudo>) -> MovingBlocks {
        self.running.get(&Key { node, pseudo }).map(|r| (r.customs.clone(), r.transitioned.clone())).unwrap_or_default()
    }

    fn writes_directly(&self, host: &impl Host, key: Key, style: &ComputedStyle, set: &LonghandSet) -> bool {
        let control = || if key.pseudo.is_none() { self.control(host, key.node) } else { None };
        LonghandSet::DIRECT.contains_all(set) && !crate::cascade::control_resets(control(), &style.groups, set)
    }

    fn inherited_derived(&self, key: Key, around: Around, style: &ComputedStyle) -> LonghandSet {
        let parent = match key.pseudo {
            Some(_) => Some(key.node),
            None => self.tree.flat_parent(key.node),
        };
        let Some(from_parent) = parent.and_then(|p| self.derived.get(&p)) else { return LonghandSet::default() };
        let Some(parent_style) = around.parent else { return LonghandSet::default() };
        let mut out = LonghandSet::default();
        for id in from_parent.iter() {
            if id.inherited() && crate::properties::same(&style.groups, &parent_style.groups, id) {
                out.insert(id);
            }
        }
        out
    }

    fn led_by_transitions(&self, key: Key, inherited: &LonghandSet) -> Led {
        let mut led = Led::default();
        let mut left = *inherited;
        let mut at = match key.pseudo {
            Some(_) => Some(key.node),
            None => self.tree.flat_parent(key.node),
        };
        while let Some(node) = at.filter(|n| !left.is_empty() && self.derived.contains_key(n)) {
            if let Some(running) = self.running.get(&Key::element(node)) {
                left = left.without(&running.animated);
                for t in &running.transitions {
                    if let TransitionOf::Longhand(id) = t.of
                        && left.contains(id)
                    {
                        left.remove(id);
                        led.set.insert(id);
                        led.sources.push((id, t.to.clone()));
                    }
                }
            }
            at = self.tree.flat_parent(node);
        }
        led
    }

    fn record_derived(&mut self, key: Key, set: LonghandSet) {
        if key.pseudo.is_some() {
            return;
        }
        let node = key.node;
        if set.is_empty() {
            self.derived.remove(&node);
        } else {
            self.derived.insert(node, set);
        }
    }

    pub(super) fn list_css_animations(&mut self, key: Key, base: &Arc<ComputedStyle>, running: &mut Vec<CssAnimation>) -> Vec<Converted> {
        let now = self.now;
        let generation = self.generation;
        let mut old = std::mem::take(running);
        let list = base.groups.animation_name().0.clone();
        let mut timings = Vec::new();
        for (index, name) in list.iter().enumerate().take(limits::ANIMATIONS_PER_ELEMENT) {
            let AnimationName::Name(name) = name else { continue };
            let timeline = cycle(&base.groups.animation_timeline().0, index).unwrap_or(TimelineOf::Auto);
            let Some(rule) = self.stylist.keyframes(&self.device, &self.tree, base.animation_tree, name) else { continue };
            let mut t = Timing::of(base, index);
            let fresh = !old.iter().any(|a| *a.name == **name);
            let mut animation = match old.iter().position(|a| *a.name == **name) {
                Some(found) => old.remove(found),
                None => CssAnimation {
                    id: self.next_animation_id(),
                    generation,
                    name: name.as_str().into(),
                    rule: rule.clone(),
                    playback: Playback::started(now),
                    timing: Timing::default(),
                    overrides: Overrides::default(),
                    own_keyframes: None,
                    own_play_state: false,
                    own_range: (None, None),
                    paused: false,
                    ticking: true,
                    applies: true,
                    seen: None,
                    told_until: f64::NEG_INFINITY,
                    active_span: (0.0, 0.0),
                    keyframe_styles: HashMap::new(),
                    scroll: None,
                    placed: None,
                },
            };
            let rule = match &animation.own_keyframes {
                Some((own, composition)) => {
                    t.composition = *composition;
                    own.clone()
                }
                None => rule,
            };
            animation.overrides.apply(&mut t);
            if !Arc::ptr_eq(&animation.rule, &rule) {
                animation.keyframe_styles.clear();
            }
            animation.rule = rule;
            animation.timing = t.clone();
            let converted = if timeline == TimelineOf::Auto {
                if let Some(scroll) = animation.scroll.take() {
                    let left = scroll.converted(&t, animation.playback);
                    let kept = left.local.map(|local| local / left.timing.end() * t.end()).filter(|local| local.is_finite());
                    let rate = animation.playback.rate;
                    animation.playback = match kept {
                        Some(local) if animation.playback.hold.is_some() || rate == 0.0 => Playback { start: None, hold: Some(local), rate },
                        Some(local) => Playback { start: Some(now - local / rate), hold: None, rate },
                        None => Playback::started(now),
                    };
                    if kept.is_none() {
                        animation.paused = false;
                        animation.seen = None;
                    }
                }
                if t.paused != animation.paused {
                    animation.paused = t.paused;
                    let playback = animation.playback;
                    match (playback.local(now), animation.own_play_state) {
                        (None, _) | (_, true) => {}
                        (Some(local), false) if t.paused => animation.playback = Playback { start: None, hold: Some(local), ..playback },
                        (Some(local), false) => {
                            let start = if playback.rate == 0.0 { now } else { now - local / playback.rate };
                            animation.playback = Playback { start: Some(start), hold: None, ..playback };
                        }
                    }
                }
                Converted { local: animation.playback.local(now), rate: animation.playback.rate, timing: t, per_ms: None, at_edge: false }
            } else {
                let auto = cycle(&base.groups.animation_duration().0, index) == Some(ComputedAnimationDuration::Auto) && !animation.overrides.set_duration();
                let still = timeline == TimelineOf::None;
                let driver = Driven::Css(timeline, index, Box::new(animation.own_range.clone()));
                let rate = animation.playback.rate;
                let scroll = match &mut animation.scroll {
                    Some(scroll) => scroll,
                    none => {
                        let held = animation.playback.hold.filter(|_| animation.paused && !still);
                        let held = held.map(|local| local / t.end() * 100.0).map(|percent| if percent.is_finite() { percent } else { 0.0 });
                        animation.playback = Playback { start: None, hold: held, rate };
                        animation.paused = held.is_some();
                        none.insert(ScrollDriven { stands: fresh && still, ..ScrollDriven::new(driver.clone(), !still && held.is_none(), auto) })
                    }
                };
                scroll.auto_duration = auto;
                if still != matches!(scroll.driver, Driven::Css(TimelineOf::None, ..)) {
                    scroll.stands = false;
                    if !animation.own_play_state {
                        scroll.aligned = !still && !animation.paused;
                    }
                }
                if scroll.driver != driver {
                    scroll.driver = driver;
                    scroll.progress = None;
                }
                if t.paused != animation.paused && !animation.own_play_state {
                    let local = scroll.converted(&t, animation.playback).local;
                    if local.is_some() || !(t.paused || still) {
                        animation.paused = t.paused;
                        animation.playback = Playback { start: None, hold: local.filter(|_| t.paused), rate };
                        scroll.aligned = !t.paused && !still;
                    }
                }
                scroll.converted(&t, animation.playback)
            };
            running.push(animation);
            timings.push(converted);
        }
        for gone in old {
            self.cancel_animation(key, &gone);
        }
        timings
    }

    pub(super) fn run_animations(
        &mut self,
        host: &impl Host,
        (key, around, ticking): (Key, Around, bool),
        base: Arc<ComputedStyle>,
        timings: &[Converted],
        (state, scripted): (&mut Running, &mut Vec<Scripted>),
    ) -> (Arc<ComputedStyle>, LonghandSet) {
        let now = self.now;
        let running = &mut state.css;
        let device = self.device;
        let cx = AnimateContext::new(&device).allowing_keywords(super::animate::allows_keywords(&base)).with_font_size(base.font_size());
        let mut out = (*base).clone();
        let mut set = LonghandSet::default();
        let mut stack = Stack::new(&mut out, &mut set);
        let mut stopped = !self.apply_svg_effects(host, (key, around), &base, &cx, &mut stack);
        if stopped {
            log::warn!("acss: the SVG animations of one element ran out of its work budget; the rest of its animations are not applied this frame");
        }
        for (animation, converted) in running.iter_mut().zip(timings) {
            let t = &converted.timing;
            let Some(local) = converted.local else {
                animation.ticking = false;
                animation.applies = false;
                animation.keyframe_styles.clear();
                continue;
            };
            if stopped {
                animation.keyframe_styles.clear();
                continue;
            }
            let observed = t.position(local, converted.rate, converted.at_edge);
            let scroll_driven = animation.scroll.is_some();
            animation.ticking = observed.ticking && !scroll_driven;
            let waits = animation.scroll.as_ref().is_some_and(|s| s.stands);
            let events = if waits { Vec::new() } else { animation_events(animation.seen, &observed, t) };
            for (kind, elapsed) in events {
                let (elapsed, at) = match (scroll_driven, converted.per_ms) {
                    (false, _) => {
                        let turned_back = matches!((animation.seen.map(|s| s.phase), observed.seen.phase), (Some(Phase::After), _) | (_, Phase::Before));
                        let started = animation.playback.start.filter(|_| animation.playback.rate > 0.0 && !turned_back);
                        (elapsed, started.map_or(now, |start| start + (t.delay + elapsed * 1000.0) / animation.playback.rate))
                    }
                    (true, Some(per_ms)) if per_ms > 0.0 => (elapsed / per_ms, now),
                    (true, _) => (0.0, now),
                };
                animation.told_until = animation.told_until.max(at);
                self.queue_event(key, animation.id, (kind, animation.name.clone()), (elapsed, animation.told_until));
            }
            if let Some(scroll) = &mut animation.scroll {
                let active = (local - t.delay).min(t.active_duration()).max(0.0);
                scroll.elapsed = match converted.per_ms {
                    Some(per_ms) if per_ms > 0.0 => active / per_ms / 1000.0,
                    _ => 0.0,
                };
            }
            animation.seen = (!waits).then_some(observed.seen);
            animation.applies = observed.at.is_some() || animation.scroll.is_some() || is_current(observed.seen.phase, converted.rate);
            animation.active_span = (t.delay, t.active_duration());
            let Some(at) = observed.at else {
                animation.keyframe_styles.clear();
                continue;
            };
            let target = Target { key, around, base: &base };
            let progress = animation.scroll.as_ref().and_then(|s| s.progress);
            let rule = placed(&animation.rule, progress, &mut animation.placed, &mut animation.keyframe_styles);
            let mut effect = Effect { rule: &rule, timing: t, at, styles: &mut animation.keyframe_styles };
            stopped = !self.apply_keyframes(host, &target, &mut effect, &cx, &mut stack);
            if stopped {
                log::warn!("acss: animations on one element ran out of their work budget; the rest of them are not applied this frame");
                animation.keyframe_styles.clear();
            }
        }
        stack.below = std::mem::take(stack.set);
        for animation in scripted.iter_mut() {
            let converted = animation.scroll.as_ref().map(|scroll| scroll.converted(&animation.timing, animation.playback));
            let (timing, local, at_edge) = match &converted {
                Some(c) => (&c.timing, c.local, c.at_edge),
                None => (&animation.timing, animation.playback.local(now), false),
            };
            let observed = local.map(|local| timing.position(local, animation.playback.rate, at_edge));
            animation.applied = true;
            animation.ticking = converted.is_none() && observed.as_ref().is_some_and(|o| o.ticking);
            animation.applies =
                observed.as_ref().is_some_and(|o| o.at.is_some() || animation.scroll.is_some() || is_current(o.seen.phase, animation.playback.rate));
            let Some(at) = observed.and_then(|o| o.at).filter(|_| !stopped) else {
                animation.keyframe_styles.clear();
                continue;
            };
            let target = Target { key, around, base: &base };
            let progress = animation.scroll.as_ref().and_then(|s| s.progress);
            let rule = placed(&animation.rule, progress, &mut animation.placed, &mut animation.keyframe_styles);
            let mut effect = Effect { rule: &rule, timing, at, styles: &mut animation.keyframe_styles };
            stopped = !self.apply_keyframes(host, &target, &mut effect, &cx, &mut stack);
            if stopped {
                log::warn!("acss: animations on one element ran out of their work budget; the rest of them are not applied this frame");
                animation.keyframe_styles.clear();
            }
        }
        let uses = stack.uses.union(base.uses);
        let customs = std::mem::take(&mut stack.customs);
        let below = stack.below;
        state.scripted = set;
        let set = below.union(&set);
        state.customs = custom_block(customs);
        if set.is_empty() && state.customs.is_none() {
            return (base, set);
        }
        let direct = ticking
            && state.customs.is_none()
            && self.writes_directly(host, key, &out, &set)
            && state.important.is_some_and(|important| !important.intersects(&set));
        if direct {
            return (with_uses(Arc::new(out), uses), set);
        }
        let animated = Animated { set, groups: &out.groups, over_important: LonghandSet::default(), transitioned: None };
        let style = match self.compute_animated(host, (key.node, key.subject()), around, animated, state.customs.as_ref()) {
            Some((style, important)) => {
                state.important = Some(important);
                style
            }
            None => base,
        };
        (with_uses(style, uses), set)
    }

    fn update_transitions(
        &mut self,
        key: Key,
        (before, previous_after): (&Arc<ComputedStyle>, Option<&Arc<ComputedStyle>>),
        (after, bare): (&Arc<ComputedStyle>, &Arc<ComputedStyle>),
        animated: &Moved,
        running: &mut Vec<Transition>,
    ) {
        if running.is_empty() && !declares_transitions(after) {
            return;
        }
        let now = self.now;
        let device = self.device;
        let cx = AnimateContext::new(&device).allowing_keywords(super::animate::allows_keywords(after)).with_font_size(after.font_size());
        let wanted = transition_params(after);
        let mut scratch = None;
        let (keep, dropped): (Vec<Transition>, Vec<Transition>) = std::mem::take(running).into_iter().partition(|t| wanted.iter().any(|w| w.of == t.of));
        *running = keep;
        for t in dropped {
            self.cancel_transition(key, &t);
        }
        for w in wanted {
            let existing = running.iter().position(|t| t.of == w.of);
            if let Some(i) = existing
                && running.get(i).is_some_and(|t| w.of.same(&t.to, if animated.contains(&w.of) { bare } else { after }))
            {
                continue;
            }
            if existing.is_none() && previous_after.is_some_and(|p| w.of.same(p, after)) {
                continue;
            }
            let previous = existing.map(|i| running.remove(i));
            if let Some(old) = &previous {
                self.cancel_transition(key, old);
            }
            let before = match &previous {
                Some(old) => Arc::new(sample_at(old, before, now, &cx)),
                None => before.clone(),
            };
            if w.duration.max(0.0) + w.delay <= 0.0 || animated.contains(&w.of) || w.of.same(&before, after) {
                continue;
            }
            if !transitionable(&w.of, (&before, after), w.allow_discrete, &cx, &mut scratch) {
                continue;
            }
            let mut delay = w.delay;
            let mut duration = w.duration;
            let mut reversing = before.clone();
            let mut shortening = 1.0;
            if let Some(old) = previous
                && w.of.same(&old.reversing, after)
            {
                let output = old.eased(now);
                shortening = (output * old.shortening + (1.0 - old.shortening)).abs().clamp(0.0, 1.0);
                duration *= shortening;
                if w.delay < 0.0 {
                    delay *= shortening;
                }
                reversing = old.to.clone();
            }
            if running.len() >= limits::TRANSITIONS_PER_ELEMENT {
                continue;
            }
            self.leads |= matches!(w.of, TransitionOf::Longhand(id) if id.inherited());
            running.push(Transition {
                animation: self.next_animation_id(),
                generation: self.generation,
                playback: Playback::started(now),
                seen: None,
                told_until: f64::NEG_INFINITY,
                interval_start: (0.0 - delay).min(duration).max(0.0),
                of: w.of,
                from: before,
                to: after.clone(),
                delay,
                duration,
                easing: w.easing,
                allow_discrete: w.allow_discrete,
                reversing,
                shortening,
            });
        }
    }

    fn apply_transitions(
        &mut self,
        host: &impl Host,
        (key, around): (Key, Around),
        (after, animated, customs): (Arc<ComputedStyle>, LonghandSet, Option<&Arc<DeclarationBlock>>),
        running: &mut Vec<Transition>,
    ) -> (Arc<ComputedStyle>, LonghandSet, Option<Arc<DeclarationBlock>>) {
        let now = self.now;
        for t in running.iter_mut() {
            let local = t.active(now);
            let phase = if t.is_over(now) {
                Phase::After
            } else if local < 0.0 {
                Phase::Before
            } else {
                Phase::Active
            };
            let interval_start = t.interval_start;
            let mut events = Vec::new();
            match (t.seen, phase) {
                (None, Phase::Before) => events.push(EventKind::TransitionRun),
                (None, Phase::Active) => events.extend([EventKind::TransitionRun, EventKind::TransitionStart]),
                (None, Phase::After) => events.extend([EventKind::TransitionRun, EventKind::TransitionStart, EventKind::TransitionEnd]),
                (Some(Phase::Before), Phase::Active) => events.push(EventKind::TransitionStart),
                (Some(Phase::Before), Phase::After) => events.extend([EventKind::TransitionStart, EventKind::TransitionEnd]),
                (Some(Phase::Active), Phase::After) => events.push(EventKind::TransitionEnd),
                _ => {}
            }
            t.seen = Some(phase);
            for kind in events {
                let (elapsed, at) = match kind {
                    EventKind::TransitionRun => (interval_start, now),
                    EventKind::TransitionEnd if t.playback.rate < 0.0 => (interval_start, now),
                    EventKind::TransitionEnd => (t.duration, now - (local - t.duration) / t.playback.rate.max(f64::MIN_POSITIVE)),
                    _ => (interval_start, if t.playback.rate > 0.0 { now - (local - interval_start) / t.playback.rate } else { now }),
                };
                t.told_until = t.told_until.max(at);
                self.queue_event(key, t.animation, (kind, Arc::from(t.of.name())), (elapsed / 1000.0, t.told_until));
            }
        }
        running.retain(|t| !t.is_over(now));
        if running.is_empty() {
            return (after, LonghandSet::default(), None);
        }
        let device = self.device;
        let cx = AnimateContext::new(&device).with_font_size(after.font_size());
        let mut out = (*after).clone();
        let mut set = LonghandSet::default();
        let mut moving = MovingCustoms::new();
        for t in running.iter() {
            let eased = t.eased(now);
            let driver = Driver::CssTransition { all: false, allow_discrete: t.allow_discrete };
            let cx = cx.allowing_keywords(super::animate::allows_keywords(&t.to));
            match &t.of {
                TransitionOf::Longhand(id) if animated.contains(*id) => {}
                TransitionOf::Longhand(id) => blend(&t.from, &t.to, std::iter::once(*id), (eased, driver), &cx, (&mut out, &mut set)),
                TransitionOf::Custom(name) if customs.is_some_and(|block| declares_custom(block, name)) => {}
                TransitionOf::Custom(name) => {
                    moving.insert(name.clone(), custom_between(t, name, eased, &cx));
                }
            }
        }
        let moving = custom_block(moving);
        if set.is_empty() && moving.is_none() {
            return (after, set, None);
        }
        let all = set.union(&animated);
        if moving.is_none() && self.stylist.shortcuts && self.writes_directly(host, key, &out, &all) {
            let uses = after.uses;
            return (with_uses(Arc::new(out), uses), set, None);
        }
        let layered = Animated { set: all, groups: &out.groups, over_important: set, transitioned: moving.as_ref() };
        let layer = match customs {
            Some(block) => AnimationLayer::Both(block, layered),
            None => AnimationLayer::Computed(layered),
        };
        let style = self.compute_with(host, key.node, around, key.subject(), None, Some(layer)).unwrap_or(after);
        (style, set, moving)
    }

    fn apply_keyframes(&mut self, host: &impl Host, target: &Target, effect: &mut Effect, cx: &AnimateContext, stack: &mut Stack) -> bool {
        let Target { key, around, base } = *target;
        let Effect { rule, timing: t, ref at, ref mut styles } = *effect;
        let frames = rule.frames();
        if !stack.charge(frames.len().saturating_add(1)) {
            return false;
        }
        let mut declared: Vec<LonghandSet> = Vec::new();
        for frame in frames {
            let mut physical = LonghandSet::default();
            for id in frame.block.longhands().iter() {
                physical.insert(base.axes.to_physical(id));
            }
            declared.push(physical);
        }
        let mut all = LonghandSet::default();
        for d in &declared {
            all = all.union(d);
        }
        let custom_count = frames.iter().map(|f| f.block.entries().iter().filter(|e| matches!(e.decl, Declaration::Custom(..))).count()).sum::<usize>();
        if !stack.charge(custom_count) {
            return false;
        }
        let mut custom_names: Vec<&Name> = Vec::new();
        let mut custom_frames: HashMap<&Name, Vec<usize>> = HashMap::new();
        for (i, frame) in frames.iter().enumerate() {
            for entry in frame.block.entries() {
                let Declaration::Custom(name, _) = &entry.decl else { continue };
                let list = custom_frames.entry(name).or_insert_with(|| {
                    custom_names.push(name);
                    Vec::new()
                });
                if list.last() != Some(&i) {
                    list.push(i);
                }
            }
        }
        let device = self.device;
        let root = crate::style::root_context(&device);
        let mut segments: HashMap<Ends, Segment> = HashMap::new();
        let times = if t.accumulates && at.iteration.is_finite() { at.iteration.max(0.0) as u64 } else { 0 };
        if !stack.charge(frames.len().saturating_mul(all.iter().count())) {
            return false;
        }
        let properties = all.iter().map(Ok).chain(custom_names.iter().map(|n| Err(*n)));
        for property in properties {
            let with: Vec<usize> = match property {
                Ok(id) => (0..frames.len()).filter(|i| declared.get(*i).is_some_and(|d| d.contains(id))).collect(),
                Err(name) => custom_frames.get(name).cloned().unwrap_or_default(),
            };
            let offset = |i: Option<usize>, default: f64| i.and_then(|i| frames.get(i)).map_or(default, |f| f.offset);
            let mut points: Vec<(Option<usize>, f64)> = with.iter().map(|i| (Some(*i), offset(Some(*i), 0.0))).collect();
            if points.first().is_none_or(|p| p.1 > 0.0) {
                points.insert(0, (None, 0.0));
            }
            if points.last().is_none_or(|p| p.1 < 1.0) {
                points.push((None, 1.0));
            }
            let p = at.progress;
            let pick = points.iter().rposition(|q| q.1 <= p).unwrap_or(0).min(points.len().saturating_sub(2));
            let (Some(a), Some(b)) = (points.get(pick), points.get(pick + 1)) else { continue };
            let segment = segments.entry((a.0, b.0, points.last().and_then(|p| p.0).filter(|_| times > 0))).or_default();
            match property {
                Ok(id) => segment.0.push(id),
                Err(name) => segment.1.push(name),
            }
        }
        let under = if stack.set.is_empty() && stack.below.is_empty() { base.clone() } else { Arc::new(stack.out.clone()) };
        let mut charged: Vec<usize> = Vec::new();
        for ((from, to, last), (ids, names)) in segments {
            if times > 0 && !stack.charge(ids.len().saturating_add(names.len()).saturating_mul(limits::ANIMATION_ACCUMULATION_COST)) {
                return false;
            }
            let offset_of = |i: Option<usize>, end: bool| i.and_then(|i| frames.get(i)).map_or(if end { 1.0 } else { 0.0 }, |f| f.offset);
            let (start, end) = (offset_of(from, false), offset_of(to, true));
            let local = if end > start {
                (at.progress - start) / (end - start)
            } else if at.progress >= 1.0 {
                1.0
            } else {
                0.0
            };
            let easing = from.and_then(|i| frames.get(i)).and_then(|f| f.timing.as_ref()).map(|e| e.to_computed(&root)).unwrap_or_else(|| t.easing.clone());
            let progress = easing.apply(local, at.before);
            let fresh: Vec<usize> =
                [from, to, last].into_iter().flatten().collect::<std::collections::BTreeSet<_>>().into_iter().filter(|i| !charged.contains(i)).collect();
            if !stack.charge(fresh.len().saturating_mul(limits::ANIMATION_KEYFRAME_STYLE_COST)) {
                return false;
            }
            charged.extend(fresh);
            let mut style_of = |engine: &mut Engine, i: Option<usize>| -> Arc<ComputedStyle> {
                let Some(i) = i else { return under.clone() };
                if let Some(s) = styles.get(&i) {
                    return s.clone();
                }
                let block = frames.get(i).map(|f| f.block.clone());
                let s = block
                    .and_then(|b| engine.compute_with(host, key.node, around, key.subject(), None, Some(AnimationLayer::Declarations(&b))))
                    .unwrap_or_else(|| base.clone());
                styles.insert(i, s.clone());
                s
            };
            let from_style = style_of(self, from);
            let to_style = style_of(self, to);
            let last_style = style_of(self, last);
            stack.uses = stack.uses.union(from_style.uses).union(to_style.uses);
            let how = |i: Option<usize>| i.and_then(|i| frames.get(i)).and_then(|f| f.composition).unwrap_or(t.composition);
            for name in names {
                let below = stack.customs.get(name).cloned().unwrap_or_else(|| MovingCustom::of(base, name));
                let ends = [(&from_style, from), (&to_style, to), (&last_style, last)].map(|(style, i)| (&**style, i.is_none(), how(i)));
                let value = custom_at(base, below, ends, times, name, progress, cx);
                stack.customs.insert(name.clone(), value);
            }
            let from_style = composite_with(&under, from_style, from.is_none(), how(from), &ids, cx);
            let to_style = composite_with(&under, to_style, to.is_none(), how(to), &ids, cx);
            let ends = if times == 0 { [from_style, to_style] } else { [from_style, to_style].map(|s| after_iterations(s, &last_style, times, &ids, cx)) };
            let [from_style, to_style] = ends;
            blend(&from_style, &to_style, ids.iter().copied(), (progress, Driver::CssAnimation), cx, (&mut *stack.out, &mut *stack.set));
        }
        styles.retain(|i, _| charged.contains(i));
        true
    }
}

fn custom_at(
    base: &ComputedStyle,
    below: MovingCustom,
    ends: [(&ComputedStyle, bool, Composition); 3],
    times: u64,
    name: &Name,
    progress: f64,
    cx: &AnimateContext,
) -> MovingCustom {
    let registration = base.registry.as_ref().and_then(|r| r.get(name)).map(|r| &**r);
    let side = |(keyframe, neutral, how): (&ComputedStyle, bool, Composition)| {
        let own = MovingCustom::of(keyframe, name);
        let procedure = match how {
            _ if neutral => return below.clone(),
            Composition::Replace => return own,
            Composition::Add => Procedure::Add,
            Composition::Accumulate => Procedure::Accumulate { count: 1 },
        };
        match custom::animate(registration, below.value.as_deref(), own.value.as_deref(), base.color(), procedure, cx) {
            Ok(value) => MovingCustom::joined(Some(value), &below, &own),
            Err(_) => own,
        }
    };
    let add = |a: &MovingCustom, b: &MovingCustom| {
        let sum = custom::animate(registration, a.value.as_deref(), b.value.as_deref(), base.color(), Procedure::Accumulate { count: 1 }, cx);
        sum.ok().map(|value| MovingCustom::joined(Some(value), a, b))
    };
    let [from, to, (last, last_neutral, _)] = ends;
    let last = if last_neutral { below.clone() } else { MovingCustom::of(last, name) };
    let [a, b] = [from, to].map(side).map(|end| repeated(&end, &last, times, add).unwrap_or(end));
    match custom::animate(registration, a.value.as_deref(), b.value.as_deref(), base.color(), Procedure::Interpolate { progress }, cx) {
        Ok(value) => MovingCustom::joined(Some(value), &a, &b),
        Err(_) if progress >= 0.5 => b,
        Err(_) => a,
    }
}

fn custom_block(customs: MovingCustoms) -> Option<Arc<DeclarationBlock>> {
    if customs.is_empty() {
        return None;
    }
    let mut block = DeclarationBlock::default();
    for (name, moving) in &customs {
        let text = moving.value.as_deref().filter(|v| !v.trim().is_empty()).unwrap_or("initial");
        block.set_property(name.as_str(), text, "");
        if moving.tainted {
            block.taint_custom(name);
        }
    }
    (!block.is_empty()).then(|| Arc::new(block))
}
