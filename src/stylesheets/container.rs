use std::sync::Arc;

use cssparser::{Parser, Token};

use super::media::{Condition, parse_container_condition};
use super::style_query::Needs;
use crate::values::{PResult, invalid};

#[derive(Debug)]
pub(crate) struct ContainerCondition {
    pub name: Option<Box<str>>,
    pub query: Option<Condition>,
    pub features: Vec<&'static str>,
    pub scroll_state: bool,
    pub unknown: bool,
    pub counts_siblings: bool,
}

#[derive(Debug)]
pub(crate) struct ContainerRule {
    pub conditions: Vec<ContainerCondition>,
    pub text: Box<str>,
    pub needs: Needs,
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
        return if name.is_some() { Ok(ContainerCondition::new(name, None)) } else { invalid() };
    }
    let query = parse_container_condition(input)?;
    input.expect_exhausted()?;
    Ok(ContainerCondition::new(name, Some(query)))
}

impl ContainerCondition {
    fn new(name: Option<Box<str>>, query: Option<Condition>) -> ContainerCondition {
        let (mut features, mut needs, mut unknown) = (Vec::new(), Needs::default(), false);
        if let Some(query) = &query {
            query.feature_names(&mut features);
            query.needs(&mut needs);
            unknown = query.has_unknown();
        }
        let scroll_state = query.as_ref().is_some_and(Condition::asks_scroll_state);
        let counts_siblings = !features.is_empty() || needs.siblings;
        ContainerCondition { name, query, features, scroll_state, unknown, counts_siblings }
    }

    pub fn parts(&self) -> (String, String) {
        let mut query = String::new();
        if let Some(q) = &self.query {
            q.to_css(&mut query);
        }
        (self.name.as_deref().unwrap_or_default().to_owned(), query)
    }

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
    let mut needs = Needs::default();
    for query in conditions.iter().filter_map(|c| c.query.as_ref()) {
        query.needs(&mut needs);
    }
    Ok(ContainerRule { conditions, text: text.into(), needs })
}

pub fn container_conditions(prelude: &str) -> Option<(String, Vec<(String, String)>)> {
    let mut parser = Parser::new(prelude);
    parser.set_nested_block_limit(crate::limits::PARSE_NESTING);
    let rule = parser.parse_entirely(parse_prelude).ok()?;
    Some((rule.text.to_string(), rule.conditions.iter().map(ContainerCondition::parts).collect()))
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
        assert_eq!(written("STYLE(  --x:1  2 !important )").as_deref(), Some("style(--x: 1  2)"));
        assert_eq!(written("style(--x:)").as_deref(), Some("style(--x: )"));
        assert_eq!(written("style( ( --X ) OR (y: z ) )").as_deref(), Some("style((--X) or (y: z ))"));
        assert_eq!(written("style(not ((--x: 1) and ((--y))))").as_deref(), Some("style(not ((--x: 1) and ((--y))))"));
        assert_eq!(written("style(1px<--x  <= 3em)").as_deref(), Some("style(1px < --x <= 3em)"));
        assert_eq!(written("style(--x: 1;)").as_deref(), Some("style(--x: 1;)"));
        assert_eq!(written("Style(1px < --x > 3em)").as_deref(), Some("Style(1px < --x > 3em)"));
        assert_eq!(written("(width > var(--x)) and style(--y)").as_deref(), Some("(width > var(--x)) and style(--y)"));
        for (text, expected) in [
            ("scroll-state(scrolled: top)", "scroll-state(scrolled: top)"),
            ("scroll-STate(scrolled:    )", "scroll-STate(scrolled:    )"),
            ("SCROLL-state( stuck )", "scroll-state(stuck)"),
            ("scroll-state((snapped: X) or (stuck: bottom))", "scroll-state((snapped: x) or (stuck: bottom))"),
            ("scroll-state((stuck: top))", "scroll-state((stuck: top))"),
            ("scroll-state(not (stuck: top))", "scroll-state(not (stuck: top))"),
            ("(scroll-state(stuck: top)) and (width > 1px)", "scroll-state(stuck: top) and (width > 1px)"),
        ] {
            assert_eq!(written(text).as_deref(), Some(expected), "{text}");
        }
        let known = |text: &str| Parser::new(text).parse_entirely(parse_prelude).is_ok_and(|rule| rule.conditions.iter().all(|c| !c.unknown && c.scroll_state));
        for text in ["scroll-state(scrollable: inline-start)", "scroll-state(snapped: both)", "scroll-state(not ((stuck: top) and (scrolled: y)))"] {
            assert!(known(text), "{text}");
        }
        for text in [
            "scroll-state(stuck: x)",
            "scroll-state(snapped: top)",
            "scroll-state(style(stuck: top))",
            "style(scroll-state(stuck))",
            "scroll-state(--a)",
            "scroll-state(width > 1px)",
            "(stuck: top)",
        ] {
            assert!(!known(text), "{text}");
        }
        assert_eq!(written("none (width > 1px)"), None);
        let named = |name: &str, query: &str| (name.to_owned(), query.to_owned());
        assert_eq!(
            container_conditions(" a (  width>1px ),b , style(--x)"),
            Some(("a (width > 1px), b, style(--x)".to_owned(), vec![named("a", "(width > 1px)"), named("b", ""), named("", "style(--x)")]))
        );
        assert_eq!(container_conditions("and"), None);
        assert_eq!(written(""), None);
        assert_eq!(written("(width > 1px) (height > 1px)"), None);
    }
}
