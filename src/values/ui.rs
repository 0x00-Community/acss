use cssparser::{Parser, Token};

use super::calc::{Accept, ComputedLp};
use super::image::{ComputedImage, Image, ImageOf};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_number};
use crate::limits;
use crate::properties::CssWide;

#[derive(Clone, PartialEq, Debug)]
pub enum ColorScheme {
    Normal,
    List { names: Vec<Box<str>>, only: bool },
}

impl ColorScheme {
    pub fn is_dark(&self, prefers_dark: bool) -> bool {
        PageColorSchemes::of(self).is_dark(prefers_dark)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct PageColorSchemes {
    pub light: bool,
    pub dark: bool,
    pub only: bool,
}

impl PageColorSchemes {
    pub fn from_meta(content: &str) -> Option<PageColorSchemes> {
        if CssWide::from_ident(content.trim_ascii()).is_some() {
            return Some(PageColorSchemes::default());
        }
        Parser::new(content).parse_entirely(ColorScheme::parse).ok().map(|scheme| PageColorSchemes::of(&scheme))
    }

    fn of(scheme: &ColorScheme) -> PageColorSchemes {
        let ColorScheme::List { names, only } = scheme else { return PageColorSchemes::default() };
        let has = |name: &str| names.iter().any(|n| &**n == name);
        PageColorSchemes { light: has("light"), dark: has("dark"), only: *only }
    }

    pub(super) fn is_dark(self, prefers_dark: bool) -> bool {
        self.dark && (prefers_dark || !self.light)
    }
}

impl Parse for ColorScheme {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(ColorScheme::Normal);
        }
        let only_first = input.try_parse(|i| i.expect_ident_matching("only")).is_ok();
        let mut names = Vec::new();
        let mut only_last = false;
        while let Ok(ident) = input.try_parse(|i| i.expect_ident().map(|s| s.as_ref().to_owned())) {
            let lower = ident.to_ascii_lowercase();
            if lower == "only" {
                if only_first || only_last {
                    return invalid();
                }
                only_last = true;
                continue;
            }
            if only_last || lower == "normal" || lower == "default" || CssWide::from_ident(&lower).is_some() || names.len() == limits::COLOR_SCHEMES {
                return invalid();
            }
            names.push(Box::<str>::from(if matches!(lower.as_str(), "light" | "dark") { lower } else { ident }));
        }
        if names.is_empty() {
            return invalid();
        }
        Ok(ColorScheme::List { names, only: only_first || only_last })
    }
}

impl ToCss for ColorScheme {
    fn to_css(&self, dest: &mut String) {
        match self {
            ColorScheme::Normal => dest.push_str("normal"),
            ColorScheme::List { names, only } => {
                for (i, n) in names.iter().enumerate() {
                    if i > 0 {
                        dest.push(' ');
                    }
                    let _ = cssparser::serialize_identifier(n, dest);
                }
                if *only {
                    dest.push_str(" only");
                }
            }
        }
    }
}

impl ToComputed for ColorScheme {
    type Computed = ColorScheme;
    fn to_computed(&self, _cx: &Context) -> ColorScheme {
        self.clone()
    }
}

resolved_as_computed!(ColorScheme);

const CURSORS: &[&str] = &[
    "auto",
    "default",
    "none",
    "context-menu",
    "help",
    "pointer",
    "progress",
    "wait",
    "cell",
    "crosshair",
    "text",
    "vertical-text",
    "alias",
    "copy",
    "move",
    "no-drop",
    "not-allowed",
    "grab",
    "grabbing",
    "e-resize",
    "n-resize",
    "ne-resize",
    "nw-resize",
    "s-resize",
    "se-resize",
    "sw-resize",
    "w-resize",
    "ew-resize",
    "ns-resize",
    "nesw-resize",
    "nwse-resize",
    "col-resize",
    "row-resize",
    "all-scroll",
    "zoom-in",
    "zoom-out",
];

