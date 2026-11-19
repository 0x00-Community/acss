use cssparser::Parser;

use super::number::IntegerOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_ident, write_string};
use crate::properties::CssWide;

fn keyword(input: &mut Parser) -> PResult<String> {
    Ok(input.expect_ident()?.to_ascii_lowercase())
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TextAlignAll {
    Keyword(&'static str),
    String(Box<str>),
}

const TEXT_ALIGN_ALL: [&str; 7] = ["start", "end", "left", "right", "center", "justify", "match-parent"];

impl Parse for TextAlignAll {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(s) = input.try_parse(|i| i.expect_string().map(|s| Box::<str>::from(s.as_ref()))) {
            return Ok(TextAlignAll::String(s));
        }
        let word = keyword(input)?;
        match TEXT_ALIGN_ALL.iter().find(|k| **k == word) {
            Some(k) => Ok(TextAlignAll::Keyword(k)),
            None => invalid(),
        }
    }
}

impl ToCss for TextAlignAll {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextAlignAll::Keyword(k) => dest.push_str(k),
            TextAlignAll::String(s) => write_string(dest, s),
        }
    }
}

impl ToComputed for TextAlignAll {
    type Computed = TextAlignAll;
    fn to_computed(&self, _cx: &Context) -> TextAlignAll {
        self.clone()
    }
}

resolved_as_computed!(TextAlignAll);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BlockEllipsis {
    NoEllipsis,
    Ellipsis,
    String(Box<str>),
}

impl Parse for BlockEllipsis {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(s) = input.try_parse(|i| i.expect_string().map(|s| Box::<str>::from(s.as_ref()))) {
            return Ok(BlockEllipsis::String(s));
        }
        match keyword(input)?.as_str() {
            "no-ellipsis" => Ok(BlockEllipsis::NoEllipsis),
            "ellipsis" => Ok(BlockEllipsis::Ellipsis),
            _ => invalid(),
        }
    }
}

impl ToCss for BlockEllipsis {
    fn to_css(&self, dest: &mut String) {
        match self {
            BlockEllipsis::NoEllipsis => dest.push_str("no-ellipsis"),
            BlockEllipsis::Ellipsis => dest.push_str("ellipsis"),
            BlockEllipsis::String(s) => write_string(dest, s),
        }
    }
}

impl ToComputed for BlockEllipsis {
    type Computed = BlockEllipsis;
    fn to_computed(&self, _cx: &Context) -> BlockEllipsis {
        self.clone()
    }
}

resolved_as_computed!(BlockEllipsis);

#[derive(Clone, PartialEq, Debug)]
pub struct MaxLinesOf<I> {
    pub count: Option<I>,
    pub auto: bool,
}

pub type MaxLines = MaxLinesOf<IntegerOrCalc>;
pub type ComputedMaxLines = MaxLinesOf<i32>;

pub(crate) fn positive_integer(input: &mut Parser) -> PResult<IntegerOrCalc> {
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v < 1 => invalid(),
        n => Ok(n),
    }
}

impl Parse for MaxLines {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut value = MaxLinesOf { count: None, auto: false };
        for _ in 0..2 {
            if !value.auto && input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                value.auto = true;
            } else if value.count.is_none()
                && let Ok(n) = input.try_parse(positive_integer)
            {
                value.count = Some(n);
            } else {
                break;
            }
        }
        if value.count.is_none() && !value.auto { invalid() } else { Ok(value) }
    }
}

impl<I: ToCss> ToCss for MaxLinesOf<I> {
    fn to_css(&self, dest: &mut String) {
        if let Some(n) = &self.count {
            n.to_css(dest);
            if self.auto {
                dest.push_str(" auto");
            }
        } else {
            dest.push_str("auto");
        }
    }
}

impl ToComputed for MaxLines {
    type Computed = ComputedMaxLines;
    fn to_computed(&self, cx: &Context) -> ComputedMaxLines {
        MaxLinesOf { count: self.count.as_ref().map(|n| n.compute(cx).max(1)), auto: self.auto }
    }
}

resolved_as_computed!(ComputedMaxLines);

#[derive(Clone, PartialEq, Debug)]
pub enum HyphenateLimitLinesOf<I> {
    NoLimit,
    Lines(I),
}

pub type HyphenateLimitLines = HyphenateLimitLinesOf<IntegerOrCalc>;
pub type ComputedHyphenateLimitLines = HyphenateLimitLinesOf<i32>;

impl Parse for HyphenateLimitLines {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("no-limit")).is_ok() {
            return Ok(HyphenateLimitLinesOf::NoLimit);
        }
        match IntegerOrCalc::parse(input)? {
            IntegerOrCalc::Value(v) if v < 0 => invalid(),
            n => Ok(HyphenateLimitLinesOf::Lines(n)),
        }
    }
}

impl<I: ToCss> ToCss for HyphenateLimitLinesOf<I> {
    fn to_css(&self, dest: &mut String) {
        match self {
            HyphenateLimitLinesOf::NoLimit => dest.push_str("no-limit"),
            HyphenateLimitLinesOf::Lines(n) => n.to_css(dest),
        }
    }
}

impl ToComputed for HyphenateLimitLines {
    type Computed = ComputedHyphenateLimitLines;
    fn to_computed(&self, cx: &Context) -> ComputedHyphenateLimitLines {
        match self {
            HyphenateLimitLinesOf::NoLimit => HyphenateLimitLinesOf::NoLimit,
            HyphenateLimitLinesOf::Lines(n) => HyphenateLimitLinesOf::Lines(n.compute(cx).max(0)),
        }
    }
}

