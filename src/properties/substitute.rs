mod conditional;
mod customs;
mod environment;
mod functions;
mod plan;

pub(crate) use conditional::split_condition;
pub(crate) use customs::resolve_customs;
pub(crate) use environment::Environment;
pub(crate) use plan::{Plan, plan};

use std::sync::Arc;

use cssparser::{Parser, Token, TokenSerializationType};

use super::CssWide;
use super::custom::{Name, trim_css};
use super::registry::{Registration, Registry};
use crate::functions::Calls;
use crate::limits;
use crate::selectors::Namespaces;
use crate::style::{CustomMap, custom_lookup, custom_lookup_ref};
use crate::tree::NodeId;

pub struct Scope<'a> {
    pub parent: Option<&'a CustomMap>,
    pub parent_own: Option<&'a CustomMap>,
    pub parent_taint: Option<&'a Taint>,
    pub registry: Option<&'a Registry>,
    pub attr: &'a dyn Fn(&str, &str) -> Option<String>,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub(crate) calls: Option<&'a dyn Calls>,
}

impl Scope<'_> {
    pub fn registration(&self, name: &Name) -> Option<&Registration> {
        self.registered(name).map(|r| &**r)
    }

    pub(crate) fn registered(&self, name: &Name) -> Option<&Arc<Registration>> {
        self.registry.and_then(|r| r.get(name))
    }

    pub fn parent_value(&self, name: &Name) -> Option<Arc<str>> {
        let empty = CustomMap::new();
        custom_lookup(self.parent.unwrap_or(&empty), self.parent_own, self.registry, name)
    }

    pub fn accepts(&self, name: &Name, value: &str, budget: &mut usize) -> bool {
        let Some(registration) = self.registration(name) else { return true };
        let mut simplified = None;
        if !registration.syntax.is_universal() && crate::values::random::may_contain_random(value) {
            let Some((text, _)) = crate::values::random::simplify_keys_charged(value, name.as_str(), 0, budget) else { return false };
            simplified = Some(text);
        }
        let value = simplified.as_deref().unwrap_or(value);
        let cost = registration.syntax.match_cost(value);
        if cost > *budget {
            return false;
        }
        *budget -= cost;
        registration.syntax.matches(value)
    }

    pub fn invalid_at_computed_value_time(&self, map: &mut CustomMap, taint: &mut Taint, name: &Name) {
        match self.registration(name) {
            None => {
                map.remove(name);
                taint.remove(name);
            }
            Some(r) if r.syntax.is_universal() => {
                map.insert(name.clone(), None);
                taint.remove(name);
            }
            Some(_) => self.unset(map, taint, name),
        }
    }

    pub fn inherit(&self, map: &mut CustomMap, taint: &mut Taint, name: &Name) {
        if self.parent_taint.is_some_and(|t| t.contains(name)) {
            taint.insert(name.clone());
        } else {
            taint.remove(name);
        }
        match self.parent_value(name) {
            Some(v) => {
                map.insert(name.clone(), Some(v));
            }
            None if self.registration(name).is_some() => {
                map.insert(name.clone(), None);
            }
            None => {
                map.remove(name);
            }
        }
    }

    pub fn unset(&self, map: &mut CustomMap, taint: &mut Taint, name: &Name) {
        if self.registration(name).is_none_or(|r| r.inherits) {
            self.inherit(map, taint, name);
        } else {
            map.remove(name);
            taint.remove(name);
        }
    }
}

pub type Taint = std::collections::BTreeSet<Name>;

const URL_FUNCTIONS: [&str; 7] = ["url", "src", "image-set", "-webkit-image-set", "image", "cross-fade", "-webkit-cross-fade"];

pub(crate) type Pending = (Name, Arc<super::custom::CustomValue>, Option<NodeId>);

pub(crate) type Measure<'a> = &'a dyn Fn(&mut dyn FnMut(&crate::values::Context, &crate::values::AbsoluteColor));

pub(crate) type CalcResolver<'a> = &'a dyn Fn(&crate::values::calc::Calc) -> Option<f32>;

