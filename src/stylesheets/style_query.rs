use cssparser::{Parser, Token};

use super::media::{Cmp, comparison, same_direction, until_comparison};
use crate::limits;
use crate::properties::CssWide;
use crate::properties::block::split_important;
use crate::properties::custom::{CustomDeclaration, CustomValue, Name, has_reference_arguments, is_custom_name, is_reference_function, parse_custom, trim_css};
use crate::values::calc::{Unit, viewport_or_container_unit};
use crate::values::{PResult, invalid};

#[derive(Clone, PartialEq, Debug)]
pub enum StyleQuery {
    Is(Name, CustomDeclaration),
    Has(Name),
    Range { first: Side, second: (Cmp, Side), third: Option<(Cmp, Side)> },
    Not(Box<StyleQuery>),
    And(Vec<StyleQuery>),
    Or(Vec<StyleQuery>),
    Parens(Box<StyleQuery>),
    Unknown(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Side {
    Name(Name),
    Value(CustomDeclaration),
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct Needs {
    pub customs: std::collections::BTreeSet<Name>,
    pub attributes: std::collections::BTreeSet<Box<str>>,
    pub parent: bool,
    pub font: bool,
    pub metrics: bool,
    pub color: bool,
    pub environment: bool,
    pub viewport: bool,
    pub siblings: bool,
    pub anything: bool,
}

impl Needs {
    pub fn merge(&mut self, other: &Needs) {
        let Needs { customs, attributes, parent, font, metrics, color, environment, viewport, siblings, anything } = other;
        self.customs.extend(customs.iter().cloned());
        self.attributes.extend(attributes.iter().cloned());
        self.parent |= parent;
        self.font |= font;
        self.metrics |= metrics;
        self.color |= color;
        self.environment |= environment;
        self.viewport |= viewport;
        self.siblings |= siblings;
        self.anything |= anything;
    }

    fn unit(&mut self, unit: Unit) {
        self.viewport |= viewport_or_container_unit(unit);
        self.metrics |= unit.asks_the_font();
        self.font |= unit.asks_the_font() || matches!(unit, Unit::Em | Unit::Rem | Unit::Lh | Unit::Rlh);
    }

    pub fn text(&mut self, text: &str) {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        self.walk(&mut parser, 0);
    }

    pub fn value(&mut self, value: &CustomValue) {
        self.customs.extend(value.names.iter().cloned());
        self.text(&value.css);
    }

    fn walk(&mut self, input: &mut Parser, depth: u8) {
        if depth > limits::PARSE_NESTING {
            self.anything = true;
            return;
        }
        while let Ok(token) = input.next() {
            let token = token.clone();
            match token {
                Token::Dimension { ref unit, .. } => {
                    if let Some(unit) = Unit::from_name(unit) {
                        self.unit(unit);
                    }
                }
                Token::Ident(ref word) => {
                    self.color |= word.eq_ignore_ascii_case("currentcolor") || crate::values::color::is_system_color(word);
                }
                Token::Function(ref name) => {
                    self.color |= name.eq_ignore_ascii_case("light-dark") || name.eq_ignore_ascii_case("contrast-color");
                    self.siblings |= name.eq_ignore_ascii_case("sibling-index") || name.eq_ignore_ascii_case("sibling-count");
                    self.environment |= name.eq_ignore_ascii_case("env");
                    self.parent |= name.eq_ignore_ascii_case("inherit");
                    self.anything |= is_reference_function(name) && !has_reference_arguments(name);
                    let attribute = name.eq_ignore_ascii_case("attr");
                    let _ = input.parse_nested_block(|i| {
                        if attribute {
                            let start = i.state();
                            self.attribute(i);
                            i.reset(&start);
                        }
                        self.walk(i, depth.saturating_add(1));
                        Ok::<(), cssparser::ParseError<()>>(())
                    });
                }
                Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    let _ = input.parse_nested_block(|i| {
                        self.walk(i, depth.saturating_add(1));
                        Ok::<(), cssparser::ParseError<()>>(())
                    });
                }
                _ => {}
            }
        }
    }

    fn attribute(&mut self, input: &mut Parser) {
        let braces = input.try_parse(Parser::expect_curly_bracket_block).is_ok();
        let mut last = None;
        let mut read = |i: &mut Parser| {
            while let Ok(token) = i.next() {
                match token {
                    Token::Ident(name) => last = Some(name.to_ascii_lowercase()),
                    Token::Delim('|') | Token::Delim('*') => {}
                    _ => break,
                }
            }
            Ok::<(), cssparser::ParseError<()>>(())
        };
        let _ = if braces { input.parse_nested_block(read) } else { read(input) };
        match last {
            Some(name) => {
                self.attributes.insert(name.into());
            }
            None => self.anything = true,
        }
    }

    fn declaration(&mut self, value: &CustomDeclaration) {
        match value {
            CustomDeclaration::Value(value) => self.value(value),
            CustomDeclaration::Wide(wide) => self.parent |= matches!(wide, CssWide::Inherit | CssWide::Unset),
        }
    }
}

fn whole(input: &mut Parser) -> PResult<CustomDeclaration> {
    let start = input.position();
    while input.next().is_ok() {}
    let (text, _) = split_important(input.slice_from(start));
    declaration(text)
}

fn declaration(text: &str) -> PResult<CustomDeclaration> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(parse_custom).or_else(|_: cssparser::ParseError<()>| invalid())
}

fn side(text: &str) -> PResult<Side> {
    let text = trim_css(text);
    if text.is_empty() {
        return invalid();
    }
    let mut parser = Parser::new(text);
    let name = parser.parse_entirely(|i| {
        let name = i.expect_ident()?.clone();
        if is_custom_name(&name) { Ok(Name::new(&name)) } else { invalid() }
    });
    match name {
        Ok(name) => Ok(Side::Name(name)),
        Err(_) => declaration(text).map(Side::Value),
    }
}

fn next_side(input: &mut Parser) -> PResult<Side> {
    side(until_comparison(input))
}

fn feature(input: &mut Parser) -> PResult<StyleQuery> {
    if let Ok(query) = input.try_parse(|i| {
        let name = i.expect_ident()?.clone();
        if !is_custom_name(&name) {
            return invalid();
        }
        let name = Name::new(&name);
        if i.is_exhausted() {
            return Ok(StyleQuery::Has(name));
        }
        i.expect_colon()?;
        Ok(StyleQuery::Is(name, whole(i)?))
    }) {
        return Ok(query);
    }
    let first = next_side(input)?;
    let second = (comparison(input)?, next_side(input)?);
    if input.is_exhausted() {
        return Ok(StyleQuery::Range { first, second, third: None });
    }
    let third = (comparison(input)?, next_side(input)?);
    if !input.is_exhausted() || !same_direction(second.0, third.0) {
        return invalid();
    }
    Ok(StyleQuery::Range { first, second, third: Some(third) })
}

fn in_parens(input: &mut Parser, depth: u8) -> PResult<StyleQuery> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    input.skip_whitespace();
    let start = input.position();
    let token = input.next()?.clone();
    let parens = match token {
        Token::ParenthesisBlock => true,
        Token::Function(_) => false,
        _ => return invalid(),
    };
    let inner = input.parse_nested_block(|i| {
        if parens && let Ok(query) = i.try_parse(|i| parse_style_query(i, depth.saturating_add(1))) {
            return Ok::<_, cssparser::ParseError<()>>(Some(query));
        }
        while i.next().is_ok() {}
        Ok(None)
    })?;
    Ok(match inner {
        Some(query) => StyleQuery::Parens(Box::new(query)),
        None => StyleQuery::Unknown(trim_css(input.slice_from(start)).to_owned()),
    })
}

