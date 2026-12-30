use super::border::{ComputedLineWidth, snap};
use super::calc::{ComputedLp, Leaf, Node, simplify};
use super::calc_size::within_limits;
use super::color::{AbsoluteColor, ComputedColor};
use super::decoration::{CornerOf, ThicknessOf};
use super::flex::{ComputedNumber, GapOf};
use super::font::{ComputedFontSize, ComputedLineHeight};
use super::gaps::ComputedInsetValue;
use super::length::{ComputedMargin, Range};
use super::number::{ComputedOpacity, ComputedZIndex};
use super::outline::{AutoOr, CaretColorOf, ComputedOutlineOffset};
use super::scroll::{AutoOrOf, Px};
use super::svg::{Fallback, PaintOf, RadiusOf};
use super::text::{SpacingOf, TextIndentOf};
use super::transform::ComputedPerspective;
use super::ui::{ComputedZoom, TabSizeOf};
use super::{Device, ToComputed};
use crate::limits;

pub(crate) mod custom;
mod fonts;
mod grid;
mod lists;
mod shadows;
mod shapes;
mod sizing;
mod transforms;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Procedure {
    Interpolate { progress: f64 },
    Add,
    Accumulate { count: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotAnimatable;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bound {
    All,
    NonNegative,
    AtLeastOne,
    Unit,
}

#[derive(Clone, Copy)]
pub struct AnimateContext<'a> {
    pub device: &'a Device,
    pub bound: Bound,
    pub keywords: bool,
    pub font_size: f32,
    pub straight_colors: bool,
}

impl<'a> AnimateContext<'a> {
    pub fn new(device: &'a Device) -> AnimateContext<'a> {
        AnimateContext { device, bound: Bound::All, keywords: false, font_size: ComputedFontSize::initial(&device.fonts).px, straight_colors: false }
    }

    pub fn with_font_size(self, font_size: f32) -> AnimateContext<'a> {
        AnimateContext { font_size, ..self }
    }

    pub fn allowing_keywords(self, keywords: bool) -> AnimateContext<'a> {
        AnimateContext { keywords, ..self }
    }

    pub fn with_straight_colors(self) -> AnimateContext<'a> {
        AnimateContext { straight_colors: true, ..self }
    }

    fn with(self, bound: Bound) -> AnimateContext<'a> {
        AnimateContext { bound, ..self }
    }

    fn clamp(self, v: f64) -> f64 {
        match self.bound {
            Bound::All => v,
            Bound::NonNegative => v.max(0.0),
            Bound::AtLeastOne => v.max(1.0),
            Bound::Unit => v.clamp(0.0, 1.0),
        }
    }
}

type Animation<T> = Result<T, NotAnimatable>;

pub trait Animated: ToComputed {
    fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure, cx: &AnimateContext) -> Animation<Self::Computed>;
}

pub trait Lerp: Sized {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self>;
}

fn combine(a: f64, b: f64, procedure: Procedure) -> f64 {
    match procedure {
        Procedure::Interpolate { progress } => a + (b - a) * progress,
        Procedure::Add | Procedure::Accumulate { .. } => a + b,
    }
}

fn finite(v: f64) -> Animation<f32> {
    let v = v as f32;
    if v.is_finite() { Ok(v) } else { Err(NotAnimatable) }
}

pub fn number(a: f32, b: f32, procedure: Procedure, cx: &AnimateContext) -> Animation<f32> {
    Ok(wide_number(f64::from(a), f64::from(b), procedure, cx)? as f32)
}

pub fn wide_number(a: f64, b: f64, procedure: Procedure, cx: &AnimateContext) -> Animation<f64> {
    let v = cx.clamp(combine(a, b, procedure));
    if v.is_nan() { Err(NotAnimatable) } else { Ok(v.clamp(f64::from(f32::MIN), f64::from(f32::MAX))) }
}

pub(super) fn finite_wide(v: f64) -> Animation<f64> {
    if v.is_finite() && v.abs() <= f64::from(f32::MAX) { Ok(v) } else { Err(NotAnimatable) }
}

pub fn integer(a: i32, b: i32, procedure: Procedure, cx: &AnimateContext) -> Animation<i32> {
    let v = cx.clamp((combine(f64::from(a), f64::from(b), procedure) + 0.5).floor());
    if v.is_finite() && v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX) { Ok(v as i32) } else { Err(NotAnimatable) }
}

impl Lerp for f32 {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        number(*self, *other, procedure, cx)
    }
}

impl Lerp for i32 {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        integer(*self, *other, procedure, cx)
    }
}

