use std::hash::{BuildHasher, Hash, Hasher};

use cssparser::{Delimiter, Parser, Token};

use super::{PResult, invalid};
use crate::limits;

#[derive(Clone, PartialEq, Debug)]
pub enum Third {
    Property,
    PropertyIndex,
    Ua(Box<str>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum KeyForm<F> {
    Auto,
    Fixed(F),
    Cache { name: Option<Box<str>>, element: bool, third: Option<Third> },
}

pub fn parse_key<F>(input: &mut Parser, fixed: impl FnOnce(&mut Parser) -> PResult<F>) -> PResult<KeyForm<F>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(KeyForm::Auto);
    }
    if input.try_parse(|i| i.expect_ident_matching("fixed")).is_ok() {
        return Ok(KeyForm::Fixed(fixed(input)?));
    }
    let (mut name, mut element, mut third) = (None, false, None);
    while let Ok(ident) = input.try_parse(|i| i.expect_ident().cloned()) {
        let lower = ident.to_ascii_lowercase();
        if ident.starts_with("--") && name.is_none() {
            name = Some(Box::<str>::from(ident.as_ref()));
        } else if lower == "element-scoped" && !element {
            element = true;
        } else if third.is_some() {
            return invalid();
        } else if lower == "property-scoped" {
            third = Some(Third::Property);
        } else if lower == "property-index-scoped" {
            third = Some(Third::PropertyIndex);
        } else if ident.starts_with("ua-") {
            third = Some(Third::Ua(Box::<str>::from(ident.as_ref())));
        } else {
            return invalid();
        }
    }
    if name.is_none() && !element && third.is_none() {
        return invalid();
    }
    Ok(KeyForm::Cache { name, element, third })
}

fn ua_ident(property: &str, index: Option<usize>) -> String {
    let mut ident = format!("ua-{property}");
    if let Some(index) = index {
        ident.push('-');
        ident.push_str(&index.to_string());
    }
    let mut out = String::new();
    if cssparser::serialize_identifier(&ident, &mut out).is_err() {
        return ident;
    }
    out
}

fn identifier(ident: &str) -> String {
    let mut out = String::new();
    if cssparser::serialize_identifier(ident, &mut out).is_err() {
        return ident.to_owned();
    }
    out
}

fn simplified<F>(key: &KeyForm<F>, property: &str, index: usize) -> Option<String> {
    let (name, element, third) = match key {
        KeyForm::Fixed(_) => return None,
        KeyForm::Auto => (None, true, Third::PropertyIndex),
        KeyForm::Cache { name, element, third: Some(third @ (Third::Property | Third::PropertyIndex)) } => (name.as_deref(), *element, third.clone()),
        KeyForm::Cache { .. } => return None,
    };
    let mut parts = Vec::with_capacity(3);
    if let Some(name) = name {
        parts.push(identifier(name));
    }
    if element {
        parts.push("element-scoped".to_owned());
    }
    parts.push(ua_ident(property, matches!(third, Third::PropertyIndex).then_some(index)));
    Some(parts.join(" "))
}

fn skip_fixed(input: &mut Parser) -> PResult<()> {
    match input.next()?.clone() {
        Token::Number { value, .. } if (0.0..=1.0).contains(&value) => Ok(()),
        Token::Function(ref name) if super::calc::is_math_function(name) => input.parse_nested_block(|i| {
            while i.next().is_ok() {}
            Ok(())
        }),
        _ => invalid(),
    }
}

struct Walk<'p> {
    property: &'p str,
    before: usize,
    count: usize,
    edits: Vec<(usize, usize, String)>,
    room: usize,
}

impl Walk<'_> {
    fn edit(&mut self, start: usize, end: usize, text: String) -> PResult<()> {
        let Some(room) = self.room.checked_sub(text.len()) else { return invalid() };
        self.room = room;
        self.edits.push((start, end, text));
        Ok(())
    }
}

