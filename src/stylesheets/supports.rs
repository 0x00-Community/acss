use cssparser::{Parser, Token};

use crate::limits;
use crate::properties::block::parse_property_value;
use crate::properties::{ParseMode, PropertyId};
use crate::values::{PResult, invalid};

pub type SelectorCheck<'a> = &'a mut dyn FnMut(&str) -> bool;

pub const SUPPORTED_AT_RULES: &[&str] = &["media", "supports", "layer", "namespace", "import", "scope", "property", "keyframes", "-webkit-keyframes"];

pub const NAMED_FEATURES: &[&str] = &["anchor-position-follows-transforms", "single-axis-scroll-container"];

pub fn declaration_supported(name: &str, value: &str, mode: ParseMode) -> bool {
    let Some(id) = PropertyId::parse(name) else { return false };
    let mode = mode.for_name(name);
    let mut parser = Parser::new(value);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser
        .parse_entirely(|p| {
            let decls = p.parse_until_before(cssparser::Delimiter::Bang, |i| parse_property_value(&id, i, mode))?;
            let _ = p.try_parse(cssparser::parse_important);
            Ok::<_, cssparser::ParseError<()>>(decls)
        })
        .is_ok()
}

fn in_parens(input: &mut Parser, depth: u8, selector: SelectorCheck, mode: ParseMode) -> PResult<bool> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    let token = input.next()?.clone();
    match token {
        Token::ParenthesisBlock => input.parse_nested_block(|i| {
            if let Ok(v) = i.try_parse(|i| {
                let v = condition(i, depth + 1, &mut *selector, mode)?;
                i.expect_exhausted()?;
                Ok::<_, cssparser::ParseError<()>>(v)
            }) {
                return Ok(v);
            }
            if let Ok(name) = i.try_parse(|i| {
                let name = i.expect_ident()?.clone();
                i.expect_colon()?;
                Ok::<_, cssparser::ParseError<()>>(name)
            }) {
                let value_start = i.position();
                while i.next_including_whitespace_and_comments().is_ok() {}
                let value = i.slice_from(value_start);
                return Ok(declaration_supported(&name, value, mode));
            }
            while i.next().is_ok() {}
            Ok(false)
        }),
        Token::Function(ref name) if name.eq_ignore_ascii_case("at-rule") => input.parse_nested_block(|i| {
            let supported = match i.next()? {
                Token::AtKeyword(rule) => SUPPORTED_AT_RULES.iter().any(|r| rule.eq_ignore_ascii_case(r)),
                _ => return invalid(),
            };
            i.expect_exhausted()?;
            Ok(supported)
        }),
        Token::Function(ref name) => {
            let lower = name.to_ascii_lowercase();
            input.parse_nested_block(|i| {
                let start = i.position();
                while i.next_including_whitespace_and_comments().is_ok() {}
                let text = crate::properties::custom::trim_css(i.slice_from(start)).to_owned();
                Ok(match lower.as_str() {
                    "selector" => selector(&text),
                    "named-feature" => NAMED_FEATURES.iter().any(|feature| text.eq_ignore_ascii_case(feature)),
                    _ => false,
                })
            })
        }
        _ => invalid(),
    }
}

pub fn condition(input: &mut Parser, depth: u8, selector: SelectorCheck, mode: ParseMode) -> PResult<bool> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
        return Ok(!in_parens(input, depth + 1, selector, mode)?);
    }
    let mut value = in_parens(input, depth + 1, &mut *selector, mode)?;
    let mut joiner: Option<bool> = None;
    loop {
        let state = input.state();
        let is_and = match input.next() {
            Ok(Token::Ident(w)) if w.eq_ignore_ascii_case("and") => true,
            Ok(Token::Ident(w)) if w.eq_ignore_ascii_case("or") => false,
            _ => {
                input.reset(&state);
                break;
            }
        };
        if joiner.is_some_and(|j| j != is_and) {
            return invalid();
        }
        joiner = Some(is_and);
        let next = in_parens(input, depth + 1, &mut *selector, mode)?;
        value = if is_and { value && next } else { value || next };
    }
    Ok(value)
}

pub fn parse_condition_text(text: &str, selector: SelectorCheck) -> Option<bool> {
    let mut parser = Parser::new(text);
    parser.parse_entirely(|p| condition(p, 0, selector, ParseMode::Author)).ok()
}

pub fn function_holds(text: &str, mode: ParseMode, selector: SelectorCheck) -> bool {
    if let Some(enabled) = parse_condition_text(text, selector) {
        return enabled;
    }
    let mut parser = Parser::new(text);
    parser
        .parse_entirely(|p| {
            let name = p.expect_ident()?.clone();
            p.expect_colon()?;
            let start = p.position();
            while p.next_including_whitespace_and_comments().is_ok() {}
            Ok::<_, cssparser::ParseError<()>>(declaration_supported(&name, p.slice_from(start), mode))
        })
        .unwrap_or(false)
}

pub(crate) fn supports_plain_selector(text: &str) -> bool {
    crate::selectors::supports_selector(&mut crate::atom::Atoms::default(), None, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str) -> Option<bool> {
        parse_condition_text(text, &mut |s| s == "a > b")
    }

    #[test]
    fn conditions() {
        assert_eq!(check("(color: red)"), Some(true));
        assert_eq!(check("(color: bogus)"), Some(false));
        assert_eq!(check("(bogus-prop: 1)"), Some(false));
        assert_eq!(check("not (color: bogus)"), Some(true));
        assert_eq!(check("(color: red) and (opacity: 0.5)"), Some(true));
        assert_eq!(check("(color: red) and (opacity: x)"), Some(false));
        assert_eq!(check("(color: x) or (opacity: 1)"), Some(true));
        assert_eq!(check("(color: red) and (opacity: 1) or (width: 1px)"), None);
        assert_eq!(check("selector(a > b)"), Some(true));
        assert_eq!(check("selector(a + b)"), Some(false));
        assert_eq!(check("((color: red))"), Some(true));
        assert_eq!(check("(color: red !important)"), Some(true));
        assert_eq!(check("(--x: anything)"), Some(true));
        assert_eq!(check("font-tech(color-COLRv1)"), Some(false));
        assert_eq!(check("at-rule(@supports) and at-rule( @media )"), Some(true));
        assert_eq!(check("at-rule(@support\\73)"), Some(true));
        assert_eq!(check("at-rule(@keyframes-bogus)"), Some(false));
        assert_eq!(check("at-rule(supports)"), None);
        assert_eq!(check("at-rule(@media screen)"), None);
        assert_eq!(check("color: red"), None);
    }

    #[test]
    fn a_condition_followed_by_more_tokens_is_general_enclosed() {
        assert_eq!(check("((color: green) bad) or (color: green)"), Some(true));
        assert_eq!(check("((color: green)bad) or (color: green)"), Some(true));
        assert_eq!(check("((color: green) bad)"), Some(false));
        assert_eq!(check("not ((color: green) and (opacity: 1) bad)"), Some(true));
        assert_eq!(check("(color: green) bad"), None);
    }
}
