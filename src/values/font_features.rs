use cssparser::Parser;

use super::number::{IntegerOrCalc, NumberOrCalc};
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_number, write_string};
use crate::limits;
use crate::properties::CssWide;

fn keyword(input: &mut Parser) -> PResult<String> {
    Ok(input.expect_ident()?.to_ascii_lowercase())
}

fn tag(input: &mut Parser) -> PResult<Box<str>> {
    let text = input.expect_string()?.clone();
    if text.len() == 4 && text.bytes().all(|b| (0x20..=0x7e).contains(&b)) { Ok(text.as_ref().into()) } else { invalid() }
}

#[derive(Clone, PartialEq, Debug)]
pub enum SettingsOf<V> {
    Normal,
    List(Vec<(Box<str>, V)>),
}

fn settings<V>(input: &mut Parser, mut value: impl FnMut(&mut Parser) -> PResult<V>) -> PResult<SettingsOf<V>> {
    if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        return Ok(SettingsOf::Normal);
    }
    let mut count = 0usize;
    let list = input.parse_comma_separated(|i| {
        count = count.saturating_add(1);
        if count > limits::FONT_SETTINGS {
            return invalid();
        }
        let tag = tag(i)?;
        Ok((tag, value(i)?))
    })?;
    Ok(SettingsOf::List(list))
}

fn sorted<V: Clone>(list: &[(Box<str>, V)]) -> Vec<(Box<str>, V)> {
    let mut last: std::collections::BTreeMap<&str, &V> = std::collections::BTreeMap::new();
    for (tag, value) in list {
        last.insert(tag, value);
    }
    last.into_iter().map(|(tag, value)| (tag.into(), value.clone())).collect()
}

fn write_settings<V>(dest: &mut String, value: &SettingsOf<V>, mut write: impl FnMut(&mut String, &V)) {
    match value {
        SettingsOf::Normal => dest.push_str("normal"),
        SettingsOf::List(list) => {
            for (i, (tag, v)) in list.iter().enumerate() {
                if i > 0 {
                    dest.push_str(", ");
                }
                write_string(dest, tag);
                write(dest, v);
            }
        }
    }
}

pub type FontFeatureSettings = SettingsOf<IntegerOrCalc>;
#[derive(Clone, PartialEq, Debug)]
pub struct ComputedFontFeatureSettings(pub SettingsOf<i32>);

impl Parse for FontFeatureSettings {
    fn parse(input: &mut Parser) -> PResult<Self> {
        settings(input, |i| {
            if let Ok(on) = i.try_parse(|i| match keyword(i)?.as_str() {
                "on" => Ok(1),
                "off" => Ok(0),
                _ => invalid(),
            }) {
                return Ok(IntegerOrCalc::Value(on));
            }
            match i.try_parse(IntegerOrCalc::parse) {
                Ok(IntegerOrCalc::Value(v)) if v < 0 => invalid(),
                Ok(v) => Ok(v),
                Err(_) => Ok(IntegerOrCalc::Value(1)),
            }
        })
    }
}

impl ToCss for FontFeatureSettings {
    fn to_css(&self, dest: &mut String) {
        write_settings(dest, self, |dest, v| {
            if *v != IntegerOrCalc::Value(1) {
                dest.push(' ');
                v.to_css(dest);
            }
        });
    }
}

impl ToComputed for FontFeatureSettings {
    type Computed = ComputedFontFeatureSettings;
    fn to_computed(&self, cx: &Context) -> ComputedFontFeatureSettings {
        ComputedFontFeatureSettings(match self {
            SettingsOf::Normal => SettingsOf::Normal,
            SettingsOf::List(list) => {
                let computed: Vec<(Box<str>, i32)> = list.iter().map(|(tag, v)| (tag.clone(), v.compute(cx).max(0))).collect();
                SettingsOf::List(sorted(&computed))
            }
        })
    }
}

impl ToCss for ComputedFontFeatureSettings {
    fn to_css(&self, dest: &mut String) {
        write_settings(dest, &self.0, |dest, v| {
            if *v != 1 {
                dest.push(' ');
                dest.push_str(&v.to_string());
            }
        });
    }
}

