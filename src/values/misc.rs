use cssparser::{Parser, Token};

use super::calc::{Accept, Base, Calc, ComputedLp, Node, Unit, is_math_function, parse_math_function};
use super::color::Pct;
use super::color::mix::Percent;
use super::grid::{Flex, parse_flex};
use super::length::{LengthPercentage, Range};
use super::number::IntegerOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_decimal, write_ident, write_number, write_string};
use crate::limits;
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RangeLimit {
    Standard,
    Constrained,
    NoLimit,
}

const RANGE_LIMITS: [(RangeLimit, &str); 3] = [(RangeLimit::Standard, "standard"), (RangeLimit::Constrained, "constrained"), (RangeLimit::NoLimit, "no-limit")];

#[derive(Clone, PartialEq, Debug)]
pub enum DynamicRangeLimit {
    Keyword(RangeLimit),
    Mix(Vec<(DynamicRangeLimit, Pct)>),
}

impl DynamicRangeLimit {
    fn parse_at(input: &mut Parser, depth: u8) -> PResult<Self> {
        if depth > limits::PARSE_NESTING {
            return invalid();
        }
        if let Ok(word) = input.try_parse(keyword) {
            return match RANGE_LIMITS.iter().find(|(_, name)| *name == word) {
                Some((k, _)) => Ok(DynamicRangeLimit::Keyword(*k)),
                None => invalid(),
            };
        }
        input.expect_function_matching("dynamic-range-limit-mix")?;
        input.parse_nested_block(|i| {
            let mut items = Vec::new();
            loop {
                let value = DynamicRangeLimit::parse_at(i, depth.saturating_add(1))?;
                let pct = Pct::parse(i)?;
                items.push((value, pct));
                if items.len() > limits::GAP_LIST_VALUES {
                    return invalid();
                }
                if i.try_parse(|i| i.expect_comma()).is_err() {
                    break;
                }
            }
            i.expect_exhausted()?;
            let literals: Option<Vec<f32>> = items.iter().map(|(_, p)| p.literal()).collect();
            if items.len() < 2 || literals.is_some_and(|l| l.iter().sum::<f32>() <= 0.0) {
                return invalid();
            }
            Ok(DynamicRangeLimit::Mix(items))
        })
    }

    fn weights(&self, cx: &Context, depth: u8) -> [f32; 3] {
        match self {
            DynamicRangeLimit::Keyword(k) => match k {
                RangeLimit::Standard => [1.0, 0.0, 0.0],
                RangeLimit::Constrained => [0.0, 1.0, 0.0],
                RangeLimit::NoLimit => [0.0, 0.0, 1.0],
            },
            DynamicRangeLimit::Mix(items) => {
                let mut sum = [0.0f32; 3];
                let mut total = 0.0f32;
                for (value, pct) in items {
                    let p = pct.compute(cx);
                    let w = if depth < limits::PARSE_NESTING { value.weights(cx, depth.saturating_add(1)) } else { [0.0, 0.0, 1.0] };
                    for (s, x) in sum.iter_mut().zip(w) {
                        *s += x * p;
                    }
                    total += p;
                }
                if total <= 0.0 || !total.is_finite() {
                    return [0.0, 0.0, 1.0];
                }
                sum.map(|s| s / total)
            }
        }
    }
}

impl Parse for DynamicRangeLimit {
    fn parse(input: &mut Parser) -> PResult<Self> {
        DynamicRangeLimit::parse_at(input, 0)
    }
}

