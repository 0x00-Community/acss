use cssparser::Parser;

use super::color::{Color, ComputedColor};
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, invalid, resolved_as_computed, write_number};
use crate::limits;

fn length(input: &mut Parser, range: Range) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, range, false)
}

fn px(l: &LengthPercentage, cx: &Context, range: Range) -> f32 {
    l.compute(cx, range).resolve(0.0)
}

fn write_px(dest: &mut String, v: f32) {
    write_number(dest, v);
    dest.push_str("px");
}

#[derive(Clone, PartialEq, Debug)]
pub struct Shadow {
    pub color: Option<Color>,
    pub x: LengthPercentage,
    pub y: LengthPercentage,
    pub blur: Option<LengthPercentage>,
    pub spread: Option<LengthPercentage>,
    pub inset: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedShadow {
    pub color: ComputedColor,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: Option<f32>,
    pub inset: bool,
}

fn shadow(input: &mut Parser, boxed: bool) -> PResult<Shadow> {
    let mut color = None;
    let mut lengths = None;
    let mut inset = false;
    loop {
        if boxed && !inset && input.try_parse(|i| i.expect_ident_matching("inset")).is_ok() {
            inset = true;
        } else if color.is_none()
            && let Ok(c) = input.try_parse(Color::parse)
        {
            color = Some(c);
        } else if lengths.is_none()
            && let Ok(x) = input.try_parse(|i| length(i, Range::All))
        {
            let y = length(input, Range::All)?;
            let blur = input.try_parse(|i| length(i, Range::NonNegative)).ok();
            let spread = if boxed && blur.is_some() { input.try_parse(|i| length(i, Range::All)).ok() } else { None };
            lengths = Some((x, y, blur, spread));
        } else {
            break;
        }
    }
    let Some((x, y, blur, spread)) = lengths else { return invalid() };
    Ok(Shadow { color, x, y, blur, spread, inset })
}

impl ToCss for Shadow {
    fn to_css(&self, dest: &mut String) {
        if let Some(c) = &self.color {
            c.to_css(dest);
            dest.push(' ');
        }
        self.x.to_css(dest);
        dest.push(' ');
        self.y.to_css(dest);
        for l in [&self.blur, &self.spread].into_iter().flatten() {
            dest.push(' ');
            l.to_css(dest);
        }
        if self.inset {
            dest.push_str(" inset");
        }
    }
}

impl ComputedShadow {
    fn write(&self, dest: &mut String, color: &mut dyn FnMut(&ComputedColor, &mut String)) {
        color(&self.color, dest);
        for v in [Some(self.x), Some(self.y), Some(self.blur), self.spread].into_iter().flatten() {
            dest.push(' ');
            write_px(dest, v);
        }
        if self.inset {
            dest.push_str(" inset");
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ShadowsOf<S, const BOXED: bool>(pub Vec<S>);

pub type BoxShadow = ShadowsOf<Shadow, true>;
pub type TextShadow = ShadowsOf<Shadow, false>;
pub type ComputedBoxShadow = ShadowsOf<ComputedShadow, true>;
pub type ComputedTextShadow = ShadowsOf<ComputedShadow, false>;

impl<const BOXED: bool> Parse for ShadowsOf<Shadow, BOXED> {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ShadowsOf(Vec::new()));
        }
        let mut list = Vec::new();
        loop {
            if list.len() == limits::SHADOWS {
                return invalid();
            }
            list.push(shadow(input, BOXED)?);
            if input.try_parse(|i| i.expect_comma()).is_err() {
                return Ok(ShadowsOf(list));
            }
        }
    }
}

impl<const BOXED: bool> ToCss for ShadowsOf<Shadow, BOXED> {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, s) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            s.to_css(dest);
        }
    }
}

impl<const BOXED: bool> ToComputed for ShadowsOf<Shadow, BOXED> {
    type Computed = ShadowsOf<ComputedShadow, BOXED>;
    fn to_computed(&self, cx: &Context) -> ShadowsOf<ComputedShadow, BOXED> {
        ShadowsOf(
            self.0
                .iter()
                .map(|s| ComputedShadow {
                    color: s.color.as_ref().map_or(ComputedColor::CurrentColor, |c| c.to_computed(cx)),
                    x: px(&s.x, cx, Range::All),
                    y: px(&s.y, cx, Range::All),
                    blur: s.blur.as_ref().map_or(0.0, |b| px(b, cx, Range::NonNegative)),
                    spread: if BOXED { Some(s.spread.as_ref().map_or(0.0, |v| px(v, cx, Range::All))) } else { None },
                    inset: s.inset,
                })
                .collect(),
        )
    }
}

