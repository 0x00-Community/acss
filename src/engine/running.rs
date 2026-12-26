use std::collections::HashMap;
use std::sync::Arc;

use super::animate::{blend, composite_with};
use super::timelines::Progress;
use super::{AnimationLayer, Around, Eagerness, Engine, Host};
use crate::animation::{AnimationEvent, Driver, EventKind};
use crate::cascade::Animated;
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::{Declaration, DeclarationBlock, Groups, LonghandId, LonghandSet, PropertyId};
use crate::selectors::Pseudo;
use crate::style::{Animates, ComputedStyle};
use crate::stylesheets::keyframes::KeyframesRule;
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::animate::AnimateContext;
use crate::values::animation::{
    AnimationName, Composition, ComputedAnimationDuration, ComputedEasing, ComputedIterationCount, ComputedTimeline, Direction, FillMode, PlayState,
    TimelineOf, TransitionBehavior, TransitionProperties, TransitionProperty,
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

    fn subject(self) -> Option<(Pseudo, Eagerness)> {
        self.pseudo.map(|p| (p, Eagerness::Stored))
    }

    fn unrendered(self, style: &ComputedStyle) -> bool {
        self.pseudo.is_some() && *style.groups.content() == crate::values::content::ContentOf::None
    }
}

#[derive(Default)]
pub(crate) struct Running {
    css: Vec<CssAnimation>,
    transitions: Vec<Transition>,
    after: Option<Arc<ComputedStyle>>,
    base: Option<Arc<ComputedStyle>>,
    important: Option<LonghandSet>,
    customs: Option<Arc<DeclarationBlock>>,
}

impl Running {
    fn on_document_clock(&self) -> bool {
        !self.transitions.is_empty() || self.css.iter().any(|a| a.scroll.is_none())
    }

    pub(super) fn has_scroll_driven(&self) -> bool {
        self.css.iter().any(|a| a.scroll.is_some())
    }

    pub(super) fn base_style(&self) -> Option<Arc<ComputedStyle>> {
        self.base.clone()
    }

