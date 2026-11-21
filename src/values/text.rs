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

pub(crate) fn percentage(input: &mut Parser) -> PResult<LengthPercentage> {
    let token = input.next()?.clone();
    match token {
        Token::Percentage { unit_value, .. } if unit_value >= 0.0 => Ok(LengthPercentage::Percentage(unit_value * 100.0)),
        Token::Function(ref name) if super::calc::is_math_function(name) => {
            let name = name.to_string();
            Ok(LengthPercentage::Calc(Box::new(super::calc::parse_math_function(input, &name, super::calc::Accept::Percentage)?)))
        }
        _ => invalid(),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TextSizeAdjustOf<P> {
    Auto,
    None,
    Percent(P),
}

pub type TextSizeAdjust = TextSizeAdjustOf<LengthPercentage>;
pub type ComputedTextSizeAdjust = TextSizeAdjustOf<ComputedLp>;

impl Parse for TextSizeAdjust {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(TextSizeAdjustOf::Auto);
        }
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(TextSizeAdjustOf::None);
        }
        Ok(TextSizeAdjustOf::Percent(percentage(input)?))
    }
}

impl<P: ToCss> ToCss for TextSizeAdjustOf<P> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextSizeAdjustOf::Auto => dest.push_str("auto"),
            TextSizeAdjustOf::None => dest.push_str("none"),
            TextSizeAdjustOf::Percent(p) => p.to_css(dest),
        }
    }
}

impl ToComputed for TextSizeAdjust {
    type Computed = ComputedTextSizeAdjust;
    fn to_computed(&self, cx: &Context) -> ComputedTextSizeAdjust {
        match self {
            TextSizeAdjustOf::Auto => TextSizeAdjustOf::Auto,
            TextSizeAdjustOf::None => TextSizeAdjustOf::Percent(ComputedLp::Percent(100.0)),
            TextSizeAdjustOf::Percent(p) => TextSizeAdjustOf::Percent(p.compute(cx, Range::NonNegative)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextUnderlinePosition {
    pub line: Option<bool>,
    pub side: Option<bool>,
}

impl Parse for TextUnderlinePosition {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(TextUnderlinePosition { line: None, side: None });
        }
        let mut value = TextUnderlinePosition { line: None, side: None };
        while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
            match word.as_str() {
                "from-font" | "under" if value.line.is_none() => value.line = Some(word == "under"),
                "left" | "right" if value.side.is_none() => value.side = Some(word == "right"),
                _ => return invalid(),
            }
        }
        if value.line.is_none() && value.side.is_none() { invalid() } else { Ok(value) }
    }
}

impl ToCss for TextUnderlinePosition {
    fn to_css(&self, dest: &mut String) {
        let line = self.line.map(|under| if under { "under" } else { "from-font" });
        let side = self.side.map(|right| if right { "right" } else { "left" });
        match (line, side) {
            (None, None) => dest.push_str("auto"),
            (Some(a), Some(b)) => {
                dest.push_str(a);
                dest.push(' ');
                dest.push_str(b);
            }
            (Some(a), None) | (None, Some(a)) => dest.push_str(a),
        }
    }
}

impl ToComputed for TextUnderlinePosition {
    type Computed = TextUnderlinePosition;
    fn to_computed(&self, _cx: &Context) -> TextUnderlinePosition {
        *self
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum HyphenateCharacter {
    Auto,
    String(Box<str>),
}

impl Parse for HyphenateCharacter {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(HyphenateCharacter::Auto);
        }
        Ok(HyphenateCharacter::String(input.expect_string()?.as_ref().into()))
    }
}

impl ToCss for HyphenateCharacter {
    fn to_css(&self, dest: &mut String) {
        match self {
            HyphenateCharacter::Auto => dest.push_str("auto"),
            HyphenateCharacter::String(s) => write_string(dest, s),
        }
    }
}

impl ToComputed for HyphenateCharacter {
    type Computed = HyphenateCharacter;
    fn to_computed(&self, _cx: &Context) -> HyphenateCharacter {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TextEmphasisStyle {
    None,
    Mark { open: bool, shape: Option<&'static str> },
    String(Box<str>),
}

impl Parse for TextEmphasisStyle {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(TextEmphasisStyle::None);
        }
        if let Ok(s) = input.try_parse(|i| i.expect_string().map(|s| Box::<str>::from(s.as_ref()))) {
            return Ok(TextEmphasisStyle::String(s));
        }
        let mut fill = None;
        let mut shape = None;
        for _ in 0..2 {
            let word = input.try_parse(|i| -> PResult<(Option<bool>, Option<&'static str>)> {
                let word = i.expect_ident()?.to_ascii_lowercase();
                let known = ["dot", "circle", "double-circle", "triangle", "sesame"].into_iter().find(|s| *s == word);
                match (word.as_str(), known) {
                    ("filled" | "open", _) if fill.is_none() => Ok((Some(word == "open"), None)),
                    (_, Some(s)) if shape.is_none() => Ok((None, Some(s))),
                    _ => invalid(),
                }
            });
            match word {
                Ok((Some(open), _)) => fill = Some(open),
                Ok((_, Some(s))) => shape = Some(s),
                _ => break,
            }
        }
        if fill.is_none() && shape.is_none() {
            return invalid();
        }
        Ok(TextEmphasisStyle::Mark { open: fill.unwrap_or(false), shape })
    }
}

impl ToCss for TextEmphasisStyle {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextEmphasisStyle::None => dest.push_str("none"),
            TextEmphasisStyle::String(s) => write_string(dest, s),
            TextEmphasisStyle::Mark { open, shape } => match (open, shape) {
                (false, None) => dest.push_str("filled"),
                (true, None) => dest.push_str("open"),
                (false, Some(s)) => dest.push_str(s),
                (true, Some(s)) => {
                    dest.push_str("open ");
                    dest.push_str(s);
                }
            },
        }
    }
}

