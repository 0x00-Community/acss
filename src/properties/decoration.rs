use cssparser::Parser;

use super::{Declaration, LonghandId, parse_longhand_value};
use crate::values::decoration::CornerOf;
use crate::values::length::{LengthPercentage, Range};
use crate::values::{PResult, invalid};

pub fn parse_text_decoration(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    let order = [L::TextDecorationLine, L::TextDecorationThickness, L::TextDecorationStyle, L::TextDecorationColor];
    let mut found: [Option<Declaration>; 4] = [None, None, None, None];
    while !input.is_exhausted() {
        let next = order
            .iter()
            .zip(found.iter())
            .enumerate()
            .filter(|(_, (_, f))| f.is_none())
            .find_map(|(i, (id, _))| input.try_parse(|p| parse_longhand_value(*id, p)).ok().map(|d| (i, d)));
        match next {
            Some((i, d)) => {
                if let Some(slot) = found.get_mut(i) {
                    *slot = Some(d);
                }
            }
            None => return invalid(),
        }
    }
    if found.iter().all(Option::is_none) {
        return invalid();
    }
    let mut out = Vec::with_capacity(4);
    for (id, slot) in order.iter().zip(found) {
        out.push(match slot {
            Some(d) => d,
            None => super::shorthand::value(*id, id.initial_css())?,
        });
    }
    Ok(out)
}

pub fn join_text_decoration(texts: &[String], current_color: Option<&str>) -> String {
    let [line, thickness, style, color] = texts else { return String::new() };
    let mut parts: Vec<&str> = Vec::new();
    if line != "none" {
        parts.push(line);
    }
    if thickness != "auto" {
        parts.push(thickness);
    }
    if style != "solid" {
        parts.push(style);
    }
    if color != "currentcolor" && Some(color.as_str()) != current_color {
        parts.push(color);
    }
    if parts.is_empty() { "none".to_owned() } else { parts.join(" ") }
}

pub(crate) fn radii(input: &mut Parser) -> PResult<Vec<LengthPercentage>> {
    let mut values = Vec::new();
    while values.len() < 4 {
        match input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)) {
            Ok(v) => values.push(v),
            Err(_) => break,
        }
    }
    if values.is_empty() {
        return invalid();
    }
    Ok(values)
}

pub(crate) fn four<T: Clone>(values: &[T]) -> Option<[T; 4]> {
    Some(match values {
        [a] => [a.clone(), a.clone(), a.clone(), a.clone()],
        [a, b] => [a.clone(), b.clone(), a.clone(), b.clone()],
        [a, b, c] => [a.clone(), b.clone(), c.clone(), b.clone()],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => return None,
    })
}

pub fn parse_border_radius(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let horizontal = radii(input)?;
    let vertical = if input.try_parse(|i| i.expect_delim('/')).is_ok() { radii(input)? } else { horizontal.clone() };
    corners(input, horizontal, vertical)
}

pub(super) fn parse_webkit_border_radius(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let mut horizontal = radii(input)?;
    let vertical = match input.try_parse(|i| i.expect_delim('/')) {
        Ok(()) => radii(input)?,
        Err(_) if horizontal.len() == 2 => horizontal.split_off(1),
        Err(_) => horizontal.clone(),
    };
    corners(input, horizontal, vertical)
}

fn corners(input: &mut Parser, horizontal: Vec<LengthPercentage>, vertical: Vec<LengthPercentage>) -> PResult<Vec<Declaration>> {
    input.expect_exhausted()?;
    let (Some(h), Some(v)) = (four(&horizontal), four(&vertical)) else { return invalid() };
    let [h0, h1, h2, h3] = h;
    let [v0, v1, v2, v3] = v;
    Ok(vec![
        Declaration::BorderTopLeftRadius(CornerOf { horizontal: h0, vertical: v0 }),
        Declaration::BorderTopRightRadius(CornerOf { horizontal: h1, vertical: v1 }),
        Declaration::BorderBottomRightRadius(CornerOf { horizontal: h2, vertical: v2 }),
        Declaration::BorderBottomLeftRadius(CornerOf { horizontal: h3, vertical: v3 }),
    ])
}

pub(crate) fn compress(sides: [&str; 4]) -> String {
    let [t, r, b, l] = sides;
    if r == l { if t == b { if t == r { t.to_owned() } else { format!("{t} {r}") } } else { format!("{t} {r} {b}") } } else { format!("{t} {r} {b} {l}") }
}

pub fn join_border_radius(texts: &[String]) -> String {
    let [tl, tr, br, bl] = texts else { return String::new() };
    let corners = [corner_pair(tl), corner_pair(tr), corner_pair(br), corner_pair(bl)];
    let [c0, c1, c2, c3] = &corners;
    let horizontal = compress([&c0.0, &c1.0, &c2.0, &c3.0]);
    let vertical = compress([&c0.1, &c1.1, &c2.1, &c3.1]);
    if horizontal == vertical { horizontal } else { format!("{horizontal} / {vertical}") }
}

pub(crate) fn read_as(name: &str, text: String) -> String {
    if !name.eq_ignore_ascii_case("-webkit-border-radius") || text.contains('/') {
        return text;
    }
    let radii = radii(&mut Parser::new(&text)).unwrap_or_default();
    match radii.as_slice() {
        [first, _] => format!("{text} {}", crate::values::ToCss::css(first)),
        _ => text,
    }
}

