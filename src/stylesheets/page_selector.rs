use cssparser::{Parser, Token};

use crate::values::{PResult, invalid};

const PSEUDO_PAGES: [&str; 4] = ["left", "right", "first", "blank"];

fn selector(input: &mut Parser, out: &mut String) -> PResult<()> {
    input.skip_whitespace();
    let mut parts = 0usize;
    loop {
        let state = input.state();
        match input.next_including_whitespace() {
            Ok(Token::Ident(name)) if parts == 0 => {
                let name = name.clone();
                if cssparser::serialize_identifier(&name, out).is_err() {
                    return invalid();
                }
            }
            Ok(Token::Colon) => {
                let Token::Ident(name) = input.next_including_whitespace()?.clone() else { return invalid() };
                let Some(pseudo) = PSEUDO_PAGES.iter().find(|p| name.eq_ignore_ascii_case(p)) else { return invalid() };
                out.push(':');
                out.push_str(pseudo);
            }
            _ => {
                input.reset(&state);
                return if parts > 0 { Ok(()) } else { invalid() };
            }
        }
        parts = parts.saturating_add(1);
    }
}

pub(crate) fn page_selectors(input: &mut Parser) -> PResult<Box<str>> {
    let mut out = String::new();
    if input.is_exhausted() {
        return Ok(out.into());
    }
    loop {
        selector(input, &mut out)?;
        if input.is_exhausted() {
            return Ok(out.into());
        }
        input.expect_comma()?;
        out.push_str(", ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_selectors_are_names_with_pseudo_pages() {
        let read = |text: &str| page_selectors(&mut Parser::new(text)).ok().map(String::from);
        for (text, want) in [
            ("", ""),
            (" ", ""),
            (" :LEFT ", ":left"),
            ("named:first:left:first", "named:first:left:first"),
            ("a ,b:blank", "a, b:blank"),
            ("a\\{\\}b", "a\\{\\}b"),
        ] {
            assert_eq!(read(text).as_deref(), Some(want), "{text}");
        }
        for text in [",", "a,", ",a", "a b", "a :first", "a: first", ":nothing", "a:first b", "#a", "a:first("] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
