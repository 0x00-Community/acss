use cssparser::Parser;

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_ident};
use crate::limits;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    X,
    Y,
    Block,
    Inline,
    SelfBlock,
    SelfInline,
    Start,
    SelfStart,
    Either,
}

impl Class {
    fn first_slot(self) -> bool {
        matches!(self, Class::X | Class::Block | Class::SelfBlock)
    }

    fn second_slot(self) -> bool {
        matches!(self, Class::Y | Class::Inline | Class::SelfInline)
    }

    fn axis_specific(self) -> bool {
        self.first_slot() || self.second_slot()
    }

    fn partner(self) -> Option<Class> {
        match self {
            Class::X => Some(Class::Y),
            Class::Y => Some(Class::X),
            Class::Block => Some(Class::Inline),
            Class::Inline => Some(Class::Block),
            Class::SelfBlock => Some(Class::SelfInline),
            Class::SelfInline => Some(Class::SelfBlock),
            Class::Start | Class::SelfStart | Class::Either => None,
        }
    }
}

const KEYWORDS: &[(&str, Class)] = &[
    ("left", Class::X),
    ("right", Class::X),
    ("span-left", Class::X),
    ("span-right", Class::X),
    ("x-start", Class::X),
    ("x-end", Class::X),
    ("span-x-start", Class::X),
    ("span-x-end", Class::X),
    ("self-x-start", Class::X),
    ("self-x-end", Class::X),
    ("span-self-x-start", Class::X),
    ("span-self-x-end", Class::X),
    ("top", Class::Y),
    ("bottom", Class::Y),
    ("span-top", Class::Y),
    ("span-bottom", Class::Y),
    ("y-start", Class::Y),
    ("y-end", Class::Y),
    ("span-y-start", Class::Y),
    ("span-y-end", Class::Y),
    ("self-y-start", Class::Y),
    ("self-y-end", Class::Y),
    ("span-self-y-start", Class::Y),
    ("span-self-y-end", Class::Y),
    ("block-start", Class::Block),
    ("block-end", Class::Block),
    ("span-block-start", Class::Block),
    ("span-block-end", Class::Block),
    ("inline-start", Class::Inline),
    ("inline-end", Class::Inline),
    ("span-inline-start", Class::Inline),
    ("span-inline-end", Class::Inline),
    ("self-block-start", Class::SelfBlock),
    ("self-block-end", Class::SelfBlock),
    ("span-self-block-start", Class::SelfBlock),
    ("span-self-block-end", Class::SelfBlock),
    ("self-inline-start", Class::SelfInline),
    ("self-inline-end", Class::SelfInline),
    ("span-self-inline-start", Class::SelfInline),
    ("span-self-inline-end", Class::SelfInline),
    ("start", Class::Start),
    ("end", Class::Start),
    ("span-start", Class::Start),
    ("span-end", Class::Start),
    ("self-start", Class::SelfStart),
    ("self-end", Class::SelfStart),
    ("span-self-start", Class::SelfStart),
    ("span-self-end", Class::SelfStart),
    ("center", Class::Either),
    ("span-all", Class::Either),
];

const SPAN_ALL: &str = "span-all";
const CENTER: &str = "center";

fn keyword(word: &str) -> Option<(&'static str, Class)> {
    KEYWORDS.iter().find(|(w, _)| w.eq_ignore_ascii_case(word)).copied()
}

fn class_of(word: &str) -> Class {
    keyword(word).map_or(Class::Either, |(_, c)| c)
}

