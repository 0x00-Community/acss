pub mod named;
pub mod space;

use cssparser::{Parser, Token};

use super::calc::{Accept, Calc, Unit, is_math_function, parse_math_function};
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, Uses, invalid, write_number};
pub use space::Space;
use space::V3;

const MISSING_0: u8 = 1;
const MISSING_1: u8 = 2;
const MISSING_2: u8 = 4;
const MISSING_ALPHA: u8 = 8;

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
        let mut out = AbsoluteColor { space, c0: a as f32, c1: b as f32, c2: c as f32, alpha: self.alpha, missing: self.missing & MISSING_ALPHA };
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

    pub fn to_srgb(&self) -> [f32; 4] {
        let c = self.to_space(Space::Srgb);
        let (r, g, b) = c.values();
        [r as f32, g as f32, b as f32, self.alpha_value().clamp(0.0, 1.0)]
    }

    fn write(&self, dest: &mut String) {
        match self.space {
            Space::Legacy | Space::Hsl | Space::Hwb => {
                let c = if self.space == Space::Legacy { *self } else { self.to_space(Space::Legacy) };
                let (r, g, b) = c.values();
                let channel = |v: f64| (v * 255.0).clamp(0.0, 255.0).round() as u8;
                let alpha = self.alpha_value().clamp(0.0, 1.0);
                if alpha >= 1.0 {
                    dest.push_str(&format!("rgb({}, {}, {})", channel(r), channel(g), channel(b)));
                } else {
                    dest.push_str(&format!("rgba({}, {}, {}, ", channel(r), channel(g), channel(b)));
                    write_number(dest, alpha);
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
                    } else {
                        write_number(dest, v);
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
                    write_number(dest, self.alpha.max(0.0));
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

fn carried_missing(from: Space, to: Space, missing: u8) -> u8 {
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
                    Some(cx) => match c.compute(cx) {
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HueMethod {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mix<C> {
    pub space: Space,
    pub hue: HueMethod,
    pub explicit_space: bool,
    pub left: C,
    pub left_pct: Option<f32>,
    pub right: C,
    pub right_pct: Option<f32>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Color {
    CurrentColor,
    Named(&'static str, AbsoluteColor),
    System(&'static str),
    Function(Box<ColorFunction>),
    LightDark(Box<Color>, Box<Color>),
    Mix(Box<Mix<Color>>),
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
        "color-mix" => return input.parse_nested_block(parse_mix),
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
            return invalid();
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
    let c = [c0, c1, c2];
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

fn parse_mix(input: &mut Parser) -> PResult<Color> {
    let mut space = Space::Oklab;
    let mut hue = HueMethod::Shorter;
    let mut explicit_space = false;
    if input.try_parse(|i| i.expect_ident_matching("in")).is_ok() {
        let ident = input.expect_ident()?.clone();
        space = Space::from_interpolation(&ident).ok_or_else(|| cssparser::ParseError::custom(()))?;
        explicit_space = true;
        if space.hue_index().is_some()
            && let Ok(m) = input.try_parse(|i| -> PResult<HueMethod> {
                let ident = i.expect_ident()?.clone();
                let m = match ident.to_ascii_lowercase().as_str() {
                    "shorter" => HueMethod::Shorter,
                    "longer" => HueMethod::Longer,
                    "increasing" => HueMethod::Increasing,
                    "decreasing" => HueMethod::Decreasing,
                    _ => return invalid(),
                };
                i.expect_ident_matching("hue")?;
                Ok(m)
            })
        {
            hue = m;
        }
        input.expect_comma()?;
    }
    let item = |i: &mut Parser| -> PResult<(Color, Option<f32>)> {
        let pct = |i: &mut Parser| -> PResult<f32> {
            let token = i.next()?.clone();
            match token {
                Token::Percentage { unit_value, .. } if (0.0..=1.0).contains(&unit_value) => Ok(unit_value * 100.0),
                Token::Function(ref name) if is_math_function(name) => {
                    let name = name.to_string();
                    let c = parse_math_function(i, &name, Accept::Percentage)?;
                    match c.numeric() {
                        Some(l) if (0.0..=100.0).contains(&l.value) => Ok(l.value),
                        _ => invalid(),
                    }
                }
                _ => invalid(),
            }
        };
        let p = i.try_parse(pct).ok();
        let c = Color::parse(i)?;
        let p = match p {
            Some(p) => Some(p),
            None => i.try_parse(pct).ok(),
        };
        Ok((c, p))
    };
    let (left, left_pct) = item(input)?;
    input.expect_comma()?;
    let (right, right_pct) = item(input)?;
    if let (Some(a), Some(b)) = (left_pct, right_pct)
        && a + b == 0.0
    {
        return invalid();
    }
    Ok(Color::Mix(Box::new(Mix { space, hue, explicit_space, left, left_pct, right, right_pct })))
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
        let (a, b, c) = (finite(a), finite(b), finite(c));
        let (space, a, b, c) = match self.syntax {
            Syntax::Hex | Syntax::Rgb => (Space::Legacy, a / 255.0, b / 255.0, c / 255.0),
            Syntax::Hsl => (Space::Hsl, a, b, c),
            Syntax::Hwb => (Space::Hwb, a, b, c),
            Syntax::Lab => (Space::Lab, a.clamp(0.0, 100.0), b, c),
            Syntax::Lch => (Space::Lch, a.clamp(0.0, 100.0), b.max(0.0), c.rem_euclid(360.0)),
            Syntax::Oklab => (Space::Oklab, a.clamp(0.0, 1.0), b, c),
            Syntax::Oklch => (Space::Oklch, a.clamp(0.0, 1.0), b.max(0.0), c.rem_euclid(360.0)),
            Syntax::Predefined(s) => (s, a, b, c),
        };
        let color = AbsoluteColor { space, c0: a, c1: b, c2: c, alpha: finite(alpha), missing };
        Some(match space {
            Space::Hsl | Space::Hwb => {
                let mut legacy = color.to_space(Space::Legacy);
                legacy.missing &= MISSING_ALPHA;
                if missing & MISSING_ALPHA != 0 {
                    legacy.missing |= MISSING_ALPHA;
                }
                legacy
            }
            _ => color,
        })
    }

    fn uses_calc(&self) -> bool {
        self.c.iter().chain(self.alpha.iter()).any(|c| !c.is_number_literal() && !matches!(c, Component::None))
    }

    fn write_specified(&self, dest: &mut String) {
        let legacy_out = matches!(self.syntax, Syntax::Hex | Syntax::Rgb | Syntax::Hsl | Syntax::Hwb);
        if legacy_out && let Some(abs) = self.absolute(None) {
            let mut abs = abs;
            abs.missing &= !MISSING_ALPHA;
            if self.alpha.as_ref().is_some_and(|a| matches!(a, Component::None)) {
                abs.alpha = 0.0;
            }
            abs.write(dest);
            return;
        }
        if !self.uses_calc()
            && let Some(abs) = self.absolute(None)
        {
            abs.write(dest);
            return;
        }
        let kinds = kinds(self.syntax);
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
        for (i, (c, k)) in self.c.iter().zip(kinds.iter()).enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            write_component(c, *k, dest);
        }
        if let Some(a) = &self.alpha {
            let literal_one = matches!(a, Component::Number(v) if *v >= 1.0);
            if !literal_one {
                dest.push_str(" / ");
                write_component(a, ALPHA, dest);
            }
        }
        dest.push(')');
    }
}

fn write_component(c: &Component, kind: Kind, dest: &mut String) {
    match c {
        Component::None => dest.push_str("none"),
        Component::Number(v) => write_number(dest, *v),
        Component::Calc(calc) => match calc.numeric() {
            Some(leaf) => {
                let v = match leaf.unit {
                    Unit::Number => leaf.value * kind.number_scale,
                    Unit::Percent => leaf.value / 100.0 * kind.percent.unwrap_or(0.0),
                    u => leaf.value * angle_factor(u),
                };
                dest.push_str("calc(");
                write_number(dest, v);
                dest.push(')');
            }
            None => calc.to_css(dest),
        },
    }
}

fn write_mix<C>(mix: &Mix<C>, dest: &mut String, write: impl Fn(&C, &mut String)) {
    dest.push_str("color-mix(");
    if mix.explicit_space || mix.space != Space::Oklab {
        dest.push_str("in ");
        dest.push_str(mix.space.name());
        if mix.hue != HueMethod::Shorter {
            dest.push_str(match mix.hue {
                HueMethod::Longer => " longer hue",
                HueMethod::Increasing => " increasing hue",
                HueMethod::Decreasing => " decreasing hue",
                HueMethod::Shorter => "",
            });
        }
        dest.push_str(", ");
    }
    let pct = |dest: &mut String, p: f32| {
        dest.push(' ');
        write_number(dest, p);
        dest.push('%');
    };
    write(&mix.left, dest);
    let (lp, rp) = (mix.left_pct, mix.right_pct);
    let omit_left = matches!((lp, rp), (Some(l), None) if l == 50.0) || matches!((lp, rp), (Some(l), Some(r)) if l == 50.0 && r == 50.0);
    if let Some(l) = lp
        && !omit_left
    {
        pct(dest, l);
    }
    dest.push_str(", ");
    write(&mix.right, dest);
    if let Some(r) = rp {
        let implied = lp.map(|l| 100.0 - l);
        if implied != Some(r) && !(omit_left && r == 50.0) {
            pct(dest, r);
        }
    }
    dest.push(')');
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
            Color::Mix(m) => write_mix(m, dest, |c, d| c.to_css(d)),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedColor {
    Absolute(AbsoluteColor),
    CurrentColor,
    Mix(Box<Mix<ComputedColor>>),
}

impl ComputedColor {
    pub const TRANSPARENT: ComputedColor = ComputedColor::Absolute(AbsoluteColor::TRANSPARENT);

    pub fn resolve(&self, current: &AbsoluteColor) -> AbsoluteColor {
        match self {
            ComputedColor::Absolute(c) => *c,
            ComputedColor::CurrentColor => *current,
            ComputedColor::Mix(m) => mix(m.space, m.hue, &m.left.resolve(current), m.left_pct, &m.right.resolve(current), m.right_pct),
        }
    }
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
            Color::Mix(m) => {
                let left = m.left.to_computed(cx);
                let right = m.right.to_computed(cx);
                match (&left, &right) {
                    (ComputedColor::Absolute(a), ComputedColor::Absolute(b)) => ComputedColor::Absolute(mix(m.space, m.hue, a, m.left_pct, b, m.right_pct)),
                    _ => ComputedColor::Mix(Box::new(Mix {
                        space: m.space,
                        hue: m.hue,
                        explicit_space: m.explicit_space,
                        left,
                        left_pct: m.left_pct,
                        right,
                        right_pct: m.right_pct,
                    })),
                }
            }
        }
    }
}

impl ToCss for ComputedColor {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedColor::Absolute(c) => c.write(dest),
            ComputedColor::CurrentColor => dest.push_str("currentcolor"),
            ComputedColor::Mix(m) => write_mix(m, dest, |c, d| c.to_css(d)),
        }
    }
}

impl ToResolved for ComputedColor {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        self.resolve(cx.color).write(dest);
    }
}

fn interpolate_hue(a: f32, b: f32, t: f32, method: HueMethod) -> f32 {
    let (mut a, mut b) = (a.rem_euclid(360.0), b.rem_euclid(360.0));
    match method {
        HueMethod::Shorter => {
            if b - a > 180.0 {
                a += 360.0;
            } else if b - a < -180.0 {
                b += 360.0;
            }
        }
        HueMethod::Longer => {
            if 0.0 < b - a && b - a < 180.0 {
                a += 360.0;
            } else if -180.0 < b - a && b - a <= 0.0 {
                b += 360.0;
            }
        }
        HueMethod::Increasing => {
            if b < a {
                b += 360.0;
            }
        }
        HueMethod::Decreasing => {
            if a < b {
                a += 360.0;
            }
        }
    }
    (a + (b - a) * t).rem_euclid(360.0)
}

pub fn mix(space: Space, hue_method: HueMethod, a: &AbsoluteColor, pa: Option<f32>, b: &AbsoluteColor, pb: Option<f32>) -> AbsoluteColor {
    let (p1, p2) = match (pa, pb) {
        (None, None) => (50.0, 50.0),
        (Some(p), None) => (p, 100.0 - p),
        (None, Some(p)) => (100.0 - p, p),
        (Some(x), Some(y)) => (x, y),
    };
    let sum = p1 + p2;
    let (t, multiplier) = if sum <= 0.0 { (0.5, 0.0) } else { (p2 / sum, (sum / 100.0).min(1.0)) };
    let space = if space == Space::Legacy { Space::Srgb } else { space };
    let ca = a.to_space(space);
    let cb = b.to_space(space);
    let hue = space.hue_index();
    let pick = |x: f32, y: f32, mx: bool, my: bool| -> Option<(f32, f32)> {
        match (mx, my) {
            (true, true) => None,
            (true, false) => Some((y, y)),
            (false, true) => Some((x, x)),
            (false, false) => Some((x, y)),
        }
    };
    let (alpha_a, alpha_b, alpha_missing) = match pick(ca.alpha, cb.alpha, ca.missing & MISSING_ALPHA != 0, cb.missing & MISSING_ALPHA != 0) {
        Some((x, y)) => (x, y, false),
        None => (1.0, 1.0, true),
    };
    let alpha = alpha_a + (alpha_b - alpha_a) * t;
    let mut out = AbsoluteColor { space, c0: 0.0, c1: 0.0, c2: 0.0, alpha, missing: if alpha_missing { MISSING_ALPHA } else { 0 } };
    let comps = [(ca.c0, cb.c0, MISSING_0, 0u8), (ca.c1, cb.c1, MISSING_1, 1), (ca.c2, cb.c2, MISSING_2, 2)];
    let mut results = [0.0f32; 3];
    for ((x, y, bit, idx), slot) in comps.into_iter().zip(results.iter_mut()) {
        let Some((x, y)) = pick(x, y, ca.missing & bit != 0, cb.missing & bit != 0) else {
            out.missing |= bit;
            continue;
        };
        *slot = if hue == Some(idx) {
            interpolate_hue(x, y, t, hue_method)
        } else {
            let (xa, ya) = (x * alpha_a, y * alpha_b);
            let v = xa + (ya - xa) * t;
            if alpha != 0.0 { v / alpha } else { v }
        };
    }
    let [r0, r1, r2] = results;
    out.c0 = r0;
    out.c1 = r1;
    out.c2 = r2;
    out.alpha = (alpha * multiplier).clamp(0.0, 1.0);
    match space {
        Space::Hsl | Space::Hwb => {
            let mut srgb = out.to_space(Space::Srgb);
            srgb.missing &= MISSING_ALPHA;
            srgb
        }
        _ => out,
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
            line_height: 19.2,
            parent_line_height: 19.2,
            root_line_height: 19.2,
            for_font_size: false,
            for_line_height: false,
            dark: false,
            uses: Default::default(),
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
