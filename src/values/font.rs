use cssparser::{Parser, Token};

use super::calc::{Accept, ComputedLp, is_math_function, parse_math_function};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, invalid, resolved_as_computed, write_number};

pub const MEDIUM: f32 = 16.0;
const LARGER: f32 = 1.2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AbsoluteSize {
    XxSmall,
    XSmall,
    Small,
    Medium,
    Large,
    XLarge,
    XxLarge,
    XxxLarge,
}

impl AbsoluteSize {
    const ALL: [(AbsoluteSize, &'static str, f32); 8] = [
        (AbsoluteSize::XxSmall, "xx-small", 3.0 / 5.0),
        (AbsoluteSize::XSmall, "x-small", 3.0 / 4.0),
        (AbsoluteSize::Small, "small", 8.0 / 9.0),
        (AbsoluteSize::Medium, "medium", 1.0),
        (AbsoluteSize::Large, "large", 6.0 / 5.0),
        (AbsoluteSize::XLarge, "x-large", 3.0 / 2.0),
        (AbsoluteSize::XxLarge, "xx-large", 2.0),
        (AbsoluteSize::XxxLarge, "xxx-large", 3.0),
    ];

    fn from_ident(ident: &str) -> Option<AbsoluteSize> {
        AbsoluteSize::ALL.iter().find(|(_, n, _)| ident.eq_ignore_ascii_case(n)).map(|(s, _, _)| *s)
    }

    fn entry(self) -> (&'static str, f32) {
        AbsoluteSize::ALL.iter().find(|(s, _, _)| *s == self).map_or(("medium", 1.0), |(_, n, f)| (*n, *f))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontSize {
    Absolute(AbsoluteSize),
    Larger,
    Smaller,
    Math,
    Lp(LengthPercentage),
}

impl Parse for FontSize {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(lp) = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)) {
            return Ok(FontSize::Lp(lp));
        }
        let ident = input.expect_ident()?.clone();
        if let Some(abs) = AbsoluteSize::from_ident(&ident) {
            return Ok(FontSize::Absolute(abs));
        }
        Ok(match ident.to_ascii_lowercase().as_str() {
            "larger" => FontSize::Larger,
            "smaller" => FontSize::Smaller,
            "math" => FontSize::Math,
            _ => return invalid(),
        })
    }
}

impl ToCss for FontSize {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontSize::Absolute(a) => dest.push_str(a.entry().0),
            FontSize::Larger => dest.push_str("larger"),
            FontSize::Smaller => dest.push_str("smaller"),
            FontSize::Math => dest.push_str("math"),
            FontSize::Lp(lp) => lp.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedFontSize(pub f32);

impl ToComputed for FontSize {
    type Computed = ComputedFontSize;
    fn to_computed(&self, cx: &Context) -> ComputedFontSize {
        let parent = cx.parent_font_size;
        let px = match self {
            FontSize::Absolute(a) => MEDIUM * a.entry().1,
            FontSize::Larger => parent * LARGER,
            FontSize::Smaller => parent / LARGER,
            FontSize::Math => parent,
            FontSize::Lp(lp) => {
                cx.note(super::Uses::FONT);
                lp.compute(cx, Range::NonNegative).resolve(parent)
            }
        };
        ComputedFontSize(super::finite(px).max(0.0))
    }
}

impl ToCss for ComputedFontSize {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push_str("px");
    }
}

resolved_as_computed!(ComputedFontSize);

#[derive(Clone, PartialEq, Debug)]
pub enum LineHeight {
    Normal,
    Number(NumberOrCalc),
    Lp(LengthPercentage),
}

impl Parse for LineHeight {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(LineHeight::Normal);
        }
        let start = input.state();
        if let Ok(Token::Number { value, .. }) = input.next().cloned() {
            if value < 0.0 {
                return invalid();
            }
            return Ok(LineHeight::Number(NumberOrCalc::Value(value)));
        }
        input.reset(&start);
        if let Ok(Token::Function(name)) = input.next().cloned()
            && is_math_function(&name)
            && let Ok(calc) = input.try_parse(|i| parse_math_function(i, &name, Accept::Number))
        {
            return Ok(LineHeight::Number(NumberOrCalc::Calc(Box::new(calc))));
        }
        input.reset(&start);
        Ok(LineHeight::Lp(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl ToCss for LineHeight {
    fn to_css(&self, dest: &mut String) {
        match self {
            LineHeight::Normal => dest.push_str("normal"),
            LineHeight::Number(n) => n.to_css(dest),
            LineHeight::Lp(lp) => lp.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedLineHeight {
    Normal,
    Number(f32),
    Length(f32),
}

pub const NORMAL_LINE_HEIGHT: f32 = 1.2;

impl ComputedLineHeight {
    pub fn px(self, font_size: f32) -> f32 {
        match self {
            ComputedLineHeight::Normal => font_size * NORMAL_LINE_HEIGHT,
            ComputedLineHeight::Number(n) => font_size * n,
            ComputedLineHeight::Length(l) => l,
        }
    }
}

impl ToComputed for LineHeight {
    type Computed = ComputedLineHeight;
    fn to_computed(&self, cx: &Context) -> ComputedLineHeight {
        match self {
            LineHeight::Normal => ComputedLineHeight::Normal,
            LineHeight::Number(n) => ComputedLineHeight::Number(super::finite(n.compute(cx)).max(0.0)),
            LineHeight::Lp(lp) => {
                let v = match lp.compute(cx, Range::NonNegative) {
                    ComputedLp::Px(v) => v,
                    other => {
                        cx.note(super::Uses::FONT);
                        other.resolve(cx.font_size)
                    }
                };
                ComputedLineHeight::Length(super::finite(v).max(0.0))
            }
        }
    }
}

impl ToCss for ComputedLineHeight {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedLineHeight::Normal => dest.push_str("normal"),
            ComputedLineHeight::Number(n) => write_number(dest, *n),
            ComputedLineHeight::Length(l) => {
                write_number(dest, *l);
                dest.push_str("px");
            }
        }
    }
}

impl ToResolved for ComputedLineHeight {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match self {
            ComputedLineHeight::Normal => dest.push_str("normal"),
            other => {
                write_number(dest, other.px(cx.font_size));
                dest.push_str("px");
            }
        }
    }
}