#[derive(Clone, PartialEq, Debug)]
pub struct CursorImage<I, N = f32> {
    pub image: I,
    pub hotspot: Option<(N, N)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct CursorOf<I, N = f32> {
    pub images: Vec<CursorImage<I, N>>,
    pub keyword: &'static str,
}

pub type Cursor = CursorOf<Image, NumberOrCalc>;
pub type ComputedCursor = CursorOf<ComputedImage>;

impl Parse for Cursor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut images = Vec::new();
        while let Ok(image) = input.try_parse(|i| match Image::parse(i)? {
            image @ (ImageOf::Url(_) | ImageOf::Set(_)) => Ok(image),
            ImageOf::LightDark(light, dark) if [&*light, &*dark].iter().all(|i| matches!(i, ImageOf::Url(_) | ImageOf::Set(_))) => {
                Ok(ImageOf::LightDark(light, dark))
            }
            _ => invalid(),
        }) {
            if images.len() == limits::CURSOR_IMAGES {
                return invalid();
            }
            let hotspot = input
                .try_parse(|i| Ok::<_, cssparser::ParseError<()>>((NumberOrCalc::parse_with(i, Accept::Number)?, NumberOrCalc::parse_with(i, Accept::Number)?)))
                .ok();
            input.expect_comma()?;
            images.push(CursorImage { image, hotspot });
        }
        let ident = input.expect_ident()?.to_ascii_lowercase();
        let ident = match ident.strip_prefix("-webkit-") {
            Some(bare @ ("grab" | "grabbing" | "zoom-in" | "zoom-out")) => bare,
            _ => ident.as_str(),
        };
        match CURSORS.iter().find(|k| **k == ident) {
            Some(keyword) => Ok(CursorOf { images, keyword }),
            None => invalid(),
        }
    }
}

impl<I: ToCss, N: ToCss> ToCss for CursorOf<I, N> {
    fn to_css(&self, dest: &mut String) {
        for image in &self.images {
            image.image.to_css(dest);
            if let Some((x, y)) = &image.hotspot {
                dest.push(' ');
                x.to_css(dest);
                dest.push(' ');
                y.to_css(dest);
            }
            dest.push_str(", ");
        }
        dest.push_str(self.keyword);
    }
}

impl ToComputed for Cursor {
    type Computed = ComputedCursor;
    fn to_computed(&self, cx: &Context) -> ComputedCursor {
        CursorOf {
            images: self
                .images
                .iter()
                .map(|i| CursorImage {
                    image: i.image.to_computed(cx),
                    hotspot: i.hotspot.as_ref().map(|(x, y)| (finite(x.compute(cx)), finite(y.compute(cx)))),
                })
                .collect(),
            keyword: self.keyword,
        }
    }
}

resolved_as_computed!(ComputedCursor);

#[derive(Clone, PartialEq, Debug)]
pub enum TabSizeOf<N, L> {
    Number(N),
    Length(L),
}

pub type TabSize = TabSizeOf<NumberOrCalc, LengthPercentage>;
pub type ComputedTabSize = TabSizeOf<f32, ComputedLp>;

impl Parse for TabSize {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(n) = input.try_parse(|i| NumberOrCalc::parse_with(i, Accept::Number)) {
            if let NumberOrCalc::Value(v) = n
                && v < 0.0
            {
                return invalid();
            }
            return Ok(TabSizeOf::Number(n));
        }
        Ok(TabSizeOf::Length(LengthPercentage::parse_with(input, Range::NonNegative, false)?))
    }
}

