use cssparser::{Parser, ToCss, Token, UnicodeRange, serialize_string};

use super::Descriptors;
use crate::properties::{CssWide, DeclarationBlock};
use crate::values::{PResult, invalid, write_ident};

const FORMATS: &[&str] = &["collection", "embedded-opentype", "opentype", "svg", "truetype", "woff", "woff2"];

const TECHS: &[&str] = &[
    "features-opentype",
    "features-aat",
    "features-graphite",
    "color-colrv0",
    "color-colrv1",
    "color-svg",
    "color-sbix",
    "color-cbdt",
    "variations",
    "palettes",
    "incremental",
];

const STRETCH_KEYWORDS: &[(&str, f32)] = &[
    ("ultra-condensed", 50.0),
    ("extra-condensed", 62.5),
    ("condensed", 75.0),
    ("semi-condensed", 87.5),
    ("normal", 100.0),
    ("semi-expanded", 112.5),
    ("expanded", 125.0),
    ("extra-expanded", 150.0),
    ("ultra-expanded", 200.0),
];

const DISPLAYS: &[&str] = &["auto", "block", "swap", "fallback", "optional"];

pub(crate) fn canonical_name(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "font-family" => "font-family",
        "src" => "src",
        "font-weight" => "font-weight",
        "font-style" => "font-style",
        "font-stretch" | "font-width" => "font-stretch",
        "unicode-range" => "unicode-range",
        "font-display" => "font-display",
        "ascent-override" => "ascent-override",
        "descent-override" => "descent-override",
        "line-gap-override" => "line-gap-override",
        "size-adjust" => "size-adjust",
        "font-feature-settings" => "font-feature-settings",
        "font-variation-settings" => "font-variation-settings",
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    let _ = serialize_string(text, &mut out);
    out
}

fn number_text(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

fn short_text(v: f32) -> String {
    if v == v.trunc() && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

fn percentage_text(input: &mut Parser) -> PResult<f64> {
    let start = input.position();
    match input.next()? {
        Token::Percentage { .. } => {}
        _ => return invalid(),
    }
    let written = input.slice_from(start).trim().trim_end_matches('%');
    let Ok(value) = written.parse::<f64>() else { return invalid() };
    if value < 0.0 || !value.is_finite() { invalid() } else { Ok(value) }
}

fn family_name(input: &mut Parser) -> PResult<String> {
    if let Ok(text) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
        return Ok(quoted(&text));
    }
    let mut words = Vec::new();
    while let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.as_ref().to_owned())) {
        words.push(word);
    }
    if words.is_empty() {
        return invalid();
    }
    if let [only] = words.as_slice()
        && (CssWide::from_ident(only).is_some() || only.eq_ignore_ascii_case("default"))
    {
        return invalid();
    }
    let mut out = String::new();
    for (i, word) in words.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_ident(&mut out, word);
    }
    Ok(out)
}

fn src_component(input: &mut Parser) -> PResult<String> {
    if input.try_parse(|i| i.expect_function_matching("local")).is_ok() {
        let name = input.parse_nested_block(|i| {
            let name = family_name(i)?;
            i.expect_exhausted()?;
            Ok(name)
        })?;
        input.expect_exhausted()?;
        return Ok(format!("local({name})"));
    }
    let url = input.expect_url_or_string()?.as_ref().to_owned();
    let mut out = format!("url({})", quoted(&url));
    if input.try_parse(|i| i.expect_function_matching("format")).is_ok() {
        let format = input.parse_nested_block(|i| {
            let format = match i.next()?.clone() {
                Token::QuotedString(s) => quoted(&s),
                Token::Ident(word) if FORMATS.iter().any(|f| word.eq_ignore_ascii_case(f)) => word.to_ascii_lowercase(),
                _ => return invalid(),
            };
            i.expect_exhausted()?;
            Ok(format)
        })?;
        out.push_str(&format!(" format({format})"));
    }
    if input.try_parse(|i| i.expect_function_matching("tech")).is_ok() {
        let techs = input.parse_nested_block(|i| {
            i.parse_comma_separated(|i| {
                let word = i.expect_ident()?.clone();
                match TECHS.iter().find(|t| word.eq_ignore_ascii_case(t)) {
                    Some(_) => Ok(word.as_ref().to_owned()),
                    None => invalid(),
                }
            })
        })?;
        out.push_str(&format!(" tech({})", techs.join(", ")));
    }
    input.expect_exhausted()?;
    Ok(out)
}

