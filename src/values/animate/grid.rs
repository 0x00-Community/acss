use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, number};
use crate::values::grid::{
    BreadthOf, ComputedBreadth, ComputedGridTemplate, ComputedTrackSize, GridTemplateOf, RepeatCount, TrackItem, TrackSizeOf, TrackSizesOf,
};

impl Lerp for ComputedBreadth {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (BreadthOf::Length(a), BreadthOf::Length(b)) => Ok(BreadthOf::Length(a.lerp(b, procedure, cx)?)),
            (BreadthOf::Flex(a), BreadthOf::Flex(b)) => Ok(BreadthOf::Flex(number(*a, *b, procedure, cx)?)),
            (BreadthOf::MinContent, BreadthOf::MinContent) => Ok(BreadthOf::MinContent),
            (BreadthOf::MaxContent, BreadthOf::MaxContent) => Ok(BreadthOf::MaxContent),
            (BreadthOf::Auto, BreadthOf::Auto) => Ok(BreadthOf::Auto),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedTrackSize {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (TrackSizeOf::Breadth(a), TrackSizeOf::Breadth(b)) => Ok(TrackSizeOf::Breadth(a.lerp(b, procedure, cx)?)),
            (TrackSizeOf::MinMax(a_min, a_max), TrackSizeOf::MinMax(b_min, b_max)) => {
                Ok(TrackSizeOf::MinMax(a_min.lerp(b_min, procedure, cx)?, a_max.lerp(b_max, procedure, cx)?))
            }
            (TrackSizeOf::FitContent(a), TrackSizeOf::FitContent(b)) => Ok(TrackSizeOf::FitContent(a.lerp(b, procedure, cx)?)),
            _ => Err(NotAnimatable),
        }
    }
}

fn takes_to(procedure: Procedure) -> bool {
    match procedure {
        Procedure::Interpolate { progress } => progress >= 0.5,
        Procedure::Add | Procedure::Accumulate { .. } => true,
    }
}

fn or_discrete<T: Lerp + Clone>(a: &T, b: &T, procedure: Procedure, cx: &AnimateContext) -> T {
    a.lerp(b, procedure, cx).unwrap_or_else(|_| if takes_to(procedure) { b.clone() } else { a.clone() })
}

fn per_track(a: &ComputedTrackSize, b: &ComputedTrackSize, procedure: Procedure, cx: &AnimateContext) -> ComputedTrackSize {
    match (a, b) {
        (TrackSizeOf::Breadth(x), TrackSizeOf::Breadth(y)) => TrackSizeOf::Breadth(or_discrete(x, y, procedure, cx)),
        (TrackSizeOf::MinMax(x_min, x_max), TrackSizeOf::MinMax(y_min, y_max)) => {
            TrackSizeOf::MinMax(or_discrete(x_min, y_min, procedure, cx), or_discrete(x_max, y_max, procedure, cx))
        }
        _ => or_discrete(a, b, procedure, cx),
    }
}

fn tracks(items: &[TrackItem<ComputedTrackSize>]) -> impl Iterator<Item = &TrackItem<ComputedTrackSize>> {
    items.iter().filter(|item| !matches!(item, TrackItem::Names(_)))
}

fn track_list(
    a: &[TrackItem<ComputedTrackSize>],
    b: &[TrackItem<ComputedTrackSize>],
    procedure: Procedure,
    cx: &AnimateContext,
) -> Animation<Vec<TrackItem<ComputedTrackSize>>> {
    if tracks(a).count() != tracks(b).count() {
        return Err(NotAnimatable);
    }
    let mut merged = Vec::new();
    for (x, y) in tracks(a).zip(tracks(b)) {
        merged.push(match (x, y) {
            (TrackItem::Size(x), TrackItem::Size(y)) => TrackItem::Size(per_track(x, y, procedure, cx)),
            (TrackItem::Repeat(RepeatCount::Times(n), x), TrackItem::Repeat(RepeatCount::Times(m), y)) if n == m => {
                TrackItem::Repeat(RepeatCount::Times(*n), track_list(x, y, procedure, cx)?)
            }
            _ => return Err(NotAnimatable),
        });
    }
    let mut merged = merged.into_iter();
    let names = if takes_to(procedure) { b } else { a };
    names
        .iter()
        .map(|item| match item {
            TrackItem::Names(names) => Ok(TrackItem::Names(names.clone())),
            _ => merged.next().ok_or(NotAnimatable),
        })
        .collect()
}