pub struct Substitution<'a> {
    namespaces: Option<Arc<Namespaces>>,
    tree: Option<NodeId>,
    running: functions::Running,
    nesting: usize,
    depth: u8,
    pub customs: &'a CustomMap,
    pub own: Option<&'a CustomMap>,
    pub scope: &'a Scope<'a>,
    pub budget: usize,
    pub taint: Option<&'a Taint>,
    pub tainted: bool,
    pub(crate) ranges: Vec<(usize, usize)>,
    taint_events: usize,
    attributes: Vec<(String, String)>,
    attribute_cycle: Option<(String, String)>,
    pub(crate) resolve: Option<CalcResolver<'a>>,
    pub(crate) measure: Option<Measure<'a>>,
    pub(crate) property: Option<&'a str>,
    condition_randoms: usize,
    keeps_style_queries: bool,
    within: u8,
    at: usize,
    pub(crate) lookups: Option<Vec<Lookup>>,
    pub(crate) element_dependent: bool,
    pub(crate) readiness: Option<&'a dyn Fn(&Name) -> Readiness>,
    pub(crate) needs: Option<(Name, usize)>,
    pub(crate) cycles: Vec<Name>,
    pub(crate) cyclic: bool,
    invalid_result: bool,
    invalid: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Readiness {
    Ready,
    Unresolved,
    InProgress,
}

pub(crate) type Lookup = (Name, Option<Arc<str>>, bool);

impl<'a> Substitution<'a> {
    pub fn new(customs: &'a CustomMap, own: Option<&'a CustomMap>, scope: &'a Scope<'a>, budget: usize, taint: Option<&'a Taint>) -> Self {
        Substitution {
            namespaces: None,
            tree: None,
            running: functions::Running::default(),
            nesting: 0,
            depth: 0,
            customs,
            own,
            scope,
            budget,
            taint,
            tainted: false,
            ranges: Vec::new(),
            taint_events: 0,
            attributes: Vec::new(),
            attribute_cycle: None,
            resolve: None,
            measure: None,
            property: None,
            condition_randoms: limits::RANDOM_FUNCTIONS,
            keeps_style_queries: false,
            within: 0,
            at: 0,
            lookups: None,
            element_dependent: false,
            readiness: None,
            needs: None,
            cycles: Vec::new(),
            cyclic: false,
            invalid_result: false,
            invalid: false,
        }
    }

    pub(crate) fn recording(mut self) -> Self {
        self.lookups = Some(Vec::new());
        self
    }

    fn lookup(&self, name: &Name) -> (Option<&'a Arc<str>>, bool) {
        let found = custom_lookup_ref(self.customs, self.own.or(Some(self.customs)), self.scope.registry, name);
        let tainted = found.is_some() && self.taint.is_some_and(|t| t.contains(name));
        (found, tainted)
    }

    fn settled(&mut self, name: &Name, at: usize) -> Result<(Option<&'a Arc<str>>, bool), ()> {
        match self.readiness.map_or(Readiness::Ready, |readiness| readiness(name)) {
            Readiness::Unresolved => {
                self.needs = Some((name.clone(), at));
                Err(())
            }
            Readiness::InProgress => {
                self.cycles.push(name.clone());
                self.cyclic = true;
                self.running.depends_on_a_running_property();
                Ok((None, false))
            }
            Readiness::Ready => {
                let (found, tainted) = self.lookup(name);
                self.note(name, found, tainted);
                Ok((found, tainted))
            }
        }
    }

    fn note(&mut self, name: &Name, found: Option<&Arc<str>>, tainted: bool) {
        let Some(lookups) = self.lookups.as_mut() else { return };
        if lookups.iter().any(|(n, _, _)| n == name) {
            return;
        }
        if lookups.len() >= limits::SUBSTITUTION_LOOKUPS {
            self.lookups = None;
            return;
        }
        lookups.push((name.clone(), found.cloned(), tainted));
    }

    pub(crate) fn agrees_with(&self, lookups: &[Lookup]) -> bool {
        lookups.iter().all(|(name, value, tainted)| {
            let (found, now_tainted) = self.lookup(name);
            now_tainted == *tainted
                && match (found, value) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b) || **a == **b,
                    (None, None) => true,
                    _ => false,
                }
        })
    }

    pub(crate) fn cacheable(&self) -> bool {
        !self.element_dependent && self.lookups.is_some()
    }

    pub(crate) fn with_resolver(mut self, resolve: CalcResolver<'a>) -> Self {
        self.resolve = Some(resolve);
        self
    }

    pub(crate) fn measured_by(mut self, measure: Measure<'a>) -> Self {
        self.measure = Some(measure);
        self
    }

    pub(crate) fn declared_by(mut self, property: &'a str) -> Self {
        self.property = Some(property);
        self
    }

    pub(crate) fn with_namespaces(mut self, namespaces: Option<Arc<Namespaces>>) -> Self {
        self.namespaces = namespaces;
        self
    }

    pub(crate) fn taints_a_url(&self, text: &str) -> bool {
        taints_a_url(text, &self.ranges)
    }
}

