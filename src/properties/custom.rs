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
    pub(crate) tainted: bool,
    pub(crate) namespaces: Option<Arc<crate::selectors::Namespaces>>,
    pub(crate) names: Arc<[Name]>,
    pub(crate) plan: Option<Arc<super::substitute::Plan>>,
}

impl CustomValue {
    pub(crate) fn new(css: Arc<str>, references: bool) -> CustomValue {
        let names = if references { super::substitute::references(&css).into() } else { Arc::from([]) };
        let plan = if references { super::substitute::plan(&css).map(Arc::new) } else { None };
        CustomValue { css, references, tainted: false, namespaces: None, names, plan }
    }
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
    pub random: bool,
}

pub fn is_custom_name(name: &str) -> bool {
    name.len() > 2 && name.starts_with("--")
}

pub fn is_reference_function(name: &str) -> bool {
    has_reference_arguments(name)
        || name.eq_ignore_ascii_case("if")
        || name.eq_ignore_ascii_case("random-item")
        || name.eq_ignore_ascii_case("ident")
        || name.starts_with("--")
}

pub fn has_reference_arguments(name: &str) -> bool {
    ["var", "env", "attr", "inherit"].iter().any(|f| name.eq_ignore_ascii_case(f))
}

pub fn scan(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    scan_value(input, depth, out, Level::DeclarationValue)
}

pub fn scan_property_value(input: &mut Parser, out: &mut Scan) -> PResult<()> {
    scan_value(input, 0, out, Level::SoleBlock)
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Nested,
    DeclarationValue,
    SoleBlock,
}

#[derive(Default)]
struct Shape {
    curly: usize,
    other: usize,
    empty_curly: bool,
}

fn scan_value(input: &mut Parser, depth: u8, out: &mut Scan, level: Level) -> PResult<()> {
    let shape = scan_tokens(input, depth, out, level != Level::Nested)?;
    if level == Level::SoleBlock && shape.curly > 0 && (shape.other > 0 || shape.curly > 1) {
        return invalid();
    }
    Ok(())
}

fn scan_tokens(input: &mut Parser, depth: u8, out: &mut Scan, top: bool) -> PResult<Shape> {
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
            Token::Semicolon | Token::Delim('!') if top => return invalid(),
            Token::Function(ref name) => {
                shape.other += 1;
                if has_reference_arguments(name) {
                    out.references = true;
                    let inherit = name.eq_ignore_ascii_case("inherit");
                    input.parse_nested_block(|i| scan_reference(i, depth.saturating_add(1), out, inherit))?;
                } else if name.starts_with("--") {
                    out.references = true;
                    input.parse_nested_block(|i| scan_dashed_arguments(i, depth.saturating_add(1), out))?;
                } else if name.eq_ignore_ascii_case("ident") {
                    out.references = true;
                    input.parse_nested_block(|i| scan_ident_arguments(i, depth.saturating_add(1), out))?;
                } else if name.eq_ignore_ascii_case("random-item") {
                    out.references = true;
                    input.parse_nested_block(|i| scan_random_item(i, depth.saturating_add(1), out))?;
                } else if name.eq_ignore_ascii_case("if") {
                    out.references = true;
                    input.parse_nested_block(|i| scan_branches(i, depth.saturating_add(1), out))?;
                } else if is_reference_function(name) {
                    out.references = true;
                    input.parse_nested_block(|i| scan_value(i, depth.saturating_add(1), out, Level::Nested))?;
                } else {
                    if name.eq_ignore_ascii_case("random") {
                        out.random = true;
                    }
                    input.parse_nested_block(|i| scan_value(i, depth.saturating_add(1), out, Level::Nested))?;
                }
            }
            Token::CurlyBracketBlock => {
                shape.curly += 1;
                let inner = input.parse_nested_block(|i| scan_tokens(i, depth.saturating_add(1), out, false))?;
                if inner.curly == 0 && inner.other == 0 {
                    shape.empty_curly = true;
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock => {
                shape.other += 1;
                input.parse_nested_block(|i| scan_value(i, depth.saturating_add(1), out, Level::Nested))?;
            }
            _ => shape.other += 1,
        }
    }
    Ok(shape)
}

fn scan_ident_arguments(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    let start = input.state();
    let mut any = false;
    while let Ok(token) = input.next() {
        match token {
            Token::Comma | Token::Semicolon | Token::Delim('!') | Token::CurlyBracketBlock => return invalid(),
            _ => any = true,
        }
    }
    if !any {
        return invalid();
    }
    input.reset(&start);
    scan_value(input, depth, out, Level::Nested)
}

