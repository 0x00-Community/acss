use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, number};
use crate::limits;
use crate::values::background::{ComputedPosition, List, SizeLength, SizeOf};
use crate::values::border::ComputedLineWidth;
use crate::values::calc::ComputedLp;
use crate::values::color::ComputedColor;
use crate::values::gaps::{Count, GapItem, GapList, RepeatCount};
use crate::values::shape::{ComputedOffsetPosition, OffsetPositionOf};
use crate::values::transform::{ComputedPositionPair, ComputedTransformOrigin};
use crate::values::ui::SpacingPairOf;

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a.checked_rem(b).unwrap_or(0));
    }
    a
}

fn padded_len(a: usize, b: usize) -> Animation<usize> {
    if a == 0 || b == 0 {
        return if a == b { Ok(0) } else { Err(NotAnimatable) };
    }
    let n = a.checked_div(gcd(a, b)).and_then(|q| q.checked_mul(b)).ok_or(NotAnimatable)?;
    if n > limits::ANIMATED_LIST_ITEMS { Err(NotAnimatable) } else { Ok(n) }
}

pub(crate) fn repeatable<T>(a: &[T], b: &[T], mut each: impl FnMut(&T, &T) -> Animation<T>) -> Animation<Vec<T>> {
    let n = padded_len(a.len(), b.len())?;
    a.iter().cycle().zip(b.iter().cycle()).take(n).map(|(x, y)| each(x, y)).collect()
}

impl Lerp for ComputedPosition {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedPosition::Lp(a), ComputedPosition::Lp(b)) => Ok(ComputedPosition::Lp(a.lerp(b, procedure, cx)?)),
            (ComputedPosition::Logical(axis, side, a), ComputedPosition::Logical(other_axis, other_side, b)) if axis == other_axis && side == other_side => {
                let offset = match (a, b) {
                    (None, None) => None,
                    (Some(a), Some(b)) => Some(a.lerp(b, procedure, cx)?),
                    _ => return Err(NotAnimatable),
                };
                Ok(ComputedPosition::Logical(*axis, *side, offset))
            }
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedPositionPair {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(ComputedPositionPair { x: self.x.lerp(&other.x, procedure, cx)?, y: self.y.lerp(&other.y, procedure, cx)? })
    }
}

impl Lerp for SizeLength<ComputedLp> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (SizeLength::Lp(a), SizeLength::Lp(b)) => Ok(SizeLength::Lp(a.lerp(b, procedure, cx)?)),
            (SizeLength::Auto, SizeLength::Auto) => Ok(SizeLength::Auto),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for SizeOf<ComputedLp> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (SizeOf::Explicit(aw, ah), SizeOf::Explicit(bw, bh)) => Ok(SizeOf::Explicit(aw.lerp(bw, procedure, cx)?, ah.lerp(bh, procedure, cx)?)),
            (SizeOf::Cover, SizeOf::Cover) => Ok(SizeOf::Cover),
            (SizeOf::Contain, SizeOf::Contain) => Ok(SizeOf::Contain),
            _ => Err(NotAnimatable),
        }
    }
}

impl<T: Lerp> Lerp for List<T> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(List(repeatable(&self.0, &other.0, |a, b| a.lerp(b, procedure, cx))?))
    }
}

impl<L: Lerp> Lerp for SpacingPairOf<L> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(SpacingPairOf { horizontal: self.horizontal.lerp(&other.horizontal, procedure, cx)?, vertical: self.vertical.lerp(&other.vertical, procedure, cx)? })
    }
}

impl Lerp for ComputedTransformOrigin {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(ComputedTransformOrigin {
            x: self.x.lerp(&other.x, procedure, cx)?,
            y: self.y.lerp(&other.y, procedure, cx)?,
            z: number(self.z, other.z, procedure, cx)?,
        })
    }
}

