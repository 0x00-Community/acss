use cssparser::{Parser, Token};

use super::background::{List, keyword_item};
use super::calc::{Accept, Base, Calc, Node, Unit, is_math_function, parse_math_function};
use super::length::{LengthPercentage, Range};
use super::number::{IntegerOrCalc, NumberOrCalc};
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_ident, write_number, write_string};
use crate::limits;
use crate::properties::CssWide;

#[derive(Clone, PartialEq, Debug)]
pub enum Time {
    Value(f64, Unit),
    Calc(Box<Calc>),
}

impl Time {
    pub fn parse_with(input: &mut Parser, non_negative: bool) -> PResult<Self> {
        let start = input.position();
        let token = input.next()?.clone();
        match token {
            Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
                Some(u) if u.base() == Some(Base::Time) && (!non_negative || value >= 0.0) => {
                    let fits = |v: &f64| v.abs() <= f64::from(f32::MAX);
                    let text = input.slice_from(start).trim();
                    let number = text.len().checked_sub(unit.len()).and_then(|end| text.get(..end));
                    let written = number.and_then(|n| n.parse::<f64>().ok()).filter(fits);
                    Ok(Time::Value(written.unwrap_or_else(|| decimal(finite(value))), u))
                }
                _ => invalid(),
            },
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(Time::Calc(Box::new(parse_math_function(input, &name, Accept::Time)?)))
            }
            _ => invalid(),
        }
    }

    pub fn seconds(&self, cx: &Context, non_negative: bool) -> f64 {
        let s = match self {
            Time::Value(v, Unit::Ms) => v / 1000.0,
            Time::Value(v, _) => *v,
            Time::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) if l.unit == Unit::Ms => decimal(finite(l.value)) / 1000.0,
                Node::Leaf(l) => decimal(finite(l.value)),
                _ => 0.0,
            },
        };
        let s = if s.is_finite() { s } else { 0.0 };
        if non_negative { s.max(0.0) } else { s }
    }
}

impl ToCss for Time {
    fn to_css(&self, dest: &mut String) {
        match self {
            Time::Value(v, u) => {
                write_number(dest, *v as f32);
                dest.push_str(u.name());
            }
            Time::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seconds(pub f64);

impl ToCss for Seconds {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0 as f32);
        dest.push('s');
    }
}

resolved_as_computed!(Seconds);

#[derive(Clone, PartialEq, Debug)]
pub struct Duration(pub Time);

impl Parse for Duration {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Duration(Time::parse_with(input, true)?))
    }
}

