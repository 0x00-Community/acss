use cssparser::{Parser, Token};

use super::super::calc::{Accept, Calc, Unit, is_math_function, parse_math_function_with_channels};
use super::super::{Context, PResult, ToCss, finite, invalid, write_decimal};
use super::{ALPHA, AbsoluteColor, Color, ComputedColor, Kind, MISSING_0, MISSING_1, MISSING_2, MISSING_ALPHA, Space, Syntax, angle_factor, kinds};

const RGB: &[&str] = &["r", "g", "b", "alpha"];
const HSL: &[&str] = &["h", "s", "l", "alpha"];
const HWB: &[&str] = &["h", "w", "b", "alpha"];
const LAB: &[&str] = &["l", "a", "b", "alpha"];
const LCH: &[&str] = &["l", "c", "h", "alpha"];
const XYZ: &[&str] = &["x", "y", "z", "alpha"];
const ALPHA_ONLY: &[&str] = &["alpha"];

fn channels(syntax: Syntax) -> &'static [&'static str] {
    match syntax {
        Syntax::Hex | Syntax::Rgb => RGB,
        Syntax::Hsl => HSL,
        Syntax::Hwb => HWB,
        Syntax::Lab | Syntax::Oklab => LAB,
        Syntax::Lch | Syntax::Oklch => LCH,
        Syntax::Predefined(Space::XyzD50 | Space::XyzD65) => XYZ,
        Syntax::Predefined(_) => RGB,
    }
}

fn space_of(syntax: Syntax) -> Space {
    match syntax {
        Syntax::Hex | Syntax::Rgb => Space::Srgb,
        Syntax::Hsl => Space::Hsl,
        Syntax::Hwb => Space::Hwb,
        Syntax::Lab => Space::Lab,
        Syntax::Lch => Space::Lch,
        Syntax::Oklab => Space::Oklab,
        Syntax::Oklch => Space::Oklch,
        Syntax::Predefined(s) => s,
    }
}

