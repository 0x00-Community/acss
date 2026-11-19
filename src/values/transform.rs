use cssparser::{Parser, Token};

use super::angle::{AnglePercentage, ComputedAngle};
use super::background::{ComputedPosition, PositionX, PositionY, parse_position};
use super::calc::{Accept, ComputedLp};
use super::length::{LengthPercentage, Range};
use super::number::NumberOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_number};
use crate::limits;
use crate::properties::background::join_position;

fn number(input: &mut Parser) -> PResult<NumberOrCalc> {
    NumberOrCalc::parse_with(input, Accept::Number)
}

fn factor(input: &mut Parser) -> PResult<NumberOrCalc> {
    NumberOrCalc::parse_with(input, Accept::NumberOrPercentage)
}

fn angle(input: &mut Parser) -> PResult<AnglePercentage> {
    AnglePercentage::parse_with(input, false, true)
}

fn length_percentage(input: &mut Parser) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, Range::All, true)
}

fn length(input: &mut Parser) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, Range::All, false)
}

fn px(l: &LengthPercentage, cx: &Context) -> f32 {
    l.compute(cx, Range::All).resolve(0.0)
}

fn is_zero_length(l: &LengthPercentage) -> bool {
    matches!(l, LengthPercentage::Length(v, _) if *v == 0.0)
}

fn write_px(dest: &mut String, v: f32) {
    write_number(dest, v);
    dest.push_str("px");
}

fn comma_separated<T: ToCss>(dest: &mut String, name: &str, items: &[&T]) {
    dest.push_str(name);
    dest.push('(');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            dest.push_str(", ");
        }
        item.to_css(dest);
    }
    dest.push(')');
}

struct Px(f32);

impl ToCss for Px {
    fn to_css(&self, dest: &mut String) {
        write_px(dest, self.0);
    }
}

struct Num(f32);

