use cssparser::Parser;

use super::keywords::BorderStyle;
use super::{Declaration, LonghandId, parse_longhand_value};
use crate::values::background::split_top_level;
use crate::values::border::LineWidth;
use crate::values::gaps::{GapItem, GapList, parse_gap_list};
use crate::values::{Color, PResult, Parse, invalid};

fn gap_rule(input: &mut Parser) -> PResult<(LineWidth, BorderStyle, Color)> {
    let (mut width, mut style, mut color) = (None, None, None);
    for _ in 0..3 {
        if width.is_none()
            && let Ok(w) = input.try_parse(LineWidth::parse)
        {
            width = Some(w);
            continue;
        }
        if style.is_none()
            && let Ok(s) = input.try_parse(BorderStyle::parse)
        {
            style = Some(s);
            continue;
        }
        if color.is_none()
            && let Ok(c) = input.try_parse(Color::parse)
        {
            color = Some(c);
            continue;
        }
        break;
    }
    if width.is_none() && style.is_none() && color.is_none() {
        return invalid();
    }
    Ok((width.unwrap_or(LineWidth::Medium), style.unwrap_or(BorderStyle::None), color.unwrap_or(Color::CurrentColor)))
}

fn split<T: Clone, U>(list: &GapList<T>, part: impl Fn(&T) -> U) -> GapList<U> {
    GapList(
        list.0
            .iter()
            .map(|item| match item {
                GapItem::Value(v) => GapItem::Value(part(v)),
                GapItem::Repeat(count, values) => GapItem::Repeat(count.clone(), values.iter().map(&part).collect()),
            })
            .collect(),
    )
}

pub fn parse_gap_rule(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let rules = parse_gap_list(input, gap_rule)?;
    input.expect_exhausted()?;
    let three = [
        Declaration::ColumnRuleWidth(split(&rules, |r| r.0.clone())),
        Declaration::ColumnRuleStyle(split(&rules, |r| r.1)),
        Declaration::ColumnRuleColor(split(&rules, |r| r.2.clone())),
    ];
    if longhands.is_empty() || !longhands.len().is_multiple_of(3) {
        return invalid();
    }
    let mut out = Vec::with_capacity(longhands.len());
    for (long, decl) in longhands.iter().zip(three.iter().cycle()) {
        match decl.clone().retarget(*long) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    Ok(out)
}

enum Item {
    Value(String),
    Repeat(String, Vec<String>),
}

fn items(text: &str) -> Vec<Item> {
    split_top_level(text)
        .into_iter()
        .map(|part| match part.strip_prefix("repeat(").and_then(|rest| rest.strip_suffix(')')) {
            Some(inner) => {
                let mut parts = split_top_level(inner).into_iter();
                let count = parts.next().unwrap_or_default();
                Item::Repeat(count, parts.collect())
            }
            None => Item::Value(part),
        })
        .collect()
}

fn rule_text(width: &str, style: &str, color: &str, initials: [&str; 3]) -> String {
    let parts: Vec<&str> = [width, style, color].into_iter().zip(initials).filter(|(t, initial)| t != initial).map(|(t, _)| t).collect();
    if parts.is_empty() { initials.first().copied().unwrap_or_default().to_owned() } else { parts.join(" ") }
}

pub fn join_gap_rule(texts: &[String], initials: [&str; 3]) -> String {
    let Some((first, rest)) = texts.split_at_checked(3) else { return String::new() };
    if !rest.is_empty() && rest != first {
        return String::new();
    }
    let [width, style, color] = first else { return String::new() };
    let (widths, styles, colors) = (items(width), items(style), items(color));
    if widths.len() != styles.len() || widths.len() != colors.len() {
        return String::new();
    }
    let mut out: Vec<String> = Vec::with_capacity(widths.len());
    for ((w, s), c) in widths.iter().zip(&styles).zip(&colors) {
        match (w, s, c) {
            (Item::Value(w), Item::Value(s), Item::Value(c)) => out.push(rule_text(w, s, c, initials)),
            (Item::Repeat(n, ws), Item::Repeat(n2, ss), Item::Repeat(n3, cs)) if n == n2 && n == n3 && ws.len() == ss.len() && ws.len() == cs.len() => {
                let rules: Vec<String> = ws.iter().zip(ss).zip(cs).map(|((w, s), c)| rule_text(w, s, c, initials)).collect();
                out.push(format!("repeat({n}, {})", rules.join(", ")));
            }
            _ => return String::new(),
        }
    }
    out.join(", ")
}

pub fn parse_inset(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let Some(first) = longhands.first().copied() else { return invalid() };
    let pair = |input: &mut Parser| -> PResult<(Declaration, Declaration)> {
        let a = parse_longhand_value(first, input)?;
        let b = input.try_parse(|i| parse_longhand_value(first, i)).unwrap_or_else(|_| a.clone());
        Ok((a, b))
    };
    let (cap_start, cap_end) = pair(input)?;
    let (junction_start, junction_end) = if input.try_parse(|i| i.expect_delim('/')).is_ok() { pair(input)? } else { (cap_start.clone(), cap_end.clone()) };
    input.expect_exhausted()?;
    if longhands.is_empty() || !longhands.len().is_multiple_of(4) {
        return invalid();
    }
    let four = [cap_start, cap_end, junction_start, junction_end];
    let mut out = Vec::with_capacity(longhands.len());
    for (long, decl) in longhands.iter().zip(four.iter().cycle()) {
        match decl.clone().retarget(*long) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    Ok(out)
}

pub fn join_inset(texts: &[String]) -> String {
    let Some((first, rest)) = texts.split_at_checked(4) else { return String::new() };
    if !rest.is_empty() && rest != first {
        return String::new();
    }
    match first {
        [a, b, c, d] if a == b && a == c && a == d => a.clone(),
        [a, b, c, d] => format!("{a} {b} / {c} {d}"),
        _ => String::new(),
    }
}
