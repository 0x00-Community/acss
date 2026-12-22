use cssparser::Parser;

use super::angle::AnglePercentage;
use super::calc::{Accept, ComputedLp, Unit};
use super::color::{Color, ComputedColor};
use super::image::{parse_url, resolve_url, write_url};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::transform::{Function, Transform, TransformOf};
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, finite, invalid, resolved_as_computed, write_number, write_string};
use crate::limits;

thread_local! {
    static NUMBERS_ARE_UNITS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) struct PresentationAttribute(bool);

impl PresentationAttribute {
    pub(crate) fn enter() -> PresentationAttribute {
        PresentationAttribute(NUMBERS_ARE_UNITS.try_with(|n| n.replace(true)).unwrap_or(false))
    }

    pub(crate) fn leave() -> PresentationAttribute {
        PresentationAttribute(NUMBERS_ARE_UNITS.try_with(|n| n.replace(false)).unwrap_or(false))
    }
}

impl Drop for PresentationAttribute {
    fn drop(&mut self) {
        let _ = NUMBERS_ARE_UNITS.try_with(|n| n.set(self.0));
    }
}

pub(crate) fn numbers_are_units() -> bool {
    NUMBERS_ARE_UNITS.try_with(std::cell::Cell::get).unwrap_or(false)
}

#[derive(Clone, PartialEq, Debug)]
pub enum Fallback<C> {
    None,
    Color(C),
}

#[derive(Clone, PartialEq, Debug)]
pub enum PaintOf<C> {
    None,
    ContextFill,
    ContextStroke,
    Color(C),
    Url(super::image::Url, Option<Fallback<C>>),
}

pub type Paint = PaintOf<Color>;
pub type ComputedPaint = PaintOf<ComputedColor>;

impl Parse for Paint {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(url) = input.try_parse(parse_url) {
            if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
                return Ok(PaintOf::Url(url, Some(Fallback::None)));
            }
            let fallback = input.try_parse(Color::parse).ok().map(Fallback::Color);
            return Ok(PaintOf::Url(url, fallback));
        }
        if let Ok(keyword) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            match_ignore_ascii_case(&ident, &[("none", PaintOf::None), ("context-fill", PaintOf::ContextFill), ("context-stroke", PaintOf::ContextStroke)])
        }) {
            return Ok(keyword);
        }
        Ok(PaintOf::Color(Color::parse(input)?))
    }
}

fn match_ignore_ascii_case<T: Clone>(ident: &str, table: &[(&str, T)]) -> PResult<T> {
    match table.iter().find(|(name, _)| ident.eq_ignore_ascii_case(name)) {
        Some((_, v)) => Ok(v.clone()),
        None => invalid(),
    }
}

impl<C: ToCss> ToCss for PaintOf<C> {
    fn to_css(&self, dest: &mut String) {
        match self {
            PaintOf::None => dest.push_str("none"),
            PaintOf::ContextFill => dest.push_str("context-fill"),
            PaintOf::ContextStroke => dest.push_str("context-stroke"),
            PaintOf::Color(c) => c.to_css(dest),
            PaintOf::Url(url, fallback) => {
                write_url(dest, url);
                match fallback {
                    None => {}
                    Some(Fallback::None) => dest.push_str(" none"),
                    Some(Fallback::Color(c)) => {
                        dest.push(' ');
                        c.to_css(dest);
                    }
                }
            }
        }
    }
}

impl ToComputed for Paint {
    type Computed = ComputedPaint;
    fn to_computed(&self, cx: &Context) -> ComputedPaint {
        match self {
            PaintOf::None => PaintOf::None,
            PaintOf::ContextFill => PaintOf::ContextFill,
            PaintOf::ContextStroke => PaintOf::ContextStroke,
            PaintOf::Color(c) => PaintOf::Color(c.to_computed(cx)),
            PaintOf::Url(url, fallback) => PaintOf::Url(
                resolve_url(cx, url),
                fallback.as_ref().map(|f| match f {
                    Fallback::None => Fallback::None,
                    Fallback::Color(c) => Fallback::Color(c.to_computed(cx)),
                }),
            ),
        }
    }
}

