use cssparser::Parser;

use super::calc::{Accept, ComputedLp};
use super::length::{LengthPercentage, Range};
use super::number::{IntegerOrCalc, NumberOrCalc};
use super::transform::Perspective;
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_ident};
use crate::properties::CssWide;

fn keyword(input: &mut Parser) -> PResult<String> {
    Ok(input.expect_ident()?.to_ascii_lowercase())
}

fn join(dest: &mut String, words: &[&str]) {
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        dest.push_str(w);
    }
}

pub type BlockStepSize = Perspective;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextEdge {
    Text,
    Ideographic,
    IdeographicInk,
    Cap,
    Ex,
    Alphabetic,
}

impl TextEdge {
    fn from_keyword(word: &str) -> Option<TextEdge> {
        Some(match word {
            "text" => TextEdge::Text,
            "ideographic" => TextEdge::Ideographic,
            "ideographic-ink" => TextEdge::IdeographicInk,
            "cap" => TextEdge::Cap,
            "ex" => TextEdge::Ex,
            "alphabetic" => TextEdge::Alphabetic,
            _ => return None,
        })
    }

    fn keyword(self) -> &'static str {
        match self {
            TextEdge::Text => "text",
            TextEdge::Ideographic => "ideographic",
            TextEdge::IdeographicInk => "ideographic-ink",
            TextEdge::Cap => "cap",
            TextEdge::Ex => "ex",
            TextEdge::Alphabetic => "alphabetic",
        }
    }

    fn over(self) -> bool {
        !matches!(self, TextEdge::Alphabetic)
    }

    fn under(self) -> bool {
        !matches!(self, TextEdge::Cap | TextEdge::Ex)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextBoxEdge {
    Auto,
    Edges(TextEdge, TextEdge),
}

impl Parse for TextBoxEdge {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = keyword(input)?;
        if first == "auto" {
            return Ok(TextBoxEdge::Auto);
        }
        let Some(first) = TextEdge::from_keyword(&first) else { return invalid() };
        let second = input.try_parse(|i| keyword(i).and_then(|w| TextEdge::from_keyword(&w).map_or_else(invalid, Ok)));
        match second {
            Ok(second) if first.over() && second.under() => Ok(TextBoxEdge::Edges(first, second)),
            Ok(_) => invalid(),
            Err(_) => match first {
                TextEdge::Alphabetic => Ok(TextBoxEdge::Edges(TextEdge::Text, TextEdge::Alphabetic)),
                TextEdge::Cap | TextEdge::Ex => Ok(TextBoxEdge::Edges(first, TextEdge::Text)),
                _ => Ok(TextBoxEdge::Edges(first, first)),
            },
        }
    }
}

impl ToCss for TextBoxEdge {
    fn to_css(&self, dest: &mut String) {
        match *self {
            TextBoxEdge::Auto => dest.push_str("auto"),
            TextBoxEdge::Edges(over, under) if over == under => dest.push_str(over.keyword()),
            TextBoxEdge::Edges(over @ (TextEdge::Cap | TextEdge::Ex), TextEdge::Text) => dest.push_str(over.keyword()),
            TextBoxEdge::Edges(TextEdge::Text, TextEdge::Alphabetic) => dest.push_str("alphabetic"),
            TextBoxEdge::Edges(over, under) => join(dest, &[over.keyword(), under.keyword()]),
        }
    }
}

impl ToComputed for TextBoxEdge {
    type Computed = TextBoxEdge;
    fn to_computed(&self, _cx: &Context) -> TextBoxEdge {
        *self
    }
}

resolved_as_computed!(TextBoxEdge);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextAutospace {
    Normal,
    Auto,
    NoAutospace,
    Spaces { alpha: bool, numeric: bool, punctuation: bool, insert: Option<bool> },
}

impl TextAutospace {
    pub fn parse_spaces(input: &mut Parser) -> PResult<Self> {
        let (mut alpha, mut numeric, mut punctuation, mut insert) = (false, false, false, None);
        let mut any = false;
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "ideograph-alpha" if !alpha => alpha = true,
                "ideograph-numeric" if !numeric => numeric = true,
                "punctuation" if !punctuation => punctuation = true,
                "insert" | "replace" if insert.is_none() => insert = Some(word == "insert"),
                _ => return invalid(),
            }
            any = true;
        }
        if !any {
            return invalid();
        }
        Ok(TextAutospace::Spaces { alpha, numeric, punctuation, insert })
    }

    pub fn parse_no_auto(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(TextAutospace::Normal);
        }
        if input.try_parse(|i| i.expect_ident_matching("no-autospace")).is_ok() {
            return Ok(TextAutospace::NoAutospace);
        }
        TextAutospace::parse_spaces(input)
    }
}

