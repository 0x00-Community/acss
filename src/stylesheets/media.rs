use std::borrow::Cow;
use std::sync::Arc;

use cssparser::{Parser, Token};

use super::style_query::{Needs, StyleQuery, parse_style_query};

use crate::limits;
use crate::properties::custom::{CustomDeclaration, CustomValue, parse_custom};
use crate::values::calc::{Accept, Calc, Node, Unit, is_math_function, parse_math_function};
use crate::values::length::{LengthPercentage, Range};
use crate::values::{ColorGamut, Context, Device, PResult, ToCss, invalid, write_number};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kleene {
    True,
    False,
    Unknown,
}

impl Kleene {
    pub(crate) fn from_bool(b: bool) -> Kleene {
        if b { Kleene::True } else { Kleene::False }
    }

    pub(crate) fn not(self) -> Kleene {
        match self {
            Kleene::True => Kleene::False,
            Kleene::False => Kleene::True,
            Kleene::Unknown => Kleene::Unknown,
        }
    }

    pub(crate) fn and(self, other: Kleene) -> Kleene {
        match (self, other) {
            (Kleene::False, _) | (_, Kleene::False) => Kleene::False,
            (Kleene::True, Kleene::True) => Kleene::True,
            _ => Kleene::Unknown,
        }
    }

    pub(crate) fn or(self, other: Kleene) -> Kleene {
        match (self, other) {
            (Kleene::True, _) | (_, Kleene::True) => Kleene::True,
            (Kleene::False, Kleene::False) => Kleene::False,
            _ => Kleene::Unknown,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

impl Cmp {
    fn flip(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Eq => Cmp::Eq,
            Cmp::Ge => Cmp::Le,
            Cmp::Gt => Cmp::Lt,
        }
    }

    pub(crate) fn holds(self, a: f64, b: f64) -> bool {
        match self {
            Cmp::Lt => a < b,
            Cmp::Le => a <= b,
            Cmp::Eq => a == b,
            Cmp::Ge => a >= b,
            Cmp::Gt => a > b,
        }
    }

    pub(super) fn text(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Eq => "=",
            Cmp::Ge => ">=",
            Cmp::Gt => ">",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Length,
    Ratio,
    Resolution,
    Number,
    Integer,
    Keywords(&'static [&'static str]),
}

struct Feature {
    name: &'static str,
    kind: Kind,
    range: bool,
}

const PIXEL_RATIO: &str = "-webkit-device-pixel-ratio";

const FEATURES: &[Feature] = &[
    Feature { name: "width", kind: Kind::Length, range: true },
    Feature { name: "height", kind: Kind::Length, range: true },
    Feature { name: "device-width", kind: Kind::Length, range: true },
    Feature { name: "device-height", kind: Kind::Length, range: true },
    Feature { name: "aspect-ratio", kind: Kind::Ratio, range: true },
    Feature { name: "device-aspect-ratio", kind: Kind::Ratio, range: true },
    Feature { name: "resolution", kind: Kind::Resolution, range: true },
    Feature { name: PIXEL_RATIO, kind: Kind::Number, range: true },
    Feature { name: "-webkit-transform-3d", kind: Kind::Integer, range: false },
    Feature { name: "color", kind: Kind::Integer, range: true },
    Feature { name: "color-index", kind: Kind::Integer, range: true },
    Feature { name: "monochrome", kind: Kind::Integer, range: true },
    Feature { name: "grid", kind: Kind::Integer, range: false },
    Feature { name: "orientation", kind: Kind::Keywords(&["portrait", "landscape"]), range: false },
    Feature { name: "prefers-color-scheme", kind: Kind::Keywords(&["light", "dark"]), range: false },
    Feature { name: "prefers-reduced-motion", kind: Kind::Keywords(&["no-preference", "reduce"]), range: false },
    Feature { name: "prefers-reduced-transparency", kind: Kind::Keywords(&["no-preference", "reduce"]), range: false },
    Feature { name: "prefers-reduced-data", kind: Kind::Keywords(&["no-preference", "reduce"]), range: false },
    Feature { name: "prefers-contrast", kind: Kind::Keywords(&["no-preference", "less", "more", "custom"]), range: false },
    Feature { name: "forced-colors", kind: Kind::Keywords(&["none", "active"]), range: false },
    Feature { name: "inverted-colors", kind: Kind::Keywords(&["none", "inverted"]), range: false },
    Feature { name: "hover", kind: Kind::Keywords(&["none", "hover"]), range: false },
    Feature { name: "any-hover", kind: Kind::Keywords(&["none", "hover"]), range: false },
    Feature { name: "pointer", kind: Kind::Keywords(&["none", "coarse", "fine"]), range: false },
    Feature { name: "any-pointer", kind: Kind::Keywords(&["none", "coarse", "fine"]), range: false },
    Feature { name: "scripting", kind: Kind::Keywords(&["none", "initial-only", "enabled"]), range: false },
    Feature { name: "update", kind: Kind::Keywords(&["none", "slow", "fast"]), range: false },
    Feature { name: "overflow-block", kind: Kind::Keywords(&["none", "scroll", "paged"]), range: false },
    Feature { name: "overflow-inline", kind: Kind::Keywords(&["none", "scroll"]), range: false },
    Feature { name: "color-gamut", kind: Kind::Keywords(&["srgb", "p3", "rec2020"]), range: false },
    Feature { name: "dynamic-range", kind: Kind::Keywords(&["standard", "high"]), range: false },
    Feature { name: "video-dynamic-range", kind: Kind::Keywords(&["standard", "high"]), range: false },
    Feature { name: "display-mode", kind: Kind::Keywords(&["fullscreen", "standalone", "minimal-ui", "browser", "picture-in-picture"]), range: false },
];

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Length(LengthPercentage),
    Number(f64),
    Ratio(Box<Value>, Box<Value>),
    Resolution(f64, Unit),
    Calc(Box<Calc>),
    Ident(String),
    Unparsed(Kind, Arc<CustomValue>),
}

impl Value {
    fn sized_by_viewport(&self) -> bool {
        match self {
            Value::Length(LengthPercentage::Length(_, unit)) => crate::values::calc::viewport_or_container_unit(*unit),
            Value::Length(LengthPercentage::Calc(c)) | Value::Calc(c) => c.has_viewport_or_container_units(),
            Value::Ratio(a, b) => a.sized_by_viewport() || b.sized_by_viewport(),
            Value::Unparsed(_, css) => {
                let mut needs = Needs::default();
                needs.value(css);
                needs.viewport
            }
            Value::Length(LengthPercentage::Percentage(_)) | Value::Number(_) | Value::Resolution(..) | Value::Ident(_) => false,
        }
    }

