use std::sync::Arc;

use cssparser::{Parser, Token};

use super::media::{Condition, parse_container_condition};
use crate::values::{PResult, invalid};

#[derive(Debug)]
pub(crate) struct ContainerCondition {
    pub name: Option<Box<str>>,
    pub query: Option<Condition>,
}

#[derive(Debug)]
pub(crate) struct ContainerRule {
    pub conditions: Vec<ContainerCondition>,
    pub text: Box<str>,
}

#[derive(Debug)]
pub(crate) struct ContainerChain {
    pub rule: Arc<ContainerRule>,
    pub outer: Option<Arc<ContainerChain>>,
}

const NOT_NAMES: &[&str] = &["none", "and", "or", "not", "initial", "inherit", "unset", "revert", "revert-layer", "default"];

fn parse_one(input: &mut Parser) -> PResult<ContainerCondition> {
    let name = input
        .try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            let lower = ident.to_ascii_lowercase();
            if NOT_NAMES.contains(&lower.as_str()) {
                return invalid();
            }
            Ok(Box::from(ident.as_ref()))
        })
        .ok();
    if input.is_exhausted() {
        return if name.is_some() { Ok(ContainerCondition { name, query: None }) } else { invalid() };
    }
    let query = parse_container_condition(input)?;
    input.expect_exhausted()?;
    Ok(ContainerCondition { name, query: Some(query) })
}

impl ContainerCondition {
    fn to_css(&self, dest: &mut String) {
        if let Some(name) = &self.name {
            crate::values::write_ident(dest, name);
        }
        if let Some(query) = &self.query {
            if self.name.is_some() {
                dest.push(' ');
            }
            query.to_css(dest);
        }
    }
}

pub(crate) fn parse_prelude(input: &mut Parser) -> PResult<ContainerRule> {
    let mut conditions = Vec::new();
    loop {
        if conditions.len() >= crate::limits::PARSE_NESTING as usize {
            return invalid();
        }
        conditions.push(input.parse_until_before(cssparser::Delimiter::Comma, parse_one)?);
        match input.next() {
            Ok(Token::Comma) => continue,
            Ok(_) => return invalid(),
            Err(_) => break,
        }
    }
    let mut text = String::new();
    for (i, c) in conditions.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        c.to_css(&mut text);
    }
    Ok(ContainerRule { conditions, text: text.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> Option<String> {
        let mut parser = Parser::new(text);
        parser.parse_entirely(parse_prelude).ok().map(|r| r.text.to_string())
    }

    #[test]
    fn preludes() {
        assert_eq!(written("(width > 100px)").as_deref(), Some("(width > 100px)"));
        assert_eq!(written("card (min-inline-size: 30em)").as_deref(), Some("card (min-inline-size: 30em)"));
        assert_eq!(written("card").as_deref(), Some("card"));
        assert_eq!(written("a (width > 1px), (height < 2px)").as_deref(), Some("a (width > 1px), (height < 2px)"));
        assert_eq!(written("not (width > 1px)").as_deref(), Some("not (width > 1px)"));
        assert_eq!(written("style(--x: 1)").as_deref(), Some("style(--x: 1)"));
        assert_eq!(written("none (width > 1px)"), None);
        assert_eq!(written(""), None);
        assert_eq!(written("(width > 1px) (height > 1px)"), None);
    }
}
