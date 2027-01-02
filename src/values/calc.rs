use cssparser::{Parser, Token};

use super::length::Range;
use super::random::{KeyForm, RandomName, Third};
use super::{Context, PResult, ToCss, Uses, invalid, write_number};
use crate::limits;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Base {
    Length,
    Angle,
    Time,
    Frequency,
    Resolution,
    Flex,
    Percent,
}

const BASES: [Base; 6] = [Base::Length, Base::Angle, Base::Time, Base::Frequency, Base::Resolution, Base::Flex];

macro_rules! units {
    ($($variant:ident $name:literal $base:ident $factor:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Unit {
            Number,
            Percent,
            $($variant,)*
        }

        impl Unit {
            pub fn from_name(name: &str) -> Option<Unit> {
                $(if name.eq_ignore_ascii_case($name) { return Some(Unit::$variant); })*
                None
            }

            pub fn name(self) -> &'static str {
                match self {
                    Unit::Number => "",
                    Unit::Percent => "%",
                    $(Unit::$variant => $name,)*
                }
            }

            pub fn base(self) -> Option<Base> {
                match self {
                    Unit::Number => None,
                    Unit::Percent => Some(Base::Percent),
                    $(Unit::$variant => Some(Base::$base),)*
                }
            }

            pub(crate) fn asks_the_font(self) -> bool {
                matches!(
                    self,
                    Unit::Ex | Unit::Rex | Unit::Cap | Unit::Rcap | Unit::Ch | Unit::Rch | Unit::Ic | Unit::Ric | Unit::Lh | Unit::Rlh
                )
            }

            pub(crate) fn canonical_factor(self) -> Option<f32> {
                match self {
                    Unit::Number | Unit::Percent => None,
                    $(Unit::$variant => $factor,)*
                }
            }
        }
    };
}

units! {
    Px "px" Length Some(1.0);
    Cm "cm" Length Some(96.0 / 2.54);
    Mm "mm" Length Some(96.0 / 25.4);
    Q "q" Length Some(96.0 / 101.6);
    In "in" Length Some(96.0);
    Pt "pt" Length Some(96.0 / 72.0);
    Pc "pc" Length Some(16.0);
    Em "em" Length None;
    Rem "rem" Length None;
    Ex "ex" Length None;
    Rex "rex" Length None;
    Cap "cap" Length None;
    Rcap "rcap" Length None;
    Ch "ch" Length None;
    Rch "rch" Length None;
    Ic "ic" Length None;
    Ric "ric" Length None;
    Lh "lh" Length None;
    Rlh "rlh" Length None;
    Vw "vw" Length None;
    Vh "vh" Length None;
    Vi "vi" Length None;
    Vb "vb" Length None;
    Vmin "vmin" Length None;
    Vmax "vmax" Length None;
    Svw "svw" Length None;
    Svh "svh" Length None;
    Svi "svi" Length None;
    Svb "svb" Length None;
    Svmin "svmin" Length None;
    Svmax "svmax" Length None;
    Lvw "lvw" Length None;
    Lvh "lvh" Length None;
    Lvi "lvi" Length None;
    Lvb "lvb" Length None;
    Lvmin "lvmin" Length None;
    Lvmax "lvmax" Length None;
    Dvw "dvw" Length None;
    Dvh "dvh" Length None;
    Dvi "dvi" Length None;
    Dvb "dvb" Length None;
    Dvmin "dvmin" Length None;
    Dvmax "dvmax" Length None;
    Cqw "cqw" Length None;
    Cqh "cqh" Length None;
    Cqi "cqi" Length None;
    Cqb "cqb" Length None;
    Cqmin "cqmin" Length None;
    Cqmax "cqmax" Length None;
    Deg "deg" Angle Some(1.0);
    Rad "rad" Angle Some(180.0 / std::f32::consts::PI);
    Grad "grad" Angle Some(0.9);
    Turn "turn" Angle Some(360.0);
    S "s" Time Some(1.0);
    Ms "ms" Time Some(0.001);
    Hz "hz" Frequency Some(1.0);
    Khz "khz" Frequency Some(1000.0);
    Dppx "dppx" Resolution Some(1.0);
    X "x" Resolution Some(1.0);
    Dpi "dpi" Resolution Some(1.0 / 96.0);
    Dpcm "dpcm" Resolution Some(2.54 / 96.0);
    Fr "fr" Flex None;
}

impl Unit {
    pub fn canonical(self) -> Unit {
        match self.base() {
            Some(Base::Length) if self.canonical_factor().is_some() => Unit::Px,
            Some(Base::Angle) => Unit::Deg,
            Some(Base::Time) => Unit::S,
            Some(Base::Frequency) => Unit::Hz,
            Some(Base::Resolution) => Unit::Dppx,
            _ => self,
        }
    }