impl<N: ToCss, L: ToCss> ToCss for TabSizeOf<N, L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TabSizeOf::Number(n) => n.to_css(dest),
            TabSizeOf::Length(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for TabSize {
    type Computed = ComputedTabSize;
    fn to_computed(&self, cx: &Context) -> ComputedTabSize {
        match self {
            TabSizeOf::Number(n) => TabSizeOf::Number(finite(n.compute(cx)).max(0.0)),
            TabSizeOf::Length(l) => TabSizeOf::Length(l.compute(cx, Range::NonNegative)),
        }
    }
}

resolved_as_computed!(ComputedTabSize);

const NUMERIC: [&[&str]; 5] =
    [&["lining-nums", "oldstyle-nums"], &["proportional-nums", "tabular-nums"], &["diagonal-fractions", "stacked-fractions"], &["ordinal"], &["slashed-zero"]];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FontVariantNumeric(pub [Option<&'static str>; 5]);

impl Parse for FontVariantNumeric {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(FontVariantNumeric([None; 5]));
        }
        let mut slots = [None; 5];
        for _ in 0..slots.len() {
            let found = input.try_parse(|i| -> PResult<(usize, &'static str)> {
                let word = i.expect_ident()?.to_ascii_lowercase();
                let found = NUMERIC.iter().enumerate().find_map(|(i, group)| group.iter().find(|w| **w == word).map(|w| (i, *w)));
                match found {
                    Some((i, w)) if slots.get(i).is_some_and(Option::is_none) => Ok((i, w)),
                    _ => invalid(),
                }
            });
            let Ok((i, w)) = found else { break };
            if let Some(slot) = slots.get_mut(i) {
                *slot = Some(w);
            }
        }
        if slots.iter().all(Option::is_none) { invalid() } else { Ok(FontVariantNumeric(slots)) }
    }
}

impl ToCss for FontVariantNumeric {
    fn to_css(&self, dest: &mut String) {
        let words: Vec<&str> = self.0.iter().flatten().copied().collect();
        dest.push_str(if words.is_empty() { "normal" } else { "" });
        dest.push_str(&words.join(" "));
    }
}

impl ToComputed for FontVariantNumeric {
    type Computed = FontVariantNumeric;
    fn to_computed(&self, _cx: &Context) -> FontVariantNumeric {
        *self
    }
}

resolved_as_computed!(FontVariantNumeric);

#[derive(Clone, PartialEq, Debug)]
pub struct SpacingPairOf<L> {
    pub horizontal: L,
    pub vertical: L,
}

pub type BorderSpacing = SpacingPairOf<LengthPercentage>;
pub type ComputedBorderSpacing = SpacingPairOf<ComputedLp>;

impl Parse for BorderSpacing {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let horizontal = LengthPercentage::parse_with(input, Range::NonNegative, false)?;
        let vertical = input.try_parse(|i| LengthPercentage::parse_with(i, Range::NonNegative, false)).unwrap_or_else(|_| horizontal.clone());
        Ok(SpacingPairOf { horizontal, vertical })
    }
}

impl<L: ToCss + PartialEq> ToCss for SpacingPairOf<L> {
    fn to_css(&self, dest: &mut String) {
        self.horizontal.to_css(dest);
        if self.vertical != self.horizontal {
            dest.push(' ');
            self.vertical.to_css(dest);
        }
    }
}

impl ToComputed for BorderSpacing {
    type Computed = ComputedBorderSpacing;
    fn to_computed(&self, cx: &Context) -> ComputedBorderSpacing {
        SpacingPairOf { horizontal: self.horizontal.compute(cx, Range::NonNegative), vertical: self.vertical.compute(cx, Range::NonNegative) }
    }
}

resolved_as_computed!(ComputedBorderSpacing);

const PAN_X: &[&str] = &["pan-x", "pan-left", "pan-right"];
const PAN_Y: &[&str] = &["pan-y", "pan-up", "pan-down"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchAction {
    Auto,
    None,
    Manipulation,
    Pan { x: Option<&'static str>, y: Option<&'static str>, pinch: bool },
}

impl Parse for TouchAction {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.to_ascii_lowercase();
        match first.as_str() {
            "auto" => return Ok(TouchAction::Auto),
            "none" => return Ok(TouchAction::None),
            "manipulation" => return Ok(TouchAction::Manipulation),
            _ => {}
        }
        let (mut x, mut y, mut pinch) = (None, None, false);
        let mut take = |word: &str| -> bool {
            if let Some(w) = PAN_X.iter().find(|w| **w == word) {
                if x.is_some() {
                    return false;
                }
                x = Some(*w);
            } else if let Some(w) = PAN_Y.iter().find(|w| **w == word) {
                if y.is_some() {
                    return false;
                }
                y = Some(*w);
            } else if word == "pinch-zoom" && !pinch {
                pinch = true;
            } else {
                return false;
            }
            true
        };
        if !take(&first) {
            return invalid();
        }
        while let Ok(word) = input.try_parse(|i| -> PResult<String> {
            let token = i.next()?.clone();
            match token {
                Token::Ident(w) => Ok(w.to_ascii_lowercase()),
                _ => invalid(),
            }
        }) {
            if !take(&word) {
                return invalid();
            }
        }
        Ok(TouchAction::Pan { x, y, pinch })
    }
}

impl ToCss for TouchAction {
    fn to_css(&self, dest: &mut String) {
        match self {
            TouchAction::Auto => dest.push_str("auto"),
            TouchAction::None => dest.push_str("none"),
            TouchAction::Manipulation => dest.push_str("manipulation"),
            TouchAction::Pan { x, y, pinch } => {
                let mut words: Vec<&str> = Vec::new();
                words.extend(x);
                words.extend(y);
                if *pinch {
                    words.push("pinch-zoom");
                }
                dest.push_str(&words.join(" "));
            }
        }
    }
}