    fn tree_counting(&self) -> bool {
        match self {
            Value::Length(LengthPercentage::Calc(c)) | Value::Calc(c) => c.has_tree_counting(),
            Value::Ratio(a, b) => a.tree_counting() || b.tree_counting(),
            Value::Length(_) | Value::Number(_) | Value::Resolution(..) | Value::Ident(_) | Value::Unparsed(..) => false,
        }
    }

    fn to_css(&self, dest: &mut String) {
        match self {
            Value::Length(l) => l.to_css(dest),
            Value::Number(n) => write_number(dest, *n as f32),
            Value::Ratio(a, b) => {
                a.to_css(dest);
                dest.push_str(" / ");
                b.to_css(dest);
            }
            Value::Resolution(v, u) => {
                write_number(dest, *v as f32);
                dest.push_str(u.name());
            }
            Value::Calc(c) => c.to_css(dest),
            Value::Ident(i) => dest.push_str(i),
            Value::Unparsed(_, css) => dest.push_str(&css.css),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Condition {
    Feature { name: &'static str, prefix: Option<Cmp>, value: Option<Value> },
    Range { name: &'static str, low: Option<(Value, Cmp)>, high: Option<(Cmp, Value)> },
    Not(Box<Condition>),
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Style(Box<StyleQuery>),
    ScrollState { query: Box<Condition>, bare: bool },
    Unknown(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Qualifier {
    Not,
    Only,
}

#[derive(Clone, PartialEq, Debug)]
pub struct MediaQuery {
    pub qualifier: Option<Qualifier>,
    pub media_type: Option<String>,
    pub condition: Option<Condition>,
    pub never: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct MediaList(pub Vec<MediaQuery>);

const CONTAINER_FEATURES: &[Feature] = &[
    Feature { name: "width", kind: Kind::Length, range: true },
    Feature { name: "height", kind: Kind::Length, range: true },
    Feature { name: "inline-size", kind: Kind::Length, range: true },
    Feature { name: "block-size", kind: Kind::Length, range: true },
    Feature { name: "aspect-ratio", kind: Kind::Ratio, range: true },
    Feature { name: "orientation", kind: Kind::Keywords(&["portrait", "landscape"]), range: false },
];

macro_rules! edges {
    ($($more:literal),*) => {
        Kind::Keywords(&["none", "top", "right", "bottom", "left", "block-start", "inline-start", "block-end", "inline-end", $($more),*])
    };
}

const SCROLL_FEATURES: &[Feature] = &[
    Feature { name: "stuck", kind: edges!(), range: false },
    Feature { name: "snapped", kind: Kind::Keywords(&["none", "x", "y", "block", "inline", "both"]), range: false },
    Feature { name: "scrollable", kind: edges!("x", "y", "block", "inline"), range: false },
    Feature { name: "scrolled", kind: edges!("x", "y", "block", "inline"), range: false },
];

struct Features {
    list: &'static [Feature],
    element: bool,
    functions: bool,
}

const MEDIA: Features = Features { list: FEATURES, element: false, functions: false };

const CONTAINER: Features = Features { list: CONTAINER_FEATURES, element: true, functions: true };

const SCROLL_STATE: Features = Features { list: SCROLL_FEATURES, element: true, functions: false };

type Table = &'static Features;

fn feature(name: &str, table: Table) -> Option<(&'static Feature, Option<Cmp>)> {
    let lower = name.to_ascii_lowercase();
    let (prefix, bare) = if let Some(rest) = lower.strip_prefix("-webkit-min-") {
        (Some(Cmp::Ge), format!("-webkit-{rest}"))
    } else if let Some(rest) = lower.strip_prefix("-webkit-max-") {
        (Some(Cmp::Le), format!("-webkit-{rest}"))
    } else if let Some(rest) = lower.strip_prefix("min-").filter(|rest| !rest.starts_with('-')) {
        (Some(Cmp::Ge), rest.to_owned())
    } else if let Some(rest) = lower.strip_prefix("max-").filter(|rest| !rest.starts_with('-')) {
        (Some(Cmp::Le), rest.to_owned())
    } else {
        (None, lower)
    };
    let f = table.list.iter().find(|f| f.name == bare)?;
    if prefix.is_some() && !f.range {
        return None;
    }
    Some((f, prefix))
}

fn feature_value(input: &mut Parser, kind: Kind, table: Table) -> PResult<Value> {
    if table.element
        && let Ok(value) = input.try_parse(|i| unparsed_value(i, kind))
    {
        return Ok(value);
    }
    let value = parse_value(input, kind)?;
    if !table.element && value.tree_counting() { invalid() } else { Ok(value) }
}

pub(super) fn until_comparison<'i>(input: &mut Parser<'i>) -> &'i str {
    let start = input.position();
    loop {
        let state = input.state();
        match input.next() {
            Ok(Token::Delim('<' | '>' | '=')) => {
                let text = input.slice_from(start);
                input.reset(&state);
                return text.trim_end_matches(['<', '>', '=']);
            }
            Ok(_) => {}
            Err(_) => return input.slice_from(start),
        }
    }
}

fn unparsed_value(input: &mut Parser, kind: Kind) -> PResult<Value> {
    let mut parser = Parser::new(until_comparison(input));
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    match parser.parse_entirely(parse_custom) {
        Ok(CustomDeclaration::Value(value)) if value.references => Ok(Value::Unparsed(kind, value)),
        _ => invalid(),
    }
}

pub(crate) fn settled_value(text: &str, kind: Kind) -> Option<Value> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(|i| parse_value(i, kind)).ok()
}

fn parse_value(input: &mut Parser, kind: Kind) -> PResult<Value> {
    match kind {
        Kind::Length => match LengthPercentage::parse_with(input, Range::All, false)? {
            LengthPercentage::Calc(c) if c.has_random() => invalid(),
            length => Ok(Value::Length(length)),
        },
        Kind::Number => match input.next()?.clone() {
            Token::Number { value, .. } => Ok(Value::Number(f64::from(value))),
            Token::Function(ref name) if is_math_function(name) => math(input, name, Accept::Number),
            _ => invalid(),
        },
        Kind::Integer => {
            let token = input.next()?.clone();
            match token {
                Token::Number { int_value: Some(v), .. } => Ok(Value::Number(f64::from(v))),
                Token::Function(ref name) if is_math_function(name) => math(input, name, Accept::Integer),
                _ => invalid(),
            }
        }
        Kind::Ratio => {
            let a = number(input)?;
            let b = if input.try_parse(|i| i.expect_delim('/')).is_ok() { number(input)? } else { Value::Number(1.0) };
            Ok(Value::Ratio(Box::new(a), Box::new(b)))
        }
        Kind::Resolution => {
            let token = input.next()?.clone();
            match token {
                Token::Dimension { value, ref unit, .. } if value >= 0.0 => match Unit::from_name(unit) {
                    Some(u) if u.base() == Some(crate::values::calc::Base::Resolution) => Ok(Value::Resolution(f64::from(value), u)),
                    _ => invalid(),
                },
                Token::Function(ref name) if is_math_function(name) => math(input, name, Accept::Resolution),
                _ => invalid(),
            }
        }
        Kind::Keywords(words) => {
            let ident = input.expect_ident()?.to_ascii_lowercase();
            if words.contains(&ident.as_str()) { Ok(Value::Ident(ident)) } else { invalid() }
        }
    }
}

fn number(input: &mut Parser) -> PResult<Value> {
    let token = input.next()?.clone();
    match token {
        Token::Number { value, .. } if value >= 0.0 => Ok(Value::Number(f64::from(value))),
        Token::Function(ref name) if is_math_function(name) => math(input, name, Accept::Number),
        _ => invalid(),
    }
}

fn math(input: &mut Parser, name: &str, accept: Accept) -> PResult<Value> {
    let c = parse_math_function(input, name, accept)?;
    if c.has_random() {
        return invalid();
    }
    Ok(Value::Calc(Box::new(c)))
}

pub(super) fn comparison(input: &mut Parser) -> PResult<Cmp> {
    let first = input.next()?.clone();
    let base = match first {
        Token::Delim('<') => Cmp::Lt,
        Token::Delim('>') => Cmp::Gt,
        Token::Delim('=') => return Ok(Cmp::Eq),
        _ => return invalid(),
    };
    let state = input.state();
    if let Ok(Token::Delim('=')) = input.next_including_whitespace() {
        return Ok(match base {
            Cmp::Lt => Cmp::Le,
            _ => Cmp::Ge,
        });
    }
    input.reset(&state);
    Ok(base)
}

pub(super) fn same_direction(a: Cmp, b: Cmp) -> bool {
    matches!((a, b), (Cmp::Lt | Cmp::Le, Cmp::Lt | Cmp::Le) | (Cmp::Gt | Cmp::Ge, Cmp::Gt | Cmp::Ge))
}

fn parse_in_parens(input: &mut Parser, depth: u8, table: Table) -> PResult<Condition> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    let start = input.position();
    let token = input.next()?.clone();
    match token {
        Token::ParenthesisBlock => {
            let inner = input.parse_nested_block(|i| {
                let condition = i.try_parse(|i| {
                    let condition = parse_condition(i, depth + 1, true, table)?;
                    i.expect_exhausted()?;
                    Ok::<_, cssparser::ParseError<()>>(condition)
                });
                if let Ok(c) = condition {
                    return Ok(c);
                }
                if let Ok(c) = i.try_parse(|i| parse_feature(i, table)) {
                    return Ok(c);
                }
                while i.next().is_ok() {}
                invalid()
            });
            match inner {
                Ok(c) => Ok(c),
                Err(_) => Ok(Condition::Unknown(crate::properties::custom::trim_css(input.slice_from(start)).to_owned())),
            }
        }
        Token::Function(ref name) if table.functions && name.eq_ignore_ascii_case("scroll-state") => {
            let inner = input.parse_nested_block(|i| {
                let query = i
                    .try_parse(|i| Ok::<_, cssparser::ParseError<()>>(Condition::ScrollState { query: Box::new(parse_feature(i, &SCROLL_STATE)?), bare: true }))
                    .or_else(|_| {
                        i.try_parse(|i| {
                            let query = parse_condition(i, depth.saturating_add(1), true, &SCROLL_STATE)?;
                            i.expect_exhausted()?;
                            if query.has_unknown() { invalid() } else { Ok(Condition::ScrollState { query: Box::new(query), bare: false }) }
                        })
                    });
                while i.next().is_ok() {}
                query
            });
            Ok(inner.unwrap_or_else(|_| Condition::Unknown(crate::properties::custom::trim_css(input.slice_from(start)).to_owned())))
        }
        Token::Function(ref name) if table.functions && name.eq_ignore_ascii_case("style") => {
            let inner = input.parse_nested_block(|i| {
                let query = i.try_parse(|i| {
                    let query = parse_style_query(i, depth.saturating_add(1))?;
                    i.expect_exhausted()?;
                    Ok::<_, cssparser::ParseError<()>>(query)
                });
                while i.next().is_ok() {}
                query
            });
            Ok(match inner {
                Ok(query) => Condition::Style(Box::new(query)),
                Err(_) => Condition::Unknown(crate::properties::custom::trim_css(input.slice_from(start)).to_owned()),
            })
        }
        Token::Function(_) => {
            input.parse_nested_block(|i| {
                while i.next().is_ok() {}
                Ok::<(), cssparser::ParseError<()>>(())
            })?;
            Ok(Condition::Unknown(crate::properties::custom::trim_css(input.slice_from(start)).to_owned()))
        }
        _ => invalid(),
    }
}

fn parse_feature(input: &mut Parser, table: Table) -> PResult<Condition> {
    if let Ok(c) = input.try_parse(|i| {
        let name = i.expect_ident()?.clone();
        let (f, prefix) = feature(&name, table).ok_or_else(|| cssparser::ParseError::<()>::custom(()))?;
        if i.is_exhausted() {
            if prefix.is_some() {
                return invalid();
            }
            return Ok(Condition::Feature { name: f.name, prefix: None, value: None });
        }
        i.expect_colon()?;
        let value = feature_value(i, f.kind, table)?;
        i.expect_exhausted()?;
        Ok(Condition::Feature { name: f.name, prefix, value: Some(value) })
    }) {
        return Ok(c);
    }
    if let Ok(c) = input.try_parse(|i| {
        let name = i.expect_ident()?.clone();
        let (f, prefix) = feature(&name, table).ok_or_else(|| cssparser::ParseError::<()>::custom(()))?;
        if prefix.is_some() || !f.range {
            return invalid();
        }
        let cmp = comparison(i)?;
        let value = feature_value(i, f.kind, table)?;
        i.expect_exhausted()?;
        Ok(Condition::Range { name: f.name, low: None, high: Some((cmp, value)) })
    }) {
        return Ok(c);
    }
    let mut kinds = table.list.iter().filter(|f| f.range).map(|f| f.kind).collect::<Vec<_>>();
    kinds.dedup();
    for kind in kinds {
        if let Ok(c) = input.try_parse(|i| {
            let low = feature_value(i, kind, table)?;
            let c1 = comparison(i)?;
            let name = i.expect_ident()?.clone();
            let (f, prefix) = feature(&name, table).ok_or_else(|| cssparser::ParseError::<()>::custom(()))?;
            if prefix.is_some() || !f.range || f.kind != kind {
                return invalid();
            }
            if i.is_exhausted() {
                return Ok(Condition::Range { name: f.name, low: Some((low, c1)), high: None });
            }
            let c2 = comparison(i)?;
            if !same_direction(c1, c2) {
                return invalid();
            }
            let high = feature_value(i, kind, table)?;
            i.expect_exhausted()?;
            Ok(Condition::Range { name: f.name, low: Some((low, c1)), high: Some((c2, high)) })
        }) {
            return Ok(c);
        }
    }
    invalid()
}

fn parse_condition(input: &mut Parser, depth: u8, allow_or: bool, table: Table) -> PResult<Condition> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        let inner = parse_in_parens(input, depth + 1, table)?;
        return Ok(Condition::Not(Box::new(inner)));
    }
    let first = parse_in_parens(input, depth + 1, table)?;
    let mut items = vec![first];
    let mut joiner: Option<bool> = None;
    loop {
        let state = input.state();
        let word = match input.next() {
            Ok(Token::Ident(w)) => w.to_ascii_lowercase(),
            _ => {
                input.reset(&state);
                break;
            }
        };
        let is_and = match word.as_str() {
            "and" => true,
            "or" if allow_or => false,
            _ => {
                input.reset(&state);
                break;
            }
        };
        if joiner.is_some_and(|j| j != is_and) {
            return invalid();
        }
        joiner = Some(is_and);
        items.push(parse_in_parens(input, depth + 1, table)?);
    }
    Ok(match (joiner, items.len()) {
        (_, 1) => items.pop().unwrap_or(Condition::Unknown(String::new())),
        (Some(false), _) => Condition::Or(items),
        _ => Condition::And(items),
    })
}

pub(crate) fn parse_container_condition(input: &mut Parser) -> PResult<Condition> {
    parse_condition(input, 0, true, &CONTAINER)
}

pub(super) fn parse_media_condition(input: &mut Parser) -> PResult<Condition> {
    parse_condition(input, 0, true, &MEDIA)
}

pub(crate) fn media_holds(input: &mut Parser, device: &Device) -> bool {
    let feature = input.try_parse(|i| {
        let feature = parse_feature(i, &MEDIA)?;
        i.expect_exhausted()?;
        Ok::<_, cssparser::ParseError<()>>(feature)
    });
    match feature {
        Ok(feature) => feature.holds(device),
        Err(_) => parse_query(input).is_ok_and(|query| query.matches(device)),
    }
}

fn parse_query(input: &mut Parser) -> PResult<MediaQuery> {
    if let Ok(condition) = input.try_parse(|i| {
        let c = parse_condition(i, 0, true, &MEDIA)?;
        i.expect_exhausted()?;
        Ok::<_, cssparser::ParseError<()>>(c)
    }) {
        return Ok(MediaQuery { qualifier: None, media_type: None, condition: Some(condition), never: false });
    }
    let mut qualifier = None;
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        qualifier = Some(Qualifier::Not);
    } else if input.try_parse(|i| i.expect_ident_matching("only")).is_ok() {
        qualifier = Some(Qualifier::Only);
    }
    let media_type = input.expect_ident()?.to_ascii_lowercase();
    if matches!(media_type.as_str(), "not" | "and" | "or" | "only" | "layer") {
        return invalid();
    }
    let condition = if input.try_parse(|i| i.expect_ident_matching("and")).is_ok() { Some(parse_condition(input, 0, false, &MEDIA)?) } else { None };
    input.expect_exhausted()?;
    Ok(MediaQuery { qualifier, media_type: Some(media_type), condition, never: false })
}

impl MediaList {
    pub fn parse(input: &mut Parser) -> MediaList {
        if input.is_exhausted() {
            return MediaList::default();
        }
        let mut queries = Vec::new();
        loop {
            let q = input.parse_until_before(cssparser::Delimiter::Comma, |i| {
                if i.is_exhausted() {
                    return invalid();
                }
                parse_query(i)
            });
            match q {
                Ok(q) => queries.push(q),
                Err(_) => queries.push(MediaQuery { qualifier: Some(Qualifier::Not), media_type: Some("all".into()), condition: None, never: true }),
            }
            if input.try_parse(|i| i.expect_comma()).is_err() {
                break;
            }
        }
        MediaList(queries)
    }

