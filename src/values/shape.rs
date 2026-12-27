use cssparser::Parser;

use super::angle::{AnglePercentage, ComputedAngle};
use super::background::{from_end, lp_add};
use super::calc::ComputedLp;
use super::decoration::CornerOf;
use super::image::{ComputedImage, Image, ImageOf, parse_url, resolve_url, write_url};
use super::length::{LengthPercentage, Range};
use super::svg::{PathCommand, absolute, parse_path, path_text};
use super::transform::{ComputedPositionPair, PositionPair};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_string};
use crate::limits;
use crate::properties::decoration::{compress, four, radii};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FillRule {
    Nonzero,
    Evenodd,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Extent {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
}

impl Extent {
    fn name(self) -> &'static str {
        match self {
            Extent::ClosestSide => "closest-side",
            Extent::FarthestSide => "farthest-side",
            Extent::ClosestCorner => "closest-corner",
            Extent::FarthestCorner => "farthest-corner",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum RadiusOf<L> {
    Length(L),
    Extent(Extent),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Anchor {
    Start,
    End,
    Origin,
}

#[derive(Clone, PartialEq, Debug)]
pub enum EndPointOf<L, P> {
    To(P),
    By(L, L),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ControlOf<L, P> {
    Position(P),
    Relative(L, L, Option<Anchor>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum LineOf<L> {
    To(L),
    ToKeyword(&'static str),
    By(L),
}

#[derive(Clone, PartialEq, Debug)]
pub enum CommandOf<L, P, A> {
    Move(EndPointOf<L, P>),
    Line(EndPointOf<L, P>),
    HLine(LineOf<L>),
    VLine(LineOf<L>),
    Curve(EndPointOf<L, P>, ControlOf<L, P>, Option<ControlOf<L, P>>),
    Smooth(EndPointOf<L, P>, Option<ControlOf<L, P>>),
    Arc { end: EndPointOf<L, P>, rx: L, ry: Option<L>, cw: bool, large: bool, rotate: Option<A> },
    Close,
}

pub type Corners<L> = Option<Box<[CornerOf<L>; 4]>>;

#[derive(Clone, PartialEq, Debug)]
pub enum ShapeOf<L, P, A> {
    Inset([L; 4], Corners<L>),
    Xywh([L; 4], Corners<L>),
    Rect([Option<L>; 4], Corners<L>),
    Circle(Option<RadiusOf<L>>, Option<P>),
    Ellipse(Option<(RadiusOf<L>, Option<RadiusOf<L>>)>, Option<P>),
    Polygon(FillRule, Option<L>, Vec<(L, L)>),
    Path(FillRule, Vec<PathCommand>),
    Shape(FillRule, P, Vec<CommandOf<L, P, A>>),
}

pub type BasicShape = ShapeOf<LengthPercentage, PositionPair, AnglePercentage>;
pub type ComputedBasicShape = ShapeOf<ComputedLp, ComputedPositionPair, ComputedAngle>;

fn lp(input: &mut Parser) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, Range::All, true)
}

fn non_negative(input: &mut Parser) -> PResult<LengthPercentage> {
    LengthPercentage::parse_with(input, Range::NonNegative, true)
}

fn keyword(input: &mut Parser) -> PResult<String> {
    Ok(input.expect_ident()?.to_ascii_lowercase())
}

fn fill_rule(input: &mut Parser) -> Option<FillRule> {
    input
        .try_parse(|i| match keyword(i)?.as_str() {
            "nonzero" => Ok(FillRule::Nonzero),
            "evenodd" => Ok(FillRule::Evenodd),
            _ => invalid(),
        })
        .ok()
}

fn is_zero(l: &LengthPercentage) -> bool {
    matches!(l, LengthPercentage::Length(v, _) | LengthPercentage::Percentage(v) if *v == 0.0)
}

fn round(input: &mut Parser) -> PResult<Corners<LengthPercentage>> {
    if input.try_parse(|i| i.expect_ident_matching("round")).is_err() {
        return Ok(None);
    }
    let horizontal = radii(input)?;
    let vertical = if input.try_parse(|i| i.expect_delim('/')).is_ok() { radii(input)? } else { horizontal.clone() };
    let (Some([h0, h1, h2, h3]), Some([v0, v1, v2, v3])) = (four(&horizontal), four(&vertical)) else { return invalid() };
    let corners = [(h0, v0), (h1, v1), (h2, v2), (h3, v3)].map(|(horizontal, vertical)| CornerOf { horizontal, vertical });
    if corners.iter().all(|c| is_zero(&c.horizontal) && is_zero(&c.vertical)) { Ok(None) } else { Ok(Some(Box::new(corners))) }
}

fn radius(input: &mut Parser) -> PResult<RadiusOf<LengthPercentage>> {
    if let Ok(l) = input.try_parse(non_negative) {
        return Ok(RadiusOf::Length(l));
    }
    Ok(RadiusOf::Extent(match keyword(input)?.as_str() {
        "closest-side" => Extent::ClosestSide,
        "farthest-side" => Extent::FarthestSide,
        "closest-corner" => Extent::ClosestCorner,
        "farthest-corner" => Extent::FarthestCorner,
        _ => return invalid(),
    }))
}

fn at(input: &mut Parser) -> PResult<Option<PositionPair>> {
    if input.try_parse(|i| i.expect_ident_matching("at")).is_err() {
        return Ok(None);
    }
    Ok(Some(PositionPair::parse(input)?))
}

type EndPoint = EndPointOf<LengthPercentage, PositionPair>;
type Control = ControlOf<LengthPercentage, PositionPair>;
type Command = CommandOf<LengthPercentage, PositionPair, AnglePercentage>;

fn end_point(input: &mut Parser) -> PResult<EndPoint> {
    match keyword(input)?.as_str() {
        "to" => Ok(EndPointOf::To(PositionPair::parse(input)?)),
        "by" => {
            let x = lp(input)?;
            Ok(EndPointOf::By(x, lp(input)?))
        }
        _ => invalid(),
    }
}

fn control(input: &mut Parser, by: bool) -> PResult<Control> {
    let implied = if by { Anchor::Start } else { Anchor::Origin };
    let relative = input.try_parse(|i| {
        let x = lp(i)?;
        let y = lp(i)?;
        let anchor = match i.try_parse(|i| i.expect_ident_matching("from")) {
            Ok(()) => Some(match keyword(i)?.as_str() {
                "start" => Anchor::Start,
                "end" => Anchor::End,
                "origin" => Anchor::Origin,
                _ => return invalid(),
            }),
            Err(_) if by => None,
            Err(_) => return invalid(),
        };
        Ok(ControlOf::Relative(x, y, anchor.filter(|a| *a != implied)))
    });
    match relative {
        Ok(control) => Ok(control),
        Err(_) if by => invalid(),
        Err(_) => Ok(ControlOf::Position(PositionPair::parse(input)?)),
    }
}

fn line(input: &mut Parser, keywords: [&'static str; 5]) -> PResult<LineOf<LengthPercentage>> {
    match keyword(input)?.as_str() {
        "by" => Ok(LineOf::By(lp(input)?)),
        "to" => {
            if let Ok(l) = input.try_parse(lp) {
                return Ok(LineOf::To(l));
            }
            let word = keyword(input)?;
            keywords.into_iter().find(|k| *k == word).map(LineOf::ToKeyword).ok_or_else(|| cssparser::ParseError::custom(()))
        }
        _ => invalid(),
    }
}

fn arc(input: &mut Parser) -> PResult<Command> {
    let end = end_point(input)?;
    let mut radii: Option<(LengthPercentage, Option<LengthPercentage>)> = None;
    let mut cw = None;
    let mut large = None;
    let mut rotate = None;
    while !input.is_exhausted() {
        let word = keyword(input)?;
        match word.as_str() {
            "of" if radii.is_none() => {
                let rx = lp(input)?;
                radii = Some((rx, input.try_parse(lp).ok()));
            }
            "cw" | "ccw" if cw.is_none() => cw = Some(word == "cw"),
            "large" | "small" if large.is_none() => large = Some(word == "large"),
            "rotate" if rotate.is_none() => rotate = Some(AnglePercentage::parse_with(input, false, false)?),
            _ => return invalid(),
        }
    }
    let Some((rx, ry)) = radii else { return invalid() };
    let rotate = rotate.filter(|a| !matches!(a, AnglePercentage::Angle(v, _) if *v == 0.0));
    Ok(CommandOf::Arc { end, rx, ry, cw: cw.unwrap_or(false), large: large.unwrap_or(false), rotate })
}

fn command(input: &mut Parser) -> PResult<Command> {
    let by = |end: &EndPoint| matches!(end, EndPointOf::By(..));
    let with = |i: &mut Parser| i.try_parse(|i| i.expect_ident_matching("with")).is_ok();
    Ok(match keyword(input)?.as_str() {
        "close" => CommandOf::Close,
        "move" => CommandOf::Move(end_point(input)?),
        "line" => CommandOf::Line(end_point(input)?),
        "hline" => CommandOf::HLine(line(input, ["left", "center", "right", "x-start", "x-end"])?),
        "vline" => CommandOf::VLine(line(input, ["top", "center", "bottom", "y-start", "y-end"])?),
        "curve" => {
            let end = end_point(input)?;
            input.expect_ident_matching("with")?;
            let first = control(input, by(&end))?;
            let second = if input.try_parse(|i| i.expect_delim('/')).is_ok() { Some(control(input, by(&end))?) } else { None };
            CommandOf::Curve(end, first, second)
        }
        "smooth" => {
            let end = end_point(input)?;
            let point = if with(input) { Some(control(input, by(&end))?) } else { None };
            CommandOf::Smooth(end, point)
        }
        "arc" => arc(input)?,
        _ => return invalid(),
    })
}

fn four_sides(input: &mut Parser) -> PResult<[LengthPercentage; 4]> {
    let mut sides = Vec::new();
    while sides.len() < 4 {
        match input.try_parse(lp) {
            Ok(l) => sides.push(l),
            Err(_) => break,
        }
    }
    four(&sides).ok_or_else(|| cssparser::ParseError::custom(()))
}

fn shape_function(input: &mut Parser, name: &str) -> PResult<BasicShape> {
    Ok(match name {
        "inset" => {
            let sides = four_sides(input)?;
            ShapeOf::Inset(sides, round(input)?)
        }
        "xywh" => {
            let x = lp(input)?;
            let y = lp(input)?;
            let w = non_negative(input)?;
            let h = non_negative(input)?;
            ShapeOf::Xywh([x, y, w, h], round(input)?)
        }
        "rect" => {
            let mut side = || -> PResult<Option<LengthPercentage>> {
                if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() { Ok(None) } else { Ok(Some(lp(input)?)) }
            };
            let sides = [side()?, side()?, side()?, side()?];
            ShapeOf::Rect(sides, round(input)?)
        }
        "circle" => {
            let radius = input.try_parse(radius).ok().filter(|r| *r != RadiusOf::Extent(Extent::ClosestSide));
            ShapeOf::Circle(radius, at(input)?)
        }
        "ellipse" => {
            let closest = RadiusOf::Extent(Extent::ClosestSide);
            let radii = input.try_parse(radius).ok().map(|rx| (rx, input.try_parse(radius).ok()));
            let radii = radii.filter(|(rx, ry)| !(*rx == closest && ry.as_ref().is_none_or(|ry| *ry == closest)));
            ShapeOf::Ellipse(radii, at(input)?)
        }
        "polygon" => {
            let fill = fill_rule(input);
            let round = match input.try_parse(|i| i.expect_ident_matching("round")) {
                Ok(()) => Some(LengthPercentage::parse_with(input, Range::NonNegative, false)?),
                Err(_) => None,
            };
            if fill.is_some() || round.is_some() {
                input.expect_comma()?;
            }
            let mut count = 0usize;
            let points = input.parse_comma_separated(|i| {
                count = count.saturating_add(1);
                if count > limits::SHAPE_ITEMS {
                    return invalid();
                }
                let x = lp(i)?;
                Ok((x, lp(i)?))
            })?;
            ShapeOf::Polygon(fill.unwrap_or(FillRule::Nonzero), round.filter(|r| !is_zero(r)), points)
        }
        "path" => {
            let fill = fill_rule(input);
            if fill.is_some() {
                input.expect_comma()?;
            }
            let text = input.expect_string()?.to_string();
            match parse_path(&text) {
                Some(commands) if !commands.is_empty() => ShapeOf::Path(fill.unwrap_or(FillRule::Nonzero), commands),
                _ => return invalid(),
            }
        }
        "shape" => {
            let fill = fill_rule(input);
            input.expect_ident_matching("from")?;
            let from = PositionPair::parse(input)?;
            input.expect_comma()?;
            let mut count = 0usize;
            let commands = input.parse_comma_separated(|i| {
                count = count.saturating_add(1);
                if count > limits::SHAPE_ITEMS {
                    return invalid();
                }
                command(i)
            })?;
            ShapeOf::Shape(fill.unwrap_or(FillRule::Nonzero), from, commands)
        }
        _ => return invalid(),
    })
}

impl Parse for BasicShape {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let name = input.expect_function()?.to_ascii_lowercase();
        input.parse_nested_block(|i| {
            let shape = shape_function(i, &name)?;
            i.expect_exhausted()?;
            Ok(shape)
        })
    }
}

fn write_sides<L: ToCss>(dest: &mut String, sides: &[L; 4]) {
    let [t, r, b, l] = sides.each_ref().map(|s| s.css());
    dest.push_str(&compress([&t, &r, &b, &l]));
}

fn write_round<L: ToCss>(dest: &mut String, corners: &Corners<L>) {
    let Some(corners) = corners else { return };
    let [h0, h1, h2, h3] = corners.each_ref().map(|c| c.horizontal.css());
    let [v0, v1, v2, v3] = corners.each_ref().map(|c| c.vertical.css());
    let horizontal = compress([&h0, &h1, &h2, &h3]);
    let vertical = compress([&v0, &v1, &v2, &v3]);
    dest.push_str(" round ");
    dest.push_str(&horizontal);
    if horizontal != vertical {
        dest.push_str(" / ");
        dest.push_str(&vertical);
    }
}

fn write_fill(dest: &mut String, fill: FillRule, after: &str) {
    if fill == FillRule::Evenodd {
        dest.push_str("evenodd");
        dest.push_str(after);
    }
}

impl<L: ToCss> ToCss for RadiusOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            RadiusOf::Length(l) => l.to_css(dest),
            RadiusOf::Extent(e) => dest.push_str(e.name()),
        }
    }
}

fn write_at<P: ToCss>(dest: &mut String, lead: bool, position: &Option<P>) {
    if let Some(p) = position {
        dest.push_str(if lead { " at " } else { "at " });
        p.to_css(dest);
    }
}

impl<L: ToCss, P: ToCss> ToCss for EndPointOf<L, P> {
    fn to_css(&self, dest: &mut String) {
        match self {
            EndPointOf::To(p) => {
                dest.push_str("to ");
                p.to_css(dest);
            }
            EndPointOf::By(x, y) => {
                dest.push_str("by ");
                x.to_css(dest);
                dest.push(' ');
                y.to_css(dest);
            }
        }
    }
}

impl<L: ToCss, P: ToCss> ToCss for ControlOf<L, P> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ControlOf::Position(p) => p.to_css(dest),
            ControlOf::Relative(x, y, anchor) => {
                x.to_css(dest);
                dest.push(' ');
                y.to_css(dest);
                dest.push_str(match anchor {
                    None => "",
                    Some(Anchor::Start) => " from start",
                    Some(Anchor::End) => " from end",
                    Some(Anchor::Origin) => " from origin",
                });
            }
        }
    }
}