impl ToResolved for ComputedPaint {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        match self {
            PaintOf::Color(c) => c.to_resolved(cx, dest),
            PaintOf::Url(url, Some(Fallback::Color(c))) => {
                write_url(dest, url);
                dest.push(' ');
                c.to_resolved(cx, dest);
            }
            other => other.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum UrlOrNone {
    None,
    Url(super::image::Url),
}

impl Parse for UrlOrNone {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(UrlOrNone::None);
        }
        Ok(UrlOrNone::Url(parse_url(input)?))
    }
}

impl ToCss for UrlOrNone {
    fn to_css(&self, dest: &mut String) {
        match self {
            UrlOrNone::None => dest.push_str("none"),
            UrlOrNone::Url(url) => write_url(dest, url),
        }
    }
}

impl ToComputed for UrlOrNone {
    type Computed = UrlOrNone;
    fn to_computed(&self, cx: &Context) -> UrlOrNone {
        match self {
            UrlOrNone::None => UrlOrNone::None,
            UrlOrNone::Url(url) => UrlOrNone::Url(resolve_url(cx, url)),
        }
    }
}

resolved_as_computed!(UrlOrNone);

#[derive(Clone, PartialEq, Debug)]
pub enum NumberOrLength {
    Number(NumberOrCalc),
    Length(LengthPercentage),
}

impl NumberOrLength {
    pub fn parse_with(input: &mut Parser, range: Range) -> PResult<Self> {
        let number = input.try_parse(|i| match NumberOrCalc::parse_with(i, Accept::Number)? {
            NumberOrCalc::Value(v) if range == Range::NonNegative && v < 0.0 => invalid(),
            n => Ok(n),
        });
        match number {
            Ok(n) => Ok(NumberOrLength::Number(n)),
            Err(_) => Ok(NumberOrLength::Length(LengthPercentage::parse_with(input, range, true)?)),
        }
    }

    pub fn compute(&self, cx: &Context, range: Range) -> ComputedLp {
        match self {
            NumberOrLength::Number(n) => {
                let v = finite(n.compute(cx));
                ComputedLp::Px(if range == Range::NonNegative { v.max(0.0) } else { v })
            }
            NumberOrLength::Length(l) => l.compute(cx, range),
        }
    }
}