impl ToCss for Duration {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for Duration {
    type Computed = Seconds;
    fn to_computed(&self, cx: &Context) -> Seconds {
        Seconds(self.0.seconds(cx, true))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Delay(pub Time);

impl Parse for Delay {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(Delay(Time::parse_with(input, false)?))
    }
}

impl ToCss for Delay {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for Delay {
    type Computed = Seconds;
    fn to_computed(&self, cx: &Context) -> Seconds {
        Seconds(self.0.seconds(cx, false))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum AnimationDuration {
    Auto,
    Time(Time),
}

impl Parse for AnimationDuration {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(AnimationDuration::Auto);
        }
        Ok(AnimationDuration::Time(Time::parse_with(input, true)?))
    }
}

impl ToCss for AnimationDuration {
    fn to_css(&self, dest: &mut String) {
        match self {
            AnimationDuration::Auto => dest.push_str("auto"),
            AnimationDuration::Time(t) => t.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedAnimationDuration {
    Auto,
    Time(Seconds),
}

impl ComputedAnimationDuration {
    pub fn seconds(self) -> Option<f64> {
        match self {
            ComputedAnimationDuration::Auto => None,
            ComputedAnimationDuration::Time(s) => Some(s.0),
        }
    }
}

impl ToCss for ComputedAnimationDuration {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedAnimationDuration::Auto => dest.push_str("auto"),
            ComputedAnimationDuration::Time(s) => s.to_css(dest),
        }
    }
}

resolved_as_computed!(ComputedAnimationDuration);

impl ToComputed for AnimationDuration {
    type Computed = ComputedAnimationDuration;
    fn to_computed(&self, cx: &Context) -> ComputedAnimationDuration {
        match self {
            AnimationDuration::Auto => ComputedAnimationDuration::Auto,
            AnimationDuration::Time(t) => ComputedAnimationDuration::Time(Seconds(t.seconds(cx, true))),
        }
    }
}

keyword_item!(TransitionBehavior { "normal" => Normal, "allow-discrete" => AllowDiscrete });
keyword_item!(Direction { "normal" => Normal, "reverse" => Reverse, "alternate" => Alternate, "alternate-reverse" => AlternateReverse });
keyword_item!(FillMode { "none" => None, "forwards" => Forwards, "backwards" => Backwards, "both" => Both });
keyword_item!(PlayState { "running" => Running, "paused" => Paused });
keyword_item!(Composition { "replace" => Replace, "add" => Add, "accumulate" => Accumulate });

keyword_item!(StepPosition { "jump-start" => JumpStart, "jump-end" => JumpEnd, "jump-none" => JumpNone, "jump-both" => JumpBoth, "start" => Start, "end" => End });

#[derive(Clone, PartialEq, Debug)]
pub enum Percent {
    Value(f64),
    Calc(Box<Calc>),
}

fn decimal(v: f32) -> f64 {
    v.to_string().parse::<f64>().unwrap_or(0.0)
}

impl Percent {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let start = input.position();
        let token = input.next()?.clone();
        match token {
            Token::Percentage { unit_value, .. } => {
                let fits = |v: &f64| v.abs() <= f64::from(f32::MAX);
                let written = input.slice_from(start).trim().strip_suffix('%').and_then(|n| n.parse::<f64>().ok()).filter(fits);
                Ok(Percent::Value(written.unwrap_or_else(|| decimal(finite(unit_value * 100.0)))))
            }
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(Percent::Calc(Box::new(parse_math_function(input, &name, Accept::Percentage)?)))
            }
            _ => invalid(),
        }
    }

    fn compute(&self, cx: &Context) -> f64 {
        match self {
            Percent::Value(v) => *v,
            Percent::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) => decimal(finite(l.value)),
                _ => 0.0,
            },
        }
    }
}