pub type FontVariationSettings = SettingsOf<NumberOrCalc>;
#[derive(Clone, PartialEq, Debug)]
pub struct ComputedFontVariationSettings(pub SettingsOf<f32>);

impl Parse for FontVariationSettings {
    fn parse(input: &mut Parser) -> PResult<Self> {
        settings(input, |i| NumberOrCalc::parse_with(i, super::calc::Accept::Number))
    }
}

impl ToCss for FontVariationSettings {
    fn to_css(&self, dest: &mut String) {
        write_settings(dest, self, |dest, v| {
            dest.push(' ');
            v.to_css(dest);
        });
    }
}

impl ToComputed for FontVariationSettings {
    type Computed = ComputedFontVariationSettings;
    fn to_computed(&self, cx: &Context) -> ComputedFontVariationSettings {
        ComputedFontVariationSettings(match self {
            SettingsOf::Normal => SettingsOf::Normal,
            SettingsOf::List(list) => {
                let computed: Vec<(Box<str>, f32)> = list.iter().map(|(tag, v)| (tag.clone(), finite(v.compute(cx)))).collect();
                SettingsOf::List(sorted(&computed))
            }
        })
    }
}

impl ToCss for ComputedFontVariationSettings {
    fn to_css(&self, dest: &mut String) {
        write_settings(dest, &self.0, |dest, v| {
            dest.push(' ');
            write_number(dest, *v);
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontVariantLigatures {
    Normal,
    None,
    Some { common: Option<bool>, discretionary: Option<bool>, historical: Option<bool>, contextual: Option<bool> },
}

impl Parse for FontVariantLigatures {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(FontVariantLigatures::Normal);
        }
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(FontVariantLigatures::None);
        }
        let mut slots: [Option<bool>; 4] = [None; 4];
        let mut any = false;
        for _ in 0..4 {
            let found = input.try_parse(|i| -> PResult<(usize, bool)> {
                let word = keyword(i)?;
                let (off, name) = match word.strip_prefix("no-") {
                    Some(rest) => (true, rest),
                    None => (false, word.as_str()),
                };
                let index = match name {
                    "common-ligatures" => 0,
                    "discretionary-ligatures" => 1,
                    "historical-ligatures" => 2,
                    "contextual" => 3,
                    _ => return invalid(),
                };
                if slots.get(index).is_some_and(|s| s.is_some()) { invalid() } else { Ok((index, !off)) }
            });
            let Ok((index, on)) = found else { break };
            if let Some(slot) = slots.get_mut(index) {
                *slot = Some(on);
            }
            any = true;
        }
        if !any {
            return invalid();
        }
        let [common, discretionary, historical, contextual] = slots;
        Ok(FontVariantLigatures::Some { common, discretionary, historical, contextual })
    }
}

impl ToCss for FontVariantLigatures {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontVariantLigatures::Normal => dest.push_str("normal"),
            FontVariantLigatures::None => dest.push_str("none"),
            FontVariantLigatures::Some { common, discretionary, historical, contextual } => {
                let names = ["common-ligatures", "discretionary-ligatures", "historical-ligatures", "contextual"];
                let mut first = true;
                for (value, name) in [common, discretionary, historical, contextual].into_iter().zip(names) {
                    let Some(on) = value else { continue };
                    if !first {
                        dest.push(' ');
                    }
                    first = false;
                    if !on {
                        dest.push_str("no-");
                    }
                    dest.push_str(name);
                }
            }
        }
    }
}