impl Parse for TextAutospace {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(TextAutospace::Auto);
        }
        TextAutospace::parse_no_auto(input)
    }
}

impl ToCss for TextAutospace {
    fn to_css(&self, dest: &mut String) {
        match *self {
            TextAutospace::Normal => dest.push_str("normal"),
            TextAutospace::Auto => dest.push_str("auto"),
            TextAutospace::NoAutospace => dest.push_str("no-autospace"),
            TextAutospace::Spaces { alpha, numeric, punctuation, insert } => {
                let mut words = Vec::new();
                if alpha {
                    words.push("ideograph-alpha");
                }
                if numeric {
                    words.push("ideograph-numeric");
                }
                if punctuation {
                    words.push("punctuation");
                }
                match insert {
                    Some(true) => words.push("insert"),
                    Some(false) => words.push("replace"),
                    None => {}
                }
                join(dest, &words);
            }
        }
    }
}

impl ToComputed for TextAutospace {
    type Computed = TextAutospace;
    fn to_computed(&self, _cx: &Context) -> TextAutospace {
        *self
    }
}

resolved_as_computed!(TextAutospace);

#[derive(Clone, PartialEq, Debug)]
pub enum InitialLetterSinkOf<I> {
    Auto,
    Rows(I),
    Drop,
    Raise,
}

#[derive(Clone, PartialEq, Debug)]
pub enum InitialLetterOf<N, I> {
    Normal,
    Letter(N, InitialLetterSinkOf<I>),
}

pub type InitialLetter = InitialLetterOf<NumberOrCalc, IntegerOrCalc>;
pub type ComputedInitialLetter = InitialLetterOf<f32, i32>;

fn at_least_one_number(input: &mut Parser) -> PResult<NumberOrCalc> {
    match NumberOrCalc::parse_with(input, Accept::Number)? {
        NumberOrCalc::Value(v) if v < 1.0 => invalid(),
        n => Ok(n),
    }
}

fn at_least_one_integer(input: &mut Parser) -> PResult<IntegerOrCalc> {
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v < 1 => invalid(),
        n => Ok(n),
    }
}

fn drop_or_raise(input: &mut Parser) -> PResult<InitialLetterSinkOf<IntegerOrCalc>> {
    match keyword(input)?.as_str() {
        "drop" => Ok(InitialLetterSinkOf::Drop),
        "raise" => Ok(InitialLetterSinkOf::Raise),
        _ => invalid(),
    }
}

impl Parse for InitialLetter {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(InitialLetterOf::Normal);
        }
        if let Ok(sink) = input.try_parse(drop_or_raise) {
            return Ok(InitialLetterOf::Letter(at_least_one_number(input)?, sink));
        }
        let size = at_least_one_number(input)?;
        let sink = input
            .try_parse(drop_or_raise)
            .or_else(|_| input.try_parse(at_least_one_integer).map(InitialLetterSinkOf::Rows))
            .unwrap_or(InitialLetterSinkOf::Auto);
        Ok(InitialLetterOf::Letter(size, sink))
    }
}

impl<N: ToCss, I: ToCss> ToCss for InitialLetterOf<N, I> {
    fn to_css(&self, dest: &mut String) {
        match self {
            InitialLetterOf::Normal => dest.push_str("normal"),
            InitialLetterOf::Letter(size, sink) => {
                size.to_css(dest);
                match sink {
                    InitialLetterSinkOf::Auto => {}
                    InitialLetterSinkOf::Rows(rows) => {
                        dest.push(' ');
                        rows.to_css(dest);
                    }
                    InitialLetterSinkOf::Drop => dest.push_str(" drop"),
                    InitialLetterSinkOf::Raise => dest.push_str(" raise"),
                }
            }
        }
    }
}

impl ToCss for i32 {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&self.to_string());
    }
}

