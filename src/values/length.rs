use cssparser::{Parser, Token};

use super::calc::{Accept, Anchors, Calc, ComputedLp, LengthResolver, Unit, is_math_function, parse_math_function_anchored};
use super::calc_size::{self, CalcSize, Keywords};
use super::{Context, Leniency, PResult, Parse, ParseAnchored, ToComputed, ToCss, invalid, resolved_as_computed, write_number};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Range {
    All,
    NonNegative,
}

#[derive(Clone, PartialEq, Debug)]
pub enum LengthPercentage {
    Length(f32, Unit),
    Percentage(f32),
    Calc(Box<Calc>),
}

impl LengthPercentage {
    pub fn zero() -> Self {
        LengthPercentage::Length(0.0, Unit::Px)
    }

    pub fn parse_with(input: &mut Parser, range: Range, percent: bool) -> PResult<Self> {
        Self::parse_anchored(input, range, percent, Anchors::NONE)
    }

    pub fn parse_anchored(input: &mut Parser, range: Range, percent: bool, anchors: Anchors) -> PResult<Self> {
        let token = input.next()?.clone();
        let ok = |v: f32| range == Range::All || v >= 0.0;
        match token {
            Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
                Some(u) if u.base() == Some(super::calc::Base::Length) && ok(value) => Ok(LengthPercentage::Length(value, u)),
                _ => invalid(),
            },
            Token::Percentage { unit_value, .. } if percent && ok(unit_value) => Ok(LengthPercentage::Percentage(unit_value * 100.0)),
            Token::Number { value: 0.0, .. } => Ok(LengthPercentage::Length(0.0, Unit::Px)),
            Token::Number { value, .. } if ok(value) && matches!(Leniency::current(), Leniency::SvgNumbers | Leniency::QuirkyLengths) => {
                Ok(LengthPercentage::Length(value, Unit::Px))
            }
            Token::Function(ref name) if is_math_function(name) || anchors.allows(name) => {
                let name = name.to_string();
                let accept = if percent { Accept::LengthPercentage } else { Accept::Length };
                Ok(LengthPercentage::Calc(Box::new(parse_math_function_anchored(input, &name, accept, anchors)?)))
            }
            _ => invalid(),
        }
    }

    pub fn anchor_unresolvable(&self, cx: &Context) -> bool {
        matches!(self, LengthPercentage::Calc(c) if c.anchor_unresolvable(cx))
    }

    pub fn compute(&self, cx: &Context, range: Range) -> ComputedLp {
        let computed = match self {
            LengthPercentage::Length(v, u) => ComputedLp::Px(super::finite(LengthResolver { cx }.length(*v, *u).unwrap_or(0.0))),
            LengthPercentage::Percentage(p) => ComputedLp::Percent(*p),
            LengthPercentage::Calc(c) => ComputedLp::from_node(c.compute(cx)),
        };
        computed.saturated(cx.device.dppx).within(range)
    }
}

impl Parse for LengthPercentage {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Self::parse_with(input, Range::All, true)
    }
}

impl ToCss for LengthPercentage {
    fn to_css(&self, dest: &mut String) {
        match self {
            LengthPercentage::Length(v, u) => {
                write_number(dest, *v);
                dest.push_str(u.name());
            }
            LengthPercentage::Percentage(p) => {
                write_number(dest, *p);
                dest.push('%');
            }
            LengthPercentage::Calc(c) => c.to_css(dest),
        }
    }
}

resolved_as_computed!(ComputedLp);

#[derive(Clone, PartialEq, Debug)]
pub enum Margin {
    Auto,
    Lp(LengthPercentage),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedMargin {
    Auto,
    Lp(ComputedLp),
}

impl Parse for Margin {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Self::parse_anchored(input, Anchors::NONE)
    }
}

impl ParseAnchored for Margin {
    fn parse_anchored(input: &mut Parser, anchors: Anchors) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(Margin::Auto);
        }
        Ok(Margin::Lp(LengthPercentage::parse_anchored(input, Range::All, true, anchors)?))
    }

    fn anchor_unresolvable(&self, cx: &Context) -> bool {
        matches!(self, Margin::Lp(lp) if lp.anchor_unresolvable(cx))
    }
}

impl ToCss for Margin {
    fn to_css(&self, dest: &mut String) {
        match self {
            Margin::Auto => dest.push_str("auto"),
            Margin::Lp(lp) => lp.to_css(dest),
        }
    }
}

impl ToComputed for Margin {
    type Computed = ComputedMargin;
    fn to_computed(&self, cx: &Context) -> ComputedMargin {
        match self {
            Margin::Auto => ComputedMargin::Auto,
            Margin::Lp(lp) => ComputedMargin::Lp(lp.compute(cx, Range::All)),
        }
    }
}

impl ToCss for ComputedMargin {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedMargin::Auto => dest.push_str("auto"),
            ComputedMargin::Lp(lp) => lp.to_css(dest),
        }
    }
}

resolved_as_computed!(ComputedMargin);

