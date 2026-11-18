use cssparser::Parser;

use super::calc::ComputedLp;
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};

const LINES: [&str; 4] = ["underline", "overline", "line-through", "blink"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecorationLine {
    Lines(u8),
    SpellingError,
    GrammarError,
}

impl Parse for DecorationLine {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.to_ascii_lowercase();
        match first.as_str() {
            "none" => return Ok(DecorationLine::Lines(0)),
            "spelling-error" => return Ok(DecorationLine::SpellingError),
            "grammar-error" => return Ok(DecorationLine::GrammarError),
            _ => {}
        }
        let bit = |word: &str| LINES.iter().position(|l| *l == word).map(|i| 1u8 << i);
        let Some(mut bits) = bit(&first) else { return invalid() };
        while let Ok(more) = input.try_parse(|i| -> PResult<u8> {
            let word = i.expect_ident()?.to_ascii_lowercase();
            match bit(&word) {
                Some(b) if bits & b == 0 => Ok(b),
                _ => invalid(),
            }
        }) {
            bits |= more;
        }
        Ok(DecorationLine::Lines(bits))
    }
}

impl ToCss for DecorationLine {
    fn to_css(&self, dest: &mut String) {
        match self {
            DecorationLine::Lines(0) => dest.push_str("none"),
            DecorationLine::Lines(bits) => {
                let words: Vec<&str> = LINES.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0).map(|(_, w)| *w).collect();
                dest.push_str(&words.join(" "));
            }
            DecorationLine::SpellingError => dest.push_str("spelling-error"),
            DecorationLine::GrammarError => dest.push_str("grammar-error"),
        }
    }
}

impl ToComputed for DecorationLine {
    type Computed = DecorationLine;
    fn to_computed(&self, _cx: &Context) -> DecorationLine {
        *self
    }
}

resolved_as_computed!(DecorationLine);

#[derive(Clone, PartialEq, Debug)]
pub enum ThicknessOf<L> {
    Auto,
    FromFont,
    Length(L),
}

pub type Thickness = ThicknessOf<LengthPercentage>;
pub type ComputedThickness = ThicknessOf<ComputedLp>;

impl Parse for Thickness {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(ThicknessOf::Auto);
        }
        if input.try_parse(|i| i.expect_ident_matching("from-font")).is_ok() {
            return Ok(ThicknessOf::FromFont);
        }
        Ok(ThicknessOf::Length(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl<L: ToCss> ToCss for ThicknessOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ThicknessOf::Auto => dest.push_str("auto"),
            ThicknessOf::FromFont => dest.push_str("from-font"),
            ThicknessOf::Length(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for Thickness {
    type Computed = ComputedThickness;
    fn to_computed(&self, cx: &Context) -> ComputedThickness {
        match self {
            ThicknessOf::Auto => ThicknessOf::Auto,
            ThicknessOf::FromFont => ThicknessOf::FromFont,
            ThicknessOf::Length(l) => ThicknessOf::Length(l.compute(cx, Range::All)),
        }
    }
}

resolved_as_computed!(ComputedThickness);

#[derive(Clone, PartialEq, Debug)]
pub struct CornerOf<L> {
    pub horizontal: L,
    pub vertical: L,
}

pub type Corner = CornerOf<LengthPercentage>;
pub type ComputedCorner = CornerOf<ComputedLp>;

impl Parse for Corner {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let horizontal = LengthPercentage::parse_with(input, Range::NonNegative, true)?;
        let vertical = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)).unwrap_or_else(|_| horizontal.clone());
        Ok(CornerOf { horizontal, vertical })
    }
}

impl<L: ToCss + PartialEq> ToCss for CornerOf<L> {
    fn to_css(&self, dest: &mut String) {
        self.horizontal.to_css(dest);
        if self.vertical != self.horizontal {
            dest.push(' ');
            self.vertical.to_css(dest);
        }
    }
}

impl ToComputed for Corner {
    type Computed = ComputedCorner;
    fn to_computed(&self, cx: &Context) -> ComputedCorner {
        CornerOf { horizontal: self.horizontal.compute(cx, Range::NonNegative), vertical: self.vertical.compute(cx, Range::NonNegative) }
    }
}

resolved_as_computed!(ComputedCorner);

const CORNER_SHAPES: &[(&str, f32)] =
    &[("round", 1.0), ("scoop", -1.0), ("bevel", 0.0), ("notch", f32::NEG_INFINITY), ("square", f32::INFINITY), ("squircle", 2.0)];

#[derive(Clone, PartialEq, Debug)]
pub enum CornerShape {
    Keyword(&'static str),
    Superellipse(SuperellipseParameter),
}

#[derive(Clone, PartialEq, Debug)]
pub enum SuperellipseParameter {
    Infinity(bool),
    Number(super::number::NumberOrCalc),
}

impl Parse for CornerShape {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(word) = input.try_parse(|i| {
            let ident = i.expect_ident()?.to_ascii_lowercase();
            match CORNER_SHAPES.iter().find(|(k, _)| *k == ident) {
                Some((k, _)) => Ok(*k),
                None => invalid(),
            }
        }) {
            return Ok(CornerShape::Keyword(word));
        }
        input.expect_function_matching("superellipse")?;
        input.parse_nested_block(|i| {
            let parameter = match i.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
                Ok(word) if word == "infinity" => SuperellipseParameter::Infinity(false),
                Ok(word) if word == "-infinity" => SuperellipseParameter::Infinity(true),
                Ok(_) => return invalid(),
                Err(_) => SuperellipseParameter::Number(super::number::NumberOrCalc::parse_with(i, super::calc::Accept::Number)?),
            };
            i.expect_exhausted()?;
            Ok(CornerShape::Superellipse(parameter))
        })
    }
}

impl ToCss for CornerShape {
    fn to_css(&self, dest: &mut String) {
        match self {
            CornerShape::Keyword(k) => dest.push_str(k),
            CornerShape::Superellipse(p) => {
                dest.push_str("superellipse(");
                match p {
                    SuperellipseParameter::Infinity(negative) => dest.push_str(if *negative { "-infinity" } else { "infinity" }),
                    SuperellipseParameter::Number(n) => n.to_css(dest),
                }
                dest.push(')');
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedCornerShape(pub f32);

impl ToComputed for CornerShape {
    type Computed = ComputedCornerShape;
    fn to_computed(&self, cx: &Context) -> ComputedCornerShape {
        let value = match self {
            CornerShape::Keyword(k) => CORNER_SHAPES.iter().find(|(w, _)| w == k).map_or(1.0, |(_, v)| *v),
            CornerShape::Superellipse(SuperellipseParameter::Infinity(negative)) => {
                if *negative {
                    f32::NEG_INFINITY
                } else {
                    f32::INFINITY
                }
            }
            CornerShape::Superellipse(SuperellipseParameter::Number(n)) => n.compute(cx),
        };
        ComputedCornerShape(if value.is_nan() { 0.0 } else { value })
    }
}

impl ToCss for ComputedCornerShape {
    fn to_css(&self, dest: &mut String) {
        dest.push_str("superellipse(");
        if self.0 == f32::INFINITY {
            dest.push_str("infinity");
        } else if self.0 == f32::NEG_INFINITY {
            dest.push_str("-infinity");
        } else {
            super::write_number(dest, self.0);
        }
        dest.push(')');
    }
}

resolved_as_computed!(ComputedCornerShape);
