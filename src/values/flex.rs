use cssparser::Parser;

use super::calc::{Accept, ComputedLp};
use super::length::{ComputedSize, LengthPercentage, Range, Size};
use super::number::{IntegerOrCalc, NumberOrCalc};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_number};

#[derive(Clone, PartialEq, Debug)]
pub struct NonNegativeNumber(pub NumberOrCalc);

impl Parse for NonNegativeNumber {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let n = NumberOrCalc::parse_with(input, Accept::Number)?;
        if let NumberOrCalc::Value(v) = n
            && v < 0.0
        {
            return invalid();
        }
        Ok(NonNegativeNumber(n))
    }
}

impl ToCss for NonNegativeNumber {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedNumber(pub f32);

impl ToComputed for NonNegativeNumber {
    type Computed = ComputedNumber;
    fn to_computed(&self, cx: &Context) -> ComputedNumber {
        ComputedNumber(super::finite(self.0.compute(cx)).max(0.0))
    }
}

impl ToCss for ComputedNumber {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
    }
}

resolved_as_computed!(ComputedNumber);

#[derive(Clone, PartialEq, Debug)]
pub struct Integer(pub IntegerOrCalc);

impl Parse for Integer {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Integer(IntegerOrCalc::parse(input)?))
    }
}

impl ToCss for Integer {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ComputedInteger(pub i32);

impl ToComputed for Integer {
    type Computed = ComputedInteger;
    fn to_computed(&self, cx: &Context) -> ComputedInteger {
        ComputedInteger(self.0.compute(cx))
    }
}

impl ToCss for ComputedInteger {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&self.0.to_string());
    }
}

resolved_as_computed!(ComputedInteger);

#[derive(Clone, PartialEq, Debug)]
pub enum FlexBasisOf<S> {
    Content,
    Size(S),
}

pub type FlexBasis = FlexBasisOf<Size>;
pub type ComputedFlexBasis = FlexBasisOf<ComputedSize>;

impl Parse for FlexBasis {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("content")).is_ok() {
            return Ok(FlexBasisOf::Content);
        }
        if input.try_parse(|i| if i.expect_ident()?.starts_with("-webkit-") { Ok(()) } else { invalid() }).is_ok() {
            return invalid();
        }
        let keywords = super::calc_size::Keywords { auto: true, content: true };
        if let Ok(calc) = input.try_parse(|i| super::calc_size::parse(i, keywords)) {
            return Ok(FlexBasisOf::Size(Size(super::length::SizeOf::CalcSize(Box::new(calc)))));
        }
        Ok(FlexBasisOf::Size(Size::parse(input)?))
    }
}

impl<S: ToCss> ToCss for FlexBasisOf<S> {
    fn to_css(&self, dest: &mut String) {
        match self {
            FlexBasisOf::Content => dest.push_str("content"),
            FlexBasisOf::Size(s) => s.to_css(dest),
        }
    }
}

impl ToComputed for FlexBasis {
    type Computed = ComputedFlexBasis;
    fn to_computed(&self, cx: &Context) -> ComputedFlexBasis {
        match self {
            FlexBasisOf::Content => FlexBasisOf::Content,
            FlexBasisOf::Size(s) => FlexBasisOf::Size(s.to_computed(cx)),
        }
    }
}

resolved_as_computed!(ComputedFlexBasis);

#[derive(Clone, PartialEq, Debug)]
pub enum GapOf<L> {
    Normal,
    Lp(L),
}

pub type Gap = GapOf<LengthPercentage>;
pub type ComputedGap = GapOf<ComputedLp>;