fn scan_random_item(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    let mut index = 0;
    loop {
        let shape = input.parse_until_before(cssparser::Delimiter::Comma, |i| {
            let start = i.state();
            while let Ok(t) = i.next() {
                if matches!(t, Token::Delim('!') | Token::Semicolon) {
                    return invalid();
                }
            }
            i.reset(&start);
            scan_tokens(i, depth, out, true)
        })?;
        let empty = shape.curly == 0 && shape.other == 0;
        if (index == 0 && empty) || (shape.curly > 0 && (shape.other > 0 || shape.curly > 1)) {
            return invalid();
        }
        index += 1;
        if input.is_exhausted() {
            return if index >= 2 { Ok(()) } else { invalid() };
        }
        input.expect_comma()?;
    }
}

fn scan_branches(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    loop {
        let Some(condition) = super::substitute::split_condition(input) else { return invalid() };
        let mut parser = Parser::new(condition);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        if parser.is_exhausted() {
            return invalid();
        }
        parser.parse_entirely(|i| scan_value(i, depth, out, Level::DeclarationValue))?;
        input.parse_until_before(cssparser::Delimiter::Semicolon, |i| scan_value(i, depth, out, Level::DeclarationValue))?;
        if input.is_exhausted() {
            return Ok(());
        }
        input.expect_semicolon()?;
        if input.is_exhausted() {
            return Ok(());
        }
    }
}

fn scan_dashed_arguments(input: &mut Parser, depth: u8, out: &mut Scan) -> PResult<()> {
    if input.is_exhausted() {
        return Ok(());
    }
    loop {
        let shape = input.parse_until_before(cssparser::Delimiter::Comma, |i| {
            let start = i.state();
            let mut first = true;
            while let Ok(t) = i.next() {
                let t = t.clone();
                match t {
                    Token::Delim('!') | Token::Semicolon => return invalid(),
                    Token::CurlyBracketBlock => i.parse_nested_block(|inner| {
                        let mut any = false;
                        while let Ok(t) = inner.next() {
                            any = true;
                            if matches!(t, Token::Delim('!') | Token::Semicolon) {
                                return invalid();
                            }
                        }
                        if any { Ok(()) } else { invalid() }
                    })?,
                    Token::Ident(ref name) if first && name.starts_with("--") && i.try_parse(|i| i.expect_colon()).is_ok() && i.is_exhausted() => {
                        return invalid();
                    }
                    _ => {}
                }
                first = false;
            }
            i.reset(&start);
            scan_tokens(i, depth, out, true)
        })?;
        if (shape.curly == 0 && shape.other == 0) || (shape.curly > 0 && (shape.other > 0 || shape.curly > 1)) {
            return invalid();
        }
        if input.is_exhausted() {
            return Ok(());
        }
        input.expect_comma()?;
    }
}

fn scan_reference(input: &mut Parser, depth: u8, out: &mut Scan, inherit: bool) -> PResult<()> {
    if inherit {
        let state = input.state();
        let ok = input.parse_until_before(cssparser::Delimiter::Comma, |i| {
            let name = i.expect_ident()?.clone();
            i.expect_exhausted()?;
            if is_custom_name(&name) { Ok(()) } else { invalid() }
        });
        ok?;
        input.reset(&state);
    }
    let first = input.parse_until_before(cssparser::Delimiter::Comma, |i| scan_tokens(i, depth, out, false))?;
    let sole_block = first.curly == 1 && first.other == 0;
    if (first.curly > 0 && !sole_block) || (first.curly == 0 && first.other == 0) || (sole_block && first.empty_curly) {
        return invalid();
    }
    if input.is_exhausted() {
        return Ok(());
    }
    input.expect_comma()?;
    scan_value(input, depth, out, Level::SoleBlock)
}

fn css_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

pub fn trim_css(text: &str) -> &str {
    text.trim_matches(css_space)
}

pub(crate) fn trim_css_start(text: &str) -> &str {
    text.trim_start_matches(css_space)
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
    let Some(closed) = crate::text::close_open_blocks(trim_css(input.slice_from(start))) else { return invalid() };
    let css: Arc<str> = Arc::from(closed);
    Ok(CustomDeclaration::Value(Arc::new(CustomValue::new(css, found.references))))
}
