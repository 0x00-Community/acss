use std::cell::Cell;
use std::sync::Arc;

use crate::properties::{Groups, LogicalGroup, LogicalSide, LonghandId, PhysicalSide, WritingAxes, place};
use crate::values::align::AlignValue;
use crate::values::anchor::{PositionAnchor, Region, TryFallback, TryTactic};
use crate::values::calc::{Anchor, AnchorQuery};

pub trait AnchorSource {
    fn settle(&self, anchor: &PositionAnchor, area: Option<Region>);

    fn side(&self, name: Option<&str>, inset: PhysicalSide, from: PhysicalSide, percent: f32) -> Option<f32>;

    fn size(&self, name: Option<&str>, horizontal: bool) -> Option<f32>;
}

#[derive(Clone, Copy)]
pub struct AnchoredBox<'a> {
    pub container: WritingAxes,
    pub fallback: Option<&'a TryFallback>,
    pub source: &'a dyn AnchorSource,
}

const SIDES: [PhysicalSide; 4] = [PhysicalSide::Top, PhysicalSide::Right, PhysicalSide::Bottom, PhysicalSide::Left];

pub fn opposite(side: PhysicalSide) -> PhysicalSide {
    match side {
        PhysicalSide::Top => PhysicalSide::Bottom,
        PhysicalSide::Bottom => PhysicalSide::Top,
        PhysicalSide::Left => PhysicalSide::Right,
        PhysicalSide::Right => PhysicalSide::Left,
        other => other,
    }
}

pub fn is_horizontal(side: PhysicalSide) -> bool {
    matches!(side, PhysicalSide::Left | PhysicalSide::Right | PhysicalSide::Horizontal)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Flip([PhysicalSide; 4]);

impl Default for Flip {
    fn default() -> Self {
        Flip(SIDES)
    }
}

impl Flip {
    pub fn new(tactics: &[TryTactic], container: WritingAxes) -> Flip {
        let logical = |side| container.physical(side);
        let mirrored = |side: PhysicalSide, horizontal: bool| if is_horizontal(side) == horizontal { opposite(side) } else { side };
        let one = |tactic: &TryTactic, side: PhysicalSide| match tactic {
            TryTactic::FlipBlock => mirrored(side, container.vertical),
            TryTactic::FlipInline => mirrored(side, !container.vertical),
            TryTactic::FlipX => mirrored(side, true),
            TryTactic::FlipY => mirrored(side, false),
            TryTactic::FlipStart => {
                let pairs = [(LogicalSide::BlockStart, LogicalSide::InlineStart), (LogicalSide::BlockEnd, LogicalSide::InlineEnd)];
                let swapped = pairs.into_iter().find_map(|(a, b)| match (logical(a), logical(b)) {
                    (a, b) if a == side => Some(b),
                    (a, b) if b == side => Some(a),
                    _ => None,
                });
                swapped.unwrap_or(side)
            }
        };
        Flip(SIDES.map(|side| tactics.iter().fold(side, |side, tactic| one(tactic, side))))
    }

    pub fn side(self, side: PhysicalSide) -> PhysicalSide {
        SIDES.iter().position(|s| *s == side).and_then(|index| self.0.get(index).copied()).unwrap_or(side)
    }

    pub fn swaps_axes(self) -> bool {
        is_horizontal(self.side(PhysicalSide::Top))
    }

    fn apply(self, groups: &mut Groups, container: WritingAxes) {
        if self == Flip::default() {
            return;
        }
        let before = groups.clone();
        for group in [LogicalGroup::Inset, LogicalGroup::Margin] {
            for side in SIDES {
                if let (Some(from), Some(to)) = (LonghandId::by_logical(group, side), LonghandId::by_logical(group, self.side(side))) {
                    place(groups, to, &before, from);
                }
            }
        }
        if self.swaps_axes() {
            for group in [LogicalGroup::Size, LogicalGroup::MinSize, LogicalGroup::MaxSize] {
                let along = |side| LonghandId::by_logical(group, side);
                if let (Some(width), Some(height)) = (along(PhysicalSide::Horizontal), along(PhysicalSide::Vertical)) {
                    place(groups, width, &before, height);
                    place(groups, height, &before, width);
                }
            }
        }
        for (side, value) in [(LogicalSide::BlockStart, *before.align_self()), (LogicalSide::InlineStart, *before.justify_self())] {
            let to = self.side(container.physical(side));
            let block = is_horizontal(to) == container.vertical;
            let start = container.physical(if block { LogicalSide::BlockStart } else { LogicalSide::InlineStart });
            let value = if to == start { value } else { reversed(value) };
            let flex = Arc::make_mut(&mut groups.flex);
            if block {
                flex.align_self = value;
            } else {
                flex.justify_self = value;
            }
        }
    }
}

fn reversed(value: AlignValue) -> AlignValue {
    let word = match value.value {
        "start" => "end",
        "end" => "start",
        "self-start" => "self-end",
        "self-end" => "self-start",
        "flow-start" => "flow-end",
        "flow-end" => "flow-start",
        "left" => "right",
        "right" => "left",
        other => other,
    };
    AlignValue { overflow: value.overflow, value: word }
}

pub struct Anchoring<'a> {
    source: &'a dyn AnchorSource,
    container: WritingAxes,
    flip: Flip,
    property: Cell<Option<LonghandId>>,
}

