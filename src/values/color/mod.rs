pub(crate) mod mix;
pub mod named;
pub mod relative;
pub mod space;

use cssparser::{Parser, Token};

use super::calc::{Accept, Calc, Unit, is_math_function, parse_math_function};
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, Uses, invalid, write_decimal};
pub use mix::{HueMethod, Mix, Pct};
pub use relative::{ComputedRelative, Relative};
pub use space::Space;
use space::V3;

pub(crate) const MISSING_0: u8 = 1;
pub(crate) const MISSING_1: u8 = 2;
pub(crate) const MISSING_2: u8 = 4;
pub(crate) const MISSING_ALPHA: u8 = 8;
const CHANNEL_ROUNDING: f64 = 0.5 + 1e-4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AbsoluteColor {
    pub space: Space,
    pub c0: f32,
    pub c1: f32,
    pub c2: f32,
    pub alpha: f32,
    pub missing: u8,
}

impl AbsoluteColor {
    pub const TRANSPARENT: AbsoluteColor = AbsoluteColor { space: Space::Legacy, c0: 0.0, c1: 0.0, c2: 0.0, alpha: 0.0, missing: 0 };
    pub const BLACK: AbsoluteColor = AbsoluteColor { space: Space::Legacy, c0: 0.0, c1: 0.0, c2: 0.0, alpha: 1.0, missing: 0 };

    pub fn rgb_u32(rgb: u32) -> AbsoluteColor {
        let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
        let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
        let b = (rgb & 0xff) as f32 / 255.0;
        AbsoluteColor { space: Space::Legacy, c0: r, c1: g, c2: b, alpha: 1.0, missing: 0 }
    }

    fn values(&self) -> V3 {
        let get = |v: f32, bit: u8| if self.missing & bit != 0 { 0.0 } else { f64::from(v) };
        (get(self.c0, MISSING_0), get(self.c1, MISSING_1), get(self.c2, MISSING_2))
    }

    fn alpha_value(&self) -> f32 {
        if self.missing & MISSING_ALPHA != 0 { 0.0 } else { self.alpha }
    }

    pub fn to_space(&self, space: Space) -> AbsoluteColor {
        if self.space == space {
            return *self;
        }
        let (a, b, c) = space::convert(self.space, space, self.values());
        let f = |v: f64| super::finite(v as f32);
        let mut out = AbsoluteColor { space, c0: f(a), c1: f(b), c2: f(c), alpha: super::finite(self.alpha), missing: self.missing & MISSING_ALPHA };
        match space.hue_index() {
            Some(0) if a.is_nan() => out.missing |= MISSING_0,
            Some(2) if c.is_nan() => out.missing |= MISSING_2,
            _ => {}
        }
        out.mark_powerless();
        out.missing |= carried_missing(self.space, space, self.missing);
        out
    }

    fn mark_powerless(&mut self) {
        let hue_missing = match self.space {
            Space::Lch => self.c1.abs() <= 0.0015,
            Space::Oklch => self.c1.abs() <= 0.000_004,
            Space::Hsl => self.c1 == 0.0 || self.c0.is_nan(),
            Space::Hwb => self.c1 + self.c2 >= 100.0 || self.c0.is_nan(),
            _ => false,
        };
        if hue_missing {
            match self.space.hue_index() {
                Some(0) => {
                    self.c0 = 0.0;
                    self.missing |= MISSING_0;
                }
                Some(2) => {
                    self.c2 = 0.0;
                    self.missing |= MISSING_2;
                }
                _ => {}
            }
        }
    }

    fn components(&self) -> [f32; 4] {
        let (r, g, b) = self.values();
        [r as f32, g as f32, b as f32, self.alpha_value()]
    }

    pub fn to_srgb(&self) -> [f32; 4] {
        let c = self.to_space(Space::Srgb);
        let (r, g, b) = c.values();
        [r as f32, g as f32, b as f32, self.alpha_value().clamp(0.0, 1.0)]
    }

    pub(crate) fn write(&self, dest: &mut String) {
        match self.space {
            Space::Hsl | Space::Hwb if self.missing != 0 => {
                dest.push_str(self.space.name());
                dest.push('(');
                let comp = |dest: &mut String, v: f32, bit: u8, unit: &str| {
                    if self.missing & bit != 0 {
                        dest.push_str("none");
                    } else {
                        write_decimal(dest, v);
                        dest.push_str(unit);
                    }
                };
                comp(dest, self.c0, MISSING_0, "");
                dest.push(' ');
                comp(dest, self.c1, MISSING_1, "%");
                dest.push(' ');
                comp(dest, self.c2, MISSING_2, "%");
                if self.missing & MISSING_ALPHA != 0 {
                    dest.push_str(" / none");
                } else if self.alpha < 1.0 {
                    dest.push_str(" / ");
                    write_decimal(dest, self.alpha.max(0.0));
                }
                dest.push(')');
            }
            Space::Legacy | Space::Hsl | Space::Hwb => {
                let c = if self.space == Space::Legacy { *self } else { self.to_space(Space::Legacy) };
                let (r, g, b) = c.values();
                let channel = |v: f64| (v * 255.0 + CHANNEL_ROUNDING).clamp(0.0, 255.0).floor() as u8;
                let alpha = self.alpha_value().clamp(0.0, 1.0);
                if alpha >= 1.0 {
                    dest.push_str(&format!("rgb({}, {}, {})", channel(r), channel(g), channel(b)));
                } else {
                    dest.push_str(&format!("rgba({}, {}, {}, ", channel(r), channel(g), channel(b)));
                    write_alpha(dest, alpha);
                    dest.push(')');
                }
            }
            space => {
                match space {
                    Space::Lab | Space::Lch | Space::Oklab | Space::Oklch => {
                        dest.push_str(space.name());
                        dest.push('(');
                    }
                    _ => {
                        dest.push_str("color(");
                        dest.push_str(space.name());
                        dest.push(' ');
                    }
                }
                let comp = |dest: &mut String, v: f32, bit: u8| {
                    if self.missing & bit != 0 {
                        dest.push_str("none");
                    } else if v >= f32::MAX {
                        dest.push_str("calc(infinity)");
                    } else if v <= -f32::MAX {
                        dest.push_str("calc(-infinity)");
                    } else {
                        write_decimal(dest, v);
                    }
                };
                comp(dest, self.c0, MISSING_0);
                dest.push(' ');
                comp(dest, self.c1, MISSING_1);
                dest.push(' ');
                comp(dest, self.c2, MISSING_2);
                if self.missing & MISSING_ALPHA != 0 {
                    dest.push_str(" / none");
                } else if self.alpha < 1.0 {
                    dest.push_str(" / ");
                    write_decimal(dest, self.alpha.max(0.0));
                }
                dest.push(')');
            }
        }
    }
}