impl<const BOXED: bool> ShadowsOf<ComputedShadow, BOXED> {
    fn write(&self, dest: &mut String, color: &mut dyn FnMut(&ComputedColor, &mut String)) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, s) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            s.write(dest, color);
        }
    }
}

impl<const BOXED: bool> ToCss for ShadowsOf<ComputedShadow, BOXED> {
    fn to_css(&self, dest: &mut String) {
        self.write(dest, &mut |c, d| c.to_css(d));
    }
}

impl<const BOXED: bool> ToResolved for ShadowsOf<ComputedShadow, BOXED> {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        self.write(dest, &mut |c, d| c.to_resolved(cx, d));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ContainFlags {
    pub size: bool,
    pub inline_size: bool,
    pub layout: bool,
    pub style: bool,
    pub paint: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Contain {
    None,
    Strict,
    Content,
    Flags(ContainFlags),
}

impl Contain {
    pub fn flags(self) -> ContainFlags {
        let both = ContainFlags { layout: true, style: true, paint: true, ..ContainFlags::default() };
        match self {
            Contain::None => ContainFlags::default(),
            Contain::Strict => ContainFlags { size: true, ..both },
            Contain::Content => both,
            Contain::Flags(flags) => flags,
        }
    }

    pub(crate) fn with_boxes_apart(self, in_flow: bool) -> Contain {
        let flags = self.flags();
        let size = flags.size || in_flow;
        let all = ContainFlags { size, inline_size: flags.inline_size && !size, layout: true, ..flags };
        Contain::Flags(all).shortened()
    }

    fn shortened(self) -> Contain {
        match self {
            Contain::Flags(f) if f.layout && f.style && f.paint && !f.inline_size => {
                if f.size {
                    Contain::Strict
                } else {
                    Contain::Content
                }
            }
            other => other,
        }
    }
}

impl Parse for Contain {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.clone();
        match first.to_ascii_lowercase().as_str() {
            "none" => return Ok(Contain::None),
            "strict" => return Ok(Contain::Strict),
            "content" => return Ok(Contain::Content),
            _ => {}
        }
        let mut flags = ContainFlags::default();
        let mut ident = Some(first);
        while let Some(word) = ident {
            let slot = match word.to_ascii_lowercase().as_str() {
                "size" if !flags.inline_size => &mut flags.size,
                "inline-size" if !flags.size => &mut flags.inline_size,
                "layout" => &mut flags.layout,
                "style" => &mut flags.style,
                "paint" => &mut flags.paint,
                _ => return invalid(),
            };
            if *slot {
                return invalid();
            }
            *slot = true;
            ident = input.try_parse(|i| i.expect_ident().cloned()).ok();
        }
        Ok(Contain::Flags(flags))
    }
}

impl ToCss for Contain {
    fn to_css(&self, dest: &mut String) {
        match self {
            Contain::None => dest.push_str("none"),
            Contain::Strict => dest.push_str("strict"),
            Contain::Content => dest.push_str("content"),
            Contain::Flags(f) => {
                let words = [(f.size, "size"), (f.inline_size, "inline-size"), (f.layout, "layout"), (f.style, "style"), (f.paint, "paint")];
                let mut first = true;
                for (_, word) in words.iter().filter(|(on, _)| *on) {
                    if !first {
                        dest.push(' ');
                    }
                    first = false;
                    dest.push_str(word);
                }
            }
        }
    }
}

impl ToComputed for Contain {
    type Computed = Contain;
    fn to_computed(&self, _cx: &Context) -> Contain {
        self.shortened()
    }
}

resolved_as_computed!(Contain);

#[derive(Clone, PartialEq, Debug)]
pub enum ScrollbarColorOf<C> {
    Auto,
    Colors(C, C),
}

pub type ScrollbarColor = ScrollbarColorOf<Color>;
pub type ComputedScrollbarColor = ScrollbarColorOf<ComputedColor>;

impl Parse for ScrollbarColor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(ScrollbarColorOf::Auto);
        }
        let thumb = Color::parse(input)?;
        Ok(ScrollbarColorOf::Colors(thumb, Color::parse(input)?))
    }
}