impl ToComputed for TouchAction {
    type Computed = TouchAction;
    fn to_computed(&self, _cx: &Context) -> TouchAction {
        *self
    }
}

resolved_as_computed!(TouchAction);

#[derive(Clone, PartialEq, Debug)]
pub enum Zoom {
    Normal,
    Number(NumberOrCalc),
    Percent(LengthPercentage),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedZoom(pub f32);

impl Parse for Zoom {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(Zoom::Normal);
        }
        if let Ok(n) = input.try_parse(|i| NumberOrCalc::parse_with(i, Accept::Number)) {
            return match n {
                NumberOrCalc::Value(v) if v < 0.0 => invalid(),
                n => Ok(Zoom::Number(n)),
            };
        }
        Ok(Zoom::Percent(super::text::percentage(input)?))
    }
}

impl ToCss for Zoom {
    fn to_css(&self, dest: &mut String) {
        match self {
            Zoom::Normal => dest.push_str("normal"),
            Zoom::Number(n) => n.to_css(dest),
            Zoom::Percent(p) => p.to_css(dest),
        }
    }
}

impl ToComputed for Zoom {
    type Computed = ComputedZoom;
    fn to_computed(&self, cx: &Context) -> ComputedZoom {
        let factor = match self {
            Zoom::Normal => 1.0,
            Zoom::Number(n) => finite(n.compute(cx)),
            Zoom::Percent(p) => p.compute(cx, Range::All).resolve(1.0),
        };
        ComputedZoom(if factor > 0.0 { factor } else { 1.0 })
    }
}

impl ToCss for ComputedZoom {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum WillChange {
    Auto,
    Features(Vec<Box<str>>),
}

impl Parse for WillChange {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(WillChange::Auto);
        }
        let mut count = 0usize;
        let features = input.parse_comma_separated(|i| {
            count = count.saturating_add(1);
            if count > limits::WILL_CHANGE {
                return invalid();
            }
            let ident = i.expect_ident()?.clone();
            let reserved = ["will-change", "none", "all", "auto", "default"].iter().any(|r| ident.eq_ignore_ascii_case(r));
            if reserved || CssWide::from_ident(&ident).is_some() { invalid() } else { Ok(Box::from(ident.as_ref())) }
        })?;
        Ok(WillChange::Features(features))
    }
}

impl ToCss for WillChange {
    fn to_css(&self, dest: &mut String) {
        match self {
            WillChange::Auto => dest.push_str("auto"),
            WillChange::Features(features) => {
                for (i, f) in features.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    let _ = cssparser::serialize_identifier(f, dest);
                }
            }
        }
    }
}

impl ToComputed for WillChange {
    type Computed = WillChange;
    fn to_computed(&self, _cx: &Context) -> WillChange {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ContainIntrinsicOf<L> {
    pub auto: bool,
    pub length: Option<L>,
}

pub type ContainIntrinsic = ContainIntrinsicOf<LengthPercentage>;
pub type ComputedContainIntrinsic = ContainIntrinsicOf<super::scroll::Px>;

impl Parse for ContainIntrinsic {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let auto = input.try_parse(|i| i.expect_ident_matching("auto")).is_ok();
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ContainIntrinsicOf { auto, length: None });
        }
        Ok(ContainIntrinsicOf { auto, length: Some(LengthPercentage::parse_with(input, Range::NonNegative, false)?) })
    }
}

impl<L: ToCss> ToCss for ContainIntrinsicOf<L> {
    fn to_css(&self, dest: &mut String) {
        if self.auto {
            dest.push_str("auto ");
        }
        match &self.length {
            Some(l) => l.to_css(dest),
            None => dest.push_str("none"),
        }
    }
}