struct Out {
    text: String,
    last: TokenSerializationType,
    ranges: Vec<(usize, usize)>,
}

impl Out {
    fn new() -> Out {
        Out { text: String::new(), last: TokenSerializationType::Nothing, ranges: Vec::new() }
    }

    fn push_token_text(&mut self, text: &str, first: TokenSerializationType, last: TokenSerializationType) {
        if self.last.needs_separator_when_before(first) {
            self.text.push_str("/**/");
        }
        self.text.push_str(text);
        self.last = last;
    }
}

fn token_types(text: &str) -> Option<(TokenSerializationType, TokenSerializationType)> {
    let mut parser = Parser::new(text);
    let mut first = None;
    let mut last = TokenSerializationType::Nothing;
    while let Ok(t) = parser.next_including_whitespace_and_comments() {
        let ty = t.serialization_type();
        if first.is_none() {
            first = Some(ty);
        }
        last = ty;
    }
    first.map(|f| (f, last))
}

fn env_value(name: &str) -> Option<&'static str> {
    match name {
        "safe-area-inset-top" | "safe-area-inset-right" | "safe-area-inset-bottom" | "safe-area-inset-left" => Some("0px"),
        "safe-area-max-inset-top" | "safe-area-max-inset-right" | "safe-area-max-inset-bottom" | "safe-area-max-inset-left" => Some("0px"),
        "keyboard-inset-top" | "keyboard-inset-right" | "keyboard-inset-bottom" | "keyboard-inset-left" | "keyboard-inset-width" | "keyboard-inset-height" => {
            Some("0px")
        }
        "preferred-text-scale" => Some("1"),
        _ => None,
    }
}

