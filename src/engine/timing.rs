use super::timelines::Progress;
use crate::animation::{EffectTiming, EventKind, Playback, TimingChange};
use crate::style::ComputedStyle;
use crate::values::ToCss;
use crate::values::animation::{Composition, ComputedEasing, ComputedIterationCount, Direction, FillMode, PlayState};

#[derive(Clone)]
pub(super) struct Timing {
    pub(super) duration: f64,
    pub(super) delay: f64,
    pub(super) end_delay: f64,
    pub(super) parts: [f64; 2],
    pub(super) iteration_start: f64,
    pub(super) iterations: f64,
    pub(super) direction: Direction,
    pub(super) fill: FillMode,
    pub(super) overall: ComputedEasing,
    pub(super) easing: ComputedEasing,
    pub(super) composition: Composition,
    pub(super) accumulates: bool,
    pub(super) paused: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            duration: 0.0,
            delay: 0.0,
            end_delay: 0.0,
            parts: [0.0; 2],
            iteration_start: 0.0,
            iterations: 1.0,
            direction: Direction::Normal,
            fill: FillMode::None,
            overall: ComputedEasing::Linear,
            easing: ComputedEasing::Linear,
            composition: Composition::Replace,
            accumulates: false,
            paused: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Phase {
    Before,
    Active,
    After,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Seen {
    pub(super) phase: Phase,
    pub(super) iteration: f64,
}

pub(super) struct Observed {
    pub(super) at: Option<Position>,
    pub(super) ticking: bool,
    pub(super) seen: Seen,
}

pub(super) struct Position {
    pub(super) progress: f64,
    pub(super) before: bool,
    pub(super) iteration: f64,
}

#[derive(Default, Clone)]
pub(super) struct Overrides {
    delay: Option<f64>,
    end_delay: Option<f64>,
    iteration_start: Option<f64>,
    iterations: Option<f64>,
    duration: Option<f64>,
    direction: Option<Direction>,
    fill: Option<FillMode>,
    overall: Option<ComputedEasing>,
    accumulates: Option<bool>,
    parts: [Option<f64>; 2],
}

impl Overrides {
    pub(super) fn add(&mut self, change: &TimingChange, easing: impl Fn(&str) -> Option<ComputedEasing>) -> bool {
        let finite = |v: Option<f64>| v.is_none_or(f64::is_finite);
        let positive = |v: Option<f64>| v.is_none_or(|v| v >= 0.0);
        if !finite(change.delay_part) || !finite(change.end_delay_part) {
            return false;
        }
        if !finite(change.delay) || !finite(change.end_delay) || !finite(change.iteration_start) || !positive(change.iteration_start) {
            return false;
        }
        if !positive(change.iterations) || !positive(change.duration) {
            return false;
        }
        let direction = change.direction.as_deref().map(Direction::from_keyword);
        let fill = change.fill.as_deref().map(|word| if word == "auto" { Some(FillMode::None) } else { FillMode::from_keyword(word) });
        let overall = change.easing.as_deref().map(easing);
        if direction == Some(None) || fill == Some(None) || overall == Some(None) {
            return false;
        }
        self.delay = change.delay.or(self.delay);
        self.end_delay = change.end_delay.or(self.end_delay);
        self.iteration_start = change.iteration_start.or(self.iteration_start);
        self.iterations = change.iterations.or(self.iterations);
        self.duration = change.duration.or(self.duration);
        self.direction = direction.flatten().or(self.direction);
        self.fill = fill.flatten().or(self.fill);
        self.overall = overall.flatten().or_else(|| self.overall.take());
        self.accumulates = change.accumulates.or(self.accumulates);
        self.parts = [change.delay_part.or(self.parts[0]), change.end_delay_part.or(self.parts[1])];
        true
    }

    pub(super) fn set_duration(&self) -> bool {
        self.duration.is_some()
    }

    pub(super) fn apply(&self, t: &mut Timing) {
        t.delay = self.delay.unwrap_or(t.delay);
        t.end_delay = self.end_delay.unwrap_or(t.end_delay);
        t.iteration_start = self.iteration_start.unwrap_or(t.iteration_start);
        t.iterations = self.iterations.unwrap_or(t.iterations);
        t.duration = self.duration.unwrap_or(t.duration);
        t.direction = self.direction.unwrap_or(t.direction);
        t.fill = self.fill.unwrap_or(t.fill);
        t.accumulates = self.accumulates.unwrap_or(t.accumulates);
        t.parts = self.parts.map(|part| part.unwrap_or(0.0));
        if let Some(overall) = &self.overall {
            t.overall = overall.clone();
        }
    }
}

pub(super) fn cycle<T: Clone>(list: &[T], index: usize) -> Option<T> {
    if list.is_empty() { None } else { list.get(index % list.len()).cloned() }
}

impl Timing {
    pub(super) fn of(style: &ComputedStyle, index: usize) -> Timing {
        let g = &style.groups;
        let seconds = |v: Option<f64>| v.unwrap_or(0.0) * 1000.0;
        Timing {
            duration: seconds(cycle(&g.animation_duration().0, index).and_then(|d| d.seconds())).max(0.0),
            delay: seconds(cycle(&g.animation_delay().0, index).map(|s| s.0)),
            iterations: match cycle(&g.animation_iteration_count().0, index) {
                Some(ComputedIterationCount::Infinite) => f64::INFINITY,
                Some(ComputedIterationCount::Number(n)) => f64::from(n).max(0.0),
                None => 1.0,
            },
            direction: cycle(&g.animation_direction().0, index).unwrap_or(Direction::Normal),
            fill: cycle(&g.animation_fill_mode().0, index).unwrap_or(FillMode::None),
            easing: cycle(&g.animation_timing_function().0, index).unwrap_or(ComputedEasing::Ease),
            composition: cycle(&g.animation_composition().0, index).unwrap_or(Composition::Replace),
            paused: cycle(&g.animation_play_state().0, index) == Some(PlayState::Paused),
            ..Timing::default()
        }
    }

    pub(super) fn end(&self) -> f64 {
        (self.delay + self.active_duration() + self.end_delay).max(0.0)
    }

    pub(super) fn active_duration(&self) -> f64 {
        if self.duration == 0.0 || self.iterations == 0.0 { 0.0 } else { self.duration * self.iterations }
    }

    pub(super) fn public(&self) -> EffectTiming {
        EffectTiming {
            delay: self.delay,
            end_delay: self.end_delay,
            iteration_start: self.iteration_start,
            iterations: self.iterations,
            duration: self.duration,
            direction: self.direction.keyword(),
            fill: self.fill.keyword(),
            easing: self.overall.css(),
        }
    }

    pub(super) fn position(&self, local: f64, rate: f64, at_edge: bool) -> Observed {
        let active_duration = self.active_duration();
        let end = (self.delay + active_duration + self.end_delay).max(0.0);
        let active_from = self.delay.min(end).max(0.0);
        let active_to = (self.delay + active_duration).min(end).max(0.0);
        let phase = if local < active_from || (rate < 0.0 && local == active_from && !at_edge) {
            Phase::Before
        } else if local > active_to || (local == active_to && rate >= 0.0 && !at_edge) {
            Phase::After
        } else {
            Phase::Active
        };
        let ticking = if rate < 0.0 { phase != Phase::Before } else { phase != Phase::After };
        let backwards = matches!(self.fill, FillMode::Backwards | FillMode::Both);
        let forwards = matches!(self.fill, FillMode::Forwards | FillMode::Both);
        let active_time = match phase {
            Phase::Before if backwards => (local - self.delay).max(0.0),
            Phase::Active => local - self.delay,
            Phase::After if forwards => (local - self.delay).min(active_duration).max(0.0),
            _ => return Observed { at: None, ticking, seen: Seen { phase, iteration: 0.0 } },
        };
        let overall = if self.duration == 0.0 { if phase == Phase::Before { 0.0 } else { self.iterations } } else { active_time / self.duration };
        let raw_iteration = if self.duration > 0.0 && phase == Phase::Active {
            let first = self.iteration_start.floor();
            let last = ((self.iteration_start + self.iterations).ceil() - 1.0).max(0.0);
            (overall + self.iteration_start).floor().min(last) - first
        } else {
            0.0
        };
        let seen = Seen { phase, iteration: raw_iteration };
        let overall = overall + self.iteration_start;
        let mut simple = if overall.is_infinite() { self.iteration_start.rem_euclid(1.0) } else { overall.rem_euclid(1.0) };
        let mut iteration = if overall.is_infinite() { f64::INFINITY } else { overall.floor() };
        if simple == 0.0 && phase != Phase::Before && self.iterations != 0.0 && active_time == active_duration {
            simple = 1.0;
            iteration -= 1.0;
        }
        let odd = iteration.is_finite() && iteration.rem_euclid(2.0) == 1.0;
        let reversed = match self.direction {
            Direction::Normal => false,
            Direction::Reverse => true,
            Direction::Alternate => odd,
            Direction::AlternateReverse => !odd,
        };
        let directed = if reversed { 1.0 - simple } else { simple };
        let before = phase == if reversed { Phase::After } else { Phase::Before };
        let progress = match &self.overall {
            ComputedEasing::Linear => directed,
            easing => easing.apply(directed, before),
        };
        Observed { at: Some(Position { progress, before, iteration }), ticking, seen }
    }
}

pub(super) struct Converted {
    pub(super) timing: Timing,
    pub(super) local: Option<f64>,
    pub(super) rate: f64,
    pub(super) per_ms: Option<f64>,
    pub(super) at_edge: bool,
}

pub(super) fn by_scroll(t: &Timing, auto: bool, progress: Option<Progress>, playback: Playback, aligned: bool) -> Converted {
    let rate = playback.rate;
    let start = match progress {
        Some(p) if aligned => Some(if rate < 0.0 { p.to } else { p.from }),
        _ => playback.start,
    };
    let moving = progress.zip(start).map(|(p, start)| (p.at - start) * rate);
    let length = progress.map_or(100.0, |p| p.to - p.from).max(0.0);
    let [delay, end_delay] = t.parts.map(|part| part * length);
    let length = (length - delay - end_delay).max(0.0);
    let zeroed = Timing { duration: 0.0, delay, end_delay, ..t.clone() };
    let (timing, per_ms) = if auto || t.duration == f64::INFINITY {
        let duration = if t.iterations.is_finite() && t.iterations > 0.0 { length / t.iterations } else { 0.0 };
        (Timing { duration, ..zeroed }, None)
    } else {
        let total = t.delay + t.active_duration() + t.end_delay;
        let per_ms = length / total;
        if total.is_finite() && total > 0.0 && per_ms.is_finite() {
            (Timing { duration: t.duration * per_ms, delay: delay + t.delay * per_ms, end_delay: end_delay + t.end_delay * per_ms, ..zeroed }, Some(per_ms))
        } else {
            (zeroed, None)
        }
    };
    let at_edge = playback.hold.is_none() && progress.is_some_and(|p| p.at_edge);
    Converted { timing, local: playback.hold.or(moving), rate, per_ms, at_edge }
}

pub(super) fn animation_events(previous: Option<Seen>, now: &Observed, t: &Timing) -> Vec<(EventKind, f64)> {
    use EventKind::{AnimationEnd as End, AnimationIteration as Iteration, AnimationStart as Start};
    let duration = t.duration / 1000.0;
    let end = if t.duration == 0.0 || t.iterations == 0.0 { 0.0 } else { duration * t.iterations };
    let start = (-t.delay / 1000.0).min(end).max(0.0);
    let current = now.seen;
    match (previous.map(|p| p.phase), current.phase) {
        (None | Some(Phase::Before), Phase::Active) => vec![(Start, start)],
        (None | Some(Phase::Before), Phase::After) => vec![(Start, start), (End, end)],
        (Some(Phase::Active), Phase::Before) => vec![(End, start)],
        (Some(Phase::Active), Phase::After) => vec![(End, end)],
        (Some(Phase::Active), Phase::Active) if previous.is_some_and(|p| p.iteration != current.iteration) => {
            let boundary = if previous.is_some_and(|p| p.iteration > current.iteration) { current.iteration + 1.0 } else { current.iteration };
            vec![(Iteration, (boundary * duration).min(end).max(0.0))]
        }
        (Some(Phase::After), Phase::Active) => vec![(Start, end)],
        (Some(Phase::After), Phase::Before) => vec![(Start, end), (End, start)],
        _ => Vec::new(),
    }
}