impl ToCss for NumberOrLength {
    fn to_css(&self, dest: &mut String) {
        match self {
            NumberOrLength::Number(n) => n.to_css(dest),
            NumberOrLength::Length(l) => l.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct StrokeWidth(pub NumberOrLength);

impl Parse for StrokeWidth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(StrokeWidth(NumberOrLength::parse_with(input, Range::NonNegative)?))
    }
}

impl ToCss for StrokeWidth {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for StrokeWidth {
    type Computed = ComputedLp;
    fn to_computed(&self, cx: &Context) -> ComputedLp {
        self.0.compute(cx, Range::NonNegative)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct StrokeDashoffset(pub NumberOrLength);

impl Parse for StrokeDashoffset {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(StrokeDashoffset(NumberOrLength::parse_with(input, Range::All)?))
    }
}

impl ToCss for StrokeDashoffset {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for StrokeDashoffset {
    type Computed = ComputedLp;
    fn to_computed(&self, cx: &Context) -> ComputedLp {
        self.0.compute(cx, Range::All)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum DashArrayOf<L> {
    None,
    List(Vec<L>),
}

pub type DashArray = DashArrayOf<NumberOrLength>;
pub type ComputedDashArray = DashArrayOf<ComputedLp>;

impl Parse for DashArray {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(DashArrayOf::None);
        }
        let mut list = vec![NumberOrLength::parse_with(input, Range::NonNegative)?];
        loop {
            let comma = input.try_parse(|i| i.expect_comma()).is_ok();
            match input.try_parse(|i| NumberOrLength::parse_with(i, Range::NonNegative)) {
                Ok(item) if list.len() < limits::DASHES => list.push(item),
                Ok(_) => return invalid(),
                Err(_) if comma => return invalid(),
                Err(_) => break,
            }
        }
        Ok(DashArrayOf::List(list))
    }
}

impl<L: ToCss> ToCss for DashArrayOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            DashArrayOf::None => dest.push_str("none"),
            DashArrayOf::List(list) => {
                for (i, item) in list.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    item.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for DashArray {
    type Computed = ComputedDashArray;
    fn to_computed(&self, cx: &Context) -> ComputedDashArray {
        match self {
            DashArrayOf::None => DashArrayOf::None,
            DashArrayOf::List(list) => DashArrayOf::List(list.iter().map(|l| l.compute(cx, Range::NonNegative)).collect()),
        }
    }
}

resolved_as_computed!(ComputedDashArray);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintLayer {
    Fill,
    Stroke,
    Markers,
}

impl PaintLayer {
    const ALL: [PaintLayer; 3] = [PaintLayer::Fill, PaintLayer::Stroke, PaintLayer::Markers];

    fn name(self) -> &'static str {
        match self {
            PaintLayer::Fill => "fill",
            PaintLayer::Stroke => "stroke",
            PaintLayer::Markers => "markers",
        }
    }

    fn rank(self) -> u8 {
        match self {
            PaintLayer::Fill => 0,
            PaintLayer::Stroke => 1,
            PaintLayer::Markers => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintOrder {
    Normal,
    Order(PaintLayer, PaintLayer, PaintLayer),
}

impl Parse for PaintOrder {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(PaintOrder::Normal);
        }
        let mut given: Vec<PaintLayer> = Vec::with_capacity(3);
        while let Ok(layer) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            match_ignore_ascii_case(&ident, &[("fill", PaintLayer::Fill), ("stroke", PaintLayer::Stroke), ("markers", PaintLayer::Markers)])
        }) {
            if given.contains(&layer) {
                return invalid();
            }
            given.push(layer);
        }
        if given.is_empty() {
            return invalid();
        }
        for layer in PaintLayer::ALL {
            if !given.contains(&layer) {
                given.push(layer);
            }
        }
        match given.as_slice() {
            [a, b, c] => Ok(PaintOrder::Order(*a, *b, *c)),
            _ => invalid(),
        }
    }
}

impl ToCss for PaintOrder {
    fn to_css(&self, dest: &mut String) {
        match self {
            PaintOrder::Normal => dest.push_str("normal"),
            PaintOrder::Order(a, b, c) => {
                dest.push_str(a.name());
                if b.rank() > c.rank() {
                    dest.push(' ');
                    dest.push_str(b.name());
                }
            }
        }
    }
}

impl ToComputed for PaintOrder {
    type Computed = PaintOrder;
    fn to_computed(&self, _cx: &Context) -> PaintOrder {
        *self
    }
}

resolved_as_computed!(PaintOrder);

#[derive(Clone, PartialEq, Debug)]
pub struct Coordinate(pub LengthPercentage);

impl Parse for Coordinate {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Coordinate(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl ToCss for Coordinate {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for Coordinate {
    type Computed = ComputedLp;
    fn to_computed(&self, cx: &Context) -> ComputedLp {
        self.0.compute(cx, Range::All)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum RadiusOf<L> {
    Auto,
    Length(L),
}

pub type Radius = RadiusOf<LengthPercentage>;
pub type ComputedRadius = RadiusOf<ComputedLp>;

impl Parse for Radius {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(RadiusOf::Auto);
        }
        Ok(RadiusOf::Length(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl<L: ToCss> ToCss for RadiusOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            RadiusOf::Auto => dest.push_str("auto"),
            RadiusOf::Length(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for Radius {
    type Computed = ComputedRadius;
    fn to_computed(&self, cx: &Context) -> ComputedRadius {
        match self {
            RadiusOf::Auto => RadiusOf::Auto,
            RadiusOf::Length(l) => RadiusOf::Length(l.compute(cx, Range::NonNegative)),
        }
    }
}

resolved_as_computed!(ComputedRadius);

#[derive(Clone, PartialEq, Debug)]
pub enum BaselineShiftOf<L> {
    Length(L),
    Sub,
    Super,
    Top,
    Center,
    Bottom,
}

pub type BaselineShift = BaselineShiftOf<LengthPercentage>;
pub type ComputedBaselineShift = BaselineShiftOf<ComputedLp>;

impl Parse for BaselineShift {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(keyword) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            match_ignore_ascii_case(
                &ident,
                &[
                    ("sub", BaselineShiftOf::Sub),
                    ("super", BaselineShiftOf::Super),
                    ("top", BaselineShiftOf::Top),
                    ("center", BaselineShiftOf::Center),
                    ("bottom", BaselineShiftOf::Bottom),
                ],
            )
        }) {
            return Ok(keyword);
        }
        Ok(BaselineShiftOf::Length(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl<L: ToCss> ToCss for BaselineShiftOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            BaselineShiftOf::Length(l) => l.to_css(dest),
            BaselineShiftOf::Sub => dest.push_str("sub"),
            BaselineShiftOf::Super => dest.push_str("super"),
            BaselineShiftOf::Top => dest.push_str("top"),
            BaselineShiftOf::Center => dest.push_str("center"),
            BaselineShiftOf::Bottom => dest.push_str("bottom"),
        }
    }
}

impl ToComputed for BaselineShift {
    type Computed = ComputedBaselineShift;
    fn to_computed(&self, cx: &Context) -> ComputedBaselineShift {
        match self {
            BaselineShiftOf::Length(l) => BaselineShiftOf::Length(l.compute(cx, Range::All)),
            BaselineShiftOf::Sub => BaselineShiftOf::Sub,
            BaselineShiftOf::Super => BaselineShiftOf::Super,
            BaselineShiftOf::Top => BaselineShiftOf::Top,
            BaselineShiftOf::Center => BaselineShiftOf::Center,
            BaselineShiftOf::Bottom => BaselineShiftOf::Bottom,
        }
    }
}

resolved_as_computed!(ComputedBaselineShift);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Segment {
    Move { x: f32, y: f32 },
    Line { x: f32, y: f32 },
    Horizontal { x: f32 },
    Vertical { y: f32 },
    Curve { x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32 },
    Smooth { x2: f32, y2: f32, x: f32, y: f32 },
    Quad { x1: f32, y1: f32, x: f32, y: f32 },
    SmoothQuad { x: f32, y: f32 },
    Arc { rx: f32, ry: f32, rotation: f32, large: bool, sweep: bool, x: f32, y: f32 },
    Close,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PathCommand {
    pub relative: bool,
    pub segment: Segment,
}

#[derive(Clone, PartialEq, Debug)]
pub enum PathData {
    None,
    Path(Vec<PathCommand>),
}

struct PathScanner<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
}

impl PathScanner<'_> {
    fn skip_separators(&mut self) {
        while self.rest.next_if(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c' | ',')).is_some() {}
    }

    fn skip_spaces(&mut self) {
        while self.rest.next_if(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')).is_some() {}
    }

    fn digits(&mut self, text: &mut String) -> bool {
        let mut any = false;
        while let Some(c) = self.rest.next_if(char::is_ascii_digit) {
            text.push(c);
            any = true;
        }
        any
    }

    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        self.number_here()
    }

    fn number_here(&mut self) -> Option<f32> {
        let mut text = String::new();
        if let Some(sign) = self.rest.next_if(|c| matches!(c, '+' | '-')) {
            text.push(sign);
        }
        let whole = self.digits(&mut text);
        let mut fraction = false;
        if self.rest.next_if_eq(&'.').is_some() {
            text.push('.');
            fraction = self.digits(&mut text);
        }
        if !whole && !fraction {
            return None;
        }
        let mut ahead = self.rest.clone();
        if ahead.next_if(|c| matches!(c, 'e' | 'E')).is_some() {
            let mut exponent = String::from("e");
            if let Some(sign) = ahead.next_if(|c| matches!(c, '+' | '-')) {
                exponent.push(sign);
            }
            let mut any = false;
            while let Some(c) = ahead.next_if(char::is_ascii_digit) {
                exponent.push(c);
                any = true;
            }
            if any {
                text.push_str(&exponent);
                self.rest = ahead;
            }
        }
        text.parse::<f32>().ok().filter(|v| v.is_finite())
    }

    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        match self.rest.next()? {
            '0' => Some(false),
            '1' => Some(true),
            _ => None,
        }
    }

    fn more(&mut self) -> Option<bool> {
        self.skip_spaces();
        let comma = self.rest.next_if_eq(&',').is_some();
        self.skip_spaces();
        let number = self.rest.peek().is_some_and(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
        if comma && !number { None } else { Some(number) }
    }

    fn segment(&mut self, letter: char) -> Option<Segment> {
        Some(match letter.to_ascii_lowercase() {
            'm' => Segment::Move { x: self.number()?, y: self.number()? },
            'l' => Segment::Line { x: self.number()?, y: self.number()? },
            'h' => Segment::Horizontal { x: self.number()? },
            'v' => Segment::Vertical { y: self.number()? },
            'c' => Segment::Curve { x1: self.number()?, y1: self.number()?, x2: self.number()?, y2: self.number()?, x: self.number()?, y: self.number()? },
            's' => Segment::Smooth { x2: self.number()?, y2: self.number()?, x: self.number()?, y: self.number()? },
            'q' => Segment::Quad { x1: self.number()?, y1: self.number()?, x: self.number()?, y: self.number()? },
            't' => Segment::SmoothQuad { x: self.number()?, y: self.number()? },
            'a' => Segment::Arc {
                rx: self.number()?,
                ry: self.number()?,
                rotation: self.number()?,
                large: self.flag()?,
                sweep: self.flag()?,
                x: self.number()?,
                y: self.number()?,
            },
            _ => return None,
        })
    }
}

pub fn parse_path(text: &str) -> Option<Vec<PathCommand>> {
    let (commands, whole) = scan_path(text);
    whole.then_some(commands)
}

pub fn path_up_to_an_error(text: &str) -> Vec<PathCommand> {
    scan_path(text).0
}

fn scan_path(text: &str) -> (Vec<PathCommand>, bool) {
    let mut scanner = PathScanner { rest: text.chars().peekable() };
    let mut commands = Vec::new();
    scanner.skip_spaces();
    while let Some(letter) = scanner.rest.next() {
        if commands.is_empty() && !matches!(letter, 'M' | 'm') {
            return (commands, false);
        }
        let relative = letter.is_ascii_lowercase();
        if matches!(letter, 'Z' | 'z') {
            commands.push(PathCommand { relative: false, segment: Segment::Close });
        } else {
            let mut repeated = letter;
            loop {
                let Some(segment) = scanner.segment(repeated) else { return (commands, false) };
                commands.push(PathCommand { relative, segment });
                if commands.len() > limits::PATH_COMMANDS {
                    break;
                }
                match scanner.more() {
                    Some(true) => {}
                    Some(false) => break,
                    None => return (commands, false),
                }
                if repeated.eq_ignore_ascii_case(&'m') {
                    repeated = 'l';
                }
            }
        }
        if commands.len() > limits::PATH_COMMANDS {
            return (Vec::new(), false);
        }
        scanner.skip_spaces();
    }
    (commands, true)
}

pub(crate) fn path_attribute(text: &str) -> PathData {
    match scan_path(text) {
        (commands, _) if commands.is_empty() => PathData::None,
        (commands, _) => PathData::Path(commands),
    }
}

pub(crate) fn transform_attribute(text: &str) -> Option<Transform> {
    let mut scanner = PathScanner { rest: text.chars().peekable() };
    let mut list = Vec::new();
    scanner.skip_spaces();
    if scanner.rest.peek().is_none() {
        return Some(TransformOf(list));
    }
    loop {
        let mut name = String::new();
        while let Some(c) = scanner.rest.next_if(char::is_ascii_alphabetic) {
            name.push(c);
        }
        scanner.skip_spaces();
        scanner.rest.next_if_eq(&'(')?;
        scanner.skip_spaces();
        let mut numbers = vec![scanner.number_here()?];
        loop {
            scanner.skip_spaces();
            if scanner.rest.next_if_eq(&')').is_some() {
                break;
            }
            if numbers.len() >= 6 {
                return None;
            }
            scanner.rest.next_if_eq(&',');
            scanner.skip_spaces();
            numbers.push(scanner.number_here()?);
        }
        let px = |v: f32| LengthPercentage::Length(v, Unit::Px);
        let deg = |v: f32| AnglePercentage::Angle(v, Unit::Deg);
        match (name.as_str(), numbers.as_slice()) {
            ("matrix", [_, _, _, _, _, _]) => list.push(Function::Matrix(numbers.iter().map(|v| NumberOrCalc::Value(*v)).collect())),
            ("translate", [x]) => list.push(Function::Translate(px(*x), None)),
            ("translate", [x, y]) => list.push(Function::Translate(px(*x), Some(px(*y)))),
            ("scale", [x]) => list.push(Function::Scale(NumberOrCalc::Value(*x), None)),
            ("scale", [x, y]) => list.push(Function::Scale(NumberOrCalc::Value(*x), Some(NumberOrCalc::Value(*y)))),
            ("rotate", [a]) => list.push(Function::Rotate(deg(*a))),
            ("rotate", [a, x, y]) => {
                list.push(Function::Translate(px(*x), Some(px(*y))));
                list.push(Function::Rotate(deg(*a)));
                list.push(Function::Translate(px(-x), Some(px(-y))));
            }
            ("skewX", [a]) => list.push(Function::SkewX(deg(*a))),
            ("skewY", [a]) => list.push(Function::SkewY(deg(*a))),
            _ => return None,
        }
        if list.len() > limits::TRANSFORM_FUNCTIONS {
            return None;
        }
        scanner.skip_spaces();
        let comma = scanner.rest.next_if_eq(&',').is_some();
        scanner.skip_spaces();
        if scanner.rest.peek().is_none() {
            return (!comma).then_some(TransformOf(list));
        }
    }
}

pub(crate) fn absolute(commands: &[PathCommand]) -> Vec<PathCommand> {
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut out = Vec::with_capacity(commands.len());
    for c in commands {
        let (dx, dy) = if c.relative { (cx, cy) } else { (0.0, 0.0) };
        let segment = match c.segment {
            Segment::Move { x, y } => Segment::Move { x: finite(x + dx), y: finite(y + dy) },
            Segment::Line { x, y } => Segment::Line { x: finite(x + dx), y: finite(y + dy) },
            Segment::Horizontal { x } => Segment::Horizontal { x: finite(x + dx) },
            Segment::Vertical { y } => Segment::Vertical { y: finite(y + dy) },
            Segment::Curve { x1, y1, x2, y2, x, y } => {
                Segment::Curve { x1: finite(x1 + dx), y1: finite(y1 + dy), x2: finite(x2 + dx), y2: finite(y2 + dy), x: finite(x + dx), y: finite(y + dy) }
            }
            Segment::Smooth { x2, y2, x, y } => Segment::Smooth { x2: finite(x2 + dx), y2: finite(y2 + dy), x: finite(x + dx), y: finite(y + dy) },
            Segment::Quad { x1, y1, x, y } => Segment::Quad { x1: finite(x1 + dx), y1: finite(y1 + dy), x: finite(x + dx), y: finite(y + dy) },
            Segment::SmoothQuad { x, y } => Segment::SmoothQuad { x: finite(x + dx), y: finite(y + dy) },
            Segment::Arc { rx, ry, rotation, large, sweep, x, y } => Segment::Arc { rx, ry, rotation, large, sweep, x: finite(x + dx), y: finite(y + dy) },
            Segment::Close => Segment::Close,
        };
        match segment {
            Segment::Move { x, y } => {
                (cx, cy) = (x, y);
                (sx, sy) = (x, y);
            }
            Segment::Line { x, y }
            | Segment::Curve { x, y, .. }
            | Segment::Smooth { x, y, .. }
            | Segment::Quad { x, y, .. }
            | Segment::SmoothQuad { x, y }
            | Segment::Arc { x, y, .. } => (cx, cy) = (x, y),
            Segment::Horizontal { x } => cx = x,
            Segment::Vertical { y } => cy = y,
            Segment::Close => (cx, cy) = (sx, sy),
        }
        out.push(PathCommand { relative: false, segment });
    }
    out
}

fn write_letter(dest: &mut String, relative: bool, letter: char, values: &[f32]) {
    dest.push(if relative { letter.to_ascii_lowercase() } else { letter });
    for v in values {
        dest.push(' ');
        write_number(dest, *v);
    }
}

fn write_command(dest: &mut String, c: &PathCommand) {
    let r = c.relative;
    match c.segment {
        Segment::Move { x, y } => write_letter(dest, r, 'M', &[x, y]),
        Segment::Line { x, y } => write_letter(dest, r, 'L', &[x, y]),
        Segment::Horizontal { x } => write_letter(dest, r, 'H', &[x]),
        Segment::Vertical { y } => write_letter(dest, r, 'V', &[y]),
        Segment::Curve { x1, y1, x2, y2, x, y } => write_letter(dest, r, 'C', &[x1, y1, x2, y2, x, y]),
        Segment::Smooth { x2, y2, x, y } => write_letter(dest, r, 'S', &[x2, y2, x, y]),
        Segment::Quad { x1, y1, x, y } => write_letter(dest, r, 'Q', &[x1, y1, x, y]),
        Segment::SmoothQuad { x, y } => write_letter(dest, r, 'T', &[x, y]),
        Segment::Arc { rx, ry, rotation, large, sweep, x, y } => {
            write_letter(dest, r, 'A', &[rx, ry, rotation, if large { 1.0 } else { 0.0 }, if sweep { 1.0 } else { 0.0 }, x, y])
        }
        Segment::Close => dest.push('Z'),
    }
}

impl Parse for PathData {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(PathData::None);
        }
        input.expect_function_matching("path")?;
        let text = input.parse_nested_block(|i| {
            let text = i.expect_string()?.as_ref().to_owned();
            i.expect_exhausted()?;
            Ok::<_, cssparser::ParseError<()>>(text)
        })?;
        match parse_path(&text) {
            Some(commands) => Ok(PathData::Path(commands)),
            None => invalid(),
        }
    }
}

pub(crate) fn path_text(commands: &[PathCommand]) -> String {
    let mut text = String::new();
    for (i, c) in commands.iter().enumerate() {
        if i > 0 {
            text.push(' ');
        }
        write_command(&mut text, c);
    }
    text
}

impl ToCss for PathData {
    fn to_css(&self, dest: &mut String) {
        match self {
            PathData::None => dest.push_str("none"),
            PathData::Path(commands) => {
                dest.push_str("path(");
                write_string(dest, &path_text(commands));
                dest.push(')');
            }
        }
    }
}

impl ToComputed for PathData {
    type Computed = PathData;
    fn to_computed(&self, _cx: &Context) -> PathData {
        match self {
            PathData::None => PathData::None,
            PathData::Path(commands) => PathData::Path(absolute(commands)),
        }
    }
}

resolved_as_computed!(PathData);

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> Option<String> {
        parse_path(text).map(|c| PathData::Path(c).css())
    }

    #[test]
    fn path_data_is_normalized() {
        assert_eq!(path("m10-20l.5.5z").as_deref(), Some("path(\"m 10 -20 l 0.5 0.5 Z\")"));
        assert_eq!(path("M 0 0 10 10 20 0").as_deref(), Some("path(\"M 0 0 L 10 10 L 20 0\")"));
        assert_eq!(path("m1 2a3 4 5 016 7").as_deref(), Some("path(\"m 1 2 a 3 4 5 0 1 6 7\")"));
        assert_eq!(path("M1e1 2E-1").as_deref(), Some("path(\"M 10 0.2\")"));
        assert_eq!(path("").as_deref(), Some("path(\"\")"));
    }

    #[test]
    fn bad_path_data_is_refused() {
        for bad in ["L 1 2", "M 1", "M 1 2 Z 3 4", "M 1 2 X", "M 1 2 a 1 1 0 2 0 3 3", "M 1e400 0", "M 1 2,"] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    #[test]
    fn long_paths_are_refused_whatever_the_commands() {
        let closes = format!("M 0 0 {}", "Z".repeat(limits::PATH_COMMANDS));
        assert_eq!(parse_path(&closes), None);
        let lines = format!("M 0 0 {}", "1 1 ".repeat(limits::PATH_COMMANDS));
        assert_eq!(parse_path(&lines), None);
        let fits = format!("M 0 0 {}", "Z".repeat(limits::PATH_COMMANDS - 1));
        assert_eq!(parse_path(&fits).map(|c| c.len()), Some(limits::PATH_COMMANDS));
    }

    #[test]
    fn a_broken_path_attribute_is_drawn_up_to_the_error() {
        let up_to = |text: &str| PathData::Path(path_up_to_an_error(text)).css();
        assert_eq!(up_to("M 1 2 L 3 4 L 5"), "path(\"M 1 2 L 3 4\")");
        assert_eq!(path_up_to_an_error("L 1 2").len(), 0);
        let long = format!("M 0 0 {}", "Z".repeat(2 * limits::PATH_COMMANDS));
        assert!(path_up_to_an_error(&long).len() <= limits::PATH_COMMANDS);
    }

    #[test]
    fn computed_path_is_absolute() {
        let commands = parse_path("m 10 20 h 5 v 5 l 1 1 z l 2 2").unwrap();
        assert_eq!(PathData::Path(absolute(&commands)).css(), "path(\"M 10 20 H 15 V 25 L 16 26 Z L 12 22\")");
    }
}
