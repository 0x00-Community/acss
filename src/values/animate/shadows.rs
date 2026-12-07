use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, finite, number, wide_number};
use crate::limits;
use crate::values::angle::ComputedAngle;
use crate::values::calc::ComputedLp;
use crate::values::color::{AbsoluteColor, ComputedColor};
use crate::values::effects::{
    AmountKind, ClipOf, ClipRect, ComputedClipRect, ComputedFilter, ComputedFilterFunction, ComputedScrollbarColor, ComputedShadow, Filter, FilterOf,
    ScrollbarColor, ScrollbarColorOf, Shadow, ShadowsOf,
};
use crate::values::svg::{ComputedDashArray, DashArray, DashArrayOf, StrokeDashoffset};

fn concat<T: Clone>(a: &[T], b: &[T], cap: usize) -> Animation<Vec<T>> {
    if a.len().saturating_add(b.len()) > cap {
        return Err(NotAnimatable);
    }
    Ok(a.iter().chain(b).cloned().collect())
}

fn zero_like(shape: &ComputedShadow) -> ComputedShadow {
    ComputedShadow {
        color: ComputedColor::Absolute(AbsoluteColor::TRANSPARENT),
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: shape.spread.map(|_| 0.0),
        inset: shape.inset,
    }
}

impl Lerp for ComputedShadow {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        if self.inset != other.inset {
            return Err(NotAnimatable);
        }
        let free = cx.with(Bound::All);
        let spread = match (self.spread, other.spread) {
            (Some(a), Some(b)) => Some(number(a, b, procedure, &free)?),
            (None, None) => None,
            _ => return Err(NotAnimatable),
        };
        Ok(ComputedShadow {
            color: self.color.lerp(&other.color, procedure, cx)?,
            x: number(self.x, other.x, procedure, &free)?,
            y: number(self.y, other.y, procedure, &free)?,
            blur: number(self.blur, other.blur, procedure, &cx.with(Bound::NonNegative))?,
            spread,
            inset: self.inset,
        })
    }
}

fn shadow_lists(a: &[ComputedShadow], b: &[ComputedShadow], procedure: Procedure, cx: &AnimateContext) -> Animation<Vec<ComputedShadow>> {
    if procedure == Procedure::Add {
        return concat(a, b, limits::SHADOWS);
    }
    (0..a.len().max(b.len()))
        .map(|i| match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => x.lerp(y, procedure, cx),
            (Some(x), None) => x.lerp(&zero_like(x), procedure, cx),
            (None, Some(y)) => zero_like(y).lerp(y, procedure, cx),
            (None, None) => Err(NotAnimatable),
        })
        .collect()
}

