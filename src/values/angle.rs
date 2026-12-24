use cssparser::{Parser, Token};

use super::calc::{Accept, Base, Calc, Leaf, Node, Unit, is_math_function, parse_math_function, write_math};
use super::{Context, PResult, ToCss, finite, invalid, write_number};

#[derive(Clone, PartialEq, Debug)]
pub enum AnglePercentage {
    Angle(f32, Unit),
    Percent(f32),
    Calc(Box<Calc>),
}

impl AnglePercentage {
    pub fn parse_with(input: &mut Parser, percent: bool, zero: bool) -> PResult<Self> {
        let token = input.next()?.clone();
        match token {
            Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
                Some(u) if u.base() == Some(Base::Angle) => Ok(AnglePercentage::Angle(value, u)),
                _ => invalid(),
            },
            Token::Percentage { unit_value, .. } if percent => Ok(AnglePercentage::Percent(unit_value * 100.0)),
            Token::Number { value: 0.0, .. } if zero => Ok(AnglePercentage::Angle(0.0, Unit::Deg)),
            Token::Number { value, .. } if super::Leniency::current() == super::Leniency::SvgNumbers => Ok(AnglePercentage::Angle(value, Unit::Deg)),
            Token::Function(ref name) if is_math_function(name) => {
                let name = name.to_string();
                let accept = if percent { Accept::AnglePercentage } else { Accept::Angle };
                Ok(AnglePercentage::Calc(Box::new(parse_math_function(input, &name, accept)?)))
            }
            _ => invalid(),
        }
    }

    pub fn compute(&self, cx: &Context) -> ComputedAngle {
        match self {
            AnglePercentage::Angle(v, u) => ComputedAngle::Deg(finite_degrees(Leaf { value: *v, unit: *u }.degrees_f64())),
            AnglePercentage::Percent(p) => ComputedAngle::Percent(finite(*p)),
            AnglePercentage::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) if l.unit == Unit::Percent => ComputedAngle::Percent(finite(l.value)),
                Node::Leaf(l) => ComputedAngle::Deg(finite_degrees(l.degrees_f64())),
                other => ComputedAngle::Tree(Box::new(other)),
            },
        }
    }
}

impl ToCss for AnglePercentage {
    fn to_css(&self, dest: &mut String) {
        match self {
            AnglePercentage::Angle(v, u) => {
                write_number(dest, *v);
                dest.push_str(u.name());
            }
            AnglePercentage::Percent(p) => {
                write_number(dest, *p);
                dest.push('%');
            }
            AnglePercentage::Calc(c) => c.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedAngle {
    Deg(f64),
    Percent(f32),
    Tree(Box<Node>),
}

impl ToCss for ComputedAngle {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedAngle::Deg(v) => {
                write_number(dest, *v as f32);
                dest.push_str("deg");
            }
            ComputedAngle::Percent(p) => {
                write_number(dest, *p);
                dest.push('%');
            }
            ComputedAngle::Tree(node) => write_math(node, dest),
        }
    }
}

pub fn finite_degrees(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) }
}