    pub fn parse_text(text: &str) -> MediaList {
        let trimmed = crate::properties::custom::trim_css(text);
        if trimmed.is_empty() {
            return MediaList::default();
        }
        let mut parser = Parser::new(trimmed);
        MediaList::parse(&mut parser)
    }

    pub fn matches(&self, device: &Device) -> bool {
        self.0.is_empty() || self.0.iter().any(|q| q.matches(device))
    }

    pub fn to_css(&self) -> String {
        self.queries().join(", ")
    }

    pub fn queries(&self) -> Vec<String> {
        let css = |q: &MediaQuery| {
            let mut s = String::new();
            q.to_css(&mut s);
            s
        };
        self.0.iter().map(css).collect()
    }
}

impl MediaQuery {
    fn matches(&self, device: &Device) -> bool {
        if self.never {
            return false;
        }
        let type_ok = match self.media_type.as_deref() {
            None | Some("all") => true,
            Some("screen") => !device.print,
            Some("print") => device.print,
            Some(_) => false,
        };
        let cond = self.condition.as_ref().map_or(Kleene::True, |c| c.evaluate(device));
        let result = Kleene::from_bool(type_ok).and(cond);
        match self.qualifier {
            Some(Qualifier::Not) => result.not() == Kleene::True,
            _ => result == Kleene::True,
        }
    }