impl<L: ToCss> ToCss for LineOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            LineOf::To(l) => {
                dest.push_str("to ");
                l.to_css(dest);
            }
            LineOf::ToKeyword(k) => {
                dest.push_str("to ");
                dest.push_str(k);
            }
            LineOf::By(l) => {
                dest.push_str("by ");
                l.to_css(dest);
            }
        }
    }
}

impl<L: ToCss, P: ToCss, A: ToCss> ToCss for CommandOf<L, P, A> {
    fn to_css(&self, dest: &mut String) {
        match self {
            CommandOf::Close => dest.push_str("close"),
            CommandOf::Move(end) => {
                dest.push_str("move ");
                end.to_css(dest);
            }
            CommandOf::Line(end) => {
                dest.push_str("line ");
                end.to_css(dest);
            }
            CommandOf::HLine(line) => {
                dest.push_str("hline ");
                line.to_css(dest);
            }
            CommandOf::VLine(line) => {
                dest.push_str("vline ");
                line.to_css(dest);
            }
            CommandOf::Curve(end, first, second) => {
                dest.push_str("curve ");
                end.to_css(dest);
                dest.push_str(" with ");
                first.to_css(dest);
                if let Some(second) = second {
                    dest.push_str(" / ");
                    second.to_css(dest);
                }
            }
            CommandOf::Smooth(end, point) => {
                dest.push_str("smooth ");
                end.to_css(dest);
                if let Some(point) = point {
                    dest.push_str(" with ");
                    point.to_css(dest);
                }
            }
            CommandOf::Arc { end, rx, ry, cw, large, rotate } => {
                dest.push_str("arc ");
                end.to_css(dest);
                dest.push_str(" of ");
                rx.to_css(dest);
                if let Some(ry) = ry {
                    dest.push(' ');
                    ry.to_css(dest);
                }
                if *cw {
                    dest.push_str(" cw");
                }
                if *large {
                    dest.push_str(" large");
                }
                if let Some(rotate) = rotate {
                    dest.push_str(" rotate ");
                    rotate.to_css(dest);
                }
            }
        }
    }
}

