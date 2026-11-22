use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, integer, number};
use crate::values::border_image::{ComputedBorderImageSides, ComputedBorderImageSlice, FourOf, SideOf, SliceOf};
use crate::values::calc::ComputedLp;
use crate::values::flex::{AspectRatioOf, ComputedAspectRatio, ComputedInteger};
use crate::values::font::{ComputedFontStyle, ComputedFontWeight, ComputedFontWidth};
use crate::values::font_features::{AdjustOf, ComputedFontSizeAdjust, ComputedFontVariationSettings, FontSizeAdjustOf, SettingsOf};
use crate::values::inline::{
    ComputedHyphenateLimitChars, ComputedInitialLetter, ComputedInitialLetterWrap, HyphenateLimitCharsOf, InitialLetterOf, InitialLetterSinkOf,
    InitialLetterWrapOf,
};
use crate::values::misc::{BorderClipOf, ClipItemOf, ComputedBorderClip, ComputedFitTolerance, FitToleranceOf};
use crate::values::svg::{BaselineShiftOf, ComputedBaselineShift};
use crate::values::text::{ComputedTextDecorationInset, ComputedTextSizeAdjust, TextDecorationInsetOf, TextSizeAdjustOf};
use crate::values::ui::{ComputedContainIntrinsic, ContainIntrinsicOf};

const FONT_WEIGHT_MIN: f32 = 1.0;
const FONT_WEIGHT_MAX: f32 = 1000.0;
const OBLIQUE_DEFAULT_DEG: f32 = 14.0;
const OBLIQUE_MAX_DEG: f32 = 90.0;

