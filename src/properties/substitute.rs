use std::collections::HashMap;
use std::sync::Arc;

use cssparser::{Parser, Token, TokenSerializationType};

use super::CssWide;
use super::custom::{Name, trim_css};
use super::registry::{Registration, Registry};
use crate::limits;
use crate::selectors::Namespaces;
use crate::style::{CustomMap, custom_lookup, custom_lookup_ref};

pub struct Scope<'a> {
    pub parent: Option<&'a CustomMap>,
    pub parent_own: Option<&'a CustomMap>,
    pub parent_taint: Option<&'a Taint>,
    pub registry: Option<&'a Registry>,
    pub attr: &'a dyn Fn(&str, &str) -> Option<String>,
}

impl Scope<'_> {
    pub fn registration(&self, name: &Name) -> Option<&Registration> {
        self.registry.and_then(|r| r.get(name)).map(|r| &**r)
    }

    pub fn parent_value(&self, name: &Name) -> Option<Arc<str>> {
        let empty = CustomMap::new();
        custom_lookup(self.parent.unwrap_or(&empty), self.parent_own, self.registry, name)
    }

    pub fn accepts(&self, name: &Name, value: &str, budget: &mut usize) -> bool {
        let Some(registration) = self.registration(name) else { return true };
        let simplified = if crate::values::random::may_contain_random(value) { crate::values::random::simplify_keys(value, name.as_str()) } else { None };
        let value = simplified.as_deref().unwrap_or(value);
        let cost = registration.syntax.match_cost(value);
        if cost > *budget {
            return false;
        }
        *budget -= cost;
        registration.syntax.matches(value)
    }

    pub fn invalid_at_computed_value_time(&self, map: &mut CustomMap, name: &Name) {
        match self.registration(name) {
            None => {
                map.remove(name);
            }
            Some(r) if r.syntax.is_universal() => {
                map.insert(name.clone(), None);
            }
            Some(_) => self.unset(map, name),
        }
    }

    pub fn inherit(&self, map: &mut CustomMap, name: &Name) {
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

    pub fn unset(&self, map: &mut CustomMap, name: &Name) {
        if self.registration(name).is_none_or(|r| r.inherits) {
            self.inherit(map, name);
        } else {
            map.remove(name);
        }
    }
}

pub type Taint = std::collections::BTreeSet<Name>;

const URL_FUNCTIONS: [&str; 7] = ["url", "src", "image-set", "-webkit-image-set", "image", "cross-fade", "-webkit-cross-fade"];

pub(crate) type Pending = (Name, Arc<super::custom::CustomValue>);

pub(crate) type CalcResolver<'a> = &'a dyn Fn(&crate::values::calc::Calc) -> Option<f32>;

pub struct Substitution<'a> {
    pub(crate) namespaces: Option<&'a Namespaces>,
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

    pub(crate) fn with_namespaces(mut self, namespaces: Option<&'a Namespaces>) -> Self {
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
        "titlebar-area-x" | "titlebar-area-y" | "titlebar-area-width" | "titlebar-area-height" => Some("0px"),
        "preferred-text-scale" => Some("1"),
        _ => None,
    }
}