fn channel_scale(syntax: Syntax) -> f32 {
    if matches!(syntax, Syntax::Hex | Syntax::Rgb) { 255.0 } else { 1.0 }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Part {
    None,
    Channel(&'static str),
    Number(f32),
    Dimension(f32, Unit),
    Calc(Box<Calc>),
}

impl Part {
    fn parse(input: &mut Parser, kind: Kind, names: &'static [&'static str]) -> PResult<Part> {
        let token = input.next()?.clone();
        match token {
            Token::Ident(ref i) if i.eq_ignore_ascii_case("none") => Ok(Part::None),
            Token::Ident(ref i) => {
                let lower = i.to_ascii_lowercase();
                match names.iter().find(|n| **n == lower) {
                    Some(name) => Ok(Part::Channel(name)),
                    None => invalid(),
                }
            }
            Token::Number { value, .. } => Ok(Part::Number(value)),
            Token::Percentage { unit_value, .. } if kind.percent.is_some() => Ok(Part::Dimension(unit_value * 100.0, Unit::Percent)),
            Token::Dimension { value, ref unit, .. } if kind.hue => match Unit::from_name(unit) {
                Some(u) if u.base() == Some(super::super::calc::Base::Angle) => Ok(Part::Dimension(value, u)),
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
                Ok(Part::Calc(Box::new(parse_math_function_with_channels(input, &name, accept, names)?)))
            }
            _ => invalid(),
        }
    }

    fn with_context(&self, cx: &Context) -> Part {
        match self {
            Part::Calc(c) => Part::Calc(Box::new(c.with_context(cx))),
            other => other.clone(),
        }
    }

    fn value(&self, kind: Kind, channel: &dyn Fn(&str) -> Option<f32>) -> Option<f32> {
        let leaf_value = |value: f32, unit: Unit| match unit {
            Unit::Number => value,
            Unit::Percent => value / 100.0 * kind.percent.unwrap_or(0.0),
            u => value * angle_factor(u),
        };
        match self {
            Part::None => None,
            Part::Channel(name) => channel(name),
            Part::Number(v) => Some(*v),
            Part::Dimension(v, u) => Some(leaf_value(*v, *u)),
            Part::Calc(c) => {
                let substituted = c.with_channels(&|name| channel(name).unwrap_or(0.0));
                Some(match substituted.numeric() {
                    Some(leaf) => leaf_value(leaf.value, leaf.unit),
                    None => f32::NAN,
                })
            }
        }
    }
}

impl ToCss for Part {
    fn to_css(&self, dest: &mut String) {
        match self {
            Part::None => dest.push_str("none"),
            Part::Channel(name) => dest.push_str(name),
            Part::Number(v) => write_decimal(dest, *v),
            Part::Dimension(v, u) => {
                write_decimal(dest, *v);
                dest.push_str(u.name());
            }
            Part::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct RelativeOf<O> {
    pub origin: O,
    pub syntax: Syntax,
    pub parts: [Part; 3],
    pub alpha: Option<Part>,
    pub alpha_only: bool,
}

pub type Relative = RelativeOf<Color>;
pub type ComputedRelative = RelativeOf<ComputedColor>;

pub(super) fn parse_relative(input: &mut Parser, syntax: Syntax) -> PResult<Relative> {
    let origin = <Color as super::super::Parse>::parse(input)?;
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
    let names = channels(syntax);
    let [k0, k1, k2] = kinds(syntax);
    let parts = [Part::parse(input, k0, names)?, Part::parse(input, k1, names)?, Part::parse(input, k2, names)?];
    let alpha = if input.try_parse(|i| i.expect_delim('/')).is_ok() { Some(Part::parse(input, ALPHA, names)?) } else { None };
    input.expect_exhausted()?;
    Ok(RelativeOf { origin, syntax, parts, alpha, alpha_only: false })
}

pub(super) fn parse_alpha(input: &mut Parser) -> PResult<Relative> {
    input.expect_ident_matching("from")?;
    let origin = <Color as super::super::Parse>::parse(input)?;
    input.expect_delim('/')?;
    let alpha = Part::parse(input, ALPHA, ALPHA_ONLY)?;
    input.expect_exhausted()?;
    Ok(RelativeOf { origin, syntax: Syntax::Rgb, parts: [Part::None, Part::None, Part::None], alpha: Some(alpha), alpha_only: true })
}

impl<O> RelativeOf<O> {
    pub fn map_origin<P>(&self, origin: P, cx: &Context) -> RelativeOf<P> {
        RelativeOf {
            origin,
            syntax: self.syntax,
            parts: [self.parts[0].with_context(cx), self.parts[1].with_context(cx), self.parts[2].with_context(cx)],
            alpha: self.alpha.as_ref().map(|a| a.with_context(cx)),
            alpha_only: self.alpha_only,
        }
    }

    fn apply_alpha(&self, origin: &AbsoluteColor) -> AbsoluteColor {
        let space = match origin.space {
            Space::Legacy | Space::Hsl | Space::Hwb => Space::Srgb,
            s => s,
        };
        let mut out = origin.to_space(space);
        let own = if origin.missing & MISSING_ALPHA != 0 { None } else { Some(origin.alpha) };
        match self.alpha.as_ref().and_then(|part| part.value(ALPHA, &|name| if name == "alpha" { own } else { None })) {
            Some(a) => {
                out.alpha = finite(a).clamp(0.0, 1.0);
                out.missing &= !MISSING_ALPHA;
            }
            None => {
                out.alpha = 0.0;
                out.missing |= MISSING_ALPHA;
            }
        }
        out
    }

    pub fn apply(&self, origin: &AbsoluteColor) -> AbsoluteColor {
        if self.alpha_only {
            return self.apply_alpha(origin);
        }
        let space = space_of(self.syntax);
        let base = origin.to_space(space);
        let scale = channel_scale(self.syntax);
        let names = channels(self.syntax);
        let channel = |name: &str| -> Option<f32> {
            let index = names.iter().position(|n| *n == name)?;
            let (value, bit) = match index {
                0 => (base.c0 * scale, MISSING_0),
                1 => (base.c1 * scale, MISSING_1),
                2 => (base.c2 * scale, MISSING_2),
                _ => (base.alpha, MISSING_ALPHA),
            };
            if base.missing & bit != 0 { None } else { Some(value) }
        };
        let kinds = kinds(self.syntax);
        let mut missing = 0;
        let mut values = [0.0f32; 3];
        for (i, (part, (kind, bit))) in self.parts.iter().zip(kinds.iter().zip([MISSING_0, MISSING_1, MISSING_2])).enumerate() {
            match part.value(*kind, &channel) {
                Some(v) => {
                    if let Some(slot) = values.get_mut(i) {
                        *slot = finite(v);
                    }
                }
                None => missing |= bit,
            }
        }
        let alpha = match &self.alpha {
            None => match channel("alpha") {
                Some(a) => a,
                None => {
                    missing |= MISSING_ALPHA;
                    0.0
                }
            },
            Some(part) => match part.value(ALPHA, &channel) {
                Some(a) => finite(a).clamp(0.0, 1.0),
                None => {
                    missing |= MISSING_ALPHA;
                    0.0
                }
            },
        };
        let hue = |h: f32| if h.is_finite() { h.rem_euclid(360.0) } else { 0.0 };
        let [a, b, c] = values;
        let (c0, c1, c2) = match self.syntax {
            Syntax::Hex | Syntax::Rgb => (a / 255.0, b / 255.0, c / 255.0),
            Syntax::Hsl => (hue(a), b.max(0.0), c),
            Syntax::Hwb => (hue(a), b, c),
            Syntax::Lab => (a.clamp(0.0, 100.0), b, c),
            Syntax::Lch => (a.clamp(0.0, 100.0), b.max(0.0), hue(c)),
            Syntax::Oklab => (a.clamp(0.0, 1.0), b, c),
            Syntax::Oklch => (a.clamp(0.0, 1.0), b.max(0.0), hue(c)),
            Syntax::Predefined(_) => (a, b, c),
        };
        let out = AbsoluteColor { space, c0, c1, c2, alpha: finite(alpha), missing };
        if matches!(space, Space::Hsl | Space::Hwb) && missing == 0 { out.to_space(Space::Srgb) } else { out }
    }
}

impl<O: ToCss> ToCss for RelativeOf<O> {
    fn to_css(&self, dest: &mut String) {
        if self.alpha_only {
            dest.push_str("alpha(from ");
            self.origin.to_css(dest);
            if let Some(alpha) = &self.alpha {
                dest.push_str(" / ");
                alpha.to_css(dest);
            }
            dest.push(')');
            return;
        }
        let name = match self.syntax {
            Syntax::Hex | Syntax::Rgb => "rgb",
            Syntax::Hsl => "hsl",
            Syntax::Hwb => "hwb",
            Syntax::Lab => "lab",
            Syntax::Lch => "lch",
            Syntax::Oklab => "oklab",
            Syntax::Oklch => "oklch",
            Syntax::Predefined(_) => "color",
        };
        dest.push_str(name);
        dest.push_str("(from ");
        self.origin.to_css(dest);
        if let Syntax::Predefined(space) = self.syntax {
            dest.push(' ');
            dest.push_str(space.name());
        }
        for part in &self.parts {
            dest.push(' ');
            part.to_css(dest);
        }
        if let Some(alpha) = &self.alpha {
            dest.push_str(" / ");
            alpha.to_css(dest);
        }
        dest.push(')');
    }
}