resolved_as_computed!(ComputedHyphenateLimitLines);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WordSpaceTransform {
    pub ideographic: Option<bool>,
    pub auto_phrase: bool,
}

impl Parse for WordSpaceTransform {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(WordSpaceTransform { ideographic: None, auto_phrase: false });
        }
        let mut value = WordSpaceTransform { ideographic: None, auto_phrase: false };
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "space" | "ideographic-space" if value.ideographic.is_none() => value.ideographic = Some(word == "ideographic-space"),
                "auto-phrase" if !value.auto_phrase => value.auto_phrase = true,
                _ => return invalid(),
            }
        }
        if value.ideographic.is_none() { invalid() } else { Ok(value) }
    }
}

impl ToCss for WordSpaceTransform {
    fn to_css(&self, dest: &mut String) {
        match self.ideographic {
            None => dest.push_str("none"),
            Some(ideographic) => {
                dest.push_str(if ideographic { "ideographic-space" } else { "space" });
                if self.auto_phrase {
                    dest.push_str(" auto-phrase");
                }
            }
        }
    }
}

impl ToComputed for WordSpaceTransform {
    type Computed = WordSpaceTransform;
    fn to_computed(&self, _cx: &Context) -> WordSpaceTransform {
        *self
    }
}

resolved_as_computed!(WordSpaceTransform);

#[derive(Clone, PartialEq, Debug)]
pub enum TextCombineUprightOf<I> {
    None,
    All,
    Digits(Option<I>),
}

pub type TextCombineUpright = TextCombineUprightOf<IntegerOrCalc>;
pub type ComputedTextCombineUpright = TextCombineUprightOf<i32>;

impl Parse for TextCombineUpright {
    fn parse(input: &mut Parser) -> PResult<Self> {
        match keyword(input)?.as_str() {
            "none" => Ok(TextCombineUprightOf::None),
            "all" => Ok(TextCombineUprightOf::All),
            "digits" => {
                let digits = input.try_parse(|i| match IntegerOrCalc::parse(i)? {
                    IntegerOrCalc::Value(v) if !(2..=4).contains(&v) => invalid(),
                    n => Ok(n),
                });
                Ok(TextCombineUprightOf::Digits(digits.ok()))
            }
            _ => invalid(),
        }
    }
}

impl<I: ToCss> ToCss for TextCombineUprightOf<I> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TextCombineUprightOf::None => dest.push_str("none"),
            TextCombineUprightOf::All => dest.push_str("all"),
            TextCombineUprightOf::Digits(n) => {
                dest.push_str("digits");
                if let Some(n) = n {
                    dest.push(' ');
                    n.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for TextCombineUpright {
    type Computed = ComputedTextCombineUpright;
    fn to_computed(&self, cx: &Context) -> ComputedTextCombineUpright {
        match self {
            TextCombineUprightOf::None => TextCombineUprightOf::None,
            TextCombineUprightOf::All => TextCombineUprightOf::All,
            TextCombineUprightOf::Digits(n) => TextCombineUprightOf::Digits(Some(n.as_ref().map_or(2, |n| n.compute(cx).clamp(2, 4)))),
        }
    }
}

resolved_as_computed!(ComputedTextCombineUpright);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ViewTransitionGroup {
    Keyword(&'static str),
    Named(Box<str>),
}

impl Parse for ViewTransitionGroup {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let ident = input.expect_ident()?.clone();
        for k in ["normal", "contain", "nearest"] {
            if ident.eq_ignore_ascii_case(k) {
                return Ok(ViewTransitionGroup::Keyword(k));
            }
        }
        if ident.eq_ignore_ascii_case("default") || CssWide::from_ident(&ident).is_some() {
            return invalid();
        }
        Ok(ViewTransitionGroup::Named(Box::from(ident.as_ref())))
    }
}

impl ToCss for ViewTransitionGroup {
    fn to_css(&self, dest: &mut String) {
        match self {
            ViewTransitionGroup::Keyword(k) => dest.push_str(k),
            ViewTransitionGroup::Named(name) => write_ident(dest, name),
        }
    }
}

impl ToComputed for ViewTransitionGroup {
    type Computed = ViewTransitionGroup;
    fn to_computed(&self, _cx: &Context) -> ViewTransitionGroup {
        self.clone()
    }
}

resolved_as_computed!(ViewTransitionGroup);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RubyPosition {
    Alternate(bool),
    Over,
    Under,
    InterCharacter,
}

impl Parse for RubyPosition {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("inter-character")).is_ok() {
            return Ok(RubyPosition::InterCharacter);
        }
        let (mut alternate, mut under) = (false, None);
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "alternate" if !alternate => alternate = true,
                "over" | "under" if under.is_none() => under = Some(word == "under"),
                _ => return invalid(),
            }
        }
        match (alternate, under) {
            (true, under) => Ok(RubyPosition::Alternate(under.unwrap_or(false))),
            (false, Some(true)) => Ok(RubyPosition::Under),
            (false, Some(false)) => Ok(RubyPosition::Over),
            (false, None) => invalid(),
        }
    }
}

impl ToCss for RubyPosition {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match self {
            RubyPosition::Alternate(false) => "alternate",
            RubyPosition::Alternate(true) => "alternate under",
            RubyPosition::Over => "over",
            RubyPosition::Under => "under",
            RubyPosition::InterCharacter => "inter-character",
        });
    }
}

impl ToComputed for RubyPosition {
    type Computed = RubyPosition;
    fn to_computed(&self, _cx: &Context) -> RubyPosition {
        *self
    }
}

resolved_as_computed!(RubyPosition);

pub type PathLength = super::transform::Perspective;
