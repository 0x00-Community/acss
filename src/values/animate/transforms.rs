use super::super::angle::ComputedAngle;
use super::super::calc::ComputedLp;
use super::super::shape::{ComputedOffsetRotate, OffsetRotateOf};
use super::super::transform::{ComputedRotate, ComputedRotateAxis, ComputedScale, ComputedTranslate};
use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, finite, number};

type Vec3 = [f64; 3];
type Quaternion = [f64; 4];

const AXIS_EPSILON: f64 = 1e-6;
const Z_AXIS: Vec3 = [0.0, 0.0, 1.0];

fn dot3(a: Vec3, b: Vec3) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn length3(v: Vec3) -> f64 {
    dot3(v, v).sqrt()
}

fn normalize3(v: Vec3) -> Option<Vec3> {
    let len = length3(v);
    if len.is_finite() && len > 0.0 { Some(v.map(|c| c / len)) } else { None }
}

fn same_direction(a: Vec3, b: Vec3) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < AXIS_EPSILON)
}

fn dot4(a: Quaternion, b: Quaternion) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn quaternion(axis: Vec3, degrees: f64) -> Quaternion {
    let half = degrees.to_radians() / 2.0;
    let [x, y, z] = axis.map(|c| c * half.sin());
    [x, y, z, half.cos()]
}

fn axis_angle(q: Quaternion) -> (Vec3, f64) {
    let [x, y, z, w] = q;
    let w = w.clamp(-1.0, 1.0);
    let degrees = (2.0 * w.acos()).to_degrees();
    let s = (1.0 - w * w).sqrt();
    if s < 1e-12 {
        return (Z_AXIS, degrees);
    }
    match normalize3([x / s, y / s, z / s]) {
        Some(axis) => (axis, degrees),
        None => (Z_AXIS, degrees),
    }
}

fn slerp(a: Quaternion, b: Quaternion, progress: f64) -> Quaternion {
    let mut product = dot4(a, b);
    let a = if product < 0.0 {
        product = -product;
        a.map(|c| -c)
    } else {
        a
    };
    let product = product.min(1.0);
    if product >= 1.0 {
        return a;
    }
    let theta = product.acos();
    let w = (progress * theta).sin() / (1.0 - product * product).sqrt();
    let keep = (progress * theta).cos() - product * w;
    let mut out = [0.0; 4];
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = x * keep + y * w;
    }
    out
}