impl Lerp for super::flex::ComputedInteger {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(super::flex::ComputedInteger(integer(self.0, other.0, procedure, cx)?))
    }
}

impl Lerp for Px {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(Px(number(self.0, other.0, procedure, cx)?))
    }
}

impl Lerp for ComputedLp {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        let parts = |v: &ComputedLp| match v {
            ComputedLp::Px(px) => Some((*px, 0.0)),
            ComputedLp::Percent(pct) => Some((0.0, *pct)),
            ComputedLp::Mixed { px, percent, .. } => Some((*px, *percent)),
            ComputedLp::Tree(..) => None,
        };
        match (self, other) {
            (ComputedLp::Px(x), ComputedLp::Px(y)) => Ok(ComputedLp::Px(number(*x, *y, procedure, cx)?)),
            (ComputedLp::Percent(x), ComputedLp::Percent(y)) => Ok(ComputedLp::Percent(number(*x, *y, procedure, cx)?)),
            _ => {
                let (Some((ax, ap)), Some((bx, bp))) = (parts(self), parts(other)) else { return combined(self, other, procedure) };
                let free = cx.with(Bound::All);
                let (px, percent) = (number(ax, bx, procedure, &free)?, number(ap, bp, procedure, &free)?);
                let range = if cx.bound == Bound::NonNegative { Range::NonNegative } else { Range::All };
                Ok(if px == 0.0 { ComputedLp::Percent(percent) } else { ComputedLp::Mixed { px, percent, range: Range::All } }.within(range))
            }
        }
    }
}

fn combined(a: &ComputedLp, b: &ComputedLp, procedure: Procedure) -> Animation<ComputedLp> {
    let part = |lp: &ComputedLp, times: f64| Node::Product(vec![lp.to_node(), Node::Leaf(Leaf::number(times as f32))]);
    let sum = match procedure {
        Procedure::Interpolate { progress: 0.0 } => return Ok(a.clone()),
        Procedure::Interpolate { progress: 1.0 } => return Ok(b.clone()),
        Procedure::Interpolate { progress } => vec![part(a, 1.0 - progress), part(b, progress)],
        Procedure::Add | Procedure::Accumulate { .. } => vec![a.to_node(), b.to_node()],
    };
    let sum = Node::Sum(sum);
    if !within_limits(&sum) {
        return Err(NotAnimatable);
    }
    let range = if [a, b].iter().any(|lp| lp.range() == Range::NonNegative) { Range::NonNegative } else { Range::All };
    Ok(ComputedLp::from_node(simplify(sum, &|l| l)).within(range))
}

impl Lerp for AbsoluteColor {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        let out = match procedure {
            Procedure::Interpolate { progress } if cx.straight_colors => super::color::mix::interpolate_straight(self, other, progress as f32),
            Procedure::Interpolate { progress } => super::color::mix::interpolate(self, other, progress as f32),
            Procedure::Add | Procedure::Accumulate { .. } => super::color::mix::add(self, other),
        };
        Ok(out)
    }
}

impl Lerp for ComputedColor {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedColor::Absolute(a), ComputedColor::Absolute(b)) => Ok(ComputedColor::Absolute(a.lerp(b, procedure, cx)?)),
            (a, b) if matches!(procedure, Procedure::Interpolate { .. }) && a == b => Ok(a.clone()),
            (a, b) if a.interpolations().saturating_add(b.interpolations()) >= limits::COLOR_INTERPOLATIONS => Err(NotAnimatable),
            _ => match procedure {
                Procedure::Interpolate { progress } => {
                    Ok(ComputedColor::Interpolated(Box::new(super::color::Interpolation { from: self.clone(), to: other.clone(), progress: progress as f32 })))
                }
                Procedure::Add | Procedure::Accumulate { .. } => Err(NotAnimatable),
            },
        }
    }
}

macro_rules! same_or_lerp {
    ($ty:ident < $($g:ident),* > { $($unit:ident),* } { $($wrap:ident),* }) => {
        impl<$($g: Lerp + PartialEq + Clone),*> Lerp for $ty<$($g),*> {
            fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
                match (self, other) {
                    $(($ty::$wrap(a), $ty::$wrap(b)) => Ok($ty::$wrap(a.lerp(b, procedure, cx)?)),)*
                    $(($ty::$unit, $ty::$unit) => Ok($ty::$unit),)*
                    _ => Err(NotAnimatable),
                }
            }
        }
    };
}