impl<L: ToCss, P: ToCss, A: ToCss> ToCss for ShapeOf<L, P, A> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ShapeOf::Inset(sides, corners) => {
                dest.push_str("inset(");
                write_sides(dest, sides);
                write_round(dest, corners);
            }
            ShapeOf::Xywh(sides, corners) => {
                dest.push_str("xywh(");
                dest.push_str(&sides.each_ref().map(|s| s.css()).join(" "));
                write_round(dest, corners);
            }
            ShapeOf::Rect(sides, corners) => {
                dest.push_str("rect(");
                dest.push_str(&sides.each_ref().map(|s| s.as_ref().map_or_else(|| "auto".to_owned(), |s| s.css())).join(" "));
                write_round(dest, corners);
            }
            ShapeOf::Circle(radius, position) => {
                dest.push_str("circle(");
                if let Some(radius) = radius {
                    radius.to_css(dest);
                }
                write_at(dest, radius.is_some(), position);
            }
            ShapeOf::Ellipse(radii, position) => {
                dest.push_str("ellipse(");
                if let Some((rx, ry)) = radii {
                    rx.to_css(dest);
                    if let Some(ry) = ry {
                        dest.push(' ');
                        ry.to_css(dest);
                    }
                }
                write_at(dest, radii.is_some(), position);
            }
            ShapeOf::Polygon(fill, round, points) => {
                dest.push_str("polygon(");
                write_fill(dest, *fill, if round.is_some() { " " } else { ", " });
                if let Some(round) = round {
                    dest.push_str("round ");
                    round.to_css(dest);
                    dest.push_str(", ");
                }
                for (i, (x, y)) in points.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    x.to_css(dest);
                    dest.push(' ');
                    y.to_css(dest);
                }
            }
            ShapeOf::Path(fill, commands) => {
                dest.push_str("path(");
                write_fill(dest, *fill, ", ");
                write_string(dest, &path_text(commands));
            }
            ShapeOf::Shape(fill, from, commands) => {
                dest.push_str("shape(");
                write_fill(dest, *fill, " ");
                dest.push_str("from ");
                from.to_css(dest);
                for c in commands {
                    dest.push_str(", ");
                    c.to_css(dest);
                }
            }
        }
        dest.push(')');
    }
}