    pub fn is_absolute(self) -> bool {
        self.canonical_factor().is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct CssType {
    length: i8,
    angle: i8,
    time: i8,
    frequency: i8,
    resolution: i8,
    flex: i8,
    percent: i8,
    hint: Option<Base>,
}

impl CssType {
    fn get(&self, base: Base) -> i8 {
        match base {
            Base::Length => self.length,
            Base::Angle => self.angle,
            Base::Time => self.time,
            Base::Frequency => self.frequency,
            Base::Resolution => self.resolution,
            Base::Flex => self.flex,
            Base::Percent => self.percent,
        }
    }

    fn slot(&mut self, base: Base) -> &mut i8 {
        match base {
            Base::Length => &mut self.length,
            Base::Angle => &mut self.angle,
            Base::Time => &mut self.time,
            Base::Frequency => &mut self.frequency,
            Base::Resolution => &mut self.resolution,
            Base::Flex => &mut self.flex,
            Base::Percent => &mut self.percent,
        }
    }

    fn of(base: Base) -> CssType {
        let mut t = CssType::default();
        *t.slot(base) = 1;
        t
    }

    fn apply_hint(&mut self, hint: Base) {
        if hint != Base::Percent {
            let p = self.percent;
            let s = self.slot(hint);
            *s = s.saturating_add(p);
            self.percent = 0;
        }
        self.hint = Some(hint);
    }

    fn same_exponents(&self, other: &CssType) -> bool {
        BASES.iter().chain(std::iter::once(&Base::Percent)).all(|b| self.get(*b) == other.get(*b))
    }

    fn has_non_percent(&self) -> bool {
        BASES.iter().any(|b| self.get(*b) != 0)
    }

    fn only(&self, base: Base) -> bool {
        BASES.iter().chain(std::iter::once(&Base::Percent)).all(|b| self.get(*b) == if *b == base { 1 } else { 0 })
    }

    fn is_number(&self) -> bool {
        BASES.iter().chain(std::iter::once(&Base::Percent)).all(|b| self.get(*b) == 0)
    }

    fn add(self, other: CssType) -> Option<CssType> {
        let (mut a, mut b) = (self, other);
        match (a.hint, b.hint) {
            (Some(x), Some(y)) if x != y => return None,
            (Some(h), None) => b.apply_hint(h),
            (None, Some(h)) => a.apply_hint(h),
            _ => {}
        }
        if a.same_exponents(&b) {
            return Some(a);
        }
        if a.hint == Some(Base::Percent) || b.hint == Some(Base::Percent) {
            return None;
        }
        if (a.percent != 0 || b.percent != 0) && (a.has_non_percent() || b.has_non_percent()) {
            for base in BASES {
                let (mut a2, mut b2) = (a, b);
                a2.apply_hint(base);
                b2.apply_hint(base);
                if a2.same_exponents(&b2) {
                    return Some(a2);
                }
            }
        }
        None
    }

    fn multiply(self, other: CssType) -> Option<CssType> {
        let (mut a, mut b) = (self, other);
        match (a.hint, b.hint) {
            (Some(x), Some(y)) if x != y => return None,
            (Some(h), None) => b.apply_hint(h),
            (None, Some(h)) => a.apply_hint(h),
            _ => {}
        }
        for base in BASES.iter().chain(std::iter::once(&Base::Percent)) {
            let v = b.get(*base);
            let s = a.slot(*base);
            *s = s.checked_add(v)?;
        }
        Some(a)
    }

    fn invert(self) -> CssType {
        let mut t = self;
        for base in BASES.iter().chain(std::iter::once(&Base::Percent)) {
            let s = t.slot(*base);
            *s = s.saturating_neg();
        }
        t
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Accept {
    Number,
    NumberOfLengthPercentages,
    Integer,
    Percentage,
    NumberOrPercentage,
    NumberOrAngle,
    Length,
    LengthPercentage,
    Angle,
    AnglePercentage,
    Time,
    Frequency,
    Resolution,
    Flex,
}

impl Accept {
    fn percent_comparable(self) -> bool {
        matches!(self, Accept::Percentage | Accept::NumberOrPercentage)
    }

    fn percent_basis(self) -> Option<Base> {
        match self {
            Accept::LengthPercentage | Accept::NumberOfLengthPercentages => Some(Base::Length),
            Accept::AnglePercentage => Some(Base::Angle),
            _ => None,
        }
    }

    fn allows_percent(self) -> bool {
        matches!(self, Accept::Percentage | Accept::NumberOrPercentage | Accept::LengthPercentage | Accept::AnglePercentage | Accept::NumberOfLengthPercentages)
    }

    fn matches(self, t: &CssType) -> bool {
        match self {
            Accept::Number | Accept::Integer | Accept::NumberOfLengthPercentages => t.is_number(),
            Accept::Percentage => t.only(Base::Percent),
            Accept::NumberOrPercentage => t.is_number() || t.only(Base::Percent),
            Accept::NumberOrAngle => t.is_number() || (t.only(Base::Angle) && t.hint.is_none()),
            Accept::Length => t.only(Base::Length) && t.hint.is_none(),
            Accept::LengthPercentage => t.only(Base::Length) && matches!(t.hint, None | Some(Base::Length)),
            Accept::Angle => t.only(Base::Angle) && t.hint.is_none(),
            Accept::AnglePercentage => t.only(Base::Angle) && matches!(t.hint, None | Some(Base::Angle)),
            Accept::Time => t.only(Base::Time) && t.hint.is_none(),
            Accept::Frequency => t.only(Base::Frequency) && t.hint.is_none(),
            Accept::Resolution => t.only(Base::Resolution) && t.hint.is_none(),
            Accept::Flex => t.only(Base::Flex) && t.hint.is_none(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Leaf {
    pub value: f32,
    pub unit: Unit,
}

impl Leaf {
    pub fn number(value: f32) -> Leaf {
        Leaf { value, unit: Unit::Number }
    }

    pub fn degrees(self) -> f32 {
        match self.unit {
            Unit::Rad => self.value.to_degrees(),
            Unit::Grad => self.value * 0.9,
            Unit::Turn => self.value * 360.0,
            _ => self.value,
        }
    }

    pub fn degrees_f64(self) -> f64 {
        let v = f64::from(self.value);
        match self.unit {
            Unit::Rad => v.to_degrees(),
            Unit::Grad => v * 0.9,
            Unit::Turn => v * 360.0,
            _ => v,
        }
    }

    fn canonical(self) -> Leaf {
        match self.unit.canonical_factor() {
            Some(f) => Leaf { value: self.value * f, unit: self.unit.canonical() },
            None => self,
        }
    }

    fn to_css(self, dest: &mut String) {
        if !self.value.is_finite() {
            dest.push_str(if self.value.is_nan() {
                "NaN"
            } else if self.value > 0.0 {
                "infinity"
            } else {
                "-infinity"
            });
            if self.unit != Unit::Number {
                dest.push_str(" * 1");
                dest.push_str(self.unit.name());
            }
            return;
        }
        write_number(dest, self.value);
        dest.push_str(self.unit.name());
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoundingStrategy {
    Nearest,
    Up,
    Down,
    ToZero,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Func {
    Min,
    Max,
    Clamp,
    Round(RoundingStrategy),
    Mod,
    Rem,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Pow,
    Sqrt,
    Hypot,
    Log,
    Exp,
    Abs,
    Sign,
    Progress { clamp: bool },
    SiblingIndex,
    SiblingCount,
}

impl Func {
    fn name(self) -> &'static str {
        match self {
            Func::Min => "min",
            Func::Max => "max",
            Func::Clamp => "clamp",
            Func::Round(_) => "round",
            Func::Mod => "mod",
            Func::Rem => "rem",
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Atan2 => "atan2",
            Func::Pow => "pow",
            Func::Sqrt => "sqrt",
            Func::Hypot => "hypot",
            Func::Log => "log",
            Func::Exp => "exp",
            Func::Abs => "abs",
            Func::Sign => "sign",
            Func::Progress { .. } => "progress",
            Func::SiblingIndex => "sibling-index",
            Func::SiblingCount => "sibling-count",
        }
    }

    fn is_of_numbers(self) -> bool {
        use Func::*;
        matches!(self, Sin | Cos | Tan | Asin | Acos | Atan | Atan2 | Pow | Sqrt | Log | Exp)
    }

    fn from_name(name: &str) -> Option<Func> {
        let lower = name.to_ascii_lowercase();
        Some(match lower.as_str() {
            "min" => Func::Min,
            "max" => Func::Max,
            "clamp" => Func::Clamp,
            "round" => Func::Round(RoundingStrategy::Nearest),
            "mod" => Func::Mod,
            "rem" => Func::Rem,
            "sin" => Func::Sin,
            "cos" => Func::Cos,
            "tan" => Func::Tan,
            "asin" => Func::Asin,
            "acos" => Func::Acos,
            "atan" => Func::Atan,
            "atan2" => Func::Atan2,
            "pow" => Func::Pow,
            "sqrt" => Func::Sqrt,
            "hypot" => Func::Hypot,
            "log" => Func::Log,
            "exp" => Func::Exp,
            "abs" => Func::Abs,
            "sign" => Func::Sign,
            "progress" => Func::Progress { clamp: true },
            "sibling-index" => Func::SiblingIndex,
            "sibling-count" => Func::SiblingCount,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Leaf(Leaf),
    NoneArg,
    Channel(&'static str),
    Size,
    Sum(Vec<Node>),
    Product(Vec<Node>),
    Negate(Box<Node>),
    Invert(Box<Node>),
    Func(Func, Vec<Node>),
    Random(Box<Random>),
    Anchor(Box<Anchor>),
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Anchors {
    pub side: bool,
    pub size: bool,
}

impl Anchors {
    pub const NONE: Anchors = Anchors { side: false, size: false };

    pub fn allows(self, name: &str) -> bool {
        (self.side && name.eq_ignore_ascii_case("anchor")) || (self.size && name.eq_ignore_ascii_case("anchor-size"))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum AnchorQuery {
    Side(&'static str),
    SidePercent(f32),
    SideMath(Box<Node>),
    Size(&'static str),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Anchor {
    pub size: bool,
    pub name: Option<Box<str>>,
    pub query: Option<AnchorQuery>,
    pub fallback: Option<Node>,
}

const ANCHOR_SIDES: &[&str] = &["inside", "outside", "top", "left", "right", "bottom", "start", "end", "self-start", "self-end", "center"];
const ANCHOR_SIZES: &[&str] = &["width", "height", "block", "inline", "self-block", "self-inline"];

impl Anchor {
    pub(crate) fn map(&self, f: &dyn Fn(&Node) -> Node) -> Anchor {
        Anchor { size: self.size, name: self.name.clone(), query: self.query.clone(), fallback: self.fallback.as_ref().map(f) }
    }

    fn write(&self, dest: &mut String) {
        dest.push_str(if self.size { "anchor-size(" } else { "anchor(" });
        let mut parts = 0;
        if let Some(name) = &self.name {
            let _ = cssparser::serialize_identifier(name, dest);
            parts += 1;
        }
        if let Some(query) = &self.query {
            if parts > 0 {
                dest.push(' ');
            }
            match query {
                AnchorQuery::Side(word) | AnchorQuery::Size(word) => dest.push_str(word),
                AnchorQuery::SidePercent(p) => {
                    write_number(dest, *p);
                    dest.push('%');
                }
                AnchorQuery::SideMath(node) => write_math(node, dest),
            }
            parts += 1;
        }
        if let Some(fallback) = &self.fallback {
            if parts > 0 {
                dest.push_str(", ");
            }
            match fallback {
                Node::Leaf(l) => l.to_css(dest),
                other => write_math(other, dest),
            }
        }
        dest.push(')');
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum RandomKey {
    Fixed { value: Node, calc: bool },
    Cache { name: Option<Box<str>>, element: bool, ua: Option<Box<str>> },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Random {
    pub key: RandomKey,
    pub min: Node,
    pub max: Node,
    pub step: Option<Node>,
}

impl Random {
    pub(crate) fn map(&self, f: &dyn Fn(&Node) -> Node) -> Random {
        let key = match &self.key {
            RandomKey::Fixed { value, calc } => RandomKey::Fixed { value: f(value), calc: *calc },
            key => key.clone(),
        };
        Random { key, min: f(&self.min), max: f(&self.max), step: self.step.as_ref().map(f) }
    }

    pub(crate) fn any(&self, f: &dyn Fn(&Node) -> bool) -> bool {
        self.children().any(f)
    }

    pub(crate) fn children(&self) -> impl Iterator<Item = &Node> {
        let fixed = match &self.key {
            RandomKey::Fixed { value, .. } => Some(value),
            RandomKey::Cache { .. } => None,
        };
        fixed.into_iter().chain([&self.min, &self.max]).chain(self.step.as_ref())
    }
}

pub fn is_math_function(name: &str) -> bool {
    name.eq_ignore_ascii_case("calc") || name.eq_ignore_ascii_case("random") || Func::from_name(name).is_some()
}

#[derive(Clone, PartialEq, Debug)]
pub struct Calc {
    pub node: Node,
    pub accept: Accept,
    pub random: bool,
}

struct ParseState {
    accept: Accept,
    nodes: usize,
    depth: u8,
    channels: &'static [&'static str],
    size: bool,
    random: bool,
    anchors: Anchors,
}

impl ParseState {
    fn count(&mut self) -> PResult<()> {
        self.nodes += 1;
        if self.nodes > limits::CALC_NODES {
            return invalid();
        }
        Ok(())
    }

    fn leaf_type(&self, leaf: &Leaf) -> Option<CssType> {
        Some(match leaf.unit {
            Unit::Number => CssType::default(),
            Unit::Percent if !self.accept.allows_percent() => return None,
            Unit::Percent => match self.accept.percent_basis() {
                Some(base) => {
                    let mut t = CssType::of(base);
                    t.hint = Some(base);
                    t
                }
                None => {
                    let mut t = CssType::of(Base::Percent);
                    t.hint = Some(Base::Percent);
                    t
                }
            },
            unit => unit.base().map(CssType::of).unwrap_or_default(),
        })
    }
}

pub fn parse_math_function(input: &mut Parser, name: &str, accept: Accept) -> PResult<Calc> {
    parse_math_function_with_channels(input, name, accept, &[])
}

pub fn parse_math_function_with_channels(input: &mut Parser, name: &str, accept: Accept, channels: &'static [&'static str]) -> PResult<Calc> {
    parse_math_function_in(input, name, accept, channels, Anchors::NONE)
}

pub fn parse_math_function_anchored(input: &mut Parser, name: &str, accept: Accept, anchors: Anchors) -> PResult<Calc> {
    parse_math_function_in(input, name, accept, &[], anchors)
}

fn parse_math_function_in(input: &mut Parser, name: &str, accept: Accept, channels: &'static [&'static str], anchors: Anchors) -> PResult<Calc> {
    let mut state = ParseState { accept, nodes: 0, depth: 0, channels, size: false, random: false, anchors };
    let node = if anchors.allows(name) {
        parse_anchor(input, name.eq_ignore_ascii_case("anchor-size"), &mut state)?
    } else {
        parse_function_body(input, name, &mut state)?
    };
    let ty = type_of(&node, &state).ok_or_else(|| cssparser::ParseError::custom(()))?;
    if !accept.matches(&ty) {
        return invalid();
    }
    Ok(Calc { node: simplify_with(node, &|l| l.canonical(), accept.percent_comparable()), accept, random: state.random })
}

pub fn parse_length_sum(input: &mut Parser, size: bool) -> PResult<Node> {
    let mut state = ParseState { accept: Accept::LengthPercentage, nodes: 0, depth: 0, channels: &[], size, random: false, anchors: Anchors::NONE };
    let node = parse_sum(input, &mut state)?;
    let ty = type_of(&node, &state).ok_or_else(|| cssparser::ParseError::custom(()))?;
    if !Accept::LengthPercentage.matches(&ty) {
        return invalid();
    }
    Ok(simplify(node, &|l| l.canonical()))
}

fn parse_function_body(input: &mut Parser, name: &str, state: &mut ParseState) -> PResult<Node> {
    state.depth = state.depth.saturating_add(1);
    if state.depth > limits::PARSE_NESTING {
        return invalid();
    }
    state.count()?;
    let result = input.parse_nested_block(|input| {
        if name.eq_ignore_ascii_case("calc") {
            return parse_sum(input, state);
        }
        if name.eq_ignore_ascii_case("random") {
            return parse_random(input, state);
        }
        let Some(func) = Func::from_name(name) else { return invalid() };
        if matches!(func, Func::SiblingIndex | Func::SiblingCount) {
            input.expect_exhausted()?;
            return Ok(Node::Func(func, Vec::new()));
        }
        let mut func = func;
        let mut args = Vec::new();
        if let Func::Round(_) = func {
            let strategy = input.try_parse(|i| -> PResult<RoundingStrategy> {
                let ident = i.expect_ident()?.clone();
                let s = match ident.to_ascii_lowercase().as_str() {
                    "nearest" => RoundingStrategy::Nearest,
                    "up" => RoundingStrategy::Up,
                    "down" => RoundingStrategy::Down,
                    "to-zero" => RoundingStrategy::ToZero,
                    _ => return invalid(),
                };
                i.expect_comma()?;
                Ok(s)
            });
            if let Ok(s) = strategy {
                func = Func::Round(s);
            }
        }
        if let Func::Progress { .. } = func
            && input.try_parse(|i| i.expect_ident_matching("no-clamp")).is_ok()
        {
            func = Func::Progress { clamp: false };
        }
        loop {
            let arg =
                if func == Func::Clamp && input.try_parse(|i| i.expect_ident_matching("none")).is_ok() { Node::NoneArg } else { parse_sum(input, state)? };
            args.push(arg);
            if input.is_exhausted() {
                break;
            }
            input.expect_comma()?;
        }
        let (min, max) = match func {
            Func::Min | Func::Max | Func::Hypot => (1, usize::MAX),
            Func::Clamp => (3, 3),
            Func::Round(_) | Func::Log => (1, 2),
            Func::Mod | Func::Rem | Func::Atan2 | Func::Pow => (2, 2),
            Func::Progress { .. } => (3, 3),
            _ => (1, 1),
        };
        if args.len() < min || args.len() > max {
            return invalid();
        }
        if func == Func::Clamp && matches!(args.get(1), Some(Node::NoneArg)) {
            return invalid();
        }
        if func == Func::Clamp
            && let [low, value, high] = args.as_slice()
        {
            let (func, sides) = match (*low == Node::NoneArg, *high == Node::NoneArg) {
                (true, false) => (Func::Min, vec![value.clone(), high.clone()]),
                (false, true) => (Func::Max, vec![low.clone(), value.clone()]),
                _ => return Ok(Node::Func(func, args)),
            };
            return Ok(Node::Func(func, sides));
        }
        Ok(Node::Func(func, args))
    });
    state.depth = state.depth.saturating_sub(1);
    result
}

fn parse_anchor(input: &mut Parser, size: bool, state: &mut ParseState) -> PResult<Node> {
    state.depth = state.depth.saturating_add(1);
    if state.depth > limits::PARSE_NESTING {
        return invalid();
    }
    state.count()?;
    let result = input.parse_nested_block(|input| {
        let mut name = None;
        let mut query = None;
        for _ in 0..2 {
            if name.is_none()
                && let Ok(ident) = input.try_parse(|i| -> PResult<Box<str>> {
                    let ident = i.expect_ident()?;
                    if ident.starts_with("--") { Ok(Box::from(&**ident)) } else { invalid() }
                })
            {
                name = Some(ident);
                continue;
            }
            if query.is_none()
                && let Ok(q) = input.try_parse(|i| anchor_query(i, size))
            {
                query = Some(q);
                continue;
            }
            break;
        }
        if !size && query.is_none() {
            return invalid();
        }
        let fallback = if input.is_exhausted() {
            None
        } else if name.is_none() && query.is_none() {
            Some(anchor_fallback(input, state)?)
        } else {
            input.expect_comma()?;
            Some(anchor_fallback(input, state)?)
        };
        input.expect_exhausted()?;
        Ok(Node::Anchor(Box::new(Anchor { size, name, query, fallback })))
    });
    state.depth = state.depth.saturating_sub(1);
    result
}

fn anchor_query(input: &mut Parser, size: bool) -> PResult<AnchorQuery> {
    match input.next()?.clone() {
        Token::Ident(ident) => {
            let words = if size { ANCHOR_SIZES } else { ANCHOR_SIDES };
            let Some(word) = words.iter().find(|w| ident.eq_ignore_ascii_case(w)) else { return invalid() };
            Ok(if size { AnchorQuery::Size(word) } else { AnchorQuery::Side(word) })
        }
        Token::Percentage { unit_value, .. } if !size => Ok(AnchorQuery::SidePercent(unit_value * 100.0)),
        Token::Function(name) if !size && is_math_function(&name) => {
            let name = name.to_string();
            Ok(AnchorQuery::SideMath(Box::new(parse_math_function(input, &name, Accept::Percentage)?.node)))
        }
        _ => invalid(),
    }
}

fn anchor_fallback(input: &mut Parser, state: &mut ParseState) -> PResult<Node> {
    if input
        .try_parse(|i| -> PResult<()> {
            if matches!(i.next()?, Token::Number { value, .. } if *value == 0.0) {
                i.expect_exhausted()?;
                Ok(())
            } else {
                invalid()
            }
        })
        .is_ok()
    {
        return Ok(Node::Leaf(Leaf { value: 0.0, unit: Unit::Px }));
    }
    let node = parse_sum(input, state)?;
    let ty = type_of(&node, state).ok_or_else(|| cssparser::ParseError::custom(()))?;
    if !Accept::LengthPercentage.matches(&ty) {
        return invalid();
    }
    Ok(node)
}

fn parse_random(input: &mut Parser, state: &mut ParseState) -> PResult<Node> {
    state.random = true;
    let key = super::random::parse_key(input, |i| -> PResult<(Node, bool)> {
        if let Ok(v) = i.try_parse(|i| i.expect_number()) {
            state.count()?;
            return if (0.0..=1.0).contains(&v) { Ok((Node::Leaf(Leaf::number(v)), false)) } else { invalid() };
        }
        let name = match i.next()?.clone() {
            Token::Function(name) if is_math_function(&name) => name.to_string(),
            _ => return invalid(),
        };
        Ok((parse_function_body(i, &name, state)?, true))
    })?;
    let key = match key {
        KeyForm::Fixed((value, calc)) => RandomKey::Fixed { value, calc },
        KeyForm::Cache { name, element, third: None } => RandomKey::Cache { name, element, ua: None },
        KeyForm::Cache { name, element, third: Some(Third::Ua(ua)) } => RandomKey::Cache { name, element, ua: Some(ua) },
        KeyForm::Auto | KeyForm::Cache { .. } => return invalid(),
    };
    input.expect_comma()?;
    let min = parse_sum(input, state)?;
    input.expect_comma()?;
    let max = parse_sum(input, state)?;
    let step = if input.is_exhausted() {
        None
    } else {
        input.expect_comma()?;
        Some(parse_sum(input, state)?)
    };
    input.expect_exhausted()?;
    Ok(Node::Random(Box::new(Random { key, min, max, step })))
}

fn parse_sum(input: &mut Parser, state: &mut ParseState) -> PResult<Node> {
    let mut terms = vec![parse_product(input, state)?];
    loop {
        let start = input.state();
        let op = match input.next_including_whitespace() {
            Ok(Token::WhiteSpace(_)) => match input.next_including_whitespace() {
                Ok(Token::Delim('+')) => '+',
                Ok(Token::Delim('-')) => '-',
                _ => {
                    input.reset(&start);
                    input.skip_whitespace();
                    break;
                }
            },
            _ => {
                input.reset(&start);
                break;
            }
        };
        match input.next_including_whitespace() {
            Ok(Token::WhiteSpace(_)) => {}
            _ => return invalid(),
        }
        state.count()?;
        let rhs = parse_product(input, state)?;
        terms.push(if op == '-' { Node::Negate(Box::new(rhs)) } else { rhs });
    }
    Ok(if terms.len() == 1 { terms.pop().unwrap_or(Node::NoneArg) } else { Node::Sum(terms) })
}

fn parse_product(input: &mut Parser, state: &mut ParseState) -> PResult<Node> {
    let mut factors = vec![parse_value(input, state)?];
    loop {
        let start = input.state();
        match input.next() {
            Ok(Token::Delim('*')) => {
                state.count()?;
                factors.push(parse_value(input, state)?);
            }
            Ok(Token::Delim('/')) => {
                state.count()?;
                let v = parse_value(input, state)?;
                factors.push(Node::Invert(Box::new(v)));
            }
            _ => {
                input.reset(&start);
                break;
            }
        }
    }
    Ok(if factors.len() == 1 { factors.pop().unwrap_or(Node::NoneArg) } else { Node::Product(factors) })
}

fn parse_value(input: &mut Parser, state: &mut ParseState) -> PResult<Node> {
    state.count()?;
    let token = input.next()?.clone();
    let leaf = match token {
        Token::Number { value, .. } => Leaf::number(value),
        Token::Percentage { unit_value, .. } => Leaf { value: unit_value * 100.0, unit: Unit::Percent },
        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
            Some(u) => Leaf { value, unit: u },
            None => return invalid(),
        },
        Token::Ident(ref ident) => match ident.to_ascii_lowercase().as_str() {
            "e" => Leaf::number(std::f32::consts::E),
            "pi" => Leaf::number(std::f32::consts::PI),
            "infinity" => Leaf::number(f32::INFINITY),
            "-infinity" => Leaf::number(f32::NEG_INFINITY),
            "nan" => Leaf::number(f32::NAN),
            "size" if state.size => return Ok(Node::Size),
            lower => match state.channels.iter().find(|c| **c == lower) {
                Some(channel) => return Ok(Node::Channel(channel)),
                None => return invalid(),
            },
        },
        Token::ParenthesisBlock => {
            state.depth = state.depth.saturating_add(1);
            if state.depth > limits::PARSE_NESTING {
                return invalid();
            }
            let r = input.parse_nested_block(|i| parse_sum(i, state));
            state.depth = state.depth.saturating_sub(1);
            return r;
        }
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            return parse_function_body(input, &name, state);
        }
        Token::Function(ref name) if state.anchors.allows(name) => {
            let size = name.eq_ignore_ascii_case("anchor-size");
            return parse_anchor(input, size, state);
        }
        _ => return invalid(),
    };
    Ok(Node::Leaf(leaf))
}

fn type_of(node: &Node, state: &ParseState) -> Option<CssType> {
    match node {
        Node::Leaf(l) => state.leaf_type(l),
        Node::NoneArg => None,
        Node::Channel(_) => Some(CssType::default()),
        Node::Size | Node::Anchor(_) => Some(CssType::of(Base::Length)),
        Node::Sum(items) => {
            let mut it = items.iter();
            let mut t = type_of(it.next()?, state)?;
            for n in it {
                t = t.add(type_of(n, state)?)?;
            }
            Some(t)
        }
        Node::Product(items) => {
            let mut it = items.iter();
            let mut t = type_of(it.next()?, state)?;
            for n in it {
                t = t.multiply(type_of(n, state)?)?;
            }
            Some(t)
        }
        Node::Negate(n) => type_of(n, state),
        Node::Invert(n) => Some(type_of(n, state)?.invert()),
        Node::Random(r) => {
            if let RandomKey::Fixed { value, .. } = &r.key
                && !type_of(value, state)?.is_number()
            {
                return None;
            }
            let mut t = type_of(&r.min, state)?.add(type_of(&r.max, state)?)?;
            if let Some(step) = &r.step {
                t = t.add(type_of(step, state)?)?;
            }
            Some(t)
        }
        Node::Func(func, args) => {
            let consistent = |args: &[Node]| -> Option<CssType> {
                let mut t: Option<CssType> = None;
                for a in args {
                    if *a == Node::NoneArg {
                        continue;
                    }
                    let at = type_of(a, state)?;
                    t = Some(match t {
                        None => at,
                        Some(prev) => prev.add(at)?,
                    });
                }
                t
            };
            match func {
                Func::SiblingIndex | Func::SiblingCount => Some(CssType::default()),
                Func::Min | Func::Max | Func::Clamp | Func::Hypot | Func::Mod | Func::Rem | Func::Abs => consistent(args),
                Func::Round(_) => {
                    let t = consistent(args)?;
                    if args.len() == 1 && !t.is_number() {
                        return None;
                    }
                    Some(t)
                }
                Func::Sign => {
                    consistent(args)?;
                    Some(CssType::default())
                }
                Func::Progress { .. } => {
                    let t = consistent(args)?;
                    let single = BASES.iter().chain(std::iter::once(&Base::Percent)).any(|b| t.only(*b));
                    if t.is_number() || single { Some(CssType::default()) } else { None }
                }
                Func::Sin | Func::Cos | Func::Tan => {
                    let t = consistent(args)?;
                    if t.is_number() || (t.only(Base::Angle) && t.hint.is_none()) { Some(CssType::default()) } else { None }
                }
                Func::Asin | Func::Acos | Func::Atan => {
                    let t = consistent(args)?;
                    if t.is_number() { Some(CssType::of(Base::Angle)) } else { None }
                }
                Func::Atan2 => {
                    consistent(args)?;
                    Some(CssType::of(Base::Angle))
                }
                Func::Pow | Func::Sqrt | Func::Log | Func::Exp => {
                    for a in args {
                        if !type_of(a, state)?.is_number() {
                            return None;
                        }
                    }
                    Some(CssType::default())
                }
            }
        }
    }
}

pub(crate) fn has_percent(node: &Node) -> bool {
    match node {
        Node::Leaf(l) => l.unit == Unit::Percent,
        Node::Sum(items) | Node::Product(items) | Node::Func(_, items) => items.iter().any(has_percent),
        Node::Negate(n) | Node::Invert(n) => has_percent(n),
        Node::Random(r) => r.any(&has_percent),
        Node::Anchor(a) => a.fallback.as_ref().is_some_and(has_percent),
        Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

pub(crate) fn has_anchor(node: &Node) -> bool {
    match node {
        Node::Anchor(_) => true,
        Node::Sum(items) | Node::Product(items) | Node::Func(_, items) => items.iter().any(has_anchor),
        Node::Negate(n) | Node::Invert(n) => has_anchor(n),
        Node::Random(r) => r.any(&has_anchor),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn anchor_unresolvable(node: &Node, cx: &Context) -> bool {
    let unresolvable = |n: &Node| anchor_unresolvable(n, cx);
    match node {
        Node::Anchor(a) => resolved_anchor(a, cx).is_none() && a.fallback.as_ref().is_none_or(unresolvable),
        Node::Sum(items) | Node::Product(items) | Node::Func(_, items) => items.iter().any(unresolvable),
        Node::Negate(n) | Node::Invert(n) => unresolvable(n),
        Node::Random(r) => r.any(&unresolvable),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn resolved_anchor(anchor: &Anchor, cx: &Context) -> Option<f32> {
    cx.note(Uses::ANCHORS);
    let percent = |query: &AnchorQuery| {
        let AnchorQuery::SideMath(node) = query else { return None };
        match compute_length_sum(node, cx) {
            Node::Leaf(leaf) if leaf.unit == Unit::Percent => Some(leaf.value),
            _ => None,
        }
    };
    cx.anchors.and_then(|anchors| anchors.resolve(anchor, cx.axes, percent))
}

fn with_anchors(node: &Node, cx: &Context) -> Node {
    let replace = |n: &Node| with_anchors(n, cx);
    let each = |items: &[Node]| items.iter().map(replace).collect();
    match node {
        Node::Anchor(a) => match resolved_anchor(a, cx) {
            Some(px) => Node::Leaf(Leaf { value: px, unit: Unit::Px }),
            None => a.fallback.as_ref().map_or(Node::Leaf(Leaf { value: 0.0, unit: Unit::Px }), replace),
        },
        Node::Sum(items) => Node::Sum(each(items)),
        Node::Product(items) => Node::Product(each(items)),
        Node::Func(f, items) => Node::Func(*f, each(items)),
        Node::Negate(n) => Node::Negate(Box::new(replace(n))),
        Node::Invert(n) => Node::Invert(Box::new(replace(n))),
        Node::Random(r) => Node::Random(Box::new(r.map(&replace))),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => node.clone(),
    }
}

fn leaf_of(node: &Node) -> Option<Leaf> {
    if let Node::Leaf(l) = node { Some(*l) } else { None }
}

fn same_unit_leaves(args: &[Node]) -> Option<(Vec<f32>, Unit)> {
    let mut unit = None;
    let mut values = Vec::with_capacity(args.len());
    for a in args {
        let l = leaf_of(a)?;
        match unit {
            None => unit = Some(l.unit),
            Some(u) if u == l.unit => {}
            Some(_) => return None,
        }
        values.push(l.value);
    }
    Some((values, unit?))
}

fn signed_min(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

fn signed_max(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a > b || (a == b && a.is_sign_positive()) {
        a
    } else {
        b
    }
}

fn round(strategy: RoundingStrategy, a: f32, b: f32) -> f32 {
    if b == 0.0 || (a.is_infinite() && b.is_infinite()) || a.is_nan() || b.is_nan() {
        return f32::NAN;
    }
    if a.is_infinite() {
        return a;
    }
    if b.is_infinite() {
        return match strategy {
            RoundingStrategy::Nearest | RoundingStrategy::ToZero => {
                if a.is_sign_negative() {
                    -0.0
                } else {
                    0.0
                }
            }
            RoundingStrategy::Up => {
                if a > 0.0 {
                    f32::INFINITY
                } else if a.is_sign_negative() {
                    -0.0
                } else {
                    0.0
                }
            }
            RoundingStrategy::Down => {
                if a < 0.0 {
                    f32::NEG_INFINITY
                } else if a.is_sign_negative() {
                    -0.0
                } else {
                    0.0
                }
            }
        };
    }
    let b = b.abs();
    let q = a / b;
    let lower = q.floor() * b;
    let upper = q.ceil() * b;
    match strategy {
        RoundingStrategy::Up => upper,
        RoundingStrategy::Down => lower,
        RoundingStrategy::ToZero => {
            if a >= 0.0 {
                lower
            } else {
                upper
            }
        }
        RoundingStrategy::Nearest => {
            if (a - lower).abs() < (upper - a).abs() {
                lower
            } else {
                upper
            }
        }
    }
}

fn progress(value: f32, start: f32, end: f32, clamp: bool) -> f32 {
    let (value, start, end) = (f64::from(value), f64::from(start), f64::from(end));
    let ratio = if start != end {
        (value - start) / (end - start)
    } else if clamp || value == start {
        0.0
    } else if value < start {
        f64::NEG_INFINITY
    } else if value > start {
        f64::INFINITY
    } else {
        f64::NAN
    };
    (if clamp && !ratio.is_nan() { ratio.clamp(0.0, 1.0) } else { ratio }) as f32
}

fn power(base: f32, exponent: f32) -> f32 {
    let has_no_limit = base.abs() == 1.0 && exponent.is_infinite();
    if base.is_nan() || exponent.is_nan() || has_no_limit { f32::NAN } else { base.powf(exponent) }
}

fn evaluate(func: Func, args: &[Node], percent_comparable: bool) -> Option<Leaf> {
    let present: Vec<&Node> = args.iter().filter(|a| **a != Node::NoneArg).collect();
    let owned: Vec<Node> = present.iter().map(|n| (*n).clone()).collect();
    let (values, unit) = same_unit_leaves(&owned)?;
    if unit == Unit::Percent && !percent_comparable && !(matches!(func, Func::Min | Func::Max) && values.len() == 1) && !matches!(func, Func::Progress { .. }) {
        return None;
    }
    let first = *values.first()?;
    let second = values.get(1).copied();
    let to_rad = |v: f32| if unit == Unit::Deg { v.to_radians() } else { v };
    let leaf = |value: f32| Some(Leaf { value, unit });
    let number = |value: f32| Some(Leaf::number(value));
    let degrees = |value: f32| Some(Leaf { value: value.to_degrees(), unit: Unit::Deg });
    match func {
        Func::SiblingIndex | Func::SiblingCount => None,
        Func::Min => leaf(values.iter().copied().fold(f32::INFINITY, signed_min)),
        Func::Max => leaf(values.iter().copied().fold(f32::NEG_INFINITY, signed_max)),
        Func::Clamp => {
            let lo = if matches!(args.first(), Some(Node::NoneArg)) { None } else { Some(first) };
            let mut it = values.iter().copied().skip(usize::from(lo.is_some()));
            let val = it.next()?;
            let hi = if matches!(args.get(2), Some(Node::NoneArg)) { None } else { it.next() };
            if val.is_nan() || lo.is_some_and(f32::is_nan) || hi.is_some_and(f32::is_nan) {
                return leaf(f32::NAN);
            }
            let mut v = val;
            if let Some(h) = hi {
                v = signed_min(v, h);
            }
            if let Some(l) = lo {
                v = signed_max(v, l);
            }
            leaf(v)
        }
        Func::Round(s) => leaf(round(s, first, second.unwrap_or(1.0))),
        Func::Mod => {
            let b = second?;
            if b == 0.0 || first.is_infinite() {
                return leaf(f32::NAN);
            }
            if b.is_infinite() {
                return leaf(if (first >= 0.0) == (b > 0.0) { first } else { f32::NAN });
            }
            let r = first - b * (first / b).floor();
            leaf(if r == 0.0 { 0.0f32.copysign(b) } else { r })
        }
        Func::Rem => {
            let b = second?;
            if b == 0.0 || first.is_infinite() {
                return leaf(f32::NAN);
            }
            if b.is_infinite() {
                return leaf(first);
            }
            let r = first - b * (first / b).trunc();
            leaf(if r == 0.0 { 0.0f32.copysign(first) } else { r })
        }
        Func::Sin => number(to_rad(first).sin()),
        Func::Cos => number(to_rad(first).cos()),
        Func::Tan => number(to_rad(first).tan()),
        Func::Asin => degrees(first.asin()),
        Func::Acos => degrees(first.acos()),
        Func::Atan => degrees(first.atan()),
        Func::Atan2 => degrees(first.atan2(second?)),
        Func::Pow => number(power(first, second?)),
        Func::Sqrt => number(first.sqrt()),
        Func::Hypot => leaf(values.iter().map(|v| v * v).sum::<f32>().sqrt()),
        Func::Log => match second {
            Some(b) => number(if b == 1.0 { f32::NAN } else { first.ln() / b.ln() }),
            None => number(first.ln()),
        },
        Func::Exp => number(first.exp()),
        Func::Abs => leaf(first.abs()),
        Func::Progress { clamp } => number(progress(first, second?, values.get(2).copied()?, clamp)),
        Func::Sign => number(if first.is_nan() {
            f32::NAN
        } else if first == 0.0 {
            first
        } else {
            first.signum()
        }),
    }
}

fn evaluate_random(r: &Random, percent_comparable: bool) -> Option<Leaf> {
    let RandomKey::Fixed { value: Node::Leaf(base), .. } = &r.key else { return None };
    if base.unit != Unit::Number {
        return None;
    }
    let args: Vec<Node> = [&r.min, &r.max].into_iter().chain(r.step.as_ref()).cloned().collect();
    let (values, unit) = same_unit_leaves(&args)?;
    if unit == Unit::Percent && !percent_comparable {
        return None;
    }
    let (min, max) = (*values.first()?, *values.get(1)?);
    let value = super::random::value(f64::from(base.value), f64::from(min), f64::from(max), values.get(2).map(|s| f64::from(*s)));
    Some(Leaf { value: value as f32, unit })
}

fn unit_order(unit: Unit) -> (u8, &'static str) {
    match unit {
        Unit::Number => (0, ""),
        Unit::Percent => (1, ""),
        u => (2, u.name()),
    }
}

pub fn simplify(node: Node, resolve: &dyn Fn(Leaf) -> Leaf) -> Node {
    simplify_with(node, resolve, false)
}

pub fn simplify_with(node: Node, resolve: &dyn Fn(Leaf) -> Leaf, percent_comparable: bool) -> Node {
    let simplify = |n: Node, resolve: &dyn Fn(Leaf) -> Leaf| simplify_with(n, resolve, percent_comparable);
    match node {
        Node::Leaf(l) => Node::Leaf(resolve(l)),
        Node::NoneArg => Node::NoneArg,
        Node::Channel(c) => Node::Channel(c),
        Node::Size => Node::Size,
        Node::Anchor(a) => Node::Anchor(Box::new(a.map(&|n| simplify(n.clone(), resolve)))),
        Node::Negate(child) => match simplify(*child, resolve) {
            Node::Leaf(l) => Node::Leaf(Leaf { value: -l.value, unit: l.unit }),
            Node::Negate(inner) => *inner,
            other => Node::Negate(Box::new(other)),
        },
        Node::Invert(child) => match simplify(*child, resolve) {
            Node::Leaf(l) if l.unit == Unit::Number => Node::Leaf(Leaf::number(1.0 / l.value)),
            Node::Invert(inner) => *inner,
            other => Node::Invert(Box::new(other)),
        },
        Node::Sum(children) => {
            let mut flat = Vec::new();
            for c in children {
                match simplify(c, resolve) {
                    Node::Sum(inner) => flat.extend(inner),
                    other => flat.push(other),
                }
            }
            let mut combined: Vec<Node> = Vec::with_capacity(flat.len());
            for c in flat {
                if let Node::Leaf(l) = c
                    && let Some(Node::Leaf(existing)) = combined.iter_mut().find(|n| matches!(n, Node::Leaf(e) if e.unit == l.unit))
                {
                    existing.value += l.value;
                    continue;
                }
                combined.push(c);
            }
            if combined.len() == 1 { combined.pop().unwrap_or(Node::NoneArg) } else { Node::Sum(combined) }
        }
        Node::Product(children) => {
            let mut flat = Vec::new();
            for c in children {
                match simplify(c, resolve) {
                    Node::Product(inner) => flat.extend(inner),
                    other => flat.push(other),
                }
            }
            let mut number: Option<f32> = None;
            let mut rest = Vec::new();
            for c in flat {
                match c {
                    Node::Leaf(l) if l.unit == Unit::Number => number = Some(number.unwrap_or(1.0) * l.value),
                    other => rest.push(other),
                }
            }
            if let (Some(n), 1) = (number, rest.len())
                && let Some(Node::Sum(items)) = rest.first()
                && items.iter().all(|i| matches!(i, Node::Leaf(_)))
            {
                let items = items.iter().filter_map(leaf_of).map(|l| Node::Leaf(Leaf { value: l.value * n, unit: l.unit })).collect();
                return Node::Sum(items);
            }
            if let Some(leaf) = multiply_leaves(number, &rest) {
                return Node::Leaf(leaf);
            }
            let numeric = |n: &Node| matches!(n, Node::Leaf(_)) || matches!(n, Node::Invert(inner) if matches!(**inner, Node::Leaf(_)));
            let leaves: Vec<Node> = rest.iter().filter(|n| numeric(n)).cloned().collect();
            let mut out = Vec::with_capacity(rest.len() + 1);
            match multiply_leaves(number, &leaves) {
                Some(leaf) if !(leaves.is_empty() && number.is_none()) => {
                    out.push(Node::Leaf(leaf));
                    out.extend(rest.into_iter().filter(|n| !numeric(n)));
                }
                Some(_) => out.extend(rest),
                None => {
                    if let Some(n) = number {
                        out.push(Node::Leaf(Leaf::number(n)));
                    }
                    out.extend(rest);
                }
            }
            if out.len() == 1 { out.pop().unwrap_or(Node::NoneArg) } else { Node::Product(out) }
        }
        Node::Func(func, args) => {
            let mut args: Vec<Node> = args.into_iter().map(|a| simplify(a, resolve)).collect();
            match evaluate(func, &args, percent_comparable) {
                Some(l) => Node::Leaf(l),
                None if matches!(func, Func::Min | Func::Max) && args.len() == 1 => args.pop().unwrap_or(Node::NoneArg),
                None => Node::Func(func, args),
            }
        }
        Node::Random(r) => {
            let r = r.map(&|n| simplify(n.clone(), resolve));
            match evaluate_random(&r, percent_comparable) {
                Some(l) => Node::Leaf(l),
                None => Node::Random(Box::new(r)),
            }
        }
    }
}

type Dimensions = (f32, Vec<(Unit, i32)>);

fn dimensions(node: &Node, depth: usize) -> Option<Dimensions> {
    if depth > limits::CALC_NODES {
        return None;
    }
    let normal = |mut units: Vec<(Unit, i32)>| {
        units.retain(|(_, e)| *e != 0);
        units.sort_by_key(|(u, _)| unit_order(*u));
        units
    };
    match node {
        Node::Leaf(l) if l.unit == Unit::Number => Some((l.value, Vec::new())),
        Node::Leaf(l) => Some((l.value, vec![(l.unit, 1)])),
        Node::Negate(child) => dimensions(child, depth + 1).map(|(v, u)| (-v, u)),
        Node::Invert(child) => dimensions(child, depth + 1).map(|(v, u)| (1.0 / v, u.into_iter().map(|(unit, e)| (unit, -e)).collect())),
        Node::Product(children) => {
            let mut value = 1.0;
            let mut units: Vec<(Unit, i32)> = Vec::new();
            for c in children {
                let (v, us) = dimensions(c, depth + 1)?;
                value *= v;
                for (unit, e) in us {
                    match units.iter_mut().find(|(u, _)| *u == unit) {
                        Some((_, existing)) => *existing = existing.saturating_add(e),
                        None => units.push((unit, e)),
                    }
                }
            }
            Some((value, normal(units)))
        }
        Node::Sum(children) => {
            let mut total: Option<Dimensions> = None;
            for c in children {
                let (v, us) = dimensions(c, depth + 1)?;
                total = match total {
                    None => Some((v, us)),
                    Some((t, units)) if units == us => Some((t + v, units)),
                    Some(_) => return None,
                };
            }
            total
        }
        _ => None,
    }
}

fn collapse(node: Node, depth: usize) -> Node {
    if depth > limits::CALC_NODES {
        return node;
    }
    if matches!(node, Node::Sum(_) | Node::Product(_))
        && let Some((value, units)) = dimensions(&node, depth)
    {
        match units.as_slice() {
            [] => return Node::Leaf(Leaf::number(value)),
            [(unit, 1)] => return Node::Leaf(Leaf { value, unit: *unit }),
            _ => {}
        }
    }
    let inner = |n: Node| collapse(n, depth + 1);
    match node {
        Node::Sum(children) => Node::Sum(children.into_iter().map(inner).collect()),
        Node::Product(children) => Node::Product(children.into_iter().map(inner).collect()),
        Node::Negate(child) => Node::Negate(Box::new(inner(*child))),
        Node::Invert(child) => Node::Invert(Box::new(inner(*child))),
        Node::Func(func, args) => Node::Func(func, args.into_iter().map(inner).collect()),
        other => other,
    }
}

pub fn simplify_computed(node: Node, resolve: &dyn Fn(Leaf) -> Leaf, percent_comparable: bool) -> Node {
    let simplified = simplify_with(node, resolve, percent_comparable);
    let collapsed = collapse(simplified.clone(), 0);
    if collapsed == simplified { simplified } else { simplify_with(collapsed, &|l| l, percent_comparable) }
}

fn multiply_leaves(number: Option<f32>, rest: &[Node]) -> Option<Leaf> {
    let mut value = number.unwrap_or(1.0);
    let mut units: Vec<(Unit, i32)> = Vec::new();
    for n in rest {
        let (leaf, exp) = match n {
            Node::Leaf(l) => (*l, 1),
            Node::Invert(inner) => (leaf_of(inner)?, -1),
            _ => return None,
        };
        value = if exp > 0 { value * leaf.value } else { value / leaf.value };
        match units.iter_mut().find(|(u, _)| *u == leaf.unit) {
            Some((_, e)) => *e += exp,
            None => units.push((leaf.unit, exp)),
        }
    }
    let nonzero: Vec<&(Unit, i32)> = units.iter().filter(|(_, e)| *e != 0).collect();
    match nonzero.as_slice() {
        [] => Some(Leaf::number(value)),
        [(u, 1)] => Some(Leaf { value, unit: *u }),
        _ => None,
    }
}

fn sorted(children: &[Node]) -> Vec<&Node> {
    let mut leaves: Vec<&Node> = children.iter().filter(|c| matches!(c, Node::Leaf(_))).collect();
    leaves.sort_by(|a, b| {
        let ka = leaf_of(a).map(|l| unit_order(l.unit));
        let kb = leaf_of(b).map(|l| unit_order(l.unit));
        ka.cmp(&kb)
    });
    leaves.extend(children.iter().filter(|c| !matches!(c, Node::Leaf(_))));
    leaves
}

fn write_node(node: &Node, dest: &mut String, root: bool) {
    match node {
        Node::Leaf(l) => l.to_css(dest),
        Node::NoneArg => dest.push_str("none"),
        Node::Channel(c) => dest.push_str(c),
        Node::Size => dest.push_str("size"),
        Node::Anchor(a) => a.write(dest),
        Node::Negate(child) => {
            dest.push_str("(-1 * ");
            write_node(child, dest, false);
            dest.push(')');
        }
        Node::Invert(child) => {
            dest.push_str("(1 / ");
            write_node(child, dest, false);
            dest.push(')');
        }
        Node::Sum(children) => {
            if !root {
                dest.push('(');
            }
            for (i, c) in sorted(children).into_iter().enumerate() {
                if i == 0 {
                    write_node(c, dest, false);
                    continue;
                }
                match c {
                    Node::Negate(inner) => {
                        dest.push_str(" - ");
                        write_node(inner, dest, false);
                    }
                    Node::Leaf(l) if l.value < 0.0 || (l.value == 0.0 && l.value.is_sign_negative()) => {
                        dest.push_str(" - ");
                        Leaf { value: -l.value, unit: l.unit }.to_css(dest);
                    }
                    other => {
                        dest.push_str(" + ");
                        write_node(other, dest, false);
                    }
                }
            }
            if !root {
                dest.push(')');
            }
        }
        Node::Product(children) => {
            if !root {
                dest.push('(');
            }
            for (i, c) in sorted(children).into_iter().enumerate() {
                match c {
                    Node::Invert(inner) if i > 0 => {
                        dest.push_str(" / ");
                        write_node(inner, dest, false);
                    }
                    other => {
                        if i > 0 {
                            dest.push_str(" * ");
                        }
                        write_node(other, dest, false);
                    }
                }
            }
            if !root {
                dest.push(')');
            }
        }
        Node::Func(func, args) => {
            dest.push_str(func.name());
            dest.push('(');
            if let Func::Progress { clamp: false } = func {
                dest.push_str("no-clamp ");
            }
            if let Func::Round(s) = func {
                match s {
                    RoundingStrategy::Nearest => {}
                    RoundingStrategy::Up => dest.push_str("up, "),
                    RoundingStrategy::Down => dest.push_str("down, "),
                    RoundingStrategy::ToZero => dest.push_str("to-zero, "),
                }
            }
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    dest.push_str(", ");
                }
                write_node(a, dest, true);
            }
            dest.push(')');
        }
        Node::Random(r) => {
            dest.push_str("random(");
            match &r.key {
                RandomKey::Fixed { value, calc } => {
                    dest.push_str("fixed ");
                    if *calc {
                        write_math(value, dest);
                    } else {
                        write_node(value, dest, true);
                    }
                }
                RandomKey::Cache { name, element, ua } => {
                    let mut parts: Vec<String> = Vec::with_capacity(3);
                    for ident in [name.as_deref(), element.then_some("element-scoped"), ua.as_deref()].into_iter().flatten() {
                        let mut out = String::new();
                        if cssparser::serialize_identifier(ident, &mut out).is_err() {
                            out = ident.to_owned();
                        }
                        parts.push(out);
                    }
                    dest.push_str(&parts.join(" "));
                }
            }
            for a in [&r.min, &r.max].into_iter().chain(r.step.as_ref()) {
                dest.push_str(", ");
                write_node(a, dest, true);
            }
            dest.push(')');
        }
    }
}

pub fn write_sum(node: &Node, dest: &mut String) {
    write_node(node, dest, true);
}

pub fn write_math(node: &Node, dest: &mut String) {
    match node {
        Node::Func(func, _) if func.is_of_numbers() => {
            dest.push_str("calc(");
            write_node(node, dest, true);
            dest.push(')');
        }
        Node::Func(..) | Node::Random(_) | Node::Anchor(_) => write_node(node, dest, true),
        _ => {
            dest.push_str("calc(");
            write_node(node, dest, true);
            dest.push(')');
        }
    }
}

impl ToCss for Calc {
    fn to_css(&self, dest: &mut String) {
        write_math(&self.node, dest);
    }
}

pub struct LengthResolver<'a, 'b> {
    pub cx: &'a Context<'b>,
}

impl LengthResolver<'_, '_> {
    pub fn length(&self, value: f32, unit: Unit) -> Option<f32> {
        let cx = self.cx;
        let d = cx.device;
        let vw = d.width / 100.0;
        let vh = d.height / 100.0;
        let viewport = |v: f32| {
            cx.note(Uses::VIEWPORT);
            Some(value * v)
        };
        let root = || {
            cx.note(Uses::ROOT_FONT);
            cx.rem
        };
        if let Some(f) = unit.canonical_factor() {
            return (unit.base() == Some(Base::Length)).then_some(value * f);
        }
        match unit {
            Unit::Em => Some(value * cx.em()),
            Unit::Rem => Some(value * root()),
            Unit::Ex => Some(value * cx.font_metrics(false).x_height.unwrap_or(cx.em() * 0.5)),
            Unit::Ch => Some(value * cx.font_metrics(false).zero_advance.unwrap_or(cx.em() * 0.5)),
            Unit::Rex => Some(value * cx.font_metrics(true).x_height.unwrap_or(root() * 0.5)),
            Unit::Rch => Some(value * cx.font_metrics(true).zero_advance.unwrap_or(root() * 0.5)),
            Unit::Cap => Some(value * cx.font_metrics(false).cap_height.unwrap_or(cx.em() * 0.7)),
            Unit::Rcap => Some(value * cx.font_metrics(true).cap_height.unwrap_or(root() * 0.7)),
            Unit::Ic => Some(value * cx.font_metrics(false).ic_width.unwrap_or(cx.em())),
            Unit::Ric => Some(value * cx.font_metrics(true).ic_width.unwrap_or(root())),
            Unit::Lh => Some(value * cx.lh()),
            Unit::Rlh => Some(value * cx.rlh()),
            Unit::Vw | Unit::Svw | Unit::Lvw | Unit::Dvw => viewport(vw),
            Unit::Vh | Unit::Svh | Unit::Lvh | Unit::Dvh => viewport(vh),
            Unit::Vi | Unit::Svi | Unit::Lvi | Unit::Dvi => viewport(if cx.axes.vertical { vh } else { vw }),
            Unit::Vb | Unit::Svb | Unit::Lvb | Unit::Dvb => viewport(if cx.axes.vertical { vw } else { vh }),
            Unit::Vmin | Unit::Svmin | Unit::Lvmin | Unit::Dvmin => viewport(vw.min(vh)),
            Unit::Vmax | Unit::Svmax | Unit::Lvmax | Unit::Dvmax => viewport(vw.max(vh)),
            Unit::Cqw | Unit::Cqh | Unit::Cqi | Unit::Cqb | Unit::Cqmin | Unit::Cqmax => {
                cx.note(Uses::CONTAINER);
                let axis = |width: bool| cx.container.and_then(|size| size(width)).map_or(if width { vw } else { vh }, |px| px / 100.0);
                let inline_is_width = !cx.axes.vertical;
                Some(
                    value
                        * match unit {
                            Unit::Cqw => axis(true),
                            Unit::Cqh => axis(false),
                            Unit::Cqi => axis(inline_is_width),
                            Unit::Cqb => axis(!inline_is_width),
                            Unit::Cqmin => axis(true).min(axis(false)),
                            _ => axis(true).max(axis(false)),
                        },
                )
            }
            _ => None,
        }
    }

    pub fn resolve_leaf(&self, leaf: Leaf, percent_as_number: bool) -> Leaf {
        if leaf.unit == Unit::Percent && percent_as_number {
            return Leaf::number(leaf.value / 100.0);
        }
        if leaf.unit.base() == Some(Base::Length) {
            return match self.length(leaf.value, leaf.unit) {
                Some(v) => Leaf { value: v, unit: Unit::Px },
                None => leaf,
            };
        }
        leaf.canonical()
    }
}

impl Calc {
    fn resolved_node(&self, cx: &Context) -> std::borrow::Cow<'_, Node> {
        if has_anchor(&self.node) { std::borrow::Cow::Owned(with_anchors(&self.node, cx)) } else { std::borrow::Cow::Borrowed(&self.node) }
    }

    pub fn anchor_unresolvable(&self, cx: &Context) -> bool {
        has_anchor(&self.node) && anchor_unresolvable(&self.node, cx)
    }

    pub fn compute(&self, cx: &Context) -> Node {
        let resolver = LengthResolver { cx };
        let percent_as_number = self.accept == Accept::NumberOrPercentage;
        simplify_computed(
            with_random_bases(with_tree_counts(&self.resolved_node(cx), cx), cx),
            &|l| resolver.resolve_leaf(l, percent_as_number),
            self.accept.percent_comparable(),
        )
    }

    pub fn compute_keeping_percentages(&self, cx: &Context) -> Node {
        let resolver = LengthResolver { cx };
        simplify_computed(
            with_random_bases(with_tree_counts(&self.resolved_node(cx), cx), cx),
            &|l| resolver.resolve_leaf(l, false),
            self.accept.percent_comparable(),
        )
    }

    pub fn compute_number(&self, cx: &Context) -> f32 {
        match self.compute(cx) {
            Node::Leaf(l) if l.unit == Unit::Number => l.value,
            _ => f32::NAN,
        }
    }

    pub fn compute_number_against(&self, cx: &Context, percent_basis: f32) -> f32 {
        let resolver = LengthResolver { cx };
        let resolve = |l: Leaf| {
            if l.unit == Unit::Percent { Leaf { value: l.value / 100.0 * percent_basis, unit: Unit::Px } } else { resolver.resolve_leaf(l, false) }
        };
        match simplify_computed(with_random_bases(with_tree_counts(&self.resolved_node(cx), cx), cx), &resolve, false) {
            Node::Leaf(l) if l.unit == Unit::Number => l.value,
            _ => f32::NAN,
        }
    }

    pub fn has_percentage(&self) -> bool {
        has_percent(&self.node)
    }

    pub fn numeric(&self) -> Option<Leaf> {
        leaf_of(&self.node)
    }

    pub fn has_random(&self) -> bool {
        self.random
    }

    pub fn has_tree_counting(&self) -> bool {
        tree_counting(&self.node)
    }

    pub fn has_viewport_or_container_units(&self) -> bool {
        sized_by_viewport(&self.node)
    }

    pub fn with_channels(&self, value: &dyn Fn(&str) -> f32) -> Calc {
        Calc { node: simplify(substitute_channels(&self.node, value), &|l| l), accept: self.accept, random: self.random }
    }

    pub fn with_context(&self, cx: &Context) -> Calc {
        Calc { node: self.compute_keeping_percentages(cx), accept: self.accept, random: self.random }
    }
}

pub fn compute_length_sum(node: &Node, cx: &Context) -> Node {
    let resolver = LengthResolver { cx };
    simplify_computed(with_tree_counts(node, cx), &|l| resolver.resolve_leaf(l, false), false)
}

fn counts_tree(node: &Node) -> bool {
    match node {
        Node::Func(Func::SiblingIndex | Func::SiblingCount, _) => true,
        Node::Func(_, items) | Node::Sum(items) | Node::Product(items) => items.iter().any(counts_tree),
        Node::Negate(n) | Node::Invert(n) => counts_tree(n),
        Node::Random(r) => r.any(&counts_tree),
        Node::Anchor(a) => a.fallback.as_ref().is_some_and(counts_tree),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

pub(crate) fn viewport_or_container_unit(unit: Unit) -> bool {
    matches!(
        unit,
        Unit::Vw
            | Unit::Svw
            | Unit::Lvw
            | Unit::Dvw
            | Unit::Vh
            | Unit::Svh
            | Unit::Lvh
            | Unit::Dvh
            | Unit::Vi
            | Unit::Svi
            | Unit::Lvi
            | Unit::Dvi
            | Unit::Vb
            | Unit::Svb
            | Unit::Lvb
            | Unit::Dvb
            | Unit::Vmin
            | Unit::Svmin
            | Unit::Lvmin
            | Unit::Dvmin
            | Unit::Vmax
            | Unit::Svmax
            | Unit::Lvmax
            | Unit::Dvmax
            | Unit::Cqw
            | Unit::Cqh
            | Unit::Cqi
            | Unit::Cqb
            | Unit::Cqmin
            | Unit::Cqmax
    )
}

fn sized_by_viewport(node: &Node) -> bool {
    match node {
        Node::Leaf(l) => viewport_or_container_unit(l.unit),
        Node::Func(_, items) | Node::Sum(items) | Node::Product(items) => items.iter().any(sized_by_viewport),
        Node::Negate(n) | Node::Invert(n) => sized_by_viewport(n),
        Node::Random(r) => r.any(&sized_by_viewport),
        Node::Anchor(a) => a.fallback.as_ref().is_some_and(sized_by_viewport),
        Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn tree_counting(node: &Node) -> bool {
    match node {
        Node::Func(Func::SiblingIndex | Func::SiblingCount, _) => true,
        Node::Func(_, items) | Node::Sum(items) | Node::Product(items) => items.iter().any(tree_counting),
        Node::Negate(n) | Node::Invert(n) => tree_counting(n),
        Node::Random(r) => r.any(&tree_counting),
        Node::Anchor(a) => a.fallback.as_ref().is_some_and(tree_counting),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn has_random(node: &Node) -> bool {
    match node {
        Node::Random(_) => true,
        Node::Func(_, items) | Node::Sum(items) | Node::Product(items) => items.iter().any(has_random),
        Node::Negate(n) | Node::Invert(n) => has_random(n),
        Node::Anchor(a) => a.fallback.as_ref().is_some_and(has_random),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn with_random_bases(node: Node, cx: &Context) -> Node {
    if !has_random(&node) {
        return node;
    }
    let Some(base) = cx.random else { return node };
    fn replace(node: &Node, base: &dyn Fn(RandomName) -> f64) -> Node {
        let each = |items: &[Node]| items.iter().map(|n| replace(n, base)).collect();
        match node {
            Node::Random(r) => {
                let mut r = r.map(&|n| replace(n, base));
                if let RandomKey::Cache { name, element, ua } = &r.key {
                    let value = base(RandomName { name: name.as_deref(), element: *element, ua: ua.as_deref() });
                    r.key = RandomKey::Fixed { value: Node::Leaf(Leaf::number(value as f32)), calc: false };
                }
                Node::Random(Box::new(r))
            }
            Node::Func(f, items) => Node::Func(*f, each(items)),
            Node::Sum(items) => Node::Sum(each(items)),
            Node::Product(items) => Node::Product(each(items)),
            Node::Negate(n) => Node::Negate(Box::new(replace(n, base))),
            Node::Invert(n) => Node::Invert(Box::new(replace(n, base))),
            Node::Anchor(a) => Node::Anchor(Box::new(a.map(&|n| replace(n, base)))),
            Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => node.clone(),
        }
    }
    replace(&node, base)
}

fn with_tree_counts(node: &Node, cx: &Context) -> Node {
    if !counts_tree(node) {
        return node.clone();
    }
    let Some(siblings) = cx.siblings else { return node.clone() };
    cx.note(Uses::SIBLINGS);
    let (index, count) = siblings();
    fn replace(node: &Node, index: f32, count: f32) -> Node {
        let each = |items: &[Node]| items.iter().map(|n| replace(n, index, count)).collect();
        match node {
            Node::Func(Func::SiblingIndex, _) => Node::Leaf(Leaf::number(index)),
            Node::Func(Func::SiblingCount, _) => Node::Leaf(Leaf::number(count)),
            Node::Func(f, items) => Node::Func(*f, each(items)),
            Node::Sum(items) => Node::Sum(each(items)),
            Node::Product(items) => Node::Product(each(items)),
            Node::Negate(n) => Node::Negate(Box::new(replace(n, index, count))),
            Node::Invert(n) => Node::Invert(Box::new(replace(n, index, count))),
            Node::Random(r) => Node::Random(Box::new(r.map(&|n| replace(n, index, count)))),
            Node::Anchor(a) => Node::Anchor(Box::new(a.map(&|n| replace(n, index, count)))),
            Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => node.clone(),
        }
    }
    replace(node, index as f32, count as f32)
}

fn substitute_channels(node: &Node, value: &dyn Fn(&str) -> f32) -> Node {
    let each = |items: &[Node]| items.iter().map(|n| substitute_channels(n, value)).collect();
    match node {
        Node::Channel(c) => Node::Leaf(Leaf::number(value(c))),
        Node::Leaf(_) | Node::NoneArg | Node::Size => node.clone(),
        Node::Sum(items) => Node::Sum(each(items)),
        Node::Product(items) => Node::Product(each(items)),
        Node::Negate(n) => Node::Negate(Box::new(substitute_channels(n, value))),
        Node::Invert(n) => Node::Invert(Box::new(substitute_channels(n, value))),
        Node::Func(f, args) => Node::Func(*f, each(args)),
        Node::Random(r) => Node::Random(Box::new(r.map(&|n| substitute_channels(n, value)))),
        Node::Anchor(a) => Node::Anchor(Box::new(a.map(&|n| substitute_channels(n, value)))),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedLp {
    Px(f32),
    Percent(f32),
    Mixed { px: f32, percent: f32, range: Range },
    Tree(Box<Node>, Range),
}

impl ComputedLp {
    pub fn from_node(node: Node) -> ComputedLp {
        match node {
            Node::Leaf(Leaf { value, unit: Unit::Px }) => ComputedLp::Px(super::finite(value)),
            Node::Leaf(Leaf { value, unit: Unit::Percent }) => ComputedLp::Percent(super::finite(value)),
            Node::Sum(items) if items.len() == 2 => {
                let px = items.iter().filter_map(leaf_of).find(|l| l.unit == Unit::Px);
                let pct = items.iter().filter_map(leaf_of).find(|l| l.unit == Unit::Percent);
                match (px, pct) {
                    (Some(px), Some(pct)) if px.value == 0.0 => ComputedLp::Percent(super::finite(pct.value)),
                    (Some(px), Some(pct)) => ComputedLp::Mixed { px: super::finite(px.value), percent: super::finite(pct.value), range: Range::All },
                    _ => ComputedLp::Tree(Box::new(Node::Sum(items)), Range::All),
                }
            }
            other => ComputedLp::Tree(Box::new(other), Range::All),
        }
    }

    pub(crate) fn to_node(&self) -> Node {
        match self {
            ComputedLp::Px(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Px }),
            ComputedLp::Percent(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Percent }),
            ComputedLp::Mixed { px, percent, .. } => {
                Node::Sum(vec![Node::Leaf(Leaf { value: *percent, unit: Unit::Percent }), Node::Leaf(Leaf { value: *px, unit: Unit::Px })])
            }
            ComputedLp::Tree(node, _) => (**node).clone(),
        }
    }

    pub fn saturated(self, dppx: f32) -> ComputedLp {
        let limit = super::length_limit(dppx);
        let clamp = |v: f32| v.clamp(-limit, limit);
        match self {
            ComputedLp::Px(v) => ComputedLp::Px(clamp(v)),
            ComputedLp::Mixed { px, percent, range } => ComputedLp::Mixed { px: clamp(px), percent, range },
            other => other,
        }
    }

    pub fn within(self, range: Range) -> ComputedLp {
        let clamp = |v: f32| if range == Range::NonNegative { v.max(0.0) } else { v };
        match self {
            ComputedLp::Px(v) => ComputedLp::Px(clamp(v)),
            ComputedLp::Percent(v) => ComputedLp::Percent(clamp(v)),
            ComputedLp::Mixed { px, percent, .. } => ComputedLp::Mixed { px, percent, range },
            ComputedLp::Tree(node, _) => ComputedLp::Tree(node, range),
        }
    }

    pub fn zoomed(&self, zoom: f32) -> ComputedLp {
        let scale = |l: Leaf| if l.unit == Unit::Px { Leaf { value: super::finite(l.value * zoom), unit: l.unit } } else { l };
        match self {
            ComputedLp::Px(v) => ComputedLp::Px(super::finite(v * zoom)),
            ComputedLp::Percent(v) => ComputedLp::Percent(*v),
            ComputedLp::Mixed { px, percent, range } => ComputedLp::Mixed { px: super::finite(px * zoom), percent: *percent, range: *range },
            ComputedLp::Tree(node, range) => ComputedLp::from_node(simplify((**node).clone(), &scale)).within(*range),
        }
    }

    pub fn range(&self) -> Range {
        match self {
            ComputedLp::Mixed { range, .. } | ComputedLp::Tree(_, range) => *range,
            ComputedLp::Px(_) | ComputedLp::Percent(_) => Range::All,
        }
    }

    pub fn resolve(&self, basis: f32) -> f32 {
        let value = match self {
            ComputedLp::Px(v) => *v,
            ComputedLp::Percent(p) => basis * p / 100.0,
            ComputedLp::Mixed { px, percent, .. } => px + basis * percent / 100.0,
            ComputedLp::Tree(node, _) => {
                let n = simplify_computed(
                    (**node).clone(),
                    &|l| if l.unit == Unit::Percent { Leaf { value: basis * l.value / 100.0, unit: Unit::Px } } else { l },
                    false,
                );
                super::finite(leaf_of(&n).map_or(0.0, |l| l.value))
            }
        };
        if self.range() == Range::NonNegative { value.max(0.0) } else { value }
    }
}

impl ToCss for ComputedLp {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedLp::Px(v) => {
                write_number(dest, *v);
                dest.push_str("px");
            }
            ComputedLp::Percent(v) => {
                write_number(dest, *v);
                dest.push('%');
            }
            ComputedLp::Mixed { .. } => write_math(&self.to_node(), dest),
            ComputedLp::Tree(node, _) => write_math(node, dest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, accept: Accept) -> Option<String> {
        let mut parser = Parser::new(text);
        let r = parser.parse_entirely(|p| {
            let name = p.expect_function()?.clone();
            parse_math_function(p, &name, accept)
        });
        r.ok().map(|c| c.css())
    }

    #[test]
    fn specified_serialization() {
        let lp = Accept::LengthPercentage;
        let cases: &[(&str, Accept, Option<&str>)] = &[
            ("calc(-50% - 50%)", Accept::NumberOrPercentage, Some("calc(-100%)")),
            ("calc(25% * 2)", Accept::NumberOrPercentage, Some("calc(50%)")),
            ("calc(1 + 1)", Accept::NumberOrPercentage, Some("calc(2)")),
            ("clamp(50%, 0%, 70%)", Accept::NumberOrPercentage, Some("calc(50%)")),
            ("min(-0.4, 0.5)", Accept::NumberOrPercentage, Some("calc(-0.4)")),
            ("calc(50% + 0.5)", Accept::NumberOrPercentage, None),
            ("calc(2em + 3ex)", lp, Some("calc(2em + 3ex)")),
            ("calc(10px + 5%)", lp, Some("calc(5% + 10px)")),
            ("calc(1in + 1px)", lp, Some("calc(97px)")),
            ("calc(1in)", lp, Some("calc(96px)")),
            ("calc(10px - 5em)", lp, Some("calc(-5em + 10px)")),
            ("calc(2 * (1px + 2em))", lp, Some("calc(4em + 2px)")),
            ("calc(10px * 2px / 1px)", lp, Some("calc(20px)")),
            ("min(10px, 5%)", lp, Some("min(10px, 5%)")),
            ("calc(10px + 5%)", Accept::Length, None),
            ("calc(1px+2px)", lp, None),
            ("calc(1px -2px)", lp, None),
            ("calc(10px / 0)", lp, Some("calc(infinity * 1px)")),
            ("calc(infinity * 1px)", lp, Some("calc(infinity * 1px)")),
            ("round(1.5)", Accept::Number, Some("calc(2)")),
            ("calc(1px * 1px)", lp, None),
            ("calc((0px * 0px - 2px * 3px) / 1px)", lp, Some("calc(((0px * 0px) - (2px * 3px)) / 1px)")),
            ("calc((1px * 1px - 2px * 3px) / 1px * 2)", lp, Some("calc(2 * ((1px * 1px) - (2px * 3px)) / 1px)")),
            ("sin(90deg)", Accept::Number, Some("calc(1)")),
            ("min(1px + 1%)", lp, Some("calc(1% + 1px)")),
            ("max(1% + 1px)", lp, Some("calc(1% + 1px)")),
            ("min(1%)", Accept::Percentage, Some("calc(1%)")),
            ("max(1em)", lp, Some("calc(1em)")),
            ("min(min(1em, 1%))", lp, Some("min(1em, 1%)")),
            ("calc(2 * max(1em + 1%))", lp, Some("calc(2% + 2em)")),
            ("calc(1 / mod(-1, -1))", Accept::Number, Some("calc(-infinity)")),
            ("calc(1 / mod(1, -1))", Accept::Number, Some("calc(-infinity)")),
            ("calc(1 / mod(-1, 1))", Accept::Number, Some("calc(infinity)")),
            ("calc(1 / rem(-1, -1))", Accept::Number, Some("calc(-infinity)")),
            ("calc(1 / rem(-1, 1))", Accept::Number, Some("calc(-infinity)")),
            ("calc(1 / rem(1, -1))", Accept::Number, Some("calc(infinity)")),
        ];
        for (text, accept, want) in cases {
            assert_eq!(parse(text, *accept).as_deref(), *want, "{text}");
        }
    }

    #[test]
    fn an_infinite_length_saturates_at_blinks_css_length_limit_on_the_device() {
        let parse = |text: &str| {
            let mut parser = Parser::new(text);
            let calc = parser
                .parse_entirely(|p| {
                    let name = p.expect_function()?.clone();
                    parse_math_function(p, &name, Accept::LengthPercentage)
                })
                .unwrap();
            ComputedLp::from_node(calc.node)
        };
        assert_eq!(parse("calc(infinity * 1px)").saturated(1.0), ComputedLp::Px(33_554_428.0));
        assert_eq!(parse("calc(-infinity * 1px)").saturated(2.0), ComputedLp::Px(-16_777_214.0));
        assert_eq!(parse("calc(1e9px)").saturated(1.0), ComputedLp::Px(33_554_428.0));
        assert_eq!(parse("calc(12.5px)").saturated(3.0), ComputedLp::Px(12.5));
        assert_eq!(parse("calc(infinity * 1px)").saturated(0.0), ComputedLp::Px(33_554_428.0));
        assert_eq!(super::super::border::snap(33_554_428.0, 1.0, 1.0), 33_554_428.0);
    }

    #[test]
    fn squared_units_resolve_at_use() {
        let mut parser = Parser::new("calc((10% * 1px - 2px * 3px) / 1px)");
        let calc = parser
            .parse_entirely(|p| {
                let name = p.expect_function()?.clone();
                parse_math_function(p, &name, Accept::LengthPercentage)
            })
            .unwrap();
        assert_eq!(ComputedLp::from_node(calc.node).resolve(100.0), 4.0);
    }

    #[test]
    fn progress_function() {
        let (n, np, lp, length) = (Accept::Number, Accept::NumberOrPercentage, Accept::LengthPercentage, Accept::Length);
        let cases: &[(&str, Accept, Option<&str>)] = &[
            ("progress(100px, 0px, 100px)", n, Some("calc(1)")),
            ("progress(10em, 0px, 10em)", n, Some("progress(10em, 0px, 10em)")),
            ("progress(100px, (10px - 10px), 100px)", n, Some("calc(1)")),
            ("progress(1%, (10% - 10%), 100%)", np, Some("calc(0.01)")),
            ("calc(0.5 * progress(200px, 0px, 100px))", n, Some("calc(0.5)")),
            ("calc(0.5 * progress(-100px, 0px, 100px))", n, Some("calc(0)")),
            ("progress(2rad, 1rad, 1rad)", n, Some("calc(0)")),
            ("calc(50px * progress(100px, 0px, 100px))", lp, Some("calc(50px)")),
            ("progress(no-clamp 10em, 0px, 10rem)", n, Some("progress(no-clamp 10em, 0px, 10rem)")),
            ("calc(0.5 * progress(no-clamp 200px, 0px, 100px))", n, Some("calc(1)")),
            ("calc(0.5 * progress(no-clamp -100px, 0px, 100px))", n, Some("calc(-0.5)")),
            ("progress(no-clamp 2rad, 1rad, 1rad)", n, Some("calc(infinity)")),
            ("progress(no-clamp 1rad, 1rad, 1rad)", n, Some("calc(0)")),
            ("progress(no-clamp 0rad, 1rad, 1rad)", n, Some("calc(-infinity)")),
            ("calc(progress(50%, 0px, 100px) * 10px)", lp, Some("calc(10px * progress(50%, 0px, 100px))")),
            ("calc(1px * progress(10%, (10% - 10%), 100% / 10))", lp, Some("calc(1px)")),
            ("progress(1)", n, None),
            ("progress(50%, 0)", np, None),
            ("progress(no-clamp, 1, 0, 1)", n, None),
            ("progress(1 no-clamp, 0, 1)", n, None),
            ("progress(1, 0, 1 no-clamp)", n, None),
            ("progress(5, 0deg, 8deg)", n, None),
            ("progress(5%, 0px, 10px)", np, None),
            ("calc(1px * progress(10deg, 0, 10))", length, None),
            ("progress(10px * 10px, 10px * 10px, 10px * 10px)", n, None),
            ("progress(10px, 10px * 10px, 10px * 10px)", n, None),
        ];
        for (text, accept, want) in cases {
            assert_eq!(parse(text, *accept).as_deref(), *want, "{text}");
        }
    }

    #[test]
    fn node_limit_rejects() {
        let text = format!("calc({})", vec!["1px"; limits::CALC_NODES + 10].join(" + "));
        assert_eq!(parse(&text, Accept::Length), None);
        let deep = format!("{}1px{}", "calc(".repeat(200), ")".repeat(200));
        assert_eq!(parse(&deep, Accept::Length), None);
    }

    #[test]
    fn colour_channels() {
        const RGB: &[&str] = &["r", "g", "b", "alpha"];
        let parse_channels = |text: &str| -> Option<Calc> {
            let mut p = Parser::new(text);
            p.parse_entirely(|p| {
                let name = p.expect_function()?.to_string();
                parse_math_function_with_channels(p, &name, Accept::Number, RGB)
            })
            .ok()
        };
        for (text, css) in [
            ("calc(g * .5 + g * .5)", "calc((0.5 * g) + (0.5 * g))"),
            ("calc(b * .5 - g * .5)", "calc((0.5 * b) - (0.5 * g))"),
            ("calc(r - 20)", "calc(-20 + r)"),
            ("calc(r / 3)", "calc(0.333333 * r)"),
            ("calc(alpha)", "calc(alpha)"),
        ] {
            let calc = parse_channels(text).unwrap_or_else(|| panic!("{text}"));
            let mut out = String::new();
            calc.to_css(&mut out);
            assert_eq!(out, css);
            let mut again = String::new();
            parse_channels(&out).unwrap_or_else(|| panic!("{out} reparse")).to_css(&mut again);
            assert_eq!(again, out);
        }
        let calc = parse_channels("calc(r * 2 + alpha)").unwrap_or_else(|| panic!("parse"));
        let values = calc.with_channels(&|c| if c == "r" { 10.0 } else { 0.5 });
        assert_eq!(values.numeric(), Some(Leaf::number(20.5)));
        assert_eq!(parse("calc(r)", Accept::Number), None);
        assert!(parse_channels("calc(x)").is_none());
    }
}