impl Substitution<'_> {
    fn insert(&mut self, out: &mut Out, value: &str) -> Result<(), ()> {
        if value.len() > limits::VAR_VALUE || self.budget < value.len() {
            return Err(());
        }
        self.budget -= value.len();
        if let Some((first, last)) = token_types(value) {
            out.push_token_text(value, first, last);
        }
        Ok(())
    }

    fn walk(&mut self, input: &mut Parser, out: &mut Out, depth: u8) -> Result<(), ()> {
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
                    let lower = name.to_ascii_lowercase();
                    self.invalid_result = false;
                    let replaced = input.parse_nested_block(|i| self.reference(i, &lower, depth + 1).map_err(|()| cssparser::ParseError::<()>::custom(())));
                    let Ok((value, tainted)) = replaced else {
                        if std::mem::take(&mut self.invalid_result) && self.readiness.is_some() && self.needs.is_none() {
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
                let readiness = match (self.readiness, custom.as_ref()) {
                    (Some(readiness), Some(custom)) => readiness(custom),
                    _ => Readiness::Ready,
                };
                if readiness == Readiness::Unresolved
                    && let Some(custom) = custom.as_ref()
                {
                    self.needs = Some((custom.clone(), input.position().byte_index()));
                    return Err(());
                }
                let (found, tainted) = match custom.as_ref() {
                    Some(custom) if readiness == Readiness::InProgress => {
                        self.cycles.push(custom.clone());
                        self.cyclic = true;
                        (None, false)
                    }
                    Some(custom) => {
                        let (found, tainted) = self.lookup(custom);
                        self.note(custom, found, tainted);
                        (found, tainted)
                    }
                    None => (None, false),
                };
                found_tainted |= found.is_some() && tainted;
                found.map(|v| v.to_string())
            }
            "inherit" => {
                self.element_dependent = true;
                let custom = custom_name(name)?;
                let found = custom.as_ref().and_then(|custom| self.scope.parent_value(custom).map(|v| v.to_string()));
                found_tainted |= found.is_some() && custom.as_ref().is_some_and(|c| self.scope.parent_taint.is_some_and(|t| t.contains(c)));
                found
            }
            "env" => {
                let mut parts = name.split_whitespace();
                match (parts.next(), parts.next()) {
                    (Some(n), None) => env_value(n).map(str::to_owned),
                    _ => None,
                }
            }
            "attr" => {
                self.element_dependent = true;
                let Some((prefix, attribute, kind)) = attr_spec(name) else { return Err(()) };
                let namespace = match prefix.as_deref() {
                    None | Some("") => Some(""),
                    Some(p) => self.namespaces.and_then(|n| n.prefixes.get(p)).map(|(_, url)| &**url),
                };
                let key = (namespace.unwrap_or_default().to_owned(), attribute.clone());
                if namespace.is_some() && self.attributes.contains(&key) {
                    self.attribute_cycle = Some(key);
                    return Err(());
                }
                let value = namespace.and_then(|ns| (self.scope.attr)(ns, &attribute)).filter(|v| v.len() <= limits::VAR_VALUE);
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
            None if has_fallback && !(self.cyclic && self.readiness.is_some()) => {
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

    pub(crate) fn run_plan(&mut self, plan: &Plan) -> Option<String> {
        let mut out = Out::new();
        let walked = self.execute(plan, &mut out);
        self.ranges = out.ranges;
        walked.ok()?;
        if self.invalid {
            return None;
        }
        Some(out.text)
    }

    fn execute(&mut self, plan: &Plan, out: &mut Out) -> Result<(), ()> {
        for piece in &plan.pieces {
            match piece {
                Piece::Text { text, first: Some(first), last } => out.push_token_text(text, *first, *last),
                Piece::Text { text, first: None, last } => {
                    out.text.push_str(text);
                    out.last = *last;
                }
                Piece::Var { name, at, fallback } => {
                    self.invalid_result = false;
                    let Ok((value, tainted)) = self.var_reference(name, *at, fallback.as_deref()) else {
                        if std::mem::take(&mut self.invalid_result) && self.readiness.is_some() && self.needs.is_none() {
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
            }
            if out.text.len() > limits::VAR_VALUE {
                return Err(());
            }
        }
        Ok(())
    }

    fn var_reference(&mut self, custom: &Name, at: usize, fallback: Option<&str>) -> Result<(String, bool), ()> {
        let readiness = self.readiness.map_or(Readiness::Ready, |readiness| readiness(custom));
        if readiness == Readiness::Unresolved {
            self.needs = Some((custom.clone(), at));
            return Err(());
        }
        let (found, tainted) = if readiness == Readiness::InProgress {
            self.cycles.push(custom.clone());
            self.cyclic = true;
            (None, false)
        } else {
            let (found, tainted) = self.lookup(custom);
            self.note(custom, found, tainted);
            (found, tainted)
        };
        let found_tainted = found.is_some() && tainted;
        match (found, fallback) {
            (Some(v), _) => Ok((v.to_string(), found_tainted)),
            (None, Some(fallback)) if !(self.cyclic && self.readiness.is_some()) => Ok((fallback.to_owned(), false)),
            (None, _) => {
                self.invalid_result = true;
                Err(())
            }
        }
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

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pieces: Box<[Piece]>,
}

#[derive(Debug, PartialEq)]
enum Piece {
    Text { text: Box<str>, first: Option<TokenSerializationType>, last: TokenSerializationType },
    Var { name: Name, at: usize, fallback: Option<Box<str>> },
}

#[derive(Default)]
struct Planner {
    pieces: Vec<Piece>,
    text: String,
    first: Option<Option<TokenSerializationType>>,
    last: TokenSerializationType,
}

impl Planner {
    fn token(&mut self, text: &str, first: TokenSerializationType, last: TokenSerializationType) {
        match self.first {
            None => self.first = Some(Some(first)),
            Some(_) if self.last.needs_separator_when_before(first) => self.text.push_str("/**/"),
            Some(_) => {}
        }
        self.text.push_str(text);
        self.last = last;
    }

    fn close(&mut self, text: &str) {
        if self.first.is_none() {
            self.first = Some(None);
        }
        self.text.push_str(text);
        self.last = TokenSerializationType::Nothing;
    }

    fn flush(&mut self) {
        if let Some(first) = self.first.take() {
            self.pieces.push(Piece::Text { text: std::mem::take(&mut self.text).into(), first, last: self.last });
        }
    }
}

fn nested<'i, T>(input: &mut Parser<'i>, inner: impl FnOnce(&mut Parser<'i>) -> Option<T>) -> Option<T> {
    input.parse_nested_block(|i| inner(i).ok_or_else(|| cssparser::ParseError::<()>::custom(()))).ok()
}

pub(crate) fn plan(text: &str) -> Option<Plan> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut planner = Planner::default();
    plan_walk(&mut parser, &mut planner, 0)?;
    planner.flush();
    Some(Plan { pieces: planner.pieces.into() })
}

fn plan_walk(input: &mut Parser, planner: &mut Planner, depth: u8) -> Option<()> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    loop {
        let start = input.position();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else { return Some(()) };
        let ty = token.serialization_type();
        match token {
            Token::Function(ref name) if super::custom::is_reference_function(name) => {
                if !name.eq_ignore_ascii_case("var") {
                    return None;
                }
                let var = nested(input, |i| plan_var(i, depth + 1))?;
                planner.flush();
                planner.pieces.push(var);
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => "]",
                    Token::CurlyBracketBlock => "}",
                    _ => ")",
                };
                planner.token(input.slice_from(start), ty, TokenSerializationType::Nothing);
                nested(input, |i| plan_walk(i, planner, depth + 1))?;
                planner.close(close);
            }
            _ => planner.token(input.slice_from(start), ty, ty),
        }
    }
}

fn plan_var(input: &mut Parser, depth: u8) -> Option<Piece> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    let ident = input
        .parse_until_before(cssparser::Delimiter::Comma, |i| {
            let mut ident = None;
            loop {
                let start = i.position();
                match i.next_including_whitespace_and_comments().cloned() {
                    Err(_) => break,
                    Ok(Token::WhiteSpace(_)) => {}
                    Ok(Token::Ident(id)) if ident.is_none() && i.slice_from(start) == &*id => ident = Some(id.as_ref().to_owned()),
                    Ok(_) => return Err(cssparser::ParseError::<()>::custom(())),
                }
            }
            ident.ok_or_else(|| cssparser::ParseError::<()>::custom(()))
        })
        .ok()?;
    let name = custom_name(&ident).ok()??;
    let has_fallback = input.try_parse(|i| i.expect_comma()).is_ok();
    let at = input.position().byte_index();
    let fallback = if has_fallback {
        skip_leading_blanks(input);
        let mut out = Out::new();
        plan_literal(input, &mut out, depth)?;
        Some(strip_braces(trim_css(&out.text)).into())
    } else {
        None
    };
    Some(Piece::Var { name, at, fallback })
}

fn plan_literal(input: &mut Parser, out: &mut Out, depth: u8) -> Option<()> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    loop {
        let start = input.position();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else { return Some(()) };
        let ty = token.serialization_type();
        match token {
            Token::Function(ref name) if super::custom::is_reference_function(name) => return None,
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => "]",
                    Token::CurlyBracketBlock => "}",
                    _ => ")",
                };
                out.push_token_text(input.slice_from(start), ty, TokenSerializationType::Nothing);
                nested(input, |i| plan_literal(i, out, depth + 1))?;
                out.text.push_str(close);
                out.last = TokenSerializationType::Nothing;
            }
            _ => out.push_token_text(input.slice_from(start), ty, ty),
        }
        if out.text.len() > limits::VAR_VALUE {
            return None;
        }
    }
}