fn computed_corners(corners: &Corners<LengthPercentage>, cx: &Context) -> Corners<ComputedLp> {
    let corners = corners.as_ref()?.each_ref().map(|c| c.to_computed(cx));
    let zero = |l: &ComputedLp| matches!(l, ComputedLp::Px(v) | ComputedLp::Percent(v) if *v == 0.0);
    if corners.iter().all(|c| zero(&c.horizontal) && zero(&c.vertical)) { None } else { Some(Box::new(corners)) }
}

fn computed_end(end: &EndPoint, cx: &Context) -> EndPointOf<ComputedLp, ComputedPositionPair> {
    match end {
        EndPointOf::To(p) => EndPointOf::To(p.to_computed(cx)),
        EndPointOf::By(x, y) => EndPointOf::By(x.compute(cx, Range::All), y.compute(cx, Range::All)),
    }
}

fn computed_control(control: &Control, cx: &Context) -> ControlOf<ComputedLp, ComputedPositionPair> {
    match control {
        ControlOf::Position(p) => ControlOf::Position(p.to_computed(cx)),
        ControlOf::Relative(x, y, anchor) => ControlOf::Relative(x.compute(cx, Range::All), y.compute(cx, Range::All), *anchor),
    }
}

fn computed_line(line: &LineOf<LengthPercentage>, cx: &Context) -> LineOf<ComputedLp> {
    match line {
        LineOf::To(l) => LineOf::To(l.compute(cx, Range::All)),
        LineOf::By(l) => LineOf::By(l.compute(cx, Range::All)),
        LineOf::ToKeyword(k) => LineOf::To(ComputedLp::Percent(match *k {
            "left" | "top" | "x-start" | "y-start" => 0.0,
            "center" => 50.0,
            _ => 100.0,
        })),
    }
}

fn computed_command(command: &Command, cx: &Context) -> CommandOf<ComputedLp, ComputedPositionPair, ComputedAngle> {
    match command {
        CommandOf::Close => CommandOf::Close,
        CommandOf::Move(end) => CommandOf::Move(computed_end(end, cx)),
        CommandOf::Line(end) => CommandOf::Line(computed_end(end, cx)),
        CommandOf::HLine(line) => CommandOf::HLine(computed_line(line, cx)),
        CommandOf::VLine(line) => CommandOf::VLine(computed_line(line, cx)),
        CommandOf::Curve(end, first, second) => {
            CommandOf::Curve(computed_end(end, cx), computed_control(first, cx), second.as_ref().map(|c| computed_control(c, cx)))
        }
        CommandOf::Smooth(end, point) => CommandOf::Smooth(computed_end(end, cx), point.as_ref().map(|c| computed_control(c, cx))),
        CommandOf::Arc { end, rx, ry, cw, large, rotate } => CommandOf::Arc {
            end: computed_end(end, cx),
            rx: rx.compute(cx, Range::All),
            ry: ry.as_ref().map(|r| r.compute(cx, Range::All)),
            cw: *cw,
            large: *large,
            rotate: rotate.as_ref().map(|a| a.compute(cx)).filter(|a| !matches!(a, ComputedAngle::Deg(v) if *v == 0.0)),
        },
    }
}

fn computed_radius(radius: &RadiusOf<LengthPercentage>, cx: &Context) -> RadiusOf<ComputedLp> {
    match radius {
        RadiusOf::Length(l) => RadiusOf::Length(l.compute(cx, Range::NonNegative)),
        RadiusOf::Extent(e) => RadiusOf::Extent(*e),
    }
}

