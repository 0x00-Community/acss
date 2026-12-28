use cssparser::Parser;

use super::color::{Color, ComputedColor};
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, invalid, write_number};

#[derive(Clone, PartialEq, Debug)]
pub enum AutoOr<C> {
    Auto,
    Color(C),
}

pub type AutoColor = AutoOr<Color>;
pub type ComputedAutoColor = AutoOr<ComputedColor>;

impl Parse for AutoColor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let words = ["auto", "-webkit-focus-ring-color"];
        if words.iter().any(|word| input.try_parse(|i| i.expect_ident_matching(word)).is_ok()) {
            return Ok(AutoOr::Auto);
        }
        Ok(AutoOr::Color(Color::parse(input)?))
    }
}

impl<C: ToCss> ToCss for AutoOr<C> {
    fn to_css(&self, dest: &mut String) {
        match self {
            AutoOr::Auto => dest.push_str("auto"),
            AutoOr::Color(c) => c.to_css(dest),
        }
    }
}

impl ToComputed for AutoColor {
    type Computed = ComputedAutoColor;
    fn to_computed(&self, cx: &Context) -> ComputedAutoColor {
        match self {
            AutoOr::Auto => AutoOr::Auto,
            AutoOr::Color(c) => AutoOr::Color(c.to_computed(cx)),
        }
    }
}

impl ToResolved for ComputedAutoColor {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match self {
            AutoOr::Auto => dest.push_str("auto"),
            AutoOr::Color(c) => c.to_resolved(cx, dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct CaretColorOf<C> {
    pub caret: AutoOr<C>,
    pub animation: Option<AutoOr<C>>,
}

pub type CaretColor = CaretColorOf<Color>;
pub type ComputedCaretColor = CaretColorOf<ComputedColor>;

impl Parse for CaretColor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let caret = AutoColor::parse(input)?;
        let animation = match caret {
            AutoOr::Auto => None,
            AutoOr::Color(_) => input.try_parse(AutoColor::parse).ok(),
        };
        Ok(CaretColorOf { caret, animation })
    }
}

impl<C: ToCss> ToCss for CaretColorOf<C> {
    fn to_css(&self, dest: &mut String) {
        self.caret.to_css(dest);
        if let Some(a) = &self.animation {
            dest.push(' ');
            a.to_css(dest);
        }
    }
}

impl ToComputed for CaretColor {
    type Computed = ComputedCaretColor;
    fn to_computed(&self, cx: &Context) -> ComputedCaretColor {
        CaretColorOf { caret: self.caret.to_computed(cx), animation: self.animation.as_ref().map(|a| a.to_computed(cx)) }
    }
}

impl ToResolved for ComputedCaretColor {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match &self.caret {
            AutoOr::Auto => ComputedColor::CurrentColor.to_resolved(cx, dest),
            AutoOr::Color(c) => c.to_resolved(cx, dest),
        }
        if let Some(a @ AutoOr::Color(_)) = &self.animation {
            dest.push(' ');
            a.to_resolved(cx, dest);
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum OutlineOffset {
    Inset,
    Length(LengthPercentage),
}

impl Parse for OutlineOffset {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("inset")).is_ok() {
            return Ok(OutlineOffset::Inset);
        }
        match LengthPercentage::parse_with(input, Range::All, false) {
            Ok(l) => Ok(OutlineOffset::Length(l)),
            Err(_) => invalid(),
        }
    }
}

impl ToCss for OutlineOffset {
    fn to_css(&self, dest: &mut String) {
        match self {
            OutlineOffset::Inset => dest.push_str("inset"),
            OutlineOffset::Length(l) => l.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedOutlineOffset {
    Inset,
    Px(f32),
}

impl ToComputed for OutlineOffset {
    type Computed = ComputedOutlineOffset;
    fn to_computed(&self, cx: &Context) -> ComputedOutlineOffset {
        match self {
            OutlineOffset::Inset => ComputedOutlineOffset::Inset,
            OutlineOffset::Length(l) => {
                let px = super::finite(l.compute(cx, Range::All).resolve(0.0));
                ComputedOutlineOffset::Px(px.signum() * super::border::snap(px.abs(), cx.device.dppx))
            }
        }
    }
}

impl ToCss for ComputedOutlineOffset {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedOutlineOffset::Inset => dest.push_str("inset"),
            ComputedOutlineOffset::Px(v) => {
                write_number(dest, *v);
                dest.push_str("px");
            }
        }
    }
}

super::resolved_as_computed!(ComputedOutlineOffset);
