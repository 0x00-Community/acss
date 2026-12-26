use super::super::ToCss;
use super::super::angle::ComputedAngle;
use super::super::calc::ComputedLp;
use super::super::shape::{ComputedOffsetRotate, OffsetRotateOf};
use super::super::transform::{
    ComputedFunction, ComputedRotate, ComputedRotateAxis, ComputedScale, ComputedTransform, ComputedTranslate, MatrixMix, Mixing, TransformOf,
};
use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, finite, finite_wide, number};
use crate::limits;
use std::borrow::Cow;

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

/// The angle is taken modulo 360deg first (a whole turn is the identity), as Gecko does: sin(180deg) in floating point
/// is 1.2e-16, not 0, and that noise in the axis would make a planar rotation 3D (rotateX(360deg) -> rotateZ(90deg)).
fn quaternion(axis: Vec3, degrees: f64) -> Quaternion {
    let half = (degrees % 360.0).to_radians() / 2.0;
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
    // Both weights as sin(t * theta) / sin(theta), as Blink, Gecko and WebKit do (csswg-drafts#9338): the spec's
    // cos(t * theta) - cos(theta) * w leaves a residue like -2e-16 where the weight should be 0.
    let theta = product.acos();
    let sin_theta = (1.0 - product * product).sqrt();
    let w = (progress * theta).sin() / sin_theta;
    let keep = ((1.0 - progress) * theta).sin() / sin_theta;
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
        ComputedAngle::Deg(d) => Ok(*d),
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
    let angle = ComputedAngle::Deg(finite_wide(degrees)?);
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

type Mat = [[f64; 4]; 4];
type Frame = Option<(f64, f64)>;

const IDENTITY: Mat = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn apply(m: &Mat, v: [f64; 4]) -> [f64; 4] {
    let mut out = [0.0; 4];
    for (column, s) in m.iter().zip(v) {
        for (o, c) in out.iter_mut().zip(column) {
            *o += c * s;
        }
    }
    out
}

fn multiply(a: &Mat, b: &Mat) -> Mat {
    b.map(|column| apply(a, column))
}

fn xyz(v: [f64; 4]) -> Vec3 {
    let [x, y, z, _] = v;
    [x, y, z]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn combine(a: Vec3, b: Vec3, s: f64, t: f64) -> Vec3 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [s * ax + t * bx, s * ay + t * by, s * az + t * bz]
}

fn lerp(a: f64, b: f64, progress: f64) -> f64 {
    a + (b - a) * progress
}

fn lerp_all<const N: usize>(a: [f64; N], b: [f64; N], progress: f64) -> [f64; N] {
    let mut out = a;
    for (o, y) in out.iter_mut().zip(b) {
        *o = lerp(*o, y, progress);
    }
    out
}

fn is_2d(m: &Mat) -> bool {
    let [[_, _, a2, a3], [_, _, b2, b3], c, [_, _, d2, d3]] = *m;
    a2 == 0.0 && a3 == 0.0 && b2 == 0.0 && b3 == 0.0 && c == [0.0, 0.0, 1.0, 0.0] && d2 == 0.0 && d3 == 1.0
}

fn rotation_matrix(q: Quaternion) -> Mat {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

#[derive(Clone, Copy, Debug)]
struct Decomposed {
    translate: Vec3,
    scale: Vec3,
    skew: Vec3,
    perspective: [f64; 4],
    quaternion: Quaternion,
}

fn decompose(m: &Mat) -> Option<Decomposed> {
    let [_, _, _, [_, _, _, w]] = *m;
    if w == 0.0 || !w.is_finite() {
        return None;
    }
    let [c0, c1, c2, c3] = m.map(|column| column.map(|v| v / w));
    let (u0, u1, u2, t) = (xyz(c0), xyz(c1), xyz(c2), xyz(c3));
    let det = dot3(u0, cross(u1, u2));
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let [_, _, _, r0] = c0;
    let [_, _, _, r1] = c1;
    let [_, _, _, r2] = c2;
    let [_, _, _, r3] = c3;
    let perspective = if r0 != 0.0 || r1 != 0.0 || r2 != 0.0 {
        let inverse_rows = [cross(u1, u2), cross(u2, u0), cross(u0, u1)].map(|row| row.map(|v| v / det));
        let [i0, i1, i2] = inverse_rows;
        let [p0, p1, p2] = combine(combine(i0, i1, r0, r1), i2, 1.0, r2);
        let shift = r0 * dot3(i0, t) + r1 * dot3(i1, t) + r2 * dot3(i2, t);
        [p0, p1, p2, r3 - shift]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    let mut scale = [0.0; 3];
    let mut skew = [0.0; 3];
    let [s0, s1, s2] = &mut scale;
    let [k0, k1, k2] = &mut skew;
    *s0 = length3(u0);
    let row0 = normalize3(u0)?;
    *k0 = dot3(row0, u1);
    let u1 = combine(u1, row0, 1.0, -*k0);
    *s1 = length3(u1);
    let row1 = normalize3(u1)?;
    *k0 /= *s1;
    *k1 = dot3(row0, u2);
    let u2 = combine(u2, row0, 1.0, -*k1);
    *k2 = dot3(row1, u2);
    let u2 = combine(u2, row1, 1.0, -*k2);
    *s2 = length3(u2);
    let row2 = normalize3(u2)?;
    *k1 /= *s2;
    *k2 /= *s2;
    let mut rows = [row0, row1, row2];
    if dot3(row0, cross(row1, row2)) < 0.0 {
        scale = scale.map(|s| -s);
        rows = rows.map(|row| row.map(|v| -v));
    }
    Some(Decomposed { translate: t, scale, skew, perspective, quaternion: rotation_quaternion(rows) })
}

fn rotation_quaternion(columns: [Vec3; 3]) -> Quaternion {
    let [[r00, r10, r20], [r01, r11, r21], [r02, r12, r22]] = columns;
    let trace = r00 + r11 + r22;
    if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(r21 - r12) * s, (r02 - r20) * s, (r10 - r01) * s, 0.25 / s]
    } else if r00 > r11 && r00 > r22 {
        let s = 2.0 * (1.0 + r00 - r11 - r22).sqrt();
        [0.25 * s, (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s]
    } else if r11 > r22 {
        let s = 2.0 * (1.0 + r11 - r00 - r22).sqrt();
        [(r01 + r10) / s, 0.25 * s, (r12 + r21) / s, (r02 - r20) / s]
    } else {
        let s = 2.0 * (1.0 + r22 - r00 - r11).sqrt();
        [(r02 + r20) / s, (r12 + r21) / s, 0.25 * s, (r10 - r01) / s]
    }
}

fn recompose(d: &Decomposed) -> Mat {
    let [p0, p1, p2, p3] = d.perspective;
    let mut m = [[1.0, 0.0, 0.0, p0], [0.0, 1.0, 0.0, p1], [0.0, 0.0, 1.0, p2], [0.0, 0.0, 0.0, p3]];
    let [tx, ty, tz] = d.translate;
    let [column0, column1, column2, column3] = m;
    let mut moved = column3;
    for (((o, a), b), c) in moved.iter_mut().zip(column0).zip(column1).zip(column2) {
        *o += tx * a + ty * b + tz * c;
    }
    m = [column0, column1, column2, moved];
    m = multiply(&m, &rotation_matrix(d.quaternion));
    let [k0, k1, k2] = d.skew;
    if k2 != 0.0 {
        m = multiply(&m, &[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, k2, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    }
    if k1 != 0.0 {
        m = multiply(&m, &[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [k1, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    }
    if k0 != 0.0 {
        m = multiply(&m, &[[1.0, 0.0, 0.0, 0.0], [k0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    }
    for (column, s) in m.iter_mut().zip(d.scale) {
        *column = column.map(|v| v * s);
    }
    m
}

fn mix_matrices(a: &Mat, b: &Mat, how: Mixing) -> Option<Mat> {
    let (da, db) = (decompose(a)?, decompose(b)?);
    let d = match how {
        Mixing::Interpolate(progress) => Decomposed {
            translate: lerp_all(da.translate, db.translate, progress),
            scale: lerp_all(da.scale, db.scale, progress),
            skew: lerp_all(da.skew, db.skew, progress),
            perspective: lerp_all(da.perspective, db.perspective, progress),
            quaternion: slerp(da.quaternion, db.quaternion, progress),
        },
        Mixing::Accumulate => {
            let add = |x: Vec3, y: Vec3| combine(x, y, 1.0, 1.0);
            let [p0, p1, p2, p3] = da.perspective;
            let [q0, q1, q2, q3] = db.perspective;
            Decomposed {
                translate: add(da.translate, db.translate),
                scale: add(da.scale, db.scale).map(|s| s - 1.0),
                skew: add(da.skew, db.skew),
                perspective: [p0 + q0, p1 + q1, p2 + q2, p3 + q3 - 1.0],
                quaternion: hamilton(da.quaternion, db.quaternion),
            }
        }
    };
    let m = recompose(&d);
    let flat = is_2d(a) && is_2d(b);
    if flat {
        let [[a0, a1, _, _], [b0, b1, _, _], _, [d0, d1, _, _]] = m;
        return Some([[a0, a1, 0.0, 0.0], [b0, b1, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [d0, d1, 0.0, 1.0]]);
    }
    Some(m)
}

fn length_in(l: &ComputedLp, basis: Option<f64>) -> Option<f64> {
    if fixed(l) {
        return Some(f64::from(l.resolve(0.0)));
    }
    basis.map(|b| f64::from(l.resolve(b as f32)))
}

fn fixed(l: &ComputedLp) -> bool {
    match l {
        ComputedLp::Px(_) => true,
        ComputedLp::Percent(p) => *p == 0.0,
        ComputedLp::Mixed { percent, .. } => *percent == 0.0,
        ComputedLp::Tree(..) => false,
    }
}

fn box_free(f: &ComputedFunction) -> bool {
    match f {
        ComputedFunction::Translate(x, y) | ComputedFunction::Translate3d(x, y, _) => fixed(x) && fixed(y),
        ComputedFunction::TranslateX(l) | ComputedFunction::TranslateY(l) => fixed(l),
        ComputedFunction::Mix(_) => false,
        _ => true,
    }
}

fn translation(x: f64, y: f64, z: f64) -> Mat {
    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, y, z, 1.0]]
}

fn scaling(x: f64, y: f64, z: f64) -> Mat {
    [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

const MATRIX_NOISE: f64 = 1e-12;

fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let turn = degrees % 360.0;
    let quarters = turn / 90.0;
    if quarters.fract() == 0.0 {
        return match (quarters as i64).rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    let radians = turn.to_radians();
    (radians.sin(), radians.cos())
}

fn rotation3d(axis: Vec3, degrees: f64) -> Mat {
    let Some([x, y, z]) = normalize3(axis) else {
        return IDENTITY;
    };
    let (s, c) = sin_cos_degrees(degrees);
    let t = 1.0 - c;
    [
        [1.0 - (y * y + z * z) * t, x * y * t + z * s, x * z * t - y * s, 0.0],
        [x * y * t - z * s, 1.0 - (x * x + z * z) * t, y * z * t + x * s, 0.0],
        [x * z * t + y * s, y * z * t - x * s, 1.0 - (x * x + y * y) * t, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn function_matrix(f: &ComputedFunction, frame: Frame) -> Option<Mat> {
    let width = frame.map(|(w, _)| w);
    let height = frame.map(|(_, h)| h);
    let deg = |a: &ComputedAngle| degrees(a).ok();
    let tan = |a: &ComputedAngle| deg(a).map(|d| d.to_radians().tan());
    Some(match f {
        ComputedFunction::Matrix(v) => {
            let [a, b, c, d, e, f] = <[f32; 6]>::try_from(v.as_slice()).ok()?.map(f64::from);
            [[a, b, 0.0, 0.0], [c, d, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [e, f, 0.0, 1.0]]
        }
        ComputedFunction::Matrix3d(v) => {
            let [a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3, d0, d1, d2, d3] = <[f32; 16]>::try_from(v.as_slice()).ok()?.map(f64::from);
            [[a0, a1, a2, a3], [b0, b1, b2, b3], [c0, c1, c2, c3], [d0, d1, d2, d3]]
        }
        ComputedFunction::Translate(x, y) => translation(length_in(x, width)?, length_in(y, height)?, 0.0),
        ComputedFunction::TranslateX(x) => translation(length_in(x, width)?, 0.0, 0.0),
        ComputedFunction::TranslateY(y) => translation(0.0, length_in(y, height)?, 0.0),
        ComputedFunction::TranslateZ(z) => translation(0.0, 0.0, f64::from(*z)),
        ComputedFunction::Translate3d(x, y, z) => translation(length_in(x, width)?, length_in(y, height)?, f64::from(*z)),
        ComputedFunction::Scale(x, y) => scaling(f64::from(*x), f64::from(*y), 1.0),
        ComputedFunction::ScaleX(x) => scaling(f64::from(*x), 1.0, 1.0),
        ComputedFunction::ScaleY(y) => scaling(1.0, f64::from(*y), 1.0),
        ComputedFunction::ScaleZ(z) => scaling(1.0, 1.0, f64::from(*z)),
        ComputedFunction::Scale3d(x, y, z) => scaling(f64::from(*x), f64::from(*y), f64::from(*z)),
        ComputedFunction::Rotate(a) | ComputedFunction::RotateZ(a) => rotation3d(Z_AXIS, deg(a)?),
        ComputedFunction::RotateX(a) => rotation3d([1.0, 0.0, 0.0], deg(a)?),
        ComputedFunction::RotateY(a) => rotation3d([0.0, 1.0, 0.0], deg(a)?),
        ComputedFunction::Rotate3d(x, y, z, a) => rotation3d([*x, *y, *z].map(f64::from), deg(a)?),
        ComputedFunction::Skew(x, y) => skewing(tan(x)?, tan(y)?),
        ComputedFunction::SkewX(x) => skewing(tan(x)?, 0.0),
        ComputedFunction::SkewY(y) => skewing(0.0, tan(y)?),
        ComputedFunction::Perspective(d) => {
            let inverse = d.map_or(0.0, |d| 1.0 / f64::from(d).max(1.0));
            [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -inverse], [0.0, 0.0, 0.0, 1.0]]
        }
        ComputedFunction::Mix(mix) => mix_matrix(mix, frame)?,
    })
}

fn skewing(x: f64, y: f64) -> Mat {
    [[1.0, y, 0.0, 0.0], [x, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

fn list_matrix(list: &[ComputedFunction], frame: Frame) -> Option<Mat> {
    list.iter().try_fold(IDENTITY, |m, f| Some(multiply(&m, &function_matrix(f, frame)?)))
}

fn mix_matrix(mix: &MatrixMix, frame: Frame) -> Option<Mat> {
    let (a, b) = (list_matrix(&mix.from, frame)?, list_matrix(&mix.to, frame)?);
    Some(mix_matrices(&a, &b, mix.how).unwrap_or(match mix.how {
        Mixing::Interpolate(progress) if progress < 0.5 => a,
        Mixing::Interpolate(_) | Mixing::Accumulate => b,
    }))
}

fn matrix_function(m: &Mat) -> Animation<ComputedFunction> {
    let component = |v: &f64| finite(if v.abs() < MATRIX_NOISE { 0.0 } else { *v });
    if is_2d(m) {
        let [[a, b, _, _], [c, d, _, _], _, [e, f, _, _]] = *m;
        return Ok(ComputedFunction::Matrix([a, b, c, d, e, f].iter().map(component).collect::<Animation<_>>()?));
    }
    Ok(ComputedFunction::Matrix3d(m.iter().flatten().map(component).collect::<Animation<_>>()?))
}

impl ToCss for MatrixMix {
    fn to_css(&self, dest: &mut String) {
        match mix_matrix(self, Some((0.0, 0.0))).map(|m| matrix_function(&m)) {
            Some(Ok(f)) => f.to_css(dest),
            _ => dest.push_str("none"),
        }
    }
}

impl ComputedTransform {
    pub fn used_css(&self, width: f32, height: f32) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let m = list_matrix(&self.0, Some((f64::from(width), f64::from(height))))?;
        let mut dest = String::new();
        matrix_function(&m).ok()?.to_css(&mut dest);
        Some(dest)
    }

    pub fn to_matrix(&self, width: f64, height: f64) -> Option<[f64; 16]> {
        let m = list_matrix(&self.0, Some((width, height)))?;
        let mut out = [0.0; 16];
        for (o, v) in out.iter_mut().zip(m.iter().flatten()) {
            *o = if v.is_nan() { 0.0 } else { v.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) };
        }
        Some(out)
    }
}

fn mixing(procedure: Procedure) -> Animation<Mixing> {
    match procedure {
        Procedure::Interpolate { progress } => Ok(Mixing::Interpolate(progress)),
        Procedure::Accumulate { .. } => Ok(Mixing::Accumulate),
        Procedure::Add => Err(NotAnimatable),
    }
}

fn depth_and_weight(list: &[ComputedFunction]) -> (usize, usize) {
    list.iter().fold((0, 0), |(depth, weight), f| match f {
        ComputedFunction::Mix(mix) => {
            let (d0, w0) = depth_and_weight(&mix.from);
            let (d1, w1) = depth_and_weight(&mix.to);
            (depth.max(d0.max(d1).saturating_add(1)), weight.saturating_add(w0).saturating_add(w1).saturating_add(1))
        }
        _ => (depth, weight.saturating_add(1)),
    })
}

fn within_limits(list: Vec<ComputedFunction>) -> Animation<Vec<ComputedFunction>> {
    let (depth, weight) = depth_and_weight(&list);
    if list.len() > limits::TRANSFORM_FUNCTIONS || depth > limits::TRANSFORM_MIX_DEPTH || weight > limits::TRANSFORM_MIX_FUNCTIONS {
        return Err(NotAnimatable);
    }
    Ok(list)
}

fn matrix_mix(from: &[ComputedFunction], to: &[ComputedFunction], procedure: Procedure) -> Animation<ComputedFunction> {
    let how = mixing(procedure)?;
    if from.iter().chain(to).all(box_free) {
        let (a, b) = (list_matrix(from, None).ok_or(NotAnimatable)?, list_matrix(to, None).ok_or(NotAnimatable)?);
        return matrix_function(&mix_matrices(&a, &b, how).ok_or(NotAnimatable)?);
    }
    let zero = Some((0.0, 0.0));
    let (a, b) = (list_matrix(from, zero).ok_or(NotAnimatable)?, list_matrix(to, zero).ok_or(NotAnimatable)?);
    matrix_function(&mix_matrices(&a, &b, how).ok_or(NotAnimatable)?)?;
    Ok(ComputedFunction::Mix(Box::new(MatrixMix { from: from.to_vec(), to: to.to_vec(), how })))
}

fn identity_of(f: &ComputedFunction) -> ComputedFunction {
    let zero = || ComputedLp::Px(0.0);
    let none = || ComputedAngle::Deg(0.0);
    match f {
        ComputedFunction::Translate(..) => ComputedFunction::Translate(zero(), zero()),
        ComputedFunction::TranslateX(_) => ComputedFunction::TranslateX(zero()),
        ComputedFunction::TranslateY(_) => ComputedFunction::TranslateY(zero()),
        ComputedFunction::TranslateZ(_) => ComputedFunction::TranslateZ(0.0),
        ComputedFunction::Translate3d(..) => ComputedFunction::Translate3d(zero(), zero(), 0.0),
        ComputedFunction::Scale(..) => ComputedFunction::Scale(1.0, 1.0),
        ComputedFunction::ScaleX(_) => ComputedFunction::ScaleX(1.0),
        ComputedFunction::ScaleY(_) => ComputedFunction::ScaleY(1.0),
        ComputedFunction::ScaleZ(_) => ComputedFunction::ScaleZ(1.0),
        ComputedFunction::Scale3d(..) => ComputedFunction::Scale3d(1.0, 1.0, 1.0),
        ComputedFunction::Rotate(_) => ComputedFunction::Rotate(none()),
        ComputedFunction::RotateX(_) => ComputedFunction::RotateX(none()),
        ComputedFunction::RotateY(_) => ComputedFunction::RotateY(none()),
        ComputedFunction::RotateZ(_) => ComputedFunction::RotateZ(none()),
        ComputedFunction::Rotate3d(x, y, z, _) => ComputedFunction::Rotate3d(*x, *y, *z, none()),
        ComputedFunction::Skew(..) => ComputedFunction::Skew(none(), none()),
        ComputedFunction::SkewX(_) => ComputedFunction::SkewX(none()),
        ComputedFunction::SkewY(_) => ComputedFunction::SkewY(none()),
        ComputedFunction::Perspective(_) => ComputedFunction::Perspective(None),
        ComputedFunction::Matrix(_) => ComputedFunction::Matrix(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        ComputedFunction::Matrix3d(_) | ComputedFunction::Mix(_) => ComputedFunction::Matrix3d(IDENTITY.iter().flatten().map(|v| *v as f32).collect()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Translate,
    Scale,
    Rotate,
    Skew,
    Perspective,
    Matrix,
}

fn family(f: &ComputedFunction) -> Family {
    match f {
        ComputedFunction::Translate(..)
        | ComputedFunction::TranslateX(_)
        | ComputedFunction::TranslateY(_)
        | ComputedFunction::TranslateZ(_)
        | ComputedFunction::Translate3d(..) => Family::Translate,
        ComputedFunction::Scale(..)
        | ComputedFunction::ScaleX(_)
        | ComputedFunction::ScaleY(_)
        | ComputedFunction::ScaleZ(_)
        | ComputedFunction::Scale3d(..) => Family::Scale,
        ComputedFunction::Rotate(_)
        | ComputedFunction::RotateX(_)
        | ComputedFunction::RotateY(_)
        | ComputedFunction::RotateZ(_)
        | ComputedFunction::Rotate3d(..) => Family::Rotate,
        ComputedFunction::Skew(..) | ComputedFunction::SkewX(_) | ComputedFunction::SkewY(_) => Family::Skew,
        ComputedFunction::Perspective(_) => Family::Perspective,
        ComputedFunction::Matrix(_) | ComputedFunction::Matrix3d(_) | ComputedFunction::Mix(_) => Family::Matrix,
    }
}

fn is_3d(f: &ComputedFunction) -> bool {
    !matches!(
        f,
        ComputedFunction::Translate(..)
            | ComputedFunction::TranslateX(_)
            | ComputedFunction::TranslateY(_)
            | ComputedFunction::Scale(..)
            | ComputedFunction::ScaleX(_)
            | ComputedFunction::ScaleY(_)
            | ComputedFunction::Rotate(_)
            | ComputedFunction::Skew(..)
            | ComputedFunction::SkewX(_)
            | ComputedFunction::SkewY(_)
            | ComputedFunction::Matrix(_)
    )
}

fn translate3(f: &ComputedFunction) -> (ComputedLp, ComputedLp, f32) {
    let zero = || ComputedLp::Px(0.0);
    match f {
        ComputedFunction::Translate(x, y) => (x.clone(), y.clone(), 0.0),
        ComputedFunction::TranslateX(x) => (x.clone(), zero(), 0.0),
        ComputedFunction::TranslateY(y) => (zero(), y.clone(), 0.0),
        ComputedFunction::TranslateZ(z) => (zero(), zero(), *z),
        ComputedFunction::Translate3d(x, y, z) => (x.clone(), y.clone(), *z),
        _ => (zero(), zero(), 0.0),
    }
}

fn scale3(f: &ComputedFunction) -> Vec3 {
    let [x, y, z] = match f {
        ComputedFunction::Scale(x, y) => [*x, *y, 1.0],
        ComputedFunction::ScaleX(x) => [*x, 1.0, 1.0],
        ComputedFunction::ScaleY(y) => [1.0, *y, 1.0],
        ComputedFunction::ScaleZ(z) => [1.0, 1.0, *z],
        ComputedFunction::Scale3d(x, y, z) => [*x, *y, *z],
        _ => [1.0, 1.0, 1.0],
    };
    [x, y, z].map(f64::from)
}

fn rotate3(f: &ComputedFunction) -> Animation<(Vec3, f64)> {
    match f {
        ComputedFunction::Rotate(a) | ComputedFunction::RotateZ(a) => Ok((Z_AXIS, degrees(a)?)),
        ComputedFunction::RotateX(a) => Ok(([1.0, 0.0, 0.0], degrees(a)?)),
        ComputedFunction::RotateY(a) => Ok(([0.0, 1.0, 0.0], degrees(a)?)),
        ComputedFunction::Rotate3d(x, y, z, a) => Ok((normalize3([*x, *y, *z].map(f64::from)).ok_or(NotAnimatable)?, degrees(a)?)),
        _ => Err(NotAnimatable),
    }
}

fn skew2(f: &ComputedFunction) -> Animation<(f64, f64)> {
    match f {
        ComputedFunction::Skew(x, y) => Ok((degrees(x)?, degrees(y)?)),
        ComputedFunction::SkewX(x) => Ok((degrees(x)?, 0.0)),
        ComputedFunction::SkewY(y) => Ok((0.0, degrees(y)?)),
        _ => Err(NotAnimatable),
    }
}

fn deg(v: f64) -> Animation<ComputedAngle> {
    Ok(ComputedAngle::Deg(finite_wide(v)?))
}

fn pair(a: &ComputedFunction, b: &ComputedFunction, procedure: Procedure, cx: &AnimateContext) -> Animation<Option<ComputedFunction>> {
    use ComputedFunction as F;
    let kind = family(a);
    if kind != family(b) {
        return Ok(None);
    }
    let same = std::mem::discriminant(a) == std::mem::discriminant(b);
    let flat = !is_3d(a) && !is_3d(b);
    Ok(Some(match kind {
        Family::Translate => {
            let ((ax, ay, az), (bx, by, bz)) = (translate3(a), translate3(b));
            let (x, y, z) = (ax.lerp(&bx, procedure, cx)?, ay.lerp(&by, procedure, cx)?, number(az, bz, procedure, cx)?);
            match a {
                F::TranslateX(_) if same => F::TranslateX(x),
                F::TranslateY(_) if same => F::TranslateY(y),
                F::TranslateZ(_) if same => F::TranslateZ(z),
                _ if flat => F::Translate(x, y),
                _ => F::Translate3d(x, y, z),
            }
        }
        Family::Scale => {
            let ([ax, ay, az], [bx, by, bz]) = (scale3(a), scale3(b));
            let [x, y, z] = [mix_factor(ax, bx, procedure), mix_factor(ay, by, procedure), mix_factor(az, bz, procedure)];
            match a {
                F::ScaleX(_) if same => F::ScaleX(finite(x)?),
                F::ScaleY(_) if same => F::ScaleY(finite(y)?),
                F::ScaleZ(_) if same => F::ScaleZ(finite(z)?),
                _ if flat => F::Scale(finite(x)?, finite(y)?),
                _ => F::Scale3d(finite(x)?, finite(y)?, finite(z)?),
            }
        }
        Family::Rotate => {
            let ((a_axis, a_deg), (b_axis, b_deg)) = (rotate3(a)?, rotate3(b)?);
            match a {
                F::Rotate(_) if same => F::Rotate(deg(mix(a_deg, b_deg, procedure))?),
                F::RotateX(_) if same => F::RotateX(deg(mix(a_deg, b_deg, procedure))?),
                F::RotateY(_) if same => F::RotateY(deg(mix(a_deg, b_deg, procedure))?),
                F::RotateZ(_) if same => F::RotateZ(deg(mix(a_deg, b_deg, procedure))?),
                _ => {
                    let ([x, y, z], angle) = rotation(a_axis, a_deg, b_axis, b_deg, procedure);
                    F::Rotate3d(finite(x)?, finite(y)?, finite(z)?, deg(angle)?)
                }
            }
        }
        // skewX(), skewY() and skew() do not share a primitive: only the same function pairs up and anything else
        // goes to the matrix, as in all three browsers (transform-interpolation-verify-reftests.html).
        Family::Skew if !same => return Ok(None),
        Family::Skew => {
            let ((ax, ay), (bx, by)) = (skew2(a)?, skew2(b)?);
            let (x, y) = (mix(ax, bx, procedure), mix(ay, by, procedure));
            match a {
                F::SkewX(_) if same => F::SkewX(deg(x)?),
                F::SkewY(_) if same => F::SkewY(deg(y)?),
                _ => F::Skew(deg(x)?, deg(y)?),
            }
        }
        Family::Perspective => {
            let inverse = |f: &ComputedFunction| match f {
                F::Perspective(Some(d)) => 1.0 / f64::from(*d).max(1.0),
                _ => 0.0,
            };
            let r = mix(inverse(a), inverse(b), procedure);
            if !r.is_finite() {
                return Err(NotAnimatable);
            }
            F::Perspective(if r > 0.0 { Some(finite(1.0 / r)?) } else { None })
        }
        Family::Matrix => matrix_mix(std::slice::from_ref(a), std::slice::from_ref(b), procedure)?,
    }))
}

fn mix_lists(a: &[ComputedFunction], b: &[ComputedFunction], procedure: Procedure, cx: &AnimateContext) -> Animation<Vec<ComputedFunction>> {
    let mut out = Vec::with_capacity(a.len().max(b.len()));
    for i in 0..a.len().max(b.len()) {
        let (fa, fb) = match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => (Cow::Borrowed(x), Cow::Borrowed(y)),
            (Some(x), None) => (Cow::Borrowed(x), Cow::Owned(identity_of(x))),
            (None, Some(y)) => (Cow::Owned(identity_of(y)), Cow::Borrowed(y)),
            (None, None) => break,
        };
        if let Some(f) = pair(&fa, &fb, procedure, cx)? {
            out.push(f);
            continue;
        }
        out.push(matrix_mix(a.get(i..).unwrap_or_default(), b.get(i..).unwrap_or_default(), procedure)?);
        break;
    }
    within_limits(out)
}

impl Animated for super::super::Transform {
    fn animate(a: &ComputedTransform, b: &ComputedTransform, procedure: Procedure, cx: &AnimateContext) -> Animation<ComputedTransform> {
        let cx = cx.with(Bound::All);
        match procedure {
            Procedure::Add => Ok(TransformOf(within_limits(a.0.iter().chain(&b.0).cloned().collect())?)),
            Procedure::Interpolate { .. } | Procedure::Accumulate { .. } => Ok(TransformOf(mix_lists(&a.0, &b.0, procedure, &cx)?)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Device, ToCss};

    fn rotate(axis: ComputedRotateAxis, deg: f32) -> ComputedRotate {
        ComputedRotate::Around(axis, ComputedAngle::Deg(deg.into()))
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
        assert_close(&sample(&a, &b, 0.25), "y 25deg");
        assert_close(&sample(&a, &b, 2.0), "y 200deg");
    }

    #[test]
    fn rotate_keeps_a_common_axis() {
        let (a, b) = (rotate(ComputedRotateAxis::X, 0.0), rotate(ComputedRotateAxis::Y, 10.0));
        assert_eq!(sample(&a, &b, -1.0), "y -10deg");
        assert_close(&sample(&ComputedRotate::None, &rotate(vector(7.0, -8.0, 9.0), 360.0), 0.0), "0.5 -0.57 0.65 0deg");
    }
    fn parse_transform(text: &str) -> ComputedTransform {
        let device = Device::default();
        let cx = crate::style::root_context(&device);
        let mut parser = cssparser::Parser::new(text);
        let value = <crate::values::Transform as crate::values::Parse>::parse(&mut parser).unwrap();
        crate::values::ToComputed::to_computed(&value, &cx)
    }

    fn sampled(from: &str, to: &str, procedure: Procedure) -> Animation<ComputedTransform> {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        crate::values::Transform::animate(&parse_transform(from), &parse_transform(to), procedure, &cx)
    }

    fn at(from: &str, to: &str, progress: f64) -> ComputedTransform {
        sampled(from, to, Procedure::Interpolate { progress }).unwrap()
    }

    fn css(t: &ComputedTransform) -> String {
        let mut out = String::new();
        t.to_css(&mut out);
        out
    }

    fn assert_matrix(actual: &ComputedTransform, expected: &str) {
        let (a, e) = (actual.to_matrix(100.0, 200.0).unwrap(), parse_transform(expected).to_matrix(100.0, 200.0).unwrap());
        let close = a.iter().zip(e).all(|(x, y)| (x - y).abs() <= 0.01 * y.abs().max(1.0));
        assert!(close, "{} gave {a:?}, expected {expected} = {e:?}", css(actual));
    }

    #[test]
    fn matrices_interpolate_like_the_browsers() {
        let (a, b) = ("matrix(1, 0, 0, 1, 0, -6)", "matrix(0, 7, -1, 0, 6, 0)");
        let (cos30, sin30) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        assert_matrix(&at(a, b, -1.0), "matrix(0, 5, 1, 0, -6, -12)");
        assert_matrix(&at(a, b, 1.0 / 3.0), &format!("matrix({}, {}, -{sin30}, {cos30}, 2, -4)", 3.0 * cos30, 3.0 * sin30));
        let (a, b) = ("matrix(1, 0, 0, 7, 0, 0)", "matrix(7, 0, 1, 1, 0, 0)");
        assert_matrix(&at(a, b, -1.0), "matrix(-5, 0, -13, 13, 0, 0)");
        assert_matrix(&at(a, b, 1.0 / 3.0), "matrix(3, 0, 1.6667, 5, 0, 0)");
        assert_matrix(&at(a, b, 2.0), "matrix(13, 0, -10, -5, 0, 0)");
        let (a, b) = ("none", "matrix(7, 0, 2, 2, 6, 0)");
        assert_matrix(&at(a, b, -1.0), "matrix(-5, 0, 0, 0, -6, 0)");
        assert_matrix(&at(a, b, 0.25), "matrix(2.5, 0, 0.31, 1.25, 1.5, 0)");
        assert_matrix(&at(a, b, 2.0), "matrix(13, 0, 6, 3, 12, 0)");
        let (a, b) = ("matrix(1, 0.36, 0, 1, 200, 200)", "matrix(1, 0, 0, 1, 200, 200)");
        assert_matrix(&at(a, b, -1.0), "matrix(0.87, 0.72, -0.07, 1.08, 200, 200)");
        assert_matrix(&at(a, b, 0.5), "matrix(1.02, 0.18, 0.01, 0.99, 200, 200)");
        assert_matrix(&at(a, b, 2.0), "matrix(0.88, -0.32, 0, 1.13, 200, 200)");
        assert_eq!(css(&at("matrix(3, 0, 0, 5, 0, -6)", "none", 0.5)), "matrix(2, 0, 0, 3, 0, -3)");
    }

    #[test]
    fn matrices_with_perspective_interpolate_like_the_browsers() {
        let a = "matrix3d(0, 0.6875, -0.625, 0.3125, -0.6666666666666665, -1, 0.8333333333333334, 0.125, -0.6666666666666665, 0, 0.5, 1.0625, -1.1875, -0.0625, 1.3125, 1)";
        let b = "matrix3d(0.571428571428571, -0.625, -0.8333333333333346, -0.66666666666669, 0.5, -0.1875, -0.8125, 0.3125, 0.34375, -1, 0.8333333333333327, 1.34375, -1.34375, 1, -0.9375, 1)";
        assert_matrix(
            &at("none", a, 0.25),
            "matrix3d(0.9041890962319094, 0.3522701519297133, -0.15240204298176957, -0.1428256720529315, -0.7579798772527586, 0.6803606288839232, -0.05133336076757235, 0.37904689530895724, -0.1957679784745485, 0.38554138029509327, 0.8226186974340638, 0.3370288143441876, -0.296875, -0.015625, 0.328125, 0.5930529142680923)",
        );
        assert_matrix(
            &at("none", a, 2.0),
            "matrix3d(-0.5844534449366048, -0.42278005999296053, -0.4650580659922564, -0.6817595809063256, 0.9156938760088464, 0.3851647027225889, 0.9244443507516923, 0.7218225020358241, -0.0803568793574344, 0.1719974850210706, -0.49676609633513097, -0.25968177786904373, -2.375, -0.125, 2.625, 5.340768914473685)",
        );
        assert_matrix(
            &at(a, b, 0.75),
            "matrix3d(0.6861191524977764, -0.18025672746204927, -0.8710297237546482, 0.6072134247444672, 0.2819931018922366, 0.27778974607679663, -0.6540128246146626, 0.5063632314069845, 0.5509562084361049, -0.3215202993119732, 0.5459062603735321, 2.8697154005492105, -1.3046875, 0.734375, -0.375, 1.6470169329910096)",
        );
        assert_matrix(
            &at(a, b, -1.0),
            "matrix3d(-0.6299594065765657, -0.10825090106268696, -0.20133311671001855, 5.485724217214554, 6.358051978686152, 0.16496896269344588, 1.5760051143537075, -54.21568355620423, 0.7106057459805782, -1.1596356050622005, -0.11495342545397585, -4.913752963990824, -1.03125, -1.125, 3.5625, -5.901513951904114)",
        );
        let c = "matrix3d(1.0806046117362795, 0, -1.682941969615793, 0, 0, 3, 0, 0, 3.365883939231586, 0, 2.161209223472559, 0, 0, 0, 0, 1)";
        assert_matrix(
            &at("none", c, 0.75),
            "matrix3d(1.2804555205291865, 0, -1.1928678300408346, 0, 0, 2.5, 0, 0, 2.215325970075836, 0, 2.377988823839918, 0, 0, 0, 0, 1)",
        );
        assert_matrix(&at("none", c, -1.0), "matrix3d(0, 0, 0, 0, 0, -1, 0, 0, 1.682941969615793, 0, -1.0806046117362795, 0, 0, 0, 0, 1)");
    }

    #[test]
    fn decomposition_round_trips() {
        for text in [
            "matrix3d(0, 0.6875, -0.625, 0.3125, -0.6666666666666665, -1, 0.8333333333333334, 0.125, -0.6666666666666665, 0, 0.5, 1.0625, -1.1875, -0.0625, 1.3125, 1)",
            "translate3d(10px, -20px, 30px) rotate3d(1, 2, 3, 70deg) skew(10deg, 20deg) scale3d(2, -3, 0.5) perspective(300px)",
            "matrix(-1, 0.5, 2, 3, 4, 5)",
        ] {
            let m = list_matrix(&parse_transform(text).0, None).unwrap();
            let back = recompose(&decompose(&m).unwrap());
            let close = m.iter().flatten().zip(back.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-9);
            assert!(close, "{text}: {m:?} came back as {back:?}");
        }
        assert!(decompose(&list_matrix(&parse_transform("scale(0)").0, None).unwrap()).is_none());
    }

    #[test]
    fn a_function_with_no_partner_starts_from_its_identity() {
        for (to, middle) in [
            ("translateX(10px)", "translateX(5px)"),
            ("translateY(10%)", "translateY(5%)"),
            ("translateZ(10px)", "translateZ(5px)"),
            ("translate(10px, 20px)", "translate(5px, 10px)"),
            ("translate3d(10px, 20px, 30px)", "translate3d(5px, 10px, 15px)"),
            ("scale(3)", "scale(2)"),
            ("scaleX(3)", "scaleX(2)"),
            ("scaleY(3)", "scaleY(2)"),
            ("scaleZ(3)", "scaleZ(2)"),
            ("scale3d(3, 5, 7)", "scale3d(2, 3, 4)"),
            ("rotate(90deg)", "rotate(45deg)"),
            ("rotateX(90deg)", "rotateX(45deg)"),
            ("rotateY(90deg)", "rotateY(45deg)"),
            ("rotateZ(90deg)", "rotateZ(45deg)"),
            ("rotate3d(1, 1, 0, 90deg)", "rotate3d(1, 1, 0, 45deg)"),
            ("skew(40deg, 20deg)", "skew(20deg, 10deg)"),
            ("skewX(40deg)", "skewX(20deg)"),
            ("skewY(40deg)", "skewY(20deg)"),
            ("perspective(100px)", "perspective(200px)"),
            ("matrix(1, 0, 0, 1, 10, 20)", "matrix(1, 0, 0, 1, 5, 10)"),
        ] {
            assert_matrix(&at("none", to, 0.5), middle);
            assert_matrix(&at(to, "none", 0.5), middle);
            assert_matrix(&at("translateX(4px)", &format!("translateX(4px) {to}"), 0.5), &format!("translateX(4px) {middle}"));
        }
    }

    #[test]
    fn matching_functions_interpolate_as_primitives() {
        assert_eq!(css(&at("translateX(10px)", "translateY(20px)", 0.5)), "translate(5px, 10px)");
        assert_eq!(css(&at("translateX(10px)", "translateZ(20px)", 0.5)), "translate3d(5px, 0px, 10px)");
        assert_eq!(css(&at("none", "rotate(180deg)", 0.25)), "rotate(45deg)");
        assert_eq!(css(&at("scale(2) rotate(30deg)", "none", 0.5)), "scale(1.5) rotate(15deg)");
        let (t10, t20) = (10f64.to_radians().tan(), 20f64.to_radians().tan());
        let as_matrices = at(&format!("matrix(1, 0, {t10}, 1, 0, 0)"), &format!("matrix(1, {t10}, {t20}, 1, 0, 0)"), 0.5);
        assert_matrix(&at("skewX(10deg)", "skew(20deg, 10deg)", 0.5), &css(&as_matrices));
        assert_eq!(css(&at("rotate(0deg) scale(1) translate(20px)", "rotate(270deg) translate(10px) scale(2)", 0.0)), "rotate(0deg) matrix(1, 0, 0, 1, 20, 0)");
        assert_matrix(&at("rotateY(360deg)", "rotateX(720deg)", 0.5), "matrix(1, 0, 0, 1, 0, 0)");
    }

    #[test]
    fn perspective_interpolates_its_inverse() {
        assert_close(&css(&at("perspective(400px)", "perspective(500px)", 0.5)), "perspective(444.444px)");
        assert_eq!(css(&at("perspective(none)", "perspective(500px)", 0.5)), "perspective(1000px)");
        assert_eq!(css(&at("perspective(none)", "perspective(500px)", -1.0)), "perspective(none)");
        assert_eq!(css(&at("scaleZ(2)", "scaleZ(2) perspective(500px)", 2.0)), "scaleZ(2) perspective(250px)");
    }

    #[test]
    fn percentages_in_the_matrix_part_wait_for_the_box() {
        let t = at("translate(50%, 10px) rotate(30deg)", "scale(2) translate(10%)", 0.5);
        assert!(matches!(t.0.as_slice(), [ComputedFunction::Mix(_)]), "{}", css(&t));
        let resolved = at("translate(50px, 10px) rotate(30deg)", "scale(2) translate(10px)", 0.5);
        let matrix = |t: &ComputedTransform, w: f64| t.to_matrix(w, 200.0).unwrap().map(|v| v as f32);
        assert_eq!(matrix(&t, 100.0), matrix(&resolved, 100.0));
        let wider = at("translate(150px, 10px) rotate(30deg)", "scale(2) translate(30px)", 0.5);
        assert_eq!(matrix(&t, 300.0), matrix(&wider, 300.0));
        assert_eq!(css(&at("translate(50%) rotate(30deg)", "translate(10%) rotate(60deg)", 0.5)), "translate(30%) rotate(45deg)");
        assert_eq!(css(&at("translate(50%) rotate(30deg)", "scale(2)", 0.0)), css(&at("translate(0px) rotate(30deg)", "scale(2)", 0.0)));
    }

    #[test]
    fn accumulation_follows_the_decomposition() {
        let accumulate = |a: &str, b: &str| sampled(a, b, Procedure::Accumulate { count: 1 }).unwrap();
        assert_matrix(&accumulate("matrix(0, 1, -1, 0, 100, 0)", "matrix(1, 0, 0, 1, 100, 0)"), "matrix(0, 1, -1, 0, 200, 0)");
        assert_eq!(css(&accumulate("scaleX(2)", "scaleX(3)")), "scaleX(4)");
        assert_eq!(css(&accumulate("perspective(10px)", "perspective(10px)")), "perspective(5px)");
        assert_matrix(&accumulate("rotateX(45deg)", "rotateY(30deg)"), "rotateX(45deg) rotateY(30deg)");
        assert_matrix(&accumulate("rotate(45deg) skew(10deg, 20deg)", "rotate(45deg)"), "rotate(90deg) skew(10deg, 20deg)");
        let underlying = "matrix3d(0.8535534, 0.1464466, -0.5, 0, 0.1464466, 0.8535534, 0.5, 0, 0.5, -0.5, 0.7071068, 0, 100, 0, 0, 1)";
        assert_matrix(&accumulate(underlying, "translateX(100px)"), "translateX(200px) rotate3d(1, 1, 0, 45deg)");
    }

    #[test]
    fn singular_matrices_do_not_interpolate() {
        assert!(sampled("matrix(1, 1, 0, 0, 0, 100)", "matrix(1, 0, 0, 1, 200, 0)", Procedure::Interpolate { progress: 0.5 }).is_err());
        assert!(sampled("scale(0) translate(10%)", "rotate(20deg)", Procedure::Interpolate { progress: 0.5 }).is_err());
        assert_eq!(css(&sampled("matrix(1, 1, 0, 0, 0, 100)", "translateX(10px)", Procedure::Add).unwrap()), "matrix(1, 1, 0, 0, 0, 100) translateX(10px)");
    }

    #[test]
    fn growth_is_capped() {
        let long = vec!["rotate(1deg)"; 600].join(" ");
        assert!(sampled(&long, &long, Procedure::Add).is_err());
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let mut value = parse_transform("translate(10%)");
        let other = parse_transform("rotate(10deg)");
        let mut depth = 0;
        while let Ok(next) = crate::values::Transform::animate(&value, &other, Procedure::Interpolate { progress: 0.5 }, &cx) {
            value = next;
            depth += 1;
            assert!(depth <= limits::TRANSFORM_MIX_DEPTH);
        }
        assert_eq!(depth, limits::TRANSFORM_MIX_DEPTH);
    }

    #[test]
    fn progress_that_is_not_finite_does_not_interpolate() {
        for progress in [f64::NAN, 1e300, f64::INFINITY] {
            let procedure = Procedure::Interpolate { progress };
            assert!(sampled("translate(50%) rotate(30deg)", "scale(2)", procedure).is_err(), "{progress}");
            assert!(sampled("matrix(1, 0, 0, 1, 10, 0)", "matrix(2, 0, 0, 2, 0, 0)", procedure).is_err(), "{progress}");
            assert!(sampled("rotate(10deg) translate(10%)", "rotate(20deg) translate(20%)", procedure).is_err(), "{progress}");
        }
        assert!(sampled("perspective(100px)", "perspective(200px)", Procedure::Interpolate { progress: f64::NAN }).is_err());
        assert_eq!(css(&at("perspective(100px)", "perspective(200px)", 1e300)), "perspective(none)");
    }

    #[test]
    fn lists_match_like_list_interpolation_html() {
        let cases = [
            ("none", "translate(200px) rotate(720deg)", "translate(50px) rotate(180deg)"),
            ("translate(200px) rotate(720deg)", "none", "translate(150px) rotate(540deg)"),
            ("translate(100px)", "translate(200px) rotate(720deg)", "translate(125px) rotate(180deg)"),
            ("translate(100px) rotate(720deg)", "translate(200px)", "translate(125px) rotate(540deg)"),
            (
                "scale(2) rotate(360deg) translate(100px) matrix(1, 0, 0, 1, 100, 0) skew(0deg)",
                "scale(3) rotate(1080deg) translate(200px) matrix(1, 0, 0, 1, 0, 200) skew(720deg)",
                "scale(2.25) rotate(540deg) translate(125px) matrix(1, 0, 0, 1, 75, 50) skew(180deg)",
            ),
            (
                "translateX(100px) scaleX(3) translate(500px) scale(2)",
                "translateY(200px) scale(5) translateX(100px) scaleY(3)",
                "translate(75px, 50px) scale(3.5, 2) translate(400px, 0px) scale(1.75, 2.25)",
            ),
            ("rotateX(90deg) translateX(100px)", "rotate3d(50, 0, 0, 180deg) translateY(200px)", "rotateX(112.5deg) translate(75px, 50px)"),
            ("rotateX(90deg) translateX(100px)", "rotateY(0deg) translateY(200px)", "rotateX(67.5deg) translate(75px, 50px)"),
            ("rotate3d(1, 1, 1, -60deg) translateX(100px)", "rotate3d(2, 2, 2, 60deg) translateY(200px)", "rotate3d(1, 1, 1, -30deg) translate(75px, 50px)"),
            ("rotate3d(1, 0, 0, 360deg) translateX(100px)", "rotate3d(0, 1, 0, -720deg) translateY(200px)", "rotate3d(0, 0, 1, 0deg) translate(75px, 50px)"),
            ("rotate(0deg) translate(100px)", "rotate(720deg) scale(2) translate(200px)", "rotate(180deg) matrix(1.25, 0, 0, 1.25, 175, 0)"),
            ("scale(2) rotate(0deg) translate(100px)", "rotate(720deg) scale(2) translate(200px)", "matrix(2, 0, 0, 2, 250, 0)"),
            ("scale(2) rotate(0deg)", "rotate(720deg) scale(2) translate(200px)", "matrix(2, 0, 0, 2, 100, 0)"),
            ("rotate(0deg) scaleX(1)", "rotate(720deg) translateX(0px) scaleX(2)", "rotate(180deg) matrix(1.25, 0, 0, 1, 0, 0)"),
            ("rotate(720deg) translateX(0px) scaleX(2)", "rotate(0deg) scaleX(1)", "rotate(540deg) matrix(1.75, 0, 0, 1, 0, 0)"),
            ("scaleX(-3) scaleY(2)", "scaleY(-3) translateX(0px) scaleX(2)", "scale(-2, 0) matrix(1.25, 0, 0, 1.75, 0, 0)"),
            ("scaleY(-3) translateX(0px) scaleX(2)", "scaleX(-3) scaleY(2)", "scale(0, -2) matrix(1.75, 0, 0, 1.25, 0, 0)"),
            ("scaleY(-3) translateX(0px)", "scaleX(-3) scaleY(2)", "scale(0, -2) matrix(1, 0, 0, 1.25, 0, 0)"),
        ];
        for (from, to, expected) in cases {
            assert_matrix(&at(from, to, 0.25), expected);
        }
        assert_eq!(css(&at("none", "none", 0.25)), "none");
        assert_eq!(
            css(&at("rotate(0deg) translate(100px)", "rotate(720deg) scale(2) translate(200px)", 0.25)),
            "rotate(180deg) matrix(1.25, 0, 0, 1.25, 175, 0)"
        );
        assert_close(&css(&at("rotate3d(1, 1, 1, -60deg)", "rotate3d(2, 2, 2, 60deg)", 0.25)), "rotate3d(0.57735, 0.57735, 0.57735, -30deg)");
    }

    fn assert_flat(t: &ComputedTransform) {
        let m = t.to_matrix(0.0, 0.0).unwrap();
        let flat = [2, 3, 6, 7, 8, 9, 11, 14].iter().all(|&i| m[i] == 0.0) && m[10] == 1.0 && m[15] == 1.0;
        assert!(flat, "{} gave a 3D matrix {m:?}", css(t));
    }

    #[test]
    fn interpolated_angles_match_the_written_angle_near_an_asymptote() {
        for (progress, written) in [(-1.0, "skewX(0rad)"), (0.25, "skewX(12.5rad)"), (0.75, "skewX(17.5rad)"), (2.0, "skewX(30rad)")] {
            let (a, e) = (at("skewX(10rad)", "skewX(20rad)", progress).to_matrix(0.0, 0.0).unwrap(), parse_transform(written).to_matrix(0.0, 0.0).unwrap());
            assert!((a[4] - e[4]).abs() <= 1e-5, "{progress}: {} vs {}", a[4], e[4]);
        }
        assert!((parse_transform("skewX(30rad)").to_matrix(0.0, 0.0).unwrap()[4] - 30f64.tan()).abs() <= 1e-5);
    }

    #[test]
    fn a_whole_turn_adds_no_axis_noise() {
        let mid = at("rotateX(360deg)", "rotateZ(90deg)", 0.5);
        assert_matrix(&mid, "matrix(0.707107, 0.707107, -0.707107, 0.707107, 0, 0)");
        assert_flat(&mid);
        assert_flat(&parse_transform("rotate3d(1, 0, 0, 720deg)"));
        let back = at("rotate(45deg)", "rotate3d(0, 0, -1, 45deg)", 0.5);
        assert_matrix(&back, "matrix(1, 0, 0, 1, 0, 0)");
        assert_flat(&back);
    }

    #[test]
    fn different_skews_go_to_the_matrix() {
        let mid = at("skewX(0deg) rotate(0deg)", "skewY(0deg) rotate(360deg)", 0.5);
        assert_matrix(&mid, "matrix(1, 0, 0, 1, 0, 0)");
        assert_flat(&mid);
        assert_matrix(&at("skewX(0deg) rotate(0deg)", "skewX(0deg) rotate(360deg)", 0.5), "matrix(-1, 0, 0, -1, 0, 0)");
        assert_eq!(css(&at("skew(60deg, 0deg)", "skew(0deg, 60deg)", 0.5)), "skew(30deg, 30deg)");
        let sum = sampled("skewX(45deg)", "skewY(45deg)", Procedure::Accumulate { count: 1 }).unwrap();
        assert_matrix(&sum, "matrix(1, 1, 0.5, 1.5, 0, 0)");
        let device = Device::default();
        let held = crate::values::Transform::animate(&sum, &sum, Procedure::Interpolate { progress: 0.5 }, &AnimateContext::new(&device)).unwrap();
        assert_matrix(&held, "matrix(1, 1, 0.5, 1.5, 0, 0)");
    }
}