impl<C: ToCss> ToCss for ScrollbarColorOf<C> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ScrollbarColorOf::Auto => dest.push_str("auto"),
            ScrollbarColorOf::Colors(thumb, track) => {
                thumb.to_css(dest);
                dest.push(' ');
                track.to_css(dest);
            }
        }
    }
}

impl ToComputed for ScrollbarColor {
    type Computed = ComputedScrollbarColor;
    fn to_computed(&self, cx: &Context) -> ComputedScrollbarColor {
        match self {
            ScrollbarColorOf::Auto => ScrollbarColorOf::Auto,
            ScrollbarColorOf::Colors(thumb, track) => ScrollbarColorOf::Colors(thumb.to_computed(cx), track.to_computed(cx)),
        }
    }
}

impl ToResolved for ComputedScrollbarColor {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match self {
            ScrollbarColorOf::Auto => dest.push_str("auto"),
            ScrollbarColorOf::Colors(thumb, track) => {
                thumb.to_resolved(cx, dest);
                dest.push(' ');
                track.to_resolved(cx, dest);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollbarGutter {
    Auto,
    Stable,
    StableBothEdges,
}

impl Parse for ScrollbarGutter {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(ScrollbarGutter::Auto);
        }
        let (mut stable, mut both) = (false, false);
        for _ in 0..2 {
            if !stable && input.try_parse(|i| i.expect_ident_matching("stable")).is_ok() {
                stable = true;
            } else if !both && input.try_parse(|i| i.expect_ident_matching("both-edges")).is_ok() {
                both = true;
            }
        }
        match (stable, both) {
            (true, false) => Ok(ScrollbarGutter::Stable),
            (true, true) => Ok(ScrollbarGutter::StableBothEdges),
            _ => invalid(),
        }
    }
}

impl ToCss for ScrollbarGutter {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match self {
            ScrollbarGutter::Auto => "auto",
            ScrollbarGutter::Stable => "stable",
            ScrollbarGutter::StableBothEdges => "stable both-edges",
        });
    }
}

impl ToComputed for ScrollbarGutter {
    type Computed = ScrollbarGutter;
    fn to_computed(&self, _cx: &Context) -> ScrollbarGutter {
        *self
    }
}

resolved_as_computed!(ScrollbarGutter);

#[derive(Clone, PartialEq, Debug)]
pub enum ClipOf<L> {
    Auto,
    Rect([Option<L>; 4]),
}

pub type ClipRect = ClipOf<LengthPercentage>;
pub type ComputedClipRect = ClipOf<f32>;

impl Parse for ClipRect {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(ClipOf::Auto);
        }
        input.expect_function_matching("rect")?;
        input.parse_nested_block(|i| {
            let edge = |i: &mut Parser| -> PResult<Option<LengthPercentage>> {
                if i.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
                    return Ok(None);
                }
                Ok(Some(length(i, Range::All)?))
            };
            let top = edge(i)?;
            let commas = i.try_parse(|i| i.expect_comma()).is_ok();
            let right = edge(i)?;
            if commas {
                i.expect_comma()?;
            }
            let bottom = edge(i)?;
            if commas {
                i.expect_comma()?;
            }
            let left = edge(i)?;
            i.expect_exhausted()?;
            Ok(ClipOf::Rect([top, right, bottom, left]))
        })
    }
}

fn write_rect<L>(dest: &mut String, edges: &[Option<L>; 4], mut one: impl FnMut(&L, &mut String)) {
    dest.push_str("rect(");
    for (i, edge) in edges.iter().enumerate() {
        if i > 0 {
            dest.push_str(", ");
        }
        match edge {
            None => dest.push_str("auto"),
            Some(l) => one(l, dest),
        }
    }
    dest.push(')');
}

impl ToCss for ClipRect {
    fn to_css(&self, dest: &mut String) {
        match self {
            ClipOf::Auto => dest.push_str("auto"),
            ClipOf::Rect(edges) => write_rect(dest, edges, |l, d| l.to_css(d)),
        }
    }
}

impl ToComputed for ClipRect {
    type Computed = ComputedClipRect;
    fn to_computed(&self, cx: &Context) -> ComputedClipRect {
        match self {
            ClipOf::Auto => ClipOf::Auto,
            ClipOf::Rect([top, right, bottom, left]) => {
                let one = |l: &Option<LengthPercentage>| l.as_ref().map(|l| px(l, cx, Range::All));
                ClipOf::Rect([one(top), one(right), one(bottom), one(left)])
            }
        }
    }
}

