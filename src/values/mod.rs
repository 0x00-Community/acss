pub mod align;
pub mod anchor;
pub mod angle;
pub mod animate;
pub mod animation;
pub mod background;
pub mod border;
pub mod border_image;
pub mod calc;
pub mod calc_size;
pub mod color;
pub mod columns;
pub mod content;
pub mod decoration;
pub mod display;
pub mod easing;
pub mod effects;
pub mod flex;
pub mod font;
pub mod font_features;
pub mod gaps;
pub mod gradient;
pub mod grid;
pub mod image;
pub mod inline;
pub mod length;
pub(crate) mod leniency;
pub mod list;
pub mod mask;
pub mod misc;
pub mod number;
pub mod outline;
pub mod random;
pub mod scroll;
pub mod shape;
pub mod svg;
pub mod text;
pub mod transform;
pub mod ui;

use std::cell::Cell;

use cssparser::{ParseError, Parser};

pub use align::{AlignContent, AlignItems, AlignSelf, JustifyContent, JustifyItems, JustifySelf};
pub use anchor::{AnchorName, NameScope, PositionAnchor, PositionArea, PositionTryFallbacks, PositionVisibility};
pub use animation::{
    AnimationDurations, AnimationNames, Compositions, Delays, Directions, Durations, Easings, FillModes, IterationCounts, PlayStates, RangeEnds, RangeStarts,
    Timelines, TransitionBehaviors, TransitionProperties,
};
pub use background::{Attachments, BlendModes, Clips, Origins, PositionsX, PositionsY, Repeats, Sizes};
pub use border::LineWidth;
pub use border_image::{BorderImageOutset, BorderImageRepeat, BorderImageSlice, BorderImageWidth};
pub use color::{AbsoluteColor, Color, ComputedColor, ForegroundColor};
pub use columns::{ColumnCount, ColumnWidth, PositiveInteger};
pub use content::{Content, CounterIncrement, CounterReset, CounterSet, Quotes};
pub use decoration::{Corner, CornerShape, DecorationLine, Thickness};
pub use display::Display;
pub use effects::{BoxShadow, ClipRect, Contain, Filter, ScrollbarColor, ScrollbarGutter, TextShadow};
pub use flex::{AspectRatio, FlexBasis, FlexWrap, Gap, Integer, NonNegativeNumber};
pub use font::{FontFamily, FontSettings, FontSize, FontStyle, FontWeight, FontWidth, LineHeight, MathDepth};
pub use font_features::{
    FontFeatureSettings, FontLanguageOverride, FontPalette, FontSizeAdjust, FontVariantAlternates, FontVariantEastAsian, FontVariantLigatures,
    FontVariationSettings,
};
pub use gaps::{InsetValue, LineColorList, LineStyleList, LineWidthList};
pub use grid::{GridAutoFlow, GridLanesDirection, GridLine, GridTemplate, GridTemplateAreas, TrackSizes};
pub use image::{Image, Images};
pub use inline::{
    BlockStepSize, HangingPunctuation, HyphenateLimitChars, InitialLetter, InitialLetterAlign, InitialLetterWrap, MarginTrim, Page, ScrollMarkerGroup,
    TextAutospace, TextBoxEdge, TextDecorationSkipSpaces,
};
pub use length::{Inset, LengthPercentage, Margin, MaxSize, Padding, Size};
pub(crate) use leniency::Leniency;
pub use list::ListStyleType;
pub use mask::{Composites, MaskClips, MaskModes, MaskOrigins, MaskPositionsX, MaskPositionsY};
pub use misc::{
    BlockEllipsis, BorderClip, DynamicRangeLimit, FitTolerance, HyphenateLimitLines, ImageResolution, MaxLines, PathLength, RubyPosition, TextAlignAll,
    TextCombineUpright, TextFit, ViewTransitionGroup, WordSpaceTransform,
};
pub use number::{Opacity, ZIndex};
pub use outline::{AutoColor, CaretColor, OutlineColor, OutlineOffset};
pub use scroll::{ScrollMargin, ScrollPadding, ScrollSnapAlign, ScrollSnapType, TimelineAxes, TimelineNames, ViewInsets};
pub use shape::{BorderShape, ClipPath, ObjectViewBox, OffsetAnchor, OffsetDistance, OffsetPath, OffsetPosition, OffsetRotate, ShapeOutside};
pub use svg::{BaselineShift, Coordinate, DashArray, Paint, PaintOrder, PathData, Radius, StrokeDashoffset, StrokeWidth, UrlOrNone};
pub use text::{
    HyphenateCharacter, LetterSpacing, TextEmphasisPosition, TextEmphasisStyle, TextIndent, TextOverflow, TextSizeAdjust, TextTransform, TextUnderlinePosition,
    WordSpacing,
};
pub use text::{TextDecorationInset, TextJustify, WhiteSpaceTrim};
pub use transform::{Perspective, PositionPair, Rotate, Scale, Transform, TransformOrigin, Translate};
pub use ui::{
    BorderSpacing, ColorScheme, ContainIntrinsic, ContainerName, ContainerType, Cursor, FontVariantNumeric, OverflowClipMargin, PageColorSchemes, TabSize,
    TouchAction, WillChange, Zoom,
};
pub use ui::{ObjectFit, ViewTransitionClass, ViewTransitionName};