impl ToComputed for FontVariantLigatures {
    type Computed = FontVariantLigatures;
    fn to_computed(&self, _cx: &Context) -> FontVariantLigatures {
        *self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FontVariantEastAsian {
    pub variant: Option<&'static str>,
    pub width: Option<&'static str>,
    pub ruby: bool,
}

impl Parse for FontVariantEastAsian {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut value = FontVariantEastAsian { variant: None, width: None, ruby: false };
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(value);
        }
        let mut any = false;
        for _ in 0..3 {
            let found = input.try_parse(|i| -> PResult<(u8, &'static str)> {
                let word = keyword(i)?;
                let variant = ["jis78", "jis83", "jis90", "jis04", "simplified", "traditional"].into_iter().find(|k| *k == word);
                let width = ["full-width", "proportional-width"].into_iter().find(|k| *k == word);
                match (variant, width, word.as_str()) {
                    (Some(k), _, _) if value.variant.is_none() => Ok((0, k)),
                    (_, Some(k), _) if value.width.is_none() => Ok((1, k)),
                    (_, _, "ruby") if !value.ruby => Ok((2, "ruby")),
                    _ => invalid(),
                }
            });
            match found {
                Ok((0, k)) => value.variant = Some(k),
                Ok((1, k)) => value.width = Some(k),
                Ok(_) => value.ruby = true,
                Err(_) => break,
            }
            any = true;
        }
        if any { Ok(value) } else { invalid() }
    }
}

impl ToCss for FontVariantEastAsian {
    fn to_css(&self, dest: &mut String) {
        let parts: Vec<&str> = [self.variant, self.width, self.ruby.then_some("ruby")].into_iter().flatten().collect();
        if parts.is_empty() {
            dest.push_str("normal");
        } else {
            dest.push_str(&parts.join(" "));
        }
    }
}

impl ToComputed for FontVariantEastAsian {
    type Computed = FontVariantEastAsian;
    fn to_computed(&self, _cx: &Context) -> FontVariantEastAsian {
        *self
    }
}

const ALTERNATES: [(&str, bool); 6] =
    [("stylistic", false), ("styleset", true), ("character-variant", true), ("swash", false), ("ornaments", false), ("annotation", false)];

#[derive(Clone, PartialEq, Debug, Default)]
pub struct FontVariantAlternates {
    pub historical_forms: bool,
    pub functions: [Option<Vec<Box<str>>>; 6],
}

impl Parse for FontVariantAlternates {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut value = FontVariantAlternates::default();
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(value);
        }
        let mut any = false;
        let mut names = 0usize;
        for _ in 0..7 {
            if !value.historical_forms && input.try_parse(|i| i.expect_ident_matching("historical-forms")).is_ok() {
                value.historical_forms = true;
                any = true;
                continue;
            }
            let found = input.try_parse(|i| -> PResult<(usize, Vec<Box<str>>)> {
                let name = i.expect_function()?.to_ascii_lowercase();
                let Some(index) = ALTERNATES.iter().position(|(n, _)| *n == name) else { return invalid() };
                let many = ALTERNATES.get(index).is_some_and(|(_, many)| *many);
                if value.functions.get(index).is_some_and(|f| f.is_some()) {
                    return invalid();
                }
                let idents = i.parse_nested_block(|i| {
                    let list = i.parse_comma_separated(|i| {
                        names = names.saturating_add(1);
                        if names > limits::FONT_SETTINGS {
                            return invalid();
                        }
                        let ident = i.expect_ident()?.clone();
                        if CssWide::from_ident(&ident).is_some() || ident.eq_ignore_ascii_case("default") {
                            invalid()
                        } else {
                            Ok(Box::<str>::from(ident.as_ref()))
                        }
                    })?;
                    if list.len() > 1 && !many { invalid() } else { Ok(list) }
                })?;
                Ok((index, idents))
            });
            let Ok((index, idents)) = found else { break };
            if let Some(slot) = value.functions.get_mut(index) {
                *slot = Some(idents);
            }
            any = true;
        }
        if any { Ok(value) } else { invalid() }
    }
}

impl ToCss for FontVariantAlternates {
    fn to_css(&self, dest: &mut String) {
        let mut parts: Vec<String> = Vec::new();
        for (i, (name, _)) in ALTERNATES.iter().enumerate() {
            if i == 1 && self.historical_forms {
                parts.push("historical-forms".to_owned());
            }
            let Some(Some(idents)) = self.functions.get(i) else { continue };
            let mut text = format!("{name}(");
            for (j, ident) in idents.iter().enumerate() {
                if j > 0 {
                    text.push_str(", ");
                }
                let _ = cssparser::serialize_identifier(ident, &mut text);
            }
            text.push(')');
            parts.push(text);
        }
        if parts.is_empty() {
            dest.push_str("normal");
        } else {
            dest.push_str(&parts.join(" "));
        }
    }
}