impl Substitution<'_> {
    fn fits(&self, value: &str) -> Result<(), ()> {
        if value.len() > limits::VAR_VALUE || self.budget < value.len() { Err(()) } else { Ok(()) }
    }

    fn read_attribute(&mut self, namespace: &str, name: &str) -> Result<Option<String>, ()> {
        let Some(value) = (self.scope.attr)(namespace, name) else { return Ok(None) };
        let Some(left) = self.budget.checked_sub(value.len()) else {
            self.budget = 0;
            return Err(());
        };
        self.budget = left;
        Ok(Some(value).filter(|v| v.len() <= limits::VAR_VALUE))
    }

    fn insert(&mut self, out: &mut Out, value: &str) -> Result<(), ()> {
        self.fits(value)?;
        self.budget -= value.len();
        if let Some((first, last)) = token_types(value) {
            out.push_token_text(value, first, last);
        }
        Ok(())
    }

    fn walk(&mut self, input: &mut Parser, out: &mut Out, depth: u8) -> Result<(), ()> {
        let around = std::mem::replace(&mut self.depth, depth);
        let walked = self.walk_tokens(input, out, depth);
        self.depth = around;
        walked
    }

    fn walk_tokens(&mut self, input: &mut Parser, out: &mut Out, depth: u8) -> Result<(), ()> {
        if depth > limits::PARSE_NESTING {
            return Err(());
        }
        loop {
            let start = input.position();
            let token = match input.next_including_whitespace_and_comments() {
                Ok(t) => t.clone(),
                Err(_) => return Ok(()),
            };
            let ty = token.serialization_type();
            match token {
                Token::Function(ref name) if super::custom::is_reference_function(name) => {
                    let lower = if name.starts_with("--") { name.to_string() } else { name.to_ascii_lowercase() };
                    self.invalid_result = false;
                    let replaced = input.parse_nested_block(|i| self.reference(i, &lower, depth + 1).map_err(|()| cssparser::ParseError::<()>::custom(())));
                    let Ok((value, tainted)) = replaced else {
                        if std::mem::take(&mut self.invalid_result) && self.explores() && !self.aborts() {
                            self.invalid = true;
                            continue;
                        }
                        return Err(());
                    };
                    let start = out.text.len();
                    self.insert(out, &value)?;
                    if tainted {
                        out.ranges.push((start, out.text.len()));
                        self.taint_events += 1;
                        self.tainted = true;
                    }
                }
                Token::Function(ref name) if self.keeps_style_queries && name.eq_ignore_ascii_case("style") => {
                    let read = input.parse_nested_block(|i| {
                        while i.next().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(())
                    });
                    read.map_err(|_| ())?;
                    out.push_token_text(input.slice_from(start), ty, TokenSerializationType::Nothing);
                }
                Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    let close = match token {
                        Token::SquareBracketBlock => "]",
                        Token::CurlyBracketBlock => "}",
                        _ => ")",
                    };
                    out.push_token_text(input.slice_from(start), ty, TokenSerializationType::Nothing);
                    let inner = input.parse_nested_block(|i| self.walk(i, out, depth + 1).map_err(|()| cssparser::ParseError::<()>::custom(())));
                    if inner.is_err() {
                        return Err(());
                    }
                    out.text.push_str(close);
                    out.last = TokenSerializationType::Nothing;
                }
                _ => out.push_token_text(input.slice_from(start), ty, ty),
            }
            if out.text.len() > limits::VAR_VALUE {
                return Err(());
            }
        }
    }

    fn argument(&mut self, input: &mut Parser, depth: u8) -> Result<String, ()> {
        let mut out = Out::new();
        self.walk(input, &mut out, depth)?;
        Ok(out.text)
    }

    fn reference(&mut self, input: &mut Parser, function: &str, depth: u8) -> Result<(String, bool), ()> {
        let events = self.taint_events;
        if function == "ident" {
            self.element_dependent = true;
            let text = self.argument(input, depth)?;
            return ident_from(&text, self.resolve).map(|ident| (ident, self.taint_events > events)).ok_or(());
        }
        if function == "if" {
            return self.conditional(input, depth);
        }
        if function.starts_with("--") {
            return self.call(input, function, depth);
        }
        if !super::custom::has_reference_arguments(function) {
            return Err(());
        }
        let name = input
            .parse_until_before(cssparser::Delimiter::Comma, |i| {
                let mut out = Out::new();
                self.walk(i, &mut out, depth).map_err(|()| cssparser::ParseError::<()>::custom(()))?;
                Ok::<_, cssparser::ParseError<()>>(out.text)
            })
            .map_err(|_| ())?;
        let name_tainted = self.taint_events > events;
        let name = strip_braces(trim_css(&name));
        let has_fallback = input.try_parse(|i| i.expect_comma()).is_ok();
        let mut found_tainted = name_tainted;
        let found: Option<String> = match function {
            "var" => {
                let custom = custom_name(name)?;
                let (found, tainted) = match custom.as_ref() {
                    Some(custom) => self.variable(custom, input.position().byte_index())?,
                    None => (None, false),
                };
                found_tainted |= found.is_some() && tainted;
                match found {
                    Some(v) => {
                        self.fits(&v)?;
                        Some(v.to_string())
                    }
                    None => None,
                }
            }
            "inherit" => {
                self.element_dependent = true;
                let custom = custom_name(name)?;
                let (found, tainted) = match custom.as_ref() {
                    Some(custom) => self.inherited_variable(custom, input.position().byte_index())?,
                    None => (None, false),
                };
                found_tainted |= found.is_some() && tainted;
                match found {
                    Some(v) => {
                        self.fits(&v)?;
                        Some(v.to_string())
                    }
                    None => None,
                }
            }
            "env" => {
                let mut parts = name.split_whitespace();
                match (parts.next(), parts.next()) {
                    (Some(n), None) => (self.scope.env)(n).or_else(|| env_value(n).map(str::to_owned)),
                    _ => None,
                }
            }
            "attr" => {
                self.element_dependent = true;
                let Some((prefix, attribute, kind)) = attr_spec(name) else { return Err(()) };
                let namespaces = self.namespaces.clone();
                let namespace = match prefix.as_deref() {
                    None | Some("") => Some(""),
                    Some(p) => namespaces.as_ref().and_then(|n| n.prefixes.get(p)).map(|(_, url)| &**url),
                };
                let key = (namespace.unwrap_or_default().to_owned(), attribute.clone());
                if namespace.is_some() && self.attributes.contains(&key) {
                    self.attribute_cycle = Some(key);
                    return Err(());
                }
                let value = match namespace {
                    Some(ns) => self.read_attribute(ns, &attribute)?,
                    None => None,
                };
                let substituted = match (kind, value) {
                    (AttrKind::Raw { .. }, Some(v)) => Some(quoted(&v)),
                    (AttrKind::Raw { explicit: false }, None) if !has_fallback => Some(quoted("")),
                    (AttrKind::Number(unit), Some(v)) => v.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| {
                        let mut s = String::new();
                        crate::values::write_number(&mut s, n);
                        s.push_str(&unit);
                        s
                    }),
                    (AttrKind::Syntax(Some(syntax)), Some(v)) => self.attribute_value(key, &syntax, &v, depth)?,
                    _ => None,
                };
                found_tainted |= substituted.is_some();
                substituted
            }
            _ => None,
        };
        match found {
            Some(v) => {
                while input.next_including_whitespace_and_comments().is_ok() {}
                Ok((v, found_tainted))
            }
            None if has_fallback && !self.is_doomed() => {
                skip_leading_blanks(input);
                let events = self.taint_events;
                let text = strip_braces(trim_css(&self.argument(input, depth)?)).to_owned();
                Ok((text, name_tainted || self.taint_events > events))
            }
            None => {
                self.invalid_result = true;
                Err(())
            }
        }
    }

    fn attribute_value(&mut self, key: (String, String), syntax: &super::registry::Syntax, value: &str, depth: u8) -> Result<Option<String>, ()> {
        let text = trim_css(value);
        if !is_declaration_value(text) {
            return Ok(None);
        }
        self.attributes.push(key);
        let outer = std::mem::take(&mut self.invalid);
        let substituted = {
            let mut parser = Parser::new(text);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            let mut out = Out::new();
            self.walk(&mut parser, &mut out, depth.saturating_add(1)).map(|()| out.text)
        };
        let substituted = if std::mem::replace(&mut self.invalid, outer) { Err(()) } else { substituted };
        let key = self.attributes.pop();
        let substituted = match substituted {
            Ok(text) => text,
            Err(()) if self.needs.is_some() => return Err(()),
            Err(()) if self.attribute_cycle.is_some() && self.attribute_cycle != key => return Err(()),
            Err(()) => {
                self.attribute_cycle = None;
                return Ok(None);
            }
        };
        let substituted = trim_css(&substituted);
        if syntax.is_universal() {
            return Ok(Some(substituted.to_owned()));
        }
        let cost = syntax.match_cost(substituted);
        if cost > self.budget {
            return Err(());
        }
        self.budget -= cost;
        Ok(syntax.specified(substituted))
    }

    pub fn run(&mut self, text: &str) -> Option<String> {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let mut out = Out::new();
        let walked = self.walk(&mut parser, &mut out, 0);
        self.ranges = out.ranges;
        walked.ok()?;
        if self.invalid {
            return None;
        }
        Some(out.text)
    }
}

