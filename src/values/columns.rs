use cssparser::Parser;

use super::flex::ComputedInteger;
use super::length::{LengthPercentage, Range};
use super::number::IntegerOrCalc;
use super::scroll::{AutoOrOf, Px};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};

#[derive(Clone, PartialEq, Debug)]
pub struct PositiveInteger(pub IntegerOrCalc);

impl Parse for PositiveInteger {
    fn parse(input: &mut Parser) -> PResult<Self> {
        match IntegerOrCalc::parse(input)? {
            IntegerOrCalc::Value(v) if v < 1 => invalid(),
            value => Ok(PositiveInteger(value)),
        }
    }
}

impl ToCss for PositiveInteger {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for PositiveInteger {
    type Computed = ComputedInteger;
    fn to_computed(&self, cx: &Context) -> ComputedInteger {
        ComputedInteger(self.0.compute(cx).max(1))
    }
}

pub type ColumnCount = AutoOrOf<PositiveInteger>;
pub type ComputedColumnCount = AutoOrOf<ComputedInteger>;

impl Parse for ColumnCount {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(AutoOrOf::Auto);
        }
        Ok(AutoOrOf::Value(PositiveInteger::parse(input)?))
    }
}

impl ToComputed for ColumnCount {
    type Computed = ComputedColumnCount;
    fn to_computed(&self, cx: &Context) -> ComputedColumnCount {
        match self {
            AutoOrOf::Auto => AutoOrOf::Auto,
            AutoOrOf::Value(v) => AutoOrOf::Value(v.to_computed(cx)),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct NonNegativeLength(pub LengthPercentage);

impl Parse for NonNegativeLength {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(NonNegativeLength(LengthPercentage::parse_with(input, Range::NonNegative, false)?))
    }
}

impl ToCss for NonNegativeLength {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for NonNegativeLength {
    type Computed = Px;
    fn to_computed(&self, cx: &Context) -> Px {
        Px(self.0.compute(cx, Range::NonNegative).resolve(0.0))
    }
}

pub type ColumnWidth = AutoOrOf<NonNegativeLength>;
pub type ComputedColumnWidth = AutoOrOf<Px>;

impl Parse for ColumnWidth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(AutoOrOf::Auto);
        }
        Ok(AutoOrOf::Value(NonNegativeLength::parse(input)?))
    }
}

impl ToComputed for ColumnWidth {
    type Computed = ComputedColumnWidth;
    fn to_computed(&self, cx: &Context) -> ComputedColumnWidth {
        match self {
            AutoOrOf::Auto => AutoOrOf::Auto,
            AutoOrOf::Value(v) => AutoOrOf::Value(v.to_computed(cx)),
        }
    }
}

resolved_as_computed!(ComputedColumnCount, ComputedColumnWidth);