    fn to_css(&self, dest: &mut String) {
        if self.never {
            dest.push_str("not all");
            return;
        }
        match self.qualifier {
            Some(Qualifier::Not) => dest.push_str("not "),
            Some(Qualifier::Only) => dest.push_str("only "),
            None => {}
        }
        let implied_all = self.qualifier.is_none() && self.media_type.as_deref() == Some("all") && self.condition.is_some();
        if let Some(t) = self.media_type.as_ref().filter(|_| !implied_all) {
            crate::values::write_ident(dest, t);
            if let Some(c) = &self.condition {
                dest.push_str(" and ");
                c.to_css(dest);
            }
        } else if let Some(c) = &self.condition {
            c.to_css(dest);
        }
    }
}

pub(super) fn length_px(l: &LengthPercentage, cx: &Context) -> f64 {
    f64::from(l.compute(cx, Range::All).resolve(0.0))
}

fn calc_value(c: &Calc, cx: &Context) -> Option<f64> {
    let Node::Leaf(l) = c.compute(cx) else { return None };
    let v = f64::from(l.value).max(0.0);
    match c.accept {
        Accept::Integer => Some(v.round()),
        Accept::Number | Accept::Resolution => Some(v),
        _ => None,
    }
}

pub(crate) fn media_context(device: &Device) -> Context<'_> {
    let font = crate::values::font::FontContext::initial(&device.fonts);
    let medium = font.parent_size.px;
    Context {
        device,
        font_size: medium,
        parent_font_size: medium,
        root_font_size: medium,
        em: medium,
        parent_em: medium,
        rem: medium,
        line_height: crate::values::font::ComputedLineHeight::Normal,
        parent_line_height: crate::values::font::ComputedLineHeight::Normal,
        root_line_height: crate::values::font::ComputedLineHeight::Normal,
        for_font_size: false,
        for_line_height: false,
        is_root: false,
        dark: device.dark,
        parent_color: crate::values::AbsoluteColor::BLACK,
        font,
        uses: Default::default(),
        base: std::cell::Cell::new(None),
        metrics: None,
        siblings: None,
        random: None,
        axes: Default::default(),
        container: None,
        anchors: None,
    }
}

fn preference(reduce: bool) -> Value {
    Value::Ident(if reduce { "reduce" } else { "no-preference" }.into())
}

fn actual(name: &str, device: &Device) -> Option<Value> {
    Some(match name {
        "width" | "device-width" => Value::Number(f64::from(device.width)),
        "height" | "device-height" => Value::Number(f64::from(device.height)),
        "aspect-ratio" | "device-aspect-ratio" => {
            Value::Ratio(Box::new(Value::Number(f64::from(device.width))), Box::new(Value::Number(f64::from(device.height))))
        }
        "resolution" | PIXEL_RATIO => Value::Number(f64::from(device.dppx)),
        "-webkit-transform-3d" => Value::Number(1.0),
        "color" => Value::Number(8.0),
        "color-index" | "monochrome" | "grid" => Value::Number(0.0),
        "orientation" => Value::Ident(if device.height >= device.width { "portrait" } else { "landscape" }.into()),
        "prefers-color-scheme" => Value::Ident(if device.dark { "dark" } else { "light" }.into()),
        "prefers-reduced-motion" => Value::Ident(if device.reduced_motion { "reduce" } else { "no-preference" }.into()),
        "prefers-reduced-transparency" => preference(device.reduced_transparency),
        "prefers-reduced-data" => Value::Ident("no-preference".into()),
        "prefers-contrast" => Value::Ident(if device.more_contrast { "more" } else { "no-preference" }.into()),
        "forced-colors" | "inverted-colors" => Value::Ident("none".into()),
        "hover" | "any-hover" => Value::Ident(if device.hover { "hover" } else { "none" }.into()),
        "pointer" | "any-pointer" => Value::Ident(if device.fine_pointer { "fine" } else { "coarse" }.into()),
        "scripting" => Value::Ident("enabled".into()),
        "update" => Value::Ident(if device.print { "none" } else { "fast" }.into()),
        "overflow-block" => Value::Ident(if device.print { "paged" } else { "scroll" }.into()),
        "overflow-inline" => Value::Ident("scroll".into()),
        "color-gamut" => Value::Ident(device.color_gamut.keyword().into()),
        "dynamic-range" | "video-dynamic-range" => Value::Ident(if device.high_dynamic_range { "high" } else { "standard" }.into()),
        "display-mode" => Value::Ident("browser".into()),
        _ => return None,
    })
}

fn covers(name: &str, actual: &str, asked: &str) -> bool {
    match name {
        "color-gamut" => ColorGamut::from_keyword(actual).zip(ColorGamut::from_keyword(asked)).is_some_and(|(a, b)| a >= b),
        "dynamic-range" | "video-dynamic-range" => asked == "standard" || actual == asked,
        _ => actual == asked,
    }
}

pub(crate) fn numeric(v: &Value, cx: &Context) -> Option<f64> {
    match v {
        Value::Length(l) => Some(length_px(l, cx)),
        Value::Number(n) => Some(*n),
        Value::Ratio(a, b) => {
            let (a, b) = (numeric(a, cx)?, numeric(b, cx)?);
            Some(if b == 0.0 { f64::INFINITY } else { a / b })
        }
        Value::Calc(c) => calc_value(c, cx),
        Value::Resolution(v, u) => Some(match u {
            Unit::Dpi => v / 96.0,
            Unit::Dpcm => v * 2.54 / 96.0,
            _ => *v,
        }),
        Value::Ident(_) | Value::Unparsed(..) => None,
    }
}

pub(crate) trait Facts {
    fn actual(&self, name: &str) -> Option<Value>;
    fn number(&self, value: &Value) -> Option<f64>;