impl ToCss for Percent {
    fn to_css(&self, dest: &mut String) {
        match self {
            Percent::Value(v) => write_percent(dest, *v),
            Percent::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct LinearStop {
    pub output: NumberOrCalc,
    pub first: Option<Percent>,
    pub second: Option<Percent>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Easing {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(BezierNumber, BezierNumber, BezierNumber, BezierNumber),
    Steps(IntegerOrCalc, StepPosition),
    LinearFunction(Vec<LinearStop>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct BezierNumber {
    pub value: NumberOrCalc,
    pub exact: Option<f64>,
}

impl BezierNumber {
    fn compute(&self, cx: &Context) -> f64 {
        let v = self.exact.unwrap_or_else(|| f64::from(self.value.compute(cx)));
        if v.is_finite() { v } else { 0.0 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedEasing {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(f64, f64, f64, f64),
    Steps(i32, StepPosition),
    LinearFunction(Vec<(f32, f64)>),
}

fn linear_stop(input: &mut Parser) -> PResult<LinearStop> {
    let number = |i: &mut Parser| NumberOrCalc::parse_with(i, Accept::Number);
    let leading = input.try_parse(Percent::parse).ok();
    let leading_second = if leading.is_some() { input.try_parse(Percent::parse).ok() } else { None };
    let output = number(input)?;
    if leading.is_some() {
        return Ok(LinearStop { output, first: leading, second: leading_second });
    }
    let first = input.try_parse(Percent::parse).ok();
    let second = if first.is_some() { input.try_parse(Percent::parse).ok() } else { None };
    Ok(LinearStop { output, first, second })
}

fn unit_range(n: &NumberOrCalc) -> bool {
    match n {
        NumberOrCalc::Value(v) => (0.0..=1.0).contains(v),
        NumberOrCalc::Calc(_) => true,
    }
}

impl Parse for Easing {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Ident(ref ident) => Ok(match ident.to_ascii_lowercase().as_str() {
                "linear" => Easing::Linear,
                "ease" => Easing::Ease,
                "ease-in" => Easing::EaseIn,
                "ease-out" => Easing::EaseOut,
                "ease-in-out" => Easing::EaseInOut,
                "step-start" => Easing::Steps(IntegerOrCalc::Value(1), StepPosition::Start),
                "step-end" => Easing::Steps(IntegerOrCalc::Value(1), StepPosition::End),
                _ => return invalid(),
            }),
            Token::Function(ref name) => {
                let name = name.to_ascii_lowercase();
                input.parse_nested_block(|i| {
                    let easing = match name.as_str() {
                        "cubic-bezier" => {
                            let number = |i: &mut Parser| -> PResult<BezierNumber> {
                                let start = i.position();
                                let value = NumberOrCalc::parse_with(i, Accept::Number)?;
                                let exact = match value {
                                    NumberOrCalc::Value(_) => i.slice_from(start).trim().parse::<f64>().ok().filter(|v| v.is_finite()),
                                    NumberOrCalc::Calc(_) => None,
                                };
                                Ok(BezierNumber { value, exact })
                            };
                            let x1 = number(i)?;
                            i.expect_comma()?;
                            let y1 = number(i)?;
                            i.expect_comma()?;
                            let x2 = number(i)?;
                            i.expect_comma()?;
                            let y2 = number(i)?;
                            if !unit_range(&x1.value) || !unit_range(&x2.value) {
                                return invalid();
                            }
                            Easing::CubicBezier(x1, y1, x2, y2)
                        }
                        "steps" => {
                            let count = IntegerOrCalc::parse(i)?;
                            if let IntegerOrCalc::Calc(c) = &count
                                && c.numeric().is_some_and(|leaf| leaf.value.is_nan())
                            {
                                return invalid();
                            }
                            let position = if i.try_parse(|i| i.expect_comma()).is_ok() { StepPosition::parse(i)? } else { StepPosition::End };
                            let least = if position == StepPosition::JumpNone { 2 } else { 1 };
                            if matches!(count, IntegerOrCalc::Value(v) if v < least) {
                                return invalid();
                            }
                            Easing::Steps(count, position)
                        }
                        "linear" => {
                            let mut stops = vec![linear_stop(i)?];
                            while i.try_parse(|i| i.expect_comma()).is_ok() {
                                if stops.len() == limits::LINEAR_STOPS {
                                    return invalid();
                                }
                                stops.push(linear_stop(i)?);
                            }
                            if stops.len() < 2 {
                                return invalid();
                            }
                            Easing::LinearFunction(stops)
                        }
                        _ => return invalid(),
                    };
                    i.expect_exhausted()?;
                    Ok(easing)
                })
            }
            _ => invalid(),
        }
    }
}

fn write_steps<N: ToCss>(dest: &mut String, count: &N, position: StepPosition) {
    dest.push_str("steps(");
    count.to_css(dest);
    if !matches!(position, StepPosition::End | StepPosition::JumpEnd) {
        dest.push_str(", ");
        position.to_css(dest);
    }
    dest.push(')');
}

struct Int(i32);

impl ToCss for Int {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&self.0.to_string());
    }
}

impl ToCss for Easing {
    fn to_css(&self, dest: &mut String) {
        match self {
            Easing::Linear => dest.push_str("linear"),
            Easing::Ease => dest.push_str("ease"),
            Easing::EaseIn => dest.push_str("ease-in"),
            Easing::EaseOut => dest.push_str("ease-out"),
            Easing::EaseInOut => dest.push_str("ease-in-out"),
            Easing::CubicBezier(x1, y1, x2, y2) => {
                dest.push_str("cubic-bezier(");
                for (i, n) in [x1, y1, x2, y2].into_iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    n.value.to_css(dest);
                }
                dest.push(')');
            }
            Easing::Steps(count, position) => write_steps(dest, count, *position),
            Easing::LinearFunction(stops) => {
                dest.push_str("linear(");
                for (i, stop) in stops.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    stop.output.to_css(dest);
                    for p in [&stop.first, &stop.second].into_iter().flatten() {
                        dest.push(' ');
                        p.to_css(dest);
                    }
                }
                dest.push(')');
            }
        }
    }
}

fn expand_stops(stops: &[LinearStop], cx: &Context) -> Vec<(f32, f64)> {
    let mut points: Vec<(f32, Option<f64>)> = Vec::with_capacity(stops.len());
    for stop in stops {
        let output = finite(stop.output.compute(cx));
        points.push((output, stop.first.as_ref().map(|p| p.compute(cx))));
        if let Some(second) = &stop.second {
            points.push((output, Some(second.compute(cx))));
        }
    }
    if let Some(first) = points.first_mut()
        && first.1.is_none()
    {
        first.1 = Some(0.0);
    }
    if let Some(last) = points.last_mut()
        && last.1.is_none()
    {
        last.1 = Some(100.0);
    }
    let mut largest = f64::NEG_INFINITY;
    for point in points.iter_mut() {
        if let Some(p) = point.1 {
            largest = largest.max(p);
            point.1 = Some(largest);
        }
    }
    let mut out: Vec<(f32, f64)> = Vec::with_capacity(points.len());
    let mut i = 0;
    while let Some((output, input)) = points.get(i).copied() {
        match input {
            Some(p) => {
                out.push((output, p));
                i += 1;
            }
            None => {
                let previous = out.last().map_or(0.0, |(_, p)| *p);
                let run = points.iter().skip(i).take_while(|(_, p)| p.is_none()).count();
                let next = points.get(i + run).and_then(|(_, p)| *p).unwrap_or(100.0);
                for (k, (o, _)) in points.iter().skip(i).take(run).enumerate() {
                    out.push((*o, previous + (next - previous) * (k as f64 + 1.0) / (run as f64 + 1.0)));
                }
                i += run;
            }
        }
    }
    out
}

fn write_percent(dest: &mut String, v: f64) {
    if v.abs() >= 1e15 {
        write_number(dest, v as f32);
        dest.push('%');
        return;
    }
    let text = format!("{v:.6}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text.as_str() };
    dest.push_str(if text == "-0" { "0" } else { text });
    dest.push('%');
}

impl ToComputed for Easing {
    type Computed = ComputedEasing;
    fn to_computed(&self, cx: &Context) -> ComputedEasing {
        match self {
            Easing::Linear => ComputedEasing::Linear,
            Easing::Ease => ComputedEasing::Ease,
            Easing::EaseIn => ComputedEasing::EaseIn,
            Easing::EaseOut => ComputedEasing::EaseOut,
            Easing::EaseInOut => ComputedEasing::EaseInOut,
            Easing::CubicBezier(x1, y1, x2, y2) => {
                let unit = |n: &BezierNumber| n.compute(cx).clamp(0.0, 1.0);
                ComputedEasing::CubicBezier(unit(x1), y1.compute(cx), unit(x2), y2.compute(cx))
            }
            Easing::Steps(count, position) => {
                let least = if *position == StepPosition::JumpNone { 2 } else { 1 };
                ComputedEasing::Steps(count.compute(cx).max(least), *position)
            }
            Easing::LinearFunction(stops) => ComputedEasing::LinearFunction(expand_stops(stops, cx)),
        }
    }
}

impl ToCss for ComputedEasing {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedEasing::Linear => dest.push_str("linear"),
            ComputedEasing::Ease => dest.push_str("ease"),
            ComputedEasing::EaseIn => dest.push_str("ease-in"),
            ComputedEasing::EaseOut => dest.push_str("ease-out"),
            ComputedEasing::EaseInOut => dest.push_str("ease-in-out"),
            ComputedEasing::CubicBezier(x1, y1, x2, y2) => {
                dest.push_str("cubic-bezier(");
                for (i, n) in [x1, y1, x2, y2].into_iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    write_number(dest, *n as f32);
                }
                dest.push(')');
            }
            ComputedEasing::Steps(count, position) => write_steps(dest, &Int(*count), *position),
            ComputedEasing::LinearFunction(points) => {
                dest.push_str("linear(");
                for (i, (output, input)) in points.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    write_number(dest, *output);
                    dest.push(' ');
                    write_percent(dest, *input);
                }
                dest.push(')');
            }
        }
    }
}