enum AttrKind {
    Raw { explicit: bool },
    Number(String),
    Syntax(Option<super::registry::Syntax>),
}

fn quoted(text: &str) -> String {
    let mut s = String::new();
    crate::values::write_string(&mut s, text);
    s
}

fn attr_name(parser: &mut Parser) -> Option<(Option<String>, String)> {
    let first = match parser.next().ok()?.clone() {
        cssparser::Token::Ident(i) => Some(i.as_ref().to_owned()),
        cssparser::Token::Delim('|') => {
            let local = parser.next_including_whitespace().ok()?.clone();
            return match local {
                cssparser::Token::Ident(l) => Some((Some(String::new()), l.as_ref().to_owned())),
                _ => None,
            };
        }
        _ => None,
    }?;
    let state = parser.state();
    if matches!(parser.next_including_whitespace(), Ok(cssparser::Token::Delim('|'))) {
        return match parser.next_including_whitespace().ok()?.clone() {
            cssparser::Token::Ident(l) => Some((Some(first), l.as_ref().to_owned())),
            _ => None,
        };
    }
    parser.reset(&state);
    Some((None, first))
}

fn attr_spec(text: &str) -> Option<(Option<String>, String, AttrKind)> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let (prefix, name) = attr_name(&mut parser)?;
    if parser.is_exhausted() {
        return Some((prefix, name, AttrKind::Raw { explicit: false }));
    }
    let token = parser.next().ok()?.clone();
    let kind = match token {
        cssparser::Token::Ident(word) if word.eq_ignore_ascii_case("raw-string") => AttrKind::Raw { explicit: true },
        cssparser::Token::Ident(word) if word.eq_ignore_ascii_case("number") => AttrKind::Number(String::new()),
        cssparser::Token::Ident(word) if crate::values::calc::Unit::from_name(&word).is_some() => AttrKind::Number(word.to_ascii_lowercase()),
        cssparser::Token::Delim('%') => AttrKind::Number("%".to_owned()),
        cssparser::Token::Function(function) if function.eq_ignore_ascii_case("type") => {
            let inner = parser
                .parse_nested_block(|i| {
                    let start = i.position();
                    while i.next_including_whitespace_and_comments().is_ok() {}
                    Ok::<_, cssparser::ParseError<()>>(i.slice_from(start).to_owned())
                })
                .ok()?;
            AttrKind::Syntax(super::registry::Syntax::parse(trim_css(&inner)).filter(|syntax| !syntax.mentions_url()))
        }
        cssparser::Token::Ident(_) => AttrKind::Syntax(None),
        _ => return None,
    };
    parser.is_exhausted().then_some((prefix, name, kind))
}

