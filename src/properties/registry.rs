use std::collections::HashMap;
use std::sync::Arc;

use cssparser::{Parser, Token};

use super::CssWide;
use super::custom::Name;
use crate::limits;
use crate::values::calc::{Accept, Base, Unit, is_math_function, parse_math_function};
use crate::values::length::{LengthPercentage, Range};
use crate::values::number::{IntegerOrCalc, NumberOrCalc};
use crate::values::{Color, PResult, Parse, invalid};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Length,
    Number,
    Percentage,
    LengthPercentage,
    Color,
    Image,
    Url,
    Integer,
    Angle,
    Time,
    Resolution,
    TransformFunction,
    TransformList,
    CustomIdent,
    String,
}

const KINDS: &[(&str, Kind)] = &[
    ("length", Kind::Length),
    ("number", Kind::Number),
    ("percentage", Kind::Percentage),
    ("length-percentage", Kind::LengthPercentage),
    ("color", Kind::Color),
    ("image", Kind::Image),
    ("url", Kind::Url),
    ("integer", Kind::Integer),
    ("angle", Kind::Angle),
    ("time", Kind::Time),
    ("resolution", Kind::Resolution),
    ("transform-function", Kind::TransformFunction),
    ("transform-list", Kind::TransformList),
    ("custom-ident", Kind::CustomIdent),
    ("string", Kind::String),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Term {
    Type(Kind),
    Ident(Box<str>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Multiplier {
    One,
    Space,
    Comma,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Component {
    pub term: Term,
    pub multiplier: Multiplier,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Syntax {
    Universal,
    Components(Vec<Component>),
}

const CSS_WHITESPACE: &[char] = &[' ', '\t', '\n', '\r', '\u{c}'];

fn is_reserved_ident(ident: &str) -> bool {
    CssWide::from_ident(ident).is_some() || ident.eq_ignore_ascii_case("default")
}

fn component(text: &str) -> Option<Component> {
    let (body, multiplier) = match text.strip_suffix('+') {
        Some(body) => (body, Multiplier::Space),
        None => match text.strip_suffix('#') {
            Some(body) => (body, Multiplier::Comma),
            None => (text, Multiplier::One),
        },
    };
    if let Some(inner) = body.strip_prefix('<') {
        let name = inner.strip_suffix('>')?;
        let kind = KINDS.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)?;
        if kind == Kind::TransformList && multiplier != Multiplier::One {
            return None;
        }
        return Some(Component { term: Term::Type(kind), multiplier });
    }
    let mut parser = Parser::new(body);
    let ident = parser.expect_ident().ok()?.as_ref().to_owned();
    parser.expect_exhausted().ok()?;
    if body.starts_with(CSS_WHITESPACE) || is_reserved_ident(&ident) {
        return None;
    }
    Some(Component { term: Term::Ident(ident.into()), multiplier })
}

impl Syntax {
    pub fn parse(text: &str) -> Option<Syntax> {
        let text = text.trim_matches(CSS_WHITESPACE);
        if text.is_empty() || text.len() > limits::SYNTAX_BYTES {
            return None;
        }
        if text == "*" {
            return Some(Syntax::Universal);
        }
        let mut components = Vec::new();
        for part in text.split('|') {
            if components.len() == limits::SYNTAX_COMPONENTS {
                return None;
            }
            components.push(component(part.trim_matches(CSS_WHITESPACE))?);
        }
        Some(Syntax::Components(components))
    }

    pub(crate) fn is_one_component(&self) -> bool {
        matches!(self, Syntax::Components(components) if components.len() == 1)
    }

    fn write(&self, out: &mut String) {
        let Syntax::Components(components) = self else { return out.push('*') };
        for (i, component) in components.iter().enumerate() {
            if i > 0 {
                out.push_str(" | ");
            }
            match &component.term {
                Term::Type(kind) => {
                    let name = KINDS.iter().find(|(_, k)| k == kind).map_or("", |(name, _)| *name);
                    out.push('<');
                    out.push_str(name);
                    out.push('>');
                }
                Term::Ident(ident) => crate::values::write_ident(out, ident),
            }
            match component.multiplier {
                Multiplier::One => {}
                Multiplier::Space => out.push('+'),
                Multiplier::Comma => out.push('#'),
            }
        }
    }

    pub fn is_universal(&self) -> bool {
        matches!(self, Syntax::Universal)
    }

    pub(crate) fn is_one_color(&self) -> bool {
        matches!(self, Syntax::Components(components) if matches!(components.as_slice(), [Component { term: Term::Type(Kind::Color), multiplier: Multiplier::One }]))
    }

    pub fn mentions_url(&self) -> bool {
        matches!(self, Syntax::Components(components) if components.iter().any(|c| c.term == Term::Type(Kind::Url)))
    }

    pub fn match_cost(&self, value: &str) -> usize {
        match self {
            Syntax::Universal => 0,
            Syntax::Components(c) => value.len().max(1).saturating_mul(c.len()),
        }
    }

    pub fn matches(&self, value: &str) -> bool {
        let Syntax::Components(components) = self else { return true };
        components.iter().any(|c| {
            let mut parser = Parser::new(value);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            parser.parse_entirely(|i| component_value(i, c, None)).is_ok()
        })
    }

    pub fn specified(&self, value: &str) -> Option<String> {
        let Syntax::Components(components) = self else { return Some(value.to_owned()) };
        components.iter().find_map(|c| {
            let mut parser = Parser::new(value);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            let mut out = String::new();
            let parsed = parser.parse_entirely(|i| component_value(i, c, Some(&mut out)));
            (parsed.is_ok() && out.len() <= limits::VAR_VALUE).then_some(out)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TooLong;

impl Syntax {
    pub fn compute(&self, value: &str, cx: &crate::values::Context, color: Option<&crate::values::AbsoluteColor>) -> Result<Option<String>, TooLong> {
        let Syntax::Components(components) = self else { return Ok(None) };
        for c in components {
            let mut parser = Parser::new(value);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            let mut out = String::new();
            let parsed = parser.parse_entirely(|i| computed_component(i, c, cx, color, &mut out));
            if out.len() > limits::VAR_VALUE {
                return Err(TooLong);
            }
            if parsed.is_ok() {
                return Ok(Some(out));
            }
        }
        Ok(None)
    }
}

fn computed_component(
    input: &mut Parser,
    component: &Component,
    cx: &crate::values::Context,
    color: Option<&crate::values::AbsoluteColor>,
    out: &mut String,
) -> PResult<()> {
    match component.multiplier {
        Multiplier::One => computed_term(input, &component.term, cx, color, out),
        Multiplier::Space => {
            computed_term(input, &component.term, cx, color, out)?;
            while !input.is_exhausted() {
                if out.len() > limits::VAR_VALUE {
                    return invalid();
                }
                out.push(' ');
                computed_term(input, &component.term, cx, color, out)?;
            }
            Ok(())
        }
        Multiplier::Comma => {
            let mut first = true;
            input
                .parse_comma_separated(|i| {
                    if !std::mem::replace(&mut first, false) {
                        out.push_str(", ");
                    }
                    if out.len() > limits::VAR_VALUE {
                        return invalid();
                    }
                    computed_term(i, &component.term, cx, color, out)
                })
                .map(|_| ())
        }
    }
}

fn computed_dimension(input: &mut Parser, base: Base, accept: Accept, cx: &crate::values::Context, canonical: &str, out: &mut String) -> PResult<()> {
    use crate::values::calc::Node;
    let token = input.next()?.clone();
    let value = match token {
        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
            Some(u) if u.base() == Some(base) => value * u.canonical_factor().unwrap_or(1.0),
            _ => return invalid(),
        },
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            match parse_math_function(input, &name, accept)?.compute(cx) {
                Node::Leaf(l) => l.value * l.unit.canonical_factor().unwrap_or(1.0),
                _ => return invalid(),
            }
        }
        _ => return invalid(),
    };
    crate::values::write_number(out, crate::values::finite(value));
    out.push_str(canonical);
    Ok(())
}

fn computed_term(input: &mut Parser, term: &Term, cx: &crate::values::Context, color: Option<&crate::values::AbsoluteColor>, out: &mut String) -> PResult<()> {
    use crate::values::{ToComputed, ToCss};
    let kind = match term {
        Term::Ident(wanted) => {
            let ident = input.expect_ident()?;
            if ident.as_ref() != wanted.as_ref() {
                return invalid();
            }
            out.push_str(wanted);
            return Ok(());
        }
        Term::Type(kind) => *kind,
    };
    match kind {
        Kind::Length => LengthPercentage::parse_with(input, Range::All, false)?.compute(cx, Range::All).to_css(out),
        Kind::LengthPercentage => LengthPercentage::parse_with(input, Range::All, true)?.compute(cx, Range::All).to_css(out),
        Kind::Number => crate::values::write_number(out, crate::values::finite(NumberOrCalc::parse_with(input, Accept::Number)?.compute(cx))),
        Kind::Integer => out.push_str(&IntegerOrCalc::parse(input)?.compute(cx).to_string()),
        Kind::Percentage => {
            let token = input.next()?.clone();
            let value = match token {
                Token::Percentage { unit_value, .. } => unit_value * 100.0,
                Token::Function(ref name) if is_math_function(name) => {
                    let name = name.to_string();
                    match parse_math_function(input, &name, Accept::Percentage)?.compute(cx) {
                        crate::values::calc::Node::Leaf(l) => l.value,
                        _ => return invalid(),
                    }
                }
                _ => return invalid(),
            };
            crate::values::write_number(out, crate::values::finite(value));
            out.push('%');
        }
        Kind::Angle => computed_dimension(input, Base::Angle, Accept::Angle, cx, "deg", out)?,
        Kind::Time => computed_dimension(input, Base::Time, Accept::Time, cx, "s", out)?,
        Kind::Resolution => computed_dimension(input, Base::Resolution, Accept::Resolution, cx, "dppx", out)?,
        Kind::Color => {
            let computed = Color::parse(input)?.to_computed(cx);
            match color {
                Some(color) => computed.resolve(color).write(out),
                None => computed.to_css(out),
            }
        }
        Kind::Url => {
            let url = crate::values::image::parse_url(input)?;
            crate::values::image::write_url(out, &crate::values::image::resolve_url(cx, &url));
        }
        Kind::Image => image(input)?.to_computed(cx).to_css(out),
        Kind::TransformFunction => crate::values::Transform::parse_one(input)?.to_computed(cx).to_css(out),
        Kind::TransformList => crate::values::Transform::parse_list(input)?.to_computed(cx).to_css(out),
        Kind::CustomIdent => {
            let ident = input.expect_ident()?.clone();
            if is_reserved_ident(&ident) {
                return invalid();
            }
            let _ = cssparser::serialize_identifier(&ident, out);
        }
        Kind::String => crate::values::write_string(out, input.expect_string()?),
    }
    Ok(())
}

fn component_value(input: &mut Parser, component: &Component, mut out: Option<&mut String>) -> PResult<()> {
    match component.multiplier {
        Multiplier::One => term(input, &component.term, out),
        Multiplier::Space => {
            term(input, &component.term, out.as_deref_mut())?;
            while !input.is_exhausted() {
                if let Some(out) = out.as_deref_mut() {
                    if out.len() > limits::VAR_VALUE {
                        return invalid();
                    }
                    out.push(' ');
                }
                term(input, &component.term, out.as_deref_mut())?;
            }
            Ok(())
        }
        Multiplier::Comma => {
            let mut first = true;
            input
                .parse_comma_separated(|i| {
                    if let Some(out) = out.as_deref_mut() {
                        if !std::mem::replace(&mut first, false) {
                            out.push_str(", ");
                        }
                        if out.len() > limits::VAR_VALUE {
                            return invalid();
                        }
                    }
                    term(i, &component.term, out.as_deref_mut())
                })
                .map(|_| ())
        }
    }
}

fn dimension(input: &mut Parser, base: Base, accept: Accept, out: Option<&mut String>) -> PResult<()> {
    use crate::values::ToCss;
    let token = input.next()?.clone();
    match token {
        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
            Some(u) if u.base() == Some(base) && !(base == Base::Resolution && value < 0.0) => {
                if let Some(out) = out {
                    crate::values::write_number(out, value);
                    out.push_str(u.name());
                }
                Ok(())
            }
            _ => invalid(),
        },
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            let calc = parse_math_function(input, &name, accept)?;
            if let Some(out) = out {
                calc.to_css(out);
            }
            Ok(())
        }
        _ => invalid(),
    }
}

fn term(input: &mut Parser, term: &Term, out: Option<&mut String>) -> PResult<()> {
    use crate::values::ToCss;
    let kind = match term {
        Term::Ident(wanted) => {
            let ident = input.expect_ident()?;
            if ident.as_ref() != wanted.as_ref() {
                return invalid();
            }
            if let Some(out) = out {
                out.push_str(wanted);
            }
            return Ok(());
        }
        Term::Type(kind) => *kind,
    };
    let write = |out: Option<&mut String>, value: &dyn ToCss| {
        if let Some(out) = out {
            value.to_css(out);
        }
    };
    match kind {
        Kind::Length => write(out, &LengthPercentage::parse_with(input, Range::All, false)?),
        Kind::LengthPercentage => write(out, &LengthPercentage::parse_with(input, Range::All, true)?),
        Kind::Number => write(out, &NumberOrCalc::parse_with(input, Accept::Number)?),
        Kind::Integer => write(out, &IntegerOrCalc::parse(input)?),
        Kind::Percentage => {
            let token = input.next()?.clone();
            match token {
                Token::Percentage { unit_value, .. } => {
                    if let Some(out) = out {
                        crate::values::write_number(out, unit_value * 100.0);
                        out.push('%');
                    }
                }
                Token::Function(ref name) if is_math_function(name) => {
                    let name = name.to_string();
                    write(out, &parse_math_function(input, &name, Accept::Percentage)?);
                }
                _ => return invalid(),
            }
        }
        Kind::Angle => dimension(input, Base::Angle, Accept::Angle, out)?,
        Kind::Time => dimension(input, Base::Time, Accept::Time, out)?,
        Kind::Resolution => dimension(input, Base::Resolution, Accept::Resolution, out)?,
        Kind::Color => write(out, &Color::parse(input)?),
        Kind::Url => {
            let start = input.state();
            url(input)?;
            if let Some(out) = out {
                let end = input.state();
                input.reset(&start);
                let parsed = crate::values::image::parse_url(input);
                input.reset(&end);
                crate::values::image::write_url(out, &parsed?);
            }
        }
        Kind::Image => write(out, &image(input)?),
        Kind::TransformFunction => write(out, &crate::values::Transform::parse_one(input)?),
        Kind::TransformList => write(out, &crate::values::Transform::parse_list(input)?),
        Kind::CustomIdent => {
            let ident = input.expect_ident()?.clone();
            if is_reserved_ident(&ident) {
                return invalid();
            }
            if let Some(out) = out {
                let _ = cssparser::serialize_identifier(&ident, out);
            }
        }
        Kind::String => {
            let string = input.expect_string()?.clone();
            if let Some(out) = out {
                crate::values::write_string(out, &string);
            }
        }
    }
    Ok(())
}

fn image(input: &mut Parser) -> PResult<crate::values::Image> {
    match crate::values::Image::parse(input)? {
        crate::values::image::ImageOf::None => invalid(),
        image => Ok(image),
    }
}

fn url(input: &mut Parser) -> PResult<()> {
    let token = input.next()?.clone();
    match token {
        Token::UnquotedUrl(_) => Ok(()),
        Token::Function(ref name) if name.eq_ignore_ascii_case("url") || name.eq_ignore_ascii_case("src") => {
            input.parse_nested_block(|i| i.expect_string().map(|_| ()).map_err(Into::into))
        }
        _ => invalid(),
    }
}

fn computationally_independent(input: &mut Parser, depth: u8) -> bool {
    if depth > limits::PARSE_NESTING {
        return false;
    }
    while let Ok(token) = input.next() {
        let token = token.clone();
        match token {
            Token::Dimension { ref unit, .. } => {
                let relative = match Unit::from_name(unit) {
                    Some(u) => {
                        matches!(
                            u,
                            Unit::Em
                                | Unit::Rem
                                | Unit::Ex
                                | Unit::Rex
                                | Unit::Cap
                                | Unit::Rcap
                                | Unit::Ch
                                | Unit::Rch
                                | Unit::Ic
                                | Unit::Ric
                                | Unit::Lh
                                | Unit::Rlh
                        ) || u.name().starts_with("cq")
                    }
                    None => false,
                };
                if relative {
                    return false;
                }
            }
            Token::Function(ref name) => {
                let lower = name.to_ascii_lowercase();
                if matches!(lower.as_str(), "var" | "env" | "attr" | "inherit" | "if" | "random") || lower.starts_with("--") {
                    return false;
                }
                if input.parse_nested_block(|i| Ok::<bool, cssparser::ParseError<()>>(computationally_independent(i, depth + 1))) != Ok(true) {
                    return false;
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock
                if input.parse_nested_block(|i| Ok::<bool, cssparser::ParseError<()>>(computationally_independent(i, depth + 1))) != Ok(true) =>
            {
                return false;
            }
            _ => {}
        }
    }
    true
}

#[derive(Clone, Debug, PartialEq)]
pub struct Registration {
    pub syntax: Syntax,
    pub syntax_text: Arc<str>,
    pub inherits: bool,
    pub initial: Option<Arc<str>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RegisterError {
    Syntax,
    AlreadyRegistered,
    TooMany,
}

impl Registration {
    pub(crate) fn typed(syntax: Syntax) -> Registration {
        let mut text = String::new();
        syntax.write(&mut text);
        Registration { syntax, syntax_text: Arc::from(text), inherits: false, initial: None }
    }

    pub fn new(syntax_text: &str, inherits: bool, initial: Option<&str>) -> Result<Registration, RegisterError> {
        let syntax = Syntax::parse(syntax_text).ok_or(RegisterError::Syntax)?;
        let initial = match initial {
            Some(text) => {
                let mut parser = Parser::new(text);
                parser.set_nested_block_limit(limits::PARSE_NESTING);
                if !matches!(super::custom::parse_custom(&mut parser), Ok(super::custom::CustomDeclaration::Value(_))) {
                    return Err(RegisterError::Syntax);
                }
                let mut check = Parser::new(text);
                check.set_nested_block_limit(limits::PARSE_NESTING);
                if !computationally_independent(&mut check, 0) || !syntax.matches(text) {
                    return Err(RegisterError::Syntax);
                }
                let text = text.trim_matches(CSS_WHITESPACE);
                Some(Arc::from(normalized_initial(&syntax, text).as_deref().unwrap_or(text)))
            }
            None if syntax.is_universal() => None,
            None => return Err(RegisterError::Syntax),
        };
        Ok(Registration { syntax, syntax_text: Arc::from(syntax_text), inherits, initial })
    }
}

fn normalized_initial(syntax: &Syntax, text: &str) -> Option<String> {
    fn mentions_currentcolor(input: &mut Parser, depth: u8) -> bool {
        if depth > limits::PARSE_NESTING {
            return true;
        }
        while let Ok(token) = input.next() {
            match token.clone() {
                Token::Ident(i) if i.eq_ignore_ascii_case("currentcolor") => return true,
                Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock
                    if input.parse_nested_block(|i| Ok::<bool, cssparser::ParseError<()>>(mentions_currentcolor(i, depth + 1))).unwrap_or(true) =>
                {
                    return true;
                }
                _ => {}
            }
        }
        false
    }
    let mut scan = Parser::new(text);
    scan.set_nested_block_limit(limits::PARSE_NESTING);
    if syntax.is_universal() || mentions_currentcolor(&mut scan, 0) {
        return None;
    }
    let device = crate::values::Device::default();
    let cx = crate::style::root_context(&device);
    syntax.compute(text, &cx, Some(&crate::values::AbsoluteColor::BLACK)).ok().flatten()
}

pub type Registry = HashMap<Name, Arc<Registration>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_strings() {
        assert_eq!(Syntax::parse(" * "), Some(Syntax::Universal));
        assert!(Syntax::parse("<length>+ | <color>#").is_some());
        assert!(Syntax::parse("--foo | <color>").is_some());
        assert!(Syntax::parse("<transform-list>+").is_none());
        assert!(Syntax::parse("< length>").is_none());
        assert!(Syntax::parse("<length> +").is_none());
        assert!(Syntax::parse("a||b").is_none());
        assert!(Syntax::parse("initial").is_none());
        assert!(Syntax::parse("<Length>").is_none());
        assert!(Syntax::parse(&"a|".repeat(1000)).is_none());
    }

    #[test]
    fn registrations() {
        assert!(Registration::new("<length>", false, Some("2px")).is_ok());
        assert!(Registration::new("<length>", false, Some("2em")).is_err());
        assert!(Registration::new("<length>", false, None).is_err());
        assert!(Registration::new("*", true, None).is_ok());
        assert!(Registration::new("<color>+", false, Some("red blue")).is_ok());
        assert!(Registration::new("<length>#", false, Some("1px, 2px")).is_ok());
        assert!(Registration::new("<length>", false, Some("var(--x)")).is_err());
        assert!(Registration::new("foo | <integer>", false, Some("foo")).is_ok());
        assert!(Registration::new("foo | <integer>", false, Some("bar")).is_err());
    }
}
