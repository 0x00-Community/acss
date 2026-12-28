use cssparser::Parser;

use super::super::background::parse_position;
use super::super::number::NumberOrCalc;
use super::super::{PResult, Parse, ToCss, invalid};
use super::{Direction, Extent, Gradient, Horizontal, Kind, Positioned, RadialSize, Shape, Stop, StopPosition, Vertical, non_negative, stops};
use crate::limits;
use crate::values::angle::AnglePercentage;
use crate::values::calc::Accept;
use crate::values::color::Color;
use crate::values::length::{LengthPercentage, Range};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Coordinate {
    Px(f32),
    Percent(f32),
}

pub type Point = (Coordinate, Coordinate);

type SpecifiedKind = Kind<AnglePercentage, LengthPercentage, Positioned>;

fn keyword<T: Copy>(input: &mut Parser, words: &[(&str, T)]) -> PResult<T> {
    let ident = input.expect_ident()?;
    match words.iter().find(|(word, _)| ident.eq_ignore_ascii_case(word)) {
        Some((_, value)) => Ok(*value),
        None => invalid(),
    }
}

fn starting_side(input: &mut Parser) -> PResult<Direction<AnglePercentage>> {
    const HORIZONTAL: [(&str, Horizontal); 2] = [("left", Horizontal::Left), ("right", Horizontal::Right)];
    const VERTICAL: [(&str, Vertical); 2] = [("top", Vertical::Top), ("bottom", Vertical::Bottom)];
    if let Ok(angle) = input.try_parse(|i| AnglePercentage::parse_with(i, false, true)) {
        return Ok(Direction::Angle(angle));
    }
    let first = input.try_parse(|i| keyword(i, &HORIZONTAL)).ok();
    let vertical = input.try_parse(|i| keyword(i, &VERTICAL)).ok();
    let horizontal = first.or_else(|| input.try_parse(|i| keyword(i, &HORIZONTAL)).ok());
    if horizontal.is_none() && vertical.is_none() { invalid() } else { Ok(Direction::Corner(horizontal, vertical)) }
}

fn shape(input: &mut Parser) -> PResult<Shape> {
    keyword(input, &[("circle", Shape::Circle), ("ellipse", Shape::Ellipse)])
}

fn extent(input: &mut Parser) -> PResult<Extent> {
    const OLD: [(&str, Extent); 2] = [("contain", Extent::ClosestSide), ("cover", Extent::FarthestCorner)];
    input.try_parse(|i| keyword(i, &OLD)).or_else(|_| Extent::parse(input))
}

fn ending_shape(input: &mut Parser) -> PResult<(Option<Shape>, Option<RadialSize<LengthPercentage>>)> {
    if let Ok(radii) = input.try_parse(|i| PResult::Ok((non_negative(i, true)?, non_negative(i, true)?))) {
        return Ok((None, Some(RadialSize::Ellipse(radii.0, radii.1))));
    }
    let first = input.try_parse(shape).ok();
    let size = input.try_parse(extent).ok();
    let shape = first.or_else(|| input.try_parse(shape).ok());
    if shape.is_none() && size.is_none() {
        return invalid();
    }
    Ok((shape.or(Some(Shape::Ellipse)), Some(RadialSize::Extent(size.unwrap_or(Extent::FarthestCorner)))))
}

fn before_comma<'i, T>(input: &mut Parser<'i>, parse: impl FnOnce(&mut Parser<'i>) -> PResult<T>) -> Option<T> {
    input
        .try_parse(|i| {
            let value = parse(i)?;
            i.expect_comma()?;
            PResult::Ok(value)
        })
        .ok()
}

pub(super) fn parse_prefixed(input: &mut Parser, function: &str, repeating: bool) -> PResult<Gradient> {
    let kind: SpecifiedKind = if function == "linear" {
        Kind::WebkitLinear(before_comma(input, starting_side).unwrap_or(Direction::Corner(None, Some(Vertical::Top))))
    } else {
        let position = before_comma(input, |i| parse_position(i).map(|(x, y)| (Positioned::X(x), Positioned::Y(y))));
        let (shape, size) = before_comma(input, ending_shape).unwrap_or((None, None));
        Kind::WebkitRadial { shape, size, position }
    };
    let stops = stops(input, false)?;
    if stops.iter().any(|stop| matches!(stop, Stop::Hint(_))) {
        return invalid();
    }
    Ok(Gradient { repeating, kind, method: None, stops })
}