fn component_kind(space: Space, index: u8) -> u8 {
    const RED: u8 = 1;
    const GREEN: u8 = 2;
    const BLUE: u8 = 3;
    const LIGHTNESS: u8 = 4;
    const COLORFULNESS: u8 = 5;
    const HUE: u8 = 6;
    const OPPONENT_A: u8 = 7;
    const OPPONENT_B: u8 = 8;
    match (space, index) {
        (s, 0) if s.is_rectangular_rgb() => RED,
        (s, 1) if s.is_rectangular_rgb() => GREEN,
        (s, 2) if s.is_rectangular_rgb() => BLUE,
        (Space::Hsl, 0) | (Space::Hwb, 0) | (Space::Lch, 2) | (Space::Oklch, 2) => HUE,
        (Space::Hsl, 1) | (Space::Lch, 1) | (Space::Oklch, 1) => COLORFULNESS,
        (Space::Hsl, 2) | (Space::Lab, 0) | (Space::Lch, 0) | (Space::Oklab, 0) | (Space::Oklch, 0) => LIGHTNESS,
        (Space::Lab, 1) | (Space::Oklab, 1) => OPPONENT_A,
        (Space::Lab, 2) | (Space::Oklab, 2) => OPPONENT_B,
        _ => 0,
    }
}

const ALL_COMPONENTS: u8 = MISSING_0 | MISSING_1 | MISSING_2;

