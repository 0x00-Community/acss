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
    pub kind: EventKind,
    pub name: std::sync::Arc<str>,
    pub elapsed: f64,
}