impl ToCss for Num {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Function {
    Matrix(Vec<NumberOrCalc>),
    Matrix3d(Vec<NumberOrCalc>),
    Translate(LengthPercentage, Option<LengthPercentage>),
    TranslateX(LengthPercentage),
    TranslateY(LengthPercentage),
    TranslateZ(LengthPercentage),
    Translate3d(LengthPercentage, LengthPercentage, LengthPercentage),
    Scale(NumberOrCalc, Option<NumberOrCalc>),
    ScaleX(NumberOrCalc),
    ScaleY(NumberOrCalc),
    ScaleZ(NumberOrCalc),
    Scale3d(NumberOrCalc, NumberOrCalc, NumberOrCalc),
    Rotate(AnglePercentage),
    RotateX(AnglePercentage),
    RotateY(AnglePercentage),
    RotateZ(AnglePercentage),
    Rotate3d(NumberOrCalc, NumberOrCalc, NumberOrCalc, AnglePercentage),
    Skew(AnglePercentage, Option<AnglePercentage>),
    SkewX(AnglePercentage),
    SkewY(AnglePercentage),
    Perspective(Option<LengthPercentage>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedFunction {
    Matrix(Vec<f32>),
    Matrix3d(Vec<f32>),
    Translate(ComputedLp, ComputedLp),
    TranslateX(ComputedLp),
    TranslateY(ComputedLp),
    TranslateZ(f32),
    Translate3d(ComputedLp, ComputedLp, f32),
    Scale(f32, f32),
    ScaleX(f32),
    ScaleY(f32),
    ScaleZ(f32),
    Scale3d(f32, f32, f32),
    Rotate(ComputedAngle),
    RotateX(ComputedAngle),
    RotateY(ComputedAngle),
    RotateZ(ComputedAngle),
    Rotate3d(f32, f32, f32, ComputedAngle),
    Skew(ComputedAngle, ComputedAngle),
    SkewX(ComputedAngle),
    SkewY(ComputedAngle),
    Perspective(Option<f32>),
    Mix(Box<MatrixMix>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct MatrixMix {
    pub from: Vec<ComputedFunction>,
    pub to: Vec<ComputedFunction>,
    pub how: Mixing,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mixing {
    Interpolate(f64),
    Accumulate,
}

fn numbers(input: &mut Parser, count: usize) -> PResult<Vec<NumberOrCalc>> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        if i > 0 {
            input.expect_comma()?;
        }
        out.push(number(input)?);
    }
    Ok(out)
}

fn unitless_px(input: &mut Parser) -> PResult<LengthPercentage> {
    match *input.next()? {
        Token::Number { value, .. } if value >= 0.0 => Ok(LengthPercentage::Length(value, crate::values::calc::Unit::Px)),
        _ => invalid(),
    }
}

fn function(name: &str, input: &mut Parser, webkit: bool) -> PResult<Function> {
    let second = |input: &mut Parser| input.try_parse(|i| i.expect_comma()).is_ok();
    let lower = name.to_ascii_lowercase();
    Ok(match lower.as_str() {
        "matrix" => Function::Matrix(numbers(input, 6)?),
        "matrix3d" => Function::Matrix3d(numbers(input, 16)?),
        "translate" => {
            let x = length_percentage(input)?;
            let y = if second(input) { Some(length_percentage(input)?) } else { None };
            Function::Translate(x, y)
        }
        "translatex" => Function::TranslateX(length_percentage(input)?),
        "translatey" => Function::TranslateY(length_percentage(input)?),
        "translatez" => Function::TranslateZ(length(input)?),
        "translate3d" => {
            let x = length_percentage(input)?;
            input.expect_comma()?;
            let y = length_percentage(input)?;
            input.expect_comma()?;
            Function::Translate3d(x, y, length(input)?)
        }
        "scale" => {
            let x = factor(input)?;
            let y = if second(input) { Some(factor(input)?) } else { None };
            Function::Scale(x, y)
        }
        "scalex" => Function::ScaleX(factor(input)?),
        "scaley" => Function::ScaleY(factor(input)?),
        "scalez" => Function::ScaleZ(factor(input)?),
        "scale3d" => {
            let x = factor(input)?;
            input.expect_comma()?;
            let y = factor(input)?;
            input.expect_comma()?;
            Function::Scale3d(x, y, factor(input)?)
        }
        "rotate" => Function::Rotate(angle(input)?),
        "rotatex" => Function::RotateX(angle(input)?),
        "rotatey" => Function::RotateY(angle(input)?),
        "rotatez" => Function::RotateZ(angle(input)?),
        "rotate3d" => {
            let x = number(input)?;
            input.expect_comma()?;
            let y = number(input)?;
            input.expect_comma()?;
            let z = number(input)?;
            input.expect_comma()?;
            Function::Rotate3d(x, y, z, angle(input)?)
        }
        "skew" => {
            let x = angle(input)?;
            let y = if second(input) { Some(angle(input)?) } else { None };
            Function::Skew(x, y)
        }
        "skewx" => Function::SkewX(angle(input)?),
        "skewy" => Function::SkewY(angle(input)?),
        "perspective" => {
            if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
                Function::Perspective(None)
            } else if let Some(px) = webkit.then(|| input.try_parse(unitless_px).ok()).flatten() {
                Function::Perspective(Some(px))
            } else {
                Function::Perspective(Some(LengthPercentage::parse_with(input, Range::NonNegative, false)?))
            }
        }
        _ => return invalid(),
    })
}

impl ToCss for Function {
    fn to_css(&self, dest: &mut String) {
        match self {
            Function::Matrix(n) => comma_separated(dest, "matrix", &n.iter().collect::<Vec<_>>()),
            Function::Matrix3d(n) => comma_separated(dest, "matrix3d", &n.iter().collect::<Vec<_>>()),
            Function::Translate(x, None) => comma_separated(dest, "translate", &[x]),
            Function::Translate(x, Some(y)) => comma_separated(dest, "translate", &[x, y]),
            Function::TranslateX(x) => comma_separated(dest, "translateX", &[x]),
            Function::TranslateY(y) => comma_separated(dest, "translateY", &[y]),
            Function::TranslateZ(z) => comma_separated(dest, "translateZ", &[z]),
            Function::Translate3d(x, y, z) => comma_separated(dest, "translate3d", &[x, y, z]),
            Function::Scale(x, None) => comma_separated(dest, "scale", &[x]),
            Function::Scale(x, Some(y)) => comma_separated(dest, "scale", &[x, y]),
            Function::ScaleX(x) => comma_separated(dest, "scaleX", &[x]),
            Function::ScaleY(y) => comma_separated(dest, "scaleY", &[y]),
            Function::ScaleZ(z) => comma_separated(dest, "scaleZ", &[z]),
            Function::Scale3d(x, y, z) => comma_separated(dest, "scale3d", &[x, y, z]),
            Function::Rotate(a) => comma_separated(dest, "rotate", &[a]),
            Function::RotateX(a) => comma_separated(dest, "rotateX", &[a]),
            Function::RotateY(a) => comma_separated(dest, "rotateY", &[a]),
            Function::RotateZ(a) => comma_separated(dest, "rotateZ", &[a]),
            Function::Rotate3d(x, y, z, a) => {
                dest.push_str("rotate3d(");
                for n in [x, y, z] {
                    n.to_css(dest);
                    dest.push_str(", ");
                }
                a.to_css(dest);
                dest.push(')');
            }
            Function::Skew(x, None) => comma_separated(dest, "skew", &[x]),
            Function::Skew(x, Some(y)) => comma_separated(dest, "skew", &[x, y]),
            Function::SkewX(a) => comma_separated(dest, "skewX", &[a]),
            Function::SkewY(a) => comma_separated(dest, "skewY", &[a]),
            Function::Perspective(None) => dest.push_str("perspective(none)"),
            Function::Perspective(Some(l)) => comma_separated(dest, "perspective", &[l]),
        }
    }
}

impl Function {
    fn compute(&self, cx: &Context) -> ComputedFunction {
        let n = |v: &NumberOrCalc| finite(v.compute(cx));
        let lp = |l: &LengthPercentage| l.compute(cx, Range::All);
        match self {
            Function::Matrix(v) => ComputedFunction::Matrix(v.iter().map(n).collect()),
            Function::Matrix3d(v) => ComputedFunction::Matrix3d(v.iter().map(n).collect()),
            Function::Translate(x, y) => ComputedFunction::Translate(lp(x), y.as_ref().map_or(ComputedLp::Px(0.0), lp)),
            Function::TranslateX(x) => ComputedFunction::TranslateX(lp(x)),
            Function::TranslateY(y) => ComputedFunction::TranslateY(lp(y)),
            Function::TranslateZ(z) => ComputedFunction::TranslateZ(px(z, cx)),
            Function::Translate3d(x, y, z) => ComputedFunction::Translate3d(lp(x), lp(y), px(z, cx)),
            Function::Scale(x, y) => {
                let x = n(x);
                ComputedFunction::Scale(x, y.as_ref().map_or(x, n))
            }
            Function::ScaleX(x) => ComputedFunction::ScaleX(n(x)),
            Function::ScaleY(y) => ComputedFunction::ScaleY(n(y)),
            Function::ScaleZ(z) => ComputedFunction::ScaleZ(n(z)),
            Function::Scale3d(x, y, z) => ComputedFunction::Scale3d(n(x), n(y), n(z)),
            Function::Rotate(a) => ComputedFunction::Rotate(a.compute(cx)),
            Function::RotateX(a) => ComputedFunction::RotateX(a.compute(cx)),
            Function::RotateY(a) => ComputedFunction::RotateY(a.compute(cx)),
            Function::RotateZ(a) => ComputedFunction::RotateZ(a.compute(cx)),
            Function::Rotate3d(x, y, z, a) => ComputedFunction::Rotate3d(n(x), n(y), n(z), a.compute(cx)),
            Function::Skew(x, y) => ComputedFunction::Skew(x.compute(cx), y.as_ref().map_or(ComputedAngle::Deg(0.0), |a| a.compute(cx))),
            Function::SkewX(a) => ComputedFunction::SkewX(a.compute(cx)),
            Function::SkewY(a) => ComputedFunction::SkewY(a.compute(cx)),
            Function::Perspective(l) => ComputedFunction::Perspective(l.as_ref().map(|l| l.compute(cx, Range::NonNegative).resolve(0.0))),
        }
    }
}

impl ToCss for ComputedFunction {
    fn to_css(&self, dest: &mut String) {
        let nums = |dest: &mut String, name: &str, v: &[f32]| {
            let items: Vec<Num> = v.iter().map(|v| Num(*v)).collect();
            comma_separated(dest, name, &items.iter().collect::<Vec<_>>());
        };
        match self {
            ComputedFunction::Matrix(v) => nums(dest, "matrix", v),
            ComputedFunction::Matrix3d(v) => nums(dest, "matrix3d", v),
            ComputedFunction::Translate(x, y) if *y == ComputedLp::Px(0.0) => comma_separated(dest, "translate", &[x]),
            ComputedFunction::Translate(x, y) => comma_separated(dest, "translate", &[x, y]),
            ComputedFunction::TranslateX(x) => comma_separated(dest, "translateX", &[x]),
            ComputedFunction::TranslateY(y) => comma_separated(dest, "translateY", &[y]),
            ComputedFunction::TranslateZ(z) => comma_separated(dest, "translateZ", &[&Px(*z)]),
            ComputedFunction::Translate3d(x, y, z) => {
                dest.push_str("translate3d(");
                x.to_css(dest);
                dest.push_str(", ");
                y.to_css(dest);
                dest.push_str(", ");
                write_px(dest, *z);
                dest.push(')');
            }
            ComputedFunction::Scale(x, y) if x == y => nums(dest, "scale", &[*x]),
            ComputedFunction::Scale(x, y) => nums(dest, "scale", &[*x, *y]),
            ComputedFunction::ScaleX(x) => nums(dest, "scaleX", &[*x]),
            ComputedFunction::ScaleY(y) => nums(dest, "scaleY", &[*y]),
            ComputedFunction::ScaleZ(z) => nums(dest, "scaleZ", &[*z]),
            ComputedFunction::Scale3d(x, y, z) => nums(dest, "scale3d", &[*x, *y, *z]),
            ComputedFunction::Rotate(a) => comma_separated(dest, "rotate", &[a]),
            ComputedFunction::RotateX(a) => comma_separated(dest, "rotateX", &[a]),
            ComputedFunction::RotateY(a) => comma_separated(dest, "rotateY", &[a]),
            ComputedFunction::RotateZ(a) => comma_separated(dest, "rotateZ", &[a]),
            ComputedFunction::Rotate3d(x, y, z, a) => {
                dest.push_str("rotate3d(");
                for n in [x, y, z] {
                    write_number(dest, *n);
                    dest.push_str(", ");
                }
                a.to_css(dest);
                dest.push(')');
            }
            ComputedFunction::Skew(x, y) if *y == ComputedAngle::Deg(0.0) => comma_separated(dest, "skew", &[x]),
            ComputedFunction::Skew(x, y) => comma_separated(dest, "skew", &[x, y]),
            ComputedFunction::SkewX(a) => comma_separated(dest, "skewX", &[a]),
            ComputedFunction::SkewY(a) => comma_separated(dest, "skewY", &[a]),
            ComputedFunction::Perspective(None) => dest.push_str("perspective(none)"),
            ComputedFunction::Perspective(Some(l)) => comma_separated(dest, "perspective", &[&Px(*l)]),
            ComputedFunction::Mix(mix) => mix.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct TransformOf<F>(pub Vec<F>);

pub type Transform = TransformOf<Function>;
pub type ComputedTransform = TransformOf<ComputedFunction>;

impl Transform {
    pub fn parse_one(input: &mut Parser) -> PResult<Self> {
        let name = input.expect_function()?.clone();
        let f = input.parse_nested_block(|i| {
            let f = function(&name, i, false)?;
            i.expect_exhausted()?;
            Ok::<_, cssparser::ParseError<()>>(f)
        })?;
        Ok(TransformOf(vec![f]))
    }

    pub fn parse_list(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return invalid();
        }
        Transform::parse(input)
    }
}

impl Parse for Transform {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Transform::parse_functions(input, false)
    }
}

impl Transform {
    pub fn parse_webkit(input: &mut Parser) -> PResult<Self> {
        Transform::parse_functions(input, true)
    }

    fn parse_functions(input: &mut Parser, webkit: bool) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(TransformOf(Vec::new()));
        }
        let mut list = Vec::new();
        loop {
            let name = input.expect_function()?.clone();
            list.push(input.parse_nested_block(|i| {
                let f = function(&name, i, webkit)?;
                i.expect_exhausted()?;
                Ok::<_, cssparser::ParseError<()>>(f)
            })?);
            if list.len() > limits::TRANSFORM_FUNCTIONS {
                return invalid();
            }
            if input.is_exhausted() {
                break;
            }
        }
        Ok(TransformOf(list))
    }
}

impl<F: ToCss> ToCss for TransformOf<F> {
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

impl ToComputed for Transform {
    type Computed = ComputedTransform;
    fn to_computed(&self, cx: &Context) -> ComputedTransform {
        TransformOf(self.0.iter().map(|f| f.compute(cx)).collect())
    }
}

resolved_as_computed!(ComputedTransform);

#[derive(Clone, PartialEq, Debug)]
pub enum OriginSide {
    Start,
    Center,
    End,
    Length(LengthPercentage),
}

#[derive(Clone, PartialEq, Debug)]
pub struct TransformOrigin {
    pub x: OriginSide,
    pub y: OriginSide,
    pub z: LengthPercentage,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedTransformOrigin {
    pub x: ComputedLp,
    pub y: ComputedLp,
    pub z: f32,
}

#[derive(Clone, PartialEq, Debug)]
enum OriginItem {
    Left,
    Right,
    Top,
    Bottom,
    Center,
    Length(LengthPercentage),
}

fn origin_item(input: &mut Parser) -> PResult<OriginItem> {
    if let Ok(item) = input.try_parse(|i| {
        let ident = i.expect_ident()?.clone();
        Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
            "left" => OriginItem::Left,
            "right" => OriginItem::Right,
            "top" => OriginItem::Top,
            "bottom" => OriginItem::Bottom,
            "center" => OriginItem::Center,
            _ => return invalid(),
        })
    }) {
        return Ok(item);
    }
    Ok(OriginItem::Length(length_percentage(input)?))
}

fn horizontal(item: &OriginItem) -> Option<OriginSide> {
    match item {
        OriginItem::Left => Some(OriginSide::Start),
        OriginItem::Right => Some(OriginSide::End),
        OriginItem::Center => Some(OriginSide::Center),
        OriginItem::Length(l) => Some(OriginSide::Length(l.clone())),
        OriginItem::Top | OriginItem::Bottom => None,
    }
}

fn vertical(item: &OriginItem) -> Option<OriginSide> {
    match item {
        OriginItem::Top => Some(OriginSide::Start),
        OriginItem::Bottom => Some(OriginSide::End),
        OriginItem::Center => Some(OriginSide::Center),
        OriginItem::Length(l) => Some(OriginSide::Length(l.clone())),
        OriginItem::Left | OriginItem::Right => None,
    }
}

impl Parse for TransformOrigin {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = origin_item(input)?;
        let Ok(second) = input.try_parse(origin_item) else {
            let (x, y) = match (horizontal(&first), vertical(&first)) {
                (Some(x), _) => (x, OriginSide::Center),
                (None, Some(y)) => (OriginSide::Center, y),
                (None, None) => return invalid(),
            };
            return Ok(TransformOrigin { x, y, z: LengthPercentage::zero() });
        };
        let keyword = |i: &OriginItem| !matches!(i, OriginItem::Length(_));
        let (x, y) = match (horizontal(&first), vertical(&second)) {
            (Some(x), Some(y)) => (x, y),
            _ if keyword(&first) && keyword(&second) => match (vertical(&first), horizontal(&second)) {
                (Some(y), Some(x)) => (x, y),
                _ => return invalid(),
            },
            _ => return invalid(),
        };
        let z = input.try_parse(length).unwrap_or_else(|_| LengthPercentage::zero());
        Ok(TransformOrigin { x, y, z })
    }
}

fn write_side(dest: &mut String, side: &OriginSide, start: &str, end: &str) {
    match side {
        OriginSide::Start => dest.push_str(start),
        OriginSide::Center => dest.push_str("center"),
        OriginSide::End => dest.push_str(end),
        OriginSide::Length(l) => l.to_css(dest),
    }
}

impl ToCss for TransformOrigin {
    fn to_css(&self, dest: &mut String) {
        write_side(dest, &self.x, "left", "right");
        dest.push(' ');
        write_side(dest, &self.y, "top", "bottom");
        if !is_zero_length(&self.z) {
            dest.push(' ');
            self.z.to_css(dest);
        }
    }
}

fn side_computed(side: &OriginSide, cx: &Context) -> ComputedLp {
    match side {
        OriginSide::Start => ComputedLp::Percent(0.0),
        OriginSide::Center => ComputedLp::Percent(50.0),
        OriginSide::End => ComputedLp::Percent(100.0),
        OriginSide::Length(l) => l.compute(cx, Range::All),
    }
}

impl ToComputed for TransformOrigin {
    type Computed = ComputedTransformOrigin;
    fn to_computed(&self, cx: &Context) -> ComputedTransformOrigin {
        ComputedTransformOrigin { x: side_computed(&self.x, cx), y: side_computed(&self.y, cx), z: px(&self.z, cx) }
    }
}

impl ToCss for ComputedTransformOrigin {
    fn to_css(&self, dest: &mut String) {
        self.x.to_css(dest);
        dest.push(' ');
        self.y.to_css(dest);
        if self.z != 0.0 {
            dest.push(' ');
            write_px(dest, self.z);
        }
    }
}

resolved_as_computed!(ComputedTransformOrigin);

#[derive(Clone, PartialEq, Debug)]
pub struct PositionPair {
    pub x: PositionX,
    pub y: PositionY,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedPositionPair {
    pub x: ComputedPosition,
    pub y: ComputedPosition,
}

impl Parse for PositionPair {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let (x, y) = parse_position(input)?;
        Ok(PositionPair { x, y })
    }
}

impl ToCss for PositionPair {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&join_position(&self.x.css(), &self.y.css()));
    }
}