fn hamilton(a: Quaternion, b: Quaternion) -> Quaternion {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn mix(a: f64, b: f64, procedure: Procedure) -> f64 {
    match procedure {
        Procedure::Interpolate { progress } => a + (b - a) * progress,
        Procedure::Add | Procedure::Accumulate { .. } => a + b,
    }
}

fn mix_factor(a: f64, b: f64, procedure: Procedure) -> f64 {
    match procedure {
        Procedure::Interpolate { progress } => a + (b - a) * progress,
        Procedure::Add => a * b,
        Procedure::Accumulate { .. } => a + b - 1.0,
    }
}

fn degrees(angle: &ComputedAngle) -> Animation<f64> {
    match angle {
        ComputedAngle::Deg(d) => Ok(f64::from(*d)),
        ComputedAngle::Percent(_) | ComputedAngle::Tree(_) => Err(NotAnimatable),
    }
}

fn rotation(axis: Vec3, a: f64, b_axis: Vec3, b: f64, procedure: Procedure) -> (Vec3, f64) {
    if a == 0.0 || b == 0.0 || same_direction(axis, b_axis) {
        let common = if a != 0.0 {
            axis
        } else if b != 0.0 {
            b_axis
        } else {
            Z_AXIS
        };
        return (common, mix(a, b, procedure));
    }
    let (qa, qb) = (quaternion(axis, a), quaternion(b_axis, b));
    match procedure {
        Procedure::Interpolate { progress } => axis_angle(slerp(qa, qb, progress)),
        Procedure::Add | Procedure::Accumulate { .. } => axis_angle(hamilton(qa, qb)),
    }
}

fn rotate_axis(axis: &ComputedRotateAxis) -> Animation<Vec3> {
    match axis {
        ComputedRotateAxis::X => Ok([1.0, 0.0, 0.0]),
        ComputedRotateAxis::Y => Ok([0.0, 1.0, 0.0]),
        ComputedRotateAxis::Z => Ok(Z_AXIS),
        ComputedRotateAxis::Vector(x, y, z) => normalize3([f64::from(*x), f64::from(*y), f64::from(*z)]).ok_or(NotAnimatable),
    }
}

fn rotate_value(axis: Vec3, degrees: f64) -> Animation<ComputedRotate> {
    let angle = ComputedAngle::Deg(finite(degrees)?);
    let [x, y, z] = axis;
    let (x, y, z) = (finite(x)?, finite(y)?, finite(z)?);
    let named = match (x != 0.0, y != 0.0, z != 0.0) {
        (true, false, false) => Some((ComputedRotateAxis::X, x)),
        (false, true, false) => Some((ComputedRotateAxis::Y, y)),
        (false, false, true) => Some((ComputedRotateAxis::Z, z)),
        _ => None,
    };
    Ok(match (named, angle) {
        (Some((axis, component)), ComputedAngle::Deg(d)) if component < 0.0 => ComputedRotate::Around(axis, ComputedAngle::Deg(-d)),
        (Some((axis, _)), angle) => ComputedRotate::Around(axis, angle),
        (None, angle) => ComputedRotate::Around(ComputedRotateAxis::Vector(x, y, z), angle),
    })
}

impl Animated for super::super::Rotate {
    fn animate(a: &ComputedRotate, b: &ComputedRotate, procedure: Procedure, _: &AnimateContext) -> Animation<ComputedRotate> {
        let parts = |r: &ComputedRotate| match r {
            ComputedRotate::None => Ok(None),
            ComputedRotate::Around(axis, angle) => Ok(Some((rotate_axis(axis)?, degrees(angle)?))),
        };
        let ((a_axis, a_deg), (b_axis, b_deg)) = match (parts(a)?, parts(b)?) {
            (None, None) => return Ok(ComputedRotate::None),
            (Some(a), Some(b)) => (a, b),
            (Some((axis, deg)), None) => ((axis, deg), (axis, 0.0)),
            (None, Some((axis, deg))) => ((axis, 0.0), (axis, deg)),
        };
        let (axis, deg) = rotation(a_axis, a_deg, b_axis, b_deg, procedure);
        rotate_value(axis, deg)
    }
}

impl Animated for super::super::Translate {
    fn animate(a: &ComputedTranslate, b: &ComputedTranslate, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedTranslate> {
        let zero = || (ComputedLp::Px(0.0), ComputedLp::Px(0.0), 0.0);
        let parts = |t: &ComputedTranslate| match t {
            ComputedTranslate::None => None,
            ComputedTranslate::Offsets(x, y, z) => Some((x.clone(), y.clone(), *z)),
        };
        let ((ax, ay, az), (bx, by, bz)) = match (parts(a), parts(b)) {
            (None, None) => return Ok(ComputedTranslate::None),
            (a, b) => (a.unwrap_or_else(zero), b.unwrap_or_else(zero)),
        };
        let cx = cx.with(Bound::All);
        Ok(ComputedTranslate::Offsets(ax.lerp(&bx, procedure, &cx)?, ay.lerp(&by, procedure, &cx)?, number(az, bz, procedure, &cx)?))
    }
}

impl Animated for super::super::Scale {
    fn animate(a: &ComputedScale, b: &ComputedScale, procedure: Procedure, _: &AnimateContext) -> Animation<ComputedScale> {
        let parts = |s: &ComputedScale| match s {
            ComputedScale::None => None,
            ComputedScale::Factors(x, y, z) => Some([*x, *y, *z].map(f64::from)),
        };
        let (a, b) = match (parts(a), parts(b)) {
            (None, None) => return Ok(ComputedScale::None),
            (a, b) => (a.unwrap_or([1.0; 3]), b.unwrap_or([1.0; 3])),
        };
        let [ax, ay, az] = a;
        let [bx, by, bz] = b;
        Ok(ComputedScale::Factors(finite(mix_factor(ax, bx, procedure))?, finite(mix_factor(ay, by, procedure))?, finite(mix_factor(az, bz, procedure))?))
    }
}

impl Animated for super::super::OffsetRotate {
    fn animate(a: &ComputedOffsetRotate, b: &ComputedOffsetRotate, procedure: Procedure, _: &AnimateContext) -> Animation<ComputedOffsetRotate> {
        if a.auto != b.auto {
            return Err(NotAnimatable);
        }
        let angle = |r: &ComputedOffsetRotate| f64::from(r.angle.unwrap_or(0.0) + if r.reverse { 180.0 } else { 0.0 });
        Ok(OffsetRotateOf { auto: a.auto, reverse: false, angle: Some(finite(mix(angle(a), angle(b), procedure))?) })
    }
}

impl Animated for super::super::OffsetDistance {
    fn animate(a: &ComputedLp, b: &ComputedLp, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedLp> {
        a.lerp(b, procedure, &cx.with(Bound::All))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Device, ToCss};

    fn rotate(axis: ComputedRotateAxis, deg: f32) -> ComputedRotate {
        ComputedRotate::Around(axis, ComputedAngle::Deg(deg))
    }

    fn vector(x: f32, y: f32, z: f32) -> ComputedRotateAxis {
        ComputedRotateAxis::Vector(x, y, z)
    }

    fn split(text: &str) -> Vec<(Option<f64>, String)> {
        text.split([' ', ',', '(', ')'])
            .filter(|t| !t.is_empty())
            .map(|t| {
                let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e')).unwrap_or(t.len());
                match t[..end].parse::<f64>() {
                    Ok(n) if end > 0 => (Some(n), t[end..].to_owned()),
                    _ => (None, t.to_owned()),
                }
            })
            .collect()
    }

    pub(super) fn assert_close(actual: &str, expected: &str) {
        let (a, e) = (split(actual), split(expected));
        let same = a.len() == e.len()
            && a.iter().zip(&e).all(|((x, xs), (y, ys))| {
                xs == ys
                    && match (x, y) {
                        (Some(x), Some(y)) => (x - y).abs() < 0.006 * y.abs().max(1.0),
                        (None, None) => true,
                        _ => false,
                    }
            });
        assert!(same, "got {actual:?}, expected {expected:?}");
    }

    fn sample(a: &ComputedRotate, b: &ComputedRotate, progress: f64) -> String {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let mut out = String::new();
        super::super::super::Rotate::animate(a, b, Procedure::Interpolate { progress }, &cx).unwrap().to_css(&mut out);
        out
    }

    #[test]
    fn rotate_slerps_between_axes() {
        let (a, b) = (rotate(vector(1.0, 1.0, 0.0), 90.0), rotate(vector(0.0, 1.0, 1.0), 135.0));
        assert_close(&sample(&a, &b, 0.25), "0.54 0.8 0.26 94.83deg");
        assert_close(&sample(&a, &b, 0.75), "0.17 0.78 0.61 118.68deg");
        assert_close(&sample(&a, &b, -1.0), "0.67 -0.06 -0.74 124.97deg");
        assert_close(&sample(&a, &b, 2.0), "-0.52 0.29 0.81 208.96deg");
    }

    #[test]
    fn rotate_takes_the_short_way_round() {
        let a = rotate(vector(0.2672612, 0.5345225, 0.8017837), 360.0);
        let b = rotate(ComputedRotateAxis::Y, 100.0);
        assert_close(&sample(&a, &b, 0.0), "0deg");
        assert_close(&sample(&a, &b, 0.25), "0 1 0 25deg");
        assert_close(&sample(&a, &b, 2.0), "0 1 0 200deg");
    }

    #[test]
    fn rotate_keeps_a_common_axis() {
        let (a, b) = (rotate(ComputedRotateAxis::X, 0.0), rotate(ComputedRotateAxis::Y, 10.0));
        assert_eq!(sample(&a, &b, -1.0), "y -10deg");
        assert_close(&sample(&ComputedRotate::None, &rotate(vector(7.0, -8.0, 9.0), 360.0), 0.0), "0.5 -0.57 0.65 0deg");
    }
}
