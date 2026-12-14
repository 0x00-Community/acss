use std::collections::HashMap;

use super::running::Key;
use super::{Engine, Host};
use crate::properties::keywords::{Overflow, Position};
use crate::style::ComputedStyle;
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::anchor::NameScope;
use crate::values::animation::{ComputedTimeline, RangeEdgeOf, TimelineInset, TimelineOf};
use crate::values::calc::ComputedLp;
use crate::values::scroll::{AutoOrOf, TimelineAxis};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct ScrollGeometry {
    pub offset: [f32; 2],
    pub max: [f32; 2],
    pub port: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Progress {
    pub(crate) at: f64,
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) at_end: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum Source {
    Scroll { scroller: NodeId, axis: TimelineAxis },
    View { subject: NodeId, axis: TimelineAxis, inset: [TimelineInset<ComputedLp>; 2] },
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Ranges {
    at: f64,
    whole: (f64, f64),
    view: Option<View>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct View {
    cover: (f64, f64),
    contain: (f64, f64),
    crossing: (f64, f64),
    size: f64,
}

impl Ranges {
    fn named(&self, name: &str) -> (f64, f64) {
        let Some(v) = self.view else { return self.whole };
        match name {
            "contain" => v.contain,
            "entry" => (v.cover.0, v.contain.0),
            "exit" => (v.contain.1, v.cover.1),
            "entry-crossing" => (v.cover.0, v.cover.0 + v.size),
            "exit-crossing" => v.crossing,
            _ => v.cover,
        }
    }

    fn edge<const END: bool>(&self, edge: &RangeEdgeOf<ComputedLp, END>) -> f64 {
        let along = |(from, to): (f64, f64), lp: Option<&ComputedLp>| {
            let length = to - from;
            match lp {
                Some(lp) => from + f64::from(lp.resolve(length as f32)),
                None if END => to,
                None => from,
            }
        };
        match edge {
            RangeEdgeOf::Normal => along(self.whole, None),
            RangeEdgeOf::Offset(lp) => along(self.whole, Some(lp)),
            RangeEdgeOf::Named(name, offset) => along(self.named(name), offset.as_ref()),
        }
    }
}

#[derive(Default)]
struct Lookups {
    geometry: HashMap<NodeId, Option<ScrollGeometry>>,
    scoped: HashMap<(NodeId, Box<str>), Option<NodeId>>,
}

fn cycle<T: Clone>(list: &[T], index: usize) -> Option<T> {
    if list.is_empty() { None } else { list.get(index % list.len()).cloned() }
}

fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
}

impl Engine {
    pub fn timelines_changed(&mut self, host: &impl Host) -> bool {
        let keys: Vec<Key> = self.running.iter().filter(|(_, r)| r.has_scroll_driven()).map(|(k, _)| *k).collect();
        if keys.is_empty() {
            return false;
        }
        let mut lookups = Lookups::default();
        let mut changed = Vec::new();
        for key in keys {
            let Some(running) = self.running.get(&key) else { continue };
            let Some(base) = running.base_style() else { continue };
            let wanted: Vec<(usize, Option<Progress>)> =
                running.scroll_driven().map(|(slot, timeline, index)| (slot, self.progress(host, key, &base, (timeline, index), &mut lookups))).collect();
            let Some(running) = self.running.get_mut(&key) else { continue };
            if running.set_progress(&wanted) {
                changed.push(key.node);
            }
        }
        for node in &changed {
            self.mark(*node, RESTYLE_ANIMATIONS);
        }
        !changed.is_empty()
    }

    fn progress(
        &self,
        host: &impl Host,
        key: Key,
        base: &ComputedStyle,
        (timeline, index): (&ComputedTimeline, usize),
        lookups: &mut Lookups,
    ) -> Option<Progress> {
        let source = self.source(key, timeline, lookups)?;
        let ranges = self.ranges(host, &source, lookups)?;
        let g = &base.groups;
        let start = cycle(&g.animation_range_start().0, index).map_or(ranges.whole.0, |e| ranges.edge(&e));
        let end = cycle(&g.animation_range_end().0, index).map_or(ranges.whole.1, |e| ranges.edge(&e));
        [ranges.at, start, end].iter().all(|v| v.is_finite()).then_some(Progress { at: ranges.at, start, end, at_end: ranges.at >= ranges.whole.1 })
    }

    fn style_of(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.tree.get(node).filter(|e| e.in_document).and_then(|e| e.style.as_deref())
    }

    fn source(&self, key: Key, timeline: &ComputedTimeline, lookups: &mut Lookups) -> Option<Source> {
        let node = key.node;
        let from = if key.pseudo.is_some() { Some(node) } else { self.tree.get(node).and_then(|e| e.parent) };
        match timeline {
            TimelineOf::Auto | TimelineOf::None => None,
            TimelineOf::Scroll { scroller, axis } => {
                let axis = axis_of(axis);
                let scroller = match *scroller {
                    "root" => self.tree.document_element?,
                    "self" => node,
                    _ => self.nearest_scroller(node, from)?,
                };
                Some(Source::Scroll { scroller, axis })
            }
            TimelineOf::View { axis, inset } => Some(Source::View { subject: node, axis: axis_of(axis), inset: inset.clone() }),
            TimelineOf::Named(name) => self.named(node, name, lookups),
        }
    }

    fn declared(&self, node: NodeId, name: &str) -> Option<Source> {
        let g = &self.style_of(node)?.groups;
        let scroll = g.scroll_timeline_name().0.iter().position(|n| n.as_deref() == Some(name));
        if let Some(i) = scroll {
            let axis = cycle(&g.scroll_timeline_axis().0, i).unwrap_or(TimelineAxis::Block);
            return Some(Source::Scroll { scroller: node, axis });
        }
        let i = g.view_timeline_name().0.iter().position(|n| n.as_deref() == Some(name))?;
        let axis = cycle(&g.view_timeline_axis().0, i).unwrap_or(TimelineAxis::Block);
        let inset = cycle(&g.view_timeline_inset().0, i).unwrap_or([TimelineInset::Auto, TimelineInset::Auto]);
        Some(Source::View { subject: node, axis, inset })
    }

    fn scopes(&self, node: NodeId, name: &str) -> bool {
        self.style_of(node).is_some_and(|s| match s.groups.timeline_scope() {
            NameScope::None => false,
            NameScope::All => true,
            NameScope::Names(names) => names.iter().any(|n| &**n == name),
        })
    }

    fn named(&self, node: NodeId, name: &str, lookups: &mut Lookups) -> Option<Source> {
        let mut current = Some(node);
        let mut steps = 0usize;
        while let Some(id) = current {
            steps += 1;
            if steps > self.tree.len() {
                return None;
            }
            if let Some(source) = self.declared(id, name) {
                return Some(source);
            }
            if self.scopes(id, name) {
                let key = (id, Box::<str>::from(name));
                let found = match lookups.scoped.get(&key) {
                    Some(found) => *found,
                    None => {
                        let found = self.scoped_declaration(id, name);
                        lookups.scoped.insert(key, found);
                        found
                    }
                };
                return found.and_then(|d| self.declared(d, name));
            }
            current = self.tree.get(id).and_then(|e| e.parent);
        }
        None
    }

    fn scoped_declaration(&self, scope: NodeId, name: &str) -> Option<NodeId> {
        let mut found = None;
        let mut stack: Vec<NodeId> = self.tree.get(scope).and_then(|e| e.first_child).into_iter().collect();
        let mut steps = 0usize;
        while let Some(id) = stack.pop() {
            steps += 1;
            if steps > self.tree.len() {
                return None;
            }
            let Some(element) = self.tree.get(id) else { continue };
            if let Some(next) = element.next {
                stack.push(next);
            }
            if element.style.is_none() {
                continue;
            }
            if self.declared(id, name).is_some() {
                if found.is_some() {
                    return None;
                }
                found = Some(id);
            }
            if !self.scopes(id, name)
                && let Some(child) = element.first_child
            {
                stack.push(child);
            }
        }
        found
    }

    fn is_scroll_container(&self, node: NodeId) -> bool {
        if self.tree.document_element == Some(node) {
            return true;
        }
        let Some(style) = self.style_of(node) else { return false };
        if !(scrolls(*style.groups.overflow_x()) || scrolls(*style.groups.overflow_y())) {
            return false;
        }
        !self.overflow_goes_to_viewport(node)
    }

    fn overflow_goes_to_viewport(&self, node: NodeId) -> bool {
        let Some(element) = self.tree.get(node) else { return false };
        let Some(root) = self.tree.document_element else { return false };
        if element.parent != Some(root) || !element.html || self.atoms.name(element.local) != Some("body") {
            return false;
        }
        let first_body = {
            let mut child = self.tree.get(root).and_then(|e| e.first_child);
            let mut steps = 0usize;
            loop {
                steps += 1;
                match child.and_then(|c| self.tree.get(c)) {
                    Some(e) if e.html && self.atoms.name(e.local) == Some("body") => break Some(e.id),
                    Some(e) if steps <= self.tree.len() => child = e.next,
                    _ => break None,
                }
            }
        };
        first_body == Some(node) && self.style_of(root).is_some_and(|r| !scrolls(*r.groups.overflow_x()) && !scrolls(*r.groups.overflow_y()))
    }

    fn nearest_scroller(&self, node: NodeId, from: Option<NodeId>) -> Option<NodeId> {
        let root = self.tree.document_element?;
        let mut position = self.style_of(node).map_or(Position::Static, |s| s.position());
        let mut current = from;
        let mut steps = 0usize;
        while let Some(id) = current {
            steps += 1;
            if steps > self.tree.len() {
                return None;
            }
            if id == root {
                return Some(root);
            }
            let style = self.style_of(id);
            let contains = match position {
                Position::Absolute => style.is_some_and(|s| s.position() != Position::Static || s.establishes_fixed_containing_block()),
                Position::Fixed => style.is_some_and(|s| s.establishes_fixed_containing_block()),
                _ => true,
            };
            if contains {
                if self.is_scroll_container(id) {
                    return Some(id);
                }
                position = style.map_or(Position::Static, |s| s.position());
            }
            current = self.tree.get(id).and_then(|e| e.parent);
        }
        Some(root)
    }

    fn geometry(&self, host: &impl Host, scroller: NodeId, lookups: &mut Lookups) -> Option<ScrollGeometry> {
        *lookups.geometry.entry(scroller).or_insert_with(|| {
            if !self.is_scroll_container(scroller) {
                return None;
            }
            let zoom = self.style_of(scroller).map_or(1.0, |s| s.effective_zoom());
            let g = host.scroll_geometry(scroller)?;
            let unzoom = |v: [f32; 2]| v.map(|x| if zoom > 0.0 { x / zoom } else { x });
            let g = ScrollGeometry { offset: unzoom(g.offset), max: unzoom(g.max), port: unzoom(g.port) };
            g.offset.iter().chain(&g.max).chain(&g.port).all(|v| v.is_finite()).then_some(g)
        })
    }

    fn ranges(&self, host: &impl Host, source: &Source, lookups: &mut Lookups) -> Option<Ranges> {
        match source {
            Source::Scroll { scroller, axis } => {
                let g = self.geometry(host, *scroller, lookups)?;
                let (k, reversed) = self.physical(*scroller, *axis);
                let max = f64::from(*g.max.get(k)?);
                if max <= 0.0 {
                    return None;
                }
                let offset = f64::from(*g.offset.get(k)?).clamp(0.0, max);
                Some(Ranges { at: if reversed { max - offset } else { offset }, whole: (0.0, max), view: None })
            }
            Source::View { subject, axis, inset } => {
                let from = self.tree.get(*subject).and_then(|e| e.parent);
                let scroller = self.nearest_scroller(*subject, from)?;
                let g = self.geometry(host, scroller, lookups)?;
                let zoom = self.style_of(scroller).map_or(1.0, |s| s.effective_zoom());
                let b = host.box_in_scroller(*subject, scroller)?;
                let b = b.map(|x| f64::from(if zoom > 0.0 { x / zoom } else { x }));
                let (k, reversed) = self.physical(scroller, *axis);
                let max = f64::from(*g.max.get(k)?).max(0.0);
                let port = f64::from(*g.port.get(k)?).max(0.0);
                let offset = f64::from(*g.offset.get(k)?).clamp(0.0, max);
                let (mut start, size) = (*b.get(k)?, b.get(k + 2)?.max(0.0));
                let at = if reversed {
                    start = max + port - (start + size);
                    max - offset
                } else {
                    offset
                };
                let [inset_start, inset_end] = self.insets(scroller, (k, reversed), inset, port);
                let effective = port - inset_start - inset_end;
                let cover = (start - effective - inset_start, start + size - inset_start);
                let entered = start + size - effective - inset_start;
                let leaving = start - inset_start;
                let contain = (entered.min(leaving), entered.max(leaving));
                let crossing = (leaving, leaving + size);
                if cover.1 - cover.0 <= 0.0 || ![at, cover.0, cover.1, contain.0, contain.1].iter().all(|v| v.is_finite()) {
                    return None;
                }
                Some(Ranges { at, whole: cover, view: Some(View { cover, contain, crossing, size }) })
            }
        }
    }

    fn physical(&self, scroller: NodeId, axis: TimelineAxis) -> (usize, bool) {
        let axes = self.style_of(scroller).map(|s| s.axes).unwrap_or_default();
        match axis {
            TimelineAxis::X => (0, false),
            TimelineAxis::Y => (1, false),
            TimelineAxis::Block if axes.vertical => (0, !axes.vertical_lr),
            TimelineAxis::Block => (1, false),
            TimelineAxis::Inline if axes.vertical => (1, axes.rtl != axes.sideways_lr),
            TimelineAxis::Inline => (0, axes.rtl),
        }
    }

    fn insets(&self, scroller: NodeId, (k, reversed): (usize, bool), inset: &[TimelineInset<ComputedLp>; 2], port: f64) -> [f64; 2] {
        let style = self.style_of(scroller);
        let padding = |physical_start: bool| {
            let Some(s) = style else { return 0.0 };
            let g = &s.groups;
            let side = match (k, physical_start) {
                (0, true) => g.scroll_padding_left(),
                (0, false) => g.scroll_padding_right(),
                (_, true) => g.scroll_padding_top(),
                (_, false) => g.scroll_padding_bottom(),
            };
            match side {
                AutoOrOf::Auto => 0.0,
                AutoOrOf::Value(lp) => f64::from(lp.resolve(port as f32)),
            }
        };
        let [start, end] = inset;
        let resolve = |i: &TimelineInset<ComputedLp>, physical_start: bool| match i {
            TimelineInset::Auto => padding(physical_start),
            TimelineInset::Length(lp) => f64::from(lp.resolve(port as f32)),
        };
        [resolve(start, !reversed), resolve(end, reversed)]
    }
}

fn axis_of(word: &str) -> TimelineAxis {
    match word {
        "inline" => TimelineAxis::Inline,
        "x" => TimelineAxis::X,
        "y" => TimelineAxis::Y,
        _ => TimelineAxis::Block,
    }
}