fn src(input: &mut Parser) -> PResult<String> {
    let mut parts = Vec::new();
    loop {
        if let Ok(part) = input.parse_until_before(cssparser::Delimiter::Comma, src_component) {
            parts.push(part);
        }
        match input.next() {
            Ok(Token::Comma) => continue,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    if parts.is_empty() { invalid() } else { Ok(parts.join(", ")) }
}

fn weight(input: &mut Parser) -> PResult<f32> {
    if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        return Ok(400.0);
    }
    if input.try_parse(|i| i.expect_ident_matching("bold")).is_ok() {
        return Ok(700.0);
    }
    let n = input.expect_number()?;
    if (1.0..=1000.0).contains(&n) { Ok(n) } else { invalid() }
}

fn weight_text(input: &mut Parser) -> PResult<String> {
    let one = |i: &mut Parser| -> PResult<String> {
        let start = i.position();
        let v = weight(i)?;
        let written = i.slice_from(start).trim().to_ascii_lowercase();
        Ok(if written == "normal" || written == "bold" { written } else { short_text(v) })
    };
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok("auto".into());
    }
    let first = one(input)?;
    match input.try_parse(one) {
        Ok(second) => Ok(format!("{first} {second}")),
        Err(_) => Ok(first),
    }
}

fn angle(input: &mut Parser) -> PResult<f32> {
    let deg = match input.next()?.clone() {
        Token::Dimension { value, unit, .. } => match unit.to_ascii_lowercase().as_str() {
            "deg" => value,
            "grad" => value * 0.9,
            "rad" => value.to_degrees(),
            "turn" => value * 360.0,
            _ => return invalid(),
        },
        _ => return invalid(),
    };
    if (-90.0..=90.0).contains(&deg) { Ok(deg) } else { invalid() }
}

fn style_text(input: &mut Parser) -> PResult<String> {
    let word = input.expect_ident()?.to_ascii_lowercase();
    match word.as_str() {
        "auto" | "normal" | "italic" => Ok(word),
        "oblique" => {
            let Ok(first) = input.try_parse(angle) else { return Ok(word) };
            let mut out = format!("oblique {}deg", short_text(first));
            if let Ok(second) = input.try_parse(angle) {
                out.push_str(&format!(" {}deg", short_text(second)));
            }
            Ok(if out == "oblique 0deg" { "normal".to_owned() } else { out })
        }
        _ => invalid(),
    }
}

fn stretch_one(input: &mut Parser) -> PResult<String> {
    if let Ok(word) = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
        return if STRETCH_KEYWORDS.iter().any(|(k, _)| *k == word) { Ok(word) } else { invalid() };
    }
    Ok(format!("{}%", number_text(percentage_text(input)?)))
}

fn stretch_text(input: &mut Parser) -> PResult<String> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok("auto".into());
    }
    let first = stretch_one(input)?;
    match input.try_parse(stretch_one) {
        Ok(second) => Ok(format!("{first} {second}")),
        Err(_) => Ok(first),
    }
}

fn unicode_ranges(input: &mut Parser) -> PResult<String> {
    let ranges = input.parse_comma_separated(|i| UnicodeRange::parse(i).map_err(Into::into))?;
    let mut parts = Vec::new();
    for range in ranges {
        let mut out = String::new();
        let _ = range.to_css(&mut out);
        parts.push(out);
    }
    Ok(parts.join(", "))
}

fn metric_override(input: &mut Parser) -> PResult<String> {
    if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        return Ok("normal".into());
    }
    Ok(format!("{}%", number_text(percentage_text(input)?)))
}

fn via_property(name: &str, value: &str) -> Option<String> {
    let mut block = DeclarationBlock::default();
    block.set_property(name, value, "").then(|| block.property_value(name)).filter(|v| !v.is_empty())
}

