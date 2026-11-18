use cssparser::Parser;

use super::{Declaration, Form, LonghandId, ShorthandId, parse_longhand_value};
use crate::values::{PResult, invalid};

const SYSTEM_FONTS: &[&str] = &["caption", "icon", "menu", "message-box", "small-caption", "status-bar"];

fn value(id: LonghandId, text: &str) -> PResult<Declaration> {
    let mut p = Parser::new(text);
    p.parse_entirely(|p| parse_longhand_value(id, p))
}

fn parse_font(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    if let Ok(system) = input.try_parse(|i| {
        let ident = i.expect_ident()?.to_ascii_lowercase();
        i.expect_exhausted()?;
        if SYSTEM_FONTS.contains(&ident.as_str()) { Ok(ident) } else { invalid() }
    }) {
        let size = if system == "small-caption" { "11px" } else { "13.3333px" };
        return Ok(vec![
            value(L::FontStyle, "normal")?,
            value(L::FontVariantCaps, "normal")?,
            value(L::FontWeight, "normal")?,
            value(L::FontWidth, "normal")?,
            value(L::FontSize, size)?,
            value(L::LineHeight, "normal")?,
            value(L::FontFamily, "system-ui")?,
        ]);
    }
    let mut style = None;
    let mut caps = None;
    let mut weight = None;
    let mut width = None;
    let mut normals = 0;
    for _ in 0..4 {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            normals += 1;
            continue;
        }
        if style.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::FontStyle, i))
        {
            style = Some(d);
            continue;
        }
        if caps.is_none() && input.try_parse(|i| i.expect_ident_matching("small-caps")).is_ok() {
            caps = Some(value(L::FontVariantCaps, "small-caps")?);
            continue;
        }
        if weight.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::FontWeight, i))
        {
            weight = Some(d);
            continue;
        }
        if width.is_none()
            && let Ok(d) = input.try_parse(|i| {
                let ident = i.expect_ident()?.to_ascii_lowercase();
                if crate::values::font::WIDTH_KEYWORDS.iter().any(|(k, _)| *k == ident) { value(L::FontWidth, &ident) } else { invalid() }
            })
        {
            width = Some(d);
            continue;
        }
        break;
    }
    let _ = normals;
    let size = parse_longhand_value(L::FontSize, input)?;
    let line_height =
        if input.try_parse(|i| i.expect_delim('/')).is_ok() { parse_longhand_value(L::LineHeight, input)? } else { value(L::LineHeight, "normal")? };
    let family = parse_longhand_value(L::FontFamily, input)?;
    input.expect_exhausted()?;
    Ok(vec![
        match style {
            Some(d) => d,
            None => value(L::FontStyle, "normal")?,
        },
        match caps {
            Some(d) => d,
            None => value(L::FontVariantCaps, "normal")?,
        },
        match weight {
            Some(d) => d,
            None => value(L::FontWeight, "normal")?,
        },
        match width {
            Some(d) => d,
            None => value(L::FontWidth, "normal")?,
        },
        size,
        line_height,
        family,
    ])
}

pub fn parse(id: ShorthandId, input: &mut Parser) -> PResult<Vec<Declaration>> {
    if id.form() == Form::Font {
        return parse_font(input);
    }
    let longhands = id.longhands();
    let Some(first) = longhands.first().copied() else { return invalid() };
    let max = match id.form() {
        Form::FourSides => 4,
        Form::Pair => 2,
        Form::All | Form::Font => return invalid(),
    };
    let mut values = Vec::with_capacity(max);
    while values.len() < max {
        match input.try_parse(|i| parse_longhand_value(first, i)) {
            Ok(v) => values.push(v),
            Err(_) => break,
        }
    }
    input.expect_exhausted()?;
    let order: &[usize] = match (id.form(), values.len()) {
        (Form::FourSides, 1) => &[0, 0, 0, 0],
        (Form::FourSides, 2) => &[0, 1, 0, 1],
        (Form::FourSides, 3) => &[0, 1, 2, 1],
        (Form::FourSides, 4) => &[0, 1, 2, 3],
        (Form::Pair, 1) => &[0, 0],
        (Form::Pair, 2) => &[0, 1],
        _ => return invalid(),
    };
    let mut out = Vec::with_capacity(order.len());
    for (i, long) in order.iter().zip(longhands.iter()) {
        match values.get(*i).cloned().and_then(|v| v.retarget(*long)) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    Ok(out)
}

pub fn serialize(id: ShorthandId, decls: &[&Declaration]) -> String {
    let wides: Vec<_> = decls.iter().filter_map(|d| if let Declaration::Wide(_, w) = d { Some(*w) } else { None }).collect();
    if !wides.is_empty() {
        let all_same = wides.len() == decls.len() && wides.windows(2).all(|w| matches!(w, [a, b] if a == b));
        return if all_same { wides.first().map(|w| w.name().to_owned()).unwrap_or_default() } else { String::new() };
    }
    let unparsed: Vec<_> = decls.iter().filter_map(|d| if let Declaration::Unparsed(_, u) = d { Some(u) } else { None }).collect();
    if !unparsed.is_empty() {
        let all_same = unparsed.len() == decls.len()
            && unparsed.windows(2).all(|w| matches!(w, [a, b] if std::sync::Arc::ptr_eq(a, b) || a == b))
            && unparsed.first().is_some_and(|u| u.shorthand == Some(id));
        return if all_same { unparsed.first().map(|u| u.css.clone()).unwrap_or_default() } else { String::new() };
    }
    let texts: Vec<String> = decls
        .iter()
        .map(|d| {
            let mut s = String::new();
            d.value_css(&mut s);
            s
        })
        .collect();
    join(id.form(), &texts)
}

pub fn join(form: Form, texts: &[String]) -> String {
    match (form, texts) {
        (Form::FourSides, [t, r, b, l]) => {
            if r == l {
                if t == b { if t == r { t.clone() } else { format!("{t} {r}") } } else { format!("{t} {r} {b}") }
            } else {
                format!("{t} {r} {b} {l}")
            }
        }
        (Form::Pair, [a, b]) => {
            if a == b {
                a.clone()
            } else {
                format!("{a} {b}")
            }
        }
        (Form::Font, [style, caps, weight, width, size, line_height, family]) => {
            if !matches!(caps.as_str(), "normal" | "small-caps") {
                return String::new();
            }
            let width = match width.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()) {
                Some(v) => match crate::values::font::WIDTH_KEYWORDS.iter().find(|(_, p)| *p == v) {
                    Some((k, _)) => (*k).to_owned(),
                    None => return String::new(),
                },
                None if crate::values::font::WIDTH_KEYWORDS.iter().any(|(k, _)| k == width) => width.clone(),
                None => return String::new(),
            };
            let weight = if weight == "400" { "normal" } else { weight.as_str() };
            let mut parts: Vec<String> =
                [style.as_str(), caps.as_str(), weight, width.as_str()].iter().filter(|t| **t != "normal").map(|t| (*t).to_owned()).collect();
            if line_height == "normal" {
                parts.push(size.clone());
            } else {
                parts.push(format!("{size} / {line_height}"));
            }
            parts.push(family.clone());
            parts.join(" ")
        }
        _ => String::new(),
    }
}
