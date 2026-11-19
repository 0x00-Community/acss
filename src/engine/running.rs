use std::collections::HashMap;
use std::sync::Arc;

use super::animate::{blend, composite_with};
use super::{AnimationLayer, Around, Engine, Host};
use crate::animation::Driver;
use crate::cascade::Animated;
use crate::limits;
use crate::properties::{LonghandId, LonghandSet, PropertyId};
use crate::style::ComputedStyle;
use crate::stylesheets::keyframes::KeyframesRule;
use crate::tree::{NodeId, RESTYLE_SELF};
use crate::values::ToComputed;
use crate::values::animate::AnimateContext;
use crate::values::animation::{
    AnimationName, Composition, ComputedEasing, ComputedIterationCount, Direction, FillMode, PlayState, TransitionBehavior, TransitionProperties,
    TransitionProperty,
};

#[derive(Default)]
pub(crate) struct Running {
    css: Vec<CssAnimation>,
    transitions: Vec<Transition>,
}

struct Transition {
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

fn declares_transitions(style: &ComputedStyle) -> bool {
    let g = &style.groups;
    !matches!(g.transition_property(), TransitionProperties::None)
        && g.transition_duration().0.iter().zip(g.transition_delay().0.iter().cycle()).any(|(d, l)| d.0.max(0.0) + l.0 > 0.0)
}

fn transition_params(style: &ComputedStyle) -> Vec<Wanted> {
    let g = &style.groups;
    let TransitionProperties::List(list) = g.transition_property() else { return Vec::new() };
    let seconds = |v: Option<f32>| f64::from(v.unwrap_or(0.0)) * 1000.0;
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

fn transitionable(id: LonghandId, before: &ComputedStyle, after: &ComputedStyle, allow_discrete: bool, cx: &AnimateContext) -> bool {
    if id.animation() == crate::properties::Animation::None {
        return false;
    }
    let mut scratch = before.groups.clone();
    if crate::properties::animate(&mut scratch, id, &before.groups, &after.groups, crate::values::animate::Procedure::Interpolate { progress: 0.5 }, cx) {
        return true;
    }
    if id == LonghandId::Visibility && (before.longhand_css(id) == "visible" || after.longhand_css(id) == "visible") {
        return true;
    }
    allow_discrete
}

struct CssAnimation {
    name: Box<str>,
    rule: Arc<KeyframesRule>,
    start: f64,
    paused_at: Option<f64>,
    ticking: bool,
}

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
    node: NodeId,
    around: Around<'a>,
    base: &'a Arc<ComputedStyle>,
}

struct Effect<'a> {
    rule: &'a KeyframesRule,
    timing: &'a Timing,
    at: Position,
}

struct Stack<'a> {
    out: &'a mut ComputedStyle,
    set: &'a mut LonghandSet,
    budget: usize,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Before,
    Active,
    After,
}

struct Position {
    progress: f64,
    before: bool,
}

fn cycle<T: Clone>(list: &[T], index: usize) -> Option<T> {
    if list.is_empty() { None } else { list.get(index % list.len()).cloned() }
}

