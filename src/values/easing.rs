use super::animation::{ComputedEasing, StepPosition};

const NEWTON_STEPS: usize = 8;
const BISECTION_STEPS: usize = 64;
const X_TOLERANCE: f64 = 1e-12;
const FLAT_SLOPE: f64 = 1e-12;

const EASE: (f64, f64, f64, f64) = (0.25, 0.1, 0.25, 1.0);
const EASE_IN: (f64, f64, f64, f64) = (0.42, 0.0, 1.0, 1.0);
const EASE_OUT: (f64, f64, f64, f64) = (0.0, 0.0, 0.58, 1.0);
const EASE_IN_OUT: (f64, f64, f64, f64) = (0.42, 0.0, 0.58, 1.0);

impl ComputedEasing {
    pub fn apply(&self, input_progress: f64, before_flag: bool) -> f64 {
        let input = if input_progress.is_nan() { 0.0 } else { input_progress };
        let output = match self {
            ComputedEasing::Linear => input,
            ComputedEasing::Ease => cubic_bezier(EASE, input),
            ComputedEasing::EaseIn => cubic_bezier(EASE_IN, input),
            ComputedEasing::EaseOut => cubic_bezier(EASE_OUT, input),
            ComputedEasing::EaseInOut => cubic_bezier(EASE_IN_OUT, input),
            ComputedEasing::CubicBezier(x1, y1, x2, y2) => cubic_bezier((f64::from(*x1), f64::from(*y1), f64::from(*x2), f64::from(*y2)), input),
            ComputedEasing::Steps(count, position) => steps(*count, *position, input, before_flag),
            ComputedEasing::LinearFunction(points) => linear(points, input, before_flag),
        };
        if output.is_nan() { 0.0 } else { output.clamp(f64::MIN, f64::MAX) }
    }
}

fn line_through(x0: f64, y0: f64, slope: f64, x: f64) -> f64 {
    if slope == 0.0 { y0 } else { y0 + slope * (x - x0) }
}

struct Polynomial {
    a: f64,
    b: f64,
    c: f64,
}

impl Polynomial {
    fn new(p1: f64, p2: f64) -> Polynomial {
        let c = 3.0 * p1;
        let b = 3.0 * (p2 - p1) - c;
        Polynomial { a: 1.0 - c - b, b, c }
    }

    fn at(&self, t: f64) -> f64 {
        ((self.a * t + self.b) * t + self.c) * t
    }

    fn slope(&self, t: f64) -> f64 {
        (3.0 * self.a * t + 2.0 * self.b) * t + self.c
    }
}

fn solve_t(x: &Polynomial, input: f64) -> f64 {
    let mut t = input;
    for _ in 0..NEWTON_STEPS {
        let error = x.at(t) - input;
        if error.abs() < X_TOLERANCE && (0.0..=1.0).contains(&t) {
            return t;
        }
        let slope = x.slope(t);
        if slope.abs() < FLAT_SLOPE {
            break;
        }
        t -= error / slope;
    }
    let (mut low, mut high) = (0.0, 1.0);
    let mut t = input.clamp(0.0, 1.0);
    for _ in 0..BISECTION_STEPS {
        let value = x.at(t);
        if (value - input).abs() < X_TOLERANCE {
            break;
        }
        if value < input {
            low = t;
        } else {
            high = t;
        }
        t = (low + high) / 2.0;
    }
    t
}

fn cubic_bezier((x1, y1, x2, y2): (f64, f64, f64, f64), input: f64) -> f64 {
    if input < 0.0 {
        return match [(x1, y1), (x2, y2), (1.0, 1.0)].into_iter().find(|&(x, y)| x != 0.0 || y != 0.0) {
            Some((x, y)) if x > 0.0 => line_through(0.0, 0.0, y / x, input),
            _ => 0.0,
        };
    }
    if input > 1.0 {
        return match [(x2, y2), (x1, y1), (0.0, 0.0)].into_iter().find(|&(x, y)| x != 1.0 || y != 1.0) {
            Some((x, y)) if x < 1.0 => line_through(1.0, 1.0, (y - 1.0) / (x - 1.0), input),
            _ => 1.0,
        };
    }
    if input == 0.0 || input == 1.0 {
        return input;
    }
    let t = solve_t(&Polynomial::new(x1, x2), input);
    Polynomial::new(y1, y2).at(t)
}

fn steps(count: i32, position: StepPosition, input: f64, before_flag: bool) -> f64 {
    let count = f64::from(count);
    let scaled = input * count;
    let mut step = scaled.floor();
    if matches!(position, StepPosition::JumpStart | StepPosition::JumpBoth | StepPosition::Start) {
        step += 1.0;
    }
    if before_flag && scaled.fract() == 0.0 {
        step -= 1.0;
    }
    if input >= 0.0 && step < 0.0 {
        step = 0.0;
    }
    let jumps = match position {
        StepPosition::JumpStart | StepPosition::JumpEnd | StepPosition::Start | StepPosition::End => count,
        StepPosition::JumpNone => count - 1.0,
        StepPosition::JumpBoth => count + 1.0,
    };
    if jumps < 1.0 {
        return input;
    }
    if input <= 1.0 && step > jumps {
        step = jumps;
    }
    step / jumps
}