impl ToCss for DynamicRangeLimit {
    fn to_css(&self, dest: &mut String) {
        match self {
            DynamicRangeLimit::Keyword(k) => dest.push_str(RANGE_LIMITS.iter().find(|(x, _)| x == k).map_or("no-limit", |(_, n)| n)),
            DynamicRangeLimit::Mix(items) => {
                dest.push_str("dynamic-range-limit-mix(");
                for (i, (value, pct)) in items.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    value.to_css(dest);
                    dest.push(' ');
                    pct.write(dest);
                }
                dest.push(')');
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedDynamicRangeLimit(pub [f32; 3]);

impl ToComputed for DynamicRangeLimit {
    type Computed = ComputedDynamicRangeLimit;
    fn to_computed(&self, cx: &Context) -> ComputedDynamicRangeLimit {
        ComputedDynamicRangeLimit(self.weights(cx, 0))
    }
}

impl ToCss for ComputedDynamicRangeLimit {
    fn to_css(&self, dest: &mut String) {
        let parts: Vec<(&str, f32)> = RANGE_LIMITS.iter().zip(self.0).filter(|(_, w)| *w > 1e-6).map(|((_, name), w)| (*name, w)).collect();
        match parts.as_slice() {
            [(name, _)] => dest.push_str(name),
            [] => dest.push_str("no-limit"),
            parts => {
                dest.push_str("dynamic-range-limit-mix(");
                for (i, (name, w)) in parts.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    dest.push_str(name);
                    dest.push(' ');
                    write_decimal(dest, w * 100.0);
                    dest.push('%');
                }
                dest.push(')');
            }
        }
    }
}

resolved_as_computed!(ComputedDynamicRangeLimit);

#[derive(Clone, PartialEq, Debug)]
pub enum FitToleranceOf<L> {
    Normal,
    Infinite,
    Lp(L),
}

pub type FitTolerance = FitToleranceOf<LengthPercentage>;
pub type ComputedFitTolerance = FitToleranceOf<ComputedLp>;

impl Parse for FitTolerance {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(FitToleranceOf::Normal);
        }
        if input.try_parse(|i| i.expect_ident_matching("infinite")).is_ok() {
            return Ok(FitToleranceOf::Infinite);
        }
        Ok(FitToleranceOf::Lp(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl<L: ToCss> ToCss for FitToleranceOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            FitToleranceOf::Normal => dest.push_str("normal"),
            FitToleranceOf::Infinite => dest.push_str("infinite"),
            FitToleranceOf::Lp(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for FitTolerance {
    type Computed = ComputedFitTolerance;
    fn to_computed(&self, cx: &Context) -> ComputedFitTolerance {
        match self {
            FitToleranceOf::Normal => FitToleranceOf::Normal,
            FitToleranceOf::Infinite => FitToleranceOf::Infinite,
            FitToleranceOf::Lp(l) => FitToleranceOf::Lp(l.compute(cx, Range::NonNegative)),
        }
    }
}

resolved_as_computed!(ComputedFitTolerance);

#[derive(Clone, PartialEq, Debug)]
pub struct TextFitOf<P> {
    pub kind: &'static str,
    pub method: Option<&'static str>,
    pub limit: Option<P>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum FitPercent {
    Value(f32),
    Calc(Box<Calc>),
}

impl FitPercent {
    fn parse(input: &mut Parser) -> PResult<FitPercent> {
        let token = input.next()?.clone();
        match token {
            Token::Percentage { unit_value, .. } if unit_value >= 0.0 => Ok(FitPercent::Value(unit_value * 100.0)),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(FitPercent::Calc(Box::new(parse_math_function(input, &name, Accept::Percentage)?)))
            }
            _ => invalid(),
        }
    }

    fn compute(&self, cx: &Context) -> f32 {
        match self {
            FitPercent::Value(v) => *v,
            FitPercent::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) => finite(l.value).max(0.0),
                _ => 0.0,
            },
        }
    }
}

impl Percent for FitPercent {
    fn literal(&self) -> Option<f32> {
        match self {
            FitPercent::Value(v) => Some(*v),
            FitPercent::Calc(_) => None,
        }
    }

    fn write(&self, dest: &mut String) {
        match self {
            FitPercent::Value(v) => {
                write_decimal(dest, *v);
                dest.push('%');
            }
            FitPercent::Calc(c) => c.to_css(dest),
        }
    }
}

pub type TextFit = TextFitOf<FitPercent>;
pub type ComputedTextFit = TextFitOf<f32>;

impl Parse for TextFit {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let word = keyword(input)?;
        let Some(kind) = ["none", "grow", "shrink"].into_iter().find(|k| *k == word) else { return invalid() };
        let method = input.try_parse(|i| {
            let word = keyword(i)?;
            ["consistent", "per-line", "per-line-all"].into_iter().find(|k| *k == word).ok_or_else(|| cssparser::ParseError::<()>::custom(()))
        });
        let limit = input.try_parse(FitPercent::parse).ok();
        Ok(TextFitOf { kind, method: method.ok(), limit })
    }
}

impl<P: Percent> ToCss for TextFitOf<P> {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(self.kind);
        if let Some(m) = self.method {
            dest.push(' ');
            dest.push_str(m);
        }
        if let Some(p) = &self.limit {
            dest.push(' ');
            p.write(dest);
        }
    }
}

impl ToComputed for TextFit {
    type Computed = ComputedTextFit;
    fn to_computed(&self, cx: &Context) -> ComputedTextFit {
        let method = self.method.filter(|m| *m != "consistent");
        TextFitOf { kind: self.kind, method, limit: self.limit.as_ref().map(|p| p.compute(cx)) }
    }
}

resolved_as_computed!(ComputedTextFit);

#[derive(Clone, PartialEq, Debug)]
pub enum ResolutionValue {
    Value(f32, Unit),
    Calc(Box<Calc>),
}

impl ToCss for ResolutionValue {
    fn to_css(&self, dest: &mut String) {
        match self {
            ResolutionValue::Value(v, unit) => {
                write_number(dest, *v);
                dest.push_str(unit.name());
            }
            ResolutionValue::Calc(c) => c.to_css(dest),
        }
    }
}

fn resolution(input: &mut Parser) -> PResult<ResolutionValue> {
    let token = input.next()?.clone();
    match token {
        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
            Some(u) if u.base() == Some(Base::Resolution) => Ok(ResolutionValue::Value(value, u)),
            _ => invalid(),
        },
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            Ok(ResolutionValue::Calc(Box::new(parse_math_function(input, &name, Accept::Resolution)?)))
        }
        _ => invalid(),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ImageResolution {
    pub from_image: bool,
    pub resolution: Option<ResolutionValue>,
    pub snap: bool,
}

impl Parse for ImageResolution {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let snap_first = input.try_parse(|i| i.expect_ident_matching("snap")).is_ok();
        let mut value = ImageResolution { from_image: false, resolution: None, snap: snap_first };
        for _ in 0..2 {
            if !value.from_image && input.try_parse(|i| i.expect_ident_matching("from-image")).is_ok() {
                value.from_image = true;
            } else if value.resolution.is_none()
                && let Ok(r) = input.try_parse(resolution)
            {
                value.resolution = Some(r);
            } else {
                break;
            }
        }
        if !value.from_image && value.resolution.is_none() {
            return invalid();
        }
        if !snap_first {
            value.snap = input.try_parse(|i| i.expect_ident_matching("snap")).is_ok();
        }
        Ok(value)
    }
}

