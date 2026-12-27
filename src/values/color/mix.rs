use cssparser::{Parser, Token};

use super::{AbsoluteColor, Color, ComputedColor, MISSING_0, MISSING_1, MISSING_2, MISSING_ALPHA, Space};
use crate::values::calc::{Accept, Calc, Node, is_math_function, parse_math_function};
use crate::values::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, write_decimal};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HueMethod {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

pub fn parse_interpolation(input: &mut Parser) -> PResult<(Space, HueMethod)> {
    input.expect_ident_matching("in")?;
    let ident = input.expect_ident()?.clone();
    let space = Space::from_interpolation(&ident).ok_or_else(|| cssparser::ParseError::<()>::custom(()))?;
    let hue = input.try_parse(|i| -> PResult<HueMethod> {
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
    });
    match hue {
        Ok(_) if space.hue_index().is_none() => invalid(),
        Ok(m) => Ok((space, m)),
        Err(_) => Ok((space, HueMethod::Shorter)),
    }
}

pub fn write_interpolation(dest: &mut String, space: Space, hue: HueMethod) {
    dest.push_str("in ");
    dest.push_str(space.name());
    dest.push_str(match hue {
        HueMethod::Shorter => "",
        HueMethod::Longer => " longer hue",
        HueMethod::Increasing => " increasing hue",
        HueMethod::Decreasing => " decreasing hue",
    });
}

#[derive(Clone, PartialEq, Debug)]
pub enum Pct {
    Value(f32),
    Calc(Box<Calc>),
}

impl Pct {
    pub(crate) fn parse(input: &mut Parser) -> PResult<Pct> {
        let token = input.next()?.clone();
        match token {
            Token::Percentage { unit_value, .. } if (0.0..=1.0).contains(&unit_value) => Ok(Pct::Value(unit_value * 100.0)),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                Ok(Pct::Calc(Box::new(parse_math_function(input, &name, Accept::Percentage)?)))
            }
            _ => invalid(),
        }
    }

    pub(crate) fn compute(&self, cx: &Context) -> f32 {
        match self {
            Pct::Value(v) => *v,
            Pct::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) => finite(l.value).clamp(0.0, 100.0),
                _ => 0.0,
            },
        }
    }
}

pub trait Percent {
    fn literal(&self) -> Option<f32>;
    fn write(&self, dest: &mut String);
}

impl Percent for Pct {
    fn literal(&self) -> Option<f32> {
        match self {
            Pct::Value(v) => Some(*v),
            Pct::Calc(_) => None,
        }
    }

    fn write(&self, dest: &mut String) {
        match self {
            Pct::Value(v) => {
                write_decimal(dest, *v);
                dest.push('%');
            }
            Pct::Calc(c) => c.to_css(dest),
        }
    }
}

impl Percent for f32 {
    fn literal(&self) -> Option<f32> {
        Some(*self)
    }

