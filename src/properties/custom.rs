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
    pub css: String,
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
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    loop {
        let token = match input.next_including_whitespace_and_comments() {
            Ok(t) => t.clone(),
            Err(_) => return Ok(()),
        };
        match token {
            Token::BadUrl(_) | Token::BadString(_) | Token::CloseParenthesis | Token::CloseSquareBracket | Token::CloseCurlyBracket => {
                return invalid();
            }
            Token::Function(ref name) => {
                if is_reference_function(name) {
                    out.references = true;
                }
                input.parse_nested_block(|i| scan(i, depth.saturating_add(1), out))?;
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                input.parse_nested_block(|i| scan(i, depth.saturating_add(1), out))?;
            }
            _ => {}
        }
    }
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
    let css = trim_css(input.slice_from(start)).to_owned();
    Ok(CustomDeclaration::Value(Arc::new(CustomValue { css, references: found.references })))
}
