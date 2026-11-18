use std::sync::Arc;

use cssparser::{Parser, Token};

use super::CssWide;
use crate::limits;
use crate::values::{PResult, invalid};

#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Name(Arc<str>);

impl Name {
    pub fn new(text: &str) -> Name {
        Name(Arc::from(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct CustomValue {
    pub css: Arc<str>,
    pub references: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum CustomDeclaration {
    Value(Arc<CustomValue>),
    Wide(CssWide),
}

impl CustomDeclaration {
    pub fn to_css(&self, dest: &mut String) {
        match self {
            CustomDeclaration::Value(v) => dest.push_str(&v.css),
            CustomDeclaration::Wide(w) => dest.push_str(w.name()),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Scan {
    pub references: bool,
}

pub fn is_reference_function(name: &str) -> bool {
    name.eq_ignore_ascii_case("var") || name.eq_ignore_ascii_case("env") || name.eq_ignore_ascii_case("attr")
}

pub fn scan(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    scan_value(input, depth, out, false)
}

pub fn scan_property_value(input: &mut Parser, out: &mut Scan) -> PResult<()> {
    scan_value(input, 0, out, true)
}

#[derive(Default)]
struct Shape {
    curly: usize,
    other: usize,
    empty_curly: bool,
}

fn scan_value(input: &mut Parser, depth: u8, out: &mut Scan, sole_block: bool) -> PResult<()> {
    let shape = scan_tokens(input, depth, out)?;
    if sole_block && shape.curly > 0 && (shape.other > 0 || shape.curly > 1) {
        return invalid();
    }
    Ok(())
}

fn scan_tokens(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<Shape> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    let mut shape = Shape::default();
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let token = token.clone();
        match token {
            Token::WhiteSpace(_) | Token::Comment(_) => continue,
            Token::BadUrl(_) | Token::BadString(_) | Token::CloseParenthesis | Token::CloseSquareBracket | Token::CloseCurlyBracket => {
                return invalid();
            }
            Token::Function(ref name) => {
                shape.other += 1;
                if is_reference_function(name) {
                    out.references = true;
                    input.parse_nested_block(|i| scan_reference(i, depth.saturating_add(1), out))?;
                } else {
                    input.parse_nested_block(|i| scan_value(i, depth.saturating_add(1), out, false))?;
                }
            }
            Token::CurlyBracketBlock => {
                shape.curly += 1;
                let inner = input.parse_nested_block(|i| scan_tokens(i, depth.saturating_add(1), out))?;
                if inner.curly == 0 && inner.other == 0 {
                    shape.empty_curly = true;
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock => {
                shape.other += 1;
                input.parse_nested_block(|i| scan_value(i, depth.saturating_add(1), out, false))?;
            }
            _ => shape.other += 1,
        }
    }
    Ok(shape)
}

fn scan_reference(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    let first = input.parse_until_before(cssparser::Delimiter::Comma, |i| scan_tokens(i, depth, out))?;
    let sole_block = first.curly == 1 && first.other == 0;
    if (first.curly > 0 && !sole_block) || (first.curly == 0 && first.other == 0) || (sole_block && first.empty_curly) {
        return invalid();
    }
    if input.is_exhausted() {
        return Ok(());
    }
    input.expect_comma()?;
    scan_value(input, depth, out, true)
}

pub fn trim_css(text: &str) -> &str {
    text.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
}

pub fn parse_custom(input: &mut Parser) -> PResult<CustomDeclaration> {
    let start = input.position();
    let state = input.state();
    if let Ok(ident) = input.try_parse(|i| {
        let ident = i.expect_ident()?.clone();
        i.expect_exhausted()?;
        Ok::<_, cssparser::ParseError<()>>(ident)
    }) && let Some(w) = CssWide::from_ident(&ident)
    {
        return Ok(CustomDeclaration::Wide(w));
    }
    input.reset(&state);
    let mut found = Scan::default();
    scan(input, 0, &mut found)?;
    let css: Arc<str> = Arc::from(trim_css(input.slice_from(start)));
    Ok(CustomDeclaration::Value(Arc::new(CustomValue { css, references: found.references })))
}
