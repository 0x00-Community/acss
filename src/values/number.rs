use cssparser::{Parser, Token};

use super::calc::{Accept, Calc, is_math_function, parse_math_function};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_number};

#[derive(Clone, PartialEq, Debug)]
pub enum NumberOrCalc {
    Value(f32),
    Calc(Box<Calc>),
}

impl NumberOrCalc {
    pub fn parse_with(input: &mut Parser, accept: Accept) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Number { value, .. } => Ok(NumberOrCalc::Value(value)),
            Token::Percentage { unit_value, .. } if accept == Accept::NumberOrPercentage => Ok(NumberOrCalc::Value(unit_value)),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(NumberOrCalc::Calc(Box::new(parse_math_function(input, &name, accept)?)))
            }
            _ => invalid(),
        }
    }

    pub fn compute(&self, cx: &Context) -> f32 {
        match self {
            NumberOrCalc::Value(v) => *v,
            NumberOrCalc::Calc(c) => c.compute_number(cx),
        }
    }
}

impl ToCss for NumberOrCalc {
    fn to_css(&self, dest: &mut String) {
        match self {
            NumberOrCalc::Value(v) => write_number(dest, *v),
            NumberOrCalc::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Opacity(pub NumberOrCalc);

impl Parse for Opacity {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Opacity(NumberOrCalc::parse_with(input, Accept::NumberOrPercentage)?))
    }
}

impl ToCss for Opacity {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedOpacity(pub f32);

impl ToComputed for Opacity {
    type Computed = ComputedOpacity;
    fn to_computed(&self, cx: &Context) -> ComputedOpacity {
        ComputedOpacity(super::finite(self.0.compute(cx)).clamp(0.0, 1.0))
    }
}

impl ToCss for ComputedOpacity {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
    }
}

resolved_as_computed!(ComputedOpacity);

#[derive(Clone, PartialEq, Debug)]
pub enum IntegerOrCalc {
    Value(i32),
    Calc(Box<Calc>),
}

impl IntegerOrCalc {
    pub fn compute(&self, cx: &Context) -> i32 {
        match self {
            IntegerOrCalc::Value(v) => *v,
            IntegerOrCalc::Calc(c) => round_to_i32(c.compute_number(cx)),
        }
    }
}

pub fn round_to_i32(v: f32) -> i32 {
    if v.is_nan() {
        return 0;
    }
    let r = (v + 0.5).floor();
    if r >= i32::MAX as f32 {
        i32::MAX
    } else if r <= i32::MIN as f32 {
        i32::MIN
    } else {
        r as i32
    }
}

impl Parse for IntegerOrCalc {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Number { int_value: Some(v), .. } => Ok(IntegerOrCalc::Value(v)),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(IntegerOrCalc::Calc(Box::new(parse_math_function(input, &name, Accept::Integer)?)))
            }
            _ => invalid(),
        }
    }
}

impl ToCss for IntegerOrCalc {
    fn to_css(&self, dest: &mut String) {
        match self {
            IntegerOrCalc::Value(v) => dest.push_str(&v.to_string()),
            IntegerOrCalc::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ZIndex {
    Auto,
    Integer(IntegerOrCalc),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComputedZIndex {
    Auto,
    Integer(i32),
}

impl Parse for ZIndex {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(ZIndex::Auto);
        }
        Ok(ZIndex::Integer(IntegerOrCalc::parse(input)?))
    }
}

impl ToCss for ZIndex {
    fn to_css(&self, dest: &mut String) {
        match self {
            ZIndex::Auto => dest.push_str("auto"),
            ZIndex::Integer(i) => i.to_css(dest),
        }
    }
}

impl ToComputed for ZIndex {
    type Computed = ComputedZIndex;
    fn to_computed(&self, cx: &Context) -> ComputedZIndex {
        match self {
            ZIndex::Auto => ComputedZIndex::Auto,
            ZIndex::Integer(i) => ComputedZIndex::Integer(i.compute(cx)),
        }
    }
}

impl ToCss for ComputedZIndex {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedZIndex::Auto => dest.push_str("auto"),
            ComputedZIndex::Integer(i) => dest.push_str(&i.to_string()),
        }
    }
}

resolved_as_computed!(ComputedZIndex);
