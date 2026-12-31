use std::sync::Arc;

use cssparser::{AtRuleParser, CowRcStr, DeclarationParser, Parser, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, Token};

use crate::hash::FastSet;
use crate::limits;
use crate::properties::custom::{CustomDeclaration, CustomValue, Name, is_custom_name, parse_custom, trim_css};
use crate::properties::registry::{Registration, Syntax};
use crate::properties::substitute::split_condition;
use crate::selectors::Namespaces;
use crate::values::{PResult, invalid, write_ident};

const RESULT: &str = "result";

#[derive(Debug, PartialEq)]
pub(crate) struct Parameter {
    pub name: Name,
    pub kind: Option<Arc<Registration>>,
    pub default: Option<CustomDeclaration>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Signature {
    pub name: Name,
    pub parameters: Vec<Parameter>,
    pub returns: Option<Arc<Registration>>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct FunctionDeclarations(Vec<(Name, CustomDeclaration)>);

fn kind_of(syntax: Syntax) -> Option<Arc<Registration>> {
    (!syntax.is_universal()).then(|| Arc::new(Registration::typed(syntax)))
}

fn value_type(input: &mut Parser) -> PResult<Option<Arc<Registration>>> {
    let in_function = |i: &mut Parser| -> PResult<Syntax> {
        i.expect_function_matching("type")?;
        i.parse_nested_block(|i| {
            let start = i.position();
            while i.next_including_whitespace_and_comments().is_ok() {}
            Syntax::parse(i.slice_from(start)).ok_or_else(|| cssparser::ParseError::<()>::custom(()))
        })
    };
    if let Ok(syntax) = input.try_parse(in_function) {
        input.expect_exhausted()?;
        return Ok(kind_of(syntax));
    }
    let mut text = String::new();
    loop {
        let start = input.position();
        match input.next_including_whitespace_and_comments() {
            Ok(Token::Comment(_)) => {}
            Ok(_) => text.push_str(input.slice_from(start)),
            Err(_) => break,
        }
    }
    match Syntax::parse(&text) {
        Some(syntax) if syntax.is_one_component() => Ok(kind_of(syntax)),
        _ => invalid(),
    }
}

fn parameter(input: &mut Parser) -> PResult<Parameter> {
    let start = input.position();
    let (head, defaulted) = match split_condition(input) {
        Some(head) => (head, true),
        None => (input.slice_from(start), false),
    };
    let mut parser = Parser::new(head);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let name = parser.expect_ident()?.clone();
    if !is_custom_name(&name) {
        return invalid();
    }
    let kind = if parser.is_exhausted() { None } else { value_type(&mut parser)? };
    let default = if defaulted { Some(parse_custom(input)?) } else { None };
    let fits = match (&default, &kind) {
        (Some(CustomDeclaration::Value(value)), Some(kind)) => value.references || kind.syntax.matches(&value.css),
        (Some(CustomDeclaration::Wide(_)), Some(_)) => false,
        _ => true,
    };
    if fits { Ok(Parameter { name: Name::new(&name), kind, default }) } else { invalid() }
}

pub(crate) fn parse_signature(input: &mut Parser) -> PResult<Signature> {
    let name = input.expect_function()?.clone();
    if !is_custom_name(&name) {
        return invalid();
    }
    let parameters = input.parse_nested_block(|i| if i.is_exhausted() { Ok(Vec::new()) } else { i.parse_comma_separated(parameter) })?;
    if parameters.len() > limits::FUNCTION_PARAMETERS {
        return invalid();
    }
    let returns = if input.is_exhausted() {
        None
    } else {
        input.expect_ident_matching("returns")?;
        input.skip_whitespace();
        value_type(input)?
    };
    Ok(Signature { name: Name::new(&name), parameters, returns })
}

impl Signature {
    pub fn css_text(&self) -> String {
        let mut out = String::from("@function ");
        write_ident(&mut out, self.name.as_str());
        out.push('(');
        for (i, parameter) in self.parameters.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            write_ident(&mut out, parameter.name.as_str());
            if let Some(kind) = &parameter.kind {
                out.push(' ');
                write_type(&mut out, kind);
            }
            if let Some(default) = &parameter.default {
                out.push_str(": ");
                default.to_css(&mut out);
            }
        }
        out.push(')');
        if let Some(kind) = &self.returns {
            out.push_str(" returns ");
            write_type(&mut out, kind);
        }
        out
    }
}

fn write_type(out: &mut String, kind: &Registration) {
    if kind.syntax.is_one_component() {
        out.push_str(&kind.syntax_text);
    } else {
        out.push_str("type(");
        out.push_str(&kind.syntax_text);
        out.push(')');
    }
}

pub(crate) fn type_text(kind: Option<&Arc<Registration>>) -> String {
    kind.map_or_else(|| "*".to_owned(), |kind| kind.syntax_text.to_string())
}

fn declared_name(name: &str) -> Option<Name> {
    if is_custom_name(name) { Some(Name::new(name)) } else { name.eq_ignore_ascii_case(RESULT).then(|| Name::new(RESULT)) }
}

impl FunctionDeclarations {
    pub fn is_result(name: &Name) -> bool {
        name.as_str() == RESULT
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Name, CustomDeclaration)> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn parse_one(&mut self, name: &str, input: &mut Parser, namespaces: &Arc<Namespaces>) -> PResult<()> {
        let Some(name) = declared_name(name) else { return invalid() };
        let declaration = match parse_custom(input)? {
            CustomDeclaration::Value(value) if super::mentions_attr(&value.css) && !namespaces.prefixes.is_empty() => {
                CustomDeclaration::Value(Arc::new(CustomValue { namespaces: Some(namespaces.clone()), ..(*value).clone() }))
            }
            other => other,
        };
        if self.0.len() >= limits::FUNCTION_DECLARATIONS {
            return invalid();
        }
        self.0.push((name, declaration));
        Ok(())
    }

