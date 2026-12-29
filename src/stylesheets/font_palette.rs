use cssparser::Parser;

use crate::font_rules::BasePalette;
use crate::limits;
use crate::values::color::{AbsoluteColor, Color};
use crate::values::font::{Family, FontFamily};
use crate::values::number::IntegerOrCalc;
use crate::values::{Context, PResult, Parse, ToComputed, ToCss, invalid};

fn all<T>(text: &str, parse: impl FnOnce(&mut Parser) -> PResult<T>) -> Option<T> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(parse).ok()
}

pub(crate) fn normalize(name: &str, value: &str) -> Option<(&'static str, String)> {
    if crate::text::contains_function(value, crate::text::OF_ELEMENTS) {
        return None;
    }
    if name.eq_ignore_ascii_case("font-family") {
        return Some(("font-family", all(value, families)?.css()));
    }
    if name.eq_ignore_ascii_case("base-palette") {
        return Some(("base-palette", all(value, base)?.css()));
    }
    if name.eq_ignore_ascii_case("override-colors") {
        let mut out = String::new();
        for (at, (index, color)) in all(value, overrides)?.iter().enumerate() {
            if at > 0 {
                out.push_str(", ");
            }
            index.to_css(&mut out);
            out.push(' ');
            color.to_css(&mut out);
        }
        return Some(("override-colors", out));
    }
    None
}

pub(crate) fn family_names(text: &str) -> Option<Vec<Box<str>>> {
    let list = all(text, families)?;
    let names = list.0.iter().filter_map(|family| match family {
        Family::Named(name) => Some(name.to_lowercase().into()),
        Family::Generic(_) => None,
    });
    Some(names.collect())
}

pub(crate) fn base_palette(text: &str, cx: &Context) -> Option<BasePalette> {
    Some(match all(text, base)? {
        Base::Light => BasePalette::Light,
        Base::Dark => BasePalette::Dark,
        Base::Index(n) => BasePalette::Index(n.compute(cx).max(0) as u32),
    })
}

pub(crate) fn override_colors(text: &str, cx: &Context) -> Option<Vec<(u32, AbsoluteColor)>> {
    let list = all(text, overrides)?;
    Some(list.iter().map(|(at, color)| (at.compute(cx).max(0) as u32, color.to_computed(cx).resolve(&AbsoluteColor::BLACK))).collect())
}

enum Base {
    Light,
    Dark,
    Index(IntegerOrCalc),
}

impl ToCss for Base {
    fn to_css(&self, dest: &mut String) {
        match self {
            Base::Light => dest.push_str("light"),
            Base::Dark => dest.push_str("dark"),
            Base::Index(n) => n.to_css(dest),
        }
    }
}

fn families(input: &mut Parser) -> PResult<FontFamily> {
    let families = FontFamily::parse(input)?;
    let named = families.0.iter().all(|family| matches!(family, Family::Named(_)));
    if named { Ok(families) } else { invalid() }
}

fn index(input: &mut Parser) -> PResult<IntegerOrCalc> {
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v < 0 => invalid(),
        n => Ok(n),
    }
}

fn base(input: &mut Parser) -> PResult<Base> {
    if input.try_parse(|i| i.expect_ident_matching("light")).is_ok() {
        return Ok(Base::Light);
    }
    if input.try_parse(|i| i.expect_ident_matching("dark")).is_ok() {
        return Ok(Base::Dark);
    }
    index(input).map(Base::Index)
}

fn overrides(input: &mut Parser) -> PResult<Vec<(IntegerOrCalc, Color)>> {
    input.parse_comma_separated(|i| {
        let index = index(i)?;
        let color = Color::parse(i)?;
        if color.is_absolute() { Ok((index, color)) } else { invalid() }
    })
}