impl ToComputed for TextEmphasisStyle {
    type Computed = TextEmphasisStyle;
    fn to_computed(&self, cx: &Context) -> TextEmphasisStyle {
        match self {
            TextEmphasisStyle::Mark { open, shape: None } => {
                TextEmphasisStyle::Mark { open: *open, shape: Some(if cx.axes.vertical { "sesame" } else { "circle" }) }
            }
            other => other.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextEmphasisPosition {
    Auto,
    Side { under: bool, left: bool },
}

impl Parse for TextEmphasisPosition {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(TextEmphasisPosition::Auto);
        }
        let mut under = None;
        let mut left = None;
        while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
            match word.as_str() {
                "over" | "under" if under.is_none() => under = Some(word == "under"),
                "left" | "right" if left.is_none() => left = Some(word == "left"),
                _ => return invalid(),
            }
        }
        match under {
            Some(under) => Ok(TextEmphasisPosition::Side { under, left: left.unwrap_or(false) }),
            None => invalid(),
        }
    }
}

impl ToCss for TextEmphasisPosition {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextEmphasisPosition::Auto => dest.push_str("auto"),
            TextEmphasisPosition::Side { under, left } => {
                dest.push_str(if *under { "under" } else { "over" });
                if *left {
                    dest.push_str(" left");
                }
            }
        }
    }
}

impl ToComputed for TextEmphasisPosition {
    type Computed = TextEmphasisPosition;
    fn to_computed(&self, _cx: &Context) -> TextEmphasisPosition {
        *self
    }
}

resolved_as_computed!(ComputedTextSizeAdjust, TextUnderlinePosition, HyphenateCharacter, TextEmphasisStyle, TextEmphasisPosition);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextJustify {
    Auto,
    None,
    InterWord,
    InterCharacter,
}

impl Parse for TextJustify {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(match input.expect_ident()?.to_ascii_lowercase().as_str() {
            "auto" => TextJustify::Auto,
            "none" => TextJustify::None,
            "inter-word" => TextJustify::InterWord,
            "inter-character" | "distribute" => TextJustify::InterCharacter,
            _ => return invalid(),
        })
    }
}

