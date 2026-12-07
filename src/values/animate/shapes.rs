use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, number, wide_number};
use crate::values::angle::ComputedAngle;
use crate::values::background::ComputedPosition;
use crate::values::calc::ComputedLp;
use crate::values::decoration::{ComputedCornerShape, CornerOf};
use crate::values::shape::{
    Anchor, BorderShapeOf, ClipPathOf, CommandOf, ComputedBasicShape, ComputedBorderShape, ComputedClipPath, ComputedObjectViewBox, ComputedOffsetPath,
    ComputedOffsetShape, ComputedShapeOutside, ControlOf, Corners, EndPointOf, FillRule, GeometryBox, LineOf, ObjectViewBoxOf, OffsetShapeOf, RadiusOf,
    ShapeOf, ShapeOutsideOf,
};
use crate::values::svg::{PathCommand, PathData, Segment, absolute};
use crate::values::transform::ComputedPositionPair;

type Lp = ComputedLp;
type Pair = ComputedPositionPair;
type Shape = ComputedBasicShape;
type Command = CommandOf<Lp, Pair, ComputedAngle>;
type EndPoint = EndPointOf<Lp, Pair>;
type Control = ControlOf<Lp, Pair>;
type Radius = RadiusOf<Lp>;
type EllipseRadii = Option<(Radius, Option<Radius>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Center {
    Implied,
    FromProperty,
}

fn length(a: &Lp, b: &Lp, procedure: Procedure, cx: &AnimateContext) -> Animation<Lp> {
    a.lerp(b, procedure, &cx.with(Bound::All))
}

fn radius(a: &Lp, b: &Lp, procedure: Procedure, cx: &AnimateContext) -> Animation<Lp> {
    Ok(match a.lerp(b, procedure, &cx.with(Bound::NonNegative))? {
        ComputedLp::Percent(v) if v < 0.0 => ComputedLp::Percent(0.0),
        other => other,
    })
}

fn is_zero(l: &Lp) -> bool {
    matches!(l, ComputedLp::Px(v) | ComputedLp::Percent(v) if *v == 0.0)
}

fn pair(a: &Pair, b: &Pair, procedure: Procedure, cx: &AnimateContext) -> Animation<Pair> {
    a.lerp(b, procedure, &cx.with(Bound::All))
}

fn center() -> Pair {
    Pair { x: ComputedPosition::Lp(ComputedLp::Percent(50.0)), y: ComputedPosition::Lp(ComputedLp::Percent(50.0)) }
}

fn at(a: &Option<Pair>, b: &Option<Pair>, center_rule: Center, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<Pair>> {
    match (a, b) {
        (None, None) => Ok(None),
        (Some(a), Some(b)) => Ok(Some(pair(a, b, procedure, cx)?)),
        _ if center_rule == Center::FromProperty => Err(NotAnimatable),
        _ => {
            let middle = center();
            Ok(Some(pair(a.as_ref().unwrap_or(&middle), b.as_ref().unwrap_or(&middle), procedure, cx)?))
        }
    }
}

fn angle(a: &ComputedAngle, b: &ComputedAngle, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedAngle> {
    match (a, b) {
        (ComputedAngle::Deg(x), ComputedAngle::Deg(y)) => Ok(ComputedAngle::Deg(wide_number(*x, *y, procedure, &cx.with(Bound::All))?)),
        _ => Err(NotAnimatable),
    }
}

fn flag(a: bool, b: bool, procedure: Procedure) -> bool {
    if a == b {
        return a;
    }
    match procedure {
        Procedure::Interpolate { progress } if progress <= 0.0 => a,
        Procedure::Interpolate { progress } if progress >= 1.0 => b,
        _ => true,
    }
}

fn shape_radius(a: &Radius, b: &Radius, procedure: Procedure, cx: &AnimateContext) -> Animation<Radius> {
    match (a, b) {
        (RadiusOf::Length(x), RadiusOf::Length(y)) => Ok(RadiusOf::Length(radius(x, y, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn circle_radius(a: &Option<Radius>, b: &Option<Radius>, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<Radius>> {
    match (a, b) {
        (Some(x), Some(y)) => Ok(Some(shape_radius(x, y, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn ellipse_radii(a: &EllipseRadii, b: &EllipseRadii, procedure: Procedure, cx: &AnimateContext) -> Animation<EllipseRadii> {
    let (Some((ax, ay)), Some((bx, by))) = (a, b) else { return Err(NotAnimatable) };
    let rx = shape_radius(ax, bx, procedure, cx)?;
    let ry = match (ay, by) {
        (None, None) => None,
        _ => Some(shape_radius(ay.as_ref().unwrap_or(ax), by.as_ref().unwrap_or(bx), procedure, cx)?),
    };
    Ok(Some((rx, ry)))
}

fn corners(a: &Corners<Lp>, b: &Corners<Lp>, procedure: Procedure, cx: &AnimateContext) -> Animation<Corners<Lp>> {
    if a.is_none() && b.is_none() {
        return Ok(None);
    }
    let zero = CornerOf { horizontal: ComputedLp::Px(0.0), vertical: ComputedLp::Px(0.0) };
    let zeros = [zero.clone(), zero.clone(), zero.clone(), zero];
    let (a, b) = (a.as_deref().unwrap_or(&zeros), b.as_deref().unwrap_or(&zeros));
    let out: Vec<CornerOf<Lp>> = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| {
            Ok(CornerOf { horizontal: radius(&x.horizontal, &y.horizontal, procedure, cx)?, vertical: radius(&x.vertical, &y.vertical, procedure, cx)? })
        })
        .collect::<Animation<_>>()?;
    let out: [CornerOf<Lp>; 4] = out.try_into().map_err(|_| NotAnimatable)?;
    if out.iter().all(|c| is_zero(&c.horizontal) && is_zero(&c.vertical)) { Ok(None) } else { Ok(Some(Box::new(out))) }
}

fn sides(a: &[Lp; 4], b: &[Lp; 4], procedure: Procedure, cx: &AnimateContext) -> Animation<[Lp; 4]> {
    let out: Vec<Lp> = a.iter().zip(b.iter()).map(|(x, y)| length(x, y, procedure, cx)).collect::<Animation<_>>()?;
    out.try_into().map_err(|_| NotAnimatable)
}

fn polygon_round(a: &Option<Lp>, b: &Option<Lp>, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<Lp>> {
    if a.is_none() && b.is_none() {
        return Ok(None);
    }
    let zero = ComputedLp::Px(0.0);
    Ok(Some(radius(a.as_ref().unwrap_or(&zero), b.as_ref().unwrap_or(&zero), procedure, cx)?).filter(|r| !is_zero(r)))
}

fn segment(a: &Segment, b: &Segment, procedure: Procedure, cx: &AnimateContext) -> Animation<Segment> {
    let all = cx.with(Bound::All);
    let n = |x: f32, y: f32| number(x, y, procedure, &all);
    Ok(match (*a, *b) {
        (Segment::Move { x: ax, y: ay }, Segment::Move { x: bx, y: by }) => Segment::Move { x: n(ax, bx)?, y: n(ay, by)? },
        (Segment::Line { x: ax, y: ay }, Segment::Line { x: bx, y: by }) => Segment::Line { x: n(ax, bx)?, y: n(ay, by)? },
        (Segment::Horizontal { x: ax }, Segment::Horizontal { x: bx }) => Segment::Horizontal { x: n(ax, bx)? },
        (Segment::Vertical { y: ay }, Segment::Vertical { y: by }) => Segment::Vertical { y: n(ay, by)? },
        (Segment::Curve { x1: a1, y1: b1, x2: a2, y2: b2, x: ax, y: ay }, Segment::Curve { x1: c1, y1: d1, x2: c2, y2: d2, x: bx, y: by }) => {
            Segment::Curve { x1: n(a1, c1)?, y1: n(b1, d1)?, x2: n(a2, c2)?, y2: n(b2, d2)?, x: n(ax, bx)?, y: n(ay, by)? }
        }
        (Segment::Smooth { x2: a2, y2: b2, x: ax, y: ay }, Segment::Smooth { x2: c2, y2: d2, x: bx, y: by }) => {
            Segment::Smooth { x2: n(a2, c2)?, y2: n(b2, d2)?, x: n(ax, bx)?, y: n(ay, by)? }
        }
        (Segment::Quad { x1: a1, y1: b1, x: ax, y: ay }, Segment::Quad { x1: c1, y1: d1, x: bx, y: by }) => {
            Segment::Quad { x1: n(a1, c1)?, y1: n(b1, d1)?, x: n(ax, bx)?, y: n(ay, by)? }
        }
        (Segment::SmoothQuad { x: ax, y: ay }, Segment::SmoothQuad { x: bx, y: by }) => Segment::SmoothQuad { x: n(ax, bx)?, y: n(ay, by)? },
        (
            Segment::Arc { rx: arx, ry: ary, rotation: ar, large: al, sweep: asw, x: ax, y: ay },
            Segment::Arc { rx: brx, ry: bry, rotation: br, large: bl, sweep: bsw, x: bx, y: by },
        ) => Segment::Arc {
            rx: n(arx, brx)?,
            ry: n(ary, bry)?,
            rotation: n(ar, br)?,
            large: flag(al, bl, procedure),
            sweep: flag(asw, bsw, procedure),
            x: n(ax, bx)?,
            y: n(ay, by)?,
        },
        (Segment::Close, Segment::Close) => Segment::Close,
        _ => return Err(NotAnimatable),
    })
}

fn path(a: &[PathCommand], b: &[PathCommand], procedure: Procedure, cx: &AnimateContext) -> Animation<Vec<PathCommand>> {
    if a.len() != b.len() {
        return Err(NotAnimatable);
    }
    let (a, b) = (absolute(a), absolute(b));
    a.iter().zip(b.iter()).map(|(x, y)| Ok(PathCommand { relative: false, segment: segment(&x.segment, &y.segment, procedure, cx)? })).collect()
}

fn px(v: f32) -> Lp {
    ComputedLp::Px(v)
}

fn point(x: f32, y: f32) -> Pair {
    Pair { x: ComputedPosition::Lp(px(x)), y: ComputedPosition::Lp(px(y)) }
}

fn path_end(relative: bool, x: f32, y: f32) -> EndPoint {
    if relative { EndPointOf::By(px(x), px(y)) } else { EndPointOf::To(point(x, y)) }
}

fn path_control(relative: bool, x: f32, y: f32) -> Control {
    if relative { ControlOf::Relative(px(x), px(y), None) } else { ControlOf::Position(point(x, y)) }
}

fn path_line(relative: bool, v: f32) -> LineOf<Lp> {
    if relative { LineOf::By(px(v)) } else { LineOf::To(px(v)) }
}

fn path_command(c: &PathCommand) -> Command {
    let r = c.relative;
    match c.segment {
        Segment::Move { x, y } => CommandOf::Move(path_end(r, x, y)),
        Segment::Line { x, y } => CommandOf::Line(path_end(r, x, y)),
        Segment::Horizontal { x } => CommandOf::HLine(path_line(r, x)),
        Segment::Vertical { y } => CommandOf::VLine(path_line(r, y)),
        Segment::Curve { x1, y1, x2, y2, x, y } => CommandOf::Curve(path_end(r, x, y), path_control(r, x1, y1), Some(path_control(r, x2, y2))),
        Segment::Smooth { x2, y2, x, y } => CommandOf::Smooth(path_end(r, x, y), Some(path_control(r, x2, y2))),
        Segment::Quad { x1, y1, x, y } => CommandOf::Curve(path_end(r, x, y), path_control(r, x1, y1), None),
        Segment::SmoothQuad { x, y } => CommandOf::Smooth(path_end(r, x, y), None),
        Segment::Arc { rx, ry, rotation, large, sweep, x, y } => CommandOf::Arc {
            end: path_end(r, x, y),
            rx: px(rx),
            ry: Some(px(ry)),
            cw: sweep,
            large,
            rotate: (rotation != 0.0).then_some(ComputedAngle::Deg(f64::from(rotation))),
        },
        Segment::Close => CommandOf::Close,
    }
}

fn path_as_shape(commands: &[PathCommand]) -> Animation<(Pair, Vec<Command>)> {
    let (first, rest) = commands.split_first().ok_or(NotAnimatable)?;
    let Segment::Move { x, y } = first.segment else { return Err(NotAnimatable) };
    Ok((point(x, y), rest.iter().map(path_command).collect()))
}

fn end_point(a: &EndPoint, b: &EndPoint, procedure: Procedure, cx: &AnimateContext) -> Animation<EndPoint> {
    match (a, b) {
        (EndPointOf::To(x), EndPointOf::To(y)) => Ok(EndPointOf::To(pair(x, y, procedure, cx)?)),
        (EndPointOf::By(ax, ay), EndPointOf::By(bx, by)) => Ok(EndPointOf::By(length(ax, bx, procedure, cx)?, length(ay, by, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn line(a: &LineOf<Lp>, b: &LineOf<Lp>, procedure: Procedure, cx: &AnimateContext) -> Animation<LineOf<Lp>> {
    match (a, b) {
        (LineOf::To(x), LineOf::To(y)) => Ok(LineOf::To(length(x, y, procedure, cx)?)),
        (LineOf::By(x), LineOf::By(y)) => Ok(LineOf::By(length(x, y, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn relative_parts(c: &Control, implied: Anchor) -> Animation<(&Lp, &Lp, Anchor)> {
    match c {
        ControlOf::Position(Pair { x: ComputedPosition::Lp(x), y: ComputedPosition::Lp(y) }) => Ok((x, y, Anchor::Origin)),
        ControlOf::Position(_) => Err(NotAnimatable),
        ControlOf::Relative(x, y, anchor) => Ok((x, y, anchor.unwrap_or(implied))),
    }
}

fn control(a: &Control, b: &Control, by: bool, procedure: Procedure, cx: &AnimateContext) -> Animation<Control> {
    if let (ControlOf::Position(x), ControlOf::Position(y)) = (a, b) {
        return Ok(ControlOf::Position(pair(x, y, procedure, cx)?));
    }
    let implied = if by { Anchor::Start } else { Anchor::Origin };
    let (ax, ay, anchor) = relative_parts(a, implied)?;
    let (bx, by, other) = relative_parts(b, implied)?;
    if anchor != other {
        return Err(NotAnimatable);
    }
    Ok(ControlOf::Relative(length(ax, bx, procedure, cx)?, length(ay, by, procedure, cx)?, Some(anchor).filter(|a| *a != implied)))
}

fn optional_control(a: &Option<Control>, b: &Option<Control>, by: bool, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<Control>> {
    match (a, b) {
        (None, None) => Ok(None),
        (Some(x), Some(y)) => Ok(Some(control(x, y, by, procedure, cx)?)),
        _ => Err(NotAnimatable),
    }
}

fn command(a: &Command, b: &Command, procedure: Procedure, cx: &AnimateContext) -> Animation<Command> {
    let by = |end: &EndPoint| matches!(end, EndPointOf::By(..));
    Ok(match (a, b) {
        (CommandOf::Move(x), CommandOf::Move(y)) => CommandOf::Move(end_point(x, y, procedure, cx)?),
        (CommandOf::Line(x), CommandOf::Line(y)) => CommandOf::Line(end_point(x, y, procedure, cx)?),
        (CommandOf::HLine(x), CommandOf::HLine(y)) => CommandOf::HLine(line(x, y, procedure, cx)?),
        (CommandOf::VLine(x), CommandOf::VLine(y)) => CommandOf::VLine(line(x, y, procedure, cx)?),
        (CommandOf::Curve(ea, fa, sa), CommandOf::Curve(eb, fb, sb)) => {
            CommandOf::Curve(end_point(ea, eb, procedure, cx)?, control(fa, fb, by(ea), procedure, cx)?, optional_control(sa, sb, by(ea), procedure, cx)?)
        }
        (CommandOf::Smooth(ea, ca), CommandOf::Smooth(eb, cb)) => {
            CommandOf::Smooth(end_point(ea, eb, procedure, cx)?, optional_control(ca, cb, by(ea), procedure, cx)?)
        }
        (
            CommandOf::Arc { end: ea, rx: rxa, ry: rya, cw: cwa, large: la, rotate: ra },
            CommandOf::Arc { end: eb, rx: rxb, ry: ryb, cw: cwb, large: lb, rotate: rb },
        ) => {
            let ry = match (rya, ryb) {
                (None, None) => None,
                _ => Some(length(rya.as_ref().unwrap_or(rxa), ryb.as_ref().unwrap_or(rxb), procedure, cx)?),
            };
            let rotate = match (ra, rb) {
                (None, None) => None,
                _ => {
                    let zero = ComputedAngle::Deg(0.0);
                    Some(angle(ra.as_ref().unwrap_or(&zero), rb.as_ref().unwrap_or(&zero), procedure, cx)?)
                        .filter(|a| !matches!(a, ComputedAngle::Deg(v) if *v == 0.0))
                }
            };
            CommandOf::Arc {
                end: end_point(ea, eb, procedure, cx)?,
                rx: length(rxa, rxb, procedure, cx)?,
                ry,
                cw: flag(*cwa, *cwb, procedure),
                large: flag(*la, *lb, procedure),
                rotate,
            }
        }
        (CommandOf::Close, CommandOf::Close) => CommandOf::Close,
        _ => return Err(NotAnimatable),
    })
}

fn shape_function(a: (FillRule, &Pair, &[Command]), b: (FillRule, &Pair, &[Command]), procedure: Procedure, cx: &AnimateContext) -> Animation<Shape> {
    let ((fill, from_a, commands_a), (other_fill, from_b, commands_b)) = (a, b);
    if fill != other_fill || commands_a.len() != commands_b.len() {
        return Err(NotAnimatable);
    }
    let commands = commands_a.iter().zip(commands_b.iter()).map(|(x, y)| command(x, y, procedure, cx)).collect::<Animation<Vec<_>>>()?;
    Ok(ShapeOf::Shape(fill, pair(from_a, from_b, procedure, cx)?, commands))
}

fn basic_shape(a: &Shape, b: &Shape, center_rule: Center, procedure: Procedure, cx: &AnimateContext) -> Animation<Shape> {
    match (a, b) {
        (ShapeOf::Inset(sa, ca), ShapeOf::Inset(sb, cb)) => Ok(ShapeOf::Inset(sides(sa, sb, procedure, cx)?, corners(ca, cb, procedure, cx)?)),
        (ShapeOf::Circle(ra, pa), ShapeOf::Circle(rb, pb)) => {
            Ok(ShapeOf::Circle(circle_radius(ra, rb, procedure, cx)?, at(pa, pb, center_rule, procedure, cx)?))
        }
        (ShapeOf::Ellipse(ra, pa), ShapeOf::Ellipse(rb, pb)) => {
            Ok(ShapeOf::Ellipse(ellipse_radii(ra, rb, procedure, cx)?, at(pa, pb, center_rule, procedure, cx)?))
        }
        (ShapeOf::Polygon(fa, ra, pa), ShapeOf::Polygon(fb, rb, pb)) if fa == fb && pa.len() == pb.len() => {
            let points = pa
                .iter()
                .zip(pb.iter())
                .map(|((ax, ay), (bx, by))| Ok((length(ax, bx, procedure, cx)?, length(ay, by, procedure, cx)?)))
                .collect::<Animation<Vec<_>>>()?;
            Ok(ShapeOf::Polygon(*fa, polygon_round(ra, rb, procedure, cx)?, points))
        }
        (ShapeOf::Path(fa, ca), ShapeOf::Path(fb, cb)) if fa == fb => Ok(ShapeOf::Path(*fa, path(ca, cb, procedure, cx)?)),
        (ShapeOf::Path(fa, ca), ShapeOf::Shape(fb, from_b, cb)) => {
            let (from_a, commands_a) = path_as_shape(ca)?;
            shape_function((*fa, &from_a, &commands_a), (*fb, from_b, cb), procedure, cx)
        }
        (ShapeOf::Shape(fa, from_a, ca), ShapeOf::Path(fb, cb)) => {
            let (from_b, commands_b) = path_as_shape(cb)?;
            shape_function((*fa, from_a, ca), (*fb, &from_b, &commands_b), procedure, cx)
        }
        (ShapeOf::Shape(fa, from_a, ca), ShapeOf::Shape(fb, from_b, cb)) => shape_function((*fa, from_a, ca), (*fb, from_b, cb), procedure, cx),
        _ => Err(NotAnimatable),
    }
}

type Boxed<S> = (Option<Box<S>>, Option<GeometryBox>);

fn boxed<S>(a: (&Option<Box<S>>, &Option<GeometryBox>), b: (&Option<Box<S>>, &Option<GeometryBox>), f: impl Fn(&S, &S) -> Animation<S>) -> Animation<Boxed<S>> {
    match (a, b) {
        ((Some(x), ra), (Some(y), rb)) if ra == rb => Ok((Some(Box::new(f(x, y)?)), *ra)),
        _ => Err(NotAnimatable),
    }
}

fn offset_shape(a: &ComputedOffsetShape, b: &ComputedOffsetShape, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedOffsetShape> {
    match (a, b) {
        (OffsetShapeOf::Basic(x), OffsetShapeOf::Basic(y)) => Ok(OffsetShapeOf::Basic(basic_shape(x, y, Center::FromProperty, procedure, cx)?)),
        (OffsetShapeOf::Ray { angle: aa, size: sa, contain: ca, at: pa }, OffsetShapeOf::Ray { angle: ab, size: sb, contain: cb, at: pb })
            if sa == sb && ca == cb =>
        {
            Ok(OffsetShapeOf::Ray { angle: angle(aa, ab, procedure, cx)?, size: *sa, contain: *ca, at: at(pa, pb, Center::FromProperty, procedure, cx)? })
        }
        _ => Err(NotAnimatable),
    }
}

impl Animated for crate::values::ClipPath {
    fn animate(a: &ComputedClipPath, b: &ComputedClipPath, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedClipPath> {
        let (ClipPathOf::Shape(sa, ra), ClipPathOf::Shape(sb, rb)) = (a, b) else { return Err(NotAnimatable) };
        let (shape, reference) = boxed((sa, ra), (sb, rb), |x, y| basic_shape(x, y, Center::Implied, procedure, cx))?;
        Ok(ClipPathOf::Shape(shape, reference))
    }
}

impl Animated for crate::values::ShapeOutside {
    fn animate(a: &ComputedShapeOutside, b: &ComputedShapeOutside, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedShapeOutside> {
        let (ShapeOutsideOf::Shape(sa, ra), ShapeOutsideOf::Shape(sb, rb)) = (a, b) else { return Err(NotAnimatable) };
        let (shape, reference) = boxed((sa, ra), (sb, rb), |x, y| basic_shape(x, y, Center::Implied, procedure, cx))?;
        Ok(ShapeOutsideOf::Shape(shape, reference))
    }
}

impl Animated for crate::values::OffsetPath {
    fn animate(a: &ComputedOffsetPath, b: &ComputedOffsetPath, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedOffsetPath> {
        let (ClipPathOf::Shape(sa, ra), ClipPathOf::Shape(sb, rb)) = (a, b) else { return Err(NotAnimatable) };
        let (shape, reference) = boxed((sa, ra), (sb, rb), |x, y| offset_shape(x, y, procedure, cx))?;
        Ok(ClipPathOf::Shape(shape, reference))
    }
}

impl Animated for crate::values::BorderShape {
    fn animate(a: &ComputedBorderShape, b: &ComputedBorderShape, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedBorderShape> {
        let expand = |list: &ComputedBorderShape, other: usize| match list.0.as_slice() {
            [single] if other == 2 => vec![single.clone(), single.clone()],
            all => all.to_vec(),
        };
        let (from, to) = (expand(a, b.0.len()), expand(b, a.0.len()));
        if from.is_empty() || from.len() != to.len() {
            return Err(NotAnimatable);
        }
        let mut out = from
            .iter()
            .zip(to.iter())
            .map(|((x, rx), (y, ry))| if rx == ry { Ok((Box::new(basic_shape(x, y, Center::Implied, procedure, cx)?), *rx)) } else { Err(NotAnimatable) })
            .collect::<Animation<Vec<_>>>()?;
        if let [x, y] = out.as_slice()
            && x == y
        {
            out.truncate(1);
        }
        Ok(BorderShapeOf(out))
    }
}

impl Animated for crate::values::ObjectViewBox {
    fn animate(a: &ComputedObjectViewBox, b: &ComputedObjectViewBox, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedObjectViewBox> {
        match (&a.0, &b.0) {
            (Some(x), Some(y)) => Ok(ObjectViewBoxOf(Some(Box::new(basic_shape(x, y, Center::Implied, procedure, cx)?)))),
            _ => Err(NotAnimatable),
        }
    }
}

impl Animated for crate::values::PathData {
    fn animate(a: &PathData, b: &PathData, procedure: Procedure, cx: &AnimateContext) -> Animation<PathData> {
        match (a, b) {
            (PathData::Path(x), PathData::Path(y)) => Ok(PathData::Path(path(x, y, procedure, cx)?)),
            _ => Err(NotAnimatable),
        }
    }
}

fn half_corner(k: f32) -> f64 {
    let k = f64::from(k);
    if k == f64::INFINITY {
        return 1.0;
    }
    if k == f64::NEG_INFINITY {
        return 0.0;
    }
    let convex = 0.5f64.powf(1.0 / 2f64.powf(k.abs()));
    if k < 0.0 { 1.0 - convex } else { convex }
}

fn superellipse(value: f64) -> f32 {
    if value <= 0.0 {
        return f32::NEG_INFINITY;
    }
    if value >= 1.0 {
        return f32::INFINITY;
    }
    if value == 0.5 {
        return 0.0;
    }
    let convex = if value < 0.5 { 1.0 - value } else { value };
    let k = (0.5f64.ln() / convex.ln()).log2();
    (if value < 0.5 { -k } else { k }) as f32
}

impl Animated for crate::values::CornerShape {
    fn animate(a: &ComputedCornerShape, b: &ComputedCornerShape, procedure: Procedure, _: &AnimateContext) -> Animation<ComputedCornerShape> {
        let Procedure::Interpolate { progress } = procedure else { return Err(NotAnimatable) };
        let (from, to) = (half_corner(a.0), half_corner(b.0));
        let value = from + (to - from) * progress;
        if value.is_nan() {
            return Err(NotAnimatable);
        }
        Ok(ComputedCornerShape(superellipse(value)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Device, ToCss};

    fn device() -> Device {
        Device::default()
    }

    fn at(progress: f64) -> Procedure {
        Procedure::Interpolate { progress }
    }

    #[test]
    fn superellipse_round_trips_through_the_half_corner() {
        for k in [-3.0f32, -1.0, -0.25, 0.0, 0.5, 1.0, 2.0, 5.0] {
            let back = superellipse(half_corner(k));
            assert!((back - k).abs() < 1e-4, "{k} came back as {back}");
        }
        assert_eq!(superellipse(half_corner(f32::INFINITY)), f32::INFINITY);
        assert_eq!(superellipse(half_corner(f32::NEG_INFINITY)), f32::NEG_INFINITY);
    }

    #[test]
    fn corner_shapes_interpolate_on_the_half_corner_and_clamp() {
        let device = device();
        let cx = AnimateContext::new(&device);
        let shape = |a: f32, b: f32, p: f64| {
            <crate::values::CornerShape as Animated>::animate(&ComputedCornerShape(a), &ComputedCornerShape(b), at(p), &cx).map(|c| c.0)
        };
        let near = |v: Animation<f32>, expected: f32| v.is_ok_and(|v| (v - expected).abs() < 0.01);
        assert!(near(shape(1.0, 0.0, 0.6), 0.36));
        assert!(near(shape(1.0, -1.0, 0.5), 0.0));
        assert!(near(shape(f32::NEG_INFINITY, f32::INFINITY, 0.8), 1.64));
        assert_eq!(shape(f32::NEG_INFINITY, f32::INFINITY, 1.5), Ok(f32::INFINITY));
        assert_eq!(shape(f32::NEG_INFINITY, f32::INFINITY, -0.3), Ok(f32::NEG_INFINITY));
        assert_eq!(
            <crate::values::CornerShape as Animated>::animate(&ComputedCornerShape(1.0), &ComputedCornerShape(0.0), Procedure::Add, &cx),
            Err(NotAnimatable)
        );
    }

    #[test]
    fn arc_flags_switch_only_inside_the_interval() {
        assert!(!flag(false, true, at(-0.3)));
        assert!(flag(false, true, at(0.3)));
        assert!(flag(true, false, at(0.7)));
        assert!(!flag(true, false, at(1.5)));
        assert!(flag(true, true, at(-1.0)));
    }

    fn parse_path(text: &str) -> Vec<PathCommand> {
        crate::values::svg::parse_path(text).unwrap_or_else(|| panic!("invalid path fixture: {text}"))
    }

    #[test]
    fn paths_interpolate_in_absolute_coordinates() {
        let device = device();
        let cx = AnimateContext::new(&device);
        let from = PathData::Path(parse_path("M 0 0 L 100 100 M 100 200 L 200 200 Z L 200 100 Z"));
        let to = PathData::Path(parse_path("M 0 0 L 100 100 m 0 100 l 100 0 z l 300 100 z"));
        let mid = <PathData as Animated>::animate(&from, &to, at(0.125), &cx).map(|p| p.css());
        assert_eq!(mid.as_deref(), Ok("path(\"M 0 0 L 100 100 M 100 200 L 200 200 Z L 225 125 Z\")"));
        let other = PathData::Path(parse_path("M 0 0 H 3"));
        assert_eq!(<PathData as Animated>::animate(&PathData::Path(parse_path("M 0 0 V 3")), &other, at(0.5), &cx), Err(NotAnimatable));
        assert_eq!(<PathData as Animated>::animate(&PathData::None, &other, at(0.5), &cx), Err(NotAnimatable));
    }

    #[test]
    fn a_path_becomes_the_equivalent_shape_commands() {
        let (from, commands) = path_as_shape(&parse_path("M 5 5 q 0 80 10 10 A 10 20 30 1 1 15 -15 h 3 Z")).unwrap();
        assert_eq!(from.css(), "5px 5px");
        let text: Vec<String> = commands.iter().map(|c| c.css()).collect();
        assert_eq!(text, ["curve by 10px 10px with 0px 80px", "arc to 15px -15px of 10px 20px cw large rotate 30deg", "hline by 3px", "close"]);
    }
}