impl Animated for crate::values::grid::GridTemplate {
    fn animate(a: &ComputedGridTemplate, b: &ComputedGridTemplate, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedGridTemplate> {
        match (a, b) {
            (GridTemplateOf::Tracks(x), GridTemplateOf::Tracks(y)) => Ok(GridTemplateOf::Tracks(track_list(x, y, procedure, &cx.with(Bound::NonNegative))?)),
            (GridTemplateOf::None, GridTemplateOf::None) => Ok(GridTemplateOf::None),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::grid::TrackSizes {
    fn animate(
        a: &TrackSizesOf<ComputedTrackSize>,
        b: &TrackSizesOf<ComputedTrackSize>,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<TrackSizesOf<ComputedTrackSize>> {
        if a.0.len() != b.0.len() {
            return Err(NotAnimatable);
        }
        let cx = cx.with(Bound::NonNegative);
        Ok(TrackSizesOf(a.0.iter().zip(&b.0).map(|(x, y)| x.lerp(y, procedure, &cx)).collect::<Animation<_>>()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;
    use crate::values::calc::ComputedLp;

    fn fr(v: f32) -> TrackItem<ComputedTrackSize> {
        TrackItem::Size(TrackSizeOf::Breadth(BreadthOf::Flex(v)))
    }

    fn px(v: f32) -> TrackItem<ComputedTrackSize> {
        TrackItem::Size(TrackSizeOf::Breadth(BreadthOf::Length(ComputedLp::Px(v))))
    }

    fn auto() -> TrackItem<ComputedTrackSize> {
        TrackItem::Size(TrackSizeOf::Breadth(BreadthOf::Auto))
    }

    fn names(list: &[&str]) -> TrackItem<ComputedTrackSize> {
        TrackItem::Names(list.iter().map(|n| n.to_string()).collect())
    }

    fn at(a: Vec<TrackItem<ComputedTrackSize>>, b: Vec<TrackItem<ComputedTrackSize>>, progress: f64) -> Animation<ComputedGridTemplate> {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        <crate::values::grid::GridTemplate as Animated>::animate(
            &GridTemplateOf::Tracks(a),
            &GridTemplateOf::Tracks(b),
            Procedure::Interpolate { progress },
            &cx,
        )
    }

    #[test]
    fn tracks_interpolate_one_by_one_and_names_flip() {
        let from = vec![fr(1.0), names(&["a", "b"]), fr(1.0), names(&["d"]), fr(1.0)];
        let to = vec![fr(2.0), names(&["c"]), auto(), fr(2.0)];
        assert_eq!(at(from.clone(), to.clone(), 0.4), Ok(GridTemplateOf::Tracks(vec![fr(1.4), names(&["a", "b"]), fr(1.0), names(&["d"]), fr(1.4)])));
        assert_eq!(at(from.clone(), to.clone(), 0.6), Ok(GridTemplateOf::Tracks(vec![fr(1.6), names(&["c"]), auto(), fr(1.6)])));
        assert_eq!(at(from, to, -1.0), Ok(GridTemplateOf::Tracks(vec![fr(0.0), names(&["a", "b"]), fr(1.0), names(&["d"]), fr(0.0)])));
    }

    #[test]
    fn track_counts_and_repeats_must_match() {
        assert_eq!(at(vec![px(10.0), px(20.0)], vec![px(10.0)], 0.5), Err(NotAnimatable));
        let repeat = |n: i32, inner: Vec<TrackItem<ComputedTrackSize>>| TrackItem::Repeat(RepeatCount::Times(n), inner);
        assert_eq!(at(vec![repeat(2, vec![px(10.0)])], vec![repeat(3, vec![px(10.0)])], 0.5), Err(NotAnimatable));
        assert_eq!(at(vec![repeat(2, vec![px(10.0)])], vec![px(10.0)], 0.5), Err(NotAnimatable));
        assert_eq!(at(vec![repeat(2, vec![px(10.0)])], vec![repeat(2, vec![px(30.0)])], 0.5), Ok(GridTemplateOf::Tracks(vec![repeat(2, vec![px(20.0)])])));
        let fill = |inner| TrackItem::Repeat(RepeatCount::AutoFill, inner);
        assert_eq!(at(vec![fill(vec![px(10.0)])], vec![fill(vec![px(30.0)])], 0.5), Err(NotAnimatable));
    }

    #[test]
    fn implicit_tracks_need_every_pair_to_interpolate() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let sizes = |items: Vec<TrackItem<ComputedTrackSize>>| {
            TrackSizesOf(items.into_iter().filter_map(|i| if let TrackItem::Size(s) = i { Some(s) } else { None }).collect::<Vec<_>>())
        };
        let half = Procedure::Interpolate { progress: 0.5 };
        let animate = |a, b| <crate::values::grid::TrackSizes as Animated>::animate(&sizes(a), &sizes(b), half, &cx);
        assert_eq!(animate(vec![px(10.0), fr(1.0)], vec![px(30.0), fr(3.0)]), Ok(sizes(vec![px(20.0), fr(2.0)])));
        assert_eq!(animate(vec![auto()], vec![px(123.0)]), Err(NotAnimatable));
        assert_eq!(animate(vec![px(1.0)], vec![px(1.0), px(2.0)]), Err(NotAnimatable));
    }
}
