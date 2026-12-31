use std::collections::HashMap;

use super::running::{Key, Running};
use super::{Engine, Host};
use crate::animation::{AnimationId, ScrollProgress, ScrollTimeline, TimelineName};
use crate::limits;
use crate::properties::keywords::{Overflow, Position};
use crate::selectors::Pseudo;
use crate::style::ComputedStyle;
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::anchor::NameScope;
use crate::values::animation::{
    ComputedTimeline, RANGE_NAMES, RangeEdgeOf, RangeEnd, RangeStart, TimelineInset, TimelineOf, compute_inset, inset_pair_css, timeline_inset,
};
use crate::values::calc::ComputedLp;
use crate::values::effects::Contain;
use crate::values::scroll::{AutoOrOf, TimelineAxis};
use crate::values::{PResult, Parse, ToComputed, ToCss};

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct ScrollGeometry {
    pub offset: [f32; 2],
    pub max: [f32; 2],
    pub port: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StickyRoom {
    pub until: f64,
    pub back: f64,
    pub from: f64,
    pub on: f64,
}

impl StickyRoom {
    fn each(self, f: impl Fn(f64) -> f64) -> StickyRoom {
        StickyRoom { until: f(self.until), back: f(self.back), from: f(self.from), on: f(self.on) }
    }

    fn mirrored(self, max: f64) -> StickyRoom {
        StickyRoom { until: max - self.from, back: self.on, from: max - self.until, on: self.back }
    }

    fn earliest(self, at: f64) -> f64 {
        if at <= self.until {
            at - self.back
        } else if at <= self.from {
            at
        } else {
            at + self.on
        }
    }

    fn latest(self, at: f64) -> f64 {
        if at < self.until {
            at - self.back
        } else if at < self.from {
            at
        } else {
            at + self.on
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Progress {
    pub(crate) at: f64,
    pub(crate) from: f64,
    pub(crate) to: f64,
    pub(crate) at_edge: bool,
    pub(crate) named: [[f64; 2]; 7],
}

impl Progress {
    pub(super) fn same_ranges(&self, other: &Progress) -> bool {
        (self.from, self.to, self.named) == (other.from, other.to, other.named)
    }

    pub(super) fn place(&self, range: &str, at: f64) -> Option<f64> {
        let index = RANGE_NAMES.iter().position(|name| *name == range)?;
        let [from, to] = *self.named.get(index)?;
        Some((from + (to - from) * at - self.from) / (self.to - self.from)).filter(|v| v.is_finite())
    }
}

type Start = RangeEdgeOf<ComputedLp, false>;
type End = RangeEdgeOf<ComputedLp, true>;
type Edges = (Start, End);
pub(super) type OwnRange = (Option<Start>, Option<End>);

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Driver {
    Css(ComputedTimeline, usize, Box<OwnRange>),
    Script(Box<Scripted>),
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Scripted {
    pub(super) timeline: ScrollTimeline,
    source: Source,
    edges: Edges,
}

#[derive(Clone, PartialEq, Debug)]
enum Source {
    Scroll { scroller: NodeId, axis: TimelineAxis },
    View { subject: NodeId, axis: TimelineAxis, inset: [TimelineInset<ComputedLp>; 2] },
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Ranges {
    at: f64,
    max: f64,
    whole: (f64, f64),
    view: Option<View>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct View {
    cover: (f64, f64),
    contain: (f64, f64),
    entered: f64,
    leaving: f64,
}

impl Ranges {
    fn named(&self, name: &str) -> (f64, f64) {
        let Some(v) = self.view else { return self.whole };
        match name {
            "contain" => v.contain,
            "entry" => (v.cover.0, v.contain.0),
            "exit" => (v.contain.1, v.cover.1),
            "entry-crossing" => (v.cover.0, v.entered),
            "exit-crossing" => (v.leaving, v.cover.1),
            "scroll" => (0.0, self.max),
            _ => v.cover,
        }
    }

    fn progress(&self, (start, end): &Edges) -> Option<Progress> {
        let (from, to) = self.whole;
        let part = |v: f64| (v - from) / (to - from) * 100.0;
        let p = Progress {
            at: part(self.at),
            from: part(self.edge(start)),
            to: part(self.edge(end)),
            at_edge: self.at <= 0.0 || self.at >= self.max,
            named: RANGE_NAMES.map(|name| {
                let (a, b) = self.named(name);
                [part(a), part(b)]
            }),
        };
        [p.at, p.from, p.to].iter().all(|v| v.is_finite()).then_some(p)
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

fn at_or_last<T: Clone>(list: &[T], index: usize) -> Option<T> {
    list.get(index).or(list.last()).cloned()
}

fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
}

impl Engine {
    pub fn has_scroll_driven_animations(&self) -> bool {
        self.running.values().any(Running::has_scroll_driven) || self.scripted.values().any(|list| list.iter().any(|a| a.scroll.is_some()))
    }

    pub fn timelines_changed(&mut self, host: &impl Host) -> bool {
        self.sample_timelines(host, true)
    }

    pub fn placed_timelines_changed(&mut self, host: &impl Host) -> bool {
        self.sample_timelines(host, false)
    }

    fn sample_timelines(&mut self, host: &impl Host, new: bool) -> bool {
        let keys: Vec<Key> = self.running.iter().filter(|(_, r)| r.has_scroll_driven()).map(|(k, _)| *k).collect();
        let scripted: Vec<Key> = self.scripted.iter().filter(|(_, list)| list.iter().any(|a| a.scroll.is_some())).map(|(k, _)| *k).collect();
        if keys.is_empty() && scripted.is_empty() {
            return false;
        }
        let mut lookups = Lookups::default();
        let mut changed = Vec::new();
        for key in scripted {
            let Some(list) = self.scripted.get(&key) else { continue };
            let drivers = list.iter().map(|a| a.scroll.as_ref().filter(|s| new || s.progress.is_some()).map(|s| &s.driver));
            let wanted: Vec<Option<Progress>> = drivers.map(|d| d.and_then(|d| self.progress(host, key, None, d, &mut lookups))).collect();
            let list = self.scripted.get_mut(&key).into_iter().flatten().filter_map(|a| a.scroll.as_mut());
            let mut moved = false;
            for (scroll, wanted) in list.zip(wanted) {
                moved |= scroll.progress != wanted;
                scroll.progress = wanted;
            }
            if moved {
                changed.push(key.node);
            }
        }
        for key in keys {
            let Some(running) = self.running.get(&key) else { continue };
            let Some(base) = running.base_style() else { continue };
            let wanted: Vec<(usize, Option<Progress>)> =
                running.scroll_driven(new).map(|(slot, driver)| (slot, self.progress(host, key, Some(&base), driver, &mut lookups))).collect();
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

    fn progress(&self, host: &impl Host, key: Key, base: Option<&ComputedStyle>, driver: &Driver, lookups: &mut Lookups) -> Option<Progress> {
        match driver {
            Driver::Css(timeline, index, own) => {
                let source = self.source(key, timeline, lookups)?;
                self.ranges(host, &source, lookups)?.progress(&css_edges(base?, *index, own))
            }
            Driver::Script(scripted) => self.ranges(host, &scripted.source, lookups)?.progress(&scripted.edges),
        }
    }

    fn em_context<T>(&self, node: Option<NodeId>, f: impl FnOnce(&crate::values::Context) -> T) -> T {
        let size = |node: Option<NodeId>| node.and_then(|n| self.style_of(n)).map(|s| s.font_size());
        let mut cx = crate::style::root_context(&self.device);
        cx.root_font_size = size(self.tree.document_element).unwrap_or(cx.root_font_size);
        cx.rem = cx.root_font_size;
        cx.font_size = size(node).unwrap_or(cx.font_size);
        cx.em = cx.font_size;
        f(&cx)
    }

    pub(super) fn scripted_driver(&self, target: Option<NodeId>, timeline: &ScrollTimeline, [start, end]: [&str; 2]) -> Option<Driver> {
        let axis = axis_of(&timeline.axis);
        let source = if timeline.view {
            let inset = parsed(&timeline.inset, |i| {
                let start = timeline_inset(i).unwrap_or(TimelineInset::Auto);
                Ok([start.clone(), timeline_inset(i).unwrap_or(start)])
            })?;
            let inset = self.em_context(Some(timeline.node), |cx| inset.map(|i| compute_inset(&i, cx)));
            Source::View { subject: timeline.node, axis, inset }
        } else {
            Source::Scroll { scroller: timeline.node, axis }
        };
        let (start, end) = (parsed(start, RangeStart::parse)?, parsed(end, RangeEnd::parse)?);
        let edges = self.em_context(target, |cx| (start.to_computed(cx), end.to_computed(cx)));
        Some(Driver::Script(Box::new(Scripted { timeline: timeline.clone(), source, edges })))
    }

    pub fn change_range(&mut self, id: AnimationId, (node, pseudo): (NodeId, Option<Pseudo>), [start, end]: [Option<&str>; 2]) -> bool {
        let start = start.map(|text| parsed(text, RangeStart::parse));
        let end = end.map(|text| parsed(text, RangeEnd::parse));
        if start == Some(None) || end == Some(None) {
            return false;
        }
        let (start, end) = self.em_context(Some(node), |cx| (start.flatten().map(|e| e.to_computed(cx)), end.flatten().map(|e| e.to_computed(cx))));
        let Some(a) = self.running.get_mut(&Key { node, pseudo }).and_then(|r| r.css.iter_mut().find(|a| a.id == id)) else { return false };
        a.own_range = (start.or(a.own_range.0.take()), end.or(a.own_range.1.take()));
        if let Some(scroll) = &mut a.scroll
            && let Driver::Css(_, _, own) = &mut scroll.driver
        {
            **own = a.own_range.clone();
            scroll.progress = None;
        }
        self.mark(node, RESTYLE_ANIMATIONS);
        true
    }

    pub fn timeline_source(&self, timeline: &ScrollTimeline) -> Option<NodeId> {
        if !timeline.view {
            return Some(timeline.node);
        }
        self.style_of(timeline.node).filter(|s| !s.is_display_none())?;
        self.nearest_scroller(timeline.node, self.tree.flat_parent(timeline.node), axis_of(&timeline.axis)).map(|(scroller, _)| scroller)
    }

    pub fn scroll_progress(&self, host: &impl Host, timeline: &ScrollTimeline, range: [&str; 2], target: Option<NodeId>) -> Option<ScrollProgress> {
        let Driver::Script(driver) = self.scripted_driver(target, timeline, range)? else { return None };
        let ranges = self.ranges(host, &driver.source, &mut Lookups::default())?;
        let progress = ranges.progress(&driver.edges)?;
        Some(ScrollProgress { at: ranges.at, start: ranges.whole.0, end: ranges.whole.1, range: [progress.from, progress.to], named: progress.named })
    }

    pub(super) fn drive_of(&self, key: Key, base: Option<&ComputedStyle>, driver: &Driver) -> (Option<ScrollTimeline>, [String; 2]) {
        match driver {
            Driver::Script(scripted) => (Some(scripted.timeline.clone()), [scripted.edges.0.css(), scripted.edges.1.css()]),
            Driver::Css(timeline, index, own) => {
                let found = self.source(key, timeline, &mut Lookups::default()).map(|source| match source {
                    Source::Scroll { scroller, axis } => ScrollTimeline { node: scroller, view: false, axis: axis.keyword().to_owned(), inset: String::new() },
                    Source::View { subject, axis, inset } => {
                        ScrollTimeline { node: subject, view: true, axis: axis.keyword().to_owned(), inset: inset_pair_css(&inset) }
                    }
                });
                let range = base.map_or_else(
                    || ["normal"; 2].map(str::to_owned),
                    |base| {
                        let (start, end) = css_edges(base, *index, own);
                        [start.css(), end.css()]
                    },
                );
                (found, range)
            }
        }
    }

    fn style_of(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.tree.get(node).filter(|e| e.in_document).and_then(|e| e.style.as_deref())
    }

    fn source(&self, key: Key, timeline: &ComputedTimeline, lookups: &mut Lookups) -> Option<Source> {
        let node = key.node;
        let from = if key.pseudo.is_some() { Some(node) } else { self.tree.flat_parent(node) };
        match timeline {
            TimelineOf::Auto | TimelineOf::None => None,
            TimelineOf::Scroll { scroller, axis } => {
                let axis = axis_of(axis);
                let (scroller, axis) = match *scroller {
                    "root" => (self.tree.document_element?, axis),
                    "self" => (node, axis),
                    _ => self.nearest_scroller(node, from, axis)?,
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
            let axis = at_or_last(&g.scroll_timeline_axis().0, i).unwrap_or(TimelineAxis::Block);
            return Some(Source::Scroll { scroller: node, axis });
        }
        let i = g.view_timeline_name().0.iter().position(|n| n.as_deref() == Some(name))?;
        let axis = at_or_last(&g.view_timeline_axis().0, i).unwrap_or(TimelineAxis::Block);
        let inset = at_or_last(&g.view_timeline_inset().0, i).unwrap_or([TimelineInset::Auto, TimelineInset::Auto]);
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
            let above = self.tree.flat_parent(id);
            if above.is_none() || self.scopes(id, name) {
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
            current = above;
        }
        None
    }

    pub(super) fn timeline_name(&self, key: Key, driver: &Driver, found: bool) -> TimelineName {
        let Driver::Css(TimelineOf::Named(name), ..) = driver else { return TimelineName::None };
        let around = std::iter::successors(Some(key.node), |id| self.tree.flat_parent(*id)).take(self.tree.len());
        if found || around.into_iter().any(|id| self.scopes(id, name)) { TimelineName::Known } else { TimelineName::Unknown }
    }

    fn scoped_declaration(&self, scope: NodeId, name: &str) -> Option<NodeId> {
        let mut found = None;
        let inside = |id: NodeId| [self.tree.first_shadow(id), self.tree.get(id).and_then(|e| e.first_child)].into_iter().flatten();
        let mut stack: Vec<NodeId> = inside(scope).collect();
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
                found = Some(id);
            }
            if !self.scopes(id, name) {
                stack.extend(inside(id));
            }
        }
        found
    }

    fn is_scroll_container(&self, node: NodeId) -> bool {
        if self.tree.document_element == Some(node) {
            return true;
        }
        let (Some(style), Some(element)) = (self.style_of(node), self.tree.get(node)) else { return false };
        let drawn = self.atoms.name(element.namespace) == Some(SVG_NAMESPACE) && self.atoms.name(element.local) != Some("foreignObject");
        if drawn || !style.groups.display().can_scroll() {
            return false;
        }
        if !(scrolls(*style.groups.overflow_x()) || scrolls(*style.groups.overflow_y())) {
            return false;
        }
        !self.overflow_goes_to_viewport(node)
    }

    fn scrolls_along(&self, node: NodeId, k: usize) -> bool {
        let along = |s: &ComputedStyle| if k == 0 { *s.groups.overflow_x() } else { *s.groups.overflow_y() };
        self.style_of(node).is_some_and(|s| scrolls(along(s)))
    }

    fn first_body(&self, root: NodeId) -> Option<NodeId> {
        let mut child = self.tree.get(root).and_then(|e| e.first_child);
        for _ in 0..self.tree.len() {
            let e = self.tree.get(child?)?;
            if e.html && self.atoms.name(e.local) == Some("body") {
                return Some(e.id);
            }
            child = e.next;
        }
        None
    }

    fn overflow_goes_to_viewport(&self, node: NodeId) -> bool {
        let Some(element) = self.tree.get(node) else { return false };
        let Some(root) = self.tree.document_element else { return false };
        if element.parent != Some(root) || !element.html || self.atoms.name(element.local) != Some("body") {
            return false;
        }
        self.first_body(root) == Some(node) && self.style_of(root).is_some_and(|r| !scrolls(*r.groups.overflow_x()) && !scrolls(*r.groups.overflow_y()))
    }

    fn nearest_scroller(&self, node: NodeId, from: Option<NodeId>, axis: TimelineAxis) -> Option<(NodeId, TimelineAxis)> {
        let root = self.tree.document_element?;
        let mut along: Option<usize> = None;
        let found = |id: NodeId, along: Option<usize>| match along {
            Some(k) if self.physical(id, axis).0 != k => (id, if k == 0 { TimelineAxis::X } else { TimelineAxis::Y }),
            _ => (id, axis),
        };
        let mut position = self.style_of(node).map_or(Position::Static, |s| s.position());
        let mut current = from;
        let mut steps = 0usize;
        while let Some(id) = current {
            steps += 1;
            if steps > self.tree.len() {
                return None;
            }
            if id == root {
                break;
            }
            let style = self.style_of(id);
            let contains = match position {
                Position::Absolute => style.is_some_and(|s| s.position() != Position::Static || s.establishes_fixed_containing_block()),
                Position::Fixed => style.is_some_and(|s| s.establishes_fixed_containing_block()),
                _ => true,
            };
            if contains {
                if self.is_scroll_container(id) {
                    let k = *along.get_or_insert_with(|| self.physical(id, axis).0);
                    if self.scrolls_along(id, k) {
                        return Some(found(id, along));
                    }
                }
                position = style.map_or(Position::Static, |s| s.position());
            }
            current = self.tree.flat_parent(id);
        }
        Some(found(root, along))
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
                Some(Ranges { at: if reversed { max - offset } else { offset }, max, whole: (0.0, max), view: None })
            }
            Source::View { subject, axis, inset } => {
                self.style_of(*subject).filter(|s| !s.is_display_none())?;
                let (scroller, axis) = self.nearest_scroller(*subject, self.tree.flat_parent(*subject), *axis)?;
                let g = self.geometry(host, scroller, lookups)?;
                let zoom = self.style_of(scroller).map_or(1.0, |s| s.effective_zoom());
                let b = host.box_in_scroller(*subject, scroller)?;
                let unzoom = |x: f64| if zoom > 0.0 { x / f64::from(zoom) } else { x };
                let b = b.map(|x| unzoom(f64::from(x)));
                let (k, reversed) = self.physical(scroller, axis);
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
                let mut sticky = host.sticky_in_scroller(*subject, scroller, k == 1);
                for room in &mut sticky {
                    *room = room.each(unzoom);
                    if reversed {
                        *room = room.mirrored(max);
                    }
                }
                let earliest = |at: f64| sticky.iter().rev().fold(at, |at, room| room.earliest(at));
                let latest = |at: f64| sticky.iter().rev().fold(at, |at, room| room.latest(at));
                let (entering, entered) = (start - effective - inset_start, start + size - effective - inset_start);
                let (leaving, left) = (start - inset_start, start + size - inset_start);
                let cover = (latest(entering), earliest(left));
                let contain = (earliest(entered.min(leaving)), latest(entered.max(leaving)));
                let (entered, leaving) = (earliest(entered), latest(leaving));
                if cover.1 - cover.0 <= 0.0 || ![at, cover.0, cover.1, contain.0, contain.1].iter().all(|v| v.is_finite()) {
                    return None;
                }
                Some(Ranges { at, max, whole: cover, view: Some(View { cover, contain, entered, leaving }) })
            }
        }
    }

    fn physical(&self, scroller: NodeId, axis: TimelineAxis) -> (usize, bool) {
        let contained = |node: &NodeId| self.style_of(*node).is_none_or(|s| *s.groups.contain() != Contain::None);
        let body = Some(scroller).filter(|id| self.tree.document_element == Some(*id) && !contained(id)).and_then(|root| self.first_body(root));
        let principal = body.filter(|body| !contained(body)).unwrap_or(scroller);
        let axes = self.style_of(principal).map(|s| s.axes).unwrap_or_default();
        match axis {
            TimelineAxis::X | TimelineAxis::Block if axes.vertical => (0, !axes.vertical_lr),
            TimelineAxis::Y | TimelineAxis::Inline if axes.vertical => (1, axes.rtl != axes.sideways_lr),
            TimelineAxis::X | TimelineAxis::Inline => (0, axes.rtl),
            TimelineAxis::Y | TimelineAxis::Block => (1, false),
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

fn css_edges(base: &ComputedStyle, index: usize, own: &OwnRange) -> Edges {
    let g = &base.groups;
    let start = own.0.clone().or_else(|| cycle(&g.animation_range_start().0, index)).unwrap_or(RangeEdgeOf::Normal);
    let end = own.1.clone().or_else(|| cycle(&g.animation_range_end().0, index)).unwrap_or(RangeEdgeOf::Normal);
    (start, end)
}

fn parsed<T>(text: &str, parse: impl FnOnce(&mut cssparser::Parser) -> PResult<T>) -> Option<T> {
    let mut parser = cssparser::Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(parse).ok()
}