pub(crate) fn normalize(name: &str, value: &str) -> Option<(&'static str, String)> {
    let name = canonical_name(name)?;
    if crate::text::contains_function(value, crate::text::TREE_COUNTING) {
        return None;
    }
    if matches!(name, "font-feature-settings" | "font-variation-settings") {
        let ident = Parser::new(value).expect_ident().ok().map(|w| w.to_ascii_lowercase());
        if ident.as_deref().is_some_and(|w| CssWide::from_ident(w).is_some()) {
            return None;
        }
        return via_property(name, value).map(|v| (name, v));
    }
    let mut parser = Parser::new(value);
    parser.set_nested_block_limit(crate::limits::PARSE_NESTING);
    let parsed = parser.parse_entirely(|i| match name {
        "font-family" => family_name(i),
        "src" => src(i),
        "font-weight" => weight_text(i),
        "font-style" => style_text(i),
        "font-stretch" => stretch_text(i),
        "unicode-range" => unicode_ranges(i),
        "font-display" => {
            let word = i.expect_ident()?.to_ascii_lowercase();
            if DISPLAYS.contains(&word.as_str()) { Ok(word) } else { invalid() }
        }
        "ascent-override" | "descent-override" | "line-gap-override" => metric_override(i),
        "size-adjust" => Ok(format!("{}%", number_text(percentage_text(i)?))),
        _ => invalid(),
    });
    parsed.ok().map(|v| (name, v))
}