impl ToCss for ImageResolution {
    fn to_css(&self, dest: &mut String) {
        let mut parts: Vec<String> = Vec::new();
        if self.from_image {
            parts.push("from-image".to_owned());
        }
        if let Some(r) = &self.resolution {
            let mut s = String::new();
            r.to_css(&mut s);
            parts.push(s);
        }
        if self.snap {
            parts.push("snap".to_owned());
        }
        dest.push_str(&parts.join(" "));
    }
}

impl ToComputed for ImageResolution {
    type Computed = ImageResolution;
    fn to_computed(&self, _cx: &Context) -> ImageResolution {
        self.clone()
    }
}

resolved_as_computed!(ImageResolution);

#[derive(Clone, PartialEq, Debug)]
pub enum ClipItemOf<L, F> {
    Lp(L),
    Flex(F),
}

#[derive(Clone, PartialEq, Debug)]
pub struct BorderClipOf<L, F>(pub Vec<ClipItemOf<L, F>>);

pub type BorderClip = BorderClipOf<LengthPercentage, Flex>;
pub type ComputedBorderClip = BorderClipOf<ComputedLp, f32>;

struct Fr(f32);

impl ToCss for Fr {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push_str("fr");
    }
}

impl Parse for BorderClip {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(BorderClipOf(Vec::new()));
        }
        let mut items = Vec::new();
        loop {
            if let Ok(f) = input.try_parse(parse_flex) {
                items.push(ClipItemOf::Flex(f));
            } else if let Ok(l) = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)) {
                items.push(ClipItemOf::Lp(l));
            } else {
                break;
            }
            if items.len() > limits::BORDER_CLIP_VALUES {
                return invalid();
            }
        }
        if items.is_empty() { invalid() } else { Ok(BorderClipOf(items)) }
    }
}

impl ToCss for BorderClip {
    fn to_css(&self, dest: &mut String) {
        write_clip(dest, &self.0, |item, dest| match item {
            ClipItemOf::Lp(l) => l.to_css(dest),
            ClipItemOf::Flex(f) => f.to_css(dest),
        });
    }
}

impl ToCss for ComputedBorderClip {
    fn to_css(&self, dest: &mut String) {
        write_clip(dest, &self.0, |item, dest| match item {
            ClipItemOf::Lp(l) => l.to_css(dest),
            ClipItemOf::Flex(f) => Fr(*f).to_css(dest),
        });
    }
}

fn write_clip<T>(dest: &mut String, items: &[T], write: impl Fn(&T, &mut String)) {
    if items.is_empty() {
        dest.push_str("none");
    }
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        write(item, dest);
    }
}

impl ToComputed for BorderClip {
    type Computed = ComputedBorderClip;
    fn to_computed(&self, cx: &Context) -> ComputedBorderClip {
        BorderClipOf(
            self.0
                .iter()
                .map(|item| match item {
                    ClipItemOf::Lp(l) => ClipItemOf::Lp(l.compute(cx, Range::NonNegative)),
                    ClipItemOf::Flex(f) => ClipItemOf::Flex(f.compute(cx)),
                })
                .collect(),
        )
    }
}

resolved_as_computed!(ComputedBorderClip);
