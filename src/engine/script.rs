use std::collections::HashMap;
use std::sync::Arc;

use super::running::{CssAnimation, Key, Placed, Running, ScrollDriven, Transition};
use super::timing::{Overrides, Timing};
use super::{Engine, Host};
use crate::animation::{AnimationId, AnimationInfo, AnimationKind, Composite, EffectTiming, KeyframeValues, Playback, ScrollDrive, TimingChange};
use crate::limits;
use crate::properties::{Declaration, DeclarationBlock, LonghandId, LonghandSet, PropertyId};
use crate::selectors::Pseudo;
use crate::style::ComputedStyle;
use crate::stylesheets::keyframes::{KeyframeBlock, KeyframeOffset, KeyframesRule};
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::animation::{Composition, ComputedEasing, Easing};
use crate::values::{Parse, ToComputed, ToCss};

pub(super) struct Scripted {
    pub(super) id: AnimationId,
    pub(super) rule: Arc<KeyframesRule>,
    pub(super) timing: Timing,
    pub(super) playback: Playback,
    pub(super) scroll: Option<ScrollDriven>,
    pub(super) placed: Option<Placed>,
    pub(super) ticking: bool,
    pub(super) applied: bool,
    pub(super) applies: bool,
    pub(super) keyframe_styles: HashMap<usize, Arc<ComputedStyle>>,
}

impl Scripted {
    pub(super) fn advances(&self) -> bool {
        self.scroll.is_none() && self.ticking && self.playback.advances()
    }
}

fn composition(how: Composite) -> Composition {
    match how {
        Composite::Replace => Composition::Replace,
        Composite::Add => Composition::Add,
        Composite::Accumulate => Composition::Accumulate,
    }
}

fn composite(how: Composition) -> Composite {
    match how {
        Composition::Replace => Composite::Replace,
        Composition::Add => Composite::Add,
        Composition::Accumulate => Composite::Accumulate,
    }
}

pub fn parse_easing(text: &str) -> Option<String> {
    easing(text).map(|e| e.css())
}

pub fn ease(text: &str, progress: f64, before: bool) -> Option<f64> {
    let device = crate::values::Device::default();
    Some(easing(text)?.to_computed(&crate::style::root_context(&device)).apply(progress, before))
}

fn easing(text: &str) -> Option<Easing> {
    let mut parser = cssparser::Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(Easing::parse).ok()
}

fn keyframes(frames: &[KeyframeValues]) -> Arc<KeyframesRule> {
    let weight = |name: &str| match PropertyId::parse(name) {
        Some(PropertyId::Shorthand(id)) => {
            let longhands = id.longhands();
            (0, longhands.iter().all(|l| l.logical().is_none()), usize::MAX - longhands.len())
        }
        Some(PropertyId::Longhand(id)) => (1, id.logical().is_none(), 0),
        _ => (1, true, 0),
    };
    let blocks = frames.iter().take(limits::KEYFRAMES).filter_map(|frame| {
        let mut values: Vec<&(String, String)> = frame.values.iter().collect();
        values.sort_by_key(|(name, _)| weight(name));
        let mut block = DeclarationBlock::default();
        for (name, value) in values {
            block.set_property(name, value, "");
        }
        Some(KeyframeBlock {
            offsets: Box::new([KeyframeOffset::new(frame.range.as_deref(), frame.offset)?]),
            block: Arc::new(block),
            timing: frame.easing.as_deref().and_then(easing),
            composition: frame.composite.map(composition),
        })
    });
    Arc::new(KeyframesRule::apart(blocks.collect()))
}

fn info_of_animation(key: Key, a: &CssAnimation, scroll: Option<ScrollDrive>) -> AnimationInfo {
    AnimationInfo {
        id: a.id,
        generation: a.generation,
        node: key.node,
        pseudo: key.pseudo,
        kind: AnimationKind::Animation { name: a.name.clone(), composite: composite(a.timing.composition) },
        playback: a.playback,
        timing: a.timing.public(),
        scroll,
    }
}