impl ToComputed for InitialLetter {
    type Computed = ComputedInitialLetter;
    fn to_computed(&self, cx: &Context) -> ComputedInitialLetter {
        match self {
            InitialLetterOf::Normal => InitialLetterOf::Normal,
            InitialLetterOf::Letter(size, sink) => {
                let size = super::finite(size.compute(cx)).max(1.0);
                let sink = match sink {
                    InitialLetterSinkOf::Auto => InitialLetterSinkOf::Auto,
                    InitialLetterSinkOf::Rows(rows) => InitialLetterSinkOf::Rows(rows.compute(cx).max(1)),
                    InitialLetterSinkOf::Drop => InitialLetterSinkOf::Drop,
                    InitialLetterSinkOf::Raise => InitialLetterSinkOf::Raise,
                };
                InitialLetterOf::Letter(size, sink)
            }
        }
    }
}

resolved_as_computed!(ComputedInitialLetter);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InitialLetterAlign {
    pub border_box: bool,
    pub baseline: Option<&'static str>,
}

impl Parse for InitialLetterAlign {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let border_box = input.try_parse(|i| i.expect_ident_matching("border-box")).is_ok();
        let baseline = input
            .try_parse(|i| match keyword(i)?.as_str() {
                "alphabetic" => Ok("alphabetic"),
                "ideographic" => Ok("ideographic"),
                "hanging" => Ok("hanging"),
                "leading" => Ok("leading"),
                _ => invalid(),
            })
            .ok();
        if !border_box && baseline.is_none() {
            return invalid();
        }
        Ok(InitialLetterAlign { border_box, baseline })
    }
}

impl ToCss for InitialLetterAlign {
    fn to_css(&self, dest: &mut String) {
        let mut words = Vec::new();
        if self.border_box {
            words.push("border-box");
        }
        if let Some(b) = self.baseline {
            words.push(b);
        }
        join(dest, &words);
    }
}

impl ToComputed for InitialLetterAlign {
    type Computed = InitialLetterAlign;
    fn to_computed(&self, _cx: &Context) -> InitialLetterAlign {
        *self
    }
}

resolved_as_computed!(InitialLetterAlign);

#[derive(Clone, PartialEq, Debug)]
pub enum InitialLetterWrapOf<L> {
    None,
    First,
    All,
    Grid,
    Length(L),
}

pub type InitialLetterWrap = InitialLetterWrapOf<LengthPercentage>;
pub type ComputedInitialLetterWrap = InitialLetterWrapOf<ComputedLp>;

impl Parse for InitialLetterWrap {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(word) = input.try_parse(keyword) {
            return match word.as_str() {
                "none" => Ok(InitialLetterWrapOf::None),
                "first" => Ok(InitialLetterWrapOf::First),
                "all" => Ok(InitialLetterWrapOf::All),
                "grid" => Ok(InitialLetterWrapOf::Grid),
                _ => invalid(),
            };
        }
        Ok(InitialLetterWrapOf::Length(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl<L: ToCss> ToCss for InitialLetterWrapOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            InitialLetterWrapOf::None => dest.push_str("none"),
            InitialLetterWrapOf::First => dest.push_str("first"),
            InitialLetterWrapOf::All => dest.push_str("all"),
            InitialLetterWrapOf::Grid => dest.push_str("grid"),
            InitialLetterWrapOf::Length(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for InitialLetterWrap {
    type Computed = ComputedInitialLetterWrap;
    fn to_computed(&self, cx: &Context) -> ComputedInitialLetterWrap {
        match self {
            InitialLetterWrapOf::None => InitialLetterWrapOf::None,
            InitialLetterWrapOf::First => InitialLetterWrapOf::First,
            InitialLetterWrapOf::All => InitialLetterWrapOf::All,
            InitialLetterWrapOf::Grid => InitialLetterWrapOf::Grid,
            InitialLetterWrapOf::Length(l) => InitialLetterWrapOf::Length(l.compute(cx, Range::All)),
        }
    }
}

resolved_as_computed!(ComputedInitialLetterWrap);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hang {
    First,
    ForceEnd,
    AllowEnd,
    Last,
}

impl Hang {
    fn keyword(self) -> &'static str {
        match self {
            Hang::First => "first",
            Hang::ForceEnd => "force-end",
            Hang::AllowEnd => "allow-end",
            Hang::Last => "last",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HangingPunctuation(pub Vec<Hang>);

impl Parse for HangingPunctuation {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(HangingPunctuation(Vec::new()));
        }
        let mut words: Vec<Hang> = Vec::new();
        while words.len() < 3 {
            let Ok(word) = input.try_parse(keyword) else { break };
            let hang = match word.as_str() {
                "first" => Hang::First,
                "force-end" => Hang::ForceEnd,
                "allow-end" => Hang::AllowEnd,
                "last" => Hang::Last,
                _ => return invalid(),
            };
            let end = |h: &Hang| matches!(h, Hang::ForceEnd | Hang::AllowEnd);
            if words.iter().any(|w| *w == hang || (end(w) && end(&hang))) {
                return invalid();
            }
            words.push(hang);
        }
        if words.is_empty() {
            return invalid();
        }
        Ok(HangingPunctuation(words))
    }
}

impl ToCss for HangingPunctuation {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
            return;
        }
        let words: Vec<&str> = self.0.iter().map(|h| h.keyword()).collect();
        join(dest, &words);
    }
}

impl ToComputed for HangingPunctuation {
    type Computed = HangingPunctuation;
    fn to_computed(&self, _cx: &Context) -> HangingPunctuation {
        self.clone()
    }
}

resolved_as_computed!(HangingPunctuation);

#[derive(Clone, PartialEq, Debug)]
pub struct HyphenateLimitCharsOf<I>(pub [Option<I>; 3]);

pub type HyphenateLimitChars = HyphenateLimitCharsOf<IntegerOrCalc>;
pub type ComputedHyphenateLimitChars = HyphenateLimitCharsOf<i32>;

fn limit(input: &mut Parser) -> PResult<Option<IntegerOrCalc>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(None);
    }
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v < 0 => invalid(),
        n => Ok(Some(n)),
    }
}