impl BasicShape {
    pub fn compute(&self, cx: &Context) -> ComputedBasicShape {
        let all = |l: &LengthPercentage| l.compute(cx, Range::All);
        let zero = || ComputedLp::Percent(0.0);
        match self {
            ShapeOf::Inset(sides, corners) => ShapeOf::Inset(sides.each_ref().map(all), computed_corners(corners, cx)),
            ShapeOf::Xywh([x, y, w, h], corners) => {
                let (x, y) = (all(x), all(y));
                let right = from_end(&lp_add(&x, &w.compute(cx, Range::NonNegative)));
                let bottom = from_end(&lp_add(&y, &h.compute(cx, Range::NonNegative)));
                ShapeOf::Inset([y, right, bottom, x], computed_corners(corners, cx))
            }
            ShapeOf::Rect([top, right, bottom, left], corners) => {
                let start = |side: &Option<LengthPercentage>| side.as_ref().map_or_else(zero, all);
                let end = |side: &Option<LengthPercentage>| side.as_ref().map_or_else(zero, |l| from_end(&all(l)));
                ShapeOf::Inset([start(top), end(right), end(bottom), start(left)], computed_corners(corners, cx))
            }
            ShapeOf::Circle(radius, position) => ShapeOf::Circle(radius.as_ref().map(|r| computed_radius(r, cx)), position.as_ref().map(|p| p.to_computed(cx))),
            ShapeOf::Ellipse(radii, position) => ShapeOf::Ellipse(
                radii.as_ref().map(|(rx, ry)| (computed_radius(rx, cx), ry.as_ref().map(|r| computed_radius(r, cx)))),
                position.as_ref().map(|p| p.to_computed(cx)),
            ),
            ShapeOf::Polygon(fill, round, points) => ShapeOf::Polygon(
                *fill,
                round.as_ref().map(|r| r.compute(cx, Range::NonNegative)).filter(|r| *r != ComputedLp::Px(0.0)),
                points.iter().map(|(x, y)| (all(x), all(y))).collect(),
            ),
            ShapeOf::Path(fill, commands) => ShapeOf::Path(*fill, commands.clone()),
            ShapeOf::Shape(fill, from, commands) => ShapeOf::Shape(*fill, from.to_computed(cx), commands.iter().map(|c| computed_command(c, cx)).collect()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GeometryBox {
    BorderBox,
    PaddingBox,
    ContentBox,
    MarginBox,
    FillBox,
    StrokeBox,
    ViewBox,
    HalfBorderBox,
}

impl GeometryBox {
    fn name(self) -> &'static str {
        match self {
            GeometryBox::BorderBox => "border-box",
            GeometryBox::PaddingBox => "padding-box",
            GeometryBox::ContentBox => "content-box",
            GeometryBox::MarginBox => "margin-box",
            GeometryBox::FillBox => "fill-box",
            GeometryBox::StrokeBox => "stroke-box",
            GeometryBox::ViewBox => "view-box",
            GeometryBox::HalfBorderBox => "half-border-box",
        }
    }

    fn parse(input: &mut Parser, svg: bool) -> PResult<GeometryBox> {
        Ok(match keyword(input)?.as_str() {
            "border-box" => GeometryBox::BorderBox,
            "padding-box" => GeometryBox::PaddingBox,
            "content-box" => GeometryBox::ContentBox,
            "margin-box" => GeometryBox::MarginBox,
            "fill-box" if svg => GeometryBox::FillBox,
            "stroke-box" if svg => GeometryBox::StrokeBox,
            "view-box" if svg => GeometryBox::ViewBox,
            _ => return invalid(),
        })
    }
}

type Boxed<S> = (Option<Box<S>>, Option<GeometryBox>);

fn shape_and_box(input: &mut Parser, svg: bool, implied: GeometryBox) -> PResult<Boxed<BasicShape>> {
    let mut shape = None;
    let mut reference = None;
    loop {
        if shape.is_none()
            && let Ok(s) = input.try_parse(BasicShape::parse)
        {
            shape = Some(Box::new(s));
            continue;
        }
        if reference.is_none()
            && let Ok(b) = input.try_parse(|i| GeometryBox::parse(i, svg))
        {
            reference = Some(b);
            continue;
        }
        break;
    }
    match (shape, reference) {
        (None, None) => invalid(),
        (Some(shape), reference) => Ok((Some(shape), reference.filter(|b| *b != implied))),
        (None, reference) => Ok((None, reference)),
    }
}

fn write_boxed<S: ToCss>(dest: &mut String, shape: &Option<Box<S>>, reference: &Option<GeometryBox>) {
    if let Some(shape) = shape {
        shape.to_css(dest);
    }
    if let Some(reference) = reference {
        if shape.is_some() {
            dest.push(' ');
        }
        dest.push_str(reference.name());
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ClipPathOf<S> {
    None,
    Url(super::image::Url),
    Shape(Option<Box<S>>, Option<GeometryBox>),
}

pub type ClipPath = ClipPathOf<BasicShape>;
pub type ComputedClipPath = ClipPathOf<ComputedBasicShape>;

impl Parse for ClipPath {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ClipPathOf::None);
        }
        if let Ok(url) = input.try_parse(parse_url) {
            return Ok(ClipPathOf::Url(url));
        }
        let (shape, reference) = shape_and_box(input, true, GeometryBox::BorderBox)?;
        Ok(ClipPathOf::Shape(shape, reference))
    }
}

impl<S: ToCss> ToCss for ClipPathOf<S> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ClipPathOf::None => dest.push_str("none"),
            ClipPathOf::Url(url) => write_url(dest, url),
            ClipPathOf::Shape(shape, reference) => write_boxed(dest, shape, reference),
        }
    }
}

impl ToComputed for ClipPath {
    type Computed = ComputedClipPath;
    fn to_computed(&self, cx: &Context) -> ComputedClipPath {
        match self {
            ClipPathOf::None => ClipPathOf::None,
            ClipPathOf::Url(url) => ClipPathOf::Url(resolve_url(cx, url)),
            ClipPathOf::Shape(shape, reference) => ClipPathOf::Shape(shape.as_ref().map(|s| Box::new(s.compute(cx))), *reference),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ShapeOutsideOf<S, I> {
    None,
    Image(I),
    Shape(Option<Box<S>>, Option<GeometryBox>),
}

pub type ShapeOutside = ShapeOutsideOf<BasicShape, Image>;
pub type ComputedShapeOutside = ShapeOutsideOf<ComputedBasicShape, ComputedImage>;

impl Parse for ShapeOutside {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ShapeOutsideOf::None);
        }
        if let Ok((shape, reference)) = input.try_parse(|i| shape_and_box(i, false, GeometryBox::MarginBox)) {
            return Ok(ShapeOutsideOf::Shape(shape, reference));
        }
        match Image::parse(input)? {
            ImageOf::None => invalid(),
            image => Ok(ShapeOutsideOf::Image(image)),
        }
    }
}