    fn settled<'v>(&self, value: &'v Value) -> Option<Cow<'v, Value>> {
        Some(Cow::Borrowed(value))
    }

    fn style(&self, _query: &StyleQuery) -> Kleene {
        Kleene::Unknown
    }

    fn scroll_state(&self, _feature: &str, _asked: Option<&str>) -> Kleene {
        Kleene::Unknown
    }
}

struct DeviceFacts<'a> {
    device: &'a Device,
    cx: Context<'a>,
}

impl Facts for DeviceFacts<'_> {
    fn actual(&self, name: &str) -> Option<Value> {
        actual(name, self.device)
    }

    fn number(&self, value: &Value) -> Option<f64> {
        numeric(value, &self.cx)
    }
}

impl Condition {
    pub(super) fn holds(&self, device: &Device) -> bool {
        self.evaluate(device) == Kleene::True
    }

    fn evaluate(&self, device: &Device) -> Kleene {
        self.evaluate_with(&DeviceFacts { device, cx: media_context(device) })
    }

    pub(crate) fn evaluate_with(&self, facts: &dyn Facts) -> Kleene {
        match self {
            Condition::Unknown(_) => Kleene::Unknown,
            Condition::Style(query) => facts.style(query),
            Condition::ScrollState { query, .. } => query.scroll_state(facts),
            Condition::Not(c) => c.evaluate_with(facts).not(),
            Condition::And(items) => items.iter().fold(Kleene::True, |acc, c| acc.and(c.evaluate_with(facts))),
            Condition::Or(items) => items.iter().fold(Kleene::False, |acc, c| acc.or(c.evaluate_with(facts))),
            Condition::Feature { name, prefix, value } => {
                let Some(actual) = facts.actual(name) else { return Kleene::Unknown };
                let value = match value {
                    Some(value) => match facts.settled(value) {
                        Some(value) => Some(value),
                        None => return Kleene::Unknown,
                    },
                    None => None,
                };
                match value.as_deref() {
                    None => Kleene::from_bool(match &actual {
                        Value::Ident(i) => !matches!(i.as_str(), "none" | "no-preference"),
                        other => facts.number(other).is_some_and(|n| n != 0.0),
                    }),
                    Some(v) => match (&actual, v) {
                        (Value::Ident(a), Value::Ident(b)) => Kleene::from_bool(covers(name, a, b)),
                        _ => match (facts.number(&actual), facts.number(v)) {
                            (Some(a), Some(b)) => Kleene::from_bool(prefix.unwrap_or(Cmp::Eq).holds(a, b)),
                            _ => Kleene::Unknown,
                        },
                    },
                }
            }
            Condition::Range { name, low, high } => {
                let number = |v: &Value| facts.settled(v).and_then(|v| facts.number(&v));
                let Some(a) = facts.actual(name).and_then(|v| facts.number(&v)) else { return Kleene::Unknown };
                let mut ok = true;
                if let Some((v, cmp)) = low {
                    let Some(b) = number(v) else { return Kleene::Unknown };
                    ok &= cmp.flip().holds(a, b);
                }
                if let Some((cmp, v)) = high {
                    let Some(b) = number(v) else { return Kleene::Unknown };
                    ok &= cmp.holds(a, b);
                }
                Kleene::from_bool(ok)
            }
        }
    }