impl Lerp for ComputedOffsetPosition {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (OffsetPositionOf::Position(a), OffsetPositionOf::Position(b)) => Ok(OffsetPositionOf::Position(a.lerp(b, procedure, cx)?)),
            (OffsetPositionOf::Normal, OffsetPositionOf::Normal) => Ok(OffsetPositionOf::Normal),
            (OffsetPositionOf::Auto, OffsetPositionOf::Auto) => Ok(OffsetPositionOf::Auto),
            _ => Err(NotAnimatable),
        }
    }
}

struct Segments<'a, T> {
    leading: Vec<&'a T>,
    auto: Option<&'a [T]>,
    trailing: Vec<&'a T>,
}

fn expanded_len<T>(items: &[GapItem<T, Count>]) -> Animation<usize> {
    let mut total = 0usize;
    for item in items {
        let n = match item {
            GapItem::Value(_) => 1,
            GapItem::Repeat(RepeatCount::Times(Count(times)), values) => {
                usize::try_from(*times).map_err(|_| NotAnimatable)?.checked_mul(values.len()).ok_or(NotAnimatable)?
            }
            GapItem::Repeat(RepeatCount::Auto, values) => values.len(),
        };
        total = total.checked_add(n).ok_or(NotAnimatable)?;
        if total > limits::ANIMATED_LIST_ITEMS {
            return Err(NotAnimatable);
        }
    }
    Ok(total)
}

fn segments<T>(list: &GapList<T, Count>) -> Animation<Segments<'_, T>> {
    expanded_len(&list.0)?;
    let mut out = Segments { leading: Vec::new(), auto: None, trailing: Vec::new() };
    for item in &list.0 {
        let side = if out.auto.is_some() { &mut out.trailing } else { &mut out.leading };
        match item {
            GapItem::Value(v) => side.push(v),
            GapItem::Repeat(RepeatCount::Times(Count(times)), values) => {
                for _ in 0..*times {
                    side.extend(values.iter());
                }
            }
            GapItem::Repeat(RepeatCount::Auto, values) => {
                if out.auto.is_some() {
                    return Err(NotAnimatable);
                }
                out.auto = Some(values.as_slice());
            }
        }
    }
    Ok(out)
}

fn gap_list<T: Clone>(a: &GapList<T, Count>, b: &GapList<T, Count>, each: impl Fn(&T, &T) -> Animation<T>) -> Animation<GapList<T, Count>> {
    let (a, b) = (segments(a)?, segments(b)?);
    let values = |x: &[&T], y: &[&T]| -> Animation<Vec<GapItem<T, Count>>> {
        let n = padded_len(x.len(), y.len())?;
        x.iter().cycle().zip(y.iter().cycle()).take(n).map(|(p, q)| Ok(GapItem::Value(each(p, q)?))).collect()
    };
    match (a.auto, b.auto) {
        (None, None) => Ok(GapList(values(&a.leading, &b.leading)?)),
        (Some(x), Some(y)) if a.leading.len() == b.leading.len() && a.trailing.len() == b.trailing.len() => {
            let mut out = values(&a.leading, &b.leading)?;
            out.push(GapItem::Repeat(RepeatCount::Auto, repeatable(x, y, &each)?));
            out.extend(values(&a.trailing, &b.trailing)?);
            Ok(GapList(out))
        }
        _ => Err(NotAnimatable),
    }
}

macro_rules! lerped {
    ($($ty:ty => $bound:ident),* $(,)?) => {
        $(impl Animated for $ty {
            fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure, cx: &AnimateContext) -> Animation<Self::Computed> {
                a.lerp(b, procedure, &cx.with(Bound::$bound))
            }
        })*
    };
}

lerped!(
    crate::values::Sizes => NonNegative,
    crate::values::PositionsX => All,
    crate::values::PositionsY => All,
    crate::values::transform::PositionPair => All,
    crate::values::transform::TransformOrigin => All,
    crate::values::OffsetPosition => All,
    crate::values::OffsetAnchor => All,
    crate::values::MaskPositionsX => All,
    crate::values::MaskPositionsY => All,
    crate::values::BorderSpacing => NonNegative,
);