fn walk(input: &mut Parser, w: &mut Walk, depth: u8) -> PResult<()> {
    if depth > limits::PARSE_NESTING {
        return invalid();
    }
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        match token.clone() {
            Token::Function(ref name) if name.eq_ignore_ascii_case("random") => {
                w.count += 1;
                if w.count > limits::RANDOM_FUNCTIONS {
                    return invalid();
                }
                let index = w.before.saturating_add(w.count);
                input.parse_nested_block(|i| arguments(i, w, index, depth.saturating_add(1)))?;
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                input.parse_nested_block(|i| walk(i, w, depth.saturating_add(1)))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn arguments(input: &mut Parser, w: &mut Walk, index: usize, depth: u8) -> PResult<()> {
    input.skip_whitespace();
    let start = input.position().byte_index();
    let key = input.try_parse(|i| -> PResult<(KeyForm<()>, usize)> {
        let key = i.parse_until_before(Delimiter::Comma, |i| {
            let key = parse_key(i, skip_fixed)?;
            i.expect_exhausted()?;
            Ok(key)
        })?;
        let end = i.position().byte_index();
        i.expect_comma()?;
        Ok((key, end))
    });
    match key {
        Ok((key, end)) => {
            if let Some(text) = simplified(&key, w.property, index) {
                w.edit(start, end, text)?;
            }
        }
        Err(_) if !input.is_exhausted() => {
            let mut text = simplified(&KeyForm::<()>::Auto, w.property, index).unwrap_or_default();
            text.push_str(", ");
            w.edit(start, start, text)?;
        }
        Err(_) => {}
    }
    walk(input, w, depth)
}

pub fn simplify_keys(text: &str, property: &str) -> Option<String> {
    simplify_keys_within(text, property, 0, limits::VAR_VALUE).map(|(text, _)| text)
}

pub fn simplify_keys_charged(text: &str, property: &str, before: usize, budget: &mut usize) -> Option<(String, usize)> {
    let simplified = simplify_keys_within(text, property, before, *budget);
    *budget = budget.saturating_sub(simplified.as_ref().map_or(limits::VAR_VALUE, |(text, _)| text.len()));
    simplified
}

fn simplify_keys_within(text: &str, property: &str, before: usize, most: usize) -> Option<(String, usize)> {
    let most = most.min(limits::VAR_VALUE);
    let mut parser = Parser::new(text);
    let mut w = Walk { property, before, count: 0, edits: Vec::new(), room: most.checked_sub(text.len())? };
    walk(&mut parser, &mut w, 0).ok()?;
    let mut out = String::with_capacity(most.saturating_sub(w.room));
    let mut at = 0;
    for (start, end, replacement) in &w.edits {
        out.push_str(text.get(at..*start)?);
        out.push_str(replacement);
        at = *end;
    }
    out.push_str(text.get(at..)?);
    Some((out, w.count))
}

pub fn may_contain_random(text: &str) -> bool {
    text.contains('\\') || text.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"random("))
}

#[derive(Clone, Copy, Debug)]
pub struct RandomName<'a> {
    pub name: Option<&'a str>,
    pub element: bool,
    pub ua: Option<&'a str>,
}