fn short_form(word: &'static str) -> &'static str {
    let shortened = word.replacen("block-", "", 1).replacen("inline-", "", 1);
    keyword(&shortened).map_or(word, |(w, _)| w)
}

fn long_form(word: &'static str, axis: &str) -> &'static str {
    let (head, tail) = match (word.strip_suffix("start"), word.strip_suffix("end")) {
        (Some(head), _) => (head, "start"),
        (None, Some(head)) => (head, "end"),
        (None, None) => return word,
    };
    keyword(&format!("{head}{axis}-{tail}")).map_or(word, |(w, _)| w)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area {
    first: &'static str,
    second: &'static str,
}

fn area_keyword(input: &mut Parser) -> PResult<(&'static str, Class)> {
    let ident = input.expect_ident()?.clone();
    keyword(&ident).map_or_else(invalid, Ok)
}

impl Area {
    fn canonical(a: (&'static str, Class), b: Option<(&'static str, Class)>) -> Option<Area> {
        let (aw, ac) = a;
        let (bw, bc) = match b {
            None if ac.first_slot() => return Some(Area { first: aw, second: SPAN_ALL }),
            None if ac.second_slot() => return Some(Area { first: SPAN_ALL, second: aw }),
            None => return Some(Area { first: aw, second: aw }),
            Some(b) => b,
        };
        let ordered =
            |x: (&'static str, Class), y: &'static str| if x.1.first_slot() { Area { first: x.0, second: y } } else { Area { first: y, second: x.0 } };
        match (ac.axis_specific(), bc.axis_specific()) {
            (true, false) if bc == Class::Either => Some(ordered((aw, ac), bw)),
            (false, true) if ac == Class::Either => Some(ordered((bw, bc), aw)),
            (true, true) if ac.partner() == Some(bc) => Some(ordered((aw, ac), bw)),
            (false, false) if !matches!((ac, bc), (Class::Start, Class::SelfStart) | (Class::SelfStart, Class::Start)) => Some(Area { first: aw, second: bw }),
            _ => None,
        }
    }

    fn computed(self) -> Area {
        let (fc, sc) = (class_of(self.first), class_of(self.second));
        let logical_first = matches!(fc, Class::Block | Class::SelfBlock);
        let logical_second = matches!(sc, Class::Inline | Class::SelfInline);
        if logical_first && (logical_second || self.second == CENTER) {
            return Area { first: short_form(self.first), second: if logical_second { short_form(self.second) } else { self.second } };
        }
        if logical_second && self.first == CENTER {
            return Area { first: self.first, second: short_form(self.second) };
        }
        let generic = |c: Class| matches!(c, Class::Start | Class::SelfStart);
        if generic(fc) && self.second == SPAN_ALL {
            return Area { first: long_form(self.first, "block"), second: SPAN_ALL };
        }
        if generic(sc) && self.first == SPAN_ALL {
            return Area { first: SPAN_ALL, second: long_form(self.second, "inline") };
        }
        self
    }
}

impl Parse for Area {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let a = area_keyword(input)?;
        let b = input.try_parse(area_keyword).ok();
        Area::canonical(a, b).map_or_else(invalid, Ok)
    }
}

impl ToCss for Area {
    fn to_css(&self, dest: &mut String) {
        let (fc, sc) = (class_of(self.first), class_of(self.second));
        if self.first == self.second || (sc == Class::Either && self.second == SPAN_ALL && fc.axis_specific()) {
            dest.push_str(self.first);
        } else if fc == Class::Either && self.first == SPAN_ALL && sc.axis_specific() {
            dest.push_str(self.second);
        } else {
            dest.push_str(self.first);
            dest.push(' ');
            dest.push_str(self.second);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PositionArea {
    None,
    Area(Area),
}

impl Parse for PositionArea {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(PositionArea::None);
        }
        Ok(PositionArea::Area(Area::parse(input)?))
    }
}

impl ToCss for PositionArea {
    fn to_css(&self, dest: &mut String) {
        match self {
            PositionArea::None => dest.push_str("none"),
            PositionArea::Area(a) => a.to_css(dest),
        }
    }
}

impl ToComputed for PositionArea {
    type Computed = PositionArea;
    fn to_computed(&self, _cx: &Context) -> PositionArea {
        match self {
            PositionArea::None => PositionArea::None,
            PositionArea::Area(a) => PositionArea::Area(a.computed()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TryTactic {
    FlipBlock,
    FlipInline,
    FlipStart,
    FlipX,
    FlipY,
}

impl TryTactic {
    const ALL: [TryTactic; 5] = [TryTactic::FlipBlock, TryTactic::FlipInline, TryTactic::FlipStart, TryTactic::FlipX, TryTactic::FlipY];

    pub fn keyword(self) -> &'static str {
        match self {
            TryTactic::FlipBlock => "flip-block",
            TryTactic::FlipInline => "flip-inline",
            TryTactic::FlipStart => "flip-start",
            TryTactic::FlipX => "flip-x",
            TryTactic::FlipY => "flip-y",
        }
    }
}

impl Parse for TryTactic {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let ident = input.expect_ident()?.clone();
        TryTactic::ALL.into_iter().find(|t| ident.eq_ignore_ascii_case(t.keyword())).map_or_else(invalid, Ok)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TryFallback {
    Rule { name: Option<Box<str>>, tactics: Vec<TryTactic> },
    Area(Area),
}

fn dashed_ident(input: &mut Parser) -> PResult<Box<str>> {
    let ident = input.expect_ident()?.clone();
    if ident.starts_with("--") && ident.len() > 2 { Ok(Box::from(ident.as_ref())) } else { invalid() }
}

fn tactics(input: &mut Parser) -> PResult<Vec<TryTactic>> {
    let mut out: Vec<TryTactic> = Vec::new();
    while let Ok(t) = input.try_parse(TryTactic::parse) {
        if out.contains(&t) {
            return invalid();
        }
        out.push(t);
    }
    Ok(out)
}

impl Parse for TryFallback {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut name = input.try_parse(dashed_ident).ok();
        let tactics = tactics(input)?;
        if name.is_none() && !tactics.is_empty() {
            name = input.try_parse(dashed_ident).ok();
        }
        if name.is_some() || !tactics.is_empty() {
            return Ok(TryFallback::Rule { name, tactics });
        }
        Ok(TryFallback::Area(Area::parse(input)?))
    }
}

impl ToCss for TryFallback {
    fn to_css(&self, dest: &mut String) {
        match self {
            TryFallback::Rule { name, tactics } => {
                let mut first = true;
                if let Some(n) = name {
                    write_ident(dest, n);
                    first = false;
                }
                for t in tactics {
                    if !first {
                        dest.push(' ');
                    }
                    dest.push_str(t.keyword());
                    first = false;
                }
            }
            TryFallback::Area(a) => a.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct PositionTryFallbacks(pub Vec<TryFallback>);

impl Parse for PositionTryFallbacks {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(PositionTryFallbacks(Vec::new()));
        }
        let mut items = Vec::new();
        loop {
            if items.len() == limits::POSITION_TRY_FALLBACKS {
                return invalid();
            }
            items.push(TryFallback::parse(input)?);
            if input.try_parse(|i| i.expect_comma()).is_err() {
                return Ok(PositionTryFallbacks(items));
            }
        }
    }
}

impl ToCss for PositionTryFallbacks {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, item) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            item.to_css(dest);
        }
    }
}

impl ToComputed for PositionTryFallbacks {
    type Computed = PositionTryFallbacks;
    fn to_computed(&self, _cx: &Context) -> PositionTryFallbacks {
        PositionTryFallbacks(
            self.0
                .iter()
                .map(|item| match item {
                    TryFallback::Area(a) => TryFallback::Area(a.computed()),
                    rule => rule.clone(),
                })
                .collect(),
        )
    }
}

resolved_as_computed!(PositionArea, PositionTryFallbacks);
