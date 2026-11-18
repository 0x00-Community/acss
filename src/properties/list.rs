use cssparser::Parser;

use super::{Declaration, LonghandId};
use crate::values::gradient::Gradient;
use crate::values::image::{ImageOf, parse_url};
use crate::values::list::ListStyleType;
use crate::values::{Image, PResult, Parse, invalid};

fn image_not_none(input: &mut Parser) -> PResult<Image> {
    if let Ok(url) = input.try_parse(parse_url) {
        return Ok(ImageOf::Url(url));
    }
    Ok(ImageOf::Gradient(Box::new(Gradient::parse(input)?)))
}

pub fn parse_list_style(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let mut position = None;
    let mut image = None;
    let mut kind = None;
    let mut nones = 0;
    while !input.is_exhausted() {
        if position.is_none()
            && let Ok(p) = input.try_parse(|i| super::parse_longhand_value(LonghandId::ListStylePosition, i))
        {
            position = Some(p);
            continue;
        }
        if nones < 2 && input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            nones += 1;
            continue;
        }
        if image.is_none()
            && let Ok(i) = input.try_parse(image_not_none)
        {
            image = Some(i);
            continue;
        }
        if kind.is_none()
            && let Ok(k) = input.try_parse(ListStyleType::parse_not_none)
        {
            kind = Some(k);
            continue;
        }
        return invalid();
    }
    match (nones, image.is_some(), kind.is_some()) {
        (0, ..) => {}
        (1 | 2, false, false) => {
            image = Some(ImageOf::None);
            kind = Some(ListStyleType::None);
        }
        (1, true, false) => kind = Some(ListStyleType::None),
        (1, false, true) => image = Some(ImageOf::None),
        _ => return invalid(),
    }
    if position.is_none() && image.is_none() && kind.is_none() {
        return invalid();
    }
    let position = match position {
        Some(p) => p,
        None => super::shorthand::value(LonghandId::ListStylePosition, "outside")?,
    };
    Ok(vec![
        position,
        Declaration::ListStyleImage(image.unwrap_or(ImageOf::None)),
        Declaration::ListStyleType(kind.unwrap_or_else(|| ListStyleType::Name("disc".into()))),
    ])
}

pub fn join_list_style(position: &str, image: &str, kind: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if position != "outside" || matches!(kind, "inside" | "outside") {
        parts.push(position);
    }
    if image != "none" {
        parts.push(image);
    }
    if kind != "disc" {
        parts.push(kind);
    }
    if parts.is_empty() { "outside".to_owned() } else { parts.join(" ") }
}