impl ToComputed for FontVariantAlternates {
    type Computed = FontVariantAlternates;
    fn to_computed(&self, _cx: &Context) -> FontVariantAlternates {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum AdjustOf<N> {
    FromFont,
    Number(N),
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontSizeAdjustOf<N> {
    None,
    Metric(&'static str, AdjustOf<N>),
}

pub type FontSizeAdjust = FontSizeAdjustOf<NumberOrCalc>;
pub type ComputedFontSizeAdjust = FontSizeAdjustOf<f32>;

impl Parse for FontSizeAdjust {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(FontSizeAdjustOf::None);
        }
        let metric = input
            .try_parse(|i| {
                let word = keyword(i)?;
                ["ex-height", "cap-height", "ch-width", "ic-width", "ic-height"]
                    .into_iter()
                    .find(|k| *k == word)
                    .ok_or_else(|| cssparser::ParseError::custom(()))
            })
            .unwrap_or("ex-height");
        if input.try_parse(|i| i.expect_ident_matching("from-font")).is_ok() {
            return Ok(FontSizeAdjustOf::Metric(metric, AdjustOf::FromFont));
        }
        match NumberOrCalc::parse_with(input, super::calc::Accept::Number)? {
            NumberOrCalc::Value(v) if v < 0.0 => invalid(),
            n => Ok(FontSizeAdjustOf::Metric(metric, AdjustOf::Number(n))),
        }
    }
}

impl<N: ToCss> ToCss for FontSizeAdjustOf<N> {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontSizeAdjustOf::None => dest.push_str("none"),
            FontSizeAdjustOf::Metric(metric, value) => {
                if *metric != "ex-height" {
                    dest.push_str(metric);
                    dest.push(' ');
                }
                match value {
                    AdjustOf::FromFont => dest.push_str("from-font"),
                    AdjustOf::Number(n) => n.to_css(dest),
                }
            }
        }
    }
}

impl ToComputed for FontSizeAdjust {
    type Computed = ComputedFontSizeAdjust;
    fn to_computed(&self, cx: &Context) -> ComputedFontSizeAdjust {
        match self {
            FontSizeAdjustOf::None => FontSizeAdjustOf::None,
            FontSizeAdjustOf::Metric(metric, AdjustOf::FromFont) => FontSizeAdjustOf::Metric(metric, AdjustOf::Number(from_font(metric, cx))),
            FontSizeAdjustOf::Metric(metric, AdjustOf::Number(n)) => FontSizeAdjustOf::Metric(metric, AdjustOf::Number(finite(n.compute(cx)).max(0.0))),
        }
    }
}

fn from_font(metric: &str, cx: &Context) -> f32 {
    cx.note(super::Uses::FONT.union(super::Uses::METRICS));
    let size = cx.font_size;
    let m = cx.metrics.map(|get| get(super::font::MetricsOf::OwnUnadjusted)).unwrap_or_default();
    let (measured, fallback) = match metric {
        "cap-height" => (m.cap_height, 0.7),
        "ch-width" => (m.zero_advance, 0.5),
        "ic-width" => (m.ic_width, 1.0),
        "ic-height" => (m.ic_height, 1.0),
        _ => (m.x_height, 0.5),
    };
    match measured {
        Some(v) if size > 0.0 => finite(v / size).max(0.0),
        _ => fallback,
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontPaletteOf<P> {
    Normal,
    Light,
    Dark,
    Named(Box<str>),
    Mix(Box<super::color::Mix<FontPaletteOf<P>, P>>),
}

pub type FontPalette = FontPaletteOf<super::color::Pct>;
pub type ComputedFontPalette = FontPaletteOf<f32>;

impl Parse for FontPalette {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_function_matching("palette-mix")).is_ok() {
            return input.parse_nested_block(|i| Ok(FontPaletteOf::Mix(Box::new(super::color::Mix::parse_with(i, FontPalette::parse)?))));
        }
        let ident = input.expect_ident()?.clone();
        if ident.starts_with("--") {
            return Ok(FontPalette::Named(ident.as_ref().into()));
        }
        Ok(match ident.to_ascii_lowercase().as_str() {
            "normal" => FontPaletteOf::Normal,
            "light" => FontPaletteOf::Light,
            "dark" => FontPaletteOf::Dark,
            _ => return invalid(),
        })
    }
}