    fn write(&self, dest: &mut String) {
        write_decimal(dest, *self);
        dest.push('%');
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mix<C, P> {
    pub space: Space,
    pub hue: HueMethod,
    pub items: Vec<(C, Option<P>)>,
}

impl Mix<Color, Pct> {
    pub fn parse(input: &mut Parser) -> PResult<Self> {
        Mix::parse_with(input, Color::parse)
    }
}

impl<C> Mix<C, Pct> {
    pub fn parse_with(input: &mut Parser, item: fn(&mut Parser) -> PResult<C>) -> PResult<Self> {
        let mut space = Space::Oklab;
        let mut hue = HueMethod::Shorter;
        if let Ok((s, h)) = input.try_parse(parse_interpolation) {
            space = s;
            hue = h;
            input.expect_comma()?;
        }
        let mut items = Vec::new();
        loop {
            let before = input.try_parse(Pct::parse).ok();
            let color = item(input)?;
            let pct = match before {
                Some(p) => Some(p),
                None => input.try_parse(Pct::parse).ok(),
            };
            items.push((color, pct));
            if input.is_exhausted() {
                break;
            }
            input.expect_comma()?;
        }
        Ok(Mix { space, hue, items })
    }
}

impl Mix<Color, Pct> {
    pub fn compute(&self, cx: &Context) -> ComputedColor {
        let items: Vec<(ComputedColor, Option<f32>)> = self.items.iter().map(|(c, p)| (c.to_computed(cx), p.as_ref().map(|p| p.compute(cx)))).collect();
        let absolute: Option<Vec<(AbsoluteColor, Option<f32>)>> = items
            .iter()
            .map(|(c, p)| match c {
                ComputedColor::Absolute(a) => Some((*a, *p)),
                _ => None,
            })
            .collect();
        match absolute {
            Some(list) => ComputedColor::Absolute(mix(self.space, self.hue, &list)),
            None => ComputedColor::Mix(Box::new(Mix { space: self.space, hue: self.hue, items })),
        }
    }
}

impl Mix<ComputedColor, f32> {
    pub fn resolve(&self, current: &AbsoluteColor) -> AbsoluteColor {
        let list: Vec<(AbsoluteColor, Option<f32>)> = self.items.iter().map(|(c, p)| (c.resolve(current), *p)).collect();
        mix(self.space, self.hue, &list)
    }
}

impl<C: ToCss, P: Percent> Mix<C, P> {
    pub fn to_css(&self, dest: &mut String) {
        self.write_as("color-mix", dest);
    }

    pub fn write_as(&self, function: &str, dest: &mut String) {
        dest.push_str(function);
        dest.push('(');
        if self.space != Space::Oklab || self.hue != HueMethod::Shorter {
            write_interpolation(dest, self.space, self.hue);
            dest.push_str(", ");
        }
        let n = self.items.len();
        let literal: Option<Vec<Option<f32>>> = self
            .items
            .iter()
            .map(|(_, p)| match p {
                Some(p) => p.literal().map(Some),
                None => Some(None),
            })
            .collect();
        let has_calc = literal.is_none();
        let filled: Option<Vec<f32>> = literal.and_then(|lits| {
            if lits.iter().all(Option::is_none) {
                return None;
            }
            let given: f32 = lits.iter().flatten().sum();
            let missing = lits.iter().filter(|p| p.is_none()).count();
            let share = if missing > 0 { ((100.0 - given) / missing as f32).max(0.0) } else { 0.0 };
            let values: Vec<f32> = lits.iter().map(|p| p.unwrap_or(share)).collect();
            let equal = 100.0 / n as f32;
            if values.iter().all(|v| (v - equal).abs() < 1e-4) { None } else { Some(values) }
        });
        for (i, (color, pct)) in self.items.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            color.to_css(dest);
            match (&filled, pct) {
                (Some(values), _) => {
                    if let Some(v) = values.get(i) {
                        dest.push(' ');
                        write_decimal(dest, *v);
                        dest.push('%');
                    }
                }
                (None, Some(p)) if has_calc => {
                    dest.push(' ');
                    p.write(dest);
                }
                _ => {}
            }
        }
        dest.push(')');
    }
}

fn normalize(pcts: &[Option<f32>]) -> (Vec<f32>, f32) {
    let given: f32 = pcts.iter().flatten().sum();
    let missing = pcts.iter().filter(|p| p.is_none()).count();
    let share = if missing > 0 { ((100.0 - given) / missing as f32).max(0.0) } else { 0.0 };
    let mut values: Vec<f32> = pcts.iter().map(|p| p.unwrap_or(share)).collect();
    let sum: f32 = values.iter().sum();
    if sum <= 0.0 {
        let n = values.len().max(1) as f32;
        return (values.iter().map(|_| 100.0 / n).collect(), 0.0);
    }
    let multiplier = (sum / 100.0).min(1.0);
    for v in &mut values {
        *v = *v / sum * 100.0;
    }
    (values, multiplier)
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

fn pick(x: f32, y: f32, mx: bool, my: bool) -> Option<(f32, f32)> {
    match (mx, my) {
        (true, true) => None,
        (true, false) => Some((y, y)),
        (false, true) => Some((x, x)),
        (false, false) => Some((x, y)),
    }
}

fn mix_two(a: &AbsoluteColor, b: &AbsoluteColor, t: f32, hue_method: HueMethod) -> AbsoluteColor {
    let space = a.space;
    let hue = space.hue_index();
    let (alpha_a, alpha_b, alpha_missing) = match pick(a.alpha, b.alpha, a.missing & MISSING_ALPHA != 0, b.missing & MISSING_ALPHA != 0) {
        Some((x, y)) => (x, y, false),
        None => (1.0, 1.0, true),
    };
    let alpha = alpha_a + (alpha_b - alpha_a) * t;
    let mut out = AbsoluteColor { space, c0: 0.0, c1: 0.0, c2: 0.0, alpha, missing: if alpha_missing { MISSING_ALPHA } else { 0 } };
    let comps = [(a.c0, b.c0, MISSING_0, 0u8), (a.c1, b.c1, MISSING_1, 1), (a.c2, b.c2, MISSING_2, 2)];
    let mut results = [0.0f32; 3];
    for ((x, y, bit, idx), slot) in comps.into_iter().zip(results.iter_mut()) {
        let Some((x, y)) = pick(x, y, a.missing & bit != 0, b.missing & bit != 0) else {
            out.missing |= bit;
            continue;
        };
        *slot = if hue == Some(idx) {
            interpolate_hue(x, y, t, hue_method)
        } else {
            let (alpha_a, alpha_b, t) = (f64::from(alpha_a), f64::from(alpha_b), f64::from(t));
            let mixed_alpha = alpha_a + (alpha_b - alpha_a) * t;
            let (xa, ya) = (f64::from(x) * alpha_a, f64::from(y) * alpha_b);
            let v = xa + (ya - xa) * t;
            (if mixed_alpha != 0.0 { v / mixed_alpha } else { v }) as f32
        };
    }
    let [r0, r1, r2] = results;
    out.c0 = finite(r0);
    out.c1 = finite(r1);
    out.c2 = finite(r2);
    out.alpha = finite(out.alpha);
    out
}

pub fn mix(space: Space, hue_method: HueMethod, items: &[(AbsoluteColor, Option<f32>)]) -> AbsoluteColor {
    let space = if space == Space::Legacy { Space::Srgb } else { space };
    let pcts: Vec<Option<f32>> = items.iter().map(|(_, p)| *p).collect();
    let (weights, multiplier) = normalize(&pcts);
    let mut acc: Option<(AbsoluteColor, f32)> = None;
    for ((color, _), w) in items.iter().zip(weights) {
        let c = color.to_space(space);
        acc = Some(match acc {
            None => (c, w),
            Some((sofar, total)) => {
                let t = if total + w > 0.0 { w / (total + w) } else { 0.5 };
                (mix_two(&sofar, &c, t, hue_method), total + w)
            }
        });
    }
    let Some((mut out, _)) = acc else { return AbsoluteColor::TRANSPARENT };
    out.alpha = (out.alpha * multiplier).clamp(0.0, 1.0);
    match space {
        Space::Hsl | Space::Hwb if out.missing & (MISSING_0 | MISSING_1 | MISSING_2 | MISSING_ALPHA) == 0 => out.to_space(Space::Srgb),
        _ => out,
    }
}

fn legacy(color: &AbsoluteColor) -> bool {
    matches!(color.space, Space::Legacy | Space::Hsl | Space::Hwb)
}

fn settle(mut out: AbsoluteColor, legacy: bool) -> AbsoluteColor {
    out.alpha = finite(out.alpha).clamp(0.0, 1.0);
    if out.alpha == 0.0 {
        out.c0 = 0.0;
        out.c1 = 0.0;
        out.c2 = 0.0;
    }
    if !legacy {
        if out.space == Space::Oklab {
            out.c0 = out.c0.clamp(0.0, 1.0);
        }
        return out;
    }
    let mut out = out.to_space(Space::Legacy);
    out.c0 = out.c0.clamp(0.0, 1.0);
    out.c1 = out.c1.clamp(0.0, 1.0);
    out.c2 = out.c2.clamp(0.0, 1.0);
    out
}

pub fn interpolate(a: &AbsoluteColor, b: &AbsoluteColor, t: f32) -> AbsoluteColor {
    between(a, b, t, true)
}

pub fn interpolate_straight(a: &AbsoluteColor, b: &AbsoluteColor, t: f32) -> AbsoluteColor {
    between(a, b, t, false)
}

fn between(a: &AbsoluteColor, b: &AbsoluteColor, t: f32, premultiplied: bool) -> AbsoluteColor {
    let legacy = legacy(a) && legacy(b);
    let space = if legacy { Space::Srgb } else { Space::Oklab };
    let (a, b) = (a.to_space(space), b.to_space(space));
    let t = f64::from(t);
    let (alpha_a, alpha_b, alpha_missing) = match pick(a.alpha, b.alpha, a.missing & MISSING_ALPHA != 0, b.missing & MISSING_ALPHA != 0) {
        Some((x, y)) => (f64::from(x), f64::from(y), false),
        None => (1.0, 1.0, true),
    };
    let alpha = (alpha_a + (alpha_b - alpha_a) * t).clamp(0.0, 1.0);
    let mut out = AbsoluteColor { space, c0: 0.0, c1: 0.0, c2: 0.0, alpha: alpha as f32, missing: if alpha_missing { MISSING_ALPHA } else { 0 } };
    let comps = [(a.c0, b.c0, MISSING_0), (a.c1, b.c1, MISSING_1), (a.c2, b.c2, MISSING_2)];
    let mut results = [0.0f32; 3];
    for ((x, y, bit), slot) in comps.into_iter().zip(results.iter_mut()) {
        let Some((x, y)) = pick(x, y, a.missing & bit != 0, b.missing & bit != 0) else {
            out.missing |= bit;
            continue;
        };
        let (x, y) = (f64::from(x), f64::from(y));
        if !premultiplied {
            *slot = finite((x + (y - x) * t) as f32);
            continue;
        }
        let (xa, ya) = (x * alpha_a, y * alpha_b);
        let v = xa + (ya - xa) * t;
        *slot = finite((if alpha != 0.0 { v / alpha } else { 0.0 }) as f32);
    }
    [out.c0, out.c1, out.c2] = results;
    settle(out, legacy)
}

pub fn add(a: &AbsoluteColor, b: &AbsoluteColor) -> AbsoluteColor {
    let legacy = legacy(a) && legacy(b);
    let space = if legacy { Space::Srgb } else { Space::Oklab };
    let (x, y) = (a.to_space(space), b.to_space(space));
    let alpha = finite(x.alpha + y.alpha).clamp(0.0, 1.0);
    let of = |a: f32, b: f32| if alpha > 0.0 { finite((a * x.alpha + b * y.alpha) / alpha) } else { 0.0 };
    let sum = AbsoluteColor { space, c0: of(x.c0, y.c0), c1: of(x.c1, y.c1), c2: of(x.c2, y.c2), alpha, missing: x.missing & y.missing };
    if legacy { sum.to_space(Space::Legacy) } else { sum }
}