fn combination(input: &mut Parser, depth: u8) -> PResult<StyleQuery> {
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        let inner = in_parens(input, depth)?;
        input.expect_exhausted()?;
        return Ok(StyleQuery::Not(Box::new(inner)));
    }
    let first = in_parens(input, depth)?;
    if input.is_exhausted() {
        return Ok(first);
    }
    let word = input.expect_ident()?.clone();
    let word = match &*word {
        w if w.eq_ignore_ascii_case("and") => "and",
        w if w.eq_ignore_ascii_case("or") => "or",
        _ => return invalid(),
    };
    let mut items = vec![first, in_parens(input, depth)?];
    while !input.is_exhausted() {
        input.expect_ident_matching(word)?;
        items.push(in_parens(input, depth)?);
    }
    Ok(if word == "and" { StyleQuery::And(items) } else { StyleQuery::Or(items) })
}

pub(crate) fn parse_style_query(input: &mut Parser, depth: u8) -> PResult<StyleQuery> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    match input.try_parse(|i| combination(i, depth)) {
        Ok(query) => Ok(query),
        Err(_) => feature(input),
    }
}

impl Side {
    fn to_css(&self, dest: &mut String) {
        match self {
            Side::Name(name) => crate::values::write_ident(dest, name.as_str()),
            Side::Value(value) => value.to_css(dest),
        }
    }
}