impl ToComputed for PositionPair {
    type Computed = ComputedPositionPair;
    fn to_computed(&self, cx: &Context) -> ComputedPositionPair {
        ComputedPositionPair { x: self.x.0.to_computed_physical(cx), y: self.y.0.to_computed_physical(cx) }
    }
}

impl ToCss for ComputedPositionPair {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&join_position(&self.x.css(), &self.y.css()));
    }
}

resolved_as_computed!(ComputedPositionPair);

#[derive(Clone, PartialEq, Debug)]
pub enum Translate {
    None,
    Offsets(LengthPercentage, LengthPercentage, LengthPercentage),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedTranslate {
    None,
    Offsets(ComputedLp, ComputedLp, f32),
}

impl Parse for Translate {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(Translate::None);
        }
        let x = length_percentage(input)?;
        let Ok(y) = input.try_parse(length_percentage) else { return Ok(Translate::Offsets(x, LengthPercentage::zero(), LengthPercentage::zero())) };
        let z = input.try_parse(length).unwrap_or_else(|_| LengthPercentage::zero());
        Ok(Translate::Offsets(x, y, z))
    }
}

impl ToCss for Translate {
    fn to_css(&self, dest: &mut String) {
        match self {
            Translate::None => dest.push_str("none"),
            Translate::Offsets(x, y, z) => {
                x.to_css(dest);
                let flat = is_zero_length(z);
                if !flat || !is_zero_length(y) {
                    dest.push(' ');
                    y.to_css(dest);
                }
                if !flat {
                    dest.push(' ');
                    z.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for Translate {
    type Computed = ComputedTranslate;
    fn to_computed(&self, cx: &Context) -> ComputedTranslate {
        match self {
            Translate::None => ComputedTranslate::None,
            Translate::Offsets(x, y, z) => ComputedTranslate::Offsets(x.compute(cx, Range::All), y.compute(cx, Range::All), px(z, cx)),
        }
    }
}

impl ToCss for ComputedTranslate {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedTranslate::None => dest.push_str("none"),
            ComputedTranslate::Offsets(x, y, z) => {
                x.to_css(dest);
                let flat = *z == 0.0;
                if !flat || *y != ComputedLp::Px(0.0) {
                    dest.push(' ');
                    y.to_css(dest);
                }
                if !flat {
                    dest.push(' ');
                    write_px(dest, *z);
                }
            }
        }
    }
}

resolved_as_computed!(ComputedTranslate);

#[derive(Clone, PartialEq, Debug)]
pub enum RotateAxis {
    X,
    Y,
    Z,
    Vector(NumberOrCalc, NumberOrCalc, NumberOrCalc),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Rotate {
    None,
    Around(RotateAxis, AnglePercentage),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedRotateAxis {
    X,
    Y,
    Z,
    Vector(f32, f32, f32),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedRotate {
    None,
    Around(ComputedRotateAxis, ComputedAngle),
}

fn rotate_axis(input: &mut Parser) -> PResult<RotateAxis> {
    if let Ok(axis) = input.try_parse(|i| {
        let ident = i.expect_ident()?.clone();
        Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
            "x" => RotateAxis::X,
            "y" => RotateAxis::Y,
            "z" => RotateAxis::Z,
            _ => return invalid(),
        })
    }) {
        return Ok(axis);
    }
    let x = number(input)?;
    let y = number(input)?;
    let z = number(input)?;
    Ok(RotateAxis::Vector(x, y, z))
}

fn negate(angle: AnglePercentage) -> AnglePercentage {
    match angle {
        AnglePercentage::Angle(v, u) => AnglePercentage::Angle(-v, u),
        other => other,
    }
}

fn simplify(axis: RotateAxis, angle: AnglePercentage) -> (RotateAxis, AnglePercentage) {
    let RotateAxis::Vector(NumberOrCalc::Value(x), NumberOrCalc::Value(y), NumberOrCalc::Value(z)) = axis else { return (axis, angle) };
    if !matches!(angle, AnglePercentage::Angle(..)) {
        return (axis, angle);
    }
    let (named, component) = match (x != 0.0, y != 0.0, z != 0.0) {
        (true, false, false) => (RotateAxis::X, x),
        (false, true, false) => (RotateAxis::Y, y),
        (false, false, true) => (RotateAxis::Z, z),
        _ => return (axis, angle),
    };
    (named, if component < 0.0 { negate(angle) } else { angle })
}

impl Parse for Rotate {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(Rotate::None);
        }
        let leading = input.try_parse(rotate_axis).ok();
        let angle = angle_without_zero(input)?;
        let axis = match leading {
            Some(axis) => axis,
            None => input.try_parse(rotate_axis).unwrap_or(RotateAxis::Z),
        };
        let (axis, angle) = simplify(axis, angle);
        Ok(Rotate::Around(axis, angle))
    }
}

fn angle_without_zero(input: &mut Parser) -> PResult<AnglePercentage> {
    AnglePercentage::parse_with(input, false, false)
}

impl ToCss for Rotate {
    fn to_css(&self, dest: &mut String) {
        match self {
            Rotate::None => dest.push_str("none"),
            Rotate::Around(axis, angle) => {
                match axis {
                    RotateAxis::X => dest.push_str("x "),
                    RotateAxis::Y => dest.push_str("y "),
                    RotateAxis::Z => {}
                    RotateAxis::Vector(x, y, z) => {
                        for n in [x, y, z] {
                            n.to_css(dest);
                            dest.push(' ');
                        }
                    }
                }
                angle.to_css(dest);
            }
        }
    }
}

impl ToComputed for Rotate {
    type Computed = ComputedRotate;
    fn to_computed(&self, cx: &Context) -> ComputedRotate {
        match self {
            Rotate::None => ComputedRotate::None,
            Rotate::Around(axis, angle) => {
                let angle = angle.compute(cx);
                let axis = match axis {
                    RotateAxis::X => ComputedRotateAxis::X,
                    RotateAxis::Y => ComputedRotateAxis::Y,
                    RotateAxis::Z => ComputedRotateAxis::Z,
                    RotateAxis::Vector(x, y, z) => ComputedRotateAxis::Vector(finite(x.compute(cx)), finite(y.compute(cx)), finite(z.compute(cx))),
                };
                match (axis, angle) {
                    (ComputedRotateAxis::Vector(x, y, z), ComputedAngle::Deg(d)) => {
                        let (named, component) = match (x != 0.0, y != 0.0, z != 0.0) {
                            (true, false, false) => (ComputedRotateAxis::X, x),
                            (false, true, false) => (ComputedRotateAxis::Y, y),
                            (false, false, true) => (ComputedRotateAxis::Z, z),
                            _ => return ComputedRotate::Around(ComputedRotateAxis::Vector(x, y, z), ComputedAngle::Deg(d)),
                        };
                        ComputedRotate::Around(named, ComputedAngle::Deg(if component < 0.0 { -d } else { d }))
                    }
                    (axis, angle) => ComputedRotate::Around(axis, angle),
                }
            }
        }
    }
}

impl ToCss for ComputedRotate {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedRotate::None => dest.push_str("none"),
            ComputedRotate::Around(axis, angle) => {
                match axis {
                    ComputedRotateAxis::X => dest.push_str("x "),
                    ComputedRotateAxis::Y => dest.push_str("y "),
                    ComputedRotateAxis::Z => {}
                    ComputedRotateAxis::Vector(x, y, z) => {
                        for n in [x, y, z] {
                            write_number(dest, *n);
                            dest.push(' ');
                        }
                    }
                }
                angle.to_css(dest);
            }
        }
    }
}