fn info_of_transition(key: Key, t: &Transition) -> AnimationInfo {
    AnimationInfo {
        id: t.animation,
        generation: t.generation,
        node: key.node,
        pseudo: key.pseudo,
        kind: AnimationKind::Transition { property: t.of.name().into() },
        playback: t.playback,
        timing: EffectTiming {
            delay: t.delay,
            end_delay: 0.0,
            iteration_start: 0.0,
            iterations: 1.0,
            duration: t.duration,
            direction: "normal",
            fill: "backwards",
            easing: t.easing.css(),
        },
        scroll: None,
    }
}

impl Engine {
    pub(super) fn next_animation_id(&mut self) -> AnimationId {
        self.animation_ids += 1;
        AnimationId(self.animation_ids)
    }

    fn computed_easing(&self, text: &str) -> Option<ComputedEasing> {
        Some(easing(text)?.to_computed(&crate::style::root_context(&self.device)))
    }

    pub fn create_animation(&mut self) -> AnimationId {
        self.next_animation_id()
    }

    pub fn set_animation(
        &mut self,
        id: AnimationId,
        (node, pseudo): (NodeId, Option<Pseudo>),
        (frames, composite): (&[KeyframeValues], Composite),
        timing: &TimingChange,
        playback: Playback,
        scroll: Option<&ScrollDrive>,
    ) -> bool {
        let scroll = match scroll {
            None => None,
            Some(drive) => {
                let [start, end] = &drive.range;
                let Some(driver) = drive.timeline.as_ref().and_then(|t| self.scripted_driver(Some(node), t, [start, end])) else { return false };
                Some(ScrollDriven::new(driver, drive.aligned, drive.auto_duration))
            }
        };
        let mut overrides = Overrides::default();
        if self.tree.get(node).is_none() || !overrides.add(timing, |text| self.computed_easing(text)) {
            return false;
        }
        let mut timing = Timing { composition: composition(composite), ..Timing::default() };
        overrides.apply(&mut timing);
        let key = Key { node, pseudo };
        let list = self.scripted.entry(key).or_default();
        let place = list.partition_point(|a| a.id < id);
        let present = list.get(place).is_some_and(|a| a.id == id);
        if !present && list.len() >= limits::ANIMATIONS_PER_ELEMENT {
            log::warn!("acss: an element has {} animations of scripts; one more is not applied", list.len());
            return false;
        }
        let fresh = Scripted {
            id,
            rule: keyframes(frames),
            timing,
            playback,
            scroll,
            placed: None,
            ticking: true,
            applied: false,
            applies: true,
            keyframe_styles: HashMap::new(),
        };
        match list.get_mut(place).filter(|_| present) {
            Some(slot) => {
                let before = std::mem::replace(slot, fresh);
                if let (Some(old), Some(new)) = (before.scroll, &mut slot.scroll)
                    && old.driver == new.driver
                {
                    new.progress = old.progress;
                }
            }
            None => list.insert(place, fresh),
        }
        self.mark(node, RESTYLE_ANIMATIONS);
        true
    }