impl StyleQuery {
    pub fn has_unknown(&self) -> bool {
        match self {
            StyleQuery::Unknown(_) => true,
            StyleQuery::Not(q) | StyleQuery::Parens(q) => q.has_unknown(),
            StyleQuery::And(items) | StyleQuery::Or(items) => items.iter().any(StyleQuery::has_unknown),
            StyleQuery::Is(..) | StyleQuery::Has(_) | StyleQuery::Range { .. } => false,
        }
    }

    pub(crate) fn depth(&self) -> u8 {
        match self {
            StyleQuery::Not(q) | StyleQuery::Parens(q) => q.depth().saturating_add(1),
            StyleQuery::And(items) | StyleQuery::Or(items) => items.iter().map(StyleQuery::depth).max().unwrap_or(0).saturating_add(1),
            StyleQuery::Unknown(_) | StyleQuery::Is(..) | StyleQuery::Has(_) | StyleQuery::Range { .. } => 0,
        }
    }

    pub(crate) fn needs(&self, needs: &mut Needs) {
        match self {
            StyleQuery::Unknown(_) => {}
            StyleQuery::Not(q) | StyleQuery::Parens(q) => q.needs(needs),
            StyleQuery::And(items) | StyleQuery::Or(items) => items.iter().for_each(|q| q.needs(needs)),
            StyleQuery::Has(name) => {
                needs.customs.insert(name.clone());
            }
            StyleQuery::Is(name, value) => {
                needs.customs.insert(name.clone());
                needs.declaration(value);
            }
            StyleQuery::Range { first, second, third } => {
                for side in [Some(first), Some(&second.1), third.as_ref().map(|t| &t.1)].into_iter().flatten() {
                    match side {
                        Side::Name(name) => {
                            needs.customs.insert(name.clone());
                        }
                        Side::Value(value) => needs.declaration(value),
                    }
                }
            }
        }
    }

    pub fn to_css(&self, dest: &mut String) {
        match self {
            StyleQuery::Unknown(text) => dest.push_str(text),
            StyleQuery::Parens(q) => {
                dest.push('(');
                q.to_css(dest);
                dest.push(')');
            }
            StyleQuery::Not(q) => {
                dest.push_str("not ");
                q.to_css(dest);
            }
            StyleQuery::And(items) | StyleQuery::Or(items) => {
                let joiner = if matches!(self, StyleQuery::And(_)) { " and " } else { " or " };
                for (i, q) in items.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(joiner);
                    }
                    q.to_css(dest);
                }
            }
            StyleQuery::Has(name) => crate::values::write_ident(dest, name.as_str()),
            StyleQuery::Is(name, value) => {
                crate::values::write_ident(dest, name.as_str());
                dest.push_str(": ");
                value.to_css(dest);
            }
            StyleQuery::Range { first, second, third } => {
                first.to_css(dest);
                for (cmp, side) in std::iter::once(second).chain(third) {
                    dest.push(' ');
                    dest.push_str(cmp.text());
                    dest.push(' ');
                    side.to_css(dest);
                }
            }
        }
    }
}
