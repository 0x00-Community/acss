use std::sync::Arc;

use cssparser::{Parser, Token};

use crate::properties::keywords::{TextOrientation, WritingMode};

use super::calc::{Accept, ComputedLp, Unit, is_math_function, parse_math_function};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, invalid, resolved_as_computed, write_number};

pub const MEDIUM: f32 = 16.0;
pub const MONOSPACE_MEDIUM: f32 = 13.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FontContext {
    pub parent_weight: f32,
    pub parent_size: ComputedFontSize,
    pub parent_monospace: bool,
    pub monospace: bool,
    pub parent_math_depth: i32,
    pub parent_math_compact: bool,
    pub math_depth: i32,
    pub quirks: bool,
}

impl FontContext {
    pub fn initial(fonts: &FontSettings) -> FontContext {
        FontContext { parent_size: ComputedFontSize::initial(fonts), ..FontContext::default() }
    }
}

impl Default for FontContext {
    fn default() -> Self {
        FontContext {
            parent_weight: 400.0,
            parent_size: ComputedFontSize::INITIAL,
            parent_monospace: false,
            monospace: false,
            parent_math_depth: 0,
            parent_math_compact: false,
            math_depth: 0,
            quirks: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FontSettings {
    pub medium: f32,
    pub monospace_medium: f32,
    pub minimum_logical: f32,
}

impl Default for FontSettings {
    fn default() -> Self {
        FontSettings { medium: MEDIUM, monospace_medium: MONOSPACE_MEDIUM, minimum_logical: 0.0 }
    }
}

impl FontSettings {
    fn medium(&self, monospace: bool) -> f32 {
        super::finite(if monospace { self.monospace_medium } else { self.medium }).max(0.0)
    }

    fn minimum(&self) -> f32 {
        super::finite(self.minimum_logical).max(0.0)
    }

    fn monospace_scale(&self) -> f32 {
        let (medium, monospace) = (self.medium(false), self.medium(true));
        if medium > 0.0 && monospace > 0.0 { monospace / medium } else { 1.0 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct FontFace {
    pub family: FontFamily,
    pub weight: f32,
    pub style: ComputedFontStyle,
    pub width: f32,
    pub variations: Vec<(Box<str>, f32)>,
    pub size_adjust: Option<(&'static str, f32)>,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct FontMetrics {
    pub line_spacing: Option<f32>,
    pub x_height: Option<f32>,
    pub zero_advance: Option<f32>,
    pub cap_height: Option<f32>,
    pub ic_width: Option<f32>,
    pub zero_height: Option<f32>,
    pub ic_height: Option<f32>,
    pub script_scales: Option<[f32; 2]>,
}

impl FontMetrics {
    pub(crate) fn along_lines(mut self, size: f32, mode: WritingMode, orientation: TextOrientation) -> FontMetrics {
        let mixes = matches!(mode, WritingMode::VerticalRl | WritingMode::VerticalLr);
        if mixes && orientation == TextOrientation::Upright {
            self.zero_advance = self.zero_height.or(self.zero_advance).or(Some(size));
        }
        if mixes && orientation != TextOrientation::Sideways {
            self.ic_width = self.ic_height.or(self.ic_width);
        }
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MetricsOf {
    Own,
    OwnUnadjusted,
    Parent,
    Root,
}

pub type MetricsQuery<'a> = &'a dyn Fn(&FontFace, f32) -> Option<FontMetrics>;

const LARGER: f32 = 1.2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AbsoluteSize {
    XxSmall,
    XSmall,
    Small,
    Medium,
    Large,
    XLarge,
    XxLarge,
    XxxLarge,
}

impl AbsoluteSize {
    const ALL: [(AbsoluteSize, &'static str); 8] = [
        (AbsoluteSize::XxSmall, "xx-small"),
        (AbsoluteSize::XSmall, "x-small"),
        (AbsoluteSize::Small, "small"),
        (AbsoluteSize::Medium, "medium"),
        (AbsoluteSize::Large, "large"),
        (AbsoluteSize::XLarge, "x-large"),
        (AbsoluteSize::XxLarge, "xx-large"),
        (AbsoluteSize::XxxLarge, "xxx-large"),
    ];

    const STANDARD: [[f32; 8]; 8] = [
        [9.0, 9.0, 9.0, 9.0, 11.0, 14.0, 18.0, 27.0],
        [9.0, 9.0, 9.0, 10.0, 12.0, 15.0, 20.0, 30.0],
        [9.0, 9.0, 10.0, 11.0, 13.0, 17.0, 22.0, 33.0],
        [9.0, 9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 36.0],
        [9.0, 10.0, 12.0, 13.0, 16.0, 20.0, 26.0, 39.0],
        [9.0, 10.0, 12.0, 14.0, 17.0, 21.0, 28.0, 42.0],
        [9.0, 10.0, 13.0, 15.0, 18.0, 23.0, 30.0, 45.0],
        [9.0, 10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0],
    ];

    const QUIRKS: [[f32; 8]; 8] = [
        [9.0, 9.0, 9.0, 9.0, 11.0, 14.0, 18.0, 28.0],
        [9.0, 9.0, 9.0, 10.0, 12.0, 15.0, 20.0, 31.0],
        [9.0, 9.0, 9.0, 11.0, 13.0, 17.0, 22.0, 34.0],
        [9.0, 9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 37.0],
        [9.0, 9.0, 10.0, 13.0, 16.0, 20.0, 26.0, 40.0],
        [9.0, 9.0, 11.0, 14.0, 17.0, 21.0, 28.0, 42.0],
        [9.0, 10.0, 12.0, 15.0, 17.0, 23.0, 30.0, 45.0],
        [9.0, 10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0],
    ];

    const FACTORS: [f32; 8] = [0.6, 0.75, 0.89, 1.0, 1.2, 1.5, 2.0, 3.0];

    fn from_ident(ident: &str) -> Option<AbsoluteSize> {
        AbsoluteSize::ALL.iter().find(|(_, n)| ident.eq_ignore_ascii_case(n)).map(|(s, _)| *s)
    }

    pub fn px(self, monospace: bool) -> f32 {
        self.px_with(&FontSettings::default(), monospace, false)
    }

    pub fn px_with(self, fonts: &FontSettings, monospace: bool, quirks: bool) -> f32 {
        let medium = fonts.medium(monospace);
        let column = AbsoluteSize::ALL.iter().position(|(s, _)| *s == self).unwrap_or(3);
        let table = if quirks { &AbsoluteSize::QUIRKS } else { &AbsoluteSize::STANDARD };
        let row = (9u8..=16).position(|m| f32::from(m) == medium).and_then(|row| table.get(row));
        match row.and_then(|row| row.get(column)) {
            Some(px) => *px,
            None => (AbsoluteSize::FACTORS.get(column).unwrap_or(&1.0) * medium).max(fonts.minimum().max(1.0)),
        }
    }

    fn name(self) -> &'static str {
        AbsoluteSize::ALL.iter().find(|(s, _)| *s == self).map_or("medium", |(_, n)| n)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontSize {
    Absolute(AbsoluteSize),
    Larger,
    Smaller,
    Math,
    Lp(LengthPercentage),
}

impl Parse for FontSize {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(lp) = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, true)) {
            return Ok(FontSize::Lp(lp));
        }
        let ident = input.expect_ident()?.clone();
        if let Some(abs) = AbsoluteSize::from_ident(&ident) {
            return Ok(FontSize::Absolute(abs));
        }
        Ok(match ident.to_ascii_lowercase().as_str() {
            "larger" => FontSize::Larger,
            "smaller" => FontSize::Smaller,
            "-webkit-xxx-large" => FontSize::Absolute(AbsoluteSize::XxxLarge),
            "math" => FontSize::Math,
            _ => return invalid(),
        })
    }
}

impl ToCss for FontSize {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontSize::Absolute(a) => dest.push_str(a.name()),
            FontSize::Larger => dest.push_str("larger"),
            FontSize::Smaller => dest.push_str("smaller"),
            FontSize::Math => dest.push_str("math"),
            FontSize::Lp(lp) => lp.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedFontSize {
    pub px: f32,
    pub specified: f32,
    pub keyword: Option<AbsoluteSize>,
    pub relative: bool,
}

impl ComputedFontSize {
    pub const INITIAL: ComputedFontSize = ComputedFontSize { px: MEDIUM, specified: MEDIUM, keyword: Some(AbsoluteSize::Medium), relative: true };

    pub fn initial(fonts: &FontSettings) -> ComputedFontSize {
        let medium = AbsoluteSize::Medium;
        ComputedFontSize::of(medium.px_with(fonts, false, false), Some(medium), true, fonts)
    }

    fn of(specified: f32, keyword: Option<AbsoluteSize>, relative: bool, fonts: &FontSettings) -> ComputedFontSize {
        let specified = super::finite(specified).max(0.0);
        let px = if relative && specified > 0.0 { specified.max(fonts.minimum()) } else { specified };
        ComputedFontSize { px, specified, keyword, relative }
    }

    pub(crate) fn rebased(self, cx: &FontContext, fonts: &FontSettings) -> ComputedFontSize {
        if cx.parent_monospace == cx.monospace || !self.relative {
            return self;
        }
        let specified = match self.keyword {
            Some(k) => k.px_with(fonts, cx.monospace, cx.quirks),
            None if cx.monospace => self.specified * fonts.monospace_scale(),
            None => self.specified / fonts.monospace_scale(),
        };
        ComputedFontSize::of(specified, self.keyword, self.relative, fonts)
    }
}

impl ToComputed for FontSize {
    type Computed = ComputedFontSize;
    fn to_computed(&self, cx: &Context) -> ComputedFontSize {
        let fonts = &cx.device.fonts;
        let parent = cx.parent_em;
        let inherited = cx.font.parent_size.relative;
        let (px, keyword, relative) = match self {
            FontSize::Absolute(a) => (a.px_with(fonts, cx.font.monospace, cx.font.quirks), Some(*a), true),
            FontSize::Larger => (parent * LARGER, None, inherited),
            FontSize::Smaller => (parent / LARGER, None, inherited),
            FontSize::Math => {
                let depths = (cx.font.parent_math_depth, cx.font.math_depth);
                let of_font = (depths.0 != depths.1).then(|| cx.parent_font_metrics().script_scales);
                (parent * math_scale(depths, of_font.flatten()), None, inherited)
            }
            FontSize::Lp(lp) => {
                cx.note(super::Uses::FONT);
                let relative = matches!(lp, LengthPercentage::Percentage(_) | LengthPercentage::Length(_, Unit::Em)) && inherited;
                (lp.compute(cx, Range::NonNegative).resolve(parent), None, relative)
            }
        };
        let size = ComputedFontSize::of(px, keyword, relative, fonts);
        if keyword.is_some() { size } else { size.rebased(&cx.font, fonts) }
    }
}

impl ToCss for ComputedFontSize {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.px);
        dest.push_str("px");
    }
}

resolved_as_computed!(ComputedFontSize);

#[derive(Clone, PartialEq, Debug)]
pub enum LineHeight {
    Normal,
    Number(NumberOrCalc),
    Lp(LengthPercentage),
}

impl Parse for LineHeight {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(LineHeight::Normal);
        }
        let start = input.state();
        if let Ok(Token::Number { value, .. }) = input.next().cloned() {
            if value < 0.0 {
                return invalid();
            }
            return Ok(LineHeight::Number(NumberOrCalc::Value(value)));
        }
        input.reset(&start);
        if let Ok(Token::Function(name)) = input.next().cloned()
            && is_math_function(&name)
            && let Ok(calc) = input.try_parse(|i| parse_math_function(i, &name, Accept::NumberOfLengthPercentages))
        {
            return Ok(LineHeight::Number(NumberOrCalc::Calc(Box::new(calc))));
        }
        input.reset(&start);
        Ok(LineHeight::Lp(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl ToCss for LineHeight {
    fn to_css(&self, dest: &mut String) {
        match self {
            LineHeight::Normal => dest.push_str("normal"),
            LineHeight::Number(n) => n.to_css(dest),
            LineHeight::Lp(lp) => lp.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedLineHeight {
    Normal,
    Number(f32),
    Length(f32),
}

pub const NORMAL_LINE_HEIGHT: f32 = 1.2;

impl ComputedLineHeight {
    pub fn px(self, font_size: f32) -> f32 {
        match self {
            ComputedLineHeight::Normal => font_size * NORMAL_LINE_HEIGHT,
            ComputedLineHeight::Number(n) => font_size * n,
            ComputedLineHeight::Length(l) => l,
        }
    }
}

impl ToComputed for LineHeight {
    type Computed = ComputedLineHeight;
    fn to_computed(&self, cx: &Context) -> ComputedLineHeight {
        match self {
            LineHeight::Normal => ComputedLineHeight::Normal,
            LineHeight::Number(NumberOrCalc::Calc(calc)) if calc.has_percentage() => {
                cx.note(super::Uses::FONT);
                ComputedLineHeight::Number(super::finite(calc.compute_number_against(cx, cx.font_size)).max(0.0))
            }
            LineHeight::Number(n) => ComputedLineHeight::Number(super::finite(n.compute(cx)).max(0.0)),
            LineHeight::Lp(lp) => {
                let v = match lp.compute(cx, Range::NonNegative) {
                    ComputedLp::Px(v) => v,
                    other => {
                        cx.note(super::Uses::FONT);
                        other.resolve(cx.font_size)
                    }
                };
                ComputedLineHeight::Length(super::finite(v).max(0.0))
            }
        }
    }
}

impl ToCss for ComputedLineHeight {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedLineHeight::Normal => dest.push_str("normal"),
            ComputedLineHeight::Number(n) => write_number(dest, *n),
            ComputedLineHeight::Length(l) => {
                write_number(dest, *l);
                dest.push_str("px");
            }
        }
    }
}

impl ToResolved for ComputedLineHeight {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match self {
            ComputedLineHeight::Normal => dest.push_str("normal"),
            other => {
                write_number(dest, other.px(cx.font_size));
                dest.push_str("px");
            }
        }
    }
}

const GENERICS: &[&str] = &[
    "serif",
    "sans-serif",
    "cursive",
    "fantasy",
    "monospace",
    "system-ui",
    "math",
    "emoji",
    "fangsong",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
];

#[derive(Clone, PartialEq, Debug)]
pub enum Family {
    Generic(&'static str),
    Named(Arc<str>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct FontFamily(pub Arc<[Family]>);

impl FontFamily {
    pub fn is_monospace(&self) -> bool {
        matches!(&*self.0, [Family::Generic("monospace")])
    }
}

fn is_generic_family(word: &str) -> bool {
    GENERICS.iter().any(|g| word.eq_ignore_ascii_case(g))
}

fn is_excluded_ident(word: &str) -> bool {
    ["inherit", "initial", "unset", "revert", "revert-layer", "revert-rule", "default"].iter().any(|k| word.eq_ignore_ascii_case(k))
}

fn is_reserved_family_word(word: &str) -> bool {
    is_generic_family(word) || is_excluded_ident(word)
}

fn plain_ident(word: &str) -> bool {
    let mut s = String::new();
    super::write_ident(&mut s, word);
    s == word
}

impl Parse for FontFamily {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let families = input.parse_comma_separated(|i| {
            if let Ok(name) = i.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
                return Ok(Family::Named(Arc::from(name)));
            }
            let first = i.expect_ident()?.as_ref().to_owned();
            let mut words = vec![first];
            while let Ok(w) = i.try_parse(|i| i.expect_ident().map(|s| s.as_ref().to_owned())) {
                words.push(w);
            }
            if let [only] = words.as_slice() {
                if let Some(g) = GENERICS.iter().find(|g| only.eq_ignore_ascii_case(g)) {
                    return Ok(Family::Generic(g));
                }
                if is_reserved_family_word(only) {
                    return invalid();
                }
            } else if words.first().is_some_and(|w| is_generic_family(w)) {
                return invalid();
            }
            Ok(Family::Named(Arc::from(words.join(" "))))
        })?;
        Ok(FontFamily(Arc::from(families)))
    }
}

impl ToCss for FontFamily {
    fn to_css(&self, dest: &mut String) {
        for (i, f) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            match f {
                Family::Generic(g) => dest.push_str(g),
                Family::Named(name) => {
                    let words: Vec<&str> = name.split(' ').collect();
                    let reparses = match words.as_slice() {
                        [only] => !is_reserved_family_word(only),
                        [first, ..] => !is_generic_family(first),
                        [] => false,
                    };
                    let as_idents = !name.is_empty() && words.iter().all(|w| !w.is_empty() && plain_ident(w)) && reparses;
                    if as_idents {
                        dest.push_str(name);
                    } else {
                        super::write_string(dest, name);
                    }
                }
            }
        }
    }
}

impl ToComputed for FontFamily {
    type Computed = FontFamily;
    fn to_computed(&self, _cx: &Context) -> FontFamily {
        self.clone()
    }
}

resolved_as_computed!(FontFamily);

#[derive(Clone, PartialEq, Debug)]
pub enum FontWeight {
    Normal,
    Bold,
    Bolder,
    Lighter,
    Number(NumberOrCalc),
}

impl Parse for FontWeight {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(ident) = input.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
            return Ok(match ident.as_str() {
                "normal" => FontWeight::Normal,
                "bold" => FontWeight::Bold,
                "bolder" => FontWeight::Bolder,
                "lighter" => FontWeight::Lighter,
                _ => return invalid(),
            });
        }
        let n = NumberOrCalc::parse_with(input, Accept::Number)?;
        if let NumberOrCalc::Value(v) = n
            && !(1.0..=1000.0).contains(&v)
        {
            return invalid();
        }
        Ok(FontWeight::Number(n))
    }
}

impl ToCss for FontWeight {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontWeight::Normal => dest.push_str("normal"),
            FontWeight::Bold => dest.push_str("bold"),
            FontWeight::Bolder => dest.push_str("bolder"),
            FontWeight::Lighter => dest.push_str("lighter"),
            FontWeight::Number(n) => n.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedFontWeight(pub f32);

impl ToComputed for FontWeight {
    type Computed = ComputedFontWeight;
    fn to_computed(&self, cx: &Context) -> ComputedFontWeight {
        let parent = cx.font.parent_weight;
        let w = match self {
            FontWeight::Normal => 400.0,
            FontWeight::Bold => 700.0,
            FontWeight::Bolder => {
                if parent < 350.0 {
                    400.0
                } else if parent < 550.0 {
                    700.0
                } else if parent < 900.0 {
                    900.0
                } else {
                    parent
                }
            }
            FontWeight::Lighter => {
                if parent < 100.0 {
                    parent
                } else if parent < 550.0 {
                    100.0
                } else if parent < 750.0 {
                    400.0
                } else {
                    700.0
                }
            }
            FontWeight::Number(n) => n.compute(cx),
        };
        ComputedFontWeight(super::finite(w).clamp(1.0, 1000.0))
    }
}

impl ToCss for ComputedFontWeight {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
    }
}

resolved_as_computed!(ComputedFontWeight);

#[derive(Clone, PartialEq, Debug)]
pub enum FontStyle {
    Normal,
    Italic,
    Oblique(Option<AngleOrCalc>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum AngleOrCalc {
    Value(f32, Unit),
    Calc(Box<super::calc::Calc>),
}

impl AngleOrCalc {
    fn degrees(&self, cx: &Context) -> f32 {
        match self {
            AngleOrCalc::Value(v, u) => super::calc::Leaf { value: *v, unit: *u }.degrees(),
            AngleOrCalc::Calc(c) => match c.compute(cx) {
                super::calc::Node::Leaf(l) => l.degrees(),
                _ => 0.0,
            },
        }
    }
}

impl Parse for FontStyle {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let ident = input.expect_ident()?.to_ascii_lowercase();
        match ident.as_str() {
            "normal" => Ok(FontStyle::Normal),
            "italic" => Ok(FontStyle::Italic),
            "oblique" => {
                let angle = input.try_parse(|i| -> PResult<AngleOrCalc> {
                    let token = i.next()?.clone();
                    match token {
                        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
                            Some(u) if u.base() == Some(super::calc::Base::Angle) => {
                                let deg = super::calc::Leaf { value, unit: u }.degrees();
                                if (-90.0..=90.0).contains(&deg) { Ok(AngleOrCalc::Value(value, u)) } else { invalid() }
                            }
                            _ => invalid(),
                        },
                        Token::Number { value, .. } if super::Leniency::current() == super::Leniency::SvgNumbers && (-90.0..=90.0).contains(&value) => {
                            Ok(AngleOrCalc::Value(value, Unit::Deg))
                        }
                        Token::Function(ref name) if is_math_function(name) => {
                            let name = name.to_string();
                            Ok(AngleOrCalc::Calc(Box::new(parse_math_function(i, &name, Accept::Angle)?)))
                        }
                        _ => invalid(),
                    }
                });
                match angle {
                    Ok(AngleOrCalc::Value(0.0, _)) => Ok(FontStyle::Normal),
                    Ok(a) => Ok(FontStyle::Oblique(Some(a))),
                    Err(_) => Ok(FontStyle::Oblique(None)),
                }
            }
            _ => invalid(),
        }
    }
}

impl ToCss for FontStyle {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontStyle::Normal => dest.push_str("normal"),
            FontStyle::Italic => dest.push_str("italic"),
            FontStyle::Oblique(None) => dest.push_str("oblique"),
            FontStyle::Oblique(Some(a)) => {
                dest.push_str("oblique ");
                match a {
                    AngleOrCalc::Value(v, u) => {
                        write_number(dest, *v);
                        dest.push_str(u.name());
                    }
                    AngleOrCalc::Calc(c) => c.to_css(dest),
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedFontStyle {
    Normal,
    Italic,
    Oblique(Option<f32>),
}

impl ToComputed for FontStyle {
    type Computed = ComputedFontStyle;
    fn to_computed(&self, cx: &Context) -> ComputedFontStyle {
        match self {
            FontStyle::Normal => ComputedFontStyle::Normal,
            FontStyle::Italic => ComputedFontStyle::Italic,
            FontStyle::Oblique(None) => ComputedFontStyle::Oblique(None),
            FontStyle::Oblique(Some(a)) => {
                let deg = super::finite(a.degrees(cx)).clamp(-90.0, 90.0);
                if deg == 0.0 { ComputedFontStyle::Normal } else { ComputedFontStyle::Oblique(Some(deg)) }
            }
        }
    }
}

impl ToCss for ComputedFontStyle {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedFontStyle::Normal => dest.push_str("normal"),
            ComputedFontStyle::Italic => dest.push_str("italic"),
            ComputedFontStyle::Oblique(None) => dest.push_str("oblique"),
            ComputedFontStyle::Oblique(Some(d)) => {
                dest.push_str("oblique ");
                write_number(dest, *d);
                dest.push_str("deg");
            }
        }
    }
}

resolved_as_computed!(ComputedFontStyle);

pub const WIDTH_KEYWORDS: [(&str, f32); 9] = [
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

#[derive(Clone, PartialEq, Debug)]
pub enum FontWidth {
    Keyword(&'static str, f32),
    Percent(NumberOrCalc),
}

impl Parse for FontWidth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(ident) = input.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
            return match WIDTH_KEYWORDS.iter().find(|(k, _)| *k == ident) {
                Some((k, v)) => Ok(FontWidth::Keyword(k, *v)),
                None => invalid(),
            };
        }
        let token = input.next()?.clone();
        match token {
            Token::Percentage { unit_value, .. } if unit_value >= 0.0 => Ok(FontWidth::Percent(NumberOrCalc::Value(unit_value * 100.0))),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(FontWidth::Percent(NumberOrCalc::Calc(Box::new(parse_math_function(input, &name, Accept::Percentage)?))))
            }
            _ => invalid(),
        }
    }
}

impl ToCss for FontWidth {
    fn to_css(&self, dest: &mut String) {
        match self {
            FontWidth::Keyword(k, _) => dest.push_str(k),
            FontWidth::Percent(NumberOrCalc::Value(v)) => {
                write_number(dest, *v);
                dest.push('%');
            }
            FontWidth::Percent(n) => n.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedFontWidth(pub f32);

impl ToComputed for FontWidth {
    type Computed = ComputedFontWidth;
    fn to_computed(&self, cx: &Context) -> ComputedFontWidth {
        let v = match self {
            FontWidth::Keyword(_, v) => *v,
            FontWidth::Percent(NumberOrCalc::Value(v)) => *v,
            FontWidth::Percent(NumberOrCalc::Calc(c)) => match c.compute_keeping_percentages(cx) {
                super::calc::Node::Leaf(l) => l.value,
                _ => 100.0,
            },
        };
        ComputedFontWidth(super::finite(v).max(0.0))
    }
}

impl ToCss for ComputedFontWidth {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push('%');
    }
}

resolved_as_computed!(ComputedFontWidth);

pub const MATH_SCALE_DOWN: f32 = 0.71;

#[derive(Clone, PartialEq, Debug)]
pub enum MathDepth {
    AutoAdd,
    Add(super::number::IntegerOrCalc),
    Set(super::number::IntegerOrCalc),
}

impl Parse for MathDepth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto-add")).is_ok() {
            return Ok(MathDepth::AutoAdd);
        }
        if input.try_parse(|i| i.expect_function_matching("add")).is_ok() {
            return input.parse_nested_block(|i| {
                let n = super::number::IntegerOrCalc::parse(i)?;
                i.expect_exhausted()?;
                Ok(MathDepth::Add(n))
            });
        }
        Ok(MathDepth::Set(super::number::IntegerOrCalc::parse(input)?))
    }
}

impl ToCss for MathDepth {
    fn to_css(&self, dest: &mut String) {
        match self {
            MathDepth::AutoAdd => dest.push_str("auto-add"),
            MathDepth::Add(n) => {
                dest.push_str("add(");
                n.to_css(dest);
                dest.push(')');
            }
            MathDepth::Set(n) => n.to_css(dest),
        }
    }
}

impl ToComputed for MathDepth {
    type Computed = super::flex::ComputedInteger;
    fn to_computed(&self, cx: &Context) -> super::flex::ComputedInteger {
        let parent = cx.font.parent_math_depth;
        super::flex::ComputedInteger(match self {
            MathDepth::AutoAdd if cx.font.parent_math_compact => parent.saturating_add(1),
            MathDepth::AutoAdd => parent,
            MathDepth::Add(n) => parent.saturating_add(n.compute(cx)),
            MathDepth::Set(n) => n.compute(cx),
        })
    }
}

pub fn math_scale((parent_depth, depth): (i32, i32), of_font: Option<[f32; 2]>) -> f32 {
    let [script, script_script] = of_font.unwrap_or([MATH_SCALE_DOWN, MATH_SCALE_DOWN * MATH_SCALE_DOWN]);
    let (low, high) = (parent_depth.min(depth), parent_depth.max(depth));
    let (of_font, steps) = match (low, high) {
        (..=0, 2..) => (script_script, 2),
        (1, 2..) => (script_script / script, 1),
        (..=0, 1) => (script, 1),
        _ => (1.0, 0),
    };
    let rest = (i64::from(high) - i64::from(low) - steps).min(i64::from(i16::MAX)) as i32;
    let smaller = of_font * MATH_SCALE_DOWN.powi(rest);
    super::finite(if depth < parent_depth { 1.0 / smaller } else { smaller })
}