impl Animated for crate::values::LineWidthList {
    fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure, cx: &AnimateContext) -> Animation<Self::Computed> {
        gap_list(a, b, |x: &ComputedLineWidth, y| <crate::values::LineWidth as Animated>::animate(x, y, procedure, cx))
    }
}

impl Animated for crate::values::LineColorList {
    fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure, cx: &AnimateContext) -> Animation<Self::Computed> {
        let cx = cx.with(Bound::All);
        gap_list(a, b, |x: &ComputedColor, y| x.lerp(y, procedure, &cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;

    fn widths(items: Vec<GapItem<ComputedLineWidth, Count>>) -> GapList<ComputedLineWidth, Count> {
        GapList(items)
    }

    fn px(v: f32) -> GapItem<ComputedLineWidth, Count> {
        GapItem::Value(ComputedLineWidth(v))
    }

    fn repeat(times: Option<i32>, values: &[f32]) -> GapItem<ComputedLineWidth, Count> {
        let count = times.map_or(RepeatCount::Auto, |n| RepeatCount::Times(Count(n)));
        GapItem::Repeat(count, values.iter().map(|v| ComputedLineWidth(*v)).collect())
    }

    fn half(a: &GapList<ComputedLineWidth, Count>, b: &GapList<ComputedLineWidth, Count>) -> Animation<GapList<ComputedLineWidth, Count>> {
        let device = Device::default();
        <crate::values::LineWidthList as Animated>::animate(a, b, Procedure::Interpolate { progress: 0.5 }, &AnimateContext::new(&device))
    }

    #[test]
    fn padded_length_is_the_least_common_multiple_and_capped() {
        assert_eq!(padded_len(2, 3), Ok(6));
        assert_eq!(padded_len(4, 6), Ok(12));
        assert_eq!(padded_len(0, 0), Ok(0));
        assert_eq!(padded_len(0, 2), Err(NotAnimatable));
        assert_eq!(padded_len(1000, 1001), Err(NotAnimatable));
        assert_eq!(padded_len(limits::ANIMATED_LIST_ITEMS, 1), Ok(limits::ANIMATED_LIST_ITEMS));
        assert_eq!(padded_len(usize::MAX, usize::MAX - 1), Err(NotAnimatable));
    }

    #[test]
    fn repeatable_lists_cycle_both_sides() {
        let out = repeatable(&[1, 2], &[10, 20, 30], |a, b| Ok(a + b));
        assert_eq!(out, Ok(vec![11, 22, 31, 12, 21, 32]));
    }

    #[test]
    fn integer_repeaters_expand() {
        let out = half(&widths(vec![repeat(Some(2), &[10.0, 20.0])]), &widths(vec![px(20.0), px(30.0)]));
        assert_eq!(out, Ok(widths(vec![px(15.0), px(25.0), px(15.0), px(25.0)])));
    }

    #[test]
    fn auto_repeaters_need_matching_segments() {
        let a = widths(vec![px(10.0), repeat(None, &[20.0]), px(30.0)]);
        let b = widths(vec![px(20.0), repeat(None, &[40.0, 50.0]), px(40.0)]);
        assert_eq!(half(&a, &b), Ok(widths(vec![px(15.0), repeat(None, &[30.0, 35.0]), px(35.0)])));
        let longer = widths(vec![px(20.0), repeat(None, &[40.0]), px(40.0), px(50.0)]);
        assert_eq!(half(&a, &longer), Err(NotAnimatable));
        assert_eq!(half(&a, &widths(vec![px(20.0)])), Err(NotAnimatable));
    }

    #[test]
    fn huge_expansions_are_not_animated() {
        let big = widths(vec![repeat(Some(10_000), &[1.0, 2.0])]);
        assert_eq!(half(&big, &widths(vec![px(1.0)])), Err(NotAnimatable));
    }
}