    fn scroll_state(&self, facts: &dyn Facts) -> Kleene {
        match self {
            Condition::Not(c) => c.scroll_state(facts).not(),
            Condition::And(items) => items.iter().fold(Kleene::True, |acc, c| acc.and(c.scroll_state(facts))),
            Condition::Or(items) => items.iter().fold(Kleene::False, |acc, c| acc.or(c.scroll_state(facts))),
            Condition::Feature { name, value: None, .. } => facts.scroll_state(name, None),
            Condition::Feature { name, value: Some(value), .. } => match facts.settled(value).as_deref() {
                Some(Value::Ident(asked)) => facts.scroll_state(name, Some(asked)),
                _ => Kleene::Unknown,
            },
            _ => Kleene::Unknown,
        }
    }

    pub(crate) fn asks_scroll_state(&self) -> bool {
        match self {
            Condition::ScrollState { .. } => true,
            Condition::Not(c) => c.asks_scroll_state(),
            Condition::And(items) | Condition::Or(items) => items.iter().any(Condition::asks_scroll_state),
            _ => false,
        }
    }

    pub(crate) fn sized_by_viewport(&self) -> bool {
        match self {
            Condition::Unknown(_) => false,
            Condition::Style(query) => {
                let mut needs = Needs::default();
                query.needs(&mut needs);
                needs.viewport
            }
            Condition::Not(c) | Condition::ScrollState { query: c, .. } => c.sized_by_viewport(),
            Condition::And(items) | Condition::Or(items) => items.iter().any(Condition::sized_by_viewport),
            Condition::Feature { value, .. } => value.as_ref().is_some_and(Value::sized_by_viewport),
            Condition::Range { low, high, .. } => {
                low.as_ref().is_some_and(|(v, _)| v.sized_by_viewport()) || high.as_ref().is_some_and(|(_, v)| v.sized_by_viewport())
            }
        }
    }

