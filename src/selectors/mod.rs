mod accepted;
mod matching;
mod parse;
mod serialize;

mod deps;
pub(crate) use accepted::accepted_by_cues;
pub(crate) use deps::{AncestorAttrs, Change, Deps, HasDeps, Lookup, ROLE_ALL, ROLE_NTH, ROLE_OWN, ROLE_SIBLINGS, ROLE_SUBTREE, Subject as DepSubject};
pub(crate) use matching::html_non_negative_integer;
pub(crate) use matching::{
    Ctx, NthCache, PartHost, matches_element, matches_one, matches_part, matches_pseudo, matches_scoped, matches_slotted, sibling_position, start_element,
    with_steps_of_element,
};
pub(crate) use parse::{PICKER, ParseContext, parse_list, parse_nested_list, parse_scope_end, parse_scope_start, supports_selector};

use crate::atom::Atom;
use crate::properties::{LogicalSide, PhysicalSide, WritingAxes};
use crate::tree::State;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SelectorList(pub Vec<Complex>);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Complex {
    pub compounds: Vec<Compound>,
    pub combinators: Vec<Combinator>,
    pub relative: Option<Combinator>,
    pub specificity: Specificity,
    pub has_pseudo_element: bool,
    pub may_be_host: bool,
    pub pseudo: Option<Pseudo>,
    pub implicit_scope: bool,
}

#[derive(Debug)]
pub(crate) struct Nest {
    pub list: std::sync::Arc<SelectorList>,
    pub parent: Option<std::sync::Arc<Nest>>,
    pub has: bool,
}

#[derive(Debug)]
pub(crate) struct Scope {
    pub start: Option<std::sync::Arc<SelectorList>>,
    pub start_nest: Option<std::sync::Arc<Nest>>,
    pub end: Option<std::sync::Arc<SelectorList>>,
    pub root_nest: std::sync::Arc<Nest>,
    pub parent: Option<std::sync::Arc<Scope>>,
}

impl SelectorList {
    fn contains_has(&self) -> bool {
        self.0.iter().flat_map(|c| c.compounds.iter()).flat_map(|c| c.0.iter()).any(|s| match s {
            Simple::Has(_) => true,
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => list.contains_has(),
            Simple::Nth(nth) => nth.of.as_ref().is_some_and(SelectorList::contains_has),
            _ => false,
        })
    }
}

impl Compound {
    fn depends_on_surroundings(&self) -> bool {
        self.0.iter().any(|s| match s {
            Simple::Structural(Structural::Root | Structural::Scope | Structural::Nesting) => false,
            Simple::Structural(_) | Simple::Nth(_) | Simple::Attr(_) | Simple::Lang(_) | Simple::Dir(_) | Simple::Heading(_) | Simple::Has(_) => true,
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => list.depends_on_surroundings(),
            _ => false,
        })
    }
}

impl Complex {
    pub(crate) fn subject_depends_on_surroundings(&self) -> bool {
        self.compounds.first().is_some_and(Compound::depends_on_surroundings)
            || matches!(self.combinators.first(), Some(Combinator::NextSibling | Combinator::LaterSibling))
    }

    pub(crate) fn ancestors_depend_on_surroundings(&self) -> bool {
        self.compounds.iter().skip(1).any(Compound::depends_on_surroundings)
            || self.combinators.iter().skip(1).any(|c| matches!(c, Combinator::NextSibling | Combinator::LaterSibling))
    }
}

impl SelectorList {
    pub(crate) fn depends_on_surroundings(&self) -> bool {
        self.0.iter().any(|c| c.subject_depends_on_surroundings() || c.ancestors_depend_on_surroundings() || c.relative.is_some())
    }
}

impl Nest {
    pub(crate) fn depends_on_surroundings(&self) -> bool {
        let mut cursor = Some(self);
        let mut depth = 0;
        while let Some(nest) = cursor {
            if nest.list.depends_on_surroundings() || depth > crate::limits::PARSE_NESTING {
                return true;
            }
            depth += 1;
            cursor = nest.parent.as_deref();
        }
        false
    }
}

impl SelectorList {
    pub(crate) fn reaches_outside_parent(&self) -> bool {
        self.reaches_outside_parent_in(None)
    }

    pub(crate) fn reaches_outside_parent_in(&self, nest: Option<&Nest>) -> bool {
        self.reaches_in(nest, &mut std::collections::HashSet::new())
    }

