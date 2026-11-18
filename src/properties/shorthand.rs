use cssparser::Parser;

use super::{Declaration, Form, ShorthandId, parse_longhand_value};
use crate::values::{PResult, invalid};

pub fn parse(id: ShorthandId, input: &mut Parser) -> PResult<Vec<Declaration>> {
    let longhands = id.longhands();
    let Some(first) = longhands.first().copied() else { return invalid() };
    let max = match id.form() {
        Form::FourSides => 4,
        Form::Pair => 2,
        Form::All => return invalid(),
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
        _ => String::new(),
    }
}