impl<P> FontPaletteOf<P> {
    fn mixes(&self) -> usize {
        match self {
            FontPaletteOf::Mix(of) => of.items.iter().map(|(palette, _)| palette.mixes()).fold(1, usize::saturating_add),
            FontPaletteOf::Normal | FontPaletteOf::Light | FontPaletteOf::Dark | FontPaletteOf::Named(_) => 0,
        }
    }
}

impl super::animate::Animated for FontPalette {
    fn animate(
        a: &ComputedFontPalette,
        b: &ComputedFontPalette,
        procedure: super::animate::Procedure,
        _: &super::animate::AnimateContext,
    ) -> Result<ComputedFontPalette, super::animate::NotAnimatable> {
        let progress = match procedure {
            super::animate::Procedure::Interpolate { progress } => progress as f32,
            super::animate::Procedure::Add | super::animate::Procedure::Accumulate { .. } => return Ok(b.clone()),
        };
        if a == b || progress <= 0.0 {
            return Ok(a.clone());
        }
        if progress >= 1.0 {
            return Ok(b.clone());
        }
        if a.mixes().saturating_add(b.mixes()) >= limits::COLOR_INTERPOLATIONS {
            return Err(super::animate::NotAnimatable);
        }
        let share = progress * 100.0;
        Ok(FontPaletteOf::Mix(Box::new(super::color::Mix {
            space: super::color::Space::Oklab,
            hue: super::color::HueMethod::Shorter,
            items: vec![(a.clone(), Some(100.0 - share)), (b.clone(), Some(share))],
        })))
    }
}

impl<P: super::color::mix::Percent> ToCss for FontPaletteOf<P> {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontPaletteOf::Normal => dest.push_str("normal"),
            FontPaletteOf::Light => dest.push_str("light"),
            FontPaletteOf::Dark => dest.push_str("dark"),
            FontPaletteOf::Named(name) => {
                let _ = cssparser::serialize_identifier(name, dest);
            }
            FontPaletteOf::Mix(m) => m.write_as("palette-mix", dest),
        }
    }
}

impl ToComputed for FontPalette {
    type Computed = ComputedFontPalette;
    fn to_computed(&self, cx: &Context) -> ComputedFontPalette {
        match self {
            FontPaletteOf::Normal => FontPaletteOf::Normal,
            FontPaletteOf::Light => FontPaletteOf::Light,
            FontPaletteOf::Dark => FontPaletteOf::Dark,
            FontPaletteOf::Named(name) => FontPaletteOf::Named(name.clone()),
            FontPaletteOf::Mix(m) => FontPaletteOf::Mix(Box::new(super::color::Mix {
                space: m.space,
                hue: m.hue,
                items: m.items.iter().map(|(p, pct)| (p.to_computed(cx), pct.as_ref().map(|pct| pct.compute(cx)))).collect(),
            })),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontLanguageOverride {
    Normal,
    Tag(Box<str>),
}

impl Parse for FontLanguageOverride {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(FontLanguageOverride::Normal);
        }
        let text = input.expect_string()?.clone();
        if text.is_empty() || text.len() > 4 || !text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
            return invalid();
        }
        Ok(FontLanguageOverride::Tag(text.trim_end_matches(' ').into()))
    }
}

impl ToCss for FontLanguageOverride {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontLanguageOverride::Normal => dest.push_str("normal"),
            FontLanguageOverride::Tag(tag) => write_string(dest, tag),
        }
    }
}

impl ToComputed for FontLanguageOverride {
    type Computed = FontLanguageOverride;
    fn to_computed(&self, _cx: &Context) -> FontLanguageOverride {
        self.clone()
    }
}

resolved_as_computed!(
    ComputedFontFeatureSettings,
    ComputedFontVariationSettings,
    FontVariantLigatures,
    FontVariantEastAsian,
    FontVariantAlternates,
    ComputedFontSizeAdjust,
    FontPalette,
    FontLanguageOverride
);
super::resolved_as_computed!(ComputedFontPalette);