fn carried_missing(from: Space, to: Space, missing: u8) -> u8 {
    if missing & ALL_COMPONENTS == ALL_COMPONENTS {
        return ALL_COMPONENTS;
    }
    let mut out = 0;
    for (i, bit) in [(0u8, MISSING_0), (1, MISSING_1), (2, MISSING_2)] {
        if missing & bit == 0 {
            continue;
        }
        let kind = component_kind(from, i);
        if kind == 0 {
            continue;
        }
        for (j, tbit) in [(0u8, MISSING_0), (1, MISSING_1), (2, MISSING_2)] {
            if component_kind(to, j) == kind {
                out |= tbit;
            }
        }
    }
    let opponents_missing = matches!(from, Space::Lab | Space::Oklab) && missing & (MISSING_1 | MISSING_2) == MISSING_1 | MISSING_2;
    if opponents_missing {
        for (j, tbit) in [(0u8, MISSING_0), (1, MISSING_1), (2, MISSING_2)] {
            if matches!(component_kind(to, j), 5 | 6) {
                out |= tbit;
            }
        }
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
pub enum Component {
    None,
    Number(f32),
    Calc(Box<Calc>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Kind {
    percent: Option<f32>,
    hue: bool,
    number_scale: f32,
}

impl Kind {
    const fn new(percent: Option<f32>) -> Kind {
        Kind { percent, hue: false, number_scale: 1.0 }
    }
    const HUE: Kind = Kind { percent: None, hue: true, number_scale: 1.0 };
}

impl Component {
    fn parse(input: &mut Parser, kind: Kind, allow_none: bool) -> PResult<Component> {
        let token = input.next()?.clone();
        match token {
            Token::Ident(ref i) if allow_none && i.eq_ignore_ascii_case("none") => Ok(Component::None),
            Token::Number { value, .. } => Ok(Component::Number(value * kind.number_scale)),
            Token::Percentage { unit_value, .. } => match kind.percent {
                Some(scale) => Ok(Component::Number(unit_value * scale)),
                None => invalid(),
            },
            Token::Dimension { value, ref unit, .. } if kind.hue => match Unit::from_name(unit) {
                Some(u) if u.base() == Some(super::calc::Base::Angle) => Ok(Component::Number(value * angle_factor(u))),
                _ => invalid(),
            },
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                let accept = if kind.hue {
                    Accept::NumberOrAngle
                } else if kind.percent.is_some() {
                    Accept::NumberOrPercentage
                } else {
                    Accept::Number
                };
                let calc = parse_math_function(input, &name, accept)?;
                Ok(Component::Calc(Box::new(calc)))
            }
            _ => invalid(),
        }
    }

    fn value(&self, kind: Kind, cx: Option<&Context>) -> Option<f32> {
        match self {
            Component::None => None,
            Component::Number(v) => Some(*v),
            Component::Calc(c) => {
                let leaf = match cx {
                    Some(cx) => match c.compute_keeping_percentages(cx) {
                        super::calc::Node::Leaf(l) => l,
                        _ => return Some(f32::NAN),
                    },
                    None => c.numeric()?,
                };
                Some(match leaf.unit {
                    Unit::Number => leaf.value * kind.number_scale,
                    Unit::Percent => leaf.value / 100.0 * kind.percent.unwrap_or(0.0),
                    u => leaf.value * angle_factor(u),
                })
            }
        }
    }

    fn is_number_literal(&self) -> bool {
        matches!(self, Component::Number(_))
    }
}

fn angle_factor(u: Unit) -> f32 {
    match u {
        Unit::Rad => 180.0 / std::f32::consts::PI,
        Unit::Grad => 0.9,
        Unit::Turn => 360.0,
        _ => 1.0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Hex,
    Rgb,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
    Predefined(Space),
}

#[derive(Clone, PartialEq, Debug)]
pub struct ColorFunction {
    pub syntax: Syntax,
    pub legacy: bool,
    pub c: [Component; 3],
    pub alpha: Option<Component>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Color {
    CurrentColor,
    Named(&'static str, AbsoluteColor),
    System(&'static str),
    Function(Box<ColorFunction>),
    LightDark(Box<Color>, Box<Color>),
    Mix(Box<Mix<Color, Pct>>),
    Relative(Box<Relative>),
    Contrast(Box<Color>),
}

impl Color {
    pub fn from_rgb(rgb: u32) -> Color {
        Color::Function(Box::new(ColorFunction {
            syntax: Syntax::Hex,
            legacy: true,
            c: [Component::Number(((rgb >> 16) & 0xff) as f32), Component::Number(((rgb >> 8) & 0xff) as f32), Component::Number((rgb & 0xff) as f32)],
            alpha: None,
        }))
    }
}

fn parse_hex(hex: &str) -> Option<AbsoluteColor> {
    let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<Vec<u8>>>()?;
    let (r, g, b, a) = match digits.as_slice() {
        [r, g, b] => (r * 17, g * 17, b * 17, 255),
        [r, g, b, a] => (r * 17, g * 17, b * 17, a * 17),
        [r1, r2, g1, g2, b1, b2] => (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, 255),
        [r1, r2, g1, g2, b1, b2, a1, a2] => (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, a1 * 16 + a2),
        _ => return None,
    };
    Some(AbsoluteColor {
        space: Space::Legacy,
        c0: f32::from(r) / 255.0,
        c1: f32::from(g) / 255.0,
        c2: f32::from(b) / 255.0,
        alpha: f32::from(a) / 255.0,
        missing: 0,
    })
}

const ALPHA: Kind = Kind::new(Some(1.0));

fn parse_alpha_slash(input: &mut Parser) -> PResult<Option<Component>> {
    if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        return Ok(Some(Component::parse(input, ALPHA, true)?));
    }
    Ok(None)
}

fn kinds(syntax: Syntax) -> [Kind; 3] {
    match syntax {
        Syntax::Hex | Syntax::Rgb => [Kind::new(Some(255.0)); 3],
        Syntax::Hsl | Syntax::Hwb => [Kind::HUE, Kind::new(Some(100.0)), Kind::new(Some(100.0))],
        Syntax::Lab => [Kind::new(Some(100.0)), Kind::new(Some(125.0)), Kind::new(Some(125.0))],
        Syntax::Lch => [Kind::new(Some(100.0)), Kind::new(Some(150.0)), Kind::HUE],
        Syntax::Oklab => [Kind::new(Some(1.0)), Kind::new(Some(0.4)), Kind::new(Some(0.4))],
        Syntax::Oklch => [Kind::new(Some(1.0)), Kind::new(Some(0.4)), Kind::HUE],
        Syntax::Predefined(_) => [Kind::new(Some(1.0)); 3],
    }
}

fn parse_function(input: &mut Parser, name: &str) -> PResult<Color> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "light-dark" => {
            return input.parse_nested_block(|i| {
                let a = Color::parse(i)?;
                i.expect_comma()?;
                let b = Color::parse(i)?;
                Ok(Color::LightDark(Box::new(a), Box::new(b)))
            });
        }
        "color-mix" => return input.parse_nested_block(|i| Ok(Color::Mix(Box::new(Mix::parse(i)?)))),
        "alpha" => return input.parse_nested_block(|i| Ok(Color::Relative(Box::new(relative::parse_alpha(i)?)))),
        "contrast-color" => return input.parse_nested_block(|i| Ok(Color::Contrast(Box::new(Color::parse(i)?)))),
        _ => {}
    }
    let syntax = match lower.as_str() {
        "rgb" | "rgba" => Syntax::Rgb,
        "hsl" | "hsla" => Syntax::Hsl,
        "hwb" => Syntax::Hwb,
        "lab" => Syntax::Lab,
        "lch" => Syntax::Lch,
        "oklab" => Syntax::Oklab,
        "oklch" => Syntax::Oklch,
        "color" => Syntax::Predefined(Space::Srgb),
        _ => return invalid(),
    };
    input.parse_nested_block(|input| {
        if input.try_parse(|i| i.expect_ident_matching("from")).is_ok() {
            return Ok(Color::Relative(Box::new(relative::parse_relative(input, syntax)?)));
        }
        let syntax = match syntax {
            Syntax::Predefined(_) => {
                let ident = input.expect_ident()?.clone();
                match Space::from_predefined(&ident) {
                    Some(s) => Syntax::Predefined(s),
                    None => return invalid(),
                }
            }
            s => s,
        };
        let [k0, k1, k2] = kinds(syntax);
        if matches!(syntax, Syntax::Rgb | Syntax::Hsl)
            && let Ok(f) = input.try_parse(|i| parse_legacy(i, syntax, [k0, k1, k2]))
        {
            return Ok(Color::Function(Box::new(f)));
        }
        let c0 = Component::parse(input, k0, true)?;
        let c1 = Component::parse(input, k1, true)?;
        let c2 = Component::parse(input, k2, true)?;
        let alpha = parse_alpha_slash(input)?;
        let mut c = [c0, c1, c2];
        clamp_at_parse(syntax, &mut c);
        let alpha = alpha.map(|a| match a {
            Component::Number(v) => Component::Number(v.clamp(0.0, 1.0)),
            other => other,
        });
        Ok(Color::Function(Box::new(ColorFunction { syntax, legacy: false, c, alpha })))
    })
}

fn clamp_at_parse(syntax: Syntax, c: &mut [Component; 3]) {
    if syntax == Syntax::Rgb {
        for comp in c.iter_mut() {
            if let Component::Number(v) = comp {
                *v = v.clamp(0.0, 255.0);
            }
        }
        return;
    }
    let [c0, c1, _] = c;
    let clamp = |comp: &mut Component, lo: f32, hi: f32| {
        if let Component::Number(v) = comp {
            *v = v.clamp(lo, hi);
        }
    };
    match syntax {
        Syntax::Lab | Syntax::Lch => clamp(c0, 0.0, 100.0),
        Syntax::Oklab | Syntax::Oklch => clamp(c0, 0.0, 1.0),
        _ => {}
    }
    match syntax {
        Syntax::Lch | Syntax::Oklch => clamp(c1, 0.0, f32::MAX),
        Syntax::Hsl => clamp(c1, 0.0, f32::MAX),
        _ => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Number,
    Percent,
    Other,
}

fn next_shape(input: &mut Parser) -> Shape {
    let start = input.state();
    let shape = match input.next() {
        Ok(Token::Number { .. }) => Shape::Number,
        Ok(Token::Percentage { .. }) => Shape::Percent,
        _ => Shape::Other,
    };
    input.reset(&start);
    shape
}

fn parse_legacy(input: &mut Parser, syntax: Syntax, kinds: [Kind; 3]) -> PResult<ColorFunction> {
    let [k0, k1, k2] = kinds;
    let s0 = next_shape(input);
    let c0 = Component::parse(input, k0, false)?;
    input.expect_comma()?;
    let s1 = next_shape(input);
    let c1 = Component::parse(input, k1, false)?;
    input.expect_comma()?;
    let s2 = next_shape(input);
    let c2 = Component::parse(input, k2, false)?;
    let shapes_ok = match syntax {
        Syntax::Rgb => {
            let known: Vec<Shape> = [s0, s1, s2].into_iter().filter(|s| *s != Shape::Other).collect();
            known.windows(2).all(|w| matches!(w, [a, b] if a == b))
        }
        _ => s0 != Shape::Percent && s1 != Shape::Number && s2 != Shape::Number,
    };
    if !shapes_ok {
        return invalid();
    }
    let alpha = if input.try_parse(|i| i.expect_comma()).is_ok() { Some(Component::parse(input, ALPHA, false)?) } else { None };
    input.expect_exhausted()?;
    let mut c = [c0, c1, c2];
    clamp_at_parse(syntax, &mut c);
    Ok(ColorFunction {
        syntax,
        legacy: true,
        c,
        alpha: alpha.map(|a| match a {
            Component::Number(v) => Component::Number(v.clamp(0.0, 1.0)),
            other => other,
        }),
    })
}

impl Parse for Color {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Hash(ref h) | Token::IDHash(ref h) => match parse_hex(h) {
                Some(c) => Ok(Color::Function(Box::new(ColorFunction {
                    syntax: Syntax::Hex,
                    legacy: true,
                    c: [Component::Number(c.c0 * 255.0), Component::Number(c.c1 * 255.0), Component::Number(c.c2 * 255.0)],
                    alpha: Some(Component::Number(c.alpha)),
                }))),
                None => invalid(),
            },
            Token::Ident(ref ident) => {
                let lower = ident.to_ascii_lowercase();
                if lower == "currentcolor" {
                    return Ok(Color::CurrentColor);
                }
                if lower == "transparent" {
                    return Ok(Color::Named("transparent", AbsoluteColor::TRANSPARENT));
                }
                if let Some((name, rgb)) = named::NAMED.iter().find(|(n, _)| *n == lower) {
                    return Ok(Color::Named(name, AbsoluteColor::rgb_u32(*rgb)));
                }
                if let Some((name, _, _)) = named::SYSTEM.iter().find(|(n, _, _)| *n == lower) {
                    return Ok(Color::System(name));
                }
                invalid()
            }
            Token::Function(ref name) => {
                let name = name.to_string();
                parse_function(input, &name)
            }
            _ => invalid(),
        }
    }
}

impl ColorFunction {
    fn absolute(&self, cx: Option<&Context>) -> Option<AbsoluteColor> {
        let kinds = kinds(self.syntax);
        let mut missing = 0;
        let mut vals = [0.0f32; 3];
        for ((slot, comp), (kind, bit)) in vals.iter_mut().zip(self.c.iter()).zip(kinds.iter().zip([MISSING_0, MISSING_1, MISSING_2])) {
            match comp.value(*kind, cx) {
                Some(v) => *slot = v,
                None if matches!(comp, Component::None) => missing |= bit,
                None => return None,
            }
        }
        let alpha = match &self.alpha {
            None => 1.0,
            Some(a) => match a.value(ALPHA, cx) {
                Some(v) => v.clamp(0.0, 1.0),
                None if matches!(a, Component::None) => {
                    missing |= MISSING_ALPHA;
                    0.0
                }
                None => return None,
            },
        };
        let [a, b, c] = vals;
        let finite = super::finite;
        let hue = |h: f32| if h.is_finite() { h.rem_euclid(360.0) } else { 0.0 };
        let (space, a, b, c) = match self.syntax {
            Syntax::Hex | Syntax::Rgb => {
                let space = if missing != 0 { Space::Srgb } else { Space::Legacy };
                (space, finite(a) / 255.0, finite(b) / 255.0, finite(c) / 255.0)
            }
            Syntax::Hsl => (Space::Hsl, hue(a), finite(b), finite(c)),
            Syntax::Hwb => (Space::Hwb, hue(a), finite(b), finite(c)),
            Syntax::Lab => (Space::Lab, finite(a).clamp(0.0, 100.0), finite(b), finite(c)),
            Syntax::Lch => (Space::Lch, finite(a).clamp(0.0, 100.0), finite(b).max(0.0), hue(c)),
            Syntax::Oklab => (Space::Oklab, finite(a).clamp(0.0, 1.0), finite(b), finite(c)),
            Syntax::Oklch => (Space::Oklch, finite(a).clamp(0.0, 1.0), finite(b).max(0.0), hue(c)),
            Syntax::Predefined(s) => (s, finite(a), finite(b), finite(c)),
        };
        let byte_alpha = self.legacy && missing == 0 && matches!(self.syntax, Syntax::Hex | Syntax::Rgb);
        let alpha = if byte_alpha { quantize_alpha(finite(alpha)) } else { finite(alpha) };
        Some(AbsoluteColor { space, c0: a, c1: b, c2: c, alpha, missing })
    }

    fn uses_calc(&self) -> bool {
        self.c.iter().chain(self.alpha.iter()).any(|c| !c.is_number_literal() && !matches!(c, Component::None))
    }

    fn write_specified(&self, dest: &mut String) {
        let legacy_syntax = matches!(self.syntax, Syntax::Hex | Syntax::Rgb | Syntax::Hsl | Syntax::Hwb);
        if (legacy_syntax || !self.uses_calc())
            && let Some(abs) = self.absolute(None)
        {
            abs.write(dest);
            return;
        }
        match self.syntax {
            Syntax::Predefined(s) => {
                dest.push_str("color(");
                dest.push_str(s.name());
                dest.push(' ');
            }
            Syntax::Hex | Syntax::Rgb => dest.push_str("rgb("),
            Syntax::Hsl => dest.push_str("hsl("),
            Syntax::Hwb => dest.push_str("hwb("),
            Syntax::Lab => dest.push_str("lab("),
            Syntax::Lch => dest.push_str("lch("),
            Syntax::Oklab => dest.push_str("oklab("),
            Syntax::Oklch => dest.push_str("oklch("),
        }
        for (i, c) in self.c.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            write_component(c, dest);
        }
        if let Some(a) = &self.alpha {
            let literal_one = matches!(a, Component::Number(v) if *v >= 1.0);
            if !literal_one {
                dest.push_str(" / ");
                write_component(a, dest);
            }
        }
        dest.push(')');
    }
}

fn write_component(c: &Component, dest: &mut String) {
    match c {
        Component::None => dest.push_str("none"),
        Component::Number(v) => write_decimal(dest, *v),
        Component::Calc(calc) => calc.to_css(dest),
    }
}

impl ToCss for Color {
    fn to_css(&self, dest: &mut String) {
        match self {
            Color::CurrentColor => dest.push_str("currentcolor"),
            Color::Named(name, _) | Color::System(name) => dest.push_str(name),
            Color::Function(f) => f.write_specified(dest),
            Color::LightDark(a, b) => {
                dest.push_str("light-dark(");
                a.to_css(dest);
                dest.push_str(", ");
                b.to_css(dest);
                dest.push(')');
            }
            Color::Mix(m) => m.to_css(dest),
            Color::Relative(r) => r.to_css(dest),
            Color::Contrast(c) => {
                dest.push_str("contrast-color(");
                c.to_css(dest);
                dest.push(')');
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedColor {
    Absolute(AbsoluteColor),
    CurrentColor,
    Mix(Box<Mix<ComputedColor, f32>>),
    Relative(Box<ComputedRelative>),
    Contrast(Box<ComputedColor>),
    Interpolated(Box<Interpolation>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Interpolation {
    pub from: ComputedColor,
    pub to: ComputedColor,
    pub progress: f32,
}

impl ComputedColor {
    pub const TRANSPARENT: ComputedColor = ComputedColor::Absolute(AbsoluteColor::TRANSPARENT);

    pub fn resolve(&self, current: &AbsoluteColor) -> AbsoluteColor {
        match self {
            ComputedColor::Absolute(c) => *c,
            ComputedColor::CurrentColor => *current,
            ComputedColor::Mix(m) => m.resolve(current),
            ComputedColor::Relative(r) => r.apply(&r.origin.resolve(current)),
            ComputedColor::Contrast(c) => contrast(&c.resolve(current)),
            ComputedColor::Interpolated(i) => mix::interpolate(&i.from.resolve(current), &i.to.resolve(current), i.progress),
        }
    }
}

fn contrast(color: &AbsoluteColor) -> AbsoluteColor {
    let [r, g, b, _] = color.to_space(Space::SrgbLinear).components();
    let luminance = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
    let with_white = 1.05 / (luminance + 0.05);
    let with_black = (luminance + 0.05) / 0.05;
    if with_white >= with_black { AbsoluteColor::rgb_u32(0xffffff) } else { AbsoluteColor::BLACK }
}

fn system_color(name: &str, dark: bool) -> AbsoluteColor {
    named::SYSTEM
        .iter()
        .find(|(n, _, _)| *n == name)
        .map_or(AbsoluteColor::BLACK, |(_, light, dark_rgb)| AbsoluteColor::rgb_u32(if dark { *dark_rgb } else { *light }))
}

impl ToComputed for Color {
    type Computed = ComputedColor;
    fn to_computed(&self, cx: &Context) -> ComputedColor {
        match self {
            Color::CurrentColor => ComputedColor::CurrentColor,
            Color::Named(_, c) => ComputedColor::Absolute(*c),
            Color::System(name) => {
                cx.note(Uses::COLOR_SCHEME);
                ComputedColor::Absolute(system_color(name, cx.dark))
            }
            Color::Function(f) => ComputedColor::Absolute(f.absolute(Some(cx)).unwrap_or(AbsoluteColor::TRANSPARENT)),
            Color::LightDark(a, b) => {
                cx.note(Uses::COLOR_SCHEME);
                if cx.dark { b.to_computed(cx) } else { a.to_computed(cx) }
            }
            Color::Mix(m) => m.compute(cx),
            Color::Relative(r) => match r.origin.to_computed(cx) {
                ComputedColor::Absolute(origin) => ComputedColor::Absolute(r.map_origin((), cx).apply(&origin)),
                origin => ComputedColor::Relative(Box::new(r.map_origin(origin, cx))),
            },
            Color::Contrast(c) => match c.to_computed(cx) {
                ComputedColor::Absolute(a) => ComputedColor::Absolute(contrast(&a)),
                other => ComputedColor::Contrast(Box::new(other)),
            },
        }
    }
}

impl ToCss for ComputedColor {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedColor::Absolute(c) => c.write(dest),
            ComputedColor::CurrentColor => dest.push_str("currentcolor"),
            ComputedColor::Mix(m) => m.to_css(dest),
            ComputedColor::Relative(r) => r.to_css(dest),
            ComputedColor::Contrast(c) => {
                dest.push_str("contrast-color(");
                c.to_css(dest);
                dest.push(')');
            }
            ComputedColor::Interpolated(i) => {
                dest.push_str("color-mix(in srgb, ");
                i.from.to_css(dest);
                dest.push(' ');
                write_decimal(dest, (1.0 - i.progress) * 100.0);
                dest.push_str("%, ");
                i.to.to_css(dest);
                dest.push(' ');
                write_decimal(dest, i.progress * 100.0);
                dest.push_str("%)");
            }
        }
    }
}

impl ToResolved for ComputedColor {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        self.resolve(cx.color).write(dest);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ForegroundColor(pub Color);

impl Parse for ForegroundColor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(ForegroundColor(Color::parse(input)?))
    }
}

impl ToCss for ForegroundColor {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for ForegroundColor {
    type Computed = AbsoluteColor;
    fn to_computed(&self, cx: &Context) -> AbsoluteColor {
        self.0.to_computed(cx).resolve(&cx.parent_color)
    }
}

fn quantize_alpha(alpha: f32) -> f32 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() / 255.0
}

fn write_alpha(dest: &mut String, alpha: f32) {
    let quantized = quantize_alpha(alpha);
    let byte = (quantized * 255.0).round();
    for places in 2..=3 {
        let scale = 10f32.powi(places);
        let short = (quantized * scale).round() / scale;
        if (short * 255.0).round() == byte {
            write_decimal(dest, short);
            return;
        }
    }
    write_decimal(dest, quantized);
}

impl ToCss for AbsoluteColor {
    fn to_css(&self, dest: &mut String) {
        self.write(dest);
    }
}

impl ToResolved for AbsoluteColor {
    fn to_resolved(&self, _cx: &ResolveContext, dest: &mut String) {
        self.write(dest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;

    fn parse(text: &str) -> Option<Color> {
        let mut p = Parser::new(text);
        p.parse_entirely(Color::parse).ok()
    }

    fn cx(device: &Device) -> Context<'_> {
        Context {
            device,
            font_size: 16.0,
            parent_font_size: 16.0,
            root_font_size: 16.0,
            line_height: crate::values::font::ComputedLineHeight::Normal,
            parent_line_height: crate::values::font::ComputedLineHeight::Normal,
            root_line_height: crate::values::font::ComputedLineHeight::Normal,
            for_font_size: false,
            for_line_height: false,
            dark: false,
            parent_color: AbsoluteColor::BLACK,
            font: Default::default(),
            uses: Default::default(),
            base: std::cell::Cell::new(None),
            metrics: None,
            siblings: None,
            random: None,
            axes: Default::default(),
            container: None,
        }
    }

    #[test]
    fn comma_rgb_alpha_is_a_byte_like_chrome() {
        let device = Device::default();
        let cx = cx(&device);
        let cases: &[(&str, &str)] = &[
            ("color-mix(in srgb, rgba(0,0,0,0.5), rgba(0,0,0,0.5))", "color(srgb 0 0 0 / 0.501961)"),
            ("color-mix(in srgb, rgba(0,0,0,0.3), rgba(0,0,0,0.3))", "color(srgb 0 0 0 / 0.301961)"),
            ("color-mix(in srgb, rgb(0,0,0,0.74409), rgb(0,0,0,0.74409))", "color(srgb 0 0 0 / 0.745098)"),
            ("color-mix(in srgb, rgb(0 0 0 / 0.5), rgb(0 0 0 / 0.5))", "color(srgb 0 0 0 / 0.5)"),
            ("color-mix(in srgb, rgb(0 0 0 / 0.3), rgb(0 0 0 / 0.3))", "color(srgb 0 0 0 / 0.3)"),
            ("color-mix(in srgb, hsla(120, 100%, 25%, 0.3), hsla(120, 100%, 25%, 0.3))", "color(srgb 0 0.5 0 / 0.3)"),
            ("color-mix(in srgb, rgb(79.4, 0, 0), rgb(79.4, 0, 0))", "color(srgb 0.311373 0 0)"),
            ("color-mix(in srgb, #4f4f4fbe, #4f4f4fbe)", "color(srgb 0.309804 0.309804 0.309804 / 0.745098)"),
        ];
        for (text, computed) in cases {
            let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
            assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
        }
    }

    #[test]
    fn specified_and_computed() {
        let device = Device::default();
        let cx = cx(&device);
        let cases: &[(&str, &str, &str)] = &[
            ("red", "red", "rgb(255, 0, 0)"),
            ("RED", "red", "rgb(255, 0, 0)"),
            ("transparent", "transparent", "rgba(0, 0, 0, 0)"),
            ("#234", "rgb(34, 51, 68)", "rgb(34, 51, 68)"),
            ("rgba(2, 3, 4, 50%)", "rgba(2, 3, 4, 0.5)", "rgba(2, 3, 4, 0.5)"),
            ("#1d1d1f14", "rgba(29, 29, 31, 0.08)", "rgba(29, 29, 31, 0.08)"),
            ("#00000080", "rgba(0, 0, 0, 0.5)", "rgba(0, 0, 0, 0.5)"),
            ("#0000001f", "rgba(0, 0, 0, 0.12)", "rgba(0, 0, 0, 0.12)"),
            ("#00000001", "rgba(0, 0, 0, 0.004)", "rgba(0, 0, 0, 0.004)"),
            ("rgba(1, 2, 3, 0.123)", "rgba(1, 2, 3, 0.12)", "rgba(1, 2, 3, 0.12)"),
            ("rgba(79, 79, 79, 0.74409)", "rgba(79, 79, 79, 0.745)", "rgba(79, 79, 79, 0.745)"),
            ("hsl(0 0% 31% / 0.74409)", "rgba(79, 79, 79, 0.745)", "rgba(79, 79, 79, 0.745)"),
            ("rgba(0, 0, 0, 0.002)", "rgba(0, 0, 0, 0.004)", "rgba(0, 0, 0, 0.004)"),
            ("rgba(0, 0, 0, 0.998)", "rgba(0, 0, 0, 0.996)", "rgba(0, 0, 0, 0.996)"),
            ("rgba(0, 0, 0, 0.0001)", "rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"),
            ("color(srgb 0.3 0.3 0.3 / 0.74409)", "color(srgb 0.3 0.3 0.3 / 0.74409)", "color(srgb 0.3 0.3 0.3 / 0.74409)"),
            ("hsl(120, 100%, 50%)", "rgb(0, 255, 0)", "rgb(0, 255, 0)"),
            ("rgb(-2, 3, 4)", "rgb(0, 3, 4)", "rgb(0, 3, 4)"),
            ("rgb(20, 10, 0, -10)", "rgba(20, 10, 0, 0)", "rgba(20, 10, 0, 0)"),
            ("rgb(2.5, 3.4, 4.6)", "rgb(3, 3, 5)", "rgb(3, 3, 5)"),
            ("currentcolor", "currentcolor", "currentcolor"),
            ("light-dark(black, white)", "light-dark(black, white)", "rgb(0, 0, 0)"),
            ("lab(10 20 30)", "lab(10 20 30)", "lab(10 20 30)"),
            ("lch(10 20 30deg)", "lch(10 20 30)", "lch(10 20 30)"),
            ("color(srgb 1.00000 0.500000 0.20)", "color(srgb 1 0.5 0.2)", "color(srgb 1 0.5 0.2)"),
            (
                "color(srgb calc(0.5 + 1) calc(0.5 - 1) calc(0.5) / calc(-0.5 + 1))",
                "color(srgb calc(1.5) calc(-0.5) calc(0.5) / calc(0.5))",
                "color(srgb 1.5 -0.5 0.5 / 0.5)",
            ),
            ("color(srgb 0 0 0 / none)", "color(srgb 0 0 0 / none)", "color(srgb 0 0 0 / none)"),
            ("ActiveText", "activetext", "rgb(255, 0, 0)"),
        ];
        for (text, specified, computed) in cases {
            let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
            assert_eq!(c.css(), *specified, "{text}");
            assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
        }
    }

    #[test]
    fn computed_components_stay_finite() {
        let device = Device::default();
        let cx = cx(&device);
        for text in [
            "color-mix(in srgb-linear, color(srgb 1e38 0 0), red)",
            "color-mix(in oklch, color(srgb 1e38 -1e38 1e38), blue 10%)",
            "color-mix(in lab, color(xyz 3e38 3e38 3e38), lab(50 1e30 -1e30))",
            "color(display-p3 calc(infinity) calc(-infinity) calc(NaN))",
            "lch(50 calc(infinity) calc(infinity))",
        ] {
            let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
            let ComputedColor::Absolute(a) = c.to_computed(&cx) else { panic!("{text}: not absolute") };
            for v in [a.c0, a.c1, a.c2, a.alpha] {
                assert!(v.is_finite(), "{text}: {a:?}");
            }
            for v in a.to_srgb() {
                assert!(v.is_finite(), "{text}: {:?}", a.to_srgb());
            }
        }
    }

    #[test]
    fn relative_colours() {
        let device = Device::default();
        let cx = cx(&device);
        let cases: &[(&str, &str, &str)] = &[
            ("rgba(from rebeccapurple r g b)", "rgb(from rebeccapurple r g b)", "color(srgb 0.4 0.2 0.6)"),
            (
                "rgb(from rebeccapurple 20% calc(g * .5 + g * .5) b / 50%)",
                "rgb(from rebeccapurple 20% calc((0.5 * g) + (0.5 * g)) b / 50%)",
                "color(srgb 0.2 0.2 0.6 / 0.5)",
            ),
            ("hsl(from rebeccapurple h s l)", "hsl(from rebeccapurple h s l)", "color(srgb 0.4 0.2 0.6)"),
            ("hsl(from rebeccapurple none s l)", "hsl(from rebeccapurple none s l)", "hsl(none 50% 40%)"),
            ("hsl(from rebeccapurple h s l / none)", "hsl(from rebeccapurple h s l / none)", "hsl(270 50% 40% / none)"),
            ("rgb(from rgb(none none none / none) r g b)", "rgb(from color(srgb none none none / none) r g b)", "color(srgb none none none / none)"),
            ("lch(from lch(0.7 45 30 / 40%) l c 25deg / alpha)", "lch(from lch(0.7 45 30 / 0.4) l c 25deg / alpha)", "lch(0.7 45 25 / 0.4)"),
            ("oklch(from oklch(0.7 0.45 30 / 40%) -2 -3 -400 / -500)", "oklch(from oklch(0.7 0.45 30 / 0.4) -2 -3 -400 / -500)", "oklch(0 0 320 / 0)"),
            (
                "color(from color(rec2020 0.25 0.5 0.75) srgb r g b)",
                "color(from color(rec2020 0.25 0.5 0.75) srgb r g b)",
                "color(srgb -0.328686 0.491201 0.761852)",
            ),
            ("hwb(from lab(100 104.3 -50.9) h w b)", "hwb(from lab(100 104.3 -50.9) h w b)", "color(srgb 1.5935 0.587759 1.40555)"),
        ];
        for (text, specified, computed) in cases {
            let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
            assert_eq!(c.css(), *specified, "{text}");
            assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
        }
        for text in ["rgb(from red calc(r / 0) calc(g * infinity) b)", "oklch(from red l calc(c * infinity) calc(h / 0) / calc(alpha * infinity))"] {
            let c = parse(text).unwrap_or_else(|| panic!("{text}"));
            let ComputedColor::Absolute(a) = c.to_computed(&cx) else { panic!("{text}: not absolute") };
            assert!([a.c0, a.c1, a.c2, a.alpha].iter().chain(a.to_srgb().iter()).all(|v| v.is_finite()), "{text}: {a:?}");
        }
        for (text, specified, computed) in [
            ("alpha(from red / 50%)", "alpha(from red / 50%)", "color(srgb 1 0 0 / 0.5)"),
            ("alpha(from rgba(255, 0, 0, 0.8) / calc(alpha + 0.1))", "alpha(from rgba(255, 0, 0, 0.8) / calc(0.1 + alpha))", "color(srgb 1 0 0 / 0.9)"),
            ("alpha(from color(display-p3 1 0 0) / 0.5)", "alpha(from color(display-p3 1 0 0) / 0.5)", "color(display-p3 1 0 0 / 0.5)"),
            ("alpha(from red / none)", "alpha(from red / none)", "color(srgb 1 0 0 / none)"),
            ("contrast-color(white)", "contrast-color(white)", "rgb(0, 0, 0)"),
            ("contrast-color(navy)", "contrast-color(navy)", "rgb(255, 255, 255)"),
            ("contrast-color(color(srgb -10 -10 -10))", "contrast-color(color(srgb -10 -10 -10))", "rgb(255, 255, 255)"),
        ] {
            let c = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(c.css(), specified, "{text}");
            assert_eq!(c.to_computed(&cx).css(), computed, "{text}");
        }
        for bad in [
            "alpha(red / 0.5)",
            "alpha(from red)",
            "alpha(from red / r)",
            "rgb(from red r g)",
            "rgb(from red r g b alpha)",
            "rgb(from red h s l)",
            "rgb(from red calc(x) g b)",
            "rgb(from r g b)",
            "hsl(from red h 10px l)",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        let current = parse("hsl(from currentcolor calc((h / 360) * 360deg) s l)").unwrap_or_else(|| panic!("parse"));
        let computed = current.to_computed(&cx);
        assert!(matches!(computed, ComputedColor::Relative(_)), "{computed:?}");
        let purple = AbsoluteColor::rgb_u32(0x663399);
        let mut out = String::new();
        computed.resolve(&purple).write(&mut out);
        assert_eq!(out, "color(srgb 0.4 0.2 0.6)");
    }

    #[test]
    fn mixes() {
        let device = Device::default();
        let cx = cx(&device);
        let cases: &[(&str, &str)] = &[
            ("color-mix(in lch, lch(10 20 30deg) 25%, lch(50 60 70deg) 75%)", "lch(40 50 60)"),
            ("color-mix(in lab, lab(10 20 30 / .4), lab(50 60 70 / .8) 25%)", "lab(26 36 46 / 0.5)"),
            ("color-mix(in hsl, hsl(50deg 50% 50%), hsl(330deg 50% 50%))", "color(srgb 0.75 0.333333 0.25)"),
            ("color-mix(in lch decreasing hue, red, transparent)", "lch(54.2905 106.837 40.8577 / 0.5)"),
            ("color-mix(in oklch, oklch(0.1 0.2 30deg), oklch(0.5 0.6 none))", "oklch(0.3 0.4 30)"),
        ];
        for (text, computed) in cases {
            let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
            assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
        }
    }
}
