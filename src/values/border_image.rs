use cssparser::Parser;

use super::calc::{Accept, ComputedLp};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed};
use crate::properties::decoration::{compress, four};

fn number(input: &mut Parser) -> PResult<NumberOrCalc> {
    match NumberOrCalc::parse_with(input, Accept::Number)? {
        NumberOrCalc::Value(v) if v < 0.0 => invalid(),
        n => Ok(n),
    }
}

fn up_to_four<T: Clone>(input: &mut Parser, mut item: impl FnMut(&mut Parser) -> PResult<T>) -> PResult<[T; 4]> {
    let mut items = Vec::new();
    while items.len() < 4 {
        match input.try_parse(&mut item) {
            Ok(v) => items.push(v),
            Err(_) => break,
        }
    }
    four(&items).ok_or_else(|| cssparser::ParseError::custom(()))
}

fn write_four<T: ToCss>(dest: &mut String, sides: &[T; 4]) {
    let [t, r, b, l] = sides.each_ref().map(|s| s.css());
    dest.push_str(&compress([&t, &r, &b, &l]));
}

#[derive(Clone, PartialEq, Debug)]
pub enum SideOf<N, L> {
    Auto,
    Number(N),
    Length(L),
}

impl<N: ToCss, L: ToCss> ToCss for SideOf<N, L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            SideOf::Auto => dest.push_str("auto"),
            SideOf::Number(n) => n.to_css(dest),
            SideOf::Length(l) => l.to_css(dest),
        }
    }
}

type Side = SideOf<NumberOrCalc, LengthPercentage>;
type ComputedSide = SideOf<f32, ComputedLp>;

fn computed_side(side: &Side, cx: &Context) -> ComputedSide {
    match side {
        SideOf::Auto => SideOf::Auto,
        SideOf::Number(n) => SideOf::Number(finite(n.compute(cx)).max(0.0)),
        SideOf::Length(l) => SideOf::Length(l.compute(cx, Range::NonNegative)),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct SliceOf<S> {
    pub sides: [S; 4],
    pub fill: bool,
}

pub type BorderImageSlice = SliceOf<Side>;
pub type ComputedBorderImageSlice = SliceOf<ComputedSide>;

impl Parse for BorderImageSlice {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut fill = input.try_parse(|i| i.expect_ident_matching("fill")).is_ok();
        let sides = up_to_four(input, |i| {
            if let Ok(n) = i.try_parse(number) {
                return Ok(SideOf::Number(n));
            }
            Ok(SideOf::Length(super::text::percentage(i)?))
        })?;
        if !fill {
            fill = input.try_parse(|i| i.expect_ident_matching("fill")).is_ok();
        }
        Ok(SliceOf { sides, fill })
    }
}

impl<S: ToCss> ToCss for SliceOf<S> {
    fn to_css(&self, dest: &mut String) {
        write_four(dest, &self.sides);
        if self.fill {
            dest.push_str(" fill");
        }
    }
}

impl ToComputed for BorderImageSlice {
    type Computed = ComputedBorderImageSlice;
    fn to_computed(&self, cx: &Context) -> ComputedBorderImageSlice {
        SliceOf { sides: self.sides.each_ref().map(|s| computed_side(s, cx)), fill: self.fill }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct FourOf<S>(pub [S; 4]);

impl<S: ToCss> ToCss for FourOf<S> {
    fn to_css(&self, dest: &mut String) {
        write_four(dest, &self.0);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct BorderImageWidth(pub FourOf<Side>);
#[derive(Clone, PartialEq, Debug)]
pub struct BorderImageOutset(pub FourOf<Side>);
pub type ComputedBorderImageSides = FourOf<ComputedSide>;

impl Parse for BorderImageWidth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let sides = up_to_four(input, |i| {
            if i.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                return Ok(SideOf::Auto);
            }
            if let Ok(n) = i.try_parse(number) {
                return Ok(SideOf::Number(n));
            }
            Ok(SideOf::Length(LengthPercentage::parse_with(i, Range::NonNegative, true)?))
        })?;
        Ok(BorderImageWidth(FourOf(sides)))
    }
}

impl Parse for BorderImageOutset {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let sides = up_to_four(input, |i| {
            if let Ok(n) = i.try_parse(number) {
                return Ok(SideOf::Number(n));
            }
            Ok(SideOf::Length(LengthPercentage::parse_with(i, Range::NonNegative, false)?))
        })?;
        Ok(BorderImageOutset(FourOf(sides)))
    }
}

impl ToCss for BorderImageWidth {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToCss for BorderImageOutset {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for BorderImageWidth {
    type Computed = ComputedBorderImageSides;
    fn to_computed(&self, cx: &Context) -> ComputedBorderImageSides {
        FourOf(self.0.0.each_ref().map(|s| computed_side(s, cx)))
    }
}

impl ToComputed for BorderImageOutset {
    type Computed = ComputedBorderImageSides;
    fn to_computed(&self, cx: &Context) -> ComputedBorderImageSides {
        FourOf(self.0.0.each_ref().map(|s| computed_side(s, cx)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BorderImageRepeat(pub &'static str, pub &'static str);

impl Parse for BorderImageRepeat {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let keyword = |i: &mut Parser| -> PResult<&'static str> {
            let word = i.expect_ident()?.to_ascii_lowercase();
            ["stretch", "repeat", "round", "space"].into_iter().find(|k| *k == word).ok_or_else(|| cssparser::ParseError::custom(()))
        };
        let horizontal = keyword(input)?;
        let vertical = input.try_parse(keyword).unwrap_or(horizontal);
        Ok(BorderImageRepeat(horizontal, vertical))
    }
}

impl ToCss for BorderImageRepeat {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(self.0);
        if self.1 != self.0 {
            dest.push(' ');
            dest.push_str(self.1);
        }
    }
}

impl ToComputed for BorderImageRepeat {
    type Computed = BorderImageRepeat;
    fn to_computed(&self, _cx: &Context) -> BorderImageRepeat {
        *self
    }
}

resolved_as_computed!(ComputedBorderImageSlice, ComputedBorderImageSides, BorderImageRepeat);