    pub(crate) fn has_unknown(&self) -> bool {
        match self {
            Condition::Unknown(_) => true,
            Condition::Style(query) => query.has_unknown(),
            Condition::Not(c) | Condition::ScrollState { query: c, .. } => c.has_unknown(),
            Condition::And(items) | Condition::Or(items) => items.iter().any(Condition::has_unknown),
            Condition::Feature { .. } | Condition::Range { .. } => false,
        }
    }

    pub(crate) fn needs(&self, needs: &mut Needs) {
        match self {
            Condition::Unknown(_) => {}
            Condition::Style(query) => query.needs(needs),
            Condition::Not(c) | Condition::ScrollState { query: c, .. } => c.needs(needs),
            Condition::And(items) | Condition::Or(items) => items.iter().for_each(|c| c.needs(needs)),
            Condition::Feature { value, .. } => {
                if let Some(Value::Unparsed(_, css)) = value {
                    needs.value(css);
                }
            }
            Condition::Range { low, high, .. } => {
                for value in low.iter().map(|(v, _)| v).chain(high.iter().map(|(_, v)| v)) {
                    if let Value::Unparsed(_, css) = value {
                        needs.value(css);
                    }
                }
            }
        }
    }

    pub(crate) fn feature_names(&self, out: &mut Vec<&'static str>) {
        match self {
            Condition::Unknown(_) | Condition::Style(_) | Condition::ScrollState { .. } => {}
            Condition::Not(c) => c.feature_names(out),
            Condition::And(items) | Condition::Or(items) => items.iter().for_each(|c| c.feature_names(out)),
            Condition::Feature { name, .. } | Condition::Range { name, .. } => out.push(name),
        }
    }