impl ToCss for ComputedClipRect {
    fn to_css(&self, dest: &mut String) {
        match self {
            ClipOf::Auto => dest.push_str("auto"),
            ClipOf::Rect(edges) => write_rect(dest, edges, |v, d| write_px(d, *v)),
        }
    }
}

resolved_as_computed!(ComputedClipRect);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AmountKind {
    Brightness,
    Contrast,
    Grayscale,
    Invert,
    Opacity,
    Saturate,
    Sepia,
}

impl AmountKind {
    fn name(self) -> &'static str {
        match self {
            AmountKind::Brightness => "brightness",
            AmountKind::Contrast => "contrast",
            AmountKind::Grayscale => "grayscale",
            AmountKind::Invert => "invert",
            AmountKind::Opacity => "opacity",
            AmountKind::Saturate => "saturate",
            AmountKind::Sepia => "sepia",
        }
    }

    fn from_name(name: &str) -> Option<AmountKind> {
        [AmountKind::Brightness, AmountKind::Contrast, AmountKind::Grayscale, AmountKind::Invert, AmountKind::Opacity, AmountKind::Saturate, AmountKind::Sepia]
            .into_iter()
            .find(|k| k.name() == name)
    }

    pub(crate) fn capped(self) -> bool {
        matches!(self, AmountKind::Grayscale | AmountKind::Invert | AmountKind::Opacity | AmountKind::Sepia)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Amount {
    Number(super::number::NumberOrCalc),
    Percent(f32),
}

#[derive(Clone, PartialEq, Debug)]
pub enum FilterFunction {
    Blur(Option<LengthPercentage>),
    Amount(AmountKind, Option<Amount>),
    HueRotate(Option<super::angle::AnglePercentage>),
    DropShadow(Shadow),
    Url(super::image::Url),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedFilterFunction {
    Blur(f32),
    Amount(AmountKind, f32),
    HueRotate(super::angle::ComputedAngle),
    DropShadow(ComputedShadow),
    Url(super::image::Url),
}

fn amount(input: &mut Parser, kind: AmountKind) -> PResult<Amount> {
    use super::calc::Accept;
    use super::number::NumberOrCalc;
    let state = input.state();
    if let Ok(cssparser::Token::Percentage { unit_value, .. }) = input.next().cloned() {
        let percent = unit_value * 100.0;
        if percent < 0.0 {
            return invalid();
        }
        return Ok(Amount::Percent(if kind.capped() { percent.min(100.0) } else { percent }));
    }
    input.reset(&state);
    match NumberOrCalc::parse_with(input, Accept::NumberOrPercentage)? {
        NumberOrCalc::Value(v) if v < 0.0 => invalid(),
        NumberOrCalc::Value(v) if kind.capped() => Ok(Amount::Number(NumberOrCalc::Value(v.min(1.0)))),
        n => Ok(Amount::Number(n)),
    }
}

fn filter_function(input: &mut Parser) -> PResult<FilterFunction> {
    if let Ok(url) = input.try_parse(super::image::parse_url) {
        return Ok(FilterFunction::Url(url));
    }
    let name = input.expect_function()?.to_ascii_lowercase();
    input.parse_nested_block(|i| {
        let _units = matches!(name.as_str(), "blur" | "hue-rotate").then(|| super::Leniency::None.enter());
        let function = match name.as_str() {
            "blur" => FilterFunction::Blur(i.try_parse(|i| length(i, Range::NonNegative)).ok()),
            "hue-rotate" => FilterFunction::HueRotate(i.try_parse(|i| super::angle::AnglePercentage::parse_with(i, false, true)).ok()),
            "drop-shadow" => FilterFunction::DropShadow(shadow(i, false)?),
            other => match AmountKind::from_name(other) {
                Some(kind) => FilterFunction::Amount(kind, if i.is_exhausted() { None } else { Some(amount(i, kind)?) }),
                None => return invalid(),
            },
        };
        i.expect_exhausted()?;
        Ok(function)
    })
}

impl ToCss for FilterFunction {
    fn to_css(&self, dest: &mut String) {
        match self {
            FilterFunction::Blur(l) => {
                dest.push_str("blur(");
                if let Some(l) = l {
                    l.to_css(dest);
                }
                dest.push(')');
            }
            FilterFunction::Amount(kind, amount) => {
                dest.push_str(kind.name());
                dest.push('(');
                match amount {
                    Some(Amount::Number(n)) => n.to_css(dest),
                    Some(Amount::Percent(p)) => {
                        write_number(dest, *p);
                        dest.push('%');
                    }
                    None => {}
                }
                dest.push(')');
            }
            FilterFunction::HueRotate(a) => {
                dest.push_str("hue-rotate(");
                if let Some(a) = a {
                    a.to_css(dest);
                }
                dest.push(')');
            }
            FilterFunction::DropShadow(s) => {
                dest.push_str("drop-shadow(");
                s.to_css(dest);
                dest.push(')');
            }
            FilterFunction::Url(url) => super::image::write_url(dest, url),
        }
    }
}

impl ComputedFilterFunction {
    fn write(&self, dest: &mut String, color: &mut dyn FnMut(&ComputedColor, &mut String)) {
        match self {
            ComputedFilterFunction::Blur(v) => {
                dest.push_str("blur(");
                write_px(dest, *v);
                dest.push(')');
            }
            ComputedFilterFunction::Amount(kind, v) => {
                dest.push_str(kind.name());
                dest.push('(');
                write_number(dest, *v);
                dest.push(')');
            }
            ComputedFilterFunction::HueRotate(a) => {
                dest.push_str("hue-rotate(");
                a.to_css(dest);
                dest.push(')');
            }
            ComputedFilterFunction::DropShadow(s) => {
                dest.push_str("drop-shadow(");
                s.write(dest, color);
                dest.push(')');
            }
            ComputedFilterFunction::Url(url) => super::image::write_url(dest, url),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct FilterOf<F>(pub Vec<F>);

pub type Filter = FilterOf<FilterFunction>;
pub type ComputedFilter = FilterOf<ComputedFilterFunction>;

impl Parse for Filter {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(FilterOf(Vec::new()));
        }
        let mut list = vec![filter_function(input)?];
        while let Ok(function) = input.try_parse(filter_function) {
            if list.len() == limits::FILTERS {
                return invalid();
            }
            list.push(function);
        }
        Ok(FilterOf(list))
    }
}

impl ToCss for Filter {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, f) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            f.to_css(dest);
        }
    }
}

