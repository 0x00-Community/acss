use cssparser::Parser;

use super::angle::{AnglePercentage, ComputedAngle};
use super::background::{ComputedPosition, PositionX, PositionY, parse_position};
use super::calc::ComputedLp;
use super::color::mix::{HueMethod, parse_interpolation, write_interpolation};
use super::color::{Color, ComputedColor, Space};
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid};
use crate::limits;

mod legacy;
pub use legacy::{Coordinate, Point};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Horizontal {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vertical {
    Top,
    Bottom,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Direction<A> {
    Angle(A),
    Corner(Option<Horizontal>, Option<Vertical>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Circle,
    Ellipse,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Extent {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
}

impl Extent {
    fn keyword(self) -> &'static str {
        match self {
            Extent::ClosestSide => "closest-side",
            Extent::ClosestCorner => "closest-corner",
            Extent::FarthestSide => "farthest-side",
            Extent::FarthestCorner => "farthest-corner",
        }
    }

    fn parse(input: &mut Parser) -> PResult<Extent> {
        let ident = input.expect_ident()?.to_ascii_lowercase();
        Ok(match ident.as_str() {
            "closest-side" => Extent::ClosestSide,
            "closest-corner" => Extent::ClosestCorner,
            "farthest-side" => Extent::FarthestSide,
            "farthest-corner" => Extent::FarthestCorner,
            _ => return invalid(),
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum RadialSize<L> {
    Extent(Extent),
    Circle(L),
    Ellipse(L, L),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind<A, L, P> {
    Linear(Option<Direction<A>>),
    Radial { shape: Option<Shape>, size: Option<RadialSize<L>>, position: Option<(P, P)> },
    Conic { from: Option<A>, position: Option<(P, P)> },
    WebkitLinear(Direction<A>),
    WebkitRadial { shape: Option<Shape>, size: Option<RadialSize<L>>, position: Option<(P, P)> },
    Webkit { from: Point, to: Point, radii: Option<(f32, f32)> },
}

#[derive(Clone, PartialEq, Debug)]
pub enum Stop<C, S> {
    Color(C, Vec<S>),
    Hint(S),
}

#[derive(Clone, PartialEq, Debug)]
pub enum StopPosition {
    Length(LengthPercentage),
    Angle(AnglePercentage),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedStopPosition {
    Length(ComputedLp),
    Angle(ComputedAngle),
}

#[derive(Clone, PartialEq, Debug)]
pub struct GradientOf<A, L, P, C, S> {
    pub repeating: bool,
    pub kind: Kind<A, L, P>,
    pub method: Option<(Space, HueMethod)>,
    pub stops: Vec<Stop<C, S>>,
}

pub type Gradient = GradientOf<AnglePercentage, LengthPercentage, Positioned, Color, StopPosition>;
pub type ComputedGradient = GradientOf<ComputedAngle, ComputedLp, ComputedPosition, ComputedColor, ComputedStopPosition>;

#[derive(Clone, PartialEq, Debug)]
pub enum Positioned {
    X(PositionX),
    Y(PositionY),
}

impl ToCss for Positioned {
    fn to_css(&self, dest: &mut String) {
        match self {
            Positioned::X(x) => x.to_css(dest),
            Positioned::Y(y) => y.to_css(dest),
        }
    }
}

fn direction(input: &mut Parser) -> PResult<Direction<AnglePercentage>> {
    if input.try_parse(|i| i.expect_ident_matching("to")).is_ok() {
        let mut horizontal = None;
        let mut vertical = None;
        for _ in 0..2 {
            let side = input.try_parse(|i| -> PResult<(Option<Horizontal>, Option<Vertical>)> {
                let ident = i.expect_ident()?.to_ascii_lowercase();
                Ok(match ident.as_str() {
                    "left" => (Some(Horizontal::Left), None),
                    "right" => (Some(Horizontal::Right), None),
                    "top" => (None, Some(Vertical::Top)),
                    "bottom" => (None, Some(Vertical::Bottom)),
                    _ => return invalid(),
                })
            });
            match side {
                Ok((Some(h), None)) if horizontal.is_none() => horizontal = Some(h),
                Ok((None, Some(v))) if vertical.is_none() => vertical = Some(v),
                Ok(_) => return invalid(),
                Err(_) => break,
            }
        }
        if horizontal.is_none() && vertical.is_none() {
            return invalid();
        }
        return Ok(Direction::Corner(horizontal, vertical));
    }
    Ok(Direction::Angle(AnglePercentage::parse_with(input, false, true)?))
}

fn non_negative(input: &mut Parser, percent: bool) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, Range::NonNegative, percent)
}

fn radial_shape_and_size(input: &mut Parser) -> PResult<(Option<Shape>, Option<RadialSize<LengthPercentage>>)> {
    let mut shape = None;
    let mut size = None;
    for _ in 0..2 {
        if shape.is_none()
            && let Ok(s) = input.try_parse(|i| -> PResult<Shape> {
                let ident = i.expect_ident()?.to_ascii_lowercase();
                match ident.as_str() {
                    "circle" => Ok(Shape::Circle),
                    "ellipse" => Ok(Shape::Ellipse),
                    _ => invalid(),
                }
            })
        {
            shape = Some(s);
            continue;
        }
        if size.is_none() {
            if let Ok(e) = input.try_parse(Extent::parse) {
                size = Some(RadialSize::Extent(e));
                continue;
            }
            if let Ok(a) = input.try_parse(|i| non_negative(i, true)) {
                let b = input.try_parse(|i| non_negative(i, true)).ok();
                size = Some(match b {
                    Some(b) => RadialSize::Ellipse(a, b),
                    None => RadialSize::Circle(a),
                });
                continue;
            }
        }
        break;
    }
    match (shape, &size) {
        (Some(Shape::Circle), Some(RadialSize::Ellipse(..))) | (Some(Shape::Ellipse), Some(RadialSize::Circle(_))) => return invalid(),
        (_, Some(RadialSize::Circle(LengthPercentage::Percentage(_)))) => return invalid(),
        _ => {}
    }
    if shape.is_none() && size.is_none() {
        return invalid();
    }
    Ok((shape, size))
}

fn at_position(input: &mut Parser) -> PResult<(Positioned, Positioned)> {
    input.expect_ident_matching("at")?;
    let (x, y) = parse_position(input)?;
    Ok((Positioned::X(x), Positioned::Y(y)))
}

fn prelude(input: &mut Parser, function: &str) -> PResult<Kind<AnglePercentage, LengthPercentage, Positioned>> {
    match function {
        "linear" => Ok(Kind::Linear(Some(direction(input)?))),
        "radial" => {
            let shape_size = input.try_parse(radial_shape_and_size).ok();
            let position = input.try_parse(at_position).ok();
            if shape_size.is_none() && position.is_none() {
                return invalid();
            }
            let (shape, size) = shape_size.unwrap_or((None, None));
            Ok(Kind::Radial { shape, size, position })
        }
        _ => {
            let from = input
                .try_parse(|i| {
                    i.expect_ident_matching("from")?;
                    AnglePercentage::parse_with(i, false, true)
                })
                .ok();
            let position = input.try_parse(at_position).ok();
            if from.is_none() && position.is_none() {
                return invalid();
            }
            Ok(Kind::Conic { from, position })
        }
    }
}

fn empty_kind(function: &str) -> Kind<AnglePercentage, LengthPercentage, Positioned> {
    match function {
        "linear" => Kind::Linear(None),
        "radial" => Kind::Radial { shape: None, size: None, position: None },
        _ => Kind::Conic { from: None, position: None },
    }
}

fn stop_position(input: &mut Parser, angular: bool) -> PResult<StopPosition> {
    if angular {
        Ok(StopPosition::Angle(AnglePercentage::parse_with(input, true, true)?))
    } else {
        Ok(StopPosition::Length(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

fn stops(input: &mut Parser, angular: bool) -> PResult<Vec<Stop<Color, StopPosition>>> {
    let mut stops = Vec::new();
    let mut last_was_hint = true;
    loop {
        if stops.len() == limits::GRADIENT_STOPS {
            return invalid();
        }
        if let Ok(color) = input.try_parse(Color::parse) {
            let mut positions = Vec::new();
            while positions.len() < 2 {
                match input.try_parse(|i| stop_position(i, angular)) {
                    Ok(p) => positions.push(p),
                    Err(_) => break,
                }
            }
            stops.push(Stop::Color(color, positions));
            last_was_hint = false;
        } else {
            if last_was_hint {
                return invalid();
            }
            stops.push(Stop::Hint(stop_position(input, angular)?));
            last_was_hint = true;
        }
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    if last_was_hint {
        return invalid();
    }
    Ok(stops)
}

impl Gradient {
    pub fn parse_function(input: &mut Parser, name: &str) -> PResult<Gradient> {
        let lower = name.to_ascii_lowercase();
        if lower == "-webkit-gradient" {
            return input.parse_nested_block(legacy::parse_old);
        }
        if let Some(prefixed) = lower.strip_prefix("-webkit-") {
            let (repeating, base) = prefixed.strip_prefix("repeating-").map_or((false, prefixed), |rest| (true, rest));
            let function = match base {
                "linear-gradient" => "linear",
                "radial-gradient" => "radial",
                _ => return invalid(),
            };
            return input.parse_nested_block(|i| legacy::parse_prefixed(i, function, repeating));
        }
        let (repeating, base) = match lower.strip_prefix("repeating-") {
            Some(rest) => (true, rest),
            None => (false, lower.as_str()),
        };
        let function = match base {
            "linear-gradient" => "linear",
            "radial-gradient" => "radial",
            "conic-gradient" => "conic",
            _ => return invalid(),
        };
        input.parse_nested_block(|i| {
            let mut method = i.try_parse(parse_interpolation).ok();
            let kind = i.try_parse(|i| prelude(i, function)).ok();
            if method.is_none() {
                method = i.try_parse(parse_interpolation).ok();
            }
            if kind.is_some() || method.is_some() {
                i.expect_comma()?;
            }
            let stops = stops(i, function == "conic")?;
            Ok(Gradient { repeating, kind: kind.unwrap_or_else(|| empty_kind(function)), method, stops })
        })
    }
}

fn default_space(legacy: bool) -> Space {
    if legacy { Space::Srgb } else { Space::Oklab }
}

fn method_is_default(method: Option<(Space, HueMethod)>, legacy: bool) -> bool {
    match method {
        None => true,
        Some((space, hue)) => hue == HueMethod::Shorter && (space == default_space(legacy) || (legacy && space == Space::Legacy)),
    }
}

fn color_is_legacy(color: &Color) -> bool {
    use super::color::Syntax;
    match color {
        Color::CurrentColor | Color::Named(..) | Color::System(_) => true,
        Color::Function(f) => matches!(f.syntax, Syntax::Hex | Syntax::Rgb | Syntax::Hsl | Syntax::Hwb),
        Color::Contrast(_) => true,
        Color::LightDark(..) | Color::Mix(_) | Color::Relative(_) => false,
    }
}

fn computed_is_legacy(color: &ComputedColor) -> bool {
    match color {
        ComputedColor::Absolute(c) => matches!(c.space, Space::Legacy | Space::Hsl | Space::Hwb),
        ComputedColor::CurrentColor => true,
        ComputedColor::Contrast(_) => true,
        ComputedColor::Interpolated(i) => computed_is_legacy(&i.from) && computed_is_legacy(&i.to),
        ComputedColor::Mix(_) | ComputedColor::Relative(_) => false,
    }
}

impl ComputedGradient {
    pub fn interpolation(&self) -> (Space, HueMethod) {
        let legacy = self.stops.iter().all(|stop| matches!(stop, Stop::Color(color, _) if computed_is_legacy(color)) || matches!(stop, Stop::Hint(_)));
        self.method.unwrap_or((default_space(legacy), HueMethod::Shorter))
    }
}

trait StopColor {
    fn legacy(&self) -> bool;
}

impl StopColor for Color {
    fn legacy(&self) -> bool {
        color_is_legacy(self)
    }
}

impl StopColor for ComputedColor {
    fn legacy(&self) -> bool {
        computed_is_legacy(self)
    }
}

trait Center {
    fn is_center(pair: &(Self, Self)) -> bool
    where
        Self: Sized;
}

impl Center for Positioned {
    fn is_center((x, y): &(Self, Self)) -> bool {
        let (Positioned::X(PositionX(x)) | Positioned::Y(PositionY(x))) = x;
        let (Positioned::X(PositionX(y)) | Positioned::Y(PositionY(y))) = y;
        x.is_center() && y.is_center()
    }
}

impl Center for ComputedPosition {
    fn is_center(pair: &(Self, Self)) -> bool {
        matches!(pair, (ComputedPosition::Lp(ComputedLp::Percent(x)), ComputedPosition::Lp(ComputedLp::Percent(y))) if *x == 50.0 && *y == 50.0)
    }
}

trait ZeroAngle {
    fn is_zero(&self) -> bool;
    fn is_half_turn(&self) -> bool;
}

impl ZeroAngle for AnglePercentage {
    fn is_zero(&self) -> bool {
        false
    }

    fn is_half_turn(&self) -> bool {
        false
    }
}

impl ZeroAngle for ComputedAngle {
    fn is_zero(&self) -> bool {
        matches!(self, ComputedAngle::Deg(v) if *v == 0.0)
    }

    fn is_half_turn(&self) -> bool {
        matches!(self, ComputedAngle::Deg(v) if *v == 180.0)
    }
}

impl<A, L, P, C, S> ToCss for GradientOf<A, L, P, C, S>
where
    A: ToCss + ZeroAngle,
    L: ToCss,
    P: ToCss + Center,
    C: ToCss + StopColor,
    S: ToCss,
{
    fn to_css(&self, dest: &mut String) {
        if matches!(self.kind, Kind::WebkitLinear(_) | Kind::WebkitRadial { .. } | Kind::Webkit { .. }) {
            return self.write_legacy(dest);
        }
        if self.repeating {
            dest.push_str("repeating-");
        }
        let mut prelude: Vec<String> = Vec::new();
        let position = |pair: &(P, P), out: &mut Vec<String>| {
            if !P::is_center(pair) {
                out.push(format!("at {} {}", pair.0.css(), pair.1.css()));
            }
        };
        match &self.kind {
            Kind::Linear(direction) => {
                dest.push_str("linear-gradient(");
                match direction {
                    Some(Direction::Angle(a)) if a.is_half_turn() => {}
                    Some(Direction::Angle(a)) => prelude.push(a.css()),
                    Some(Direction::Corner(None, Some(Vertical::Bottom))) | None => {}
                    Some(Direction::Corner(h, v)) => {
                        prelude.push(format!("to {}", side_words(*h, *v).join(" ")));
                    }
                }
            }
            Kind::Radial { shape, size, position: at } => {
                dest.push_str("radial-gradient(");
                let mut shape_size: Vec<String> = Vec::new();
                match (shape, size) {
                    (Some(Shape::Circle), None | Some(RadialSize::Extent(Extent::FarthestCorner))) => shape_size.push("circle".to_owned()),
                    (Some(Shape::Circle), Some(RadialSize::Extent(e))) => shape_size.push(format!("circle {}", e.keyword())),
                    (_, Some(RadialSize::Extent(Extent::FarthestCorner))) | (_, None) => {}
                    (_, Some(RadialSize::Extent(e))) => shape_size.push(e.keyword().to_owned()),
                    (_, Some(RadialSize::Circle(l))) => shape_size.push(l.css()),
                    (_, Some(RadialSize::Ellipse(a, b))) => shape_size.push(format!("{} {}", a.css(), b.css())),
                }
                prelude.extend(shape_size);
                if let Some(at) = at {
                    position(at, &mut prelude);
                }
            }
            Kind::WebkitLinear(_) | Kind::WebkitRadial { .. } | Kind::Webkit { .. } => {}
            Kind::Conic { from, position: at } => {
                dest.push_str("conic-gradient(");
                if let Some(from) = from
                    && !from.is_zero()
                {
                    prelude.push(format!("from {}", from.css()));
                }
                if let Some(at) = at {
                    position(at, &mut prelude);
                }
            }
        }
        let legacy = self.stops.iter().all(|s| match s {
            Stop::Color(c, _) => c.legacy(),
            Stop::Hint(_) => true,
        });
        if !method_is_default(self.method, legacy)
            && let Some((space, hue)) = self.method
        {
            let mut text = String::new();
            write_interpolation(&mut text, space, hue);
            prelude.push(text);
        }
        if !prelude.is_empty() {
            dest.push_str(&prelude.join(" "));
            dest.push_str(", ");
        }
        write_stops(&self.stops, dest);
        dest.push(')');
    }
}

fn write_stops<C: ToCss, S: ToCss>(stops: &[Stop<C, S>], dest: &mut String) {
    for (i, stop) in stops.iter().enumerate() {
        if i > 0 {
            dest.push_str(", ");
        }
        match stop {
            Stop::Color(c, positions) => {
                c.to_css(dest);
                for p in positions {
                    dest.push(' ');
                    p.to_css(dest);
                }
            }
            Stop::Hint(p) => p.to_css(dest),
        }
    }
}

impl<A: ToCss, L: ToCss, P: ToCss, C: ToCss, S: ToCss> GradientOf<A, L, P, C, S> {
    fn write_legacy(&self, dest: &mut String) {
        let mut words: Vec<String> = Vec::new();
        dest.push_str(if self.repeating { "-webkit-repeating-" } else { "-webkit-" });
        match &self.kind {
            Kind::Webkit { from, to, radii } => {
                dest.push_str(if radii.is_some() { "gradient(radial" } else { "gradient(linear" });
                for (point, radius) in [(from, radii.map(|r| r.0)), (to, radii.map(|r| r.1))] {
                    dest.push_str(", ");
                    legacy::write_point(point, dest);
                    if let Some(radius) = radius {
                        dest.push_str(", ");
                        radius.to_css(dest);
                    }
                }
                for stop in &self.stops {
                    if let Stop::Color(color, at) = stop {
                        dest.push_str(", ");
                        legacy::write_old_stop(&color.css(), &at.first().map(ToCss::css).unwrap_or_default(), dest);
                    }
                }
                dest.push(')');
                return;
            }
            Kind::WebkitLinear(direction) => {
                dest.push_str("linear-gradient(");
                words.push(match direction {
                    Direction::Angle(angle) => angle.css(),
                    Direction::Corner(h, v) => side_words(*h, *v).join(" "),
                });
            }
            Kind::WebkitRadial { shape, size, position } => {
                dest.push_str("radial-gradient(");
                words.push(position.as_ref().map_or_else(|| "center".to_owned(), |(x, y)| format!("{} {}", x.css(), y.css())));
                match size {
                    Some(RadialSize::Ellipse(a, b)) => words.push(format!("{} {}", a.css(), b.css())),
                    Some(RadialSize::Extent(extent)) => {
                        let shape = if *shape == Some(Shape::Circle) { "circle" } else { "ellipse" };
                        let extent = match extent {
                            Extent::FarthestCorner => "cover",
                            Extent::ClosestSide => "contain",
                            other => other.keyword(),
                        };
                        words.push(format!("{shape} {extent}"));
                    }
                    Some(RadialSize::Circle(_)) | None => {}
                }
            }
            Kind::Linear(_) | Kind::Radial { .. } | Kind::Conic { .. } => {}
        }
        for word in words {
            dest.push_str(&word);
            dest.push_str(", ");
        }
        write_stops(&self.stops, dest);
        dest.push(')');
    }
}

fn side_words(horizontal: Option<Horizontal>, vertical: Option<Vertical>) -> Vec<&'static str> {
    let horizontal = horizontal.map(|h| match h {
        Horizontal::Left => "left",
        Horizontal::Right => "right",
    });
    let vertical = vertical.map(|v| match v {
        Vertical::Top => "top",
        Vertical::Bottom => "bottom",
    });
    horizontal.into_iter().chain(vertical).collect()
}

impl ToCss for StopPosition {
    fn to_css(&self, dest: &mut String) {
        match self {
            StopPosition::Length(l) => l.to_css(dest),
            StopPosition::Angle(a) => a.to_css(dest),
        }
    }
}

impl ToCss for ComputedStopPosition {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedStopPosition::Length(l) => l.to_css(dest),
            ComputedStopPosition::Angle(a) => a.to_css(dest),
        }
    }
}

impl ToComputed for Gradient {
    type Computed = ComputedGradient;
    fn to_computed(&self, cx: &Context) -> ComputedGradient {
        let position = |p: &Positioned| match p {
            Positioned::X(x) => x.to_computed(cx),
            Positioned::Y(y) => y.to_computed(cx),
        };
        let lp = |l: &LengthPercentage| l.compute(cx, Range::NonNegative);
        let direction = |d: &Direction<AnglePercentage>| match d {
            Direction::Angle(a) => Direction::Angle(a.compute(cx)),
            Direction::Corner(h, v) => Direction::Corner(*h, *v),
        };
        let size = |s: &RadialSize<LengthPercentage>| match s {
            RadialSize::Extent(e) => RadialSize::Extent(*e),
            RadialSize::Circle(l) => RadialSize::Circle(lp(l)),
            RadialSize::Ellipse(a, b) => RadialSize::Ellipse(lp(a), lp(b)),
        };
        let kind = match &self.kind {
            Kind::Linear(d) => Kind::Linear(d.as_ref().map(direction)),
            Kind::WebkitLinear(d) => Kind::WebkitLinear(direction(d)),
            Kind::Webkit { from, to, radii } => Kind::Webkit { from: *from, to: *to, radii: *radii },
            Kind::Radial { shape, size: s, position: at } => {
                Kind::Radial { shape: *shape, size: s.as_ref().map(size), position: at.as_ref().map(|(x, y)| (position(x), position(y))) }
            }
            Kind::WebkitRadial { shape, size: s, position: at } => {
                Kind::WebkitRadial { shape: *shape, size: s.as_ref().map(size), position: at.as_ref().map(|(x, y)| (position(x), position(y))) }
            }
            Kind::Conic { from, position: at } => {
                Kind::Conic { from: from.as_ref().map(|a| a.compute(cx)), position: at.as_ref().map(|(x, y)| (position(x), position(y))) }
            }
        };
        let stop_position = |p: &StopPosition| match p {
            StopPosition::Length(l) => ComputedStopPosition::Length(l.compute(cx, Range::All)),
            StopPosition::Angle(a) => ComputedStopPosition::Angle(a.compute(cx)),
        };
        let mut stops = Vec::with_capacity(self.stops.len());
        for stop in &self.stops {
            match stop {
                Stop::Color(c, positions) => {
                    let color = c.to_computed(cx);
                    match positions.as_slice() {
                        [] => stops.push(Stop::Color(color, Vec::new())),
                        [only] => stops.push(Stop::Color(color, vec![stop_position(only)])),
                        [first, rest @ ..] => {
                            stops.push(Stop::Color(color.clone(), vec![stop_position(first)]));
                            for p in rest {
                                stops.push(Stop::Color(color.clone(), vec![stop_position(p)]));
                            }
                        }
                    }
                }
                Stop::Hint(p) => stops.push(Stop::Hint(stop_position(p))),
            }
        }
        GradientOf { repeating: self.repeating, kind, method: self.method, stops }
    }
}

impl Parse for Gradient {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let name = input.expect_function()?.as_ref().to_owned();
        Gradient::parse_function(input, &name)
    }
}