pub fn document_seed() -> u64 {
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

pub fn element_identity(parts: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

pub fn base_value(seed: u64, key: RandomName, element: Option<u64>) -> f64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    seed.hash(&mut hasher);
    key.name.hash(&mut hasher);
    key.ua.hash(&mut hasher);
    element.filter(|_| key.element).hash(&mut hasher);
    (hasher.finish() >> 11) as f64 / (1u64 << 53) as f64
}

const BELOW_ONE: f64 = 1.0 - f64::EPSILON / 2.0;

pub fn value(base: f64, min: f64, max: f64, step: Option<f64>) -> f64 {
    if min.is_nan() || max.is_nan() || step.is_some_and(f64::is_nan) || base.is_nan() {
        return f64::NAN;
    }
    if min.is_infinite() {
        return min;
    }
    let max = max.max(min);
    let span = max - min;
    if !span.is_finite() {
        return f64::NAN;
    }
    let base = base.clamp(0.0, BELOW_ONE);
    match step {
        Some(step) if step == f64::INFINITY => min,
        Some(step) if step > 0.0 && (span / step).is_finite() => {
            let epsilon = if step / 1000.0 > 0.0 { step / 1000.0 } else { f64::MIN_POSITIVE };
            let mut n = (span / step).floor();
            if (min + n * step - max).abs() > epsilon && (min + (n + 1.0) * step - max).abs() <= epsilon {
                n += 1.0;
            }
            let index = (base * (n + 1.0)).floor().min(n);
            let value = min + index * step;
            if index == n && (value - max).abs() <= epsilon { max } else { value }
        }
        _ => min + base * span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simplify(text: &str, property: &str) -> String {
        simplify_keys(text, property).unwrap_or_else(|| "<invalid>".to_owned())
    }

    #[test]
    fn keys_stop_at_the_room_there_is() {
        let text = "random(1px, 2px) random(1px, 2px)";
        let whole = "random(element-scoped ua-width-1, 1px, 2px) random(element-scoped ua-width-2, 1px, 2px)";
        assert_eq!(simplify_keys_within(text, "width", 0, whole.len()), Some((whole.to_owned(), 2)));
        assert_eq!(simplify_keys_within(text, "width", 0, whole.len() - 1), None);
        assert_eq!(simplify_keys_within(text, "width", 0, 3), None);
        let mut budget = limits::VAR_VALUE + whole.len() + 1;
        assert!(simplify_keys_charged(text, "width", 0, &mut budget).is_some());
        assert_eq!(budget, limits::VAR_VALUE + 1);
        assert!(simplify_keys_charged(text, &"n".repeat(limits::VAR_VALUE), 0, &mut budget).is_none());
        assert_eq!(budget, 1);
    }

    #[test]
    fn keys_simplify_at_parse_time() {
        for (text, property, want) in [
            ("random(0px, 100px)", "width", "random(element-scoped ua-width-1, 0px, 100px)"),
            ("random(auto, 0px, 100px)", "height", "random(element-scoped ua-height-1, 0px, 100px)"),
            ("random(--foo, 0px, 100px)", "width", "random(--foo, 0px, 100px)"),
            ("random(property-scoped, 0px, 100px)", "font-size", "random(ua-font-size, 0px, 100px)"),
            ("random(--foo property-index-scoped, 0px, 100px)", "width", "random(--foo ua-width-1, 0px, 100px)"),
            ("random(property-scoped element-scoped, 0px, 100px)", "height", "random(element-scoped ua-height, 0px, 100px)"),
            ("random(fixed 0.5, 0px, 100px)", "width", "random(fixed 0.5, 0px, 100px)"),
            (
                "calc(random(1px, 2px) + random(--a property-index-scoped, 1px, random(3px, 4px)))",
                "margin",
                "calc(random(element-scoped ua-margin-1, 1px, 2px) + random(--a ua-margin-2, 1px, random(element-scoped ua-margin-3, 3px, 4px)))",
            ),
            ("random(1px, 2px)", "--number", "random(element-scoped ua---number-1, 1px, 2px)"),
            ("random(--foo --bar, 1px, 2px)", "width", "random(element-scoped ua-width-1, --foo --bar, 1px, 2px)"),
            ("random(property-scoped ua-width-1, 1px, 2px)", "width", "random(element-scoped ua-width-1, property-scoped ua-width-1, 1px, 2px)"),
            ("random(fixed -1, 1px, 2px)", "width", "random(element-scoped ua-width-1, fixed -1, 1px, 2px)"),
            ("random()", "width", "random()"),
            ("1px", "width", "1px"),
        ] {
            assert_eq!(simplify(text, property), want, "{text}");
        }
    }

    fn specified(property: &str, value: &str) -> Option<String> {
        let mut block = crate::properties::block::DeclarationBlock::default();
        block.set_property(property, value, "").then(|| block.property_value(property))
    }

    const SERIALIZE: &[(&str, &str, &str)] = &[
        ("width", r#"random(0px, 100px)"#, r#"random(element-scoped ua-width-1, 0px, 100px)"#),
        ("width", r#"random(fixed 0.5, 0px, 100px)"#, r#"calc(50px)"#),
        ("height", r#"random(auto, 0px, 100px)"#, r#"random(element-scoped ua-height-1, 0px, 100px)"#),
        ("width", r#"random(--foo, 0px, 100px)"#, r#"random(--foo, 0px, 100px)"#),
        ("width", r#"random(--foo element-scoped, 0px, 100px)"#, r#"random(--foo element-scoped, 0px, 100px)"#),
        ("width", r#"random(element-scoped, 0px, 100px)"#, r#"random(element-scoped, 0px, 100px)"#),
        ("font-size", r#"random(property-scoped, 0px, 100px)"#, r#"random(ua-font-size, 0px, 100px)"#),
        ("font-size", r#"random(--foo property-scoped, 0px, 100px)"#, r#"random(--foo ua-font-size, 0px, 100px)"#),
        ("width", r#"random(property-index-scoped, 0px, 100px)"#, r#"random(ua-width-1, 0px, 100px)"#),
        ("width", r#"random(--foo property-index-scoped, 0px, 100px)"#, r#"random(--foo ua-width-1, 0px, 100px)"#),
        ("width", r#"random(element-scoped property-scoped, 0px, 100px)"#, r#"random(element-scoped ua-width, 0px, 100px)"#),
        ("width", r#"random(--foo element-scoped property-scoped, 0px, 100px)"#, r#"random(--foo element-scoped ua-width, 0px, 100px)"#),
        ("height", r#"random(property-scoped element-scoped, 0px, 100px)"#, r#"random(element-scoped ua-height, 0px, 100px)"#),
        ("height", r#"random(--foo property-scoped element-scoped, 0px, 100px)"#, r#"random(--foo element-scoped ua-height, 0px, 100px)"#),
        ("width", r#"random(element-scoped property-index-scoped, 0px, 100px)"#, r#"random(element-scoped ua-width-1, 0px, 100px)"#),
        ("width", r#"random(--foo element-scoped property-index-scoped, 0px, 100px)"#, r#"random(--foo element-scoped ua-width-1, 0px, 100px)"#),
        ("width", r#"random(property-index-scoped element-scoped , 0px, 100px)"#, r#"random(element-scoped ua-width-1, 0px, 100px)"#),
        ("width", r#"random(--foo property-index-scoped element-scoped , 0px, 100px)"#, r#"random(--foo element-scoped ua-width-1, 0px, 100px)"#),
        ("height", r#"random(0px, 100px, 3px)"#, r#"random(element-scoped ua-height-1, 0px, 100px, 3px)"#),
        ("width", r#"random(fixed 0.5, 0px, 100px, 3px)"#, r#"calc(51px)"#),
        ("width", r#"random(auto, 0px, 100px, 3px)"#, r#"random(element-scoped ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo, 0px, 100px, 3px)"#, r#"random(--foo, 0px, 100px, 3px)"#),
        ("width", r#"random(element-scoped, 0px, 100px, 3px)"#, r#"random(element-scoped, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo element-scoped, 0px, 100px, 3px)"#, r#"random(--foo element-scoped, 0px, 100px, 3px)"#),
        ("width", r#"random(property-scoped, 0px, 100px, 3px)"#, r#"random(ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo property-scoped, 0px, 100px, 3px)"#, r#"random(--foo ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(property-index-scoped, 0px, 100px, 3px)"#, r#"random(ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo property-index-scoped, 0px, 100px, 3px)"#, r#"random(--foo ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(element-scoped property-scoped, 0px, 100px, 3px)"#, r#"random(element-scoped ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo element-scoped property-scoped, 0px, 100px, 3px)"#, r#"random(--foo element-scoped ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(property-scoped element-scoped , 0px, 100px, 3px)"#, r#"random(element-scoped ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo property-scoped element-scoped , 0px, 100px, 3px)"#, r#"random(--foo element-scoped ua-width, 0px, 100px, 3px)"#),
        ("width", r#"random(element-scoped property-index-scoped, 0px, 100px, 3px)"#, r#"random(element-scoped ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo element-scoped property-index-scoped, 0px, 100px, 3px)"#, r#"random(--foo element-scoped ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(property-index-scoped element-scoped , 0px, 100px, 3px)"#, r#"random(element-scoped ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo property-index-scoped element-scoped , 0px, 100px, 3px)"#, r#"random(--foo element-scoped ua-width-1, 0px, 100px, 3px)"#),
        ("width", r#"random(--\{ element-scoped, 0px, 100px, 3px)"#, r#"random(--\{ element-scoped, 0px, 100px, 3px)"#),
        ("width", r#"random(element-scoped ua-\{, 0px, 100px, 3px)"#, r#"random(element-scoped ua-\{, 0px, 100px, 3px)"#),
        ("width", r#"random(--foo, 10px, 20%)"#, r#"random(--foo, 10px, 20%)"#),
        ("width", r#"random(--foo, 100px, 0px)"#, r#"random(--foo, 100px, 0px)"#),
        ("width", r#"random(--foo, -100px, -10px)"#, r#"random(--foo, -100px, -10px)"#),
        ("width", r#"random(--foo, -100px, -10px, -5px)"#, r#"random(--foo, -100px, -10px, -5px)"#),
        ("width", r#"random(--foo, 1em, 200rem)"#, r#"random(--foo, 1em, 200rem)"#),
        ("width", r#"random(10 * 100px, 200em / 2)"#, r#"random(element-scoped ua-width-1, 1000px, 100em)"#),
        ("width", r#"random(--foo, 10 * 100px, 200em / 2)"#, r#"random(--foo, 1000px, 100em)"#),
        ("width", r#"random(fixed calc(2 / 4), 0%, 100%)"#, r#"random(fixed calc(0.5), 0%, 100%)"#),
        ("width", r#"calc(2 * random(--foo, 0px, 100px))"#, r#"calc(2 * random(--foo, 0px, 100px))"#),
        ("math-depth", r#"add(random(--foo, 0, 3))"#, r#"add(random(--foo, 0, 3))"#),
        (
            "color",
            r#"rgb(random(--foo, 0, 255) random(--foo, 0, 255) random(--foo, 0, 255))"#,
            r#"rgb(random(--foo, 0, 255) random(--foo, 0, 255) random(--foo, 0, 255))"#,
        ),
        ("color", r#"rgb(from blue r g random(--foo, b, 150 + b))"#, r#"rgb(from blue r g random(--foo, b, 150 + b))"#),
        (
            "color",
            r#"color-mix(in srgb, rgb(random(--foo, 0, 255) 0 random(--foo, 0, 255)), rgb(0 random(--foo, 0, 255) 0))"#,
            r#"color-mix(in srgb, rgb(random(--foo, 0, 255) 0 random(--foo, 0, 255)), rgb(0 random(--foo, 0, 255) 0))"#,
        ),
        ("z-index", r#"random(--foo, 25, 50)"#, r#"random(--foo, 25, 50)"#),
        ("z-index", r#"random(--foo, 25, 50, 5)"#, r#"random(--foo, 25, 50, 5)"#),
        ("scale", r#"random(--foo, 0.5, 2.5)"#, r#"random(--foo, 0.5, 2.5)"#),
        ("scale", r#"random(--foo, 0.5, 2.5, 0.1)"#, r#"random(--foo, 0.5, 2.5, 0.1)"#),
        ("rotate", r#"random(25deg, 1turn)"#, r#"random(element-scoped ua-rotate-1, 25deg, 360deg)"#),
        ("rotate", r#"random(--foo, 25deg, 1turn, 5deg)"#, r#"random(--foo, 25deg, 360deg, 5deg)"#),
        ("transition-delay", r#"random(25ms, 50s)"#, r#"random(element-scoped ua-transition-delay-1, 0.025s, 50s)"#),
        ("transition-delay", r#"random(--foo, 25ms, 50s, 5s)"#, r#"random(--foo, 0.025s, 50s, 5s)"#),
        ("width", r#"random(ua-width, 10px, 20%)"#, r#"random(ua-width, 10px, 20%)"#),
        ("width", r#"random(--foo ua-width, 10px, 20%)"#, r#"random(--foo ua-width, 10px, 20%)"#),
        ("width", r#"random(ua-width-1, 10px, 20%)"#, r#"random(ua-width-1, 10px, 20%)"#),
        ("width", r#"random(--foo ua-width-1, 10px, 20%)"#, r#"random(--foo ua-width-1, 10px, 20%)"#),
        ("width", r#"random(element-scoped ua-height-1, 10px, 20%)"#, r#"random(element-scoped ua-height-1, 10px, 20%)"#),
        ("width", r#"random(--foo element-scoped ua-height-1, 10px, 20%)"#, r#"random(--foo element-scoped ua-height-1, 10px, 20%)"#),
        ("width", r#"random(ua-height-1 element-scoped, 10px, 20%)"#, r#"random(element-scoped ua-height-1, 10px, 20%)"#),
        ("width", r#"random(--foo ua-height-1 element-scoped, 10px, 20%)"#, r#"random(--foo element-scoped ua-height-1, 10px, 20%)"#),
        ("width", r#"random(ua-x, 10px, 20%)"#, r#"random(ua-x, 10px, 20%)"#),
        ("width", r#"random(--foo ua-x, 10px, 20%)"#, r#"random(--foo ua-x, 10px, 20%)"#),
        ("width", r#"random(ua-x element-scoped, 10px, 20%)"#, r#"random(element-scoped ua-x, 10px, 20%)"#),
        ("width", r#"random(--foo ua-x element-scoped, 10px, 20%)"#, r#"random(--foo element-scoped ua-x, 10px, 20%)"#),
    ];
    const INVALID: &[(&str, &str)] = &[
        ("width", r#"random()"#),
        ("width", r#"random( )"#),
        ("width", r#"random(,)"#),
        ("width", r#"random(1px, )"#),
        ("width", r#"random(,1px)"#),
        ("width", r#"random(1px)"#),
        ("width", r#"random(1px,2px,)"#),
        ("width", r#"random(1px,2px,1px,)"#),
        ("width", r#"random(1px,2px,1px foo)"#),
        ("width", r#"random(foo, 1px, 2px)"#),
        ("width", r#"random("foo", 1px, 2px)"#),
        ("width", r#"random("--foo", 1px, 2px)"#),
        ("width", r#"random(element-shared foo, 1px, 2px)"#),
        ("width", r#"random(element-shared 1px, 2px)"#),
        ("width", r#"random(1px, 2px, 1px, element-shared)"#),
        ("width", r#"random(--foo --bar, 1px, 2px)"#),
        ("width", r#"random(fixed 0.5 element-shared, 1px, 2px)"#),
        ("width", r#"random(fixed 0.5 auto, 1px, 2px)"#),
        ("width", r#"random(fixed 0.5 --foo, 1px, 2px)"#),
        ("width", r#"random(fixed 0.5px, 1px, 2px)"#),
        ("width", r#"random(fixed 0.5%, 1px, 2px)"#),
        ("width", r#"random(fixed -1, 1px, 2px)"#),
        ("width", r#"random(10deg, 20deg)"#),
        ("width", r#"random(element-scoped --foo --bar, 1px, 2px)"#),
        ("width", r#"random(element-scoped uawidth, 1px, 2px)"#),
        ("width", r#"random(foo element-scoped, 1px, 2px)"#),
        ("width", r#"random(element-scoped 1px, 2px)"#),
        ("width", r#"random(--foo element-scoped element-scoped, 1px, 2px)"#),
        ("width", r#"random(property-scoped --foo ua-width, 1px, 2px)"#),
        ("width", r#"random(property-scoped ua-width-1, 1px, 2px)"#),
        ("width", r#"random(--foo element-scoped property-scoped element-scoped, 1px, 2px)"#),
        ("width", r#"random(foo property-scoped, 1px, 2px)"#),
        ("width", r#"random(property-scoped 1px, 2px)"#),
        ("width", r#"random(property-scoped property-index-scoped, 1px, 2px)"#),
        ("width", r#"random(property-index-scoped --foo property-scoped, 1px, 2px)"#),
        ("width", r#"random(property-index-scoped ua-width-1, 1px, 2px)"#),
        ("width", r#"random(foo property-index-scoped, 1px, 2px)"#),
        ("width", r#"random(property-index-scoped 1px, 2px)"#),
        ("width", r#"random(property-index-scoped property-scoped, 1px, 2px)"#),
    ];

    #[test]
    fn wpt_random_serialize_and_invalid() {
        let mut wrong = Vec::new();
        for (property, value, want) in SERIALIZE {
            let got = specified(property, value);
            if got.as_deref() != Some(*want) {
                wrong.push(format!("{property}: {value} -> {got:?}, want {want}"));
            }
        }
        for (property, value) in INVALID {
            if let Some(got) = specified(property, value) {
                wrong.push(format!("{property}: {value} should be invalid, got {got}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn too_many_random_functions_are_invalid() {
        let text = vec!["random(1px, 2px)"; limits::RANDOM_FUNCTIONS + 1].join(" ");
        assert_eq!(simplify_keys(&text, "width"), None);
    }

    #[test]
    fn stepped_values_follow_the_spec_algorithm() {
        assert_eq!(value(0.5, 0.0, 100.0, None), 50.0);
        assert_eq!(value(0.5, 0.0, 100.0, Some(3.0)), 51.0);
        assert_eq!(value(0.999_999, 100.0, 200.0, Some(50.0)), 200.0);
        assert_eq!(value(0.999_999, 100.0, 200.0, Some(30.0)), 190.0);
        assert!((value(0.999_999, 0.0, 100.0, Some(33.3)) - 99.9).abs() < 1e-9);
        assert_eq!(value(0.999_999, 0.0, 1.0, Some(1.0 / 3.0)), 1.0);
        assert_eq!(value(0.3, 300.0, 100.0, None), 300.0);
        assert_eq!(value(0.3, 300.0, 100.0, Some(7.0)), 300.0);
        assert_eq!(value(0.3, 10.0, 20.0, Some(f64::INFINITY)), 10.0);
        assert_eq!(value(0.5, 10.0, 20.0, Some(-1.0)), 15.0);
        assert_eq!(value(0.5, 10.0, 20.0, Some(0.0)), 15.0);
        assert_eq!(value(1.0, 10.0, 20.0, None), 10.0 + BELOW_ONE * 10.0);
        assert!(value(0.5, f64::MIN, f64::MAX, None).is_nan());
        assert_eq!(value(0.5, f64::NEG_INFINITY, 0.0, None), f64::NEG_INFINITY);
        assert!(value(0.5, f64::NAN, 1.0, None).is_nan());
    }

    #[test]
    fn base_values_depend_on_the_cache_name_only() {
        let named = RandomName { name: Some("--foo"), element: false, ua: None };
        let scoped = RandomName { name: Some("--foo"), element: true, ua: None };
        let a = base_value(7, named, Some(1));
        assert_eq!(a, base_value(7, named, Some(2)));
        assert!((0.0..1.0).contains(&a));
        assert_ne!(base_value(7, scoped, Some(1)), base_value(7, scoped, Some(2)));
        assert_eq!(base_value(7, scoped, Some(1)), base_value(7, scoped, Some(1)));
        let property = RandomName { name: None, element: false, ua: Some("ua-width-1") };
        assert_ne!(base_value(7, property, None), base_value(7, RandomName { ua: Some("ua-width-2"), ..property }, None));
        assert_ne!(base_value(7, named, None), base_value(8, named, None));
    }
}