fn timing(style: &ComputedStyle, index: usize) -> Timing {
    let g = &style.groups;
    let seconds = |v: Option<f32>| f64::from(v.unwrap_or(0.0)) * 1000.0;
    Timing {
        duration: seconds(cycle(&g.animation_duration().0, index).map(|s| s.0)).max(0.0),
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

fn position(t: &Timing, local: f64) -> (Option<Position>, bool) {
    let active_duration = if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { t.duration * t.iterations };
    let end = t.delay + active_duration;
    let phase = if local < t.delay {
        Phase::Before
    } else if local >= end {
        Phase::After
    } else {
        Phase::Active
    };
    let ticking = phase != Phase::After;
    let backwards = matches!(t.fill, FillMode::Backwards | FillMode::Both);
    let forwards = matches!(t.fill, FillMode::Forwards | FillMode::Both);
    let active_time = match phase {
        Phase::Before if backwards => 0.0,
        Phase::Active => local - t.delay,
        Phase::After if forwards => active_duration,
        _ => return (None, ticking),
    };
    let overall = if t.duration == 0.0 { if phase == Phase::Before { 0.0 } else { t.iterations } } else { active_time / t.duration };
    let mut simple = if overall.is_infinite() { 0.0 } else { overall.rem_euclid(1.0) };
    let mut iteration = if overall.is_infinite() { f64::INFINITY } else { overall.floor() };
    if simple == 0.0 && phase == Phase::After && t.iterations != 0.0 && active_time == active_duration {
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
    (Some(Position { progress, before: phase == Phase::Before }), ticking)
}

impl Engine {
    pub fn set_time(&mut self, now: f64) {
        if !now.is_finite() || now == self.now {
            return;
        }
        self.now = now;
        let nodes: Vec<NodeId> = self.running.keys().copied().collect();
        for node in nodes {
            self.mark(node, RESTYLE_SELF);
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
        self.running.retain(|node, _| tree.get(*node).is_some_and(|e| e.in_document && e.style.is_some()));
    }

    pub(super) fn keep_before_change_styles(&mut self) {
        let running = &self.running;
        self.before_change =
            self.tree.iter().filter_map(|e| e.style.clone().filter(|s| running.contains_key(&e.id) || declares_transitions(s)).map(|s| (e.id, s))).collect();
    }

    pub(super) fn animate_style(&mut self, host: &impl Host, node: NodeId, around: Around, base: Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        let before = self.tree.get(node).and_then(|e| e.style.clone()).or_else(|| self.before_change.remove(&node));
        let running = self.running.remove(&node);
        let undisplayed = base.is_display_none();
        let names = !undisplayed && base.groups.animation_name().0.iter().any(|n| matches!(n, AnimationName::Name(_)));
        let transitions = before.is_some() && declares_transitions(&base);
        if !names && !transitions && running.as_ref().is_none_or(|r| r.transitions.is_empty() && (undisplayed || r.css.is_empty())) {
            return base;
        }
        let mut running = running.unwrap_or_default();
        let after = if undisplayed {
            running.css.clear();
            base
        } else {
            self.run_css_animations(host, node, around, base, &mut running.css)
        };
        match &before {
            Some(before) => self.update_transitions(before, &after, &mut running.transitions),
            None => running.transitions.clear(),
        }
        let style = self.apply_transitions(host, node, around, after, &mut running.transitions);
        if !running.css.is_empty() || !running.transitions.is_empty() {
            self.running.insert(node, running);
        }
        style
    }

    fn run_css_animations(
        &mut self,
        host: &impl Host,
        node: NodeId,
        around: Around,
        base: Arc<ComputedStyle>,
        running: &mut Vec<CssAnimation>,
    ) -> Arc<ComputedStyle> {
        let now = self.now;
        let mut old = std::mem::take(running);
        let list = base.groups.animation_name().0.clone();
        let mut timings = Vec::new();
        for (index, name) in list.iter().enumerate().take(limits::ANIMATIONS_PER_ELEMENT) {
            let AnimationName::Name(name) = name else { continue };
            let Some(rule) = self.stylist.keyframes(&self.device, name) else { continue };
            let t = timing(&base, index);
            let mut animation = match old.iter().position(|a| *a.name == **name) {
                Some(found) => old.remove(found),
                None => CssAnimation { name: name.as_str().into(), rule: rule.clone(), start: now, paused_at: None, ticking: true },
            };
            animation.rule = rule;
            match (t.paused, animation.paused_at) {
                (true, None) => animation.paused_at = Some(now),
                (false, Some(at)) => {
                    animation.start += now - at;
                    animation.paused_at = None;
                }
                _ => {}
            }
            running.push(animation);
            timings.push(t);
        }
        let device = self.device;
        let cx = AnimateContext::new(&device);
        let mut out = (*base).clone();
        let mut set = LonghandSet::default();
        let mut stack = Stack { out: &mut out, set: &mut set, budget: limits::ANIMATION_WORK };
        for (animation, t) in running.iter_mut().zip(&timings) {
            let local = animation.paused_at.unwrap_or(now) - animation.start;
            let (at, ticking) = position(t, local);
            animation.ticking = ticking;
            let Some(at) = at else { continue };
            let target = Target { node, around, base: &base };
            let effect = Effect { rule: &animation.rule, timing: t, at };
            if !self.apply_keyframes(host, &target, &effect, &cx, &mut stack) {
                log::warn!("acss: animations on one element ran out of their work budget; the rest of them are not applied this frame");
                break;
            }
        }
        if set.is_empty() {
            return base;
        }
        let animated = Animated { set, groups: &out.groups, over_important: LonghandSet::default() };
        self.compute_with(host, node, around, None, None, Some(AnimationLayer::Computed(animated))).unwrap_or(base)
    }

    fn update_transitions(&self, before: &Arc<ComputedStyle>, after: &Arc<ComputedStyle>, running: &mut Vec<Transition>) {
        let now = self.now;
        let device = self.device;
        let cx = AnimateContext::new(&device);
        let wanted = transition_params(after);
        running.retain(|t| wanted.iter().any(|w| w.id == t.id));
        for w in wanted {
            let existing = running.iter().position(|t| t.id == w.id);
            if let Some(i) = existing
                && running.get(i).is_some_and(|t| crate::properties::same(&t.to.groups, &after.groups, w.id))
            {
                continue;
            }
            let previous = existing.map(|i| running.remove(i));
            if w.duration.max(0.0) + w.delay <= 0.0 || crate::properties::same(&before.groups, &after.groups, w.id) {
                continue;
            }
            if !transitionable(w.id, before, after, w.allow_discrete, &cx) {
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
                id: w.id,
                from: before.clone(),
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
        node: NodeId,
        around: Around,
        after: Arc<ComputedStyle>,
        running: &mut Vec<Transition>,
    ) -> Arc<ComputedStyle> {
        let now = self.now;
        running.retain(|t| now - t.start < t.duration);
        if running.is_empty() {
            return after;
        }
        let device = self.device;
        let cx = AnimateContext::new(&device);
        let mut out = (*after).clone();
        let mut set = LonghandSet::default();
        for t in running.iter() {
            let local = now - t.start;
            let progress = if t.duration > 0.0 { (local / t.duration).clamp(0.0, 1.0) } else { 1.0 };
            let eased = t.easing.apply(progress, local < 0.0);
            let driver = Driver::CssTransition { all: false, allow_discrete: t.allow_discrete };
            blend(&t.from, &t.to, std::iter::once(t.id), (eased, driver), &cx, (&mut out, &mut set));
        }
        let animated = Animated { set, groups: &out.groups, over_important: set };
        self.compute_with(host, node, around, None, None, Some(AnimationLayer::Computed(animated))).unwrap_or(after)
    }

    fn apply_keyframes(&mut self, host: &impl Host, target: &Target, effect: &Effect, cx: &AnimateContext, stack: &mut Stack) -> bool {
        let Target { node, around, base } = *target;
        let Effect { rule, timing: t, ref at } = *effect;
        let frames = rule.frames();
        if !stack.charge(frames.len().saturating_add(1)) {
            return false;
        }
        let mut styles: HashMap<usize, Arc<ComputedStyle>> = HashMap::new();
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
        let device = self.device;
        let root = crate::style::root_context(&device);
        let mut segments: HashMap<(Option<usize>, Option<usize>), Vec<LonghandId>> = HashMap::new();
        if !stack.charge(frames.len().saturating_mul(all.iter().count())) {
            return false;
        }
        for id in all.iter() {
            let with: Vec<usize> = (0..frames.len()).filter(|i| declared.get(*i).is_some_and(|d| d.contains(id))).collect();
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
            segments.entry((a.0, b.0)).or_default().push(id);
        }
        for ((from, to), ids) in segments {
            let offset_of = |i: Option<usize>, end: bool| i.and_then(|i| frames.get(i)).map_or(if end { 1.0 } else { 0.0 }, |f| f.offset);
            let (start, end) = (offset_of(from, false), offset_of(to, true));
            let local = if end > start { (at.progress - start) / (end - start) } else { 0.0 };
            let easing = from.and_then(|i| frames.get(i)).and_then(|f| f.timing.as_ref()).map(|e| e.to_computed(&root)).unwrap_or_else(|| t.easing.clone());
            let progress = easing.apply(local, at.before);
            let fresh = [from, to].iter().flatten().filter(|i| !styles.contains_key(i)).count();
            if !stack.charge(fresh.saturating_mul(limits::ANIMATION_KEYFRAME_STYLE_COST)) {
                return false;
            }
            let mut style_of = |engine: &mut Engine, i: Option<usize>| -> Arc<ComputedStyle> {
                let Some(i) = i else { return base.clone() };
                if let Some(s) = styles.get(&i) {
                    return s.clone();
                }
                let block = frames.get(i).map(|f| f.block.clone());
                let s = block
                    .and_then(|b| engine.compute_with(host, node, around, None, None, Some(AnimationLayer::Declarations(&b))))
                    .unwrap_or_else(|| base.clone());
                styles.insert(i, s.clone());
                s
            };
            let from_style = style_of(self, from);
            let to_style = style_of(self, to);
            let how = |i: Option<usize>| i.and_then(|i| frames.get(i)).and_then(|f| f.composition).unwrap_or(t.composition);
            let from_style = composite_with(base, from_style, from.is_none(), how(from), &ids, cx);
            let to_style = composite_with(base, to_style, to.is_none(), how(to), &ids, cx);
            blend(&from_style, &to_style, ids.iter().copied(), (progress, Driver::CssAnimation), cx, (&mut *stack.out, &mut *stack.set));
        }
        true
    }
}
