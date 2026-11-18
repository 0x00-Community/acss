use cssparser::{Parser, Token};

use super::calc::ComputedLp;
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_string};

#[derive(Clone, PartialEq, Debug)]
pub enum SpacingOf<L> {
    Normal,
    Lp(L),
}

pub type Spacing = SpacingOf<LengthPercentage>;
pub type ComputedSpacing = SpacingOf<ComputedLp>;

impl Parse for Spacing {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(SpacingOf::Normal);
        }
        Ok(SpacingOf::Lp(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl<L: ToCss> ToCss for SpacingOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            SpacingOf::Normal => dest.push_str("normal"),
            SpacingOf::Lp(l) => l.to_css(dest),
        }
    }
}

resolved_as_computed!(ComputedSpacing);

macro_rules! spacing_type {
    ($name:ident, $zero_is_normal:expr) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct $name(pub Spacing);

        impl Parse for $name {
            fn parse(input: &mut Parser) -> PResult<Self> {
                Ok($name(Spacing::parse(input)?))
            }
        }

        impl ToCss for $name {
            fn to_css(&self, dest: &mut String) {
                self.0.to_css(dest);
            }
        }

        impl ToComputed for $name {
            type Computed = ComputedSpacing;
            fn to_computed(&self, cx: &Context) -> ComputedSpacing {
                let computed = match &self.0 {
                    SpacingOf::Normal => SpacingOf::Normal,
                    SpacingOf::Lp(l) => SpacingOf::Lp(l.compute(cx, Range::All)),
                };
                match computed {
                    SpacingOf::Lp(ComputedLp::Px(v)) if v == 0.0 && $zero_is_normal => SpacingOf::Normal,
                    SpacingOf::Normal if !$zero_is_normal => SpacingOf::Lp(ComputedLp::Px(0.0)),
                    other => other,
                }
            }
        }
    };
}

spacing_type!(LetterSpacing, true);
spacing_type!(WordSpacing, false);

#[derive(Clone, PartialEq, Debug)]
pub struct TextIndentOf<L> {
    pub length: L,
    pub hanging: bool,
    pub each_line: bool,
}

pub type TextIndent = TextIndentOf<LengthPercentage>;
pub type ComputedTextIndent = TextIndentOf<ComputedLp>;

impl Parse for TextIndent {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut length = None;
        let (mut hanging, mut each_line) = (false, false);
        for _ in 0..3 {
            if length.is_none()
                && let Ok(l) = input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true))
            {
                length = Some(l);
                continue;
            }
            if !hanging && input.try_parse(|i| i.expect_ident_matching("hanging")).is_ok() {
                hanging = true;
                continue;
            }
            if !each_line && input.try_parse(|i| i.expect_ident_matching("each-line")).is_ok() {
                each_line = true;
                continue;
            }
            break;
        }
        match length {
            Some(length) => Ok(TextIndentOf { length, hanging, each_line }),
            None => invalid(),
        }
    }
}

impl<L: ToCss> ToCss for TextIndentOf<L> {
    fn to_css(&self, dest: &mut String) {
        self.length.to_css(dest);
        if self.hanging {
            dest.push_str(" hanging");
        }
        if self.each_line {
            dest.push_str(" each-line");
        }
    }
}

impl ToComputed for TextIndent {
    type Computed = ComputedTextIndent;
    fn to_computed(&self, cx: &Context) -> ComputedTextIndent {
        TextIndentOf { length: self.length.compute(cx, Range::All), hanging: self.hanging, each_line: self.each_line }
    }
}

resolved_as_computed!(ComputedTextIndent);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextTransform {
    pub case: Option<&'static str>,
    pub full_width: bool,
    pub full_size_kana: bool,
}

impl Parse for TextTransform {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(TextTransform { case: None, full_width: false, full_size_kana: false });
        }
        if input.try_parse(|i| i.expect_ident_matching("math-auto")).is_ok() {
            return Ok(TextTransform { case: Some("math-auto"), full_width: false, full_size_kana: false });
        }
        let mut t = TextTransform { case: None, full_width: false, full_size_kana: false };
        let mut any = false;
        while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
            match word.as_str() {
                "capitalize" | "uppercase" | "lowercase" if t.case.is_none() => {
                    t.case = Some(match word.as_str() {
                        "capitalize" => "capitalize",
                        "uppercase" => "uppercase",
                        _ => "lowercase",
                    })
                }
                "full-width" if !t.full_width => t.full_width = true,
                "full-size-kana" if !t.full_size_kana => t.full_size_kana = true,
                _ => return invalid(),
            }
            any = true;
        }
        if any { Ok(t) } else { invalid() }
    }
}

impl ToCss for TextTransform {
    fn to_css(&self, dest: &mut String) {
        let mut parts: Vec<&str> = self.case.into_iter().collect();
        if self.full_width {
            parts.push("full-width");
        }
        if self.full_size_kana {
            parts.push("full-size-kana");
        }
        dest.push_str(if parts.is_empty() { "none" } else { "" });
        dest.push_str(&parts.join(" "));
    }
}

impl ToComputed for TextTransform {
    type Computed = TextTransform;
    fn to_computed(&self, _cx: &Context) -> TextTransform {
        *self
    }
}

resolved_as_computed!(TextTransform);

#[derive(Clone, PartialEq, Debug)]
pub enum OverflowSide {
    Clip,
    Ellipsis,
    String(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct TextOverflow(pub Vec<OverflowSide>);

impl Parse for TextOverflow {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut sides = Vec::new();
        while sides.len() < 2 {
            let side = input.try_parse(|i| -> PResult<OverflowSide> {
                let token = i.next()?.clone();
                match token {
                    Token::Ident(ref w) if w.eq_ignore_ascii_case("clip") => Ok(OverflowSide::Clip),
                    Token::Ident(ref w) if w.eq_ignore_ascii_case("ellipsis") => Ok(OverflowSide::Ellipsis),
                    Token::QuotedString(ref s) => Ok(OverflowSide::String(s.as_ref().to_owned())),
                    _ => invalid(),
                }
            });
            match side {
                Ok(s) => sides.push(s),
                Err(_) => break,
            }
        }
        if sides.is_empty() { invalid() } else { Ok(TextOverflow(sides)) }
    }
}

impl ToCss for TextOverflow {
    fn to_css(&self, dest: &mut String) {
        for (i, s) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            match s {
                OverflowSide::Clip => dest.push_str("clip"),
                OverflowSide::Ellipsis => dest.push_str("ellipsis"),
                OverflowSide::String(text) => write_string(dest, text),
            }
        }
    }
}

impl ToComputed for TextOverflow {
    type Computed = TextOverflow;
    fn to_computed(&self, _cx: &Context) -> TextOverflow {
        self.clone()
    }
}

resolved_as_computed!(TextOverflow);