    fn reaches_in(&self, nest: Option<&Nest>, expanded: &mut std::collections::HashSet<(usize, bool)>) -> bool {
        self.0.iter().flat_map(|c| c.compounds.iter()).flat_map(|c| c.0.iter()).any(|s| match s {
            Simple::Nth(nth) => nth.of.as_ref().is_some_and(|list| list.reaches_in(nest, expanded)),
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => list.reaches_in(nest, expanded),
            Simple::Has(list) => list.reaches_in(nest, expanded) || list.leaves_anchor(nest, expanded),
            _ => false,
        })
    }

    fn leaves_anchor(&self, nest: Option<&Nest>, expanded: &mut std::collections::HashSet<(usize, bool)>) -> bool {
        let sibling = |k: &Combinator| matches!(k, Combinator::NextSibling | Combinator::LaterSibling);
        self.0.iter().any(|c| {
            let relative = c.relative.as_ref().is_some_and(sibling);
            c.compounds.iter().enumerate().any(|(k, compound)| {
                let beside = relative && c.combinators.get(k..).unwrap_or_default().iter().all(sibling);
                compound.0.iter().any(|s| s.reaches_out(beside, nest, 0, expanded))
            })
        })
    }

    fn escapes(&self, beside: bool, nest: Option<&Nest>, depth: u8, expanded: &mut std::collections::HashSet<(usize, bool)>) -> bool {
        self.0.iter().any(|c| {
            c.combinators.iter().any(|k| match k {
                Combinator::Descendant | Combinator::Child => true,
                Combinator::NextSibling | Combinator::LaterSibling => beside,
            }) || c.compounds.iter().flat_map(|c| c.0.iter()).any(|s| s.reaches_out(beside, nest, depth, expanded))
        })
    }
}

impl Simple {
    fn reaches_out(&self, beside: bool, nest: Option<&Nest>, depth: u8, expanded: &mut std::collections::HashSet<(usize, bool)>) -> bool {
        if depth > crate::limits::PARSE_NESTING {
            return true;
        }
        let next = depth.saturating_add(1);
        match self {
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => list.escapes(beside, nest, next, expanded),
            Simple::Nth(nth) => nth.of.as_ref().is_some_and(|list| beside || list.escapes(beside, nest, next, expanded)),
            Simple::Has(_) => true,
            Simple::Structural(Structural::Nesting) => {
                nest.is_some_and(|n| expanded.insert((std::ptr::from_ref(n) as usize, beside)) && n.list.escapes(beside, n.parent.as_deref(), next, expanded))
            }
            _ => false,
        }
    }
}

impl SelectorList {
    pub(crate) fn looks_at_siblings(&self) -> bool {
        self.0.iter().any(|c| {
            c.combinators.iter().chain(c.relative.iter()).any(|k| matches!(k, Combinator::NextSibling | Combinator::LaterSibling))
                || c.compounds.iter().flat_map(|c| c.0.iter()).any(|s| match s {
                    Simple::Is(list) | Simple::Where(list) | Simple::Not(list) | Simple::Has(list) => list.looks_at_siblings(),
                    Simple::Nth(nth) => nth.of.as_ref().is_some_and(SelectorList::looks_at_siblings),
                    _ => false,
                })
        })
    }
}

impl Nest {
    pub(crate) fn looks_at_siblings(&self) -> bool {
        let mut cursor = Some(self);
        let mut depth = 0;
        while let Some(nest) = cursor {
            if nest.list.looks_at_siblings() || depth > crate::limits::PARSE_NESTING {
                return true;
            }
            depth += 1;
            cursor = nest.parent.as_deref();
        }
        false
    }

    pub(crate) fn reaches_outside_parent(&self) -> bool {
        let mut cursor = Some(self);
        let mut depth = 0;
        while let Some(nest) = cursor {
            if nest.list.reaches_outside_parent_in(nest.parent.as_deref()) || depth > crate::limits::PARSE_NESTING {
                return true;
            }
            depth += 1;
            cursor = nest.parent.as_deref();
        }
        false
    }
}

impl Scope {
    pub(crate) fn looks_at_siblings(&self) -> bool {
        let mut cursor = Some(self);
        let mut depth = 0;
        while let Some(scope) = cursor {
            let lists = [scope.start.as_deref(), scope.end.as_deref()];
            let nests = [scope.start_nest.as_deref(), Some(&*scope.root_nest)];
            if lists.into_iter().flatten().any(SelectorList::looks_at_siblings)
                || nests.into_iter().flatten().any(Nest::looks_at_siblings)
                || depth > crate::limits::PARSE_NESTING
            {
                return true;
            }
            depth += 1;
            cursor = scope.parent.as_deref();
        }
        false
    }