impl ToComputed for ContainIntrinsic {
    type Computed = ComputedContainIntrinsic;
    fn to_computed(&self, cx: &Context) -> ComputedContainIntrinsic {
        ContainIntrinsicOf { auto: self.auto, length: self.length.as_ref().map(|l| super::scroll::Px(l.compute(cx, Range::NonNegative).resolve(0.0))) }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct OverflowClipMarginOf<L> {
    pub visual: super::background::VisualBox,
    pub offset: L,
    pub zero: bool,
}

pub type OverflowClipMargin = OverflowClipMarginOf<LengthPercentage>;
pub type ComputedOverflowClipMargin = OverflowClipMarginOf<super::scroll::Px>;

impl Parse for OverflowClipMargin {
    fn parse(input: &mut Parser) -> PResult<Self> {
        use super::background::VisualBox;
        let mut visual = None;
        let mut offset = None;
        for _ in 0..2 {
            if visual.is_none()
                && let Ok(v) = input.try_parse(VisualBox::parse)
            {
                visual = Some(v);
                continue;
            }
            if offset.is_none()
                && let Ok(l) = input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, false))
            {
                offset = Some(l);
                continue;
            }
            break;
        }
        if visual.is_none() && offset.is_none() {
            return invalid();
        }
        let offset = offset.unwrap_or_else(LengthPercentage::zero);
        let zero = matches!(offset, LengthPercentage::Length(v, _) if v == 0.0);
        Ok(OverflowClipMarginOf { visual: visual.unwrap_or(VisualBox::PaddingBox), offset, zero })
    }
}

impl<L: ToCss> ToCss for OverflowClipMarginOf<L> {
    fn to_css(&self, dest: &mut String) {
        use super::background::VisualBox;
        if self.visual != VisualBox::PaddingBox {
            self.visual.to_css(dest);
            if self.zero {
                return;
            }
            dest.push(' ');
        }
        self.offset.to_css(dest);
    }
}

impl ToComputed for OverflowClipMargin {
    type Computed = ComputedOverflowClipMargin;
    fn to_computed(&self, cx: &Context) -> ComputedOverflowClipMargin {
        let px = self.offset.compute(cx, Range::All).resolve(0.0);
        OverflowClipMarginOf { visual: self.visual, offset: super::scroll::Px(px), zero: px == 0.0 }
    }
}

resolved_as_computed!(ComputedZoom, WillChange, ComputedContainIntrinsic, ComputedOverflowClipMargin);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ContainerType {
    pub size: Option<bool>,
    pub scroll_state: bool,
    pub anchored: bool,
}

impl Parse for ContainerType {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut value = ContainerType::default();
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(value);
        }
        let mut any = false;
        for _ in 0..3 {
            let found = input.try_parse(|i| -> PResult<u8> {
                match i.expect_ident()?.to_ascii_lowercase().as_str() {
                    "size" if value.size.is_none() => Ok(0),
                    "inline-size" if value.size.is_none() => Ok(1),
                    "scroll-state" if !value.scroll_state => Ok(2),
                    "anchored" if !value.anchored => Ok(3),
                    _ => invalid(),
                }
            });
            match found {
                Ok(0) => value.size = Some(false),
                Ok(1) => value.size = Some(true),
                Ok(2) => value.scroll_state = true,
                Ok(_) => value.anchored = true,
                Err(_) => break,
            }
            any = true;
        }
        if any { Ok(value) } else { invalid() }
    }
}

impl ToCss for ContainerType {
    fn to_css(&self, dest: &mut String) {
        let size = self.size.map(|inline| if inline { "inline-size" } else { "size" });
        let parts: Vec<&str> = [size, self.scroll_state.then_some("scroll-state"), self.anchored.then_some("anchored")].into_iter().flatten().collect();
        dest.push_str(&if parts.is_empty() { "normal".to_owned() } else { parts.join(" ") });
    }
}

impl ToComputed for ContainerType {
    type Computed = ContainerType;
    fn to_computed(&self, _cx: &Context) -> ContainerType {
        *self
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ContainerName(pub Vec<Box<str>>);

impl Parse for ContainerName {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ContainerName(Vec::new()));
        }
        let mut names: Vec<Box<str>> = Vec::new();
        while let Ok(name) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            let reserved = ["none", "and", "or", "not", "default"].iter().any(|r| ident.eq_ignore_ascii_case(r));
            if reserved || CssWide::from_ident(&ident).is_some() { invalid() } else { Ok(Box::<str>::from(ident.as_ref())) }
        }) {
            if names.len() == limits::WILL_CHANGE {
                return invalid();
            }
            names.push(name);
        }
        if names.is_empty() { invalid() } else { Ok(ContainerName(names)) }
    }
}

