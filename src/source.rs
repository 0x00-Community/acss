use std::cell::{Cell, RefCell};

use crate::properties::{LonghandId, LonghandSet};
use crate::stylesheets::Origin;
use crate::stylist::SheetId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueSource {
    Initial,
    Inherited,
    Hints,
    Inline { important: bool },
    Animation,
    Rule(RuleSource),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSource {
    pub sheet: SheetId,
    pub origin: Origin,
    pub important: bool,
    pub selector: String,
    pub value: String,
    pub conditions: Vec<RuleCondition>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleCondition {
    Media(String),
    Supports(String),
    Layer(Option<String>),
    Scope,
    Container(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AppliedSource(u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SourceKind {
    Rule(u32),
    Hints,
    Inline,
    Animation,
}

impl AppliedSource {
    pub const HINTS: AppliedSource = AppliedSource(u32::MAX);
    pub const INLINE: AppliedSource = AppliedSource(u32::MAX - 1);
    pub const ANIMATION: AppliedSource = AppliedSource(u32::MAX - 2);
    pub const POSITION_TRY: AppliedSource = AppliedSource(u32::MAX - 3);
    pub const TRANSITION: AppliedSource = AppliedSource(u32::MAX - 4);

    pub fn rule(id: u32) -> AppliedSource {
        AppliedSource(id.min(u32::MAX - 5))
    }

    pub fn raw(self) -> u32 {
        self.0
    }

    pub fn kind(self) -> SourceKind {
        match self {
            AppliedSource::HINTS => SourceKind::Hints,
            AppliedSource::INLINE => SourceKind::Inline,
            AppliedSource::ANIMATION | AppliedSource::POSITION_TRY | AppliedSource::TRANSITION => SourceKind::Animation,
            AppliedSource(id) => SourceKind::Rule(id),
        }
    }
}

pub(crate) struct Won {
    pub source: AppliedSource,
    pub important: bool,
    pub value: String,
}

pub(crate) struct Trace {
    pub want: Option<LonghandId>,
    pub won: RefCell<Option<Won>>,
    pub declared: Cell<LonghandSet>,
    pub color_from_text: Cell<bool>,
}

impl Trace {
    pub fn new(want: LonghandId) -> Trace {
        Trace { want: Some(want), ..Trace::of_all() }
    }

    pub fn of_all() -> Trace {
        Trace { want: None, won: RefCell::new(None), declared: Cell::new(LonghandSet::EMPTY), color_from_text: Cell::new(false) }
    }

    pub fn record(&self, target: LonghandId, won: Won) {
        let mut declared = self.declared.get();
        declared.insert(target);
        self.declared.set(declared);
        if Some(target) != self.want {
            return;
        }
        if let Ok(mut slot) = self.won.try_borrow_mut() {
            *slot = Some(won);
        }
    }

    pub fn take(&self) -> Option<Won> {
        self.won.try_borrow_mut().ok().and_then(|mut slot| slot.take())
    }
}
