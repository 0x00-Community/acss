use cssparser::{Parser, Token};

use crate::properties::{CssWide, DeclarationBlock};
use crate::values::number::IntegerOrCalc;
use crate::values::{PResult, Parse, ToCss, invalid, write_ident, write_string};

const NAMES: &[&str] = &["system", "symbols", "additive-symbols", "negative", "prefix", "suffix", "range", "pad", "fallback", "speak-as"];

const SYSTEMS: &[&str] = &["cyclic", "numeric", "alphabetic", "symbolic", "additive"];

const SPEAK_AS: &[&str] = &["auto", "bullets", "numbers", "words", "spell-out"];

const RESERVED: &[&str] = &["decimal", "disc", "square", "circle", "disclosure-open", "disclosure-closed"];

pub(crate) fn rule_name_allowed(name: &str) -> bool {
    counter_style_name(name) && !RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name))
}

fn custom_ident(name: &str) -> bool {
    CssWide::from_ident(name).is_none() && !name.eq_ignore_ascii_case("default")
}

fn counter_style_name(name: &str) -> bool {
    custom_ident(name) && !name.eq_ignore_ascii_case("none")
}

pub(crate) fn normalize(name: &str, value: &str) -> Option<(&'static str, String)> {
    let name = NAMES.iter().copied().find(|n| n.eq_ignore_ascii_case(name))?;
    if crate::text::contains_function(value, crate::text::TREE_COUNTING) {
        return None;
    }
    let mut parser = Parser::new(value);
    parser.set_nested_block_limit(crate::limits::PARSE_NESTING);
    let parsed = parser.parse_entirely(|i| match name {
        "system" => system(i),
        "symbols" => symbols(i),
        "additive-symbols" => additive_symbols(i),
        "negative" => negative(i),
        "prefix" | "suffix" => symbol(i),
        "range" => range(i),
        "pad" => pad(i),
        "fallback" => name_text(i),
        "speak-as" => speak_as(i),
        _ => invalid(),
    });
    parsed.ok().map(|v| (name, v))
}

fn name_text(input: &mut Parser) -> PResult<String> {
    let name = input.expect_ident()?.clone();
    if !counter_style_name(&name) {
        return invalid();
    }
    let mut out = String::new();
    write_ident(&mut out, &name);
    Ok(out)
}

fn integer_text(input: &mut Parser) -> PResult<(String, Option<i32>)> {
    let value = IntegerOrCalc::parse(input)?;
    let plain = match value {
        IntegerOrCalc::Value(v) => Some(v),
        IntegerOrCalc::Calc(_) => None,
    };
    let mut out = String::new();
    value.to_css(&mut out);
    Ok((out, plain))
}

fn non_negative(input: &mut Parser) -> PResult<(String, Option<i32>)> {
    match integer_text(input)? {
        (_, Some(v)) if v < 0 => invalid(),
        n => Ok(n),
    }
}

fn system(input: &mut Parser) -> PResult<String> {
    let word = input.expect_ident()?.to_ascii_lowercase();
    match word.as_str() {
        w if SYSTEMS.contains(&w) => Ok(word),
        "fixed" => match input.try_parse(integer_text) {
            Ok((first, _)) => Ok(format!("fixed {first}")),
            Err(_) => Ok(word),
        },
        "extends" => Ok(format!("extends {}", name_text(input)?)),
        _ => invalid(),
    }
}

fn symbol(input: &mut Parser) -> PResult<String> {
    let start = input.position();
    let token = input.next()?.clone();
    let mut out = String::new();
    match token {
        Token::QuotedString(text) => write_string(&mut out, &text),
        Token::Ident(name) if custom_ident(&name) => write_ident(&mut out, &name),
        Token::UnquotedUrl(_) => return image(input.slice_from(start)),
        Token::Function(_) => {
            input.parse_nested_block(|i| {
                while i.next().is_ok() {}
                Ok::<_, cssparser::ParseError<()>>(())
            })?;
            return image(input.slice_from(start));
        }
        _ => return invalid(),
    }
    Ok(out)
}

fn image(text: &str) -> PResult<String> {
    let mut block = DeclarationBlock::default();
    if !block.set_property("list-style-image", text, "") {
        return invalid();
    }
    let value = block.property_value("list-style-image");
    if value.is_empty() || value.eq_ignore_ascii_case("none") { invalid() } else { Ok(value) }
}

fn symbols(input: &mut Parser) -> PResult<String> {
    let mut out = vec![symbol(input)?];
    while let Ok(next) = input.try_parse(symbol) {
        out.push(next);
    }
    Ok(out.join(" "))
}

fn negative(input: &mut Parser) -> PResult<String> {
    let first = symbol(input)?;
    match input.try_parse(symbol) {
        Ok(second) => Ok(format!("{first} {second}")),
        Err(_) => Ok(first),
    }
}

fn weighted(input: &mut Parser) -> PResult<(String, Option<i32>)> {
    if let Ok((weight, value)) = input.try_parse(non_negative) {
        let symbol = symbol(input)?;
        return Ok((format!("{weight} {symbol}"), value));
    }
    let symbol = symbol(input)?;
    let (weight, value) = non_negative(input)?;
    Ok((format!("{weight} {symbol}"), value))
}

fn additive_symbols(input: &mut Parser) -> PResult<String> {
    let entries = input.parse_comma_separated(weighted)?;
    let weights: Vec<i32> = entries.iter().filter_map(|(_, w)| *w).collect();
    if weights.windows(2).any(|pair| matches!(pair, [a, b] if b >= a)) {
        return invalid();
    }
    Ok(entries.into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(", "))
}

fn pad(input: &mut Parser) -> PResult<String> {
    weighted(input).map(|(text, _)| text)
}

fn bound(input: &mut Parser) -> PResult<(String, Option<i64>)> {
    if input.try_parse(|i| i.expect_ident_matching("infinite")).is_ok() {
        return Ok((String::from("infinite"), None));
    }
    let (text, value) = integer_text(input)?;
    Ok((text, value.map(i64::from)))
}

fn range(input: &mut Parser) -> PResult<String> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(String::from("auto"));
    }
    let pairs = input.parse_comma_separated(|i| {
        let (low, lower) = bound(i)?;
        let (high, upper) = bound(i)?;
        if let (Some(lower), Some(upper)) = (lower, upper)
            && lower > upper
        {
            return invalid();
        }
        Ok(format!("{low} {high}"))
    })?;
    Ok(pairs.join(", "))
}

fn speak_as(input: &mut Parser) -> PResult<String> {
    let name = input.expect_ident()?.clone();
    let lower = name.to_ascii_lowercase();
    if SPEAK_AS.contains(&lower.as_str()) {
        return Ok(lower);
    }
    if !counter_style_name(&name) {
        return invalid();
    }
    let mut out = String::new();
    write_ident(&mut out, &name);
    Ok(out)
}
