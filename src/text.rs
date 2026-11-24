use cssparser::{Parser, Token};

use crate::limits;

fn ends_with_unescaped(slice: &str, c: char) -> bool {
    let Some(body) = slice.strip_suffix(c) else { return false };
    body.chars().rev().take_while(|b| *b == '\\').count() % 2 == 0
}

struct TooDeep;

fn walk(input: &mut Parser, depth: u8, out: &mut String) -> Result<(bool, usize), TooDeep> {
    if depth > limits::PARSE_NESTING {
        return Err(TooDeep);
    }
    let mut unterminated = false;
    loop {
        let start = input.position();
        let token = match input.next_including_whitespace_and_comments() {
            Ok(t) => t.clone(),
            Err(_) => return Ok((unterminated, input.position().byte_index())),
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
                let nested = input.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(walk(i, depth.saturating_add(1), out)));
                let (inner, inner_end) = match nested {
                    Ok(Ok(found)) => found,
                    Ok(Err(TooDeep)) | Err(_) => return Err(TooDeep),
                };
                if inner || input.position().byte_index() <= inner_end {
                    out.push(closer);
                    unterminated = true;
                }
            }
            _ => {}
        }
    }
}

fn finds_delim(input: &mut Parser, depth: u8, delim: char) -> bool {
    if depth > limits::PARSE_NESTING {
        return false;
    }
    loop {
        match input.next() {
            Ok(Token::Delim(c)) if *c == delim => return true,
            Ok(Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                match input.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(finds_delim(i, depth.saturating_add(1), delim))) {
                    Ok(false) => {}
                    Ok(true) => return true,
                    Err(_) => return false,
                }
            }
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

pub fn contains_delim(text: &str, delim: char) -> bool {
    if !text.contains(delim) {
        return false;
    }
    contains_delim_tokens(text, delim)
}

pub(crate) fn contains_delim_tokens(text: &str, delim: char) -> bool {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    finds_delim(&mut parser, 0, delim)
}

fn finds_function(input: &mut Parser, depth: u8, names: &[&str]) -> bool {
    if depth > limits::PARSE_NESTING {
        return true;
    }
    loop {
        match input.next() {
            Ok(Token::Function(name)) if names.iter().any(|n| name.eq_ignore_ascii_case(n)) => return true,
            Ok(Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                match input.parse_nested_block(|i| Ok::<_, cssparser::ParseError<()>>(finds_function(i, depth.saturating_add(1), names))) {
                    Ok(false) => {}
                    Ok(true) | Err(_) => return true,
                }
            }
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

pub fn contains_function(text: &str, names: &[&str]) -> bool {
    if !text.contains(['(', '[', '{']) {
        return false;
    }
    contains_function_tokens(text, names)
}

pub(crate) fn contains_function_tokens(text: &str, names: &[&str]) -> bool {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    finds_function(&mut parser, 0, names)
}

pub(crate) const TREE_COUNTING: &[&str] = &["sibling-index", "sibling-count"];

fn preprocess(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(['\0', '\r', '\u{c}']) {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n").replace('\0', "\u{fffd}"))
}

pub fn close_open_blocks(text: &str) -> Option<String> {
    let full = preprocess(text);
    let text = crate::properties::custom::trim_css(full.as_ref());
    let lead = full.len().saturating_sub(crate::properties::custom::trim_css_start(full.as_ref()).len());
    let tail = full.as_ref().get(lead.saturating_add(text.len())..).unwrap_or("");
    let mut closers = String::new();
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    walk(&mut parser, 0, &mut closers).ok()?;
    let in_string = closers.starts_with(['"', '\'']);
    if tail.contains('\n') && in_string {
        closers.replace_range(..1, "\n");
    }
    let mut out = String::with_capacity(text.len() + closers.len() + 3);
    match text.strip_suffix('\\') {
        Some(body) if !body.ends_with('\\') || body.chars().rev().take_while(|c| *c == '\\').count() % 2 == 0 => {
            out.push_str(body);
            if !in_string {
                out.push('\u{fffd}');
            }
        }
        _ => out.push_str(text),
    }
    out.push_str(&closers);
    Some(out)
}

pub fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut space = false;
    for c in text.chars() {
        if let Some(q) = quote {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c') && !escaped {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_collapses_outside_strings() {
        assert_eq!(collapse_whitespace("  :first \n\t, name:left "), ":first , name:left");
        assert_eq!(collapse_whitespace("\"Font   One\",  Two"), "\"Font   One\", Two");
    }

    #[test]
    fn too_deep_is_refused() {
        assert_eq!(close_open_blocks(&"(".repeat(100)), None);
        assert!(close_open_blocks(&"(".repeat(40)).is_some());
    }

    #[test]
    fn finds_a_delimiter_at_any_depth() {
        assert!(contains_delim("!&", '&'));
        assert!(contains_delim(":unknown(div, [x (&)])", '&'));
        assert!(!contains_delim("'&' url(&) /* & */ a", '&'));
        assert!(!contains_delim(&format!("{}&", "(".repeat(100)), '&'));
    }

    #[test]
    fn closes_what_is_open() {
        assert_eq!(close_open_blocks("max({'q'serif10px:is(\"str").as_deref(), Some("max({'q'serif10px:is(\"str\")})"));
        assert_eq!(close_open_blocks("lab(").as_deref(), Some("lab()"));
        assert_eq!(close_open_blocks("a [b (c").as_deref(), Some("a [b (c)]"));
        assert_eq!(close_open_blocks("ok(1) [x]").as_deref(), Some("ok(1) [x]"));
        assert_eq!(close_open_blocks("\"a(\" b").as_deref(), Some("\"a(\" b"));
        assert_eq!(close_open_blocks("x /* y").as_deref(), Some("x /* y*/"));
        assert_eq!(close_open_blocks("url(color(;1").as_deref(), Some("url(color(;1)"));
        assert_eq!(close_open_blocks("max(url(var(#abc").as_deref(), Some("max(url(var(#abc))"));
        assert_eq!(close_open_blocks("f(url(a(b) c").as_deref(), Some("f(url(a(b) c)"));
        assert_eq!(close_open_blocks("url(\"a(\"").as_deref(), Some("url(\"a(\")"));
        assert_eq!(close_open_blocks("calc(\\31 url(unset:where()").as_deref(), Some("calc(\\31 url(unset:where()))"));
        assert_eq!(close_open_blocks("a\\").as_deref(), Some("a\u{fffd}"));
        assert_eq!(close_open_blocks("\"a\\").as_deref(), Some("\"a\""));
        assert_eq!(close_open_blocks("'a\\\\\\").as_deref(), Some("'a\\\\'"));
        assert_eq!(close_open_blocks("url(a\\").as_deref(), Some("url(a\u{fffd})"));
        assert_eq!(close_open_blocks("\"a\\").as_deref(), Some("\"a\""));
        assert_eq!(close_open_blocks("url(a\\").as_deref(), Some("url(a\u{fffd})"));
        assert_eq!(close_open_blocks("a\0b\r\nc\rd\u{c}e").as_deref(), Some("a\u{fffd}b\nc\nd\ne"));
    }

    #[test]
    fn a_string_a_newline_ended_stays_a_bad_string() {
        assert_eq!(close_open_blocks("[a='b \n\n").as_deref(), Some("[a='b\n]"));
        assert_eq!(close_open_blocks(" f(\"x\r\n ").as_deref(), Some("f(\"x\n)"));
        assert_eq!(close_open_blocks("[a='b\n]").as_deref(), Some("[a='b\n]"));
        assert_eq!(close_open_blocks("[a='b  ").as_deref(), Some("[a='b']"));
        assert_eq!(close_open_blocks("'b\n' c\n").as_deref(), Some("'b\n' c\n"));
        assert_eq!(close_open_blocks("'b' c\n").as_deref(), Some("'b' c"));
    }
}