impl ToCss for TextJustify {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match self {
            TextJustify::Auto => "auto",
            TextJustify::None => "none",
            TextJustify::InterWord => "inter-word",
            TextJustify::InterCharacter => "inter-character",
        });
    }
}

impl ToComputed for TextJustify {
    type Computed = TextJustify;
    fn to_computed(&self, _cx: &Context) -> TextJustify {
        *self
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TextDecorationInsetOf<L> {
    Auto,
    Sides(L, L),
}

pub type TextDecorationInset = TextDecorationInsetOf<LengthPercentage>;
pub type ComputedTextDecorationInset = TextDecorationInsetOf<ComputedLp>;

pub const AUTO_INSET_EM: f32 = 0.05;
pub const AUTO_INSET_MIN_PX: f32 = 1.0;

impl ComputedTextDecorationInset {
    pub fn auto_length(font_size: f32) -> f32 {
        let px = font_size * AUTO_INSET_EM;
        if px.is_finite() { px.max(AUTO_INSET_MIN_PX) } else { AUTO_INSET_MIN_PX }
    }

    pub fn as_lengths(&self, font_size: f32) -> (ComputedLp, ComputedLp) {
        match self {
            TextDecorationInsetOf::Auto => {
                let px = Self::auto_length(font_size);
                (ComputedLp::Px(px), ComputedLp::Px(px))
            }
            TextDecorationInsetOf::Sides(start, end) => (start.clone(), end.clone()),
        }
    }
}

impl Parse for TextDecorationInset {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(TextDecorationInsetOf::Auto);
        }
        let start = LengthPercentage::parse_with(input, Range::All, true)?;
        let end = input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true)).unwrap_or_else(|_| start.clone());
        Ok(TextDecorationInsetOf::Sides(start, end))
    }
}

impl<L: ToCss + PartialEq> ToCss for TextDecorationInsetOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextDecorationInsetOf::Auto => dest.push_str("auto"),
            TextDecorationInsetOf::Sides(start, end) => {
                start.to_css(dest);
                if end != start {
                    dest.push(' ');
                    end.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for TextDecorationInset {
    type Computed = ComputedTextDecorationInset;
    fn to_computed(&self, cx: &Context) -> ComputedTextDecorationInset {
        match self {
            TextDecorationInsetOf::Auto => TextDecorationInsetOf::Auto,
            TextDecorationInsetOf::Sides(start, end) => TextDecorationInsetOf::Sides(start.compute(cx, Range::All), end.compute(cx, Range::All)),
        }
    }
}

resolved_as_computed!(TextJustify, ComputedTextDecorationInset);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct WhiteSpaceTrim {
    pub before: bool,
    pub after: bool,
    pub inner: bool,
}

impl Parse for WhiteSpaceTrim {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(WhiteSpaceTrim::default());
        }
        let mut value = WhiteSpaceTrim::default();
        while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
            let slot = match word.as_str() {
                "discard-before" => &mut value.before,
                "discard-after" => &mut value.after,
                "discard-inner" => &mut value.inner,
                _ => return invalid(),
            };
            if *slot {
                return invalid();
            }
            *slot = true;
        }
        if value == WhiteSpaceTrim::default() { invalid() } else { Ok(value) }
    }
}

impl ToCss for WhiteSpaceTrim {
    fn to_css(&self, dest: &mut String) {
        let words: Vec<&str> = [(self.before, "discard-before"), (self.after, "discard-after"), (self.inner, "discard-inner")]
            .into_iter()
            .filter_map(|(on, word)| on.then_some(word))
            .collect();
        if words.is_empty() { dest.push_str("none") } else { dest.push_str(&words.join(" ")) }
    }
}

impl ToComputed for WhiteSpaceTrim {
    type Computed = WhiteSpaceTrim;
    fn to_computed(&self, _cx: &Context) -> WhiteSpaceTrim {
        *self
    }
}

super::resolved_as_computed!(WhiteSpaceTrim);