impl ToComputed for Filter {
    type Computed = ComputedFilter;
    fn to_computed(&self, cx: &Context) -> ComputedFilter {
        FilterOf(
            self.0
                .iter()
                .map(|f| match f {
                    FilterFunction::Blur(l) => ComputedFilterFunction::Blur(l.as_ref().map_or(0.0, |l| px(l, cx, Range::NonNegative))),
                    FilterFunction::Amount(kind, amount) => {
                        let v = match amount {
                            None => 1.0,
                            Some(Amount::Percent(p)) => p / 100.0,
                            Some(Amount::Number(n)) => super::finite(n.compute(cx)),
                        };
                        let v = v.max(0.0);
                        ComputedFilterFunction::Amount(*kind, if kind.capped() { v.min(1.0) } else { v })
                    }
                    FilterFunction::HueRotate(a) => {
                        ComputedFilterFunction::HueRotate(a.as_ref().map_or(super::angle::ComputedAngle::Deg(0.0), |a| a.compute(cx)))
                    }
                    FilterFunction::DropShadow(s) => ComputedFilterFunction::DropShadow(ComputedShadow {
                        color: s.color.as_ref().map_or(ComputedColor::CurrentColor, |c| c.to_computed(cx)),
                        x: px(&s.x, cx, Range::All),
                        y: px(&s.y, cx, Range::All),
                        blur: s.blur.as_ref().map_or(0.0, |b| px(b, cx, Range::NonNegative)),
                        spread: None,
                        inset: false,
                    }),
                    FilterFunction::Url(url) => ComputedFilterFunction::Url(super::image::resolve_url(cx, url)),
                })
                .collect(),
        )
    }
}

impl ComputedFilter {
    fn write(&self, dest: &mut String, color: &mut dyn FnMut(&ComputedColor, &mut String)) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, f) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            f.write(dest, color);
        }
    }
}

impl ToCss for ComputedFilter {
    fn to_css(&self, dest: &mut String) {
        self.write(dest, &mut |c, d| c.to_css(d));
    }
}

impl ToResolved for ComputedFilter {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        self.write(dest, &mut |c, d| c.to_resolved(cx, d));
    }
}