fn number(input: &mut Parser) -> PResult<f32> {
    match NumberOrCalc::parse_with(input, Accept::Number)? {
        NumberOrCalc::Value(value) => Ok(value),
        NumberOrCalc::Calc(_) => invalid(),
    }
}

fn coordinate(input: &mut Parser, words: &[(&str, f32)]) -> PResult<Coordinate> {
    if let Ok(percent) = input.try_parse(|i| keyword(i, words)) {
        return Ok(Coordinate::Percent(percent));
    }
    if let Ok(percent) = input.try_parse(cssparser::Parser::expect_percentage) {
        return Ok(Coordinate::Percent(percent * 100.0));
    }
    number(input).map(Coordinate::Px)
}

fn point(input: &mut Parser) -> PResult<Point> {
    Ok((coordinate(input, &[("left", 0.0), ("center", 50.0), ("right", 100.0)])?, coordinate(input, &[("top", 0.0), ("center", 50.0), ("bottom", 100.0)])?))
}

fn share(input: &mut Parser) -> PResult<StopPosition> {
    let start = input.position();
    let position = match input.try_parse(|i| NumberOrCalc::parse_with(i, Accept::Number)) {
        Ok(NumberOrCalc::Value(value)) => LengthPercentage::Percentage(value * 100.0),
        Ok(NumberOrCalc::Calc(_)) => {
            let text = format!("calc(100% * {})", input.slice_from(start));
            let mut parser = Parser::new(&text);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            LengthPercentage::parse_with(&mut parser, Range::All, true)?
        }
        Err(_) => match LengthPercentage::parse_with(input, Range::All, true)? {
            LengthPercentage::Length(..) => return invalid(),
            percentage => percentage,
        },
    };
    Ok(StopPosition::Length(position))
}

fn old_stop(input: &mut Parser) -> PResult<Stop<Color, StopPosition>> {
    let name = input.expect_function()?.to_ascii_lowercase();
    input.parse_nested_block(|i| {
        let at = match name.as_str() {
            "from" => StopPosition::Length(LengthPercentage::Percentage(0.0)),
            "to" => StopPosition::Length(LengthPercentage::Percentage(100.0)),
            "color-stop" => {
                let at = share(i)?;
                i.expect_comma()?;
                at
            }
            _ => return invalid(),
        };
        match Color::parse(i)? {
            Color::CurrentColor => invalid(),
            color => Ok(Stop::Color(color, vec![at])),
        }
    })
}

pub(super) fn parse_old(input: &mut Parser) -> PResult<Gradient> {
    let radial = keyword(input, &[("linear", false), ("radial", true)])?;
    let circle = |input: &mut Parser| -> PResult<(Point, f32)> {
        input.expect_comma()?;
        let center = point(input)?;
        if !radial {
            return Ok((center, 0.0));
        }
        input.expect_comma()?;
        let radius = number(input)?;
        if radius < 0.0 { invalid() } else { Ok((center, radius)) }
    };
    let ((from, inner), (to, outer)) = (circle(input)?, circle(input)?);
    let mut stops = Vec::new();
    while input.try_parse(|i| i.expect_comma()).is_ok() {
        if stops.len() == limits::GRADIENT_STOPS {
            return invalid();
        }
        stops.push(old_stop(input)?);
    }
    Ok(Gradient { repeating: false, kind: Kind::Webkit { from, to, radii: radial.then_some((inner, outer)) }, method: None, stops })
}

pub(super) fn write_point(point: &Point, dest: &mut String) {
    let write = |coordinate: Coordinate, dest: &mut String| match coordinate {
        Coordinate::Px(px) => px.to_css(dest),
        Coordinate::Percent(percent) => {
            percent.to_css(dest);
            dest.push('%');
        }
    };
    write(point.0, dest);
    dest.push(' ');
    write(point.1, dest);
}

pub(super) fn write_old_stop(color: &str, at: &str, dest: &mut String) {
    let share = at.strip_suffix('%').and_then(|percent| percent.parse::<f32>().ok()).map(|percent| percent / 100.0);
    match share {
        Some(0.0) => dest.push_str("from("),
        Some(1.0) => dest.push_str("to("),
        Some(share) => {
            dest.push_str("color-stop(");
            share.to_css(dest);
            dest.push_str(", ");
        }
        None => {
            dest.push_str("color-stop(");
            dest.push_str(at);
            dest.push_str(", ");
        }
    }
    dest.push_str(color);
    dest.push(')');
}