fn reserved(ident: &str) -> bool {
    CssWide::from_ident(ident).is_some() || ident.eq_ignore_ascii_case("default")
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TransitionProperty {
    All,
    Ident(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TransitionProperties {
    None,
    List(Vec<TransitionProperty>),
}

impl TransitionProperty {
    pub fn parse_single(input: &mut Parser) -> PResult<Option<TransitionProperty>> {
        let ident = input.expect_ident()?.clone();
        if reserved(&ident) {
            return invalid();
        }
        Ok(if ident.eq_ignore_ascii_case("none") {
            None
        } else if ident.eq_ignore_ascii_case("all") {
            Some(TransitionProperty::All)
        } else {
            Some(TransitionProperty::Ident(ident.as_ref().to_owned()))
        })
    }
}

impl ToCss for TransitionProperty {
    fn to_css(&self, dest: &mut String) {
        match self {
            TransitionProperty::All => dest.push_str("all"),
            TransitionProperty::Ident(i) => write_ident(dest, i),
        }
    }
}

impl Parse for TransitionProperties {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut list = Vec::new();
        loop {
            match TransitionProperty::parse_single(input)? {
                Some(p) => list.push(p),
                None if list.is_empty() && input.is_exhausted() => return Ok(TransitionProperties::None),
                None => return invalid(),
            }
            if input.try_parse(|i| i.expect_comma()).is_err() {
                return Ok(TransitionProperties::List(list));
            }
            if list.len() == limits::BACKGROUND_LAYERS {
                return invalid();
            }
        }
    }
}

impl ToCss for TransitionProperties {
    fn to_css(&self, dest: &mut String) {
        match self {
            TransitionProperties::None => dest.push_str("none"),
            TransitionProperties::List(list) => {
                for (i, p) in list.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    p.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for TransitionProperties {
    type Computed = TransitionProperties;
    fn to_computed(&self, _cx: &Context) -> TransitionProperties {
        self.clone()
    }
}

resolved_as_computed!(TransitionProperties);
resolved_as_computed!(AnimationName, Composition, ComputedEasing, ComputedIterationCount, Direction, FillMode, PlayState, ComputedTimeline, TransitionBehavior);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AnimationName {
    None,
    Name(String),
}

impl Parse for AnimationName {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Ident(ref ident) if ident.eq_ignore_ascii_case("none") => Ok(AnimationName::None),
            Token::Ident(ref ident) if !reserved(ident) => Ok(AnimationName::Name(ident.as_ref().to_owned())),
            Token::QuotedString(ref text) if !text.is_empty() => Ok(AnimationName::Name(text.as_ref().to_owned())),
            _ => invalid(),
        }
    }
}

impl ToCss for AnimationName {
    fn to_css(&self, dest: &mut String) {
        match self {
            AnimationName::None => dest.push_str("none"),
            AnimationName::Name(name) if reserved(name) || name.eq_ignore_ascii_case("none") || name.ends_with(char::is_whitespace) => write_string(dest, name),
            AnimationName::Name(name) => write_ident(dest, name),
        }
    }
}

impl ToComputed for AnimationName {
    type Computed = AnimationName;
    fn to_computed(&self, _cx: &Context) -> AnimationName {
        self.clone()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum IterationCount {
    Infinite,
    Number(NumberOrCalc),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedIterationCount {
    Infinite,
    Number(f32),
}

impl Parse for IterationCount {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("infinite")).is_ok() {
            return Ok(IterationCount::Infinite);
        }
        match NumberOrCalc::parse_with(input, Accept::Number)? {
            NumberOrCalc::Value(v) if v < 0.0 => invalid(),
            n => Ok(IterationCount::Number(n)),
        }
    }
}

impl ToCss for IterationCount {
    fn to_css(&self, dest: &mut String) {
        match self {
            IterationCount::Infinite => dest.push_str("infinite"),
            IterationCount::Number(n) => n.to_css(dest),
        }
    }
}

impl ToComputed for IterationCount {
    type Computed = ComputedIterationCount;
    fn to_computed(&self, cx: &Context) -> ComputedIterationCount {
        match self {
            IterationCount::Infinite => ComputedIterationCount::Infinite,
            IterationCount::Number(n) => ComputedIterationCount::Number(finite(n.compute(cx)).max(0.0)),
        }
    }
}

impl ToCss for ComputedIterationCount {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedIterationCount::Infinite => dest.push_str("infinite"),
            ComputedIterationCount::Number(n) => write_number(dest, *n),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TimelineInset<L> {
    Auto,
    Length(L),
}

#[derive(Clone, PartialEq, Debug)]
pub enum TimelineOf<L> {
    Auto,
    None,
    Named(String),
    Scroll { scroller: &'static str, axis: &'static str },
    View { axis: &'static str, inset: [TimelineInset<L>; 2] },
}

pub type Timeline = TimelineOf<LengthPercentage>;
pub type ComputedTimeline = TimelineOf<super::calc::ComputedLp>;

const AXES: &[&str] = &["block", "inline", "x", "y"];
const SCROLLERS: &[&str] = &["nearest", "root", "self"];

fn timeline_keyword(input: &mut Parser, words: &'static [&'static str]) -> Option<&'static str> {
    input
        .try_parse(|i| {
            let ident = i.expect_ident()?.to_ascii_lowercase();
            match words.iter().find(|w| **w == ident) {
                Some(w) => Ok(*w),
                None => invalid(),
            }
        })
        .ok()
}

pub(crate) fn timeline_inset(input: &mut Parser) -> Option<TimelineInset<LengthPercentage>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Some(TimelineInset::Auto);
    }
    input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true)).ok().map(TimelineInset::Length)
}

impl Parse for Timeline {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(name) = input.try_parse(|i| i.expect_function().map(|n| n.to_ascii_lowercase())) {
            return input.parse_nested_block(|i| match name.as_str() {
                "scroll" => {
                    let (mut scroller, mut axis) = (None, None);
                    for _ in 0..2 {
                        if scroller.is_none()
                            && let Some(s) = timeline_keyword(i, SCROLLERS)
                        {
                            scroller = Some(s);
                        } else if axis.is_none()
                            && let Some(a) = timeline_keyword(i, AXES)
                        {
                            axis = Some(a);
                        }
                    }
                    i.expect_exhausted()?;
                    Ok(TimelineOf::Scroll { scroller: scroller.unwrap_or("nearest"), axis: axis.unwrap_or("block") })
                }
                "view" => {
                    let mut axis = timeline_keyword(i, AXES);
                    let mut insets = Vec::new();
                    while insets.len() < 2
                        && let Some(inset) = timeline_inset(i)
                    {
                        insets.push(inset);
                    }
                    if axis.is_none() {
                        axis = timeline_keyword(i, AXES);
                    }
                    i.expect_exhausted()?;
                    let mut insets = insets.into_iter();
                    let first = insets.next().unwrap_or(TimelineInset::Auto);
                    let second = insets.next().unwrap_or_else(|| first.clone());
                    Ok(TimelineOf::View { axis: axis.unwrap_or("block"), inset: [first, second] })
                }
                _ => invalid(),
            });
        }
        let ident = input.expect_ident()?.clone();
        if ident.eq_ignore_ascii_case("auto") {
            Ok(TimelineOf::Auto)
        } else if ident.eq_ignore_ascii_case("none") {
            Ok(TimelineOf::None)
        } else if ident.starts_with("--") && ident.len() > 2 {
            Ok(TimelineOf::Named(ident.as_ref().to_owned()))
        } else {
            invalid()
        }
    }
}