    pub fn remove_animation(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>)) -> bool {
        let key = Key { node, pseudo };
        let Some(list) = self.scripted.get_mut(&key) else { return false };
        let before = list.len();
        list.retain(|a| a.id != id);
        let found = list.len() != before;
        if list.is_empty() {
            self.scripted.remove(&key);
        }
        if found {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
        found
    }

    pub(super) fn drop_scripted_animations(&mut self, node: NodeId) {
        if !self.scripted.is_empty() {
            self.scripted.retain(|key, _| key.node != node);
        }
    }

    pub fn set_playback(&mut self, id: AnimationId, target: (NodeId, Option<Pseudo>), playback: Playback, own_play_state: bool) -> bool {
        self.play(id, target, playback, (own_play_state, false))
    }

    pub fn align_playback(&mut self, id: AnimationId, target: (NodeId, Option<Pseudo>), rate: f64, own_play_state: bool) -> bool {
        self.play(id, target, Playback { start: None, hold: None, rate }, (own_play_state, true))
    }

    fn play(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>), playback: Playback, (own_play_state, aligned): (bool, bool)) -> bool {
        let key = Key { node, pseudo };
        let now = self.now;
        if let Some(a) = self.scripted.get_mut(&key).and_then(|list| list.iter_mut().find(|a| a.id == id)) {
            a.playback = playback;
            a.ticking = true;
            if let Some(scroll) = &mut a.scroll {
                scroll.aligned = aligned;
            }
            self.mark(node, RESTYLE_ANIMATIONS);
            return true;
        }
        let Some(mut running) = self.running.remove(&key) else { return false };
        let mut found = false;
        if let Some(a) = running.css.iter_mut().find(|a| a.id == id) {
            found = true;
            let idle = if a.scroll.is_some() { !aligned && playback.start.is_none() && playback.hold.is_none() } else { playback.local(now).is_none() };
            if idle {
                self.cancel_animation(key, a);
                a.seen = None;
            }
            a.playback = playback;
            a.own_play_state |= own_play_state;
            if let Some(scroll) = &mut a.scroll {
                scroll.aligned = aligned;
            }
        } else if let Some(at) = running.transitions.iter().position(|t| t.animation == id) {
            found = true;
            if playback.local(now).is_some() {
                if let Some(t) = running.transitions.get_mut(at) {
                    t.playback = playback;
                }
            } else {
                let gone = running.transitions.remove(at);
                self.cancel_transition(key, &gone);
            }
        }
        self.running.insert(key, running);
        if found {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
        found
    }

    pub fn change_timing(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>), change: &TimingChange) -> bool {
        let key = Key { node, pseudo };
        let Some(mut running) = self.running.remove(&key) else { return false };
        let mut changed = false;
        if let Some(a) = running.css.iter_mut().find(|a| a.id == id) {
            changed = a.overrides.add(change, |text| self.computed_easing(text));
            a.overrides.apply(&mut a.timing);
        }
        self.running.insert(key, running);
        if changed {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
        changed
    }

    pub fn change_keyframes(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>), (frames, composite): (&[KeyframeValues], Composite)) -> bool {
        let Some(a) = self.running.get_mut(&Key { node, pseudo }).and_then(|r| r.css.iter_mut().find(|a| a.id == id)) else { return false };
        a.own_keyframes = Some((keyframes(frames), composition(composite)));
        a.timing.composition = composition(composite);
        self.mark(node, RESTYLE_ANIMATIONS);
        true
    }

    pub fn release_transition(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>)) -> bool {
        let Some(running) = self.running.get_mut(&Key { node, pseudo }) else { return false };
        let before = running.transitions.len();
        running.transitions.retain(|t| t.animation != id);
        let found = running.transitions.len() != before;
        if found {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
        found
    }

    pub fn animation(&self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>)) -> Option<AnimationInfo> {
        let key = Key { node, pseudo };
        let running = self.running.get(&key)?;
        let css = running.css.iter().find(|a| a.id == id).map(|a| self.info_of_css(key, running, a));
        css.or_else(|| running.transitions.iter().find(|t| t.animation == id).map(|t| info_of_transition(key, t)))
    }

    fn info_of_css(&self, key: Key, running: &Running, a: &CssAnimation) -> AnimationInfo {
        let mut playback = a.playback;
        let scroll = a.scroll.as_ref().map(|scroll| {
            playback.hold = playback.hold.or(scroll.stands.then_some(0.0));
            let (timeline, range) = self.drive_of(key, running.base_style().as_deref(), &scroll.driver);
            let name = self.timeline_name(key, &scroll.driver, timeline.is_some());
            ScrollDrive { timeline, name, range, auto_duration: scroll.auto_duration, aligned: scroll.aligned, placed: scroll.progress.is_some() }
        });
        AnimationInfo { playback, ..info_of_animation(key, a, scroll) }
    }

    pub fn animations(&self, node: Option<NodeId>) -> Vec<AnimationInfo> {
        let mut out = Vec::new();
        let mut add = |key: Key, running: &Running| {
            out.extend(running.transitions.iter().map(|t| info_of_transition(key, t)));
            out.extend(running.css.iter().map(|a| self.info_of_css(key, running, a)));
        };
        match node {
            None => self.running.iter().for_each(|(key, running)| add(*key, running)),
            Some(node) => {
                let generated = Pseudo::ANIMATED.into_iter().map(|p| Key::pseudo(node, p));
                for key in std::iter::once(Key::element(node)).chain(generated) {
                    if let Some(running) = self.running.get(&key) {
                        add(key, running);
                    }
                }
            }
        }
        out
    }

    pub fn animation_keyframes(&mut self, host: &impl Host, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>)) -> Vec<KeyframeValues> {
        let key = Key { node, pseudo };
        let Some(running) = self.running.get(&key) else { return Vec::new() };
        if let Some(t) = running.transitions.iter().find(|t| t.animation == id) {
            return [(0.0, &t.from), (1.0, &t.to)]
                .map(|(offset, style)| KeyframeValues {
                    offset,
                    range: None,
                    easing: Some("linear".to_owned()),
                    composite: None,
                    values: vec![(t.of.name().to_owned(), t.of.value(style))],
                })
                .to_vec();
        }
        let Some(a) = running.css.iter().find(|a| a.id == id) else { return Vec::new() };
        let (rule, easing, composition) = (a.rule.clone(), a.timing.easing.css(), a.timing.composition);
        let progress = a.scroll.as_ref().and_then(|scroll| scroll.progress);
        let (Some(base), Some(around)) = (running.base_style(), self.around_animated(key)) else { return Vec::new() };
        let mut out: Vec<KeyframeValues> = Vec::new();
        let mut all: Vec<LonghandId> = Vec::new();
        let mut known: HashMap<*const DeclarationBlock, usize> = HashMap::new();
        let mut room = limits::KEYFRAMES_TEXT;
        for (index, frame) in rule.frames().iter().enumerate() {
            let first = *known.entry(Arc::as_ptr(&frame.block)).or_insert(index);
            let values = match out.get(first) {
                Some(same) => same.values.clone(),
                None => {
                    let layer = super::AnimationLayer::Declarations(&frame.block);
                    let Some(style) = self.compute_with(host, node, around.borrow(), key.subject(), None, Some(layer)) else { return Vec::new() };
                    let mut set: Vec<LonghandId> = Vec::new();
                    for id in frame.block.entries().iter().filter_map(|entry| entry.decl.longhand()) {
                        let id = base.axes.to_physical(id);
                        if !set.contains(&id) {
                            set.push(id);
                        }
                        if !all.contains(&id) {
                            all.push(id);
                        }
                    }
                    set.into_iter().map(|id| (id.name().to_owned(), style.longhand_css(id))).collect()
                }
            };
            let Some(left) = room.checked_sub(values.iter().map(|(name, value)| name.len() + value.len()).sum()) else { return Vec::new() };
            room = left;
            out.push(KeyframeValues {
                offset: frame.offset,
                range: frame.range.map(str::to_owned),
                easing: Some(frame.timing.as_ref().map_or_else(|| easing.clone(), ToCss::css)),
                composite: frame.composition.map(composite),
                values,
            });
        }
        let at = |f: &KeyframeValues| match &f.range {
            Some(range) => progress?.place(range, f.offset),
            None => Some(f.offset),
        };
        let plain = out.iter().take_while(|f| f.range.is_none()).count();
        if let Some(ranged) = out.get_mut(plain..) {
            ranged.sort_by(|a, b| match (at(a), at(b)) {
                (Some(a), Some(b)) => a.total_cmp(&b),
                (a, b) => a.is_none().cmp(&b.is_none()),
            });
        }
        let replaces = |frame: &KeyframeValues| frame.composite.map_or(composition == Composition::Replace, |composite| composite == Composite::Replace);
        let reached: Vec<(LonghandId, f64, f64)> = all
            .iter()
            .filter_map(|id| {
                let of = out.iter().filter(|f| f.values.iter().any(|(name, _)| name == id.name()));
                of.filter_map(at)
                    .fold(None, |ends, at| Some(ends.map_or((at, at), |(low, high): (f64, f64)| (low.min(at), high.max(at)))))
                    .map(|(low, high)| (*id, low, high))
            })
            .collect();
        for (offset, first) in [(0.0, true), (1.0, false)] {
            let missing: Vec<LonghandId> =
                reached.iter().filter(|(_, low, high)| if first { *low > offset } else { *high < offset }).map(|(id, _, _)| *id).collect();
            if missing.is_empty() {
                continue;
            }
            let values: Vec<(String, String)> = missing.iter().map(|id| (id.name().to_owned(), base.longhand_css(*id))).collect();
            let place = out.iter().position(|f| at(f) == Some(offset) && replaces(f) && f.easing.as_deref() == Some(easing.as_str()));
            match place.and_then(|at| out.get_mut(at)) {
                Some(frame) => frame.values.extend(values),
                None => {
                    let frame = KeyframeValues { offset, range: None, easing: Some(easing.clone()), composite: Some(Composite::Replace), values };
                    let at = out.iter().take_while(|f| f.range.is_none() && (!first || f.offset <= 0.0)).count();
                    out.insert(at, frame);
                }
            }
        }
        out
    }

    fn around_animated(&self, key: Key) -> Option<super::animate::OwnedAround> {
        let around = self.around(key.node)?;
        let Some(pseudo) = key.pseudo else { return Some(around) };
        let own = self.tree.get(key.node)?.style.clone()?;
        let parent_box = self.box_around(key.node, &own, pseudo);
        Some(super::animate::OwnedAround { parent: Some(own), parent_box, ..around })
    }

    pub fn animated_properties(&self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>)) -> Vec<String> {
        let key = Key { node, pseudo };
        let running = self.running.get(&key);
        if let Some(t) = running.and_then(|r| r.transitions.iter().find(|t| t.animation == id)) {
            return vec![t.of.name().to_owned()];
        }
        let css = running.and_then(|r| r.css.iter().find(|a| a.id == id)).map(|a| a.own_keyframes.as_ref().map_or(&a.rule, |(rule, _)| rule));
        let script = || self.scripted.get(&key).and_then(|list| list.iter().find(|a| a.id == id)).map(|a| &a.rule);
        let Some(rule) = css.or_else(script) else { return Vec::new() };
        let axes = self.animation_base(key).map(|base| base.axes).unwrap_or_default();
        let mut set = LonghandSet::default();
        let mut out = Vec::new();
        for frame in rule.frames() {
            frame.block.longhands().iter().for_each(|id| set.insert(axes.to_physical(id)));
            for entry in frame.block.entries() {
                if let Declaration::Custom(name, _) = &entry.decl
                    && !out.iter().any(|known| known == name.as_str())
                {
                    out.push(name.as_str().to_owned());
                }
            }
        }
        out.extend(set.iter().map(|id| id.name().to_owned()));
        out
    }

    pub(super) fn animate_ungenerated(&mut self, host: &impl Host, key: Key, around: super::Around, base: Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        if !self.scripted.contains_key(&key) && !self.running.contains_key(&key) {
            return base;
        }
        self.values_up_to(host, (key, around), base, None)
    }

    fn values_up_to(
        &mut self,
        host: &impl Host,
        (key, around): (Key, super::Around),
        base: Arc<ComputedStyle>,
        last: Option<AnimationId>,
    ) -> Arc<ComputedStyle> {
        let running = self.running.remove(&key);
        let kept = running.is_some();
        let mut running = running.unwrap_or_default();
        let mut scripted = self.scripted.remove(&key).unwrap_or_default();
        let later = last.map(|id| scripted.split_off(scripted.partition_point(|a| a.id <= id))).unwrap_or_default();
        let state = running.state_of_values();
        let list = if kept { self.list_css_animations(key, &base, &mut running.css) } else { Vec::new() };
        let (style, _) = self.run_animations(host, (key, around, false), base, &list, (&mut running, &mut scripted));
        running.restore_state_of_values(state);
        scripted.extend(later);
        if !scripted.is_empty() {
            self.scripted.insert(key, scripted);
        }
        if kept {
            self.running.insert(key, running);
        }
        style
    }

    pub fn animated_values(&mut self, host: &impl Host, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>), names: &[String]) -> Option<Vec<String>> {
        self.restyle(host);
        let key = Key { node, pseudo };
        if pseudo.is_some() {
            return None;
        }
        let base = self.animation_base(key)?;
        let around = self.around(node)?;
        let style = self.values_up_to(host, (key, around.borrow()), base, Some(id));
        Some(names.iter().map(|name| style.value(name).unwrap_or_default()).collect())
    }
}
