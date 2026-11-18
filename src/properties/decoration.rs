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