    pub(crate) fn reaches_outside_parent(&self) -> bool {
        let mut cursor = Some(self);
        let mut depth = 0;
        while let Some(scope) = cursor {
            let lists = [scope.start.as_deref(), scope.end.as_deref()];
            let nests = [scope.start_nest.as_deref(), Some(&*scope.root_nest)];
            if lists.into_iter().flatten().any(SelectorList::reaches_outside_parent)
                || nests.into_iter().flatten().any(Nest::reaches_outside_parent)
                || depth > crate::limits::PARSE_NESTING
            {
                return true;
            }
            depth += 1;
            cursor = scope.parent.as_deref();
        }
        false
    }
}

impl Nest {
    pub fn new(list: std::sync::Arc<SelectorList>, parent: Option<std::sync::Arc<Nest>>) -> Nest {
        let has = list.contains_has() || parent.as_ref().is_some_and(|p| p.has);
        Nest { list, parent, has }
    }

    pub fn specificity(&self) -> Specificity {
        self.list.0.iter().filter(|c| !c.has_pseudo_element).map(|c| c.specificity).max().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pseudo {
    Before,
    After,
    Marker,
    Placeholder,
    Selection,
    FirstLine,
    FirstLetter,
    FileSelectorButton,
    Backdrop,
    ScrollMarkerGroup,
    ScrollMarker,
    ScrollButton(ScrollSide),
    Column,
    ColumnMarker,
    Scrollbar,
    ScrollbarButton,
    ScrollbarTrack,
    ScrollbarTrackPiece,
    ScrollbarThumb,
    ScrollbarCorner,
    Resizer,
    Highlight,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ScrollSide {
    BlockStart,
    InlineStart,
    InlineEnd,
    BlockEnd,
}

impl ScrollSide {
    pub const ALL: [ScrollSide; 4] = [ScrollSide::BlockStart, ScrollSide::InlineStart, ScrollSide::InlineEnd, ScrollSide::BlockEnd];

    pub fn physical(self, axes: WritingAxes) -> PhysicalSide {
        axes.physical(match self {
            ScrollSide::BlockStart => LogicalSide::BlockStart,
            ScrollSide::InlineStart => LogicalSide::InlineStart,
            ScrollSide::InlineEnd => LogicalSide::InlineEnd,
            ScrollSide::BlockEnd => LogicalSide::BlockEnd,
        })
    }

    pub fn read(name: &str, axes: WritingAxes) -> Option<ScrollSide> {
        let logical = ["block-start", "inline-start", "inline-end", "block-end"].into_iter().zip(ScrollSide::ALL);
        let physical = [("up", PhysicalSide::Top), ("left", PhysicalSide::Left), ("right", PhysicalSide::Right), ("down", PhysicalSide::Bottom)];
        let same = |side: &str| side.eq_ignore_ascii_case(name);
        logical.into_iter().find(|(side, _)| same(side)).map(|(_, side)| side).or_else(|| {
            let (_, wanted) = physical.into_iter().find(|(side, _)| same(side))?;
            ScrollSide::ALL.into_iter().find(|side| side.physical(axes) == wanted)
        })
    }
}

impl Pseudo {
    pub const COUNT: usize = 25;
    pub(crate) const STORED: usize = 17;
    pub const ALL: [Pseudo; Pseudo::COUNT] = [
        Pseudo::Before,
        Pseudo::After,
        Pseudo::Marker,
        Pseudo::Placeholder,
        Pseudo::Selection,
        Pseudo::FirstLine,
        Pseudo::FirstLetter,
        Pseudo::FileSelectorButton,
        Pseudo::Backdrop,
        Pseudo::ScrollMarkerGroup,
        Pseudo::ScrollMarker,
        Pseudo::ScrollButton(ScrollSide::BlockStart),
        Pseudo::ScrollButton(ScrollSide::InlineStart),
        Pseudo::ScrollButton(ScrollSide::InlineEnd),
        Pseudo::ScrollButton(ScrollSide::BlockEnd),
        Pseudo::Column,
        Pseudo::ColumnMarker,
        Pseudo::Scrollbar,
        Pseudo::ScrollbarButton,
        Pseudo::ScrollbarTrack,
        Pseudo::ScrollbarTrackPiece,
        Pseudo::ScrollbarThumb,
        Pseudo::ScrollbarCorner,
        Pseudo::Resizer,
        Pseudo::Highlight,
    ];

    pub const EAGER: [Pseudo; 2] = [Pseudo::Before, Pseudo::After];
    pub(crate) const ANIMATED: [Pseudo; 11] = [
        Pseudo::Before,
        Pseudo::After,
        Pseudo::FirstLetter,
        Pseudo::Backdrop,
        Pseudo::ScrollMarkerGroup,
        Pseudo::ScrollMarker,
        Pseudo::ScrollButton(ScrollSide::BlockStart),
        Pseudo::ScrollButton(ScrollSide::InlineStart),
        Pseudo::ScrollButton(ScrollSide::InlineEnd),
        Pseudo::ScrollButton(ScrollSide::BlockEnd),
        Pseudo::ColumnMarker,
    ];

    pub fn index(self) -> usize {
        match self {
            Pseudo::Before => 0,
            Pseudo::After => 1,
            Pseudo::Marker => 2,
            Pseudo::Placeholder => 3,
            Pseudo::Selection => 4,
            Pseudo::FirstLine => 5,
            Pseudo::FirstLetter => 6,
            Pseudo::FileSelectorButton => 7,
            Pseudo::Backdrop => 8,
            Pseudo::ScrollMarkerGroup => 9,
            Pseudo::ScrollMarker => 10,
            Pseudo::ScrollButton(ScrollSide::BlockStart) => 11,
            Pseudo::ScrollButton(ScrollSide::InlineStart) => 12,
            Pseudo::ScrollButton(ScrollSide::InlineEnd) => 13,
            Pseudo::ScrollButton(ScrollSide::BlockEnd) => 14,
            Pseudo::Column => 15,
            Pseudo::ColumnMarker => 16,
            Pseudo::Scrollbar => 17,
            Pseudo::ScrollbarButton => 18,
            Pseudo::ScrollbarTrack => 19,
            Pseudo::ScrollbarTrackPiece => 20,
            Pseudo::ScrollbarThumb => 21,
            Pseudo::ScrollbarCorner => 22,
            Pseudo::Resizer => 23,
            Pseudo::Highlight => 24,
        }
    }

    pub fn selector(self) -> &'static str {
        match self {
            Pseudo::Before => "::before",
            Pseudo::After => "::after",
            Pseudo::Marker => "::marker",
            Pseudo::Placeholder => "::placeholder",
            Pseudo::Selection => "::selection",
            Pseudo::FirstLine => "::first-line",
            Pseudo::FirstLetter => "::first-letter",
            Pseudo::FileSelectorButton => "::file-selector-button",
            Pseudo::Backdrop => "::backdrop",
            Pseudo::ScrollMarkerGroup => "::scroll-marker-group",
            Pseudo::ScrollMarker => "::scroll-marker",
            Pseudo::ScrollButton(ScrollSide::BlockStart) => "::scroll-button(block-start)",
            Pseudo::ScrollButton(ScrollSide::InlineStart) => "::scroll-button(inline-start)",
            Pseudo::ScrollButton(ScrollSide::InlineEnd) => "::scroll-button(inline-end)",
            Pseudo::ScrollButton(ScrollSide::BlockEnd) => "::scroll-button(block-end)",
            Pseudo::Column => "::column",
            Pseudo::ColumnMarker => "::column::scroll-marker",
            Pseudo::Scrollbar => "::-webkit-scrollbar",
            Pseudo::ScrollbarButton => "::-webkit-scrollbar-button",
            Pseudo::ScrollbarTrack => "::-webkit-scrollbar-track",
            Pseudo::ScrollbarTrackPiece => "::-webkit-scrollbar-track-piece",
            Pseudo::ScrollbarThumb => "::-webkit-scrollbar-thumb",
            Pseudo::ScrollbarCorner => "::-webkit-scrollbar-corner",
            Pseudo::Resizer => "::-webkit-resizer",
            Pseudo::Highlight => "::highlight()",
        }
    }

    pub fn parse(text: &str) -> Option<Pseudo> {
        let name = text.strip_prefix("::").or_else(|| text.strip_prefix(':')).unwrap_or(text);
        let name = match name {
            "-webkit-input-placeholder" => "placeholder",
            "-webkit-file-upload-button" => "file-selector-button",
            name => name,
        };
        Pseudo::ALL.into_iter().find(|p| *p != Pseudo::Highlight && p.selector().trim_start_matches(':').eq_ignore_ascii_case(name))
    }

    pub fn highlight_name(text: &str) -> Option<String> {
        let mut atoms = crate::atom::Atoms::default();
        let list = parse_list(&mut ParseContext::new(&mut atoms), text)?;
        match list.0.as_slice() {
            [Complex { compounds, .. }] => match compounds.as_slice() {
                [Compound(simples)] => match simples.as_slice() {
                    [Simple::Highlight(Some(name))] => Some(name.to_string()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }

    pub fn generated(self) -> bool {
        matches!(self, Pseudo::Before | Pseudo::After | Pseudo::ScrollMarker | Pseudo::ScrollButton(_) | Pseudo::ColumnMarker)
    }

    pub(crate) fn of_rules(self) -> Pseudo {
        match self {
            Pseudo::ScrollButton(_) => Pseudo::ScrollButton(ScrollSide::BlockStart),
            pseudo => pseudo,
        }
    }

    pub fn has_states(self) -> bool {
        matches!(self, Pseudo::ScrollMarkerGroup | Pseudo::ScrollMarker | Pseudo::ScrollButton(_) | Pseudo::ColumnMarker)
    }

    pub(crate) fn is_beside_element(self) -> bool {
        matches!(self, Pseudo::ScrollMarkerGroup | Pseudo::ScrollButton(_))
    }

    pub(crate) fn of_scrollbar(self) -> bool {
        self.index() >= Pseudo::STORED && self != Pseudo::Highlight
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ScrollbarState(u16);

impl ScrollbarState {
    pub const HOVER: ScrollbarState = ScrollbarState(1);
    pub const ACTIVE: ScrollbarState = ScrollbarState(1 << 1);
    pub const ENABLED: ScrollbarState = ScrollbarState(1 << 2);
    pub const DISABLED: ScrollbarState = ScrollbarState(1 << 3);
    pub const HORIZONTAL: ScrollbarState = ScrollbarState(1 << 4);
    pub const VERTICAL: ScrollbarState = ScrollbarState(1 << 5);
    pub const DECREMENT: ScrollbarState = ScrollbarState(1 << 6);
    pub const INCREMENT: ScrollbarState = ScrollbarState(1 << 7);
    pub const START: ScrollbarState = ScrollbarState(1 << 8);
    pub const END: ScrollbarState = ScrollbarState(1 << 9);
    pub const DOUBLE_BUTTON: ScrollbarState = ScrollbarState(1 << 10);
    pub const SINGLE_BUTTON: ScrollbarState = ScrollbarState(1 << 11);
    pub const NO_BUTTON: ScrollbarState = ScrollbarState(1 << 12);
    pub const CORNER_PRESENT: ScrollbarState = ScrollbarState(1 << 13);
    pub const WINDOW_INACTIVE: ScrollbarState = ScrollbarState(1 << 14);

    pub fn with(self, other: ScrollbarState) -> ScrollbarState {
        ScrollbarState(self.0 | other.0)
    }

    pub fn contains(self, other: ScrollbarState) -> bool {
        self.0 & other.0 == other.0
    }
}

pub(crate) const SCROLLBAR_STATES: [(&str, ScrollbarState); 15] = [
    ("hover", ScrollbarState::HOVER),
    ("active", ScrollbarState::ACTIVE),
    ("enabled", ScrollbarState::ENABLED),
    ("disabled", ScrollbarState::DISABLED),
    ("horizontal", ScrollbarState::HORIZONTAL),
    ("vertical", ScrollbarState::VERTICAL),
    ("decrement", ScrollbarState::DECREMENT),
    ("increment", ScrollbarState::INCREMENT),
    ("start", ScrollbarState::START),
    ("end", ScrollbarState::END),
    ("double-button", ScrollbarState::DOUBLE_BUTTON),
    ("single-button", ScrollbarState::SINGLE_BUTTON),
    ("no-button", ScrollbarState::NO_BUTTON),
    ("corner-present", ScrollbarState::CORNER_PRESENT),
    ("window-inactive", ScrollbarState::WINDOW_INACTIVE),
];

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Compound(pub Vec<Simple>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct Specificity {
    pub ids: u16,
    pub classes: u16,
    pub types: u16,
}

impl Specificity {
    pub fn add(self, other: Specificity) -> Specificity {
        Specificity {
            ids: self.ids.saturating_add(other.ids),
            classes: self.classes.saturating_add(other.classes),
            types: self.types.saturating_add(other.types),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Name {
    pub lower: Atom,
    pub original: Atom,
    pub text: Box<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NsMatch {
    Unspecified,
    Any,
    NoNamespace,
    Url { prefix: Option<Box<str>>, atom: Atom, url: Box<str> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Namespaces {
    pub default: Option<(Atom, Box<str>)>,
    pub prefixes: std::collections::HashMap<Box<str>, (Atom, Box<str>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
    HtmlNonzero,
    CustomState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaseFlag {
    Default,
    Insensitive,
    Sensitive,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attr {
    pub ns: NsMatch,
    pub name: Name,
    pub op: AttrOp,
    pub value: Box<str>,
    pub case: CaseFlag,
    pub html_name: Box<str>,
    pub html_insensitive: bool,
}

impl Attr {
    pub fn new(ns: NsMatch, name: Name, op: AttrOp, value: Box<str>, case: CaseFlag) -> Attr {
        let html_name: Box<str> = name.text.to_ascii_lowercase().into();
        let html_insensitive = CASE_INSENSITIVE_ATTRIBUTES.contains(&&*html_name);
        Attr { ns, name, op, value, case, html_name, html_insensitive }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NthKind {
    Child,
    LastChild,
    OfType,
    LastOfType,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Nth {
    pub kind: NthKind,
    pub a: i32,
    pub b: i32,
    pub of: Option<SelectorList>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Structural {
    Root,
    Empty,
    Scope,
    Nesting,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LangRange {
    pub text: Box<str>,
    pub quoted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Simple {
    Universal(NsMatch),
    Type(NsMatch, Name),
    Id(Atom, Box<str>),
    Class(Atom, Box<str>),
    Attr(Box<Attr>),
    State(&'static str, State),
    Scrollbar(&'static str, ScrollbarState),
    PseudoState(&'static str, State),
    ScrollButton(Box<str>),
    Structural(Structural),
    Nth(Box<Nth>),
    Is(SelectorList),
    Where(SelectorList),
    Not(SelectorList),
    Has(SelectorList),
    Lang(Vec<LangRange>),
    Dir(crate::properties::keywords::Direction),
    Never(Box<str>),
    Heading(Vec<i32>),
    BaseSelect,
    Unparsed(Box<str>),
    Unmatchable,
    PseudoElement(Box<str>),
    Highlight(Option<Box<str>>),
    Host(Option<Box<Compound>>),
    HostContext(Box<Compound>),
    Slotted(Box<Compound>),
    Part(Box<[Box<str>]>),
    Transition(Box<TransitionPart>),
    TransitionType(Box<[Attr]>),
    Cue(SelectorList),
}

impl Simple {
    pub(crate) fn is_pseudo_element(&self) -> bool {
        matches!(
            self,
            Simple::PseudoElement(_)
                | Simple::ScrollButton(_)
                | Simple::Highlight(_)
                | Simple::Slotted(_)
                | Simple::Part(_)
                | Simple::Transition(_)
                | Simple::Cue(_)
        )
    }

    pub(crate) fn matches_featureless_host(&self) -> bool {
        self.names_host()
            || matches!(self, Simple::PseudoElement(_) | Simple::ScrollButton(_) | Simple::PseudoState(..) | Simple::Highlight(_) | Simple::Has(..))
    }

    fn names_host(&self) -> bool {
        match self {
            Simple::Host(_) | Simple::HostContext(_) | Simple::Structural(Structural::Nesting) => true,
            Simple::Is(list) | Simple::Where(list) => list.0.iter().any(|c| c.may_be_host),
            Simple::Not(list) => !list.0.is_empty() && list.0.iter().all(|c| c.may_be_host),
            _ => false,
        }
    }
}

impl Complex {
    pub(crate) fn host_subject(&self) -> bool {
        self.compounds.first().is_some_and(|c| c.0.iter().any(|s| matches!(s, Simple::Host(_) | Simple::HostContext(_))))
    }

    pub(crate) fn alone_as_host(&self) -> bool {
        self.may_be_host && self.compounds.len() == 1
    }

    pub(crate) fn slotted(&self) -> Option<&Compound> {
        self.compounds.first()?.0.iter().find_map(|s| match s {
            Simple::Slotted(inner) => Some(&**inner),
            _ => None,
        })
    }

    pub(crate) fn part(&self) -> Option<Parted<'_>> {
        self.compounds.first()?.parted()
    }

    pub(crate) fn asks_base_select(&self) -> bool {
        self.compounds.first().is_some_and(|c| c.0.contains(&Simple::BaseSelect))
    }

    pub(crate) fn unknown_pseudo_element(&self) -> bool {
        self.pseudo.is_none() && self.compounds.first().is_some_and(|c| c.0.iter().any(|s| matches!(s, Simple::PseudoElement(_))))
    }
}

impl Compound {
    pub(crate) fn may_be_host(&self) -> bool {
        may_be_host(&self.0)
    }
}

pub(crate) fn may_be_host(simples: &[Simple]) -> bool {
    simples.iter().any(Simple::names_host) && simples.iter().all(Simple::matches_featureless_host)
}

pub(crate) struct Parted<'a> {
    pub host: &'a [Simple],
    pub names: PartNames<'a>,
    pub part: &'a [Simple],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransitionPart {
    pub(crate) text: Box<str>,
    pub(crate) names: Box<[Box<str>]>,
    pub(crate) weighs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionPseudo {
    Root,
    Group,
    ImagePair,
    Old,
    New,
    GroupChildren,
}

impl TransitionPseudo {
    pub const NAMED: [TransitionPseudo; 5] =
        [TransitionPseudo::Group, TransitionPseudo::ImagePair, TransitionPseudo::Old, TransitionPseudo::New, TransitionPseudo::GroupChildren];

    pub fn name(self) -> &'static str {
        match self {
            TransitionPseudo::Root => "::view-transition",
            TransitionPseudo::Group => "::view-transition-group",
            TransitionPseudo::ImagePair => "::view-transition-image-pair",
            TransitionPseudo::Old => "::view-transition-old",
            TransitionPseudo::New => "::view-transition-new",
            TransitionPseudo::GroupChildren => "::view-transition-group-children",
        }
    }

    pub fn part(self, name: &str, classes: &[Box<str>]) -> String {
        let mut names = vec![self.name().to_owned()];
        if self != TransitionPseudo::Root {
            names.push(transition_name(name));
            names.extend(classes.iter().map(|class| transition_class(class)));
        }
        names.join(" ")
    }

    pub fn text(self, name: &str) -> String {
        let mut text = self.name().to_owned();
        if self != TransitionPseudo::Root {
            text.push('(');
            let _ = cssparser::serialize_identifier(name, &mut text);
            text.push(')');
        }
        text
    }

    pub fn read(text: &str) -> Option<(TransitionPseudo, Box<str>)> {
        parse::one_transition_pseudo(text)
    }
}

pub(crate) fn transition_name(name: &str) -> String {
    one_word("::view-transition-name:", name)
}

pub(crate) fn transition_class(class: &str) -> String {
    one_word("::view-transition-class:", class)
}

fn one_word(before: &str, name: &str) -> String {
    let mut word = String::from(before);
    for c in name.chars() {
        if c.is_ascii_whitespace() || c == '\\' {
            word.push_str(&format!("\\{:x};", u32::from(c)));
        } else {
            word.push(c);
        }
    }
    word
}

pub(crate) const CUE: &str = "::cue";
pub(crate) const INSIDE_CUE: &str = "::cue()";

#[derive(Clone, Copy)]
pub(crate) enum PartNames<'a> {
    Given(&'a [Box<str>]),
    Cue(&'a SelectorList),
}

impl<'a> PartNames<'a> {
    pub(crate) fn iter(self) -> impl Iterator<Item = &'a str> {
        let (given, cue) = match self {
            PartNames::Given(names) => (names, None),
            PartNames::Cue(_) => (&[][..], Some(INSIDE_CUE)),
        };
        given.iter().map(|name| &**name).chain(cue)
    }

    pub(crate) fn of_cue(self) -> bool {
        self.iter().any(|name| name == CUE || name == INSIDE_CUE)
    }
}

impl Compound {
    pub(crate) fn parted(&self) -> Option<Parted<'_>> {
        let at = self.0.iter().position(|s| matches!(s, Simple::Part(_) | Simple::Transition(_) | Simple::Cue(_)))?;
        let (host, rest) = self.0.split_at_checked(at)?;
        match rest.split_first()? {
            (Simple::Part(names), part) => Some(Parted { host, names: PartNames::Given(names), part }),
            (Simple::Transition(of), part) => Some(Parted { host, names: PartNames::Given(&of.names), part }),
            (Simple::Cue(list), part) => Some(Parted { host, names: PartNames::Cue(list), part }),
            _ => None,
        }
    }
}

pub(crate) const IMPLIED_STATE: &str = "";

pub(crate) const STATE_PSEUDO_CLASSES: &[(&str, State)] = &[
    ("active-view-transition", State::VIEW_TRANSITION),
    ("target-current", State::TARGET_CURRENT),
    ("target-before", State::TARGET_BEFORE),
    ("target-after", State::TARGET_AFTER),
    ("hover", State::HOVER),
    ("active", State::ACTIVE),
    ("focus", State::FOCUS),
    ("focus-visible", State::FOCUS_VISIBLE),
    ("focus-within", State::FOCUS_WITHIN),
    ("checked", State::CHECKED),
    ("indeterminate", State::INDETERMINATE),
    ("disabled", State::DISABLED),
    ("enabled", State::ENABLED),
    ("link", State::LINK),
    ("any-link", State::LINK),
    ("-webkit-any-link", State::LINK),
    ("target", State::TARGET),
    ("modal", State::MODAL),
    ("popover-open", State::POPOVER_OPEN),
    ("open", State::OPEN),
    ("placeholder-shown", State::PLACEHOLDER_SHOWN),
    ("required", State::REQUIRED),
    ("optional", State::OPTIONAL),
    ("valid", State::VALID),
    ("invalid", State::INVALID),
    ("read-only", State::READ_ONLY),
    ("read-write", State::READ_WRITE),
    ("default", State::DEFAULT),
    ("autofill", State::AUTOFILL),
    ("-webkit-autofill", State::AUTOFILL),
    ("fullscreen", State::FULLSCREEN),
    ("-webkit-full-screen", State::FULLSCREEN),
    ("defined", State::DEFINED),
    ("in-range", State::IN_RANGE),
    ("out-of-range", State::OUT_OF_RANGE),
    ("user-valid", State::USER_VALID),
    ("user-invalid", State::USER_INVALID),
    ("past", State::PAST),
    ("future", State::FUTURE),
    ("playing", State::PLAYING),
    ("paused", State::PAUSED),
    ("seeking", State::SEEKING),
    ("buffering", State::BUFFERING),
    ("muted", State::MUTED),
];

pub(crate) const NEVER_PSEUDO_CLASSES: &[&str] = &["visited", "-webkit-drag", "current", "stalled", "volume-locked", "picture-in-picture", "window-inactive"];

pub(crate) const PSEUDO_ELEMENTS: &[&str] = &[
    "before",
    "after",
    "marker",
    "placeholder",
    "selection",
    "first-letter",
    "first-line",
    "backdrop",
    "file-selector-button",
    "-webkit-input-placeholder",
    "-webkit-file-upload-button",
    "-webkit-resizer",
    "-webkit-scrollbar",
    "-webkit-scrollbar-button",
    "-webkit-scrollbar-corner",
    "-webkit-scrollbar-thumb",
    "-webkit-scrollbar-track",
    "-webkit-scrollbar-track-piece",
    "search-text",
    "target-text",
    "spelling-error",
    "grammar-error",
    "cue",
    "checkmark",
    "picker-icon",
    "scroll-marker",
    "scroll-marker-group",
    "column",
];

pub(crate) const LEGACY_PSEUDO_ELEMENTS: &[&str] = &["before", "after", "first-letter", "first-line"];

pub(crate) const CASE_INSENSITIVE_ATTRIBUTES: &[&str] = &[
    "accept",
    "accept-charset",
    "align",
    "alink",
    "axis",
    "bgcolor",
    "charset",
    "checked",
    "clear",
    "codetype",
    "color",
    "compact",
    "declare",
    "defer",
    "dir",
    "direction",
    "disabled",
    "enctype",
    "face",
    "frame",
    "hreflang",
    "http-equiv",
    "lang",
    "language",
    "link",
    "media",
    "method",
    "multiple",
    "nohref",
    "noresize",
    "noshade",
    "nowrap",
    "readonly",
    "rel",
    "rev",
    "rules",
    "scope",
    "scrolling",
    "selected",
    "shape",
    "target",
    "text",
    "type",
    "valign",
    "valuetype",
    "vlink",
];

impl SelectorList {
    pub fn atoms(&self, out: &mut Vec<Atom>) {
        for complex in &self.0 {
            for compound in &complex.compounds {
                for simple in &compound.0 {
                    simple.atoms(out);
                }
            }
        }
    }

    pub fn to_css(&self) -> String {
        let mut out = String::new();
        serialize::list(self, &mut out);
        out
    }
}

pub(crate) fn complex_css(complex: &Complex) -> String {
    let mut out = String::new();
    serialize::complex(complex, &mut out);
    out
}

impl NsMatch {
    pub(crate) fn atom(&self) -> Option<Atom> {
        match self {
            NsMatch::Url { atom, .. } => Some(*atom),
            _ => None,
        }
    }
}

impl Simple {
    fn atoms(&self, out: &mut Vec<Atom>) {
        match self {
            Simple::Type(ns, name) => {
                out.extend([name.lower, name.original]);
                out.extend(ns.atom());
            }
            Simple::Universal(ns) => out.extend(ns.atom()),
            Simple::Id(atom, _) | Simple::Class(atom, _) => out.push(*atom),
            Simple::Attr(attr) => {
                out.extend([attr.name.lower, attr.name.original]);
                out.extend(attr.ns.atom());
            }
            Simple::Nth(nth) => {
                if let Some(of) = &nth.of {
                    of.atoms(out);
                }
            }
            Simple::Is(list) | Simple::Where(list) | Simple::Not(list) | Simple::Has(list) => list.atoms(out),
            _ => {}
        }
    }
}