resolved_as_computed!(ComputedRotate);

#[derive(Clone, PartialEq, Debug)]
pub enum Scale {
    None,
    Factors(NumberOrCalc, Option<NumberOrCalc>, Option<NumberOrCalc>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedScale {
    None,
    Factors(f32, f32, f32),
}

impl Parse for Scale {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(Scale::None);
        }
        let x = factor(input)?;
        let y = input.try_parse(factor).ok();
        let z = if y.is_some() { input.try_parse(factor).ok() } else { None };
        let one = |n: &NumberOrCalc| matches!(n, NumberOrCalc::Value(v) if *v == 1.0);
        let z = z.filter(|z| !one(z));
        let y = if z.is_none() { y.filter(|y| !(matches!(x, NumberOrCalc::Value(_)) && *y == x)) } else { y };
        Ok(Scale::Factors(x, y, z))
    }
}

impl ToCss for Scale {
    fn to_css(&self, dest: &mut String) {
        match self {
            Scale::None => dest.push_str("none"),
            Scale::Factors(x, y, z) => {
                x.to_css(dest);
                for n in [y, z].into_iter().flatten() {
                    dest.push(' ');
                    n.to_css(dest);
                }
            }
        }
    }
}

impl ToComputed for Scale {
    type Computed = ComputedScale;
    fn to_computed(&self, cx: &Context) -> ComputedScale {
        match self {
            Scale::None => ComputedScale::None,
            Scale::Factors(x, y, z) => {
                let x = finite(x.compute(cx));
                ComputedScale::Factors(x, y.as_ref().map_or(x, |y| finite(y.compute(cx))), z.as_ref().map_or(1.0, |z| finite(z.compute(cx))))
            }
        }
    }
}

