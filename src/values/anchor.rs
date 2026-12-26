use cssparser::Parser;

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_ident};
use crate::anchoring::{Flip, is_horizontal, opposite};
use crate::limits;
use crate::properties::{LogicalSide, PhysicalSide, WritingAxes};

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tracks {
    pub from: u8,
    pub to: u8,
}

impl Tracks {
    pub const ALL: Tracks = Tracks { from: 0, to: 3 };
    const MIDDLE: Tracks = Tracks { from: 1, to: 2 };

    fn towards(side: PhysicalSide, span: bool) -> Tracks {
        match (matches!(side, PhysicalSide::Left | PhysicalSide::Top), span) {
            (true, false) => Tracks { from: 0, to: 1 },
            (true, true) => Tracks { from: 0, to: 2 },
            (false, false) => Tracks { from: 2, to: 3 },
            (false, true) => Tracks { from: 1, to: 3 },
        }
    }

    fn mirrored(self) -> Tracks {
        Tracks { from: 3 - self.to.min(3), to: 3 - self.from.min(3) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region {
    pub x: Tracks,
    pub y: Tracks,
}

impl Region {
    pub fn flipped(self, flip: Flip) -> Region {
        let moved = |tracks: Tracks, start: PhysicalSide| {
            let to = flip.side(start);
            let same = matches!(to, PhysicalSide::Left | PhysicalSide::Top);
            (is_horizontal(to), if same { tracks } else { tracks.mirrored() })
        };
        let mut out = self;
        for (horizontal, tracks) in [moved(self.x, PhysicalSide::Left), moved(self.y, PhysicalSide::Top)] {
            if horizontal {
                out.x = tracks;
            } else {
                out.y = tracks;
            }
        }
        out
    }
}

fn side_of(word: &str, first: bool, container: WritingAxes, own: WritingAxes) -> Option<PhysicalSide> {
    let (axes, word) = match word.strip_prefix("self-") {
        Some(rest) => (own, rest),
        None => (container, word),
    };
    let (axis, end) = match word {
        "left" => return Some(PhysicalSide::Left),
        "right" => return Some(PhysicalSide::Right),
        "top" => return Some(PhysicalSide::Top),
        "bottom" => return Some(PhysicalSide::Bottom),
        "start" => ("", false),
        "end" => ("", true),
        _ => match (word.strip_suffix("-start"), word.strip_suffix("-end")) {
            (Some(axis), _) => (axis, false),
            (None, Some(axis)) => (axis, true),
            (None, None) => return None,
        },
    };
    let block = match axis {
        "x" => axes.vertical,
        "y" => !axes.vertical,
        "block" => true,
        "inline" => false,
        _ => first,
    };
    let start = axes.physical(if block { LogicalSide::BlockStart } else { LogicalSide::InlineStart });
    Some(if end { opposite(start) } else { start })
}

impl Area {
    pub fn region(self, container: WritingAxes, own: WritingAxes) -> Region {
        let part = |word: &'static str, first: bool| {
            let (span, side) = match word.strip_prefix("span-") {
                Some(rest) => (true, rest),
                None => (false, word),
            };
            match side_of(side, first, container, own) {
                Some(side) => (Some(is_horizontal(side)), Tracks::towards(side, span)),
                None if word == SPAN_ALL => (None, Tracks::ALL),
                None => (None, Tracks::MIDDLE),
            }
        };
        let (first, second) = (part(self.first, true), part(self.second, false));
        let first_is_x = first.0.or(second.0.map(|x| !x)).unwrap_or(container.vertical);
        if first_is_x { Region { x: first.1, y: second.1 } } else { Region { x: second.1, y: first.1 } }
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

impl PositionArea {
    pub fn area(&self) -> Option<Area> {
        match self {
            PositionArea::None => None,
            PositionArea::Area(area) => Some(*area),
        }
    }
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

fn dashed_list(input: &mut Parser) -> PResult<Vec<Box<str>>> {
    let mut names = vec![dashed_ident(input)?];
    while input.try_parse(|i| i.expect_comma()).is_ok() {
        if names.len() == limits::NAME_LIST {
            return invalid();
        }
        names.push(dashed_ident(input)?);
    }
    Ok(names)
}

fn write_list(dest: &mut String, names: &[Box<str>]) {
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            dest.push_str(", ");
        }
        write_ident(dest, name);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct AnchorName(pub Vec<Box<str>>);

impl Parse for AnchorName {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(AnchorName(Vec::new()));
        }
        Ok(AnchorName(dashed_list(input)?))
    }
}

impl ToCss for AnchorName {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        write_list(dest, &self.0);
    }
}

impl ToComputed for AnchorName {
    type Computed = AnchorName;
    fn to_computed(&self, _cx: &Context) -> AnchorName {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum NameScope {
    None,
    All,
    Names(Vec<Box<str>>),
}

impl Parse for NameScope {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(word) = input.try_parse(|i| match i.expect_ident()?.to_ascii_lowercase().as_str() {
            "none" => Ok(NameScope::None),
            "all" => Ok(NameScope::All),
            _ => invalid(),
        }) {
            return Ok(word);
        }
        Ok(NameScope::Names(dashed_list(input)?))
    }
}

impl ToCss for NameScope {
    fn to_css(&self, dest: &mut String) {
        match self {
            NameScope::None => dest.push_str("none"),
            NameScope::All => dest.push_str("all"),
            NameScope::Names(names) => write_list(dest, names),
        }
    }
}

impl ToComputed for NameScope {
    type Computed = NameScope;
    fn to_computed(&self, _cx: &Context) -> NameScope {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum PositionAnchor {
    Normal,
    None,
    Auto,
    MatchParent,
    Named(Box<str>),
}

impl Parse for PositionAnchor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(word) = input.try_parse(|i| match i.expect_ident()?.to_ascii_lowercase().as_str() {
            "normal" => Ok(PositionAnchor::Normal),
            "none" => Ok(PositionAnchor::None),
            "auto" => Ok(PositionAnchor::Auto),
            "match-parent" => Ok(PositionAnchor::MatchParent),
            _ => invalid(),
        }) {
            return Ok(word);
        }
        Ok(PositionAnchor::Named(dashed_ident(input)?))
    }
}

impl ToCss for PositionAnchor {
    fn to_css(&self, dest: &mut String) {
        match self {
            PositionAnchor::Normal => dest.push_str("normal"),
            PositionAnchor::None => dest.push_str("none"),
            PositionAnchor::Auto => dest.push_str("auto"),
            PositionAnchor::MatchParent => dest.push_str("match-parent"),
            PositionAnchor::Named(name) => write_ident(dest, name),
        }
    }
}

impl ToComputed for PositionAnchor {
    type Computed = PositionAnchor;
    fn to_computed(&self, _cx: &Context) -> PositionAnchor {
        self.clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PositionVisibility {
    pub anchor_valid: bool,
    pub anchor_visible: bool,
    pub no_overflow: bool,
}

impl Parse for PositionVisibility {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("always")).is_ok() {
            return Ok(PositionVisibility { anchor_valid: false, anchor_visible: false, no_overflow: false });
        }
        let mut out = PositionVisibility { anchor_valid: false, anchor_visible: false, no_overflow: false };
        let mut any = false;
        while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
            let slot = match word.as_str() {
                "anchor-valid" => &mut out.anchor_valid,
                "anchor-visible" => &mut out.anchor_visible,
                "no-overflow" => &mut out.no_overflow,
                _ => return invalid(),
            };
            if *slot {
                return invalid();
            }
            *slot = true;
            any = true;
        }
        if any { Ok(out) } else { invalid() }
    }
}

impl ToCss for PositionVisibility {
    fn to_css(&self, dest: &mut String) {
        let words: Vec<&str> = [(self.anchor_valid, "anchor-valid"), (self.anchor_visible, "anchor-visible"), (self.no_overflow, "no-overflow")]
            .into_iter()
            .filter_map(|(on, word)| on.then_some(word))
            .collect();
        if words.is_empty() {
            dest.push_str("always");
        }
        dest.push_str(&words.join(" "));
    }
}

impl ToComputed for PositionVisibility {
    type Computed = PositionVisibility;
    fn to_computed(&self, _cx: &Context) -> PositionVisibility {
        *self
    }
}

resolved_as_computed!(AnchorName, NameScope, PositionAnchor, PositionVisibility);