fn is_declaration_value(text: &str) -> bool {
    fn walk(parser: &mut Parser, depth: u8) -> bool {
        if depth > limits::PARSE_NESTING {
            return false;
        }
        while let Ok(token) = parser.next() {
            match token.clone() {
                Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    if !parser.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(walk(i, depth.saturating_add(1)))).unwrap_or(false) {
                        return false;
                    }
                }
                Token::BadString(_) | Token::BadUrl(_) | Token::CloseParenthesis | Token::CloseSquareBracket | Token::CloseCurlyBracket => return false,
                _ => {}
            }
        }
        true
    }
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    walk(&mut parser, 0)
}

pub(crate) fn taints_a_url(text: &str, ranges: &[(usize, usize)]) -> bool {
    fn overlaps(ranges: &[(usize, usize)], start: usize, end: usize) -> bool {
        ranges.iter().any(|&(a, b)| a < end && start < b)
    }
    fn walk(parser: &mut Parser, ranges: &[(usize, usize)], in_url: bool, depth: u8) -> bool {
        if depth > limits::PARSE_NESTING {
            return true;
        }
        loop {
            let start = parser.position().byte_index();
            let token = match parser.next_including_whitespace_and_comments() {
                Ok(t) => t.clone(),
                Err(_) => return false,
            };
            match token {
                Token::UnquotedUrl(_) | Token::BadUrl(_) => {
                    if overlaps(ranges, start, parser.position().byte_index()) {
                        return true;
                    }
                }
                Token::Function(ref name) => {
                    let url = URL_FUNCTIONS.iter().any(|f| name.eq_ignore_ascii_case(f));
                    if url && overlaps(ranges, start, parser.position().byte_index()) {
                        return true;
                    }
                    let nested = in_url || url;
                    if parser.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(walk(i, ranges, nested, depth.saturating_add(1)))).unwrap_or(true) {
                        return true;
                    }
                }
                Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    if parser.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(walk(i, ranges, in_url, depth.saturating_add(1)))).unwrap_or(true) {
                        return true;
                    }
                }
                _ if in_url && overlaps(ranges, start, parser.position().byte_index()) => return true,
                _ => {}
            }
        }
    }
    if ranges.is_empty() {
        return false;
    }
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    walk(&mut parser, ranges, false, 0)
}