impl Parse for Gap {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(GapOf::Normal);
        }
        Ok(GapOf::Lp(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl<L: ToCss> ToCss for GapOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            GapOf::Normal => dest.push_str("normal"),
            GapOf::Lp(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for Gap {
    type Computed = ComputedGap;
    fn to_computed(&self, cx: &Context) -> ComputedGap {
        match self {
            GapOf::Normal => GapOf::Normal,
            GapOf::Lp(l) => GapOf::Lp(l.compute(cx, Range::NonNegative)),
        }
    }
}

resolved_as_computed!(ComputedGap);

#[derive(Clone, PartialEq, Debug)]
pub struct AspectRatioOf<N> {
    pub auto: bool,
    pub ratio: Option<(N, N)>,
}

pub type AspectRatio = AspectRatioOf<NumberOrCalc>;
pub type ComputedAspectRatio = AspectRatioOf<f32>;

fn ratio(input: &mut Parser) -> PResult<(NumberOrCalc, NumberOrCalc)> {
    let number = |i: &mut Parser| -> PResult<NumberOrCalc> {
        let n = NumberOrCalc::parse_with(i, Accept::Number)?;
        if let NumberOrCalc::Value(v) = n
            && v < 0.0
        {
            return invalid();
        }
        Ok(n)
    };
    let a = number(input)?;
    let b = if input.try_parse(|i| i.expect_delim('/')).is_ok() { number(input)? } else { NumberOrCalc::Value(1.0) };
    Ok((a, b))
}

impl Parse for AspectRatio {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut auto = false;
        let mut value = None;
        for _ in 0..2 {
            if !auto && input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                auto = true;
                continue;
            }
            if value.is_none()
                && let Ok(r) = input.try_parse(ratio)
            {
                value = Some(r);
                continue;
            }
            break;
        }
        if !auto && value.is_none() {
            return invalid();
        }
        Ok(AspectRatioOf { auto, ratio: value })
    }
}

impl<N: ToCss> ToCss for AspectRatioOf<N> {
    fn to_css(&self, dest: &mut String) {
        if self.auto {
            dest.push_str("auto");
        }
        if let Some((a, b)) = &self.ratio {
            if self.auto {
                dest.push(' ');
            }
            a.to_css(dest);
            dest.push_str(" / ");
            b.to_css(dest);
        }
    }
}

impl ToCss for f32 {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, *self);
    }
}

impl ToComputed for AspectRatio {
    type Computed = ComputedAspectRatio;
    fn to_computed(&self, cx: &Context) -> ComputedAspectRatio {
        AspectRatioOf {
            auto: self.auto,
            ratio: self.ratio.as_ref().map(|(a, b)| (super::finite(a.compute(cx)).max(0.0), super::finite(b.compute(cx)).max(0.0))),
        }
    }
}

resolved_as_computed!(ComputedAspectRatio);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlexWrap {
    pub wrap: Option<bool>,
    pub balance: bool,
}

impl FlexWrap {
    pub const NOWRAP: FlexWrap = FlexWrap { wrap: None, balance: false };
}

impl Parse for FlexWrap {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("nowrap")).is_ok() {
            return Ok(FlexWrap::NOWRAP);
        }
        let mut value = FlexWrap::NOWRAP;
        loop {
            let word = input.try_parse(|i| {
                let word = i.expect_ident()?.to_ascii_lowercase();
                match word.as_str() {
                    "wrap" | "wrap-reverse" if value.wrap.is_none() => Ok(word),
                    "balance" if !value.balance => Ok(word),
                    _ => invalid(),
                }
            });
            match word.as_deref() {
                Ok("balance") => value.balance = true,
                Ok(other) => value.wrap = Some(other == "wrap-reverse"),
                Err(_) => break,
            }
        }
        if value.balance && value.wrap == Some(false) {
            value.wrap = None;
        }
        if value == FlexWrap::NOWRAP { invalid() } else { Ok(value) }
    }
}

impl ToCss for FlexWrap {
    fn to_css(&self, dest: &mut String) {
        let wrap = self.wrap.map(|reverse| if reverse { "wrap-reverse" } else { "wrap" });
        match (wrap, self.balance) {
            (None, false) => dest.push_str("nowrap"),
            (None, true) => dest.push_str("balance"),
            (Some(w), false) => dest.push_str(w),
            (Some(w), true) => {
                dest.push_str(w);
                dest.push_str(" balance");
            }
        }
    }
}

impl ToComputed for FlexWrap {
    type Computed = FlexWrap;
    fn to_computed(&self, _cx: &Context) -> FlexWrap {
        *self
    }
}
resolved_as_computed!(FlexWrap);