    pub(crate) fn to_css(&self, dest: &mut String) {
        match self {
            Condition::Unknown(text) => dest.push_str(text),
            Condition::Style(query) => {
                dest.push_str("style(");
                query.to_css(dest);
                dest.push(')');
            }
            Condition::ScrollState { query, bare } => {
                dest.push_str(if *bare { "scroll-state" } else { "scroll-state(" });
                query.to_css(dest);
                if !bare {
                    dest.push(')');
                }
            }
            Condition::Not(c) => {
                dest.push_str("not ");
                c.to_css_in_parens(dest);
            }
            Condition::And(items) | Condition::Or(items) => {
                let joiner = if matches!(self, Condition::And(_)) { " and " } else { " or " };
                for (i, c) in items.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(joiner);
                    }
                    c.to_css_in_parens(dest);
                }
            }
            Condition::Feature { name, prefix, value } => {
                dest.push('(');
                match prefix {
                    Some(Cmp::Ge) if *name == PIXEL_RATIO => dest.push_str("-webkit-min-"),
                    Some(Cmp::Le) if *name == PIXEL_RATIO => dest.push_str("-webkit-max-"),
                    Some(Cmp::Ge) => dest.push_str("min-"),
                    Some(Cmp::Le) => dest.push_str("max-"),
                    _ => {}
                }
                let ranged = matches!(prefix, Some(Cmp::Ge | Cmp::Le)) && *name == PIXEL_RATIO;
                dest.push_str(if ranged { "device-pixel-ratio" } else { name });
                if let Some(v) = value {
                    dest.push_str(": ");
                    v.to_css(dest);
                }
                dest.push(')');
            }
            Condition::Range { name, low, high } => {
                dest.push('(');
                if let Some((v, cmp)) = low {
                    v.to_css(dest);
                    dest.push(' ');
                    dest.push_str(cmp.text());
                    dest.push(' ');
                }
                dest.push_str(name);
                if let Some((cmp, v)) = high {
                    dest.push(' ');
                    dest.push_str(cmp.text());
                    dest.push(' ');
                    v.to_css(dest);
                }
                dest.push(')');
            }
        }
    }

    fn to_css_in_parens(&self, dest: &mut String) {
        match self {
            Condition::And(_) | Condition::Or(_) | Condition::Not(_) => {
                dest.push('(');
                self.to_css(dest);
                dest.push(')');
            }
            other => other.to_css(dest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(text: &str, device: &Device) -> bool {
        MediaList::parse_text(text).matches(device)
    }

    #[test]
    fn evaluates() {
        let d = Device { width: 800.0, height: 600.0, ..Device::default() };
        assert!(holds("", &d));
        assert!(holds("all", &d));
        assert!(holds("screen", &d));
        assert!(!holds("print", &d));
        assert!(holds("(min-width: 600px)", &d));
        assert!(!holds("(max-width: 600px)", &d));
        assert!(holds("(width >= 600px)", &d));
        assert!(holds("(400px <= width <= 900px)", &d));
        assert!(!holds("(900px < width)", &d));
        assert!(holds("screen and (orientation: landscape)", &d));
        assert!(holds("not print", &d));
        assert!(!holds("not screen", &d));
        assert!(holds("(prefers-color-scheme: light)", &d));
        assert!(!holds("(prefers-reduced-motion: reduce)", &d));
        assert!(holds("(min-width: 30em)", &d));
        assert!(holds("(min-width: 1000px), (hover)", &d));
        assert!(!holds("(unknown-feature)", &d));
        assert!(!holds("not (unknown-feature)", &d));
        assert!(!holds("(min-orientation: portrait)", &d));
        assert!(holds("((width > 1px) and (height > 1px)) or (color)", &d));
        assert!(!holds("(width > 1px) and (height > 1px) or (color)", &d));
        assert!(holds("(aspect-ratio: 4/3)", &d));
        assert!(holds("(resolution: 96dpi)", &d));
    }

    #[test]
    fn reduced_transparency_follows_the_device() {
        let d = Device::default();
        assert!(holds("(prefers-reduced-transparency: no-preference)", &d));
        assert!(!holds("(prefers-reduced-transparency: reduce)", &d));
        assert!(!holds("(prefers-reduced-transparency)", &d));
        let reduced = Device { reduced_transparency: true, ..Device::default() };
        assert!(holds("(prefers-reduced-transparency: reduce)", &reduced));
        assert!(!holds("(prefers-reduced-transparency: no-preference)", &reduced));
        assert!(holds("(prefers-reduced-transparency)", &reduced));
    }

    #[test]
    fn color_gamut_and_dynamic_range_follow_the_device() {
        let d = Device::default();
        assert!(holds("(color-gamut: srgb)", &d) && holds("(color-gamut)", &d));
        assert!(!holds("(color-gamut: p3)", &d) && !holds("(color-gamut: rec2020)", &d));
        assert!(holds("(dynamic-range: standard)", &d) && !holds("(dynamic-range: high)", &d));
        assert!(holds("(video-dynamic-range: standard)", &d) && !holds("(video-dynamic-range: high)", &d));
        let wide = Device { color_gamut: ColorGamut::P3, high_dynamic_range: true, ..Device::default() };
        assert!(holds("(color-gamut: srgb)", &wide) && holds("(color-gamut: p3)", &wide));
        assert!(!holds("(color-gamut: rec2020)", &wide));
        assert!(holds("(dynamic-range: high)", &wide) && holds("(dynamic-range: standard)", &wide));
        assert!(holds("(video-dynamic-range: high)", &wide));
        assert!(holds("not (color-gamut: rec2020)", &wide));
        let widest = Device { color_gamut: ColorGamut::Rec2020, ..Device::default() };
        assert!(holds("(color-gamut: srgb) and (color-gamut: p3) and (color-gamut: rec2020)", &widest));
        assert!(!holds("(color-gamut: cmyk)", &widest));
    }

    #[test]
    fn math_functions_in_numbers_ratios_and_resolutions() {
        let d = Device { width: 800.0, height: 600.0, ..Device::default() };
        assert!(holds("(resolution >= calc(2x - 96dpi))", &d));
        assert!(!holds("(resolution > calc(2x - 96dpi))", &d));
        assert!(holds("(resolution: calc(1x * sign(17px - 1rem)))", &d));
        assert!(holds("(resolution > calc(-1dppx * sign(17px - 1rem)))", &d));
        assert!(holds("(min-resolution: calc(48dpi + 48dpi))", &d));
        assert!(holds("screen and (aspect-ratio > calc(sign(17px - 1rem) * 59) / calc(79 * sign(17px - 1rem)))", &d));
        assert!(holds("(aspect-ratio: calc(2 * 2) / calc(1em / 16px * 3))", &d));
        assert!(!holds("(aspect-ratio < calc(sign(17px - 1rem) * 59) / 79)", &d));
        assert!(holds("(color: calc(sign(1em - 15px) * 8))", &d));
        assert!(!holds("(resolution: calc(1s))", &d));
        for text in ["(resolution >= calc(2x - 96dpi))", "(resolution: calc(1x * sign(17px - 1rem)))", "(aspect-ratio > calc(sign(17px - 1rem) * 59) / 79)"] {
            let written = MediaList::parse_text(text).to_css();
            assert!(!written.contains("not all"), "{written}");
            assert_eq!(holds(&written, &d), holds(text, &d), "{written}");
        }
    }

    #[test]
    fn a_range_can_start_with_a_function() {
        let device = Device { width: 800.0, height: 600.0, ..Device::default() };
        assert!(holds("(calc(100px + 10em) < width)", &device));
        assert!(!holds("(calc(700px + 10em) < width)", &device));
        assert!(holds("(max(10px, 20px) < width <= calc(2 * 400px))", &device));
        assert!(!holds("(unknown(1) < width)", &device));
        assert!(!holds("not (unknown(1) < width)", &device));
    }

    #[test]
    fn serializes() {
        assert_eq!(MediaList::parse_text("screen   and (min-width:100px)").to_css(), "screen and (min-width: 100px)");
        assert_eq!(MediaList::parse_text("(400px<=width<=700px)").to_css(), "(400px <= width <= 700px)");
        assert_eq!(MediaList::parse_text("print, 100px").to_css(), "print, not all");
        assert_eq!(MediaList::parse_text("\\(, only \\31 x").to_css(), "\\(, only \\31 x");
        assert_eq!(MediaList::parse_text("all and (color)").to_css(), "(color)");
        assert_eq!(MediaList::parse_text("not all and (color)").to_css(), "not all and (color)");
        assert_eq!(MediaList::parse_text("aLL").to_css(), "all");
    }
}