fn ident_from(text: &str, resolve: Option<CalcResolver>) -> Option<String> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut joined = String::new();
    while let Ok(token) = parser.next() {
        match token {
            Token::Ident(i) | Token::QuotedString(i) => joined.push_str(i),
            Token::Number { int_value: Some(n), has_sign: false, .. } => joined.push_str(&n.to_string()),
            Token::Function(name) if crate::values::calc::is_math_function(name) => {
                let name = name.to_string();
                let calc = crate::values::calc::parse_math_function(&mut parser, &name, crate::values::calc::Accept::Integer).ok()?;
                let value = match calc.numeric() {
                    Some(leaf) => (leaf.unit == crate::values::calc::Unit::Number).then_some(leaf.value),
                    None => resolve.and_then(|r| r(&calc)),
                };
                let value = value.filter(|v| v.is_finite())?;
                joined.push_str(&crate::values::number::round_to_i32(value).to_string());
            }
            _ => return None,
        }
        if joined.len() > limits::VAR_VALUE {
            return None;
        }
    }
    if joined.is_empty() {
        return None;
    }
    let mut out = String::new();
    cssparser::serialize_identifier(&joined, &mut out).ok()?;
    Some(out)
}

fn custom_name(text: &str) -> Result<Option<Name>, ()> {
    let mut parser = Parser::new(text);
    let ident = parser.parse_entirely(|i| i.expect_ident().cloned().map_err(cssparser::ParseError::<()>::from)).map_err(|_| ())?;
    if super::custom::is_custom_name(&ident) {
        Ok(Some(Name::new(&ident)))
    } else if &*ident == "--" {
        Ok(None)
    } else {
        Err(())
    }
}

fn skip_leading_blanks(input: &mut Parser) {
    while input
        .try_parse(|i| match i.next_including_whitespace_and_comments() {
            Ok(Token::WhiteSpace(_) | Token::Comment(_)) => Ok(()),
            _ => Err(()),
        })
        .is_ok()
    {}
}

fn strip_braces(text: &str) -> &str {
    match text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        Some(inner) => trim_css(inner),
        None => text,
    }
}

pub fn references(text: &str) -> Vec<Name> {
    mentions(text).names
}

#[derive(Default)]
pub(crate) struct Mentions {
    pub names: Vec<Name>,
    pub calls: Vec<Name>,
}

pub(crate) fn may_call(text: &str) -> bool {
    text.split('(').rev().skip(1).any(|before| {
        let name = before.rsplit(|c: char| c.is_whitespace() || matches!(c, ')' | ',' | '*' | '/' | '{' | '[' | ':')).next();
        name.is_some_and(|name| name.contains("--") || name.contains('\\'))
    })
}

pub(crate) fn mentions(text: &str) -> Mentions {
    let mut found = Mentions::default();
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    collect(&mut parser, &mut found, 0);
    found
}

fn collect(input: &mut Parser, found: &mut Mentions, depth: u8) {
    if depth > limits::PARSE_NESTING {
        return;
    }
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let token = token.clone();
        match token {
            Token::Function(ref name) if name.eq_ignore_ascii_case("style") => {
                let _ = input.parse_nested_block(|i| {
                    let start = i.state();
                    collect_queried(i, &mut found.names, depth + 1);
                    i.reset(&start);
                    collect(i, found, depth + 1);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
            }
            Token::Function(ref name) if name.eq_ignore_ascii_case("var") => {
                let _ = input.parse_nested_block(|i| {
                    i.skip_whitespace();
                    if let Ok(Token::Ident(n)) = i.next().cloned()
                        && n.starts_with("--")
                    {
                        found.names.push(Name::new(&n));
                    }
                    collect(i, found, depth + 1);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                if let Token::Function(name) = &token
                    && name.starts_with("--")
                {
                    found.calls.push(Name::new(name));
                }
                let _ = input.parse_nested_block(|i| {
                    collect(i, found, depth + 1);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
            }
            _ => {}
        }
    }
}

fn collect_queried(input: &mut Parser, found: &mut Vec<Name>, depth: u8) {
    if depth > limits::PARSE_NESTING {
        return;
    }
    while let Ok(token) = input.next() {
        match token {
            Token::Ident(name) if super::custom::is_custom_name(name) => found.push(Name::new(name)),
            Token::ParenthesisBlock => {
                let _ = input.parse_nested_block(|i| {
                    collect_queried(i, found, depth + 1);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
            }
            _ => {}
        }
    }
}

pub fn lone_wide_keyword(text: &str) -> Option<CssWide> {
    let mut parser = Parser::new(text);
    let wide = parser.expect_ident().ok().and_then(|ident| CssWide::from_ident(ident))?;
    parser.expect_exhausted().ok()?;
    Some(wide)
}

#[cfg(test)]
mod tests;