impl ToCss for ContainerName {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, name) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            let _ = cssparser::serialize_identifier(name, dest);
        }
    }
}

impl ToComputed for ContainerName {
    type Computed = ContainerName;
    fn to_computed(&self, _cx: &Context) -> ContainerName {
        self.clone()
    }
}

resolved_as_computed!(ContainerType, ContainerName);

#[derive(Clone, PartialEq, Debug)]
pub enum ViewTransitionName {
    None,
    MatchElement,
    Named(Box<str>),
}

fn transition_ident(input: &mut Parser) -> PResult<Box<str>> {
    let ident = input.expect_ident()?.clone();
    if ident.eq_ignore_ascii_case("default") || CssWide::from_ident(&ident).is_some() { invalid() } else { Ok(Box::from(ident.as_ref())) }
}

impl Parse for ViewTransitionName {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let name = transition_ident(input)?;
        Ok(match name.to_ascii_lowercase().as_str() {
            "none" => ViewTransitionName::None,
            "match-element" => ViewTransitionName::MatchElement,
            "auto" => return invalid(),
            _ => ViewTransitionName::Named(name),
        })
    }
}

impl ToCss for ViewTransitionName {
    fn to_css(&self, dest: &mut String) {
        match self {
            ViewTransitionName::None => dest.push_str("none"),
            ViewTransitionName::MatchElement => dest.push_str("match-element"),
            ViewTransitionName::Named(name) => {
                let _ = cssparser::serialize_identifier(name, dest);
            }
        }
    }
}

impl ToComputed for ViewTransitionName {
    type Computed = ViewTransitionName;
    fn to_computed(&self, _cx: &Context) -> ViewTransitionName {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ViewTransitionClass(pub Vec<Box<str>>);

impl Parse for ViewTransitionClass {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = transition_ident(input)?;
        if first.eq_ignore_ascii_case("none") {
            return Ok(ViewTransitionClass(Vec::new()));
        }
        let mut names = vec![first];
        while let Ok(name) = input.try_parse(transition_ident) {
            if name.eq_ignore_ascii_case("none") || names.len() == limits::WILL_CHANGE {
                return invalid();
            }
            names.push(name);
        }
        Ok(ViewTransitionClass(names))
    }
}

impl ToCss for ViewTransitionClass {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, name) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            let _ = cssparser::serialize_identifier(name, dest);
        }
    }
}

impl ToComputed for ViewTransitionClass {
    type Computed = ViewTransitionClass;
    fn to_computed(&self, _cx: &Context) -> ViewTransitionClass {
        self.clone()
    }
}

resolved_as_computed!(ViewTransitionName, ViewTransitionClass);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ObjectFit {
    Fill,
    None,
    Contain,
    Cover,
    ScaleDown { cover: bool },
}

impl Parse for ObjectFit {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.to_ascii_lowercase();
        let single = match first.as_str() {
            "fill" => return Ok(ObjectFit::Fill),
            "none" => return Ok(ObjectFit::None),
            "contain" => ObjectFit::Contain,
            "cover" => ObjectFit::Cover,
            "scale-down" => ObjectFit::ScaleDown { cover: false },
            _ => return invalid(),
        };
        let second = input.try_parse(|i| i.expect_ident().map(|w| w.to_ascii_lowercase()));
        Ok(match (single, second.as_deref()) {
            (value, Err(_)) => value,
            (ObjectFit::Contain, Ok("scale-down")) | (ObjectFit::ScaleDown { .. }, Ok("contain")) => ObjectFit::ScaleDown { cover: false },
            (ObjectFit::Cover, Ok("scale-down")) | (ObjectFit::ScaleDown { .. }, Ok("cover")) => ObjectFit::ScaleDown { cover: true },
            _ => return invalid(),
        })
    }
}

impl ToCss for ObjectFit {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match self {
            ObjectFit::Fill => "fill",
            ObjectFit::None => "none",
            ObjectFit::Contain => "contain",
            ObjectFit::Cover => "cover",
            ObjectFit::ScaleDown { cover: false } => "scale-down",
            ObjectFit::ScaleDown { cover: true } => "cover scale-down",
        });
    }
}

impl ToComputed for ObjectFit {
    type Computed = ObjectFit;
    fn to_computed(&self, _cx: &Context) -> ObjectFit {
        *self
    }
}

super::resolved_as_computed!(ObjectFit);