impl ToCss for ShapeOutside {
    fn to_css(&self, dest: &mut String) {
        match self {
            ShapeOutsideOf::None => dest.push_str("none"),
            ShapeOutsideOf::Image(image) => image.to_css(dest),
            ShapeOutsideOf::Shape(shape, reference) => write_boxed(dest, shape, reference),
        }
    }
}

impl ToCss for ComputedShapeOutside {
    fn to_css(&self, dest: &mut String) {
        match self {
            ShapeOutsideOf::None => dest.push_str("none"),
            ShapeOutsideOf::Image(image) => image.to_css(dest),
            ShapeOutsideOf::Shape(shape, reference) => {
                let absolute_shape = shape.as_ref().map(|s| match &**s {
                    ShapeOf::Path(fill, commands) => Box::new(ShapeOf::Path(*fill, absolute(commands))),
                    other => Box::new(other.clone()),
                });
                write_boxed(dest, &absolute_shape, reference)
            }
        }
    }
}

impl ToComputed for ShapeOutside {
    type Computed = ComputedShapeOutside;
    fn to_computed(&self, cx: &Context) -> ComputedShapeOutside {
        match self {
            ShapeOutsideOf::None => ShapeOutsideOf::None,
            ShapeOutsideOf::Image(image) => ShapeOutsideOf::Image(image.to_computed(cx)),
            ShapeOutsideOf::Shape(shape, reference) => ShapeOutsideOf::Shape(shape.as_ref().map(|s| Box::new(s.compute(cx))), *reference),
        }
    }
}

resolved_as_computed!(ComputedClipPath);

impl super::ToResolved for ComputedShapeOutside {
    fn to_resolved(&self, cx: &super::ResolveContext, dest: &mut String) {
        match self {
            ShapeOutsideOf::Image(image) => image.to_resolved(cx, dest),
            other => other.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RaySize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    Sides,
}

#[derive(Clone, PartialEq, Debug)]
pub enum OffsetShapeOf<S, P, A> {
    Ray { angle: A, size: RaySize, contain: bool, at: Option<P> },
    Basic(S),
    Url(super::image::Url),
}

pub type OffsetShape = OffsetShapeOf<BasicShape, PositionPair, AnglePercentage>;
pub type ComputedOffsetShape = OffsetShapeOf<ComputedBasicShape, ComputedPositionPair, ComputedAngle>;

fn ray(input: &mut Parser) -> PResult<OffsetShape> {
    let (mut angle, mut size, mut contain, mut position) = (None, None, false, None);
    for _ in 0..4 {
        if angle.is_none()
            && let Ok(a) = input.try_parse(|i| AnglePercentage::parse_with(i, false, false))
        {
            angle = Some(a);
            continue;
        }
        if position.is_none()
            && let Ok(p) = input.try_parse(|i| {
                i.expect_ident_matching("at")?;
                PositionPair::parse(i)
            })
        {
            position = Some(p);
            continue;
        }
        let word = input.try_parse(|i| -> PResult<Option<RaySize>> {
            Ok(match keyword(i)?.as_str() {
                "contain" if !contain => None,
                "closest-side" if size.is_none() => Some(RaySize::ClosestSide),
                "closest-corner" if size.is_none() => Some(RaySize::ClosestCorner),
                "farthest-side" if size.is_none() => Some(RaySize::FarthestSide),
                "farthest-corner" if size.is_none() => Some(RaySize::FarthestCorner),
                "sides" if size.is_none() => Some(RaySize::Sides),
                _ => return invalid(),
            })
        });
        match word {
            Ok(None) => contain = true,
            Ok(Some(s)) => size = Some(s),
            Err(_) => break,
        }
    }
    let Some(angle) = angle else { return invalid() };
    Ok(OffsetShapeOf::Ray { angle, size: size.unwrap_or(RaySize::ClosestSide), contain, at: position })
}

fn offset_shape(input: &mut Parser) -> PResult<OffsetShape> {
    let name = input.expect_function()?.to_ascii_lowercase();
    input.parse_nested_block(|i| {
        let shape = match name.as_str() {
            "ray" => ray(i)?,
            "path" => {
                let text = i.expect_string()?.to_string();
                match parse_path(&text) {
                    Some(commands) if !commands.is_empty() => OffsetShapeOf::Basic(ShapeOf::Path(FillRule::Nonzero, commands)),
                    _ => return invalid(),
                }
            }
            other => OffsetShapeOf::Basic(shape_function(i, other)?),
        };
        i.expect_exhausted()?;
        Ok(shape)
    })
}

impl<S: ToCss, P: ToCss, A: ToCss> ToCss for OffsetShapeOf<S, P, A> {
    fn to_css(&self, dest: &mut String) {
        match self {
            OffsetShapeOf::Basic(shape) => shape.to_css(dest),
            OffsetShapeOf::Url(url) => write_url(dest, url),
            OffsetShapeOf::Ray { angle, size, contain, at } => {
                dest.push_str("ray(");
                angle.to_css(dest);
                dest.push_str(match size {
                    RaySize::ClosestSide => "",
                    RaySize::ClosestCorner => " closest-corner",
                    RaySize::FarthestSide => " farthest-side",
                    RaySize::FarthestCorner => " farthest-corner",
                    RaySize::Sides => " sides",
                });
                if *contain {
                    dest.push_str(" contain");
                }
                write_at(dest, true, at);
                dest.push(')');
            }
        }
    }
}

pub type OffsetPath = ClipPathOf<OffsetShape>;
pub type ComputedOffsetPath = ClipPathOf<ComputedOffsetShape>;

impl Parse for OffsetPath {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ClipPathOf::None);
        }
        let mut shape = None;
        let mut reference = None;
        for _ in 0..2 {
            if shape.is_none()
                && let Ok(s) = input.try_parse(|i| i.try_parse(parse_url).map(OffsetShapeOf::Url).or_else(|_| offset_shape(i)))
            {
                shape = Some(Box::new(s));
                continue;
            }
            if reference.is_none()
                && let Ok(b) = input.try_parse(|i| GeometryBox::parse(i, true))
            {
                if b == GeometryBox::MarginBox {
                    return invalid();
                }
                reference = Some(b);
                continue;
            }
            break;
        }
        match (shape, reference) {
            (None, None) => invalid(),
            (Some(shape), reference) => Ok(ClipPathOf::Shape(Some(shape), reference.filter(|b| *b != GeometryBox::BorderBox))),
            (None, reference) => Ok(ClipPathOf::Shape(None, reference)),
        }
    }
}

