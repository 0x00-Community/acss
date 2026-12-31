#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Keyframe {
    Neutral,
    Value(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Composite {
    Replace,
    Add,
    Accumulate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    CssAnimation,
    WebAnimation,
    CssTransition { all: bool, allow_discrete: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub property: String,
    pub from: Keyframe,
    pub from_composite: Composite,
    pub to: Keyframe,
    pub to_composite: Composite,
    pub driver: Driver,
    pub progress: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgEffect {
    pub property: String,
    pub from: Keyframe,
    pub to: Keyframe,
    pub progress: f64,
    pub additive: bool,
    pub repeats: Option<(String, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    AnimationStart,
    AnimationIteration,
    AnimationEnd,
    AnimationCancel,
    TransitionRun,
    TransitionStart,
    TransitionEnd,
    TransitionCancel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationEvent {
    pub node: crate::tree::NodeId,
    pub pseudo: Option<crate::selectors::Pseudo>,
    pub animation: AnimationId,
    pub kind: EventKind,
    pub name: std::sync::Arc<str>,
    pub elapsed: f64,
    pub at: f64,
}

impl AnimationEvent {
    pub fn sort(events: &mut [AnimationEvent]) {
        events.sort_by(|a, b| a.at.total_cmp(&b.at).then(b.kind.is_transition().cmp(&a.kind.is_transition())));
    }
}

impl EventKind {
    pub fn is_transition(self) -> bool {
        matches!(self, EventKind::TransitionRun | EventKind::TransitionStart | EventKind::TransitionEnd | EventKind::TransitionCancel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnimationId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    pub start: Option<f64>,
    pub hold: Option<f64>,
    pub rate: f64,
}

impl Playback {
    pub fn started(at: f64) -> Playback {
        Playback { start: Some(at), hold: None, rate: 1.0 }
    }

    pub fn local(&self, now: f64) -> Option<f64> {
        self.hold.or_else(|| self.start.map(|start| (now - start) * self.rate))
    }

    pub fn advances(&self) -> bool {
        self.hold.is_none() && self.start.is_some() && self.rate != 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimingChange {
    pub delay: Option<f64>,
    pub end_delay: Option<f64>,
    pub iteration_start: Option<f64>,
    pub iterations: Option<f64>,
    pub duration: Option<f64>,
    pub direction: Option<String>,
    pub fill: Option<String>,
    pub easing: Option<String>,
    pub accumulates: Option<bool>,
    pub delay_part: Option<f64>,
    pub end_delay_part: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectTiming {
    pub delay: f64,
    pub end_delay: f64,
    pub iteration_start: f64,
    pub iterations: f64,
    pub duration: f64,
    pub direction: &'static str,
    pub fill: &'static str,
    pub easing: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct KeyframeValues {
    pub offset: f64,
    pub range: Option<String>,
    pub easing: Option<String>,
    pub composite: Option<Composite>,
    pub values: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnimationKind {
    Animation { name: std::sync::Arc<str>, composite: Composite },
    Transition { property: std::sync::Arc<str> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollTimeline {
    pub node: crate::tree::NodeId,
    pub view: bool,
    pub axis: String,
    pub inset: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineName {
    #[default]
    None,
    Unknown,
    Known,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollDrive {
    pub timeline: Option<ScrollTimeline>,
    pub name: TimelineName,
    pub range: [String; 2],
    pub auto_duration: bool,
    pub aligned: bool,
    pub placed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollProgress {
    pub at: f64,
    pub start: f64,
    pub end: f64,
    pub range: [f64; 2],
    pub named: [[f64; 2]; 7],
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationInfo {
    pub id: AnimationId,
    pub generation: u64,
    pub node: crate::tree::NodeId,
    pub pseudo: Option<crate::selectors::Pseudo>,
    pub kind: AnimationKind,
    pub playback: Playback,
    pub timing: EffectTiming,
    pub scroll: Option<ScrollDrive>,
}