    pub fn without_repeats(mut self) -> FunctionDeclarations {
        let mut seen = FastSet::default();
        self.0.reverse();
        self.0.retain(|(name, _)| seen.insert(name.clone()));
        self.0.reverse();
        self
    }

    fn position(&self, name: &str) -> Option<usize> {
        let name = declared_name(name)?;
        self.0.iter().position(|(n, _)| *n == name)
    }

    pub fn get(&self, name: &str) -> Option<String> {
        let (_, declaration) = self.0.get(self.position(name)?)?;
        let mut out = String::new();
        declaration.to_css(&mut out);
        Some(out)
    }

    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|(name, _)| name.as_str().to_owned()).collect()
    }

    pub fn set(&mut self, name: &str, value: &str, namespaces: &Arc<Namespaces>) -> bool {
        let mut parser = Parser::new(trim_css(value));
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let mut one = FunctionDeclarations::default();
        if one.parse_one(name, &mut parser, namespaces).is_err() {
            return false;
        }
        let Some(new) = one.0.pop() else { return false };
        let declared = self.0.len();
        match self.position(name).and_then(|i| self.0.get_mut(i)) {
            Some(slot) if *slot == new => false,
            Some(slot) => {
                *slot = new;
                true
            }
            None if declared >= limits::FUNCTION_DECLARATIONS => false,
            None => {
                self.0.push(new);
                true
            }
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.position(name).map(|i| self.0.remove(i)).is_some()
    }

    pub fn css_text(&self) -> String {
        let mut out = String::new();
        for (name, declaration) in &self.0 {
            if !out.is_empty() {
                out.push(' ');
            }
            write_ident(&mut out, name.as_str());
            out.push_str(": ");
            declaration.to_css(&mut out);
            out.push(';');
        }
        out
    }
}

struct DeclarationsOnly<'a> {
    namespaces: &'a Arc<Namespaces>,
    out: FunctionDeclarations,
}

impl<'i> DeclarationParser<'i> for DeclarationsOnly<'_> {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        self.out.parse_one(&name, input, self.namespaces)
    }
}

impl<'i> AtRuleParser<'i> for DeclarationsOnly<'_> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for DeclarationsOnly<'_> {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for DeclarationsOnly<'_> {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(crate) fn parse_declarations(text: &str, namespaces: &Arc<Namespaces>) -> FunctionDeclarations {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut only = DeclarationsOnly { namespaces, out: FunctionDeclarations::default() };
    RuleBodyParser::new(&mut parser, &mut only).for_each(drop);
    only.out.without_repeats()
}