impl<'a> Anchoring<'a> {
    pub(crate) fn new(anchored: &AnchoredBox<'a>) -> Self {
        let tactics = match anchored.fallback {
            Some(TryFallback::Rule { tactics, .. }) => tactics.as_slice(),
            _ => &[],
        };
        Anchoring { source: anchored.source, container: anchored.container, flip: Flip::new(tactics, anchored.container), property: Cell::new(None) }
    }

    pub(crate) fn settle(&self, groups: &Groups, own: WritingAxes) {
        let region = groups.position_area().area().map(|area| area.region(self.container, own).flipped(self.flip));
        self.source.settle(groups.position_anchor(), region);
    }

    pub(crate) fn aim(&self, property: LonghandId) {
        self.property.set(Some(property));
    }

    pub(crate) fn flip(&self, groups: &mut Groups) {
        self.flip.apply(groups, self.container);
    }

    pub(crate) fn resolve(&self, anchor: &Anchor, own: WritingAxes, percent: impl Fn(&AnchorQuery) -> Option<f32>) -> Option<f32> {
        let (group, along) = self.property.get()?.physical()?;
        let name = anchor.name.as_deref();
        if anchor.size {
            let vertical = match anchor.query {
                Some(AnchorQuery::Size(word)) => match word {
                    "width" => false,
                    "height" => true,
                    "block" => !self.container.vertical,
                    "inline" => self.container.vertical,
                    "self-block" => !own.vertical,
                    "self-inline" => own.vertical,
                    _ => return None,
                },
                None => !is_horizontal(along),
                Some(_) => return None,
            };
            return self.source.size(name, vertical == self.flip.swaps_axes());
        }
        if group != LogicalGroup::Inset {
            return None;
        }
        let start_of = |axes: WritingAxes| {
            let block = is_horizontal(along) == axes.vertical;
            axes.physical(if block { LogicalSide::BlockStart } else { LogicalSide::InlineStart })
        };
        let query = anchor.query.as_ref()?;
        let (from, percent) = match query {
            AnchorQuery::Side(word) => match *word {
                "inside" => (along, 0.0),
                "outside" => (opposite(along), 0.0),
                "top" => (PhysicalSide::Top, 0.0),
                "right" => (PhysicalSide::Right, 0.0),
                "bottom" => (PhysicalSide::Bottom, 0.0),
                "left" => (PhysicalSide::Left, 0.0),
                "start" => (start_of(self.container), 0.0),
                "end" => (opposite(start_of(self.container)), 0.0),
                "self-start" => (start_of(own), 0.0),
                "self-end" => (opposite(start_of(own)), 0.0),
                "center" => (start_of(self.container), 50.0),
                _ => return None,
            },
            AnchorQuery::SidePercent(value) => (start_of(self.container), *value),
            AnchorQuery::SideMath(_) => (start_of(self.container), percent(query)?),
            AnchorQuery::Size(_) => return None,
        };
        if is_horizontal(from) != is_horizontal(along) {
            return None;
        }
        self.source.side(name, self.flip.side(along), self.flip.side(from), percent).filter(|v| v.is_finite())
    }
}