same_or_lerp!(AutoOrOf<L> { Auto } { Value });
same_or_lerp!(AutoOr<C> { Auto } { Color });
same_or_lerp!(GapOf<L> { Normal } { Lp });
same_or_lerp!(ThicknessOf<L> { Auto, FromFont } { Length });
same_or_lerp!(RadiusOf<L> { Auto } { Length });
same_or_lerp!(TabSizeOf<N, L> {} { Number, Length });

impl Lerp for SpacingOf<ComputedLp> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        let value = |v: &SpacingOf<ComputedLp>| match v {
            SpacingOf::Normal => ComputedLp::Px(0.0),
            SpacingOf::Lp(l) => l.clone(),
        };
        match procedure {
            Procedure::Interpolate { progress: 0.0 } => return Ok(self.clone()),
            Procedure::Interpolate { progress: 1.0 } => return Ok(other.clone()),
            _ if *self == SpacingOf::Normal && *other == SpacingOf::Normal => return Ok(SpacingOf::Normal),
            _ => {}
        }
        Ok(SpacingOf::Lp(value(self).lerp(&value(other), procedure, cx)?))
    }
}

impl<L: Lerp> Lerp for CornerOf<L> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        Ok(CornerOf { horizontal: self.horizontal.lerp(&other.horizontal, procedure, cx)?, vertical: self.vertical.lerp(&other.vertical, procedure, cx)? })
    }
}

impl<L: Lerp> Lerp for TextIndentOf<L> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        if self.hanging != other.hanging || self.each_line != other.each_line {
            return Err(NotAnimatable);
        }
        Ok(TextIndentOf { length: self.length.lerp(&other.length, procedure, cx)?, hanging: self.hanging, each_line: self.each_line })
    }
}

impl<C: Lerp + Clone + PartialEq> Lerp for PaintOf<C> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (PaintOf::Color(a), PaintOf::Color(b)) => Ok(PaintOf::Color(a.lerp(b, procedure, cx)?)),
            (PaintOf::Url(u, Some(Fallback::Color(a))), PaintOf::Url(v, Some(Fallback::Color(b)))) if u == v => {
                Ok(PaintOf::Url(u.clone(), Some(Fallback::Color(a.lerp(b, procedure, cx)?))))
            }
            _ if self == other => Ok(self.clone()),
            _ => Err(NotAnimatable),
        }
    }
}

impl<C: Lerp + Clone + PartialEq> Lerp for CaretColorOf<C> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        if self.text != other.text {
            return Err(NotAnimatable);
        }
        Ok(CaretColorOf { caret: self.caret.lerp(&other.caret, procedure, cx)?, text: self.text.clone() })
    }
}

impl Lerp for ComputedMargin {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedMargin::Lp(a), ComputedMargin::Lp(b)) => Ok(ComputedMargin::Lp(a.lerp(b, procedure, cx)?)),
            (ComputedMargin::Auto, ComputedMargin::Auto) => Ok(ComputedMargin::Auto),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedInsetValue {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedInsetValue::Length(a), ComputedInsetValue::Length(b)) => Ok(ComputedInsetValue::Length(a.lerp(b, procedure, cx)?)),
            (ComputedInsetValue::OverlapJoin, ComputedInsetValue::OverlapJoin) => Ok(ComputedInsetValue::OverlapJoin),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedZIndex {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedZIndex::Integer(a), ComputedZIndex::Integer(b)) => Ok(ComputedZIndex::Integer(integer(*a, *b, procedure, cx)?)),
            (ComputedZIndex::Auto, ComputedZIndex::Auto) => Ok(ComputedZIndex::Auto),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedLineHeight {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedLineHeight::Number(a), ComputedLineHeight::Number(b)) => Ok(ComputedLineHeight::Number(number(*a, *b, procedure, cx)?)),
            (ComputedLineHeight::Length(a), ComputedLineHeight::Length(b)) => Ok(ComputedLineHeight::Length(number(*a, *b, procedure, cx)?)),
            (ComputedLineHeight::Normal, ComputedLineHeight::Normal) => Ok(ComputedLineHeight::Normal),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedOutlineOffset {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedOutlineOffset::Px(a), ComputedOutlineOffset::Px(b)) => {
                let px = number(*a, *b, procedure, cx)?;
                Ok(ComputedOutlineOffset::Px(px.signum() * snap(px.abs(), cx.device.dppx)))
            }
            (ComputedOutlineOffset::Inset, ComputedOutlineOffset::Inset) => Ok(ComputedOutlineOffset::Inset),
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for ComputedPerspective {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (ComputedPerspective::Px(a), ComputedPerspective::Px(b)) => Ok(ComputedPerspective::Px(number(*a, *b, procedure, cx)?)),
            (ComputedPerspective::None, ComputedPerspective::None) => Ok(ComputedPerspective::None),
            _ => Err(NotAnimatable),
        }
    }
}