impl ToComputed for OffsetPath {
    type Computed = ComputedOffsetPath;
    fn to_computed(&self, cx: &Context) -> ComputedOffsetPath {
        match self {
            ClipPathOf::None => ClipPathOf::None,
            ClipPathOf::Url(url) => ClipPathOf::Url(resolve_url(cx, url)),
            ClipPathOf::Shape(shape, reference) => ClipPathOf::Shape(
                shape.as_ref().map(|s| {
                    Box::new(match &**s {
                        OffsetShapeOf::Basic(basic) => OffsetShapeOf::Basic(basic.compute(cx)),
                        OffsetShapeOf::Url(url) => OffsetShapeOf::Url(resolve_url(cx, url)),
                        OffsetShapeOf::Ray { angle, size, contain, at } => {
                            OffsetShapeOf::Ray { angle: angle.compute(cx), size: *size, contain: *contain, at: at.as_ref().map(|p| p.to_computed(cx)) }
                        }
                    })
                }),
                *reference,
            ),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct OffsetRotateOf<A> {
    pub auto: bool,
    pub reverse: bool,
    pub angle: Option<A>,
}

pub type OffsetRotate = OffsetRotateOf<AnglePercentage>;
pub type ComputedOffsetRotate = OffsetRotateOf<f32>;

impl Parse for OffsetRotate {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let (mut direction, mut angle) = (None, None);
        for _ in 0..2 {
            if direction.is_none()
                && let Ok(reverse) = input.try_parse(|i| match keyword(i)?.as_str() {
                    "auto" => Ok(false),
                    "reverse" => Ok(true),
                    _ => invalid(),
                })
            {
                direction = Some(reverse);
                continue;
            }
            if angle.is_none()
                && let Ok(a) = input.try_parse(|i| AnglePercentage::parse_with(i, false, false))
            {
                angle = Some(a);
                continue;
            }
            break;
        }
        if direction.is_none() && angle.is_none() {
            return invalid();
        }
        Ok(OffsetRotateOf { auto: direction.is_some(), reverse: direction == Some(true), angle })
    }
}

impl ToCss for OffsetRotate {
    fn to_css(&self, dest: &mut String) {
        if self.auto {
            dest.push_str(if self.reverse { "reverse" } else { "auto" });
        }
        if let Some(angle) = &self.angle {
            if self.auto {
                dest.push(' ');
            }
            angle.to_css(dest);
        }
    }
}

impl ToComputed for OffsetRotate {
    type Computed = ComputedOffsetRotate;
    fn to_computed(&self, cx: &Context) -> ComputedOffsetRotate {
        let degrees = match self.angle.as_ref().map(|a| a.compute(cx)) {
            Some(ComputedAngle::Deg(d)) => d as f32,
            _ => 0.0,
        };
        let degrees = super::finite(degrees + if self.reverse { 180.0 } else { 0.0 });
        OffsetRotateOf { auto: self.auto, reverse: false, angle: Some(degrees) }
    }
}

impl ToCss for ComputedOffsetRotate {
    fn to_css(&self, dest: &mut String) {
        let degrees = self.angle.unwrap_or(0.0);
        if self.auto {
            dest.push_str("auto ");
        }
        super::write_number(dest, degrees);
        dest.push_str("deg");
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum OffsetPositionOf<P> {
    Normal,
    Auto,
    Position(P),
}

pub type OffsetPosition = OffsetPositionOf<PositionPair>;
pub type ComputedOffsetPosition = OffsetPositionOf<ComputedPositionPair>;

fn offset_position(input: &mut Parser, normal: bool) -> PResult<OffsetPosition> {
    if let Ok(word) = input.try_parse(|i| match keyword(i)?.as_str() {
        "auto" => Ok(OffsetPositionOf::Auto),
        "normal" if normal => Ok(OffsetPositionOf::Normal),
        _ => invalid(),
    }) {
        return Ok(word);
    }
    Ok(OffsetPositionOf::Position(PositionPair::parse(input)?))
}

impl Parse for OffsetPosition {
    fn parse(input: &mut Parser) -> PResult<Self> {
        offset_position(input, true)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct OffsetAnchor(pub OffsetPosition);

impl Parse for OffsetAnchor {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(OffsetAnchor(offset_position(input, false)?))
    }
}

impl<P: ToCss> ToCss for OffsetPositionOf<P> {
    fn to_css(&self, dest: &mut String) {
        match self {
            OffsetPositionOf::Normal => dest.push_str("normal"),
            OffsetPositionOf::Auto => dest.push_str("auto"),
            OffsetPositionOf::Position(p) => p.to_css(dest),
        }
    }
}

impl ToCss for OffsetAnchor {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for OffsetPosition {
    type Computed = ComputedOffsetPosition;
    fn to_computed(&self, cx: &Context) -> ComputedOffsetPosition {
        match self {
            OffsetPositionOf::Normal => OffsetPositionOf::Normal,
            OffsetPositionOf::Auto => OffsetPositionOf::Auto,
            OffsetPositionOf::Position(p) => OffsetPositionOf::Position(p.to_computed(cx)),
        }
    }
}

impl ToComputed for OffsetAnchor {
    type Computed = ComputedOffsetPosition;
    fn to_computed(&self, cx: &Context) -> ComputedOffsetPosition {
        self.0.to_computed(cx)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct OffsetDistance(pub LengthPercentage);

impl Parse for OffsetDistance {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(OffsetDistance(lp(input)?))
    }
}

impl ToCss for OffsetDistance {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for OffsetDistance {
    type Computed = ComputedLp;
    fn to_computed(&self, cx: &Context) -> ComputedLp {
        self.0.compute(cx, Range::All)
    }
}

resolved_as_computed!(ComputedOffsetPath, ComputedOffsetRotate, ComputedOffsetPosition);

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(text: &str) -> Option<String> {
        let mut parser = Parser::new(text);
        let value = ClipPath::parse(&mut parser).ok()?;
        parser.expect_exhausted().ok()?;
        Some(value.css())
    }

    #[test]
    fn shapes_serialize_in_their_shortest_form() {
        for (text, expected) in [
            ("inset(0 1px 0 1px round 0)", "inset(0px 1px)"),
            ("inset(1px round 2px / 2px 3px)", "inset(1px round 2px / 2px 3px)"),
            ("circle(closest-side at top)", "circle(at center top)"),
            ("ellipse(closest-side closest-side)", "ellipse()"),
            ("polygon(nonzero round 0px, 1px 2px)", "polygon(1px 2px)"),
            ("path(evenodd, 'M0,0h1z') border-box", "path(evenodd, \"M 0 0 h 1 Z\")"),
            ("padding-box circle()", "circle() padding-box"),
            ("shape(from 0 0, arc by 1px 1px large ccw of 2px rotate 0deg, close)", "shape(from 0px 0px, arc by 1px 1px of 2px large, close)"),
            (
                "shape(from 0 0, curve by 1px 1px with 1px 1px from start / 2px 2px from origin)",
                "shape(from 0px 0px, curve by 1px 1px with 1px 1px / 2px 2px from origin)",
            ),
        ] {
            assert_eq!(clip(text).as_deref(), Some(expected), "{text}");
        }
    }

    #[test]
    fn bad_shapes_are_refused() {
        for bad in [
            "inset()",
            "circle(-1px)",
            "polygon(1px)",
            "path('')",
            "path('M0,0', evenodd)",
            "shape(from 0 0)",
            "shape(from 0 0, arc to 1px 1px)",
            "shape(from 0 0, hline to top)",
            "shape(from 0 0, curve by 1px 1px with top left)",
            "circle() circle()",
            "border-box padding-box",
        ] {
            assert_eq!(clip(bad), None, "{bad}");
        }
    }

    #[test]
    fn long_polygons_and_shapes_are_refused() {
        let points = vec!["1px 1px"; limits::SHAPE_ITEMS + 1].join(", ");
        assert_eq!(clip(&format!("polygon({points})")), None);
        let commands = vec!["close"; limits::SHAPE_ITEMS + 1].join(", ");
        assert_eq!(clip(&format!("shape(from 0 0, {commands})")), None);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct BorderShapeOf<S, B>(pub Vec<(Box<S>, B)>);

pub type BorderShape = BorderShapeOf<BasicShape, Option<GeometryBox>>;
pub type ComputedBorderShape = BorderShapeOf<ComputedBasicShape, GeometryBox>;

impl Parse for BorderShape {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(BorderShapeOf(Vec::new()));
        }
        let mut shapes = Vec::new();
        while shapes.len() < 2 {
            let Ok(shape) = input.try_parse(BasicShape::parse) else { break };
            let reference = input
                .try_parse(|i| {
                    if i.try_parse(|i| i.expect_ident_matching("half-border-box")).is_ok() {
                        return Ok(GeometryBox::HalfBorderBox);
                    }
                    GeometryBox::parse(i, true)
                })
                .ok();
            shapes.push((Box::new(shape), reference));
        }
        if shapes.is_empty() { invalid() } else { Ok(BorderShapeOf(shapes)) }
    }
}

impl ToCss for BorderShape {
    fn to_css(&self, dest: &mut String) {
        if self.0.is_empty() {
            dest.push_str("none");
        }
        for (i, (shape, reference)) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            write_boxed(dest, &Some(shape.clone()), reference);
        }
    }
}

impl ToComputed for BorderShape {
    type Computed = ComputedBorderShape;
    fn to_computed(&self, cx: &Context) -> ComputedBorderShape {
        let implied = |i: usize, count: usize| match (count, i) {
            (1, _) => GeometryBox::HalfBorderBox,
            (_, 0) => GeometryBox::BorderBox,
            _ => GeometryBox::PaddingBox,
        };
        let count = self.0.len();
        let mut shapes: Vec<(Box<ComputedBasicShape>, GeometryBox)> =
            self.0.iter().enumerate().map(|(i, (shape, reference))| (Box::new(shape.compute(cx)), reference.unwrap_or(implied(i, count)))).collect();
        if let [a, b] = shapes.as_slice()
            && a == b
        {
            shapes.truncate(1);
        }
        BorderShapeOf(shapes)
    }
}

impl ToCss for ComputedBorderShape {
    fn to_css(&self, dest: &mut String) {
        let count = self.0.len();
        if count == 0 {
            dest.push_str("none");
        }
        for (i, (shape, reference)) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            let implied = match (count, i) {
                (1, _) => GeometryBox::HalfBorderBox,
                (_, 0) => GeometryBox::BorderBox,
                _ => GeometryBox::PaddingBox,
            };
            write_boxed(dest, &Some(shape.clone()), &Some(*reference).filter(|r| *r != implied));
        }
    }
}

resolved_as_computed!(ComputedBorderShape);

#[derive(Clone, PartialEq, Debug)]
pub struct ObjectViewBoxOf<S>(pub Option<Box<S>>);

pub type ObjectViewBox = ObjectViewBoxOf<BasicShape>;
pub type ComputedObjectViewBox = ObjectViewBoxOf<ComputedBasicShape>;

impl Parse for ObjectViewBox {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ObjectViewBoxOf(None));
        }
        match BasicShape::parse(input)? {
            shape @ (ShapeOf::Inset(..) | ShapeOf::Rect(..) | ShapeOf::Xywh(..)) => Ok(ObjectViewBoxOf(Some(Box::new(shape)))),
            _ => invalid(),
        }
    }
}

impl<S: ToCss> ToCss for ObjectViewBoxOf<S> {
    fn to_css(&self, dest: &mut String) {
        match &self.0 {
            None => dest.push_str("none"),
            Some(shape) => shape.to_css(dest),
        }
    }
}

impl ToComputed for ObjectViewBox {
    type Computed = ComputedObjectViewBox;
    fn to_computed(&self, cx: &Context) -> ComputedObjectViewBox {
        ObjectViewBoxOf(self.0.as_ref().map(|s| Box::new(s.compute(cx))))
    }
}

resolved_as_computed!(ComputedObjectViewBox);