impl Parse for HyphenateLimitChars {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let total = limit(input)?;
        let before = input.try_parse(limit).ok();
        let after = match before {
            Some(_) => input.try_parse(limit).ok(),
            None => None,
        };
        let before = before.flatten();
        let after = match after {
            Some(after) => after,
            None => before.clone(),
        };
        Ok(HyphenateLimitCharsOf([total, before, after]))
    }
}

impl<I: ToCss + PartialEq> ToCss for HyphenateLimitCharsOf<I> {
    fn to_css(&self, dest: &mut String) {
        let [total, before, after] = &self.0;
        let mut parts: Vec<&Option<I>> = vec![total, before, after];
        if after == before {
            parts.pop();
            if before.is_none() {
                parts.pop();
            }
        }
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            match part {
                Some(v) => v.to_css(dest),
                None => dest.push_str("auto"),
            }
        }
    }
}

impl ToComputed for HyphenateLimitChars {
    type Computed = ComputedHyphenateLimitChars;
    fn to_computed(&self, cx: &Context) -> ComputedHyphenateLimitChars {
        HyphenateLimitCharsOf(self.0.clone().map(|v| v.map(|v| v.compute(cx).max(0))))
    }
}

resolved_as_computed!(ComputedHyphenateLimitChars);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextDecorationSkipSpaces {
    None,
    All,
    Ends { start: bool, end: bool },
}

impl Parse for TextDecorationSkipSpaces {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(TextDecorationSkipSpaces::None);
        }
        if input.try_parse(|i| i.expect_ident_matching("all")).is_ok() {
            return Ok(TextDecorationSkipSpaces::All);
        }
        let (mut start, mut end) = (false, false);
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "start" if !start => start = true,
                "end" if !end => end = true,
                _ => return invalid(),
            }
        }
        if !start && !end {
            return invalid();
        }
        Ok(TextDecorationSkipSpaces::Ends { start, end })
    }
}

impl ToCss for TextDecorationSkipSpaces {
    fn to_css(&self, dest: &mut String) {
        match *self {
            TextDecorationSkipSpaces::None => dest.push_str("none"),
            TextDecorationSkipSpaces::All => dest.push_str("all"),
            TextDecorationSkipSpaces::Ends { start, end } => {
                let mut words = Vec::new();
                if start {
                    words.push("start");
                }
                if end {
                    words.push("end");
                }
                join(dest, &words);
            }
        }
    }
}

impl ToComputed for TextDecorationSkipSpaces {
    type Computed = TextDecorationSkipSpaces;
    fn to_computed(&self, _cx: &Context) -> TextDecorationSkipSpaces {
        *self
    }
}

resolved_as_computed!(TextDecorationSkipSpaces);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MarginTrim {
    pub block_start: bool,
    pub block_end: bool,
}