fn corner_pair(text: &str) -> (String, String) {
    use crate::properties::custom::trim_css;
    let mut parser = Parser::new(text);
    let start = parser.position();
    if parser.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true)).is_err() {
        let whole = trim_css(text).to_owned();
        return (whole.clone(), whole);
    }
    let horizontal = trim_css(parser.slice_from(start)).to_owned();
    let rest = parser.position();
    while parser.next().is_ok() {}
    let vertical = trim_css(parser.slice_from(rest)).to_owned();
    if vertical.is_empty() { (horizontal.clone(), horizontal) } else { (horizontal, vertical) }
}

pub fn parse_side_radius(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let side = |input: &mut Parser| -> PResult<[LengthPercentage; 2]> {
        let first = LengthPercentage::parse_with(input, Range::NonNegative, true)?;
        let second = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)).unwrap_or_else(|_| first.clone());
        Ok([first, second])
    };
    let horizontal = side(input)?;
    let vertical = if input.try_parse(|i| i.expect_delim('/')).is_ok() { side(input)? } else { horizontal.clone() };
    input.expect_exhausted()?;
    let [h0, h1] = horizontal;
    let [v0, v1] = vertical;
    let mut out = Vec::with_capacity(2);
    for (long, (horizontal, vertical)) in longhands.iter().zip([(h0, v0), (h1, v1)]) {
        match Declaration::BorderTopLeftRadius(CornerOf { horizontal, vertical }).retarget(*long) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    if out.len() == 2 { Ok(out) } else { invalid() }
}

pub fn join_side_radius(texts: &[String]) -> String {
    let [a, b] = texts else { return String::new() };
    let (a, b) = (corner_pair(a), corner_pair(b));
    let pair = |x: &String, y: &String| if x == y { x.clone() } else { format!("{x} {y}") };
    let horizontal = pair(&a.0, &b.0);
    let vertical = pair(&a.1, &b.1);
    if horizontal == vertical { horizontal } else { format!("{horizontal} / {vertical}") }
}

fn corner_parts(id: super::ShorthandId) -> Option<(super::PropertyId, super::PropertyId)> {
    let suffix = id.name().strip_prefix("corner")?;
    let shape = super::PropertyId::parse(&format!("corner{suffix}-shape"))?;
    let radius = super::PropertyId::parse(&format!("border{suffix}-radius"))?;
    Some((shape, radius))
}

pub fn parse_corner(id: super::ShorthandId, input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    use cssparser::Token;
    let Some((shape_id, radius_id)) = corner_parts(id) else { return invalid() };
    let mut runs: Vec<(bool, cssparser::SourcePosition, cssparser::SourcePosition)> = Vec::new();
    loop {
        input.skip_whitespace();
        let start = input.position();
        let shape = match input.next() {
            Ok(Token::Ident(_)) => true,
            Ok(Token::Function(name)) => {
                let shape = !crate::values::calc::is_math_function(name);
                input.parse_nested_block(|i| -> PResult<()> {
                    while i.next().is_ok() {}
                    Ok(())
                })?;
                shape
            }
            Ok(_) => false,
            Err(_) => break,
        };
        let end = input.position();
        match runs.last_mut() {
            Some((kind, _, last_end)) if *kind == shape => *last_end = end,
            _ => runs.push((shape, start, end)),
        }
        if runs.len() > 2 {
            return invalid();
        }
    }
    let half = longhands.len() / 2;
    let (shape_longs, radius_longs) = longhands.split_at(half);
    let (mut shape, mut radius) = (None, None);
    for (is_shape, start, end) in runs {
        let text = input.slice(start..end);
        let target = if is_shape { &shape_id } else { &radius_id };
        let decls = Parser::new(text).parse_entirely(|p| super::block::parse_property_value(target, p, super::ParseMode::Author))?;
        if is_shape { shape = Some(decls) } else { radius = Some(decls) }
    }
    if shape.is_none() && radius.is_none() {
        return invalid();
    }
    let fill = |found: Option<Vec<Declaration>>, longs: &[LonghandId]| -> PResult<Vec<Declaration>> {
        match found {
            Some(decls) if decls.len() == longs.len() => Ok(decls),
            Some(_) => invalid(),
            None => longs.iter().map(|l| super::shorthand::value(*l, l.initial_css())).collect(),
        }
    };
    let mut out = fill(shape, shape_longs)?;
    out.extend(fill(radius, radius_longs)?);
    Ok(out)
}

pub fn join_corner(id: super::ShorthandId, texts: &[String]) -> String {
    let Some((shape_id, radius_id)) = corner_parts(id) else { return String::new() };
    let (shape_texts, radius_texts) = texts.split_at(texts.len() / 2);
    let sub = |pid: &super::PropertyId, texts: &[String]| match pid {
        super::PropertyId::Shorthand(s) => super::shorthand::join(*s, texts),
        _ => texts.first().cloned().unwrap_or_default(),
    };
    let shape = sub(&shape_id, shape_texts);
    let radius = sub(&radius_id, radius_texts);
    if shape.is_empty() || radius.is_empty() {
        return String::new();
    }
    let round = shape == "round" || shape == "superellipse(1)";
    let zero = radius == "0px" || radius == "0";
    match (round, zero) {
        (true, _) => radius,
        (false, true) => shape,
        (false, false) => format!("{shape} {radius}"),
    }
}