fn linear(points: &[(f32, f64)], input: f64, before_flag: bool) -> f64 {
    let point = |&(output, percent): &(f32, f64)| (percent / 100.0, f64::from(output));
    let (Some(first), Some(last)) = (points.first().map(point), points.last().map(point)) else { return input };
    if points.len() == 1 {
        return first.1;
    }
    if before_flag && input == first.0 {
        return first.1;
    }
    if let Some(matched) = points.iter().map(point).rev().find(|p| p.0 == input) {
        return matched.1;
    }
    let pair = if input < first.0 {
        let second = points.get(1).map(point).unwrap_or(last);
        if second.0 == first.0 {
            return first.1;
        }
        (first, second)
    } else if input > last.0 {
        let before_last = points.len().checked_sub(2).and_then(|i| points.get(i)).map(point).unwrap_or(first);
        if before_last.0 == last.0 {
            return last.1;
        }
        (before_last, last)
    } else {
        let Some(pair) = points.windows(2).find_map(|w| match w {
            [a, b] if point(a).0 < input && input < point(b).0 => Some((point(a), point(b))),
            _ => None,
        }) else {
            return last.1;
        };
        pair
    };
    let ((ax, ay), (bx, by)) = pair;
    line_through(ax, ay, (by - ay) / (bx - ax), input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64, tolerance: f64) {
        assert!((actual - expected).abs() <= tolerance, "{actual} != {expected} (±{tolerance})");
    }

    fn bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> ComputedEasing {
        ComputedEasing::CubicBezier(x1, y1, x2, y2)
    }

    fn reference_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
        let along = |p1: f64, p2: f64, t: f64| 3.0 * (1.0 - t) * (1.0 - t) * t * p1 + 3.0 * (1.0 - t) * t * t * p2 + t * t * t;
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..60 {
            let mid = (low + high) / 2.0;
            if x < along(x1, x2, mid) {
                high = mid;
            } else {
                low = mid;
            }
        }
        along(y1, y2, (low + high) / 2.0)
    }

    #[test]
    fn keywords_match_their_cubic_bezier_definitions() {
        let cases = [
            (ComputedEasing::Ease, EASE),
            (ComputedEasing::EaseIn, EASE_IN),
            (ComputedEasing::EaseOut, EASE_OUT),
            (ComputedEasing::EaseInOut, EASE_IN_OUT),
            (ComputedEasing::Linear, (0.0, 0.0, 1.0, 1.0)),
        ];
        for (easing, (x1, y1, x2, y2)) in cases {
            for x in [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
                let expected = if x == 0.0 || x == 1.0 { x } else { reference_bezier(x1, y1, x2, y2, x) };
                near(easing.apply(x, false), expected, 1e-9);
            }
        }
    }

    #[test]
    fn cubic_bezier_overshoots_inside_the_unit_interval() {
        let up = bezier(0.0, 1.5, 1.0, 1.5);
        near(up.apply(0.23368794, false), 1.0, 1e-6);
        assert!(up.apply(0.22, false) < 1.0 && up.apply(0.25, false) > 1.0 && up.apply(0.99, false) > 1.0);
        let down = bezier(0.0, -0.5, 1.0, -0.5);
        near(down.apply(0.76631206, false), 0.0, 1e-6);
        assert!(down.apply(0.01, false) < 0.0 && down.apply(0.75, false) < 0.0 && down.apply(0.78, false) > 0.0);
        near(bezier(0.0, 3.0, 1.0, 3.0).apply(0.5, false), 2.375, 1e-9);
        near(bezier(0.5, 1.0, 0.5, 0.0).apply(0.5, false), 0.5, 1e-9);
        for x in [0.05, 0.3, 0.6, 0.95] {
            near(bezier(0.5, 1.0, 0.5, 0.0).apply(x, false), reference_bezier(0.5, 1.0, 0.5, 0.0, x), 1e-9);
            near(bezier(0.1, 5.0, 0.23, 0.0).apply(x, false), reference_bezier(f64::from(0.1f32), 5.0, f64::from(0.23f32), 0.0, x), 1e-9);
        }
    }

    #[test]
    fn cubic_bezier_extrapolates_along_the_end_tangents() {
        let keyframe = bezier(0.5, 1.0, 0.5, 0.0);
        near(keyframe.apply(1.2, false), 1.0 + (0.0 - 1.0) / (0.5 - 1.0) * 0.2, 1e-12);
        near(keyframe.apply(-0.3, false), (1.0 / 0.5) * -0.3, 1e-12);
        near(ComputedEasing::Ease.apply(-1.0, false), -0.4, 1e-9);
        near(ComputedEasing::EaseIn.apply(-1.0, false), 0.0, 0.0);
        near(ComputedEasing::EaseIn.apply(2.0, false), 1.0 + (0.0 - 1.0) / (0.42 - 1.0), 1e-9);
        near(ComputedEasing::EaseOut.apply(2.0, false), 1.0, 0.0);
        near(ComputedEasing::EaseOut.apply(-0.5, false), -0.5 * (1.0 / 0.58), 1e-6);
    }

    #[test]
    fn cubic_bezier_vertical_end_tangents_hold_the_end_value() {
        assert_eq!(bezier(0.0, 1.5, 1.0, 1.5).apply(1.5, false), 1.0);
        assert_eq!(bezier(0.0, -0.5, 1.0, -0.5).apply(-0.5, false), 0.0);
        near(bezier(0.0, 0.0, 0.0, 0.0).apply(-0.5, false), -0.5, 1e-12);
        near(bezier(1.0, 1.0, 1.0, 1.0).apply(1.5, false), 1.5, 1e-12);
        near(bezier(0.0, 0.0, 0.5, 2.0).apply(-0.5, false), -2.0, 1e-12);
    }

    #[test]
    fn steps_follow_the_step_algorithm() {
        let start = ComputedEasing::Steps(1, StepPosition::Start);
        let end = ComputedEasing::Steps(1, StepPosition::End);
        let both = ComputedEasing::Steps(1, StepPosition::JumpBoth);
        let three = bezier(0.0, 3.0, 1.0, 3.0);
        let half = bezier(0.0, 1.5, 1.0, 1.5);
        let negative = bezier(0.0, -0.5, 1.0, -0.5);
        let deep = bezier(0.0, -2.0, 1.0, -2.0);
        for (easing, effect, times) in [
            (&start, &half, [(0.0, 1.0), (0.23, 1.0), (0.25, 2.0), (1.0, 1.0)]),
            (&start, &three, [(0.0, 1.0), (0.114, 2.0), (0.5, 3.0), (0.9, 2.0)]),
            (&start, &negative, [(0.0, 1.0), (0.75, 0.0), (0.8, 1.0), (1.0, 1.0)]),
            (&start, &deep, [(0.0, 1.0), (0.1, 0.0), (0.5, -1.0), (1.0, 1.0)]),
            (&end, &half, [(0.0, 0.0), (0.23, 0.0), (0.25, 1.0), (1.0, 1.0)]),
            (&end, &three, [(0.0, 0.0), (0.114, 1.0), (0.5, 2.0), (0.9, 1.0)]),
            (&end, &negative, [(0.0, 0.0), (0.75, -1.0), (0.8, 0.0), (1.0, 1.0)]),
            (&both, &half, [(0.0, 0.5), (0.23, 0.5), (0.25, 1.0), (1.0, 1.0)]),
            (&both, &three, [(0.0, 0.5), (0.114, 1.0), (0.5, 1.5), (0.9, 1.0)]),
        ] {
            for (time, expected) in times {
                assert_eq!(easing.apply(effect.apply(time, false), false), expected, "{easing:?} after {effect:?} at {time}");
            }
        }
    }

    type Sample = (f64, bool, f64);

    #[test]
    fn steps_use_the_before_flag_at_step_boundaries() {
        let cases: [(i32, StepPosition, [Sample; 6]); 4] = [
            (2, StepPosition::Start, [(0.0, true, 0.0), (0.0, false, 0.5), (0.499, false, 0.5), (0.5, false, 1.0), (1.0, false, 1.0), (1.0, true, 1.0)]),
            (2, StepPosition::End, [(0.0, true, 0.0), (0.0, false, 0.0), (0.499, false, 0.0), (0.5, false, 0.5), (1.0, false, 1.0), (0.5, true, 0.0)]),
            (
                2,
                StepPosition::JumpBoth,
                [(0.0, true, 0.0), (0.0, false, 1.0 / 3.0), (0.499, false, 1.0 / 3.0), (0.5, false, 2.0 / 3.0), (1.0, false, 1.0), (1.0, true, 2.0 / 3.0)],
            ),
            (2, StepPosition::JumpNone, [(0.0, true, 0.0), (0.0, false, 0.0), (0.499, false, 0.0), (0.5, false, 1.0), (1.0, false, 1.0), (0.5, true, 0.0)]),
        ];
        for (count, position, samples) in cases {
            let easing = ComputedEasing::Steps(count, position);
            for (input, before, expected) in samples {
                near(easing.apply(input, before), expected, 1e-12);
            }
        }
        let reverse = ComputedEasing::Steps(2, StepPosition::Start);
        assert_eq!(reverse.apply(1.0, false), 1.0);
        assert_eq!(reverse.apply(0.999, false), 1.0);
        assert_eq!(reverse.apply(0.499, false), 0.5);
        assert_eq!(reverse.apply(0.0, true), 0.0);
        let first = ComputedEasing::Steps(1, StepPosition::Start);
        assert_eq!(first.apply(0.0, true), 0.0);
        assert_eq!(first.apply(0.0, false), 1.0);
    }

    #[test]
    fn steps_jump_none_and_jump_start_reftest_widths() {
        let none = ComputedEasing::Steps(3, StepPosition::JumpNone);
        for (seconds, expected) in [(0.0, 0.0), (0.9, 0.0), (1.0, 0.5), (1.9, 0.5), (2.0, 1.0), (2.9, 1.0)] {
            assert_eq!(none.apply(seconds / 3.0, false), expected);
        }
        let start = ComputedEasing::Steps(5, StepPosition::JumpStart);
        for (input, expected) in [(0.0, 0.2), (0.2, 0.4), (0.4, 0.6), (0.6, 0.8), (0.8, 1.0), (1.0, 1.0)] {
            near(start.apply(input, false), expected, 1e-12);
        }
        assert_eq!(ComputedEasing::Steps(4, StepPosition::End).apply(-0.3, false), -0.5);
        assert_eq!(ComputedEasing::Steps(4, StepPosition::End).apply(1.3, false), 1.25);
    }

    fn linear_fn(points: &[(f32, f64)]) -> ComputedEasing {
        ComputedEasing::LinearFunction(points.to_vec())
    }

    #[test]
    fn linear_function_interpolates_and_extrapolates() {
        let up = linear_fn(&[(0.0, 0.0), (1.5, 50.0), (1.0, 100.0)]);
        for (input, expected) in [(0.0, 0.0), (0.25, 0.75), (0.5, 1.5), (0.75, 1.25), (1.0, 1.0), (1.5, 0.5), (-0.5, -1.5)] {
            near(up.apply(input, false), expected, 1e-9);
        }
        let down = linear_fn(&[(1.0, 0.0), (-0.5, 50.0), (0.0, 100.0)]);
        for (input, expected) in [(0.0, 1.0), (0.25, 0.25), (0.5, -0.5), (0.75, -0.25), (1.0, 0.0)] {
            near(down.apply(input, false), expected, 1e-9);
        }
    }

    #[test]
    fn linear_function_steps_and_flat_ends() {
        let stairs =
            linear_fn(&[(0.2, 0.0), (0.2, 20.0), (0.4, 20.0), (0.4, 40.0), (0.6, 40.0), (0.6, 60.0), (0.8, 60.0), (0.8, 80.0), (1.0, 80.0), (1.0, 100.0)]);
        let steps = ComputedEasing::Steps(5, StepPosition::JumpStart);
        for input in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0] {
            near(stairs.apply(input, false), steps.apply(input, false), 1e-6);
        }
        near(stairs.apply(0.0, true), 0.2, 1e-6);
        let plateau = linear_fn(&[(0.0, 0.0), (0.1, 0.0), (1.0, 100.0)]);
        near(plateau.apply(0.0, false), 0.1, 1e-6);
        assert_eq!(plateau.apply(0.0, true), 0.0);
        assert_eq!(plateau.apply(-1.0, false), 0.0);
        let overshoot = linear_fn(&[(0.0, 0.0), (0.9, 110.0), (1.0, 110.0)]);
        near(overshoot.apply(0.55, false), 0.45, 1e-6);
        assert_eq!(overshoot.apply(1.5, false), 1.0);
        assert_eq!(linear_fn(&[(0.25, 30.0)]).apply(0.9, false), 0.25);
        assert_eq!(linear_fn(&[]).apply(0.9, false), 0.9);
    }

    #[test]
    fn non_finite_input_gives_finite_output() {
        let easings = [
            ComputedEasing::Linear,
            ComputedEasing::Ease,
            bezier(0.0, 1.5, 1.0, 1.5),
            bezier(0.5, 1e30, 0.5, -1e30),
            ComputedEasing::Steps(3, StepPosition::JumpBoth),
            ComputedEasing::Steps(i32::MAX, StepPosition::End),
            linear_fn(&[(0.0, 0.0), (1.0, 50.0), (1.0, 100.0)]),
            linear_fn(&[(0.0, 0.0), (1e30, 1e-300), (1.0, 100.0)]),
        ];
        for easing in &easings {
            for input in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, 1e300, -1e300] {
                for before in [false, true] {
                    assert!(easing.apply(input, before).is_finite(), "{easing:?} at {input}");
                }
            }
        }
        assert_eq!(ComputedEasing::Ease.apply(f64::NAN, false), 0.0);
    }
}