impl Parse for MarginTrim {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(MarginTrim { block_start: false, block_end: false });
        }
        if input.try_parse(|i| i.expect_ident_matching("block")).is_ok() {
            return Ok(MarginTrim { block_start: true, block_end: true });
        }
        let (mut block_start, mut block_end) = (false, false);
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "block-start" if !block_start => block_start = true,
                "block-end" if !block_end => block_end = true,
                _ => return invalid(),
            }
        }
        if !block_start && !block_end {
            return invalid();
        }
        Ok(MarginTrim { block_start, block_end })
    }
}

impl ToCss for MarginTrim {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match (self.block_start, self.block_end) {
            (false, false) => "none",
            (true, true) => "block",
            (true, false) => "block-start",
            (false, true) => "block-end",
        });
    }
}

impl ToComputed for MarginTrim {
    type Computed = MarginTrim;
    fn to_computed(&self, _cx: &Context) -> MarginTrim {
        *self
    }
}

resolved_as_computed!(MarginTrim);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScrollMarkerGroup {
    pub after: Option<bool>,
    pub tabs: Option<bool>,
}

impl Parse for ScrollMarkerGroup {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ScrollMarkerGroup { after: None, tabs: None });
        }
        let (mut after, mut tabs) = (None, None);
        while let Ok(word) = input.try_parse(keyword) {
            match word.as_str() {
                "before" | "after" if after.is_none() => after = Some(word == "after"),
                "links" | "tabs" if tabs.is_none() => tabs = Some(word == "tabs"),
                _ => return invalid(),
            }
        }
        if after.is_none() && tabs.is_none() {
            return invalid();
        }
        Ok(ScrollMarkerGroup { after, tabs })
    }
}

impl ToCss for ScrollMarkerGroup {
    fn to_css(&self, dest: &mut String) {
        let mut words = Vec::new();
        match self.after {
            Some(true) => words.push("after"),
            Some(false) => words.push("before"),
            None => {}
        }
        match self.tabs {
            Some(true) => words.push("tabs"),
            Some(false) => words.push("links"),
            None => {}
        }
        if words.is_empty() {
            dest.push_str("none");
        } else {
            join(dest, &words);
        }
    }
}

impl ToComputed for ScrollMarkerGroup {
    type Computed = ScrollMarkerGroup;
    fn to_computed(&self, _cx: &Context) -> ScrollMarkerGroup {
        match self.after {
            Some(_) => ScrollMarkerGroup { after: self.after, tabs: Some(self.tabs.unwrap_or(false)) },
            None => *self,
        }
    }
}

resolved_as_computed!(ScrollMarkerGroup);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Page {
    Auto,
    Name(Box<str>),
}

impl Parse for Page {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let ident = input.expect_ident()?.clone();
        if ident.eq_ignore_ascii_case("auto") {
            return Ok(Page::Auto);
        }
        if CssWide::from_ident(&ident).is_some() || ident.eq_ignore_ascii_case("default") {
            return invalid();
        }
        Ok(Page::Name(Box::from(ident.as_ref())))
    }
}

impl ToCss for Page {
    fn to_css(&self, dest: &mut String) {
        match self {
            Page::Auto => dest.push_str("auto"),
            Page::Name(name) => write_ident(dest, name),
        }
    }
}

impl ToComputed for Page {
    type Computed = Page;
    fn to_computed(&self, _cx: &Context) -> Page {
        self.clone()
    }
}

resolved_as_computed!(Page);

#[cfg(test)]
mod tests {
    use crate::properties::DeclarationBlock;

    #[test]
    fn initial_letter_align_and_wrap_parse_by_the_webref_grammar() {
        let cases = [
            ("initial-letter-align: border-box", "border-box"),
            ("initial-letter-align: border-box hanging", "border-box hanging"),
            ("initial-letter-align: LEADING", "leading"),
            ("initial-letter-align: hanging border-box", ""),
            ("initial-letter-align: border-box border-box", ""),
            ("initial-letter-wrap: grid", "grid"),
            ("initial-letter-wrap: 2em", "2em"),
            ("initial-letter-wrap: 10%", "10%"),
            ("initial-letter-wrap: first all", ""),
        ];
        for (css, expected) in cases {
            let block = DeclarationBlock::parse(css);
            let name = css.split(':').next().unwrap_or_default();
            assert_eq!(block.property_value(name), expected, "{css}");
        }
    }
}