impl<L: ToCss + PartialEq> ToCss for TimelineOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TimelineOf::Auto => dest.push_str("auto"),
            TimelineOf::None => dest.push_str("none"),
            TimelineOf::Named(name) => write_ident(dest, name),
            TimelineOf::Scroll { scroller, axis } => {
                let parts: Vec<&str> = [(*scroller, "nearest"), (*axis, "block")].iter().filter(|(v, d)| v != d).map(|(v, _)| *v).collect();
                dest.push_str("scroll(");
                dest.push_str(&parts.join(" "));
                dest.push(')');
            }
            TimelineOf::View { axis, inset } => {
                let mut parts: Vec<String> = Vec::new();
                if *axis != "block" {
                    parts.push((*axis).to_owned());
                }
                let pair = inset_pair_css(inset);
                if pair != "auto" {
                    parts.push(pair);
                }
                dest.push_str("view(");
                dest.push_str(&parts.join(" "));
                dest.push(')');
            }
        }
    }
}

pub(crate) fn inset_pair_css<L: ToCss + PartialEq>(pair: &[TimelineInset<L>; 2]) -> String {
    let text = |i: &TimelineInset<L>| match i {
        TimelineInset::Auto => "auto".to_owned(),
        TimelineInset::Length(l) => {
            let mut s = String::new();
            l.to_css(&mut s);
            s
        }
    };
    let [first, second] = pair;
    if first == second { text(first) } else { format!("{} {}", text(first), text(second)) }
}

