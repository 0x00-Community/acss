use cssparser::{Parser, Token};

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_string};
use crate::properties::CssWide;

const PREDEFINED: &[&str] = &[
    "decimal",
    "decimal-leading-zero",
    "arabic-indic",
    "armenian",
    "upper-armenian",
    "lower-armenian",
    "bengali",
    "cambodian",
    "khmer",
    "cjk-decimal",
    "devanagari",
    "georgian",
    "gujarati",
    "gurmukhi",
    "hebrew",
    "kannada",
    "lao",
    "malayalam",
    "mongolian",
    "myanmar",
    "oriya",
    "persian",
    "lower-roman",
    "upper-roman",
    "tamil",
    "telugu",
    "thai",
    "tibetan",
    "lower-alpha",
    "lower-latin",
    "upper-alpha",
    "upper-latin",
    "lower-greek",
    "hiragana",
    "hiragana-iroha",
    "katakana",
    "katakana-iroha",
    "disc",
    "circle",
    "square",
    "disclosure-open",
    "disclosure-closed",
    "cjk-earthly-branch",
    "cjk-heavenly-stem",
    "japanese-informal",
    "japanese-formal",
    "korean-hangul-formal",
    "korean-hanja-informal",
    "korean-hanja-formal",
    "simp-chinese-informal",
    "simp-chinese-formal",
    "trad-chinese-informal",
    "trad-chinese-formal",
    "ethiopic-numeric",
    "cjk-ideographic",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SymbolsKind {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Fixed,
}

impl SymbolsKind {
    fn keyword(self) -> &'static str {
        match self {
            SymbolsKind::Cyclic => "cyclic",
            SymbolsKind::Numeric => "numeric",
            SymbolsKind::Alphabetic => "alphabetic",
            SymbolsKind::Symbolic => "symbolic",
            SymbolsKind::Fixed => "fixed",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ListStyleType {
    None,
    Name(Box<str>),
    String(String),
    Symbols(SymbolsKind, Vec<String>),
}

pub fn counter_style_name(ident: &str) -> Option<Box<str>> {
    let lower = ident.to_ascii_lowercase();
    if lower == "none" || lower == "default" || CssWide::from_ident(&lower).is_some() {
        return None;
    }
    Some(if PREDEFINED.contains(&lower.as_str()) { lower.into() } else { ident.into() })
}

fn symbols(input: &mut Parser) -> PResult<ListStyleType> {
    let kind = input
        .try_parse(|i| -> PResult<SymbolsKind> {
            let ident = i.expect_ident()?.to_ascii_lowercase();
            Ok(match ident.as_str() {
                "cyclic" => SymbolsKind::Cyclic,
                "numeric" => SymbolsKind::Numeric,
                "alphabetic" => SymbolsKind::Alphabetic,
                "symbolic" => SymbolsKind::Symbolic,
                "fixed" => SymbolsKind::Fixed,
                _ => return invalid(),
            })
        })
        .unwrap_or(SymbolsKind::Symbolic);
    let mut list = Vec::new();
    while let Ok(s) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
        if list.len() == crate::limits::LIST_SYMBOLS {
            return invalid();
        }
        list.push(s);
    }
    input.expect_exhausted()?;
    let needed = if matches!(kind, SymbolsKind::Numeric | SymbolsKind::Alphabetic) { 2 } else { 1 };
    if list.len() < needed {
        return invalid();
    }
    Ok(ListStyleType::Symbols(kind, list))
}

impl ListStyleType {
    pub fn parse_not_none(input: &mut Parser) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::QuotedString(s) => Ok(ListStyleType::String(s.as_ref().to_owned())),
            Token::Ident(ref ident) => match counter_style_name(ident) {
                Some(name) => Ok(ListStyleType::Name(name)),
                None => invalid(),
            },
            Token::Function(ref name) if name.eq_ignore_ascii_case("symbols") => input.parse_nested_block(symbols),
            _ => invalid(),
        }
    }
}

impl Parse for ListStyleType {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ListStyleType::None);
        }
        ListStyleType::parse_not_none(input)
    }
}

impl ToCss for ListStyleType {
    fn to_css(&self, dest: &mut String) {
        match self {
            ListStyleType::None => dest.push_str("none"),
            ListStyleType::Name(name) => {
                let _ = cssparser::serialize_identifier(name, dest);
            }
            ListStyleType::String(s) => write_string(dest, s),
            ListStyleType::Symbols(kind, list) => {
                dest.push_str("symbols(");
                let mut first = true;
                if *kind != SymbolsKind::Symbolic {
                    dest.push_str(kind.keyword());
                    first = false;
                }
                for s in list {
                    if !first {
                        dest.push(' ');
                    }
                    first = false;
                    write_string(dest, s);
                }
                dest.push(')');
            }
        }
    }
}

impl ToComputed for ListStyleType {
    type Computed = ListStyleType;
    fn to_computed(&self, _cx: &Context) -> ListStyleType {
        self.clone()
    }
}

resolved_as_computed!(ListStyleType);