#[derive(Clone, PartialEq, Debug)]
pub enum SizeOf<L> {
    Auto,
    None,
    Lp(L),
    MinContent,
    MaxContent,
    FitContent,
    FitContentFn(L),
    Stretch,
    CalcSize(Box<CalcSize>),
}

pub type ComputedSize = SizeOf<ComputedLp>;

fn parse_size(input: &mut Parser, empty: &str, anchors: Anchors) -> PResult<SizeOf<LengthPercentage>> {
    if let Ok(calc) = input.try_parse(|i| calc_size::parse(i, Keywords { auto: empty == "auto", content: false })) {
        return Ok(SizeOf::CalcSize(Box::new(calc)));
    }
    if let Ok(lp) = input.try_parse(|i| LengthPercentage::parse_anchored(i, Range::NonNegative, true, anchors)) {
        return Ok(SizeOf::Lp(lp));
    }
    let token = input.next()?.clone();
    match token {
        Token::Ident(ref ident) => Ok(match ident.to_ascii_lowercase().as_str() {
            word if word == empty && empty == "auto" => SizeOf::Auto,
            word if word == empty && empty == "none" => SizeOf::None,
            "min-content" | "-webkit-min-content" => SizeOf::MinContent,
            "max-content" | "-webkit-max-content" => SizeOf::MaxContent,
            "fit-content" | "-webkit-fit-content" => SizeOf::FitContent,
            "stretch" | "-webkit-fill-available" => SizeOf::Stretch,
            _ => return invalid(),
        }),
        Token::Function(ref name) if name.eq_ignore_ascii_case("fit-content") => {
            let _lengths = (Leniency::current() == Leniency::QuirkyLengths).then(|| Leniency::None.enter());
            input.parse_nested_block(|i| Ok(SizeOf::FitContentFn(LengthPercentage::parse_anchored(i, Range::NonNegative, true, anchors)?)))
        }
        _ => invalid(),
    }
}

impl<L: ToCss> ToCss for SizeOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            SizeOf::Auto => dest.push_str("auto"),
            SizeOf::None => dest.push_str("none"),
            SizeOf::Lp(lp) => lp.to_css(dest),
            SizeOf::MinContent => dest.push_str("min-content"),
            SizeOf::MaxContent => dest.push_str("max-content"),
            SizeOf::FitContent => dest.push_str("fit-content"),
            SizeOf::FitContentFn(lp) => {
                dest.push_str("fit-content(");
                lp.to_css(dest);
                dest.push(')');
            }
            SizeOf::Stretch => dest.push_str("stretch"),
            SizeOf::CalcSize(calc) => calc.to_css(dest),
        }
    }
}

fn compute_size(size: &SizeOf<LengthPercentage>, cx: &Context) -> ComputedSize {
    match size {
        SizeOf::Auto => SizeOf::Auto,
        SizeOf::None => SizeOf::None,
        SizeOf::Lp(lp) => SizeOf::Lp(lp.compute(cx, Range::NonNegative)),
        SizeOf::MinContent => SizeOf::MinContent,
        SizeOf::MaxContent => SizeOf::MaxContent,
        SizeOf::FitContent => SizeOf::FitContent,
        SizeOf::FitContentFn(lp) => SizeOf::FitContentFn(lp.compute(cx, Range::NonNegative)),
        SizeOf::Stretch => SizeOf::Stretch,
        SizeOf::CalcSize(calc) => SizeOf::CalcSize(Box::new(calc.compute(cx))),
    }
}

resolved_as_computed!(ComputedSize);

macro_rules! size_type {
    ($name:ident, $empty:literal) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct $name(pub SizeOf<LengthPercentage>);

        impl Parse for $name {
            fn parse(input: &mut Parser) -> PResult<Self> {
                Ok($name(parse_size(input, $empty, Anchors::NONE)?))
            }
        }

        impl ParseAnchored for $name {
            fn parse_anchored(input: &mut Parser, anchors: Anchors) -> PResult<Self> {
                Ok($name(parse_size(input, $empty, anchors)?))
            }

            fn anchor_unresolvable(&self, cx: &Context) -> bool {
                match &self.0 {
                    SizeOf::Lp(lp) | SizeOf::FitContentFn(lp) => lp.anchor_unresolvable(cx),
                    _ => false,
                }
            }
        }

        impl ToCss for $name {
            fn to_css(&self, dest: &mut String) {
                self.0.to_css(dest);
            }
        }

        impl ToComputed for $name {
            type Computed = ComputedSize;
            fn to_computed(&self, cx: &Context) -> ComputedSize {
                compute_size(&self.0, cx)
            }
        }
    };
}

size_type!(Size, "auto");
size_type!(MaxSize, "none");

#[derive(Clone, PartialEq, Debug)]
pub struct Padding(pub LengthPercentage);

impl Parse for Padding {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Padding(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl ToCss for Padding {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for Padding {
    type Computed = ComputedLp;
    fn to_computed(&self, cx: &Context) -> ComputedLp {
        self.0.compute(cx, Range::NonNegative)
    }
}

pub type Inset = Margin;