pub(crate) fn compute_inset(inset: &TimelineInset<LengthPercentage>, cx: &Context) -> TimelineInset<super::calc::ComputedLp> {
    match inset {
        TimelineInset::Auto => TimelineInset::Auto,
        TimelineInset::Length(l) => TimelineInset::Length(l.compute(cx, Range::All)),
    }
}

impl ToComputed for Timeline {
    type Computed = ComputedTimeline;
    fn to_computed(&self, cx: &Context) -> ComputedTimeline {
        match self {
            TimelineOf::Auto => TimelineOf::Auto,
            TimelineOf::None => TimelineOf::None,
            TimelineOf::Named(n) => TimelineOf::Named(n.clone()),
            TimelineOf::Scroll { scroller, axis } => TimelineOf::Scroll { scroller, axis },
            TimelineOf::View { axis, inset } => TimelineOf::View { axis, inset: inset.clone().map(|i| compute_inset(&i, cx)) },
        }
    }
}

pub const RANGE_NAMES: [&str; 7] = ["cover", "contain", "entry", "exit", "entry-crossing", "exit-crossing", "scroll"];

#[derive(Clone, PartialEq, Debug)]
pub enum RangeEdgeOf<L, const END: bool> {
    Normal,
    Offset(L),
    Named(&'static str, Option<L>),
}

pub type RangeStart = RangeEdgeOf<LengthPercentage, false>;
pub type RangeEnd = RangeEdgeOf<LengthPercentage, true>;

fn range_name(input: &mut Parser) -> Option<&'static str> {
    timeline_keyword(input, &RANGE_NAMES)
}