impl ToCss for ComputedScale {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedScale::None => dest.push_str("none"),
            ComputedScale::Factors(x, y, z) => {
                write_number(dest, *x);
                if *z != 1.0 || y != x {
                    dest.push(' ');
                    write_number(dest, *y);
                }
                if *z != 1.0 {
                    dest.push(' ');
                    write_number(dest, *z);
                }
            }
        }
    }
}

resolved_as_computed!(ComputedScale);

#[derive(Clone, PartialEq, Debug)]
pub enum Perspective {
    None,
    Length(LengthPercentage),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ComputedPerspective {
    None,
    Px(f32),
}

impl Parse for Perspective {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(Perspective::None);
        }
        Ok(Perspective::Length(LengthPercentage::parse_with(input, Range::NonNegative, false)?))
    }
}

impl Perspective {
    pub fn parse_webkit(input: &mut Parser) -> PResult<Self> {
        if let Ok(px) = input.try_parse(unitless_px) {
            return Ok(Perspective::Length(px));
        }
        Perspective::parse(input)
    }
}

impl ToCss for Perspective {
    fn to_css(&self, dest: &mut String) {
        match self {
            Perspective::None => dest.push_str("none"),
            Perspective::Length(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for Perspective {
    type Computed = ComputedPerspective;
    fn to_computed(&self, cx: &Context) -> ComputedPerspective {
        match self {
            Perspective::None => ComputedPerspective::None,
            Perspective::Length(l) => ComputedPerspective::Px(l.compute(cx, Range::NonNegative).resolve(0.0)),
        }
    }
}

impl ToCss for ComputedPerspective {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedPerspective::None => dest.push_str("none"),
            ComputedPerspective::Px(v) => write_px(dest, *v),
        }
    }
}

resolved_as_computed!(ComputedPerspective);