#[derive(Debug, Clone, PartialEq)]
pub enum FontFaceSource {
    Url { url: String, format: Option<String>, tech: Vec<String> },
    Local(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontFaceStyle {
    Normal,
    Italic,
    Oblique(f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontDisplay {
    Auto,
    Block,
    Swap,
    Fallback,
    Optional,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceRule {
    pub path: Vec<usize>,
    pub family: Option<String>,
    pub sources: Vec<FontFaceSource>,
    pub weight: Option<(f32, f32)>,
    pub style: Option<FontFaceStyle>,
    pub stretch: Option<(f32, f32)>,
    pub unicode_range: Vec<(u32, u32)>,
    pub display: FontDisplay,
    pub ascent_override: Option<f32>,
    pub descent_override: Option<f32>,
    pub line_gap_override: Option<f32>,
    pub size_adjust: f32,
    pub feature_settings: Vec<(String, i32)>,
    pub variation_settings: Vec<(String, f32)>,
}

fn unquote(text: &str) -> String {
    let mut parser = Parser::new(text);
    if let Ok(s) = parser.expect_string() {
        return s.as_ref().to_owned();
    }
    let mut parser = Parser::new(text);
    let mut words = Vec::new();
    while let Ok(word) = parser.expect_ident() {
        words.push(word.as_ref().to_owned());
    }
    words.join(" ")
}

fn sources(text: &str, base: Option<&url::Url>) -> Vec<FontFaceSource> {
    let mut parser = Parser::new(text);
    let parsed = parser.parse_comma_separated(|i| {
        if i.try_parse(|i| i.expect_function_matching("local")).is_ok() {
            let name = i.parse_nested_block(|i| {
                let start = i.position();
                while i.next().is_ok() {}
                Ok::<_, cssparser::ParseError<()>>(unquote(i.slice_from(start)))
            })?;
            return Ok(FontFaceSource::Local(name));
        }
        let written = i.expect_url_or_string()?.as_ref().to_owned();
        let url = base.filter(|_| !written.is_empty()).and_then(|b| b.join(&written).ok()).map_or(written, |u| u.to_string());
        let format = i
            .try_parse(|i| {
                i.expect_function_matching("format")?;
                i.parse_nested_block(|i| {
                    Ok::<_, cssparser::ParseError<()>>(match i.next()?.clone() {
                        Token::QuotedString(s) => s.as_ref().to_ascii_lowercase(),
                        Token::Ident(w) => w.as_ref().to_ascii_lowercase(),
                        _ => String::new(),
                    })
                })
            })
            .ok();
        let tech = i
            .try_parse(|i| {
                i.expect_function_matching("tech")?;
                i.parse_nested_block(|i| i.parse_comma_separated(|i| Ok::<_, cssparser::ParseError<()>>(i.expect_ident()?.to_ascii_lowercase())))
            })
            .unwrap_or_default();
        Ok::<_, cssparser::ParseError<()>>(FontFaceSource::Url { url, format, tech })
    });
    parsed.unwrap_or_default()
}

fn pair<T: Copy>(text: &str, one: impl Fn(&mut Parser) -> PResult<T>) -> Option<(T, T)> {
    let mut parser = Parser::new(text);
    parser
        .parse_entirely(|i| {
            let a = one(i)?;
            let b = i.try_parse(&one).unwrap_or(a);
            Ok::<_, cssparser::ParseError<()>>((a, b))
        })
        .ok()
}

fn fraction(text: &str) -> Option<f32> {
    text.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).map(|p| p / 100.0)
}

fn feature_settings(text: &str) -> Vec<(String, i32)> {
    let mut parser = Parser::new(text);
    if parser.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        return Vec::new();
    }
    parser
        .parse_comma_separated(|i| {
            let tag = i.expect_string()?.as_ref().to_owned();
            let value = match i.try_parse(|i| i.expect_integer()) {
                Ok(n) => n,
                Err(_) => match i.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
                    Ok(w) if w == "off" => 0,
                    _ => 1,
                },
            };
            Ok::<_, cssparser::ParseError<()>>((tag, value))
        })
        .unwrap_or_default()
}

fn variation_settings(text: &str) -> Vec<(String, f32)> {
    let mut parser = Parser::new(text);
    if parser.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        return Vec::new();
    }
    parser
        .parse_comma_separated(|i| {
            let tag = i.expect_string()?.as_ref().to_owned();
            let value = i.expect_number()?;
            Ok::<_, cssparser::ParseError<()>>((tag, value))
        })
        .unwrap_or_default()
}

pub(crate) fn typed(descriptors: &Descriptors, path: Vec<usize>, base: Option<&url::Url>) -> FontFaceRule {
    let get = |name: &str| descriptors.get(name).map(|d| d.value.to_string());
    let style = get("font-style").and_then(|text| {
        let mut parser = Parser::new(&text);
        let word = parser.expect_ident().ok()?.to_ascii_lowercase();
        Some(match word.as_str() {
            "normal" => FontFaceStyle::Normal,
            "italic" => FontFaceStyle::Italic,
            "oblique" => {
                let a = parser.try_parse(angle).unwrap_or(14.0);
                let b = parser.try_parse(angle).unwrap_or(a);
                FontFaceStyle::Oblique(a, b)
            }
            _ => return None,
        })
    });
    let stretch_one = |i: &mut Parser| -> PResult<f32> {
        if let Ok(word) = i.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase())) {
            return match STRETCH_KEYWORDS.iter().find(|(k, _)| *k == word) {
                Some((_, v)) => Ok(*v),
                None => invalid(),
            };
        }
        percentage_text(i).map(|v| v as f32)
    };
    let display = match get("font-display").as_deref() {
        Some("block") => FontDisplay::Block,
        Some("swap") => FontDisplay::Swap,
        Some("fallback") => FontDisplay::Fallback,
        Some("optional") => FontDisplay::Optional,
        _ => FontDisplay::Auto,
    };
    let unicode_range = get("unicode-range")
        .map(|text| {
            let mut parser = Parser::new(&text);
            parser
                .parse_comma_separated(|i| UnicodeRange::parse(i).map(|r| (r.start, r.end)).map_err(Into::<cssparser::ParseError<()>>::into))
                .unwrap_or_default()
        })
        .unwrap_or_default();
    FontFaceRule {
        path,
        family: get("font-family").map(|f| unquote(&f)),
        sources: get("src").map(|s| sources(&s, base)).unwrap_or_default(),
        weight: get("font-weight").filter(|w| w != "auto").and_then(|w| pair(&w, weight)),
        style,
        stretch: get("font-stretch").filter(|w| w != "auto").and_then(|w| pair(&w, stretch_one)),
        unicode_range,
        display,
        ascent_override: get("ascent-override").and_then(|v| fraction(&v)),
        descent_override: get("descent-override").and_then(|v| fraction(&v)),
        line_gap_override: get("line-gap-override").and_then(|v| fraction(&v)),
        size_adjust: get("size-adjust").and_then(|v| fraction(&v)).unwrap_or(1.0),
        feature_settings: get("font-feature-settings").map(|v| feature_settings(&v)).unwrap_or_default(),
        variation_settings: get("font-variation-settings").map(|v| variation_settings(&v)).unwrap_or_default(),
    }
}