impl<const END: bool> Parse for RangeEdgeOf<LengthPercentage, END> {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            return Ok(RangeEdgeOf::Normal);
        }
        if let Some(name) = range_name(input) {
            let offset = input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true)).ok();
            let default = if END { 100.0 } else { 0.0 };
            let offset = offset.filter(|o| !matches!(o, LengthPercentage::Percentage(p) if *p == default));
            return Ok(RangeEdgeOf::Named(name, offset));
        }
        Ok(RangeEdgeOf::Offset(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl<L: ToCss, const END: bool> ToCss for RangeEdgeOf<L, END> {
    fn to_css(&self, dest: &mut String) {
        match self {
            RangeEdgeOf::Normal => dest.push_str("normal"),
            RangeEdgeOf::Offset(l) => l.to_css(dest),
            RangeEdgeOf::Named(name, offset) => {
                dest.push_str(name);
                if let Some(o) = offset {
                    dest.push(' ');
                    o.to_css(dest);
                }
            }
        }
    }
}

impl<const END: bool> ToComputed for RangeEdgeOf<LengthPercentage, END> {
    type Computed = RangeEdgeOf<super::calc::ComputedLp, END>;
    fn to_computed(&self, cx: &Context) -> Self::Computed {
        match self {
            RangeEdgeOf::Normal => RangeEdgeOf::Normal,
            RangeEdgeOf::Offset(l) => RangeEdgeOf::Offset(l.compute(cx, Range::All)),
            RangeEdgeOf::Named(name, offset) => {
                let default = if END { 100.0 } else { 0.0 };
                let offset = offset.as_ref().map(|o| o.compute(cx, Range::All));
                RangeEdgeOf::Named(name, offset.filter(|o| !matches!(o, super::calc::ComputedLp::Percent(p) if *p == default)))
            }
        }
    }
}

impl<const END: bool> super::ToResolved for RangeEdgeOf<super::calc::ComputedLp, END> {
    fn to_resolved(&self, _cx: &super::ResolveContext, dest: &mut String) {
        self.to_css(dest);
    }
}

pub type RangeStarts = List<RangeStart>;
pub type RangeEnds = List<RangeEnd>;

pub type Durations = List<Duration>;
pub type Delays = List<Delay>;
pub type AnimationDurations = List<AnimationDuration>;
pub type Easings = List<Easing>;
pub type TransitionBehaviors = List<TransitionBehavior>;
pub type AnimationNames = List<AnimationName>;
pub type IterationCounts = List<IterationCount>;
pub type Directions = List<Direction>;
pub type FillModes = List<FillMode>;
pub type PlayStates = List<PlayState>;
pub type Compositions = List<Composition>;
pub type Timelines = List<Timeline>;

#[cfg(test)]
mod tests {
    use super::*;

    fn easing(text: &str) -> Option<String> {
        let mut p = Parser::new(text);
        p.parse_entirely(Easing::parse).ok().map(|e| e.css())
    }

    #[test]
    fn easings_parse_and_serialize() {
        assert_eq!(easing("step-start").as_deref(), Some("steps(1, start)"));
        assert_eq!(easing("steps(2, jump-end)").as_deref(), Some("steps(2)"));
        assert_eq!(easing("steps(1, jump-none)"), None);
        assert_eq!(easing("steps(calc(0/0), jump-none)"), None);
        assert_eq!(easing("steps(calc(1), jump-none)").as_deref(), Some("steps(calc(1), jump-none)"));
        assert_eq!(easing("cubic-bezier(1.1, 0, 0, 0)"), None);
        assert_eq!(easing("linear(0% 0, 100% 1)").as_deref(), Some("linear(0 0%, 1 100%)"));
        assert_eq!(easing("linear(0% 0 50%, 1)"), None);
        assert_eq!(easing("linear(0)"), None);
        assert_eq!(easing(&format!("linear(0{})", ", 1".repeat(limits::LINEAR_STOPS))), None);
        let huge = easing("linear(0 1e300%, 1 -1e300%, 1 3e38%)").unwrap();
        assert!(huge.len() < 200, "{huge}");
        assert_eq!(easing(&huge).as_deref(), Some(huge.as_str()));
    }
}