impl<const BOXED: bool> Animated for ShadowsOf<Shadow, BOXED> {
    fn animate(
        a: &ShadowsOf<ComputedShadow, BOXED>,
        b: &ShadowsOf<ComputedShadow, BOXED>,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<ShadowsOf<ComputedShadow, BOXED>> {
        Ok(ShadowsOf(shadow_lists(&a.0, &b.0, procedure, cx)?))
    }
}

fn neutral_amount(kind: AmountKind) -> f32 {
    match kind {
        AmountKind::Brightness | AmountKind::Contrast | AmountKind::Opacity | AmountKind::Saturate => 1.0,
        AmountKind::Grayscale | AmountKind::Invert | AmountKind::Sepia => 0.0,
    }
}

fn lacuna(shape: &ComputedFilterFunction) -> Animation<ComputedFilterFunction> {
    Ok(match shape {
        ComputedFilterFunction::Blur(_) => ComputedFilterFunction::Blur(0.0),
        ComputedFilterFunction::Amount(kind, _) => ComputedFilterFunction::Amount(*kind, neutral_amount(*kind)),
        ComputedFilterFunction::HueRotate(_) => ComputedFilterFunction::HueRotate(ComputedAngle::Deg(0.0)),
        ComputedFilterFunction::DropShadow(s) => ComputedFilterFunction::DropShadow(zero_like(s)),
        ComputedFilterFunction::Url(_) => return Err(NotAnimatable),
    })
}

fn amount(kind: AmountKind, a: f32, b: f32, procedure: Procedure, cx: &AnimateContext) -> Animation<f32> {
    match procedure {
        Procedure::Interpolate { .. } => number(a, b, procedure, &cx.with(if kind.capped() { Bound::Unit } else { Bound::NonNegative })),
        Procedure::Add | Procedure::Accumulate { .. } => finite(f64::from(a) + f64::from(b) - f64::from(neutral_amount(kind))),
    }
}

fn filter_function(a: &ComputedFilterFunction, b: &ComputedFilterFunction, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFilterFunction> {
    match (a, b) {
        (ComputedFilterFunction::Blur(x), ComputedFilterFunction::Blur(y)) => {
            Ok(ComputedFilterFunction::Blur(number(*x, *y, procedure, &cx.with(Bound::NonNegative))?))
        }
        (ComputedFilterFunction::Amount(k, x), ComputedFilterFunction::Amount(l, y)) if k == l => {
            Ok(ComputedFilterFunction::Amount(*k, amount(*k, *x, *y, procedure, cx)?))
        }
        (ComputedFilterFunction::HueRotate(ComputedAngle::Deg(x)), ComputedFilterFunction::HueRotate(ComputedAngle::Deg(y))) => {
            Ok(ComputedFilterFunction::HueRotate(ComputedAngle::Deg(wide_number(*x, *y, procedure, &cx.with(Bound::All))?)))
        }
        (ComputedFilterFunction::DropShadow(x), ComputedFilterFunction::DropShadow(y)) => Ok(ComputedFilterFunction::DropShadow(x.lerp(y, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn filter_lists(
    a: &[ComputedFilterFunction],
    b: &[ComputedFilterFunction],
    procedure: Procedure,
    cx: &AnimateContext,
) -> Animation<Vec<ComputedFilterFunction>> {
    if procedure == Procedure::Add {
        return concat(a, b, limits::FILTERS);
    }
    if a.iter().chain(b).any(|f| matches!(f, ComputedFilterFunction::Url(_))) {
        return Err(NotAnimatable);
    }
    (0..a.len().max(b.len()))
        .map(|i| match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => filter_function(x, y, procedure, cx),
            (Some(x), None) => filter_function(x, &lacuna(x)?, procedure, cx),
            (None, Some(y)) => filter_function(&lacuna(y)?, y, procedure, cx),
            (None, None) => Err(NotAnimatable),
        })
        .collect()
}

impl Animated for Filter {
    fn animate(a: &ComputedFilter, b: &ComputedFilter, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFilter> {
        Ok(FilterOf(filter_lists(&a.0, &b.0, procedure, cx)?))
    }
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while let Some(r) = a.checked_rem(b) {
        (a, b) = (b, r);
    }
    a
}

fn repeated_len(a: usize, b: usize) -> Option<usize> {
    if a == 0 || b == 0 {
        return None;
    }
    a.checked_div(gcd(a, b))?.checked_mul(b).filter(|n| *n <= limits::INTERPOLATED_DASHES)
}

impl Animated for DashArray {
    fn animate(a: &ComputedDashArray, b: &ComputedDashArray, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedDashArray> {
        if !matches!(procedure, Procedure::Interpolate { .. }) {
            return Err(NotAnimatable);
        }
        match (a, b) {
            (DashArrayOf::None, DashArrayOf::None) => Ok(DashArrayOf::None),
            (DashArrayOf::List(x), DashArrayOf::List(y)) => {
                let len = repeated_len(x.len(), y.len()).ok_or(NotAnimatable)?;
                let cx = cx.with(Bound::NonNegative);
                let list: Animation<Vec<ComputedLp>> = x.iter().cycle().zip(y.iter().cycle()).take(len).map(|(p, q)| p.lerp(q, procedure, &cx)).collect();
                Ok(DashArrayOf::List(list?))
            }
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for StrokeDashoffset {
    fn animate(a: &ComputedLp, b: &ComputedLp, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedLp> {
        a.lerp(b, procedure, &cx.with(Bound::All))
    }
}

impl Animated for ScrollbarColor {
    fn animate(a: &ComputedScrollbarColor, b: &ComputedScrollbarColor, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedScrollbarColor> {
        match (a, b) {
            (ScrollbarColorOf::Auto, ScrollbarColorOf::Auto) => Ok(ScrollbarColorOf::Auto),
            (ScrollbarColorOf::Colors(thumb, track), ScrollbarColorOf::Colors(other_thumb, other_track)) => {
                Ok(ScrollbarColorOf::Colors(thumb.lerp(other_thumb, procedure, cx)?, track.lerp(other_track, procedure, cx)?))
            }
            _ => Err(NotAnimatable),
        }
    }
}

fn clip_edge(a: Option<f32>, b: Option<f32>, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<f32>> {
    match (a, b) {
        (Some(x), Some(y)) => Ok(Some(number(x, y, procedure, cx)?)),
        (None, None) => Ok(None),
        _ => Err(NotAnimatable),
    }
}

impl Animated for ClipRect {
    fn animate(a: &ComputedClipRect, b: &ComputedClipRect, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedClipRect> {
        match (a, b) {
            (ClipOf::Auto, ClipOf::Auto) => Ok(ClipOf::Auto),
            (ClipOf::Rect([t, r, b, l]), ClipOf::Rect([t2, r2, b2, l2])) => {
                let cx = cx.with(Bound::All);
                Ok(ClipOf::Rect([
                    clip_edge(*t, *t2, procedure, &cx)?,
                    clip_edge(*r, *r2, procedure, &cx)?,
                    clip_edge(*b, *b2, procedure, &cx)?,
                    clip_edge(*l, *l2, procedure, &cx)?,
                ]))
            }
            _ => Err(NotAnimatable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Device, ToCss};

    fn rgb(r: f32, g: f32, b: f32) -> ComputedColor {
        ComputedColor::Absolute(AbsoluteColor { c0: r / 255.0, c1: g / 255.0, c2: b / 255.0, ..AbsoluteColor::BLACK })
    }

    fn shadow(color: ComputedColor, x: f32, blur: f32, spread: Option<f32>, inset: bool) -> ComputedShadow {
        ComputedShadow { color, x, y: x, blur, spread, inset }
    }

    fn css(v: &impl ToCss) -> String {
        let mut s = String::new();
        v.to_css(&mut s);
        s
    }

    const HALF: Procedure = Procedure::Interpolate { progress: 0.5 };
    const ACCUMULATE: Procedure = Procedure::Accumulate { count: 1 };

    #[test]
    fn shadow_lists_pad_with_transparent_matching_inset() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let a = ShadowsOf::<ComputedShadow, true>(vec![shadow(rgb(0.0, 0.0, 0.0), 10.0, 4.0, Some(2.0), true)]);
        let none = ShadowsOf::<ComputedShadow, true>(Vec::new());
        let out = BoxShadowAnimated::animate(&a, &none, HALF, &cx).unwrap();
        assert_eq!(css(&out), "rgba(0, 0, 0, 0.5) 5px 5px 2px 1px inset");
        let back = BoxShadowAnimated::animate(&a, &none, Procedure::Interpolate { progress: 2.0 }, &cx).unwrap();
        assert_eq!(css(&back), "rgba(0, 0, 0, 0) -10px -10px 0px -2px inset");
    }

    type BoxShadowAnimated = ShadowsOf<Shadow, true>;

    #[test]
    fn shadow_inset_mismatch_is_discrete() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let a = ShadowsOf::<ComputedShadow, true>(vec![shadow(rgb(0.0, 0.0, 0.0), 1.0, 0.0, Some(0.0), false)]);
        let b = ShadowsOf::<ComputedShadow, true>(vec![shadow(rgb(0.0, 0.0, 0.0), 1.0, 0.0, Some(0.0), true)]);
        assert_eq!(BoxShadowAnimated::animate(&a, &b, HALF, &cx), Err(NotAnimatable));
    }

    #[test]
    fn shadow_add_concatenates_and_accumulate_is_pairwise() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let a = ShadowsOf::<ComputedShadow, false>(vec![shadow(rgb(10.0, 0.0, 0.0), 1.0, 2.0, None, false)]);
        let b = ShadowsOf::<ComputedShadow, false>(vec![shadow(rgb(20.0, 0.0, 0.0), 3.0, 4.0, None, false), shadow(rgb(0.0, 0.0, 0.0), 5.0, 6.0, None, false)]);
        let added = ShadowsOf::<Shadow, false>::animate(&a, &b, Procedure::Add, &cx).unwrap();
        assert_eq!(css(&added), "rgb(10, 0, 0) 1px 1px 2px, rgb(20, 0, 0) 3px 3px 4px, rgb(0, 0, 0) 5px 5px 6px");
        let accumulated = ShadowsOf::<Shadow, false>::animate(&a, &b, ACCUMULATE, &cx).unwrap();
        assert_eq!(css(&accumulated), "rgb(30, 0, 0) 4px 4px 6px, rgb(0, 0, 0) 5px 5px 6px");
    }

    #[test]
    fn filter_lists_pad_with_initial_values_and_clamp() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let from = FilterOf(vec![ComputedFilterFunction::Amount(AmountKind::Opacity, 0.5)]);
        let to = FilterOf(vec![ComputedFilterFunction::Amount(AmountKind::Opacity, 1.0), ComputedFilterFunction::HueRotate(ComputedAngle::Deg(180.0))]);
        assert_eq!(css(&Filter::animate(&from, &to, HALF, &cx).unwrap()), "opacity(0.75) hue-rotate(90deg)");
        let wide = Filter::animate(&from, &to, Procedure::Interpolate { progress: 3.0 }, &cx).unwrap();
        assert_eq!(css(&wide), "opacity(1) hue-rotate(540deg)");
        let swapped = FilterOf(vec![ComputedFilterFunction::HueRotate(ComputedAngle::Deg(0.0))]);
        assert_eq!(Filter::animate(&from, &swapped, HALF, &cx), Err(NotAnimatable));
    }

    #[test]
    fn filter_accumulate_is_one_based_and_unclamped() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let under = FilterOf(vec![ComputedFilterFunction::Amount(AmountKind::Opacity, 0.25)]);
        let key = FilterOf(vec![ComputedFilterFunction::Amount(AmountKind::Opacity, 0.5), ComputedFilterFunction::Blur(3.0)]);
        assert_eq!(css(&Filter::animate(&under, &key, ACCUMULATE, &cx).unwrap()), "opacity(-0.25) blur(3px)");
        let gray = FilterOf(vec![ComputedFilterFunction::Amount(AmountKind::Grayscale, 0.75)]);
        assert_eq!(css(&Filter::animate(&gray, &gray, ACCUMULATE, &cx).unwrap()), "grayscale(1.5)");
    }

    #[test]
    fn filter_url_only_concatenates() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let url = FilterOf(vec![ComputedFilterFunction::Url(crate::values::image::Url::plain("#a".to_string()))]);
        let blur = FilterOf(vec![ComputedFilterFunction::Blur(1.0)]);
        assert_eq!(Filter::animate(&url, &url, HALF, &cx), Err(NotAnimatable));
        assert_eq!(Filter::animate(&url, &blur, ACCUMULATE, &cx), Err(NotAnimatable));
        assert_eq!(css(&Filter::animate(&url, &blur, Procedure::Add, &cx).unwrap()), r##"url("#a") blur(1px)"##);
    }

    #[test]
    fn dash_lists_repeat_to_lcm_with_cap() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let list = |v: &[f32]| DashArrayOf::List(v.iter().map(|p| ComputedLp::Px(*p)).collect());
        let out = DashArray::animate(&list(&[0.0, 10.0]), &list(&[10.0, 20.0, 30.0]), HALF, &cx).unwrap();
        assert_eq!(css(&out), "5px, 15px, 15px, 10px, 10px, 20px");
        let below = DashArray::animate(&list(&[0.0]), &list(&[10.0]), Procedure::Interpolate { progress: -1.0 }, &cx).unwrap();
        assert_eq!(css(&below), "0px");
        assert_eq!(DashArray::animate(&list(&[1.0]), &list(&[2.0]), Procedure::Add, &cx), Err(NotAnimatable));
        assert_eq!(DashArray::animate(&DashArrayOf::None, &list(&[2.0]), HALF, &cx), Err(NotAnimatable));
        assert_eq!(repeated_len(4, 6), Some(12));
        assert_eq!(repeated_len(0, 6), None);
        assert_eq!(repeated_len(1023, 1024), None);
        assert_eq!(repeated_len(limits::INTERPOLATED_DASHES, limits::INTERPOLATED_DASHES), Some(limits::INTERPOLATED_DASHES));
    }

    #[test]
    fn clip_edges_must_agree_on_auto() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let a = ClipOf::Rect([Some(0.0), None, Some(10.0), None]);
        let b = ClipOf::Rect([Some(10.0), None, Some(20.0), None]);
        assert_eq!(css(&ClipRect::animate(&a, &b, HALF, &cx).unwrap()), "rect(5px, auto, 15px, auto)");
        let c = ClipOf::Rect([Some(10.0), Some(1.0), Some(20.0), None]);
        assert_eq!(ClipRect::animate(&a, &c, HALF, &cx), Err(NotAnimatable));
        assert_eq!(ClipRect::animate(&a, &ClipOf::Auto, HALF, &cx), Err(NotAnimatable));
    }

    #[test]
    fn scrollbar_colors_interpolate_pairwise() {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let a = ScrollbarColorOf::Colors(rgb(0.0, 0.0, 0.0), rgb(200.0, 0.0, 0.0));
        let b = ScrollbarColorOf::Colors(rgb(100.0, 0.0, 0.0), rgb(0.0, 0.0, 0.0));
        assert_eq!(css(&ScrollbarColor::animate(&a, &b, HALF, &cx).unwrap()), "rgb(50, 0, 0) rgb(100, 0, 0)");
        assert_eq!(ScrollbarColor::animate(&a, &ScrollbarColorOf::Auto, HALF, &cx), Err(NotAnimatable));
    }
}