pub fn references(text: &str) -> Vec<Name> {
    let mut found = Vec::new();
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    collect(&mut parser, &mut found, 0);
    found
}

fn collect(input: &mut Parser, found: &mut Vec<Name>, depth: u8) {
    if depth > limits::PARSE_NESTING {
        return;
    }
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let token = token.clone();
        match token {
            Token::Function(ref name) if name.eq_ignore_ascii_case("var") => {
                let _ = input.parse_nested_block(|i| {
                    i.skip_whitespace();
                    if let Ok(Token::Ident(n)) = i.next().cloned()
                        && n.starts_with("--")
                    {
                        found.push(Name::new(&n));
                    }
                    collect(i, found, depth + 1);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let _ = input.parse_nested_block(|i| {
                    collect(i, found, depth + 1);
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

const PENDING_SCAN: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolution {
    Unresolved,
    InProgress,
    Done,
}

pub(crate) fn resolve_customs(map: &mut CustomMap, scope: &Scope, pending: Vec<Pending>, budget: &mut usize, taint: &mut Taint) -> Vec<(Name, CssWide)> {
    let mut reverted = Vec::new();
    let index: HashMap<&Name, usize> =
        if pending.len() > PENDING_SCAN { pending.iter().enumerate().map(|(i, (n, _))| (n, i)).collect() } else { HashMap::new() };
    let position = |name: &Name| if pending.len() > PENDING_SCAN { index.get(name).copied() } else { pending.iter().position(|(n, _)| n == name) };
    let n = pending.len();
    let mut state = vec![Resolution::Unresolved; n];
    let mut cyclic = vec![false; n];
    let mut stack_at = vec![0usize; n];
    let mut stack: Vec<usize> = Vec::new();
    for root in 0..n {
        if state.get(root) != Some(&Resolution::Unresolved) {
            continue;
        }
        if let Some(at) = stack_at.get_mut(root) {
            *at = stack.len();
        }
        stack.push(root);
        if let Some(s) = state.get_mut(root) {
            *s = Resolution::InProgress;
        }
        while let Some(&v) = stack.last() {
            let Some((name, value)) = pending.get(v) else {
                stack.pop();
                continue;
            };
            let (result, tainted, needs, cycles) = {
                let readiness = |name: &Name| match position(name).and_then(|i| state.get(i)) {
                    Some(Resolution::Unresolved) => Readiness::Unresolved,
                    Some(Resolution::InProgress) => Readiness::InProgress,
                    _ => Readiness::Ready,
                };
                let mut sub = Substitution::new(map, None, scope, *budget, Some(&*taint)).with_namespaces(value.namespaces.as_deref());
                sub.readiness = Some(&readiness);
                sub.cyclic = cyclic.get(v) == Some(&true);
                let result = match value.plan.as_deref() {
                    Some(plan) => sub.run_plan(plan),
                    None => sub.run(&value.css),
                };
                *budget = sub.budget;
                (result, sub.tainted, sub.needs, sub.cycles)
            };
            let lowest = cycles.iter().filter_map(&position).filter_map(|w| stack_at.get(w).copied()).min();
            for u in lowest.and_then(|from| stack.get(from..)).unwrap_or_default() {
                if let Some(c) = cyclic.get_mut(*u) {
                    *c = true;
                }
            }
            if let Some((needed, walked)) = needs {
                *budget = budget.saturating_sub(walked);
                match position(&needed) {
                    Some(w) if state.get(w) == Some(&Resolution::Unresolved) => {
                        if let Some(at) = stack_at.get_mut(w) {
                            *at = stack.len();
                        }
                        stack.push(w);
                        if let Some(s) = state.get_mut(w) {
                            *s = Resolution::InProgress;
                        }
                    }
                    _ => {
                        stack.pop();
                        if let Some(s) = state.get_mut(v) {
                            *s = Resolution::Done;
                        }
                        scope.invalid_at_computed_value_time(map, name);
                    }
                }
                continue;
            }
            stack.pop();
            if let Some(s) = state.get_mut(v) {
                *s = Resolution::Done;
            }
            if cyclic.get(v) == Some(&true) {
                scope.invalid_at_computed_value_time(map, name);
                continue;
            }
            let from_parent = |taint: &mut Taint| {
                if scope.parent_taint.is_some_and(|t| t.contains(name)) && scope.registration(name).is_none_or(|r| r.inherits) {
                    taint.insert(name.clone());
                }
            };
            match result.as_deref().map(|text| (text, lone_wide_keyword(text))) {
                Some((text, None)) => {
                    let text = trim_css(text);
                    let url_from_attribute =
                        tainted && scope.registration(name).is_some_and(|r| !r.syntax.is_universal()) && taints_a_url(text, &[(0, text.len())]);
                    if !url_from_attribute && scope.accepts(name, text, budget) {
                        map.insert(name.clone(), Some(Arc::from(text)));
                        if tainted {
                            taint.insert(name.clone());
                        }
                    } else {
                        scope.invalid_at_computed_value_time(map, name);
                    }
                }
                Some((_, Some(CssWide::Inherit))) => {
                    scope.inherit(map, name);
                    from_parent(taint);
                }
                Some((_, Some(CssWide::Unset))) => {
                    scope.unset(map, name);
                    from_parent(taint);
                }
                Some((_, Some(wide @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule)))) => {
                    map.remove(name);
                    reverted.push((name.clone(), wide));
                }
                Some((_, Some(CssWide::Initial))) => {
                    map.remove(name);
                }
                None => scope.invalid_at_computed_value_time(map, name),
            }
        }
    }
    reverted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> CustomMap {
        pairs.iter().map(|(k, v)| (Name::new(k), Some(Arc::from(*v)))).collect()
    }

    fn pending_value(css: &str) -> Arc<super::super::custom::CustomValue> {
        Arc::new(super::super::custom::CustomValue::new(Arc::from(css), true))
    }

    fn run(text: &str, customs: &CustomMap) -> Option<String> {
        let attr = |ns: &str, n: &str| (ns.is_empty() && n == "data-x").then(|| "hi".to_owned());
        let scope = Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &attr };
        Substitution::new(customs, None, &scope, limits::VAR_ELEMENT, None).run(text)
    }

    #[test]
    fn substitutes() {
        let m = map(&[("--a", "10px"), ("--b", "1"), ("--c", "red")]);
        assert_eq!(run("var(--a)", &m).as_deref(), Some("10px"));
        assert_eq!(run("calc(var(--a) + 2px)", &m).as_deref(), Some("calc(10px + 2px)"));
        assert_eq!(run("var(--b)px", &m).as_deref(), Some("1/**/px"));
        assert_eq!(run("var(--missing)", &m), None);
        assert_eq!(run("var(--missing, 3px)", &m).as_deref(), Some("3px"));
        assert_eq!(run("var(--missing, var(--c))", &m).as_deref(), Some("red"));
        assert_eq!(run("var(--a, var(--missing))", &m).as_deref(), Some("10px"));
        assert_eq!(run("var(--x, var(--y, var(--a, var(--missing))))", &m).as_deref(), Some("10px"));
        assert_eq!(run("var(--x, var(--missing))", &m), None);
        assert_eq!(run("var({--a})", &m).as_deref(), Some("10px"));
        assert_eq!(run("env(safe-area-inset-top)", &m).as_deref(), Some("0px"));
        assert_eq!(run("attr(data-x)", &m).as_deref(), Some("\"hi\""));
    }

    #[test]
    fn cycles_become_invalid() {
        let mut m = map(&[("--base", "1px")]);
        let pending = vec![
            (Name::new("--x"), Arc::from("var(--y)")),
            (Name::new("--y"), Arc::from("var(--x)")),
            (Name::new("--z"), Arc::from("var(--base) var(--base)")),
            (Name::new("--w"), Arc::from("var(--x, 5px)")),
            (Name::new("--self"), Arc::from("var(--self)")),
        ]
        .into_iter()
        .map(|(n, v): (Name, Arc<str>)| (n, Arc::new(super::super::custom::CustomValue::new(v, true))))
        .collect();
        let mut budget = limits::VAR_ELEMENT;
        resolve_customs(
            &mut m,
            &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None },
            pending,
            &mut budget,
            &mut Taint::new(),
        );
        assert!(!m.contains_key(&Name::new("--x")));
        assert!(!m.contains_key(&Name::new("--y")));
        assert!(!m.contains_key(&Name::new("--self")));
        assert_eq!(m.get(&Name::new("--z")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("1px 1px"));
        assert_eq!(m.get(&Name::new("--w")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("5px"));
    }

    #[test]
    fn long_chains_do_not_recurse() {
        let mut m = CustomMap::new();
        let pending: Vec<Pending> = (0..50_000).map(|i| (Name::new(&format!("--v{i}")), pending_value(&format!("var(--v{})", i + 1)))).collect();
        m.insert(Name::new("--v50000"), Some(Arc::from("7")));
        let mut budget = limits::VAR_ELEMENT;
        resolve_customs(
            &mut m,
            &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None },
            pending,
            &mut budget,
            &mut Taint::new(),
        );
        assert_eq!(m.get(&Name::new("--v0")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("7"));
    }

    #[test]
    fn exponential_growth_is_cut_off() {
        let mut m = map(&[("--v0", "xxxxxxxxxxxxxxxx")]);
        let pending: Vec<Pending> = (1..40).map(|i| (Name::new(&format!("--v{i}")), pending_value(&format!("var(--v{p}) var(--v{p})", p = i - 1)))).collect();
        let mut budget = limits::VAR_ELEMENT;
        resolve_customs(
            &mut m,
            &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None },
            pending,
            &mut budget,
            &mut Taint::new(),
        );
        assert!(!m.contains_key(&Name::new("--v39")));
        assert!(m.to_map().values().flatten().all(|v| v.len() <= limits::VAR_VALUE));
    }

    type ReadinessFn = dyn Fn(&Name) -> Readiness;

    #[derive(Debug, PartialEq)]
    struct Observed {
        result: Option<String>,
        needs: Option<(Name, usize)>,
        cycles: Vec<Name>,
        cyclic: bool,
        budget: usize,
        ranges: Vec<(usize, usize)>,
        tainted: bool,
        taint_events: usize,
        invalid: bool,
        lookups: Option<Vec<Lookup>>,
        element_dependent: bool,
    }

    fn observe(
        text: &str,
        customs: &CustomMap,
        taint: &Taint,
        readiness: Option<&dyn Fn(&Name) -> Readiness>,
        budget: usize,
        planned: bool,
    ) -> Option<Observed> {
        let attr = |_: &str, _: &str| None;
        let scope = Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &attr };
        let mut sub = Substitution::new(customs, None, &scope, budget, Some(taint)).recording();
        sub.readiness = readiness;
        let result = if planned { sub.run_plan(&plan(text)?) } else { sub.run(text) };
        Some(Observed {
            result,
            needs: sub.needs,
            cycles: sub.cycles,
            cyclic: sub.cyclic,
            budget: sub.budget,
            ranges: sub.ranges,
            tainted: sub.tainted,
            taint_events: sub.taint_events,
            invalid: sub.invalid,
            lookups: sub.lookups,
            element_dependent: sub.element_dependent,
        })
    }

    fn plans_agree(texts: &[String], customs: &CustomMap) -> (usize, usize) {
        let names: Vec<Name> = texts.iter().flat_map(|t| references(t)).collect();
        let taint: Taint = names.iter().step_by(2).cloned().collect();
        let mode = |n: &Name| {
            let h = n.as_str().bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
            [Readiness::Ready, Readiness::Unresolved, Readiness::InProgress][(h % 3) as usize]
        };
        let ready = |_: &Name| Readiness::Ready;
        let readiness: [Option<&ReadinessFn>; 3] = [None, Some(&ready), Some(&mode)];
        let (mut planned, mut total) = (0, 0);
        for text in texts {
            total += 1;
            for r in readiness {
                for budget in [limits::VAR_ELEMENT, 64, 3] {
                    let Some(fast) = observe(text, customs, &taint, r, budget, true) else { continue };
                    let slow = observe(text, customs, &taint, r, budget, false);
                    assert_eq!(Some(&fast), slow.as_ref(), "plan and walk differ on {text:?}");
                }
            }
            planned += usize::from(plan(text).is_some());
        }
        (planned, total)
    }

    fn mutations(text: &str) -> Vec<String> {
        let mut out = vec![text.to_owned(), text.to_uppercase(), text.replace("var(", "var( "), text.replace("var(", "VAR(/**/")];
        out.push(text.replace(')', ""));
        out.push(text.replace(", ", ","));
        out.push(text.replace("--", "-\\2d"));
        out.push(format!("{text}px"));
        out.push(format!("1{text}"));
        out.push(format!("{text}{text}"));
        let chars: Vec<char> = text.chars().collect();
        for cut in [chars.len() / 3, chars.len() / 2, chars.len().saturating_sub(1)] {
            out.push(chars.iter().take(cut).collect());
        }
        out
    }

    #[test]
    fn plans_substitute_exactly_like_the_walk() {
        let customs = map(&[("--a", "10px"), ("--b", "1"), ("--c", "red"), ("--sp", " a "), ("--ident", "foo"), ("--blk", "{x}"), ("--neg", "-1")]);
        let texts: Vec<String> = [
            "var(--a)",
            "calc(var(--a) + 2px)",
            "var(--b)px",
            "var(--b)var(--b)",
            "-var(--ident)",
            "var(--neg)var(--neg)",
            "var(--missing)",
            "var(--missing, 3px)",
            "var(--missing,)",
            "var(--missing, {a b})",
            "var(--missing,  calc(1px + (2px)) )",
            "var(--missing, var(--c))",
            "var(--a, var(--missing))",
            "var({--a})",
            "var( --a )",
            "var(--a /**/)",
            "var(--)",
            "var(--a --b)",
            "var(a)",
            "var(--a\\62)",
            "rgb(var(--b) var(--b) var(--b) / 50%)",
            "[var(--ident)] {var(--blk)}",
            "url(x) var(--sp) \"s\" #id 1e3 50% U+0-7F",
            "var(--a)/**/var(--b)",
            "a(b(c(d(var(--a)",
            "env(safe-area-inset-top) var(--a)",
            "var(--a) attr(data-x)",
            "inherit(--a)",
        ]
        .iter()
        .flat_map(|t| mutations(t))
        .collect();
        let (planned, total) = plans_agree(&texts, &customs);
        assert!(planned * 2 > total, "only {planned} of {total} texts got a plan");
    }

    #[test]
    #[ignore = "needs ACSS_PLAN_CORPUS: files whose var() uses are compared"]
    fn plans_agree_on_a_corpus() {
        let files = std::env::var("ACSS_PLAN_CORPUS").unwrap_or_default();
        let mut texts = Vec::new();
        let mut customs = CustomMap::new();
        for file in files.split_whitespace() {
            let Ok(css) = std::fs::read_to_string(file) else { continue };
            for chunk in css.split([';', '{', '}']) {
                let Some((property, value)) = chunk.split_once(':') else { continue };
                let property = property.trim();
                if property.starts_with("--") && !property.contains(char::is_whitespace) {
                    customs.insert(Name::new(property), Some(Arc::from(value.trim())));
                }
                if value.contains("var(") {
                    texts.extend(mutations(value.trim()));
                }
            }
        }
        let (planned, total) = plans_agree(&texts, &customs);
        println!("PLANS {planned} of {total} texts planned, all agree with the walk");
    }
}