macro_rules! animated {
    ($($ty:ty => $bound:ident),* $(,)?) => {
        $(impl Animated for $ty {
            fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure, cx: &AnimateContext) -> Animation<Self::Computed> {
                a.lerp(b, procedure, &cx.with(Bound::$bound))
            }
        })*
    };
}

animated!(
    super::Margin => All,
    super::Padding => NonNegative,
    super::InsetValue => All,
    super::Size => NonNegative,
    super::MaxSize => NonNegative,
    super::Gap => NonNegative,
    super::Thickness => All,
    super::TextIndent => All,
    super::LetterSpacing => All,
    super::WordSpacing => All,
    super::OutlineOffset => All,
    super::LineHeight => NonNegative,
    super::TabSize => NonNegative,
    super::ColumnWidth => NonNegative,
    super::ColumnCount => AtLeastOne,
    super::Corner => NonNegative,
    super::transform::Perspective => NonNegative,
    super::StrokeWidth => NonNegative,
    super::Radius => NonNegative,
    super::Coordinate => All,
    super::FlexBasis => NonNegative,
    super::ScrollPadding => NonNegative,
    super::ZIndex => All,
    super::Color => All,
    super::ForegroundColor => All,
    super::AutoColor => All,
    super::OutlineColor => All,
    super::CaretColor => All,
    super::Paint => All,
);

impl Animated for super::Opacity {
    fn animate(a: &ComputedOpacity, b: &ComputedOpacity, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedOpacity> {
        Ok(ComputedOpacity(number(a.0, b.0, procedure, &cx.with(Bound::Unit))?))
    }
}

impl Animated for super::NonNegativeNumber {
    fn animate(a: &ComputedNumber, b: &ComputedNumber, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedNumber> {
        Ok(ComputedNumber(number(a.0, b.0, procedure, &cx.with(Bound::NonNegative))?))
    }
}

impl Animated for super::PositiveInteger {
    fn animate(
        a: &super::flex::ComputedInteger,
        b: &super::flex::ComputedInteger,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<super::flex::ComputedInteger> {
        Ok(super::flex::ComputedInteger(integer(a.0, b.0, procedure, &cx.with(Bound::AtLeastOne))?))
    }
}

impl Animated for super::Integer {
    fn animate(
        a: &super::flex::ComputedInteger,
        b: &super::flex::ComputedInteger,
        procedure: Procedure,
        cx: &AnimateContext,
    ) -> Animation<super::flex::ComputedInteger> {
        Ok(super::flex::ComputedInteger(integer(a.0, b.0, procedure, &cx.with(Bound::All))?))
    }
}

impl Animated for super::LineWidth {
    fn animate(a: &ComputedLineWidth, b: &ComputedLineWidth, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedLineWidth> {
        let px = number(a.0, b.0, procedure, &cx.with(Bound::NonNegative))?;
        Ok(ComputedLineWidth(snap(px, cx.device.dppx)))
    }
}

impl Animated for super::FontSize {
    fn animate(a: &ComputedFontSize, b: &ComputedFontSize, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedFontSize> {
        let px = number(a.px, b.px, procedure, &cx.with(Bound::NonNegative))?;
        Ok(ComputedFontSize { px, specified: px, keyword: None, relative: false })
    }
}

impl Animated for super::ui::Zoom {
    fn animate(a: &ComputedZoom, b: &ComputedZoom, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedZoom> {
        let factor = number(a.0, b.0, procedure, &cx.with(Bound::NonNegative))?;
        Ok(ComputedZoom(if factor > 0.0 { factor } else { 1.0 }))
    }
}

impl Animated for super::scroll::ScrollMargin {
    fn animate(a: &Px, b: &Px, procedure: Procedure, cx: &AnimateContext) -> Animation<Px> {
        a.lerp(b, procedure, &cx.with(Bound::All))
    }
}

macro_rules! discrete_for_now {
    ($($ty:ident),* $(,)?) => {
        $(impl Animated for super::$ty {
            fn animate(_: &Self::Computed, _: &Self::Computed, _: Procedure, _: &AnimateContext) -> Animation<Self::Computed> {
                Err(NotAnimatable)
            }
        })*
    };
}

discrete_for_now!(OverflowClipMargin,);