impl Animated for crate::values::FontWeight {
    fn animate(a: &ComputedFontWeight, b: &ComputedFontWeight, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFontWeight> {
        Ok(ComputedFontWeight(number(a.0, b.0, procedure, &cx.with(Bound::All))?.clamp(FONT_WEIGHT_MIN, FONT_WEIGHT_MAX)))
    }
}

impl Animated for crate::values::FontWidth {
    fn animate(a: &ComputedFontWidth, b: &ComputedFontWidth, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFontWidth> {
        Ok(ComputedFontWidth(number(a.0, b.0, procedure, &cx.with(Bound::NonNegative))?))
    }
}

fn slant(style: &ComputedFontStyle) -> Option<f32> {
    match style {
        ComputedFontStyle::Normal => Some(0.0),
        ComputedFontStyle::Oblique(None) => Some(OBLIQUE_DEFAULT_DEG),
        ComputedFontStyle::Oblique(Some(deg)) => Some(*deg),
        ComputedFontStyle::Italic => None,
    }
}

impl Animated for crate::values::FontStyle {
    fn animate(a: &ComputedFontStyle, b: &ComputedFontStyle, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFontStyle> {
        if a == b && matches!(procedure, Procedure::Interpolate { .. }) {
            return Ok(*a);
        }
        let (from, to) = (slant(a).ok_or(NotAnimatable)?, slant(b).ok_or(NotAnimatable)?);
        match procedure {
            Procedure::Interpolate { progress: 0.0 } => return Ok(*a),
            Procedure::Interpolate { progress: 1.0 } => return Ok(*b),
            _ => {}
        }
        let deg = number(from, to, procedure, &cx.with(Bound::All))?.clamp(-OBLIQUE_MAX_DEG, OBLIQUE_MAX_DEG);
        Ok(if deg == 0.0 { ComputedFontStyle::Normal } else { ComputedFontStyle::Oblique(Some(deg)) })
    }
}

impl Animated for crate::values::FontSizeAdjust {
    fn animate(a: &ComputedFontSizeAdjust, b: &ComputedFontSizeAdjust, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFontSizeAdjust> {
        match (a, b) {
            (FontSizeAdjustOf::Metric(m, AdjustOf::Number(x)), FontSizeAdjustOf::Metric(n, AdjustOf::Number(y))) if m == n => {
                Ok(FontSizeAdjustOf::Metric(m, AdjustOf::Number(number(*x, *y, procedure, &cx.with(Bound::NonNegative))?)))
            }
            _ if a == b => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::FontVariationSettings {
    fn animate(
        a: &ComputedFontVariationSettings,
        b: &ComputedFontVariationSettings,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<ComputedFontVariationSettings> {
        match (&a.0, &b.0) {
            (SettingsOf::Normal, SettingsOf::Normal) => Ok(a.clone()),
            (SettingsOf::List(x), SettingsOf::List(y)) if x.len() == y.len() && x.iter().zip(y).all(|((s, _), (t, _))| s == t) => {
                let free = cx.with(Bound::All);
                let list = x.iter().zip(y).map(|((tag, v), (_, w))| Ok((tag.clone(), number(*v, *w, procedure, &free)?))).collect::<Animation<Vec<_>>>()?;
                Ok(ComputedFontVariationSettings(SettingsOf::List(list)))
            }
            _ => Err(NotAnimatable),
        }
    }
}

fn log_ratio((x, y): (f32, f32)) -> Option<f64> {
    let (x, y) = (f64::from(x), f64::from(y));
    (x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite()).then(|| (x / y).ln())
}

impl Animated for crate::values::AspectRatio {
    fn animate(a: &ComputedAspectRatio, b: &ComputedAspectRatio, procedure: Procedure, _: &AnimateContext) -> Animation<ComputedAspectRatio> {
        if a.auto != b.auto {
            return Err(NotAnimatable);
        }
        match (a.ratio, b.ratio) {
            (None, None) => Ok(a.clone()),
            (Some(x), Some(y)) => {
                let (from, to) = (log_ratio(x).ok_or(NotAnimatable)?, log_ratio(y).ok_or(NotAnimatable)?);
                let progress = match procedure {
                    Procedure::Interpolate { progress } => progress,
                    Procedure::Add | Procedure::Accumulate { .. } => return Ok(a.clone()),
                };
                let ratio = (from + (to - from) * progress).exp() as f32;
                if ratio.is_finite() && ratio > 0.0 { Ok(AspectRatioOf { auto: a.auto, ratio: Some((ratio, 1.0)) }) } else { Err(NotAnimatable) }
            }
            _ => Err(NotAnimatable),
        }
    }
}

type Side = SideOf<f32, ComputedLp>;

fn side(a: &Side, b: &Side, procedure: Procedure, cx: &AnimateContext) -> Animation<Side> {
    match (a, b) {
        (SideOf::Auto, SideOf::Auto) => Ok(SideOf::Auto),
        (SideOf::Number(x), SideOf::Number(y)) => Ok(SideOf::Number(number(*x, *y, procedure, cx)?)),
        (SideOf::Length(x), SideOf::Length(y)) => Ok(SideOf::Length(x.lerp(y, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn sides(a: &[Side; 4], b: &[Side; 4], procedure: Procedure, cx: &AnimateContext) -> Animation<[Side; 4]> {
    let cx = cx.with(Bound::NonNegative);
    let ([at, ar, ab, al], [bt, br, bb, bl]) = (a, b);
    Ok([side(at, bt, procedure, &cx)?, side(ar, br, procedure, &cx)?, side(ab, bb, procedure, &cx)?, side(al, bl, procedure, &cx)?])
}

impl Animated for crate::values::BorderImageSlice {
    fn animate(a: &ComputedBorderImageSlice, b: &ComputedBorderImageSlice, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBorderImageSlice> {
        if a.fill != b.fill {
            return Err(NotAnimatable);
        }
        Ok(SliceOf { sides: sides(&a.sides, &b.sides, procedure, cx)?, fill: a.fill })
    }
}

impl Animated for crate::values::BorderImageWidth {
    fn animate(a: &ComputedBorderImageSides, b: &ComputedBorderImageSides, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBorderImageSides> {
        Ok(FourOf(sides(&a.0, &b.0, procedure, cx)?))
    }
}

impl Animated for crate::values::BorderImageOutset {
    fn animate(a: &ComputedBorderImageSides, b: &ComputedBorderImageSides, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBorderImageSides> {
        Ok(FourOf(sides(&a.0, &b.0, procedure, cx)?))
    }
}

impl Animated for crate::values::ContainIntrinsic {
    fn animate(a: &ComputedContainIntrinsic, b: &ComputedContainIntrinsic, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedContainIntrinsic> {
        if a.auto != b.auto {
            return Err(NotAnimatable);
        }
        match (&a.length, &b.length) {
            (Some(x), Some(y)) => Ok(ContainIntrinsicOf { auto: a.auto, length: Some(x.lerp(y, procedure, &cx.with(Bound::NonNegative))?) }),
            (None, None) => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::TextSizeAdjust {
    fn animate(a: &ComputedTextSizeAdjust, b: &ComputedTextSizeAdjust, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedTextSizeAdjust> {
        match (a, b) {
            (TextSizeAdjustOf::Percent(x), TextSizeAdjustOf::Percent(y)) => {
                Ok(TextSizeAdjustOf::Percent(x.lerp(y, procedure, &cx.with(Bound::NonNegative))?))
            }
            _ if a == b => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::MathDepth {
    fn animate(a: &ComputedInteger, b: &ComputedInteger, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedInteger> {
        Ok(ComputedInteger(integer(a.0, b.0, procedure, &cx.with(Bound::All))?))
    }
}

impl Animated for crate::values::InitialLetter {
    fn animate(a: &ComputedInitialLetter, b: &ComputedInitialLetter, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedInitialLetter> {
        let InitialLetterOf::Letter(x, sink_a) = a else { return if a == b { Ok(a.clone()) } else { Err(NotAnimatable) } };
        let InitialLetterOf::Letter(y, sink_b) = b else { return Err(NotAnimatable) };
        let cx = cx.with(Bound::AtLeastOne);
        let sink = match (sink_a, sink_b) {
            (InitialLetterSinkOf::Rows(m), InitialLetterSinkOf::Rows(n)) => InitialLetterSinkOf::Rows(integer(*m, *n, procedure, &cx)?),
            _ if sink_a == sink_b => sink_a.clone(),
            _ => return Err(NotAnimatable),
        };
        Ok(InitialLetterOf::Letter(number(*x, *y, procedure, &cx)?, sink))
    }
}

impl Animated for crate::values::InitialLetterWrap {
    fn animate(
        a: &ComputedInitialLetterWrap,
        b: &ComputedInitialLetterWrap,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<ComputedInitialLetterWrap> {
        match (a, b) {
            (InitialLetterWrapOf::Length(x), InitialLetterWrapOf::Length(y)) => Ok(InitialLetterWrapOf::Length(x.lerp(y, procedure, &cx.with(Bound::All))?)),
            _ if a == b => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::BaselineShift {
    fn animate(a: &ComputedBaselineShift, b: &ComputedBaselineShift, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBaselineShift> {
        match (a, b) {
            (BaselineShiftOf::Length(x), BaselineShiftOf::Length(y)) => Ok(BaselineShiftOf::Length(x.lerp(y, procedure, &cx.with(Bound::All))?)),
            _ if a == b => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

fn limit(a: &Option<i32>, b: &Option<i32>, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<i32>> {
    match (a, b) {
        (Some(x), Some(y)) => Ok(Some(integer(*x, *y, procedure, cx)?)),
        (None, None) => Ok(None),
        _ => Err(NotAnimatable),
    }
}

impl Animated for crate::values::HyphenateLimitChars {
    fn animate(
        a: &ComputedHyphenateLimitChars,
        b: &ComputedHyphenateLimitChars,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<ComputedHyphenateLimitChars> {
        let cx = cx.with(Bound::NonNegative);
        let ([at, ab, aa], [bt, bb, ba]) = (&a.0, &b.0);
        Ok(HyphenateLimitCharsOf([limit(at, bt, procedure, &cx)?, limit(ab, bb, procedure, &cx)?, limit(aa, ba, procedure, &cx)?]))
    }
}

impl Animated for crate::values::TextDecorationInset {
    fn animate(
        a: &ComputedTextDecorationInset,
        b: &ComputedTextDecorationInset,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<ComputedTextDecorationInset> {
        if let (TextDecorationInsetOf::Auto, TextDecorationInsetOf::Auto) = (a, b) {
            return Ok(TextDecorationInsetOf::Auto);
        }
        let ((xs, xe), (ys, ye)) = (a.as_lengths(cx.font_size), b.as_lengths(cx.font_size));
        let cx = cx.with(Bound::All);
        Ok(TextDecorationInsetOf::Sides(xs.lerp(&ys, procedure, &cx)?, xe.lerp(&ye, procedure, &cx)?))
    }
}

impl Animated for crate::values::FitTolerance {
    fn animate(a: &ComputedFitTolerance, b: &ComputedFitTolerance, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFitTolerance> {
        match (a, b) {
            (FitToleranceOf::Lp(x), FitToleranceOf::Lp(y)) => Ok(FitToleranceOf::Lp(x.lerp(y, procedure, &cx.with(Bound::NonNegative))?)),
            _ if a == b => Ok(a.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::BorderClip {
    fn animate(a: &ComputedBorderClip, b: &ComputedBorderClip, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBorderClip> {
        if a.0.len() != b.0.len() {
            return Err(NotAnimatable);
        }
        let cx = cx.with(Bound::NonNegative);
        let items =
            a.0.iter()
                .zip(&b.0)
                .map(|pair| match pair {
                    (ClipItemOf::Lp(x), ClipItemOf::Lp(y)) => Ok(ClipItemOf::Lp(x.lerp(y, procedure, &cx)?)),
                    (ClipItemOf::Flex(x), ClipItemOf::Flex(y)) => Ok(ClipItemOf::Flex(number(*x, *y, procedure, &cx)?)),
                    _ => Err(NotAnimatable),
                })
                .collect::<Animation<Vec<_>>>()?;
        Ok(BorderClipOf(items))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;

    fn at(progress: f64) -> Procedure {
        Procedure::Interpolate { progress }
    }

    fn run<T: Animated>(a: &T::Computed, b: &T::Computed, procedure: Procedure) -> Animation<T::Computed> {
        let device = Device::default();
        T::animate(a, b, procedure, &AnimateContext::new(&device))
    }

    #[test]
    fn font_weight_clamps_after_combining() {
        use crate::values::FontWeight as W;
        assert_eq!(run::<W>(&ComputedFontWeight(500.0), &ComputedFontWeight(500.0), Procedure::Add), Ok(ComputedFontWeight(1000.0)));
        assert_eq!(run::<W>(&ComputedFontWeight(100.0), &ComputedFontWeight(900.0), at(-1.0)), Ok(ComputedFontWeight(1.0)));
        assert_eq!(run::<W>(&ComputedFontWeight(100.0), &ComputedFontWeight(900.0), at(0.25)), Ok(ComputedFontWeight(300.0)));
    }

    #[test]
    fn font_style_treats_normal_as_zero_and_bare_oblique_as_default() {
        use crate::values::FontStyle as S;
        let (normal, italic) = (ComputedFontStyle::Normal, ComputedFontStyle::Italic);
        let bare = ComputedFontStyle::Oblique(None);
        assert_eq!(run::<S>(&normal, &ComputedFontStyle::Oblique(Some(10.0)), at(0.5)), Ok(ComputedFontStyle::Oblique(Some(5.0))));
        assert_eq!(run::<S>(&normal, &bare, at(0.5)), Ok(ComputedFontStyle::Oblique(Some(7.0))));
        assert_eq!(run::<S>(&normal, &bare, at(0.0)), Ok(normal));
        assert_eq!(run::<S>(&normal, &bare, at(1.0)), Ok(bare));
        assert_eq!(run::<S>(&ComputedFontStyle::Oblique(Some(-90.0)), &ComputedFontStyle::Oblique(Some(90.0)), at(0.5)), Ok(normal));
        assert_eq!(
            run::<S>(&ComputedFontStyle::Oblique(Some(-90.0)), &ComputedFontStyle::Oblique(Some(90.0)), at(2.0)),
            Ok(ComputedFontStyle::Oblique(Some(90.0)))
        );
        assert_eq!(run::<S>(&italic, &italic, at(0.3)), Ok(italic));
        assert_eq!(run::<S>(&italic, &normal, at(0.3)), Err(NotAnimatable));
        assert_eq!(run::<S>(&italic, &italic, Procedure::Add), Err(NotAnimatable));
    }

    #[test]
    fn font_variation_settings_match_by_tag() {
        use crate::values::FontVariationSettings as V;
        let list = |items: &[(&str, f32)]| ComputedFontVariationSettings(SettingsOf::List(items.iter().map(|(t, v)| ((*t).into(), *v)).collect()));
        assert_eq!(
            run::<V>(&list(&[("aaaa", 0.0), ("bbbb", 10.0)]), &list(&[("aaaa", 10.0), ("bbbb", 30.0)]), at(0.5)),
            Ok(list(&[("aaaa", 5.0), ("bbbb", 20.0)]))
        );
        assert_eq!(run::<V>(&list(&[("test", 50.0)]), &list(&[("test", 100.0)]), Procedure::Add), Ok(list(&[("test", 150.0)])));
        assert_eq!(run::<V>(&list(&[("aaaa", 0.0)]), &list(&[("aaaa", 0.0), ("bbbb", 1.0)]), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<V>(&list(&[("aaaa", 0.0)]), &list(&[("bbbb", 1.0)]), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<V>(&ComputedFontVariationSettings(SettingsOf::Normal), &list(&[("bbbb", 1.0)]), at(0.5)), Err(NotAnimatable));
        assert_eq!(
            run::<V>(&list(&[("aaaa", 30.0), ("bbbb", 20.0)]), &list(&[("aaaa", 20.0), ("bbbb", 30.0)]), at(3.40282e38)),
            Ok(list(&[("aaaa", f32::MIN), ("bbbb", f32::MAX)]))
        );
    }

    #[test]
    fn aspect_ratio_interpolates_in_log_space() {
        use crate::values::AspectRatio as R;
        let ratio = |auto: bool, x: f32, y: f32| AspectRatioOf { auto, ratio: Some((x, y)) };
        assert_eq!(run::<R>(&ratio(false, 1.0, 2.0), &ratio(false, 2.0, 1.0), at(0.5)), Ok(ratio(false, 1.0, 1.0)));
        let quarter = run::<R>(&ratio(true, 1.0, 2.0), &ratio(true, 2.0, 1.0), at(-0.5)).ok().and_then(|r| r.ratio);
        assert!(quarter.is_some_and(|(x, y)| (x - 0.25).abs() < 1e-6 && y == 1.0));
        assert_eq!(run::<R>(&ratio(false, 1.0, 0.0), &ratio(false, 1.0, 1.0), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<R>(&ratio(false, 0.0, 1.0), &ratio(false, 1.0, 1.0), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<R>(&ratio(true, 1.0, 1.0), &ratio(false, 2.0, 1.0), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<R>(&ratio(false, 2.0, 1.0), &ratio(false, 1.0, 1.0), Procedure::Add), Ok(ratio(false, 2.0, 1.0)));
        assert_eq!(run::<R>(&ratio(false, 1.0, 1.0), &ratio(false, 1e30, 1e-30), at(1e6)), Err(NotAnimatable));
    }

    #[test]
    fn border_image_sides_need_matching_kinds_and_fill() {
        use crate::values::{BorderImageSlice as Slice, BorderImageWidth as Width};
        let four = |s: Side| [s.clone(), s.clone(), s.clone(), s];
        let slice = |v: f32, fill: bool| SliceOf { sides: four(SideOf::Number(v)), fill };
        assert_eq!(run::<Slice>(&slice(10.0, true), &slice(20.0, true), at(-2.0)), Ok(slice(0.0, true)));
        assert_eq!(run::<Slice>(&slice(10.0, true), &slice(20.0, false), at(0.5)), Err(NotAnimatable));
        let px = |v: f32| FourOf(four(SideOf::Length(ComputedLp::Px(v))));
        assert_eq!(run::<Width>(&px(10.0), &px(20.0), at(0.5)), Ok(px(15.0)));
        assert_eq!(run::<Width>(&FourOf(four(SideOf::Number(1.0))), &px(20.0), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<Width>(&FourOf(four(SideOf::Auto)), &FourOf(four(SideOf::Auto)), at(0.5)), Ok(FourOf(four(SideOf::Auto))));
    }

    #[test]
    fn math_depth_and_initial_letter_round_integers() {
        use crate::values::{InitialLetter as L, MathDepth as M};
        assert_eq!(run::<M>(&ComputedInteger(0), &ComputedInteger(3), at(0.5)), Ok(ComputedInteger(2)));
        let letter = |size: f32, rows: i32| InitialLetterOf::Letter(size, InitialLetterSinkOf::Rows(rows));
        assert_eq!(run::<L>(&letter(2.0, 1), &letter(4.0, 4), at(0.5)), Ok(letter(3.0, 3)));
        assert_eq!(run::<L>(&letter(2.0, 1), &letter(4.0, 4), at(-2.0)), Ok(letter(1.0, 1)));
        assert_eq!(run::<L>(&letter(2.0, 1), &InitialLetterOf::Letter(3.0, InitialLetterSinkOf::Drop), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<L>(&InitialLetterOf::Normal, &letter(3.0, 2), at(0.5)), Err(NotAnimatable));
    }

    #[test]
    fn border_clip_lists_interpolate_pairwise_at_equal_length() {
        use crate::values::BorderClip as C;
        let clip = |items: &[ClipItemOf<ComputedLp, f32>]| BorderClipOf(items.to_vec());
        let (a, b) =
            (clip(&[ClipItemOf::Lp(ComputedLp::Px(10.0)), ClipItemOf::Flex(1.0)]), clip(&[ClipItemOf::Lp(ComputedLp::Px(30.0)), ClipItemOf::Flex(3.0)]));
        assert_eq!(run::<C>(&a, &b, at(0.5)), Ok(clip(&[ClipItemOf::Lp(ComputedLp::Px(20.0)), ClipItemOf::Flex(2.0)])));
        assert_eq!(run::<C>(&a, &clip(&[ClipItemOf::Flex(1.0), ClipItemOf::Flex(1.0)]), at(0.5)), Err(NotAnimatable));
        assert_eq!(run::<C>(&a, &clip(&[ClipItemOf::Flex(1.0)]), at(0.5)), Err(NotAnimatable));
    }

    #[test]
    fn hyphenate_limit_chars_needs_matching_autos() {
        use crate::values::HyphenateLimitChars as H;
        let limits = |v: [Option<i32>; 3]| HyphenateLimitCharsOf(v);
        assert_eq!(run::<H>(&limits([Some(5), Some(1), None]), &limits([Some(17), Some(5), None]), at(0.25)), Ok(limits([Some(8), Some(2), None])));
        assert_eq!(run::<H>(&limits([None, Some(1), Some(2)]), &limits([Some(3), Some(5), Some(10)]), at(0.5)), Err(NotAnimatable));
    }

    #[test]
    fn text_decoration_inset_auto_resolves_against_the_font_size_when_mixed_with_lengths() {
        use crate::values::TextDecorationInset as I;
        let device = Device::default();
        let run_at = |a: &ComputedTextDecorationInset, b: &ComputedTextDecorationInset, procedure: Procedure, font_size: f32| {
            I::animate(a, b, procedure, &AnimateContext::new(&device).with_font_size(font_size))
        };
        let auto = TextDecorationInsetOf::Auto;
        let sides = |s: f32, e: f32| TextDecorationInsetOf::Sides(ComputedLp::Px(s), ComputedLp::Px(e));
        let ten = sides(10.0, -20.0);
        assert_eq!(run_at(&auto, &ten, at(0.0), 16.0), Ok(sides(1.0, 1.0)));
        assert_eq!(run_at(&auto, &ten, at(0.5), 16.0), Ok(sides(5.5, -9.5)));
        assert_eq!(run_at(&auto, &ten, at(-1.0), 16.0), Ok(sides(-8.0, 22.0)));
        assert_eq!(run_at(&auto, &sides(10.0, 10.0), at(0.5), 10.0), Ok(sides(5.5, 5.5)));
        assert_eq!(run_at(&auto, &sides(10.0, 10.0), at(0.5), 40.0), Ok(sides(6.0, 6.0)));
        assert_eq!(run_at(&auto, &sides(10.0, 10.0), Procedure::Add, 16.0), Ok(sides(11.0, 11.0)));
        assert_eq!(run_at(&auto, &auto, at(0.3), 16.0), Ok(auto.clone()));
        assert_eq!(run_at(&auto, &auto, Procedure::Add, 16.0), Ok(auto.clone()));
        assert_eq!(run_at(&auto, &ten, at(0.0), f32::INFINITY), Ok(sides(1.0, 1.0)));
        let percent = TextDecorationInsetOf::Sides(ComputedLp::Percent(10.0), ComputedLp::Percent(10.0));
        let mixed = run_at(&percent, &auto, at(0.5), 16.0);
        assert_eq!(
            mixed,
            Ok(TextDecorationInsetOf::Sides(
                ComputedLp::Mixed { px: 0.5, percent: 5.0, range: crate::values::length::Range::All },
                ComputedLp::Mixed { px: 0.5, percent: 5.0, range: crate::values::length::Range::All }
            ))
        );
    }
}