    pub(super) fn scroll_driven(&self) -> impl Iterator<Item = (usize, &ComputedTimeline, usize)> {
        self.css.iter().enumerate().filter_map(|(slot, a)| a.scroll.as_ref().map(|s| (slot, &s.timeline, s.index)))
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

struct Transition {
    seen: Option<Phase>,
    interval_start: f64,
    id: LonghandId,
    from: Arc<ComputedStyle>,
    to: Arc<ComputedStyle>,
    start: f64,
    duration: f64,
    easing: ComputedEasing,
    allow_discrete: bool,
    reversing: Arc<ComputedStyle>,
    shortening: f64,
}

struct Wanted {
    id: LonghandId,
    duration: f64,
    delay: f64,
    easing: ComputedEasing,
    allow_discrete: bool,
}

fn sample_at(t: &Transition, base: &ComputedStyle, now: f64, cx: &AnimateContext) -> ComputedStyle {
    let local = now - t.start;
    let progress = if t.duration > 0.0 { (local / t.duration).clamp(0.0, 1.0) } else { 1.0 };
    let eased = t.easing.apply(progress, local < 0.0);
    let driver = Driver::CssTransition { all: false, allow_discrete: t.allow_discrete };
    let cx = cx.allowing_keywords(super::animate::allows_keywords(&t.to));
    let mut out = base.clone();
    let mut set = LonghandSet::default();
    blend(&t.from, &t.to, std::iter::once(t.id), (eased, driver), &cx, (&mut out, &mut set));
    out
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
    let mut left = LonghandId::COUNT;
    for (index, entry) in list.iter().enumerate().rev() {
        if left == 0 {
            break;
        }
        let ids: Vec<LonghandId> = match entry {
            TransitionProperty::All => {
                LonghandId::ALL.iter().copied().filter(|id| id.animation() != crate::properties::Animation::None && id.logical().is_none()).collect()
            }
            TransitionProperty::Ident(name) => match PropertyId::parse(name) {
                Some(PropertyId::Longhand(id)) => vec![style.axes.to_physical(id)],
                Some(PropertyId::Shorthand(id)) => id.longhands().iter().map(|l| style.axes.to_physical(*l)).collect(),
                _ => Vec::new(),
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
            wanted.push(Wanted { id, duration, delay, easing: easing.clone(), allow_discrete });
        }
    }
    wanted
}

fn transitionable(
    id: LonghandId,
    (before, after): (&ComputedStyle, &ComputedStyle),
    allow_discrete: bool,
    cx: &AnimateContext,
    scratch: &mut Option<Groups>,
) -> bool {
    if id.animation() == crate::properties::Animation::None {
        return false;
    }
    let scratch = scratch.get_or_insert_with(|| after.groups.clone());
    if crate::properties::animate(scratch, id, &before.groups, &after.groups, crate::values::animate::Procedure::Interpolate { progress: 0.5 }, cx) {
        return true;
    }
    if id == LonghandId::Visibility && (before.longhand_css(id) == "visible" || after.longhand_css(id) == "visible") {
        return true;
    }
    allow_discrete
}

struct CssAnimation {
    name: Arc<str>,
    rule: Arc<KeyframesRule>,
    start: f64,
    paused_at: Option<f64>,
    ticking: bool,
    applies: bool,
    seen: Option<Seen>,
    active_span: (f64, f64),
    keyframe_styles: HashMap<usize, Arc<ComputedStyle>>,
    scroll: Option<ScrollDriven>,
}

struct ScrollDriven {
    timeline: ComputedTimeline,
    index: usize,
    progress: Option<Progress>,
    held: Option<f64>,
    elapsed: f64,
}

struct Converted {
    timing: Timing,
    local: Option<f64>,
    per_ms: Option<f64>,
    end_inclusive: bool,
}

fn scroll_timing(t: &Timing, auto: bool, local: f64, length: f64, end_inclusive: bool) -> Converted {
    let length = length.max(0.0);
    let (duration, delay, per_ms) = if auto {
        let duration = if t.iterations.is_finite() && t.iterations > 0.0 { length / t.iterations } else { 0.0 };
        (duration, 0.0, None)
    } else {
        let total = t.delay + t.duration * t.iterations;
        if total.is_finite() && total > 0.0 {
            let per_ms = length / total;
            (t.duration * per_ms, t.delay * per_ms, Some(per_ms))
        } else {
            (0.0, 0.0, None)
        }
    };
    let timing = Timing { duration, delay, ..t.clone() };
    Converted { timing, local: Some(local), per_ms, end_inclusive }
}

#[derive(Clone)]
struct Timing {
    duration: f64,
    delay: f64,
    iterations: f64,
    direction: Direction,
    fill: FillMode,
    easing: ComputedEasing,
    composition: Composition,
    paused: bool,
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

struct Stack<'a> {
    out: &'a mut ComputedStyle,
    set: &'a mut LonghandSet,
    budget: usize,
    uses: Uses,
    customs: std::collections::BTreeMap<Name, Option<Arc<str>>>,
}

impl Stack<'_> {
    fn charge(&mut self, cost: usize) -> bool {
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Before,
    Active,
    After,
}

#[derive(Clone, Copy, PartialEq)]
struct Seen {
    phase: Phase,
    iteration: f64,
}

pub(super) struct Queued {
    at: f64,
    transition: bool,
    event: AnimationEvent,
}

struct Observed {
    at: Option<Position>,
    ticking: bool,
    seen: Seen,
}

fn animation_events(previous: Option<Seen>, now: &Observed, t: &Timing) -> Vec<(EventKind, f64)> {
    use EventKind::{AnimationEnd as End, AnimationIteration as Iteration, AnimationStart as Start};
    let duration = t.duration / 1000.0;
    let end = if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { duration * t.iterations };
    let start = (-t.delay / 1000.0).min(end).max(0.0);
    let current = now.seen;
    match (previous.map(|p| p.phase), current.phase) {
        (None | Some(Phase::Before), Phase::Active) => vec![(Start, start)],
        (None | Some(Phase::Before), Phase::After) => vec![(Start, start), (End, end)],
        (Some(Phase::Active), Phase::Before) => vec![(End, start)],
        (Some(Phase::Active), Phase::After) => vec![(End, end)],
        (Some(Phase::Active), Phase::Active) if previous.is_some_and(|p| p.iteration != current.iteration) => {
            vec![(Iteration, (current.iteration * duration).clamp(0.0, end))]
        }
        (Some(Phase::After), Phase::Active) => vec![(Start, end)],
        (Some(Phase::After), Phase::Before) => vec![(Start, end), (End, start)],
        _ => Vec::new(),
    }
}

struct Position {
    progress: f64,
    before: bool,
}

fn with_uses(style: Arc<ComputedStyle>, uses: Uses) -> Arc<ComputedStyle> {
    if style.uses.contains(uses) {
        return style;
    }
    let mut style = style;
    let merged = style.uses.union(uses);
    Arc::make_mut(&mut style).uses = merged;
    style
}

fn with_animates(mut style: Arc<ComputedStyle>, animates: Animates) -> Arc<ComputedStyle> {
    if style.animates != animates {
        Arc::make_mut(&mut style).animates = animates;
    }
    style
}

fn cycle<T: Clone>(list: &[T], index: usize) -> Option<T> {
    if list.is_empty() { None } else { list.get(index % list.len()).cloned() }
}

fn timing(style: &ComputedStyle, index: usize) -> Timing {
    let g = &style.groups;
    let seconds = |v: Option<f64>| v.unwrap_or(0.0) * 1000.0;
    Timing {
        duration: seconds(cycle(&g.animation_duration().0, index).and_then(|d| d.seconds())).max(0.0),
        delay: seconds(cycle(&g.animation_delay().0, index).map(|s| s.0)),
        iterations: match cycle(&g.animation_iteration_count().0, index) {
            Some(ComputedIterationCount::Infinite) => f64::INFINITY,
            Some(ComputedIterationCount::Number(n)) => f64::from(n).max(0.0),
            None => 1.0,
        },
        direction: cycle(&g.animation_direction().0, index).unwrap_or(Direction::Normal),
        fill: cycle(&g.animation_fill_mode().0, index).unwrap_or(FillMode::None),
        easing: cycle(&g.animation_timing_function().0, index).unwrap_or(ComputedEasing::Ease),
        composition: cycle(&g.animation_composition().0, index).unwrap_or(Composition::Replace),
        paused: cycle(&g.animation_play_state().0, index) == Some(PlayState::Paused),
    }
}

fn position(t: &Timing, local: f64, end_inclusive: bool) -> Observed {
    let active_duration = if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { t.duration * t.iterations };
    let end = t.delay + active_duration;
    let phase = if local < t.delay {
        Phase::Before
    } else if local > end || (local == end && !end_inclusive) {
        Phase::After
    } else {
        Phase::Active
    };
    let ticking = phase != Phase::After;
    let raw_iteration =
        if t.duration > 0.0 && phase == Phase::Active { ((local - t.delay) / t.duration).floor().min((t.iterations.ceil() - 1.0).max(0.0)) } else { 0.0 };
    let seen = Seen { phase, iteration: raw_iteration };
    let backwards = matches!(t.fill, FillMode::Backwards | FillMode::Both);
    let forwards = matches!(t.fill, FillMode::Forwards | FillMode::Both);
    let active_time = match phase {
        Phase::Before if backwards => 0.0,
        Phase::Active => local - t.delay,
        Phase::After if forwards => active_duration,
        _ => {
            return Observed { at: None, ticking, seen };
        }
    };
    let overall = if t.duration == 0.0 { if phase == Phase::Before { 0.0 } else { t.iterations } } else { active_time / t.duration };
    let mut simple = if overall.is_infinite() { 0.0 } else { overall.rem_euclid(1.0) };
    let mut iteration = if overall.is_infinite() { f64::INFINITY } else { overall.floor() };
    if simple == 0.0 && phase != Phase::Before && t.iterations != 0.0 && active_time == active_duration {
        simple = 1.0;
        iteration -= 1.0;
    }
    let odd = iteration.is_finite() && iteration.rem_euclid(2.0) == 1.0;
    let reversed = match t.direction {
        Direction::Normal => false,
        Direction::Reverse => true,
        Direction::Alternate => odd,
        Direction::AlternateReverse => !odd,
    };
    let progress = if reversed { 1.0 - simple } else { simple };
    Observed { at: Some(Position { progress, before: phase == Phase::Before }), ticking, seen }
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
        let nodes: Vec<NodeId> = self.running.iter().filter(|(_, r)| r.on_document_clock()).map(|(k, _)| k.node).collect();
        for node in nodes {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
    }

    pub fn time(&self) -> f64 {
        self.now
    }

    pub fn needs_tick(&self) -> bool {
        let now = self.now;
        self.running.values().any(|r| r.css.iter().any(|a| a.ticking && a.paused_at.is_none()) || r.transitions.iter().any(|t| now - t.start < t.duration))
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
        for key in gone {
            let Some(state) = self.running.remove(&key) else { continue };
            for a in &state.css {
                self.cancel_animation(key, a);
            }
            for t in &state.transitions {
                self.cancel_transition(key, t);
            }
        }
    }

    pub fn take_events(&mut self) -> Vec<AnimationEvent> {
        let mut queued = std::mem::take(&mut self.events);
        queued.sort_by(|a, b| a.at.total_cmp(&b.at).then(b.transition.cmp(&a.transition)));
        queued.into_iter().map(|q| q.event).collect()
    }

    fn queue_event(&mut self, key: Key, kind: EventKind, name: Arc<str>, (elapsed, at): (f64, f64)) {
        if self.events.len() >= limits::ANIMATION_EVENTS {
            if !self.events_dropped {
                log::warn!("acss: the animation event queue is full; later events are dropped until the host takes them");
                self.events_dropped = true;
            }
            return;
        }
        self.events_dropped = false;
        let elapsed = if elapsed.is_finite() { elapsed } else { 0.0 };
        let transition = matches!(kind, EventKind::TransitionRun | EventKind::TransitionStart | EventKind::TransitionEnd | EventKind::TransitionCancel);
        let at = if at.is_finite() { at } else { self.now };
        self.events.push(Queued { at, transition, event: AnimationEvent { node: key.node, pseudo: key.pseudo, kind, name, elapsed } });
    }

    fn cancel_animation(&mut self, key: Key, animation: &CssAnimation) {
        if matches!(animation.seen.map(|s| s.phase), Some(Phase::Before | Phase::Active)) {
            let now = self.now;
            let (delay, active_duration) = animation.active_span;
            let elapsed = match &animation.scroll {
                Some(scroll) => scroll.elapsed,
                None => (animation.paused_at.unwrap_or(now) - animation.start - delay).clamp(0.0, active_duration) / 1000.0,
            };
            self.queue_event(key, EventKind::AnimationCancel, animation.name.clone(), (elapsed, now));
        }
    }

    fn cancel_transition(&mut self, key: Key, transition: &Transition) {
        let now = self.now;
        if transition.seen.is_some() && now - transition.start < transition.duration {
            let elapsed = (now - transition.start).clamp(0.0, transition.duration) / 1000.0;
            self.queue_event(key, EventKind::TransitionCancel, Arc::from(transition.id.name()), (elapsed, now));
        }
    }

    pub(super) fn keep_before_change_styles(&mut self) {
        let mut kept = crate::hash::FastMap::default();
        for e in self.tree.iter() {
            let Some(style) = &e.style else { continue };
            kept.insert(Key::element(e.id), style.clone());
            for pseudo in Pseudo::EAGER.into_iter().filter(|p| p.generated()) {
                if let Some(s) = e.pseudo_styles.as_ref().and_then(|s| s.get(pseudo.index())).and_then(Option::clone) {
                    kept.insert(Key::pseudo(e.id, pseudo), s);
                }
            }
        }
        self.before_change = kept;
    }

    pub(super) fn animation_base(&self, key: Key) -> Option<Arc<ComputedStyle>> {
        self.running.get(&key).and_then(|r| r.base.clone())
    }

    pub(super) fn animate_style(&mut self, host: &impl Host, key: Key, around: Around, base: Arc<ComputedStyle>, ticking: bool) -> Arc<ComputedStyle> {
        let node = key.node;
        let inherited = self.inherited_derived(key, around, &base);
        let stored = self.tree.get(node).and_then(|e| match key.pseudo {
            None => e.style.clone(),
            Some(p) => e.pseudo_styles.as_ref().and_then(|s| s.get(p.index())).and_then(Option::clone),
        });
        let before = stored.or_else(|| self.before_change.remove(&key)).filter(|s| !s.is_display_none() && !key.unrendered(s));
        let running = self.running.remove(&key);
        let undisplayed = base.is_display_none() || key.unrendered(&base);
        let names = !undisplayed && base.groups.animation_name().0.iter().any(|n| matches!(n, AnimationName::Name(_)));
        let transitions = before.is_some() && declares_transitions(&base);
        if !names && !transitions && running.as_ref().is_none_or(|r| r.transitions.is_empty() && r.css.is_empty()) {
            self.record_derived(key, inherited);
            return base;
        }
        let previous_after = match &running {
            Some(r) => r.after.clone(),
            None => before.clone(),
        };
        let mut running = running.unwrap_or_default();
        if !ticking {
            running.important = None;
            for a in &mut running.css {
                a.keyframe_styles.clear();
            }
        }
        running.base = Some(base.clone());
        let (after, animated) = if undisplayed {
            for gone in std::mem::take(&mut running.css) {
                self.cancel_animation(key, &gone);
            }
            (base, LonghandSet::default())
        } else {
            self.run_css_animations(host, (key, around, ticking), base, &mut running)
        };
        if undisplayed {
            running.customs = None;
        }
        match &before {
            Some(before) => {
                let excluded = animated.union(&inherited);
                self.update_transitions(key, (before, previous_after.as_ref()), &after, &excluded, &mut running.transitions);
            }
            None => {
                for t in std::mem::take(&mut running.transitions) {
                    self.cancel_transition(key, &t);
                }
            }
        }
        let now = self.now;
        let kept_rendered = running.transitions.iter().any(|t| t.id == LonghandId::Display && now - t.start < t.duration);
        if (after.is_display_none() && !kept_rendered) || key.unrendered(&after) {
            for t in std::mem::take(&mut running.transitions) {
                self.cancel_transition(key, &t);
            }
        }
        let uses = after.uses;
        running.after = Some(after.clone());
        let customs = running.customs.clone();
        let (style, transitioned) = self.apply_transitions(host, (key, around), (after, animated, customs.as_ref()), &mut running.transitions);
        let style = with_uses(style, uses);
        let style = with_animates(style, self.animates(&running));
        self.record_derived(key, animated.union(&transitioned).union(&inherited));
        if !running.css.is_empty() || !running.transitions.is_empty() {
            self.running.insert(key, running);
        }
        style
    }

    fn animates(&self, running: &Running) -> Animates {
        let mut out = Animates::default();
        for animation in running.css.iter().filter(|a| a.applies) {
            out = out.union(animation.rule.animates);
        }
        running.transitions.iter().for_each(|t| out.note(t.id));
        out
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

    fn run_css_animations(
        &mut self,
        host: &impl Host,
        (key, around, ticking): (Key, Around, bool),
        base: Arc<ComputedStyle>,
        state: &mut Running,
    ) -> (Arc<ComputedStyle>, LonghandSet) {
        let now = self.now;
        let running = &mut state.css;
        let mut old = std::mem::take(running);
        let list = base.groups.animation_name().0.clone();
        let mut timings = Vec::new();
        for (index, name) in list.iter().enumerate().take(limits::ANIMATIONS_PER_ELEMENT) {
            let AnimationName::Name(name) = name else { continue };
            let timeline = cycle(&base.groups.animation_timeline().0, index).unwrap_or(TimelineOf::Auto);
            if timeline == TimelineOf::None {
                continue;
            }
            let Some(rule) = self.stylist.keyframes(&self.device, name) else { continue };
            let t = timing(&base, index);
            let mut animation = match old.iter().position(|a| *a.name == **name) {
                Some(found) => old.remove(found),
                None => CssAnimation {
                    name: name.as_str().into(),
                    rule: rule.clone(),
                    start: now,
                    paused_at: None,
                    ticking: true,
                    applies: true,
                    seen: None,
                    active_span: (0.0, 0.0),
                    keyframe_styles: HashMap::new(),
                    scroll: None,
                },
            };
            if !Arc::ptr_eq(&animation.rule, &rule) {
                animation.keyframe_styles.clear();
            }
            animation.rule = rule;
            let converted = if timeline == TimelineOf::Auto {
                if animation.scroll.take().is_some() {
                    animation.start = now;
                    animation.paused_at = None;
                    animation.seen = None;
                }
                match (t.paused, animation.paused_at) {
                    (true, None) => animation.paused_at = Some(now),
                    (false, Some(at)) => {
                        animation.start += now - at;
                        animation.paused_at = None;
                    }
                    _ => {}
                }
                Converted { local: Some(animation.paused_at.unwrap_or(now) - animation.start), timing: t, per_ms: None, end_inclusive: false }
            } else {
                let scroll =
                    animation.scroll.get_or_insert_with(|| ScrollDriven { timeline: timeline.clone(), index, progress: None, held: None, elapsed: 0.0 });
                if scroll.timeline != timeline || scroll.index != index {
                    *scroll = ScrollDriven { timeline, index, progress: None, held: None, elapsed: 0.0 };
                }
                let auto = cycle(&base.groups.animation_duration().0, index) == Some(ComputedAnimationDuration::Auto);
                match scroll.progress {
                    Some(p) => {
                        let fraction = if p.end > p.start { (p.at - p.start) / (p.end - p.start) } else { 0.0 };
                        let held = match (t.paused, scroll.held) {
                            (true, None) => *scroll.held.insert(fraction),
                            (true, Some(held)) => held,
                            (false, _) => {
                                scroll.held = None;
                                fraction
                            }
                        };
                        let length = p.end - p.start;
                        let local = if length > 0.0 { held * length } else { p.at - p.start };
                        scroll_timing(&t, auto, local, length, p.at_end && !t.paused)
                    }
                    None => Converted { local: None, timing: t, per_ms: None, end_inclusive: false },
                }
            };
            running.push(animation);
            timings.push(converted);
        }
        for gone in old {
            self.cancel_animation(key, &gone);
        }
        let device = self.device;
        let cx = AnimateContext::new(&device).allowing_keywords(super::animate::allows_keywords(&base)).with_font_size(base.font_size());
        let mut out = (*base).clone();
        let mut set = LonghandSet::default();
        let mut stack =
            Stack { out: &mut out, set: &mut set, budget: limits::ANIMATION_WORK, uses: Uses::default(), customs: std::collections::BTreeMap::new() };
        let mut stopped = None;
        for (index, (animation, converted)) in running.iter_mut().zip(&timings).enumerate() {
            let t = &converted.timing;
            let Some(local) = converted.local else {
                animation.ticking = false;
                animation.applies = false;
                animation.keyframe_styles.clear();
                continue;
            };
            let observed = position(t, local, converted.end_inclusive);
            let scroll_driven = animation.scroll.is_some();
            animation.ticking = observed.ticking && !scroll_driven;
            for (kind, elapsed) in animation_events(animation.seen, &observed, t) {
                let (elapsed, at) = match (scroll_driven, converted.per_ms) {
                    (false, _) => (elapsed, animation.start + t.delay + elapsed * 1000.0),
                    (true, Some(per_ms)) if per_ms > 0.0 => (elapsed / per_ms, now),
                    (true, _) => (0.0, now),
                };
                self.queue_event(key, kind, animation.name.clone(), (elapsed, at));
            }
            if let Some(scroll) = &mut animation.scroll {
                let active = (local - t.delay).clamp(0.0, if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { t.duration * t.iterations });
                scroll.elapsed = match converted.per_ms {
                    Some(per_ms) if per_ms > 0.0 => active / per_ms / 1000.0,
                    _ => 0.0,
                };
            }
            animation.seen = Some(observed.seen);
            animation.applies = observed.at.is_some() || observed.seen.phase == Phase::Before;
            animation.active_span = (t.delay, if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { t.duration * t.iterations });
            let Some(at) = observed.at else {
                animation.keyframe_styles.clear();
                continue;
            };
            let target = Target { key, around, base: &base };
            let mut effect = Effect { rule: &animation.rule, timing: t, at, styles: &mut animation.keyframe_styles };
            if !self.apply_keyframes(host, &target, &mut effect, &cx, &mut stack) {
                log::warn!("acss: animations on one element ran out of their work budget; the rest of them are not applied this frame");
                stopped = Some(index);
                break;
            }
        }
        if let Some(index) = stopped {
            for animation in running.iter_mut().skip(index) {
                animation.keyframe_styles.clear();
            }
        }
        let uses = stack.uses.union(base.uses);
        let customs = std::mem::take(&mut stack.customs);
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
        let animated = Animated { set, groups: &out.groups, over_important: LonghandSet::default() };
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
        after: &Arc<ComputedStyle>,
        animated: &LonghandSet,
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
        let (keep, dropped): (Vec<Transition>, Vec<Transition>) = std::mem::take(running).into_iter().partition(|t| wanted.iter().any(|w| w.id == t.id));
        *running = keep;
        for t in dropped {
            self.cancel_transition(key, &t);
        }
        for w in wanted {
            let existing = running.iter().position(|t| t.id == w.id);
            if let Some(i) = existing
                && running.get(i).is_some_and(|t| crate::properties::same(&t.to.groups, &after.groups, w.id))
            {
                continue;
            }
            if existing.is_none() && previous_after.is_some_and(|p| crate::properties::same(&p.groups, &after.groups, w.id)) {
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
            if w.duration.max(0.0) + w.delay <= 0.0 || animated.contains(w.id) || crate::properties::same(&before.groups, &after.groups, w.id) {
                continue;
            }
            if !transitionable(w.id, (&before, after), w.allow_discrete, &cx, &mut scratch) {
                continue;
            }
            let mut start = now + w.delay;
            let mut duration = w.duration;
            let mut reversing = before.clone();
            let mut shortening = 1.0;
            if let Some(old) = previous
                && crate::properties::same(&old.reversing.groups, &after.groups, w.id)
            {
                let progress = if old.duration > 0.0 { ((now - old.start) / old.duration).clamp(0.0, 1.0) } else { 1.0 };
                let output = old.easing.apply(progress, false);
                shortening = (output * old.shortening + (1.0 - old.shortening)).abs().clamp(0.0, 1.0);
                duration *= shortening;
                if w.delay < 0.0 {
                    start = now + w.delay * shortening;
                }
                reversing = old.to.clone();
            }
            if running.len() >= limits::TRANSITIONS_PER_ELEMENT {
                continue;
            }
            running.push(Transition {
                seen: None,
                interval_start: (now - start).clamp(0.0, duration),
                id: w.id,
                from: before,
                to: after.clone(),
                start,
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
    ) -> (Arc<ComputedStyle>, LonghandSet) {
        let now = self.now;
        for t in running.iter_mut() {
            let local = now - t.start;
            let phase = if local < 0.0 {
                Phase::Before
            } else if local < t.duration {
                Phase::Active
            } else {
                Phase::After
            };
            let name = t.id.name();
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
                    EventKind::TransitionEnd => (t.duration, t.start + t.duration),
                    _ => (interval_start, t.start + interval_start),
                };
                self.queue_event(key, kind, Arc::from(name), (elapsed / 1000.0, at));
            }
        }
        running.retain(|t| now - t.start < t.duration);
        if running.is_empty() {
            return (after, LonghandSet::default());
        }
        let device = self.device;
        let cx = AnimateContext::new(&device).with_font_size(after.font_size());
        let mut out = (*after).clone();
        let mut set = LonghandSet::default();
        for t in running.iter() {
            let local = now - t.start;
            let progress = if t.duration > 0.0 { (local / t.duration).clamp(0.0, 1.0) } else { 1.0 };
            let eased = t.easing.apply(progress, local < 0.0);
            let driver = Driver::CssTransition { all: false, allow_discrete: t.allow_discrete };
            let cx = cx.allowing_keywords(super::animate::allows_keywords(&t.to));
            blend(&t.from, &t.to, std::iter::once(t.id), (eased, driver), &cx, (&mut out, &mut set));
        }
        let all = set.union(&animated);
        if self.stylist.shortcuts && self.writes_directly(host, key, &out, &all) {
            let uses = after.uses;
            return (with_uses(Arc::new(out), uses), set);
        }
        let layered = Animated { set: all, groups: &out.groups, over_important: set };
        let layer = match customs {
            Some(block) => AnimationLayer::Both(block, layered),
            None => AnimationLayer::Computed(layered),
        };
        let style = self.compute_with(host, key.node, around, key.subject(), None, Some(layer)).unwrap_or(after);
        (style, set)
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
        let mut segments: HashMap<(Option<usize>, Option<usize>), Segment> = HashMap::new();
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
            let pick = if p < 0.0 {
                0
            } else if p >= 1.0 {
                points.len().saturating_sub(2)
            } else {
                points.iter().rposition(|q| q.1 <= p).unwrap_or(0).min(points.len().saturating_sub(2))
            };
            let (Some(a), Some(b)) = (points.get(pick), points.get(pick + 1)) else { continue };
            let segment = segments.entry((a.0, b.0)).or_default();
            match property {
                Ok(id) => segment.0.push(id),
                Err(name) => segment.1.push(name),
            }
        }
        let mut charged: Vec<usize> = Vec::new();
        for ((from, to), (ids, names)) in segments {
            let offset_of = |i: Option<usize>, end: bool| i.and_then(|i| frames.get(i)).map_or(if end { 1.0 } else { 0.0 }, |f| f.offset);
            let (start, end) = (offset_of(from, false), offset_of(to, true));
            let local = if end > start { (at.progress - start) / (end - start) } else { 0.0 };
            let easing = from.and_then(|i| frames.get(i)).and_then(|f| f.timing.as_ref()).map(|e| e.to_computed(&root)).unwrap_or_else(|| t.easing.clone());
            let progress = easing.apply(local, at.before);
            let fresh: Vec<usize> = [from, to].into_iter().flatten().filter(|i| !charged.contains(i)).collect();
            if !stack.charge(fresh.len().saturating_mul(limits::ANIMATION_KEYFRAME_STYLE_COST)) {
                return false;
            }
            charged.extend(fresh);
            let mut style_of = |engine: &mut Engine, i: Option<usize>| -> Arc<ComputedStyle> {
                let Some(i) = i else { return base.clone() };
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
            stack.uses = stack.uses.union(from_style.uses).union(to_style.uses);
            let how = |i: Option<usize>| i.and_then(|i| frames.get(i)).and_then(|f| f.composition).unwrap_or(t.composition);
            for name in names {
                let value = custom_at(base, (&from_style, from.is_none(), how(from)), (&to_style, to.is_none(), how(to)), name, progress, cx);
                stack.customs.insert(name.clone(), value);
            }
            let from_style = composite_with(base, from_style, from.is_none(), how(from), &ids, cx);
            let to_style = composite_with(base, to_style, to.is_none(), how(to), &ids, cx);
            blend(&from_style, &to_style, ids.iter().copied(), (progress, Driver::CssAnimation), cx, (&mut *stack.out, &mut *stack.set));
        }
        styles.retain(|i, _| charged.contains(i));
        true
    }
}

fn custom_at(
    base: &ComputedStyle,
    (from, from_neutral, from_how): (&ComputedStyle, bool, Composition),
    (to, to_neutral, to_how): (&ComputedStyle, bool, Composition),
    name: &Name,
    progress: f64,
    cx: &AnimateContext,
) -> Option<Arc<str>> {
    use crate::values::animate::{Procedure, custom};
    let registration = base.registry.as_ref().and_then(|r| r.get(name)).map(|r| &**r);
    let side = |keyframe: &ComputedStyle, neutral: bool, how: Composition| {
        let own = keyframe.custom_value(name);
        let procedure = match how {
            _ if neutral => return own,
            Composition::Replace => return own,
            Composition::Add => Procedure::Add,
            Composition::Accumulate => Procedure::Accumulate { count: 1 },
        };
        custom::animate(registration, base.custom_value(name).as_deref(), own.as_deref(), base.color(), procedure, cx).ok().or(own)
    };
    let (a, b) = (side(from, from_neutral, from_how), side(to, to_neutral, to_how));
    match custom::animate(registration, a.as_deref(), b.as_deref(), base.color(), Procedure::Interpolate { progress }, cx) {
        Ok(value) => Some(value),
        Err(_) if progress >= 0.5 => b,
        Err(_) => a,
    }
}

fn custom_block(customs: std::collections::BTreeMap<Name, Option<Arc<str>>>) -> Option<Arc<DeclarationBlock>> {
    if customs.is_empty() {
        return None;
    }
    let mut block = DeclarationBlock::default();
    for (name, value) in &customs {
        let text = value.as_deref().filter(|v| !v.trim().is_empty()).unwrap_or("initial");
        block.set_property(name.as_str(), text, "");
    }
    (!block.is_empty()).then(|| Arc::new(block))
}