pub type PResult<T> = Result<T, ParseError<()>>;

pub fn invalid<T>() -> PResult<T> {
    Err(ParseError::custom(()))
}

pub trait Parse: Sized {
    fn parse(input: &mut Parser) -> PResult<Self>;
}

pub trait ParseAnchored: Sized {
    fn parse_anchored(input: &mut Parser, anchors: calc::Anchors) -> PResult<Self>;
    fn anchor_unresolvable(&self, cx: &Context) -> bool;
}

pub trait ToCss {
    fn to_css(&self, dest: &mut String);

    fn css(&self) -> String {
        let mut s = String::new();
        self.to_css(&mut s);
        s
    }
}

pub trait ToComputed {
    type Computed;
    fn to_computed(&self, cx: &Context) -> Self::Computed;
}

pub trait ToResolved {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Device {
    pub width: f32,
    pub height: f32,
    pub dppx: f32,
    pub dark: bool,
    pub reduced_motion: bool,
    pub more_contrast: bool,
    pub print: bool,
    pub hover: bool,
    pub fine_pointer: bool,
    pub reduced_transparency: bool,
    pub accent: Option<[u8; 3]>,
    pub color_gamut: ColorGamut,
    pub high_dynamic_range: bool,
    pub page_color_schemes: PageColorSchemes,
    pub fonts: FontSettings,
}

impl Device {
    pub fn is_dark(&self, scheme: &ColorScheme) -> bool {
        match scheme {
            ColorScheme::Normal => self.page_color_schemes.is_dark(self.dark),
            named => named.is_dark(self.dark),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum ColorGamut {
    #[default]
    Srgb,
    P3,
    Rec2020,
}

impl ColorGamut {
    pub fn keyword(self) -> &'static str {
        match self {
            ColorGamut::Srgb => "srgb",
            ColorGamut::P3 => "p3",
            ColorGamut::Rec2020 => "rec2020",
        }
    }

    pub fn from_keyword(keyword: &str) -> Option<Self> {
        [ColorGamut::Srgb, ColorGamut::P3, ColorGamut::Rec2020].into_iter().find(|g| g.keyword() == keyword)
    }
}

impl Default for Device {
    fn default() -> Self {
        Device {
            width: 800.0,
            height: 600.0,
            dppx: 1.0,
            dark: false,
            reduced_motion: false,
            more_contrast: false,
            print: false,
            hover: true,
            fine_pointer: true,
            reduced_transparency: false,
            accent: None,
            color_gamut: ColorGamut::Srgb,
            high_dynamic_range: false,
            page_color_schemes: PageColorSchemes::default(),
            fonts: FontSettings::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Uses(u16);

impl Uses {
    pub const FONT: Uses = Uses(1);
    pub const ROOT_FONT: Uses = Uses(1 << 1);
    pub const VIEWPORT: Uses = Uses(1 << 2);
    pub const CONTAINER: Uses = Uses(1 << 3);
    pub const LINE_HEIGHT: Uses = Uses(1 << 4);
    pub const COLOR_SCHEME: Uses = Uses(1 << 5);
    pub const SIBLINGS: Uses = Uses(1 << 6);
    pub const PARENT_RESET: Uses = Uses(1 << 7);
    pub const ATTR: Uses = Uses(1 << 8);
    pub const ENV: Uses = Uses(1 << 9);
    pub const METRICS: Uses = Uses(1 << 10);
    pub const MEDIA: Uses = Uses(1 << 11);
    pub const ANCHORS: Uses = Uses(1 << 12);

    pub fn contains(self, other: Uses) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn union(self, other: Uses) -> Uses {
        Uses(self.0 | other.0)
    }

    pub fn intersects(self, other: Uses) -> bool {
        self.0 & other.0 != 0
    }
}

pub struct Context<'a> {
    pub device: &'a Device,
    pub font_size: f32,
    pub parent_font_size: f32,
    pub root_font_size: f32,
    pub em: f32,
    pub parent_em: f32,
    pub rem: f32,
    pub line_height: font::ComputedLineHeight,
    pub parent_line_height: font::ComputedLineHeight,
    pub root_line_height: font::ComputedLineHeight,
    pub for_font_size: bool,
    pub for_line_height: bool,
    pub is_root: bool,
    pub dark: bool,
    pub parent_color: AbsoluteColor,
    pub font: font::FontContext,
    pub uses: Cell<Uses>,
    pub base: Cell<Option<&'a url::Url>>,
    pub metrics: Option<&'a dyn Fn(font::MetricsOf) -> font::FontMetrics>,
    pub siblings: Option<&'a dyn Fn() -> (u32, u32)>,
    pub random: Option<&'a dyn Fn(random::RandomName) -> f64>,
    pub axes: crate::properties::WritingAxes,
    pub container: Option<&'a dyn Fn(bool) -> Option<f32>>,
    pub anchors: Option<&'a crate::anchoring::Anchoring<'a>>,
}

impl Context<'_> {
    pub fn note(&self, uses: Uses) {
        self.uses.set(self.uses.get().union(uses));
    }

    pub fn em(&self) -> f32 {
        self.note(Uses::FONT);
        if self.for_font_size { self.parent_em } else { self.em }
    }

    pub fn lh(&self) -> f32 {
        self.note(Uses::LINE_HEIGHT);
        if self.for_line_height || self.for_font_size {
            self.line_height_px(self.parent_line_height, self.parent_font_size, font::MetricsOf::Parent)
        } else {
            self.line_height_px(self.line_height, self.font_size, font::MetricsOf::Own)
        }
    }

    pub fn rlh(&self) -> f32 {
        self.note(Uses::LINE_HEIGHT.union(Uses::ROOT_FONT));
        if self.is_root && (self.for_line_height || self.for_font_size) {
            return self.lh();
        }
        self.line_height_px(self.root_line_height, self.root_font_size, font::MetricsOf::Root)
    }

    fn line_height_px(&self, line_height: font::ComputedLineHeight, font_size: f32, which: font::MetricsOf) -> f32 {
        match line_height {
            font::ComputedLineHeight::Normal => {
                self.note(Uses::METRICS.union(if which == font::MetricsOf::Root { Uses::ROOT_FONT } else { Uses::FONT }));
                self.metrics.and_then(|get| get(which).line_spacing).unwrap_or(font_size * font::NORMAL_LINE_HEIGHT)
            }
            other => other.px(font_size),
        }
    }

    pub fn font_metrics(&self, root: bool) -> font::FontMetrics {
        self.note(Uses::METRICS.union(if root { Uses::ROOT_FONT } else { Uses::FONT }));
        let which = match (root, self.for_font_size) {
            (true, _) => font::MetricsOf::Root,
            (false, true) => font::MetricsOf::Parent,
            (false, false) => font::MetricsOf::Own,
        };
        self.metrics.map(|get| get(which)).unwrap_or_default()
    }

    pub(crate) fn parent_font_metrics(&self) -> font::FontMetrics {
        self.note(Uses::METRICS.union(Uses::FONT));
        self.metrics.map(|get| get(font::MetricsOf::Parent)).unwrap_or_default()
    }
}

pub struct ResolveContext<'a> {
    pub color: &'a AbsoluteColor,
    pub font_size: f32,
}

pub fn length_limit(dppx: f32) -> f32 {
    if dppx.is_finite() && dppx > 0.0 { crate::limits::LENGTH / dppx } else { crate::limits::LENGTH }
}

pub fn finite(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else if v == f32::INFINITY {
        f32::MAX
    } else if v == f32::NEG_INFINITY {
        f32::MIN
    } else {
        v
    }
}

pub fn write_number(dest: &mut String, v: f32) {
    write_with(dest, v, true);
}

pub fn write_decimal(dest: &mut String, v: f32) {
    write_with(dest, v, false);
}

fn write_with(dest: &mut String, v: f32, exponents: bool) {
    let v = finite(v);
    if v == 0.0 {
        dest.push('0');
        return;
    }
    let sci = format!("{:.5e}", f64::from(v));
    let Some((mantissa, exp)) = sci.split_once('e') else {
        dest.push_str(&sci);
        return;
    };
    let Ok(exp) = exp.parse::<i32>() else {
        dest.push_str(&sci);
        return;
    };
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mantissa),
    };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if exponents && !(-6..21).contains(&exp) {
        let significant = digits.trim_end_matches('0');
        let (first, rest) = significant.split_at(significant.len().min(1));
        if negative {
            dest.push('-');
        }
        dest.push_str(first);
        if !rest.is_empty() {
            dest.push('.');
            dest.push_str(rest);
        }
        dest.push('e');
        if exp > 0 {
            dest.push('+');
        }
        dest.push_str(&exp.to_string());
        return;
    }
    let point = exp.saturating_add(1);
    let mut out = String::new();
    if point <= 0 {
        out.push_str("0.");
        for _ in 0..point.unsigned_abs() {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let point = usize::try_from(point).unwrap_or(usize::MAX);
        if point >= digits.len() {
            out.push_str(&digits);
            for _ in digits.len()..point {
                out.push('0');
            }
        } else {
            let (int, frac) = digits.split_at(point);
            out.push_str(int);
            out.push('.');
            out.push_str(frac);
        }
    }
    if out.contains('.') {
        while out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
    if out == "0" {
        dest.push('0');
        return;
    }
    if negative {
        dest.push('-');
    }
    dest.push_str(&out);
}

pub fn number_css(v: f32) -> String {
    let mut s = String::new();
    write_number(&mut s, v);
    s
}

pub fn write_ident(dest: &mut String, ident: &str) {
    let _ = cssparser::serialize_identifier(ident, dest);
}

pub fn write_string(dest: &mut String, text: &str) {
    let _ = cssparser::serialize_string(text, dest);
}

macro_rules! resolved_as_computed {
    ($($t:ty),* $(,)?) => {
        $(impl $crate::values::ToResolved for $t {
            fn to_resolved(&self, _cx: &$crate::values::ResolveContext, dest: &mut String) {
                $crate::values::ToCss::to_css(self, dest);
            }
        })*
    };
}
pub(crate) use resolved_as_computed;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_six_significant_digits() {
        let cases: &[(f32, &str)] = &[
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (0.5, "0.5"),
            (-2.0, "-2"),
            (1.0 / 3.0, "0.333333"),
            (1.0 / 7.0, "0.142857"),
            (133.795_28, "133.795"),
            (90.000_2, "90.0002"),
            (100.0, "100"),
            (1_234_567.0, "1234570"),
            (0.000_001_5, "0.0000015"),
            (0.000_001, "0.000001"),
            (1e-9, "1e-9"),
            (1.748_46e-7, "1.74846e-7"),
            (-2.5e-8, "-2.5e-8"),
            (123_456_789_012.0, "123457000000"),
            (1e21, "1e+21"),
            (3e38, "3e+38"),
            (f32::NAN, "0"),
            (12.5, "12.5"),
        ];
        for (v, want) in cases {
            assert_eq!(number_css(*v), *want, "{v}");
        }
    }
}
