use crate::hash::FastMap;
use crate::limits;
use crate::stylesheets::{OtherKind, OtherRule, font_palette};
use crate::values::Context;
use crate::values::color::{AbsoluteColor, mix};
use crate::values::font_features::{ComputedFontPalette, FontPaletteOf, FontVariantAlternates};

const FEATURE_BLOCKS: [&str; 6] = ["stylistic", "styleset", "character-variant", "swash", "ornaments", "annotation"];

const STYLE_SETS: u32 = 20;

const CHARACTER_VARIANTS: u32 = 99;

type FeatureValues = [FastMap<Box<str>, Vec<u32>>; 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BasePalette {
    Light,
    Dark,
    Index(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaletteRule {
    families: Vec<Box<str>>,
    base: BasePalette,
    overrides: Vec<(u32, AbsoluteColor)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FontPaletteColors {
    pub light: bool,
    pub dark: bool,
    pub colors: Vec<AbsoluteColor>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FontRule {
    Features { families: Vec<Box<str>>, values: Vec<(usize, Box<str>, Vec<u32>)> },
    Palette { name: Box<str>, rule: PaletteRule },
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FontRules {
    features: FastMap<Box<str>, FeatureValues>,
    palettes: FastMap<Box<str>, Vec<PaletteRule>>,
    count: usize,
}

impl FontRule {
    pub fn of(rule: &OtherRule, cx: &Context) -> Option<FontRule> {
        let text = |name: &str| rule.descriptors.get(name).map(|d| &*d.value);
        match rule.kind {
            OtherKind::FontFeatureValues => {
                let families = font_palette::family_names(&rule.prelude)?;
                let mut values = Vec::new();
                for (block, descriptors) in &rule.feature_values {
                    let Some(at) = FEATURE_BLOCKS.iter().position(|name| **name == **block) else { continue };
                    for descriptor in descriptors.iter() {
                        let numbers = descriptor.value.split(' ').filter_map(|n| n.parse().ok()).collect();
                        values.push((at, descriptor.name.clone(), numbers));
                    }
                }
                Some(FontRule::Features { families, values })
            }
            OtherKind::FontPaletteValues => {
                let families = font_palette::family_names(text("font-family")?)?;
                let base = text("base-palette").and_then(|value| font_palette::base_palette(value, cx)).unwrap_or(BasePalette::Index(0));
                let overrides = text("override-colors").and_then(|value| font_palette::override_colors(value, cx)).unwrap_or_default();
                Some(FontRule::Palette { name: rule.prelude.clone(), rule: PaletteRule { families, base, overrides } })
            }
            _ => None,
        }
    }
}

impl FontRules {
    pub(crate) fn add(&mut self, rule: FontRule) {
        if self.count >= limits::RULES {
            return;
        }
        self.count += 1;
        match rule {
            FontRule::Features { families, values } => {
                for family in families {
                    let known = self.features.entry(family).or_default();
                    for (at, name, numbers) in &values {
                        if let Some(block) = known.get_mut(*at) {
                            block.insert(name.clone(), numbers.clone());
                        }
                    }
                }
            }
            FontRule::Palette { name, rule } => self.palettes.entry(name).or_default().push(rule),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn alternates(&self, value: &FontVariantAlternates, family: &str) -> Vec<([u8; 4], u32)> {
        let mut out = Vec::new();
        if value.historical_forms {
            out.push((*b"hist", 1));
        }
        let Some(known) = self.features.get(family.to_lowercase().as_str()) else { return out };
        for (at, (names, block)) in value.functions.iter().zip(known).enumerate() {
            for name in names.iter().flatten() {
                let mut ident = String::new();
                crate::values::write_ident(&mut ident, name);
                let Some(numbers) = block.get(ident.as_str()) else { continue };
                let first = numbers.first().copied().unwrap_or(0);
                match at {
                    0 => out.push((*b"salt", first)),
                    1 => out.extend(numbers.iter().filter_map(|n| Some((numbered(*b"ss", *n, STYLE_SETS)?, 1)))),
                    2 => out.extend(numbered(*b"cv", first, CHARACTER_VARIANTS).map(|tag| (tag, numbers.get(1).copied().unwrap_or(1)))),
                    3 => out.extend([(*b"swsh", first), (*b"cswh", first)]),
                    4 => out.push((*b"ornm", first)),
                    _ => out.push((*b"nalt", first)),
                }
            }
        }
        out
    }

    pub fn palette(&self, value: &ComputedFontPalette, family: &str, font: &[FontPaletteColors]) -> Option<Vec<AbsoluteColor>> {
        self.palette_in(value, &family.to_lowercase(), font, 0)
    }

    fn palette_in(&self, value: &ComputedFontPalette, family: &str, font: &[FontPaletteColors], depth: usize) -> Option<Vec<AbsoluteColor>> {
        let base = |base: BasePalette| match base {
            BasePalette::Light => font.iter().find(|p| p.light),
            BasePalette::Dark => font.iter().find(|p| p.dark),
            BasePalette::Index(at) => font.get(at as usize),
        };
        let normal = || font.first();
        match value {
            FontPaletteOf::Normal => normal().map(|p| p.colors.clone()),
            FontPaletteOf::Light => base(BasePalette::Light).or_else(normal).map(|p| p.colors.clone()),
            FontPaletteOf::Dark => base(BasePalette::Dark).or_else(normal).map(|p| p.colors.clone()),
            FontPaletteOf::Named(name) => {
                let rule = self.palettes.get(name).and_then(|rules| rules.iter().rev().find(|rule| rule.families.iter().any(|f| **f == *family)));
                let Some(rule) = rule else { return normal().map(|p| p.colors.clone()) };
                let mut colors = base(rule.base).or_else(normal)?.colors.clone();
                for (at, color) in &rule.overrides {
                    if let Some(slot) = colors.get_mut(*at as usize) {
                        *slot = *color;
                    }
                }
                Some(colors)
            }
            FontPaletteOf::Mix(of) => {
                if depth > limits::PARSE_NESTING as usize {
                    return None;
                }
                let palettes: Vec<(Vec<AbsoluteColor>, Option<f32>)> =
                    of.items.iter().map(|(item, share)| Some((self.palette_in(item, family, font, depth + 1)?, *share))).collect::<Option<_>>()?;
                let count = palettes.iter().map(|(colors, _)| colors.len()).min()?;
                let mixed = (0..count).map(|at| {
                    let colors: Vec<(AbsoluteColor, Option<f32>)> = palettes.iter().filter_map(|(colors, share)| Some((*colors.get(at)?, *share))).collect();
                    mix::mix(of.space, of.hue, &colors)
                });
                Some(mixed.collect())
            }
        }
    }
}

fn numbered(tag: [u8; 2], number: u32, most: u32) -> Option<[u8; 4]> {
    if number == 0 || number > most {
        return None;
    }
    let [a, b] = tag;
    Some([a, b, b'0' + (number / 10) as u8, b'0' + (number % 10) as u8])
}
