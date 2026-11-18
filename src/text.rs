use cssparser::{Parser, Token};

use crate::limits;

fn ends_with_unescaped(slice: &str, c: char) -> bool {
    let Some(body) = slice.strip_suffix(c) else { return false };
    body.chars().rev().take_while(|b| *b == '\\').count() % 2 == 0
}

fn walk(input: &mut Parser, depth: u8, out: &mut String) -> (bool, usize) {
    if depth > limits::PARSE_NESTING {
        return (false, input.position().byte_index());
    }
    let mut unterminated = false;
    loop {
        let start = input.position();
        let token = match input.next_including_whitespace_and_comments() {
            Ok(t) => t.clone(),
            Err(_) => return (unterminated, input.position().byte_index()),
        };
        let slice = input.slice_from(start);
        match token {
            Token::QuotedString(_) => {
                let quote = slice.chars().next().unwrap_or('"');
                if slice.len() < 2 || !ends_with_unescaped(slice, quote) {
                    out.push(quote);
                    unterminated = true;
                }
            }
            Token::Comment(_) => {
                if slice.len() < 4 || !slice.ends_with("*/") {
                    out.push_str("*/");
                    unterminated = true;
                }
            }
            Token::UnquotedUrl(_) | Token::BadUrl(_) => {
                if !ends_with_unescaped(slice, ')') {
                    out.push(')');
                    unterminated = true;
                }
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let closer = match token {
                    Token::SquareBracketBlock => ']',
                    Token::CurlyBracketBlock => '}',
                    _ => ')',
                };
                let (inner, inner_end) =
                    input.parse_nested_block(|i| Ok::<(bool, usize), cssparser::ParseError<()>>(walk(i, depth.saturating_add(1), out))).unwrap_or((true, 0));
                if inner || input.position().byte_index() <= inner_end {
                    out.push(closer);
                    unterminated = true;
                }
            }
            _ => {}
        }
    }
}

pub fn close_open_blocks(text: &str) -> String {
    let mut closers = String::new();
    let mut parser = Parser::new(text);
    walk(&mut parser, 0, &mut closers);
    let mut out = String::with_capacity(text.len() + closers.len() + 3);
    match text.strip_suffix('\\') {
        Some(body) if !body.ends_with('\\') || body.chars().rev().take_while(|c| *c == '\\').count() % 2 == 0 => {
            out.push_str(body);
            out.push('\u{fffd}');
        }
        _ => out.push_str(text),
    }
    out.push_str(&closers);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_what_is_open() {
        assert_eq!(close_open_blocks("max({'q'serif10px:is(\"str"), "max({'q'serif10px:is(\"str\")})");
        assert_eq!(close_open_blocks("lab("), "lab()");
        assert_eq!(close_open_blocks("a [b (c"), "a [b (c)]");
        assert_eq!(close_open_blocks("ok(1) [x]"), "ok(1) [x]");
        assert_eq!(close_open_blocks("\"a(\" b"), "\"a(\" b");
        assert_eq!(close_open_blocks("x /* y"), "x /* y*/");
        assert_eq!(close_open_blocks("url(color(;1"), "url(color(;1)");
        assert_eq!(close_open_blocks("max(url(var(#abc"), "max(url(var(#abc))");
        assert_eq!(close_open_blocks("f(url(a(b) c"), "f(url(a(b) c)");
        assert_eq!(close_open_blocks("url(\"a(\""), "url(\"a(\")");
        assert_eq!(close_open_blocks("calc(\\31 url(unset:where()"), "calc(\\31 url(unset:where()))");
        assert_eq!(close_open_blocks("a\\"), "a\u{fffd}");
    }
}
