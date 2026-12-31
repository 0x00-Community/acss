use cssparser::{Delimiter, ParseError, Parser, Token, parse_nth, serialize_identifier};

use super::{
    Attr, AttrOp, CUE, CaseFlag, Combinator, Complex, Compound, IMPLIED_STATE, LEGACY_PSEUDO_ELEMENTS, NEVER_PSEUDO_CLASSES, Name, Namespaces, NsMatch, Nth,
    NthKind, PSEUDO_ELEMENTS, Pseudo, SCROLLBAR_STATES, STATE_PSEUDO_CLASSES, ScrollSide, SelectorList, Simple, Specificity, Structural, TransitionPart,
    TransitionPseudo,
};
use crate::atom::{Atom, Atoms};
use crate::limits;
use crate::properties::keywords::Direction;
use crate::tree::State;

pub(crate) struct ParseContext<'a> {
    pub atoms: &'a mut Atoms,
    components: usize,
    namespaces: Option<&'a Namespaces>,
    nesting: Option<Specificity>,
    nesting_seen: usize,
    scoped: bool,
    supports: bool,
    user_agent: bool,
}

impl<'a> ParseContext<'a> {
    pub fn new(atoms: &'a mut Atoms) -> Self {
        ParseContext { atoms, components: 0, namespaces: None, nesting: None, nesting_seen: 0, scoped: false, supports: false, user_agent: false }
    }

    pub fn with_namespaces(atoms: &'a mut Atoms, namespaces: &'a Namespaces) -> Self {
        ParseContext { atoms, components: 0, namespaces: Some(namespaces), nesting: None, nesting_seen: 0, scoped: false, supports: false, user_agent: false }
    }

    pub fn user_agent(mut self, on: bool) -> Self {
        self.user_agent = on;
        self
    }

    fn prefixed(&self, prefix: &str) -> Option<NsMatch> {
        let namespaces = self.namespaces?;
        let (atom, url) = namespaces.prefixes.get(prefix)?;
        let is_default = namespaces.default.as_ref().is_some_and(|(_, default)| default == url);
        Some(NsMatch::Url { prefix: (!is_default).then(|| prefix.into()), atom: *atom, url: url.clone() })
    }

    fn default_namespace(&self) -> NsMatch {
        match self.namespaces.and_then(|n| n.default.as_ref()) {
            Some((atom, url)) => NsMatch::Url { prefix: None, atom: *atom, url: url.clone() },
            None => NsMatch::Unspecified,
        }
    }

    fn quirks(&self) -> bool {
        self.atoms.quirks() && !self.user_agent
    }

    fn class_or_id(&mut self, text: &str) -> Atom {
        if self.user_agent { self.atoms.intern(text) } else { self.atoms.intern_folded(text) }
    }

    fn name(&mut self, text: &str) -> Name {
        Name { lower: self.atoms.intern(&text.to_ascii_lowercase()), original: self.atoms.intern(text), text: text.into() }
    }
}

type Error = ParseError<()>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Normal,
    UserAction,
    Part,
    Picker,
    Scrollbar,
    ScrollPart(PseudoKind),
    Transition,
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PseudoKind {
    BeforeAfter,
    Part,
    Slotted,
    Picker,
    ElementBacked,
    Scrollbar,
    Highlight,
    InsideCue,
    Transition,
    Transitions,
    ScrollMarker,
    ScrollMarkerGroup,
    ScrollButton,
    Column,
    Other,
}

#[derive(Clone, Copy)]
struct Flags {
    depth: u8,
    relative: bool,
    in_has: bool,
    forgiving: bool,
    pseudo_elements: bool,
    compound_only: bool,
    takes_default: bool,
    context: Context,
}

impl Flags {
    fn top() -> Self {
        Flags {
            depth: 0,
            relative: false,
            in_has: false,
            forgiving: false,
            pseudo_elements: true,
            compound_only: false,
            takes_default: false,
            context: Context::Normal,
        }
    }

    fn has_default(&self) -> bool {
        self.depth == 0 || self.takes_default
    }

    fn nested(self, relative: bool, forgiving: bool) -> Self {
        Flags {
            depth: self.depth.saturating_add(1),
            relative,
            in_has: self.in_has || relative,
            forgiving,
            pseudo_elements: false,
            takes_default: false,
            ..self
        }
    }
}

const LIST_BOX: &str = "-acss-list-box";
const HIGHLIGHT: &str = "::highlight(";
const CUE_OF: &str = "::cue(";
const TRANSITION_OF: &str = "::view-transition-group(";
const SCROLL_BUTTON: &str = "::scroll-button(";
const SCROLL_SIDES: &[&str] = &["left", "right", "up", "down", "block-start", "inline-start", "inline-end", "block-end"];
const USER_ACTION: &[&str] = &["hover", "active", "focus", "focus-visible", "focus-within"];
const AFTER_SLOTTED: &[&str] = &[
    "::before",
    "::after",
    "::marker",
    "::placeholder",
    "::-webkit-input-placeholder",
    "::file-selector-button",
    "::-webkit-file-upload-button",
    "::details-content",
    "::picker-icon",
    "::scroll-marker",
    "::scroll-marker-group",
];
const USER_AGENT_PARTS: &[&str] = &[
    "-webkit-calendar-picker-indicator",
    "-webkit-color-swatch",
    "-webkit-color-swatch-wrapper",
    "-webkit-datetime-edit",
    "-webkit-datetime-edit-ampm-field",
    "-webkit-datetime-edit-day-field",
    "-webkit-datetime-edit-fields-wrapper",
    "-webkit-datetime-edit-hour-field",
    "-webkit-datetime-edit-millisecond-field",
    "-webkit-datetime-edit-minute-field",
    "-webkit-datetime-edit-month-field",
    "-webkit-datetime-edit-second-field",
    "-webkit-datetime-edit-text",
    "-webkit-datetime-edit-week-field",
    "-webkit-datetime-edit-year-field",
    "-webkit-inner-spin-button",
    "-webkit-media-controls",
    "-webkit-media-controls-current-time-display",
    "-webkit-media-controls-enclosure",
    "-webkit-media-controls-fullscreen-button",
    "-webkit-media-controls-mute-button",
    "-webkit-media-controls-panel",
    "-webkit-media-controls-play-button",
    "-webkit-media-controls-time-remaining-display",
    "-webkit-media-controls-timeline",
    "-webkit-media-controls-volume-control-container",
    "-webkit-media-controls-volume-slider",
    "-webkit-meter-bar",
    "-webkit-meter-even-less-good-value",
    "-webkit-meter-inner-element",
    "-webkit-meter-optimum-value",
    "-webkit-meter-suboptimum-value",
    "-webkit-progress-bar",
    "-webkit-progress-inner-element",
    "-webkit-progress-value",
    "-webkit-search-cancel-button",
    "-webkit-slider-container",
    "-webkit-slider-runnable-track",
    "-webkit-slider-thumb",
    "-webkit-textfield-decoration-container",
    "checkmark",
    "cue",
    "details-content",
    "picker-icon",
];
pub(crate) const PICKER: &str = "::picker(select)";
const AFTER_PICKER: &[&str] =
    &["::before", "::after", "::marker", "::placeholder", "::backdrop", "::first-letter", "::first-line", "::selection", "::target-text"];

fn pseudo_kind(text: &str) -> PseudoKind {
    if text == "::before" || text == "::after" {
        PseudoKind::BeforeAfter
    } else if text.starts_with("::part(") {
        PseudoKind::Part
    } else if text.starts_with("::slotted(") {
        PseudoKind::Slotted
    } else if text.starts_with("::picker(") {
        PseudoKind::Picker
    } else if text == "::details-content" {
        PseudoKind::ElementBacked
    } else if Pseudo::parse(text).is_some_and(Pseudo::of_scrollbar) {
        PseudoKind::Scrollbar
    } else if matches!(text, HIGHLIGHT | "::selection" | "::target-text" | "::spelling-error" | "::grammar-error") {
        PseudoKind::Highlight
    } else if text == CUE_OF {
        PseudoKind::InsideCue
    } else if text == SCROLL_BUTTON {
        PseudoKind::ScrollButton
    } else if text == Pseudo::ScrollMarkerGroup.selector() {
        PseudoKind::ScrollMarkerGroup
    } else if text == Pseudo::ScrollMarker.selector() {
        PseudoKind::ScrollMarker
    } else if text == Pseudo::Column.selector() {
        PseudoKind::Column
    } else if text == TRANSITION_OF {
        PseudoKind::Transition
    } else if text == TransitionPseudo::Root.name() {
        PseudoKind::Transitions
    } else {
        PseudoKind::Other
    }
}

fn part_text(name: &str) -> &str {
    if matches!(name, PICKER | "::picker-icon" | "::checkmark" | CUE) { name } else { "::part(" }
}

fn pseudo_element_may_follow(last: Option<PseudoKind>, next: &str) -> bool {
    let kind = pseudo_kind(next);
    match last {
        None => true,
        Some(PseudoKind::Part) => !matches!(kind, PseudoKind::Part | PseudoKind::Slotted),
        Some(PseudoKind::ElementBacked) => !matches!(kind, PseudoKind::Part | PseudoKind::Slotted | PseudoKind::ElementBacked),
        Some(PseudoKind::BeforeAfter) => next == "::marker",
        Some(PseudoKind::Slotted) => AFTER_SLOTTED.contains(&next) || matches!(kind, PseudoKind::Picker | PseudoKind::ScrollButton),
        Some(PseudoKind::Picker) => AFTER_PICKER.contains(&next) || kind == PseudoKind::Picker,
        Some(PseudoKind::Column) => kind == PseudoKind::ScrollMarker,
        Some(
            PseudoKind::Scrollbar
            | PseudoKind::Highlight
            | PseudoKind::InsideCue
            | PseudoKind::Transition
            | PseudoKind::Transitions
            | PseudoKind::ScrollMarker
            | PseudoKind::ScrollMarkerGroup
            | PseudoKind::ScrollButton
            | PseudoKind::Other,
        ) => false,
    }
}

fn state_of_scroll_part(kind: PseudoKind, name: &str) -> bool {
    match kind {
        PseudoKind::ScrollMarkerGroup => matches!(name, "hover" | "focus-within"),
        PseudoKind::ScrollButton => USER_ACTION.contains(&name) || matches!(name, "disabled" | "enabled"),
        PseudoKind::ScrollMarker => USER_ACTION.contains(&name) || name.starts_with("target-"),
        _ => false,
    }
}

fn pseudo_class_allowed(context: Context, simple: &Simple) -> bool {
    match context {
        Context::Normal => true,
        Context::Scrollbar => matches!(simple, Simple::Scrollbar(..) | Simple::Is(_) | Simple::Where(_) | Simple::Not(_)),
        Context::ScrollPart(kind) => match simple {
            Simple::PseudoState(name, _) => state_of_scroll_part(kind, name),
            Simple::Is(_) | Simple::Where(_) | Simple::Not(_) => true,
            _ => false,
        },
        Context::Transition => matches!(simple, Simple::Structural(Structural::OnlyChild) | Simple::Is(_) | Simple::Where(_) | Simple::Not(_)),
        Context::Nothing => matches!(simple, Simple::Is(_) | Simple::Where(_)),
        Context::UserAction => match simple {
            Simple::State(name, _) => USER_ACTION.contains(name),
            Simple::Is(_) | Simple::Where(_) | Simple::Not(_) => true,
            _ => false,
        },
        Context::Picker => !matches!(simple, Simple::State("popover-open", _)) && pseudo_class_allowed(Context::Part, simple),
        Context::Part => !matches!(simple, Simple::Structural(_) | Simple::Nth(_) | Simple::Has(_) | Simple::Host(_) | Simple::HostContext(_)),
    }
}

pub(crate) fn parse_list(ctx: &mut ParseContext<'_>, text: &str) -> Option<SelectorList> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let list = selector_list(ctx, &mut parser, Flags::top()).ok()?;
    parser.expect_exhausted().ok()?;
    if list.0.is_empty() { None } else { Some(list) }
}

pub(crate) fn one_transition_pseudo(text: &str) -> Option<(TransitionPseudo, Box<str>)> {
    let mut parser = Parser::new(text);
    let mut read = || {
        parser.expect_colon()?;
        parser.expect_colon()?;
        let (name, nested) = match parser.next_including_whitespace()?.clone() {
            Token::Ident(name) => (name, false),
            Token::Function(name) => (name, true),
            _ => return Err(invalid(&parser)),
        };
        let same = |of: &TransitionPseudo| of.name().strip_prefix("::").is_some_and(|of| of.eq_ignore_ascii_case(&name));
        let read = if nested {
            let of = TransitionPseudo::NAMED.into_iter().find(same).ok_or_else(|| invalid(&parser))?;
            parser.parse_nested_block(|p| {
                let name = p.expect_ident()?.clone();
                p.expect_exhausted()?;
                Ok::<_, Error>((of, Box::from(&*name)))
            })?
        } else if same(&TransitionPseudo::Root) {
            (TransitionPseudo::Root, Box::default())
        } else {
            return Err(invalid(&parser));
        };
        parser.expect_exhausted()?;
        Ok::<_, Error>(read)
    };
    read().ok()
}

pub(crate) fn supports_selector(atoms: &mut Atoms, namespaces: Option<&Namespaces>, text: &str) -> bool {
    let mut ctx = ParseContext { atoms, components: 0, namespaces, nesting: None, nesting_seen: 0, scoped: false, supports: true, user_agent: false };
    parse_list(&mut ctx, text).is_some_and(|list| list.0.len() == 1)
}

pub(crate) fn parse_nested_list(ctx: &mut ParseContext<'_>, text: &str, parent: Specificity, scoped: bool) -> Option<SelectorList> {
    ctx.nesting = Some(parent);
    ctx.scoped = scoped;
    let list = parse_list(ctx, text);
    ctx.nesting = None;
    ctx.scoped = false;
    list
}

pub(crate) fn parse_scope_start(ctx: &mut ParseContext<'_>, text: &str) -> Option<SelectorList> {
    parse_list(ctx, text).filter(|l| !l.0.iter().any(|c| c.has_pseudo_element))
}

pub(crate) fn parse_scope_end(ctx: &mut ParseContext<'_>, text: &str) -> Option<SelectorList> {
    parse_nested_list(ctx, text, Specificity::default(), true).filter(|l| !l.0.iter().any(|c| c.has_pseudo_element))
}

fn invalid(_: &Parser<'_>) -> Error {
    ParseError::custom(())
}

fn selector_list<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<SelectorList, Error> {
    if flags.forgiving && !ctx.supports {
        let mut list = Vec::new();
        loop {
            let start = p.position();
            let parsed = p.parse_until_before(Delimiter::Comma, |p| {
                let c = complex(ctx, p, flags)?;
                p.expect_exhausted()?;
                Ok::<_, Error>(c)
            });
            match parsed {
                Ok(c) => list.push(c),
                Err(_) => {
                    if ctx.nesting.is_some() && crate::text::contains_delim(p.slice_from(start), '&') {
                        ctx.nesting_seen = ctx.nesting_seen.saturating_add(1);
                    }
                    if let Some(closed) = crate::text::close_open_blocks(p.slice_from(start)).filter(|closed| !closed.is_empty()) {
                        list.push(Complex {
                            compounds: vec![Compound(vec![Simple::Unparsed(closed.into())])],
                            combinators: vec![],
                            relative: None,
                            specificity: Specificity::default(),
                            has_pseudo_element: false,
                            may_be_host: false,
                            pseudo: None,
                            implicit_scope: false,
                        });
                    }
                }
            }
            match p.next() {
                Ok(Token::Comma) => {}
                _ => break,
            }
        }
        Ok(SelectorList(list))
    } else {
        Ok(SelectorList(p.parse_comma_separated(|p| complex(ctx, p, flags))?))
    }
}

fn leading_combinator(p: &mut Parser<'_>) -> Combinator {
    let state = p.state();
    match p.next() {
        Ok(Token::Delim('>')) => Combinator::Child,
        Ok(Token::Delim('+')) => Combinator::NextSibling,
        Ok(Token::Delim('~')) => Combinator::LaterSibling,
        _ => {
            p.reset(&state);
            Combinator::Descendant
        }
    }
}

fn complex<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<Complex, Error> {
    p.skip_whitespace();
    if flags.depth == 0 {
        ctx.components = 0;
    }
    let nested_rule = flags.depth == 0 && ctx.nesting.is_some();
    let seen_before = ctx.nesting_seen;
    let led = if nested_rule {
        match leading_combinator(p) {
            Combinator::Descendant => None,
            explicit => Some(explicit),
        }
    } else {
        None
    };
    let relative = if flags.relative { Some(leading_combinator(p)) } else { None };
    p.skip_whitespace();
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    loop {
        let (compound, pseudo) = compound(ctx, p, flags)?;
        let ended_with_pseudo_element = pseudo;
        compounds.push(compound);
        let mut whitespace = false;
        let next = loop {
            let state = p.state();
            match p.next_including_whitespace() {
                Ok(Token::WhiteSpace(_)) => whitespace = true,
                Ok(Token::Delim('>')) => break Some(Combinator::Child),
                Ok(Token::Delim('+')) => break Some(Combinator::NextSibling),
                Ok(Token::Delim('~')) => break Some(Combinator::LaterSibling),
                Ok(_) => {
                    p.reset(&state);
                    break if whitespace { Some(Combinator::Descendant) } else { return Err(invalid(p)) };
                }
                Err(_) => {
                    p.reset(&state);
                    break None;
                }
            }
        };
        let Some(combinator) = next else { break };
        if ended_with_pseudo_element || flags.compound_only {
            return Err(invalid(p));
        }
        if let Some(around) = compounds.last_mut()
            && !flags.has_default()
        {
            in_default_namespace(ctx, &mut around.0);
        }
        combinators.push(combinator);
        p.skip_whitespace();
    }
    compounds.reverse();
    combinators.reverse();
    let implicit = nested_rule && (led.is_some() || ctx.nesting_seen == seen_before);
    if implicit {
        compounds.push(Compound(vec![Simple::Structural(Structural::Nesting)]));
        combinators.push(led.unwrap_or(Combinator::Descendant));
    }
    let implicit_scope = implicit && ctx.scoped;
    let parent = ctx.nesting;
    let specificity = compounds.iter().flat_map(|c| c.0.iter()).fold(Specificity::default(), |acc, s| {
        acc.add(match (s, parent) {
            (Simple::Structural(Structural::Nesting), parent) => parent.unwrap_or_default(),
            _ => specificity(s),
        })
    });
    let has_pseudo_element = compounds.first().is_some_and(|c| c.0.iter().any(Simple::is_pseudo_element));
    let pseudo = compounds.first().and_then(|c| {
        let mut elements = c.0.iter().enumerate().filter_map(|(at, s)| match s {
            Simple::PseudoElement(text) => Some((at, Pseudo::parse(text))),
            Simple::Highlight(_) => Some((at, Some(Pseudo::Highlight))),
            Simple::ScrollButton(_) => Some((at, Some(Pseudo::ScrollButton(ScrollSide::BlockStart)))),
            _ => None,
        });
        match (elements.next(), elements.next()) {
            (Some((at, pseudo)), None) => pseudo.filter(|pseudo| at + 1 == c.0.len() || pseudo.of_scrollbar() || pseudo.has_states()),
            _ => None,
        }
    });
    let may_be_host = compounds.first().is_some_and(Compound::may_be_host);
    Ok(Complex { compounds, combinators, relative, specificity, has_pseudo_element, may_be_host, pseudo, implicit_scope })
}

fn count<'i>(ctx: &mut ParseContext<'_>, p: &Parser<'i>) -> Result<(), Error> {
    ctx.components = ctx.components.saturating_add(1);
    if ctx.components > limits::SELECTOR_COMPONENTS { Err(invalid(p)) } else { Ok(()) }
}

fn compound<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<(Compound, bool), Error> {
    let mut simples = Vec::new();
    if let Some(simple) = type_selector(ctx, p)? {
        if flags.context != Context::Normal {
            return Err(invalid(p));
        }
        count(ctx, p)?;
        simples.push(simple);
    }
    let mut last_pseudo: Option<PseudoKind> = None;
    loop {
        let state = p.state();
        let token = match p.next_including_whitespace() {
            Ok(t) => t.clone(),
            Err(_) => break,
        };
        let plain = last_pseudo.is_none() && flags.context == Context::Normal;
        let simple = match token {
            Token::Delim('&') if plain => {
                ctx.nesting_seen = ctx.nesting_seen.saturating_add(1);
                Simple::Structural(Structural::Nesting)
            }
            Token::IDHash(id) if plain => Simple::Id(ctx.class_or_id(&id), id.as_ref().into()),
            Token::Delim('.') if plain => match p.next_including_whitespace()?.clone() {
                Token::Ident(class) => Simple::Class(ctx.class_or_id(&class), class.as_ref().into()),
                _ => return Err(invalid(p)),
            },
            Token::SquareBracketBlock if plain => p.parse_nested_block(|p| attribute(ctx, p))?,
            Token::Colon => {
                let context = match last_pseudo {
                    None => flags.context,
                    Some(PseudoKind::Picker) if !ctx.user_agent => Context::Picker,
                    Some(PseudoKind::Part | PseudoKind::ElementBacked | PseudoKind::Picker) => Context::Part,
                    Some(PseudoKind::Slotted | PseudoKind::Highlight | PseudoKind::InsideCue | PseudoKind::Transitions) => Context::Nothing,
                    Some(PseudoKind::Scrollbar) => Context::Scrollbar,
                    Some(PseudoKind::Transition) => Context::Transition,
                    Some(PseudoKind::Column) => Context::Nothing,
                    Some(kind @ (PseudoKind::ScrollMarker | PseudoKind::ScrollMarkerGroup | PseudoKind::ScrollButton)) => Context::ScrollPart(kind),
                    Some(_) => Context::UserAction,
                };
                let simple = match (pseudo(ctx, p, Flags { context, ..flags })?, last_pseudo) {
                    (Simple::Part(names), Some(PseudoKind::Part)) if names.iter().all(|name| name.starts_with("::")) => {
                        Simple::PseudoElement(names.concat().into())
                    }
                    (simple, _) => simple,
                };
                let element_text = match &simple {
                    Simple::PseudoElement(text) => Some(&**text),
                    Simple::Highlight(_) => Some(HIGHLIGHT),
                    Simple::ScrollButton(_) => Some(SCROLL_BUTTON),
                    Simple::Slotted(_) => Some("::slotted("),
                    Simple::Cue(_) => Some(CUE_OF),
                    Simple::Transition(of) if of.text.ends_with(')') => Some(TRANSITION_OF),
                    Simple::Transition(_) => Some(TransitionPseudo::Root.name()),
                    Simple::Part(names) => {
                        names.first().map(|name| if last_pseudo == Some(PseudoKind::Slotted) && name.starts_with("::") { &**name } else { part_text(name) })
                    }
                    _ => None,
                };
                if let Some(text) = element_text {
                    if !flags.pseudo_elements || !pseudo_element_may_follow(last_pseudo, text) {
                        return Err(invalid(p));
                    }
                    if last_pseudo == Some(PseudoKind::Column) {
                        simples.pop();
                        simples.push(Simple::PseudoElement(Pseudo::ColumnMarker.selector().into()));
                        last_pseudo = Some(PseudoKind::ScrollMarker);
                        continue;
                    }
                    last_pseudo = Some(pseudo_kind(text));
                } else if !pseudo_class_allowed(context, &simple) {
                    return Err(invalid(p));
                }
                simple
            }
            _ => {
                p.reset(&state);
                break;
            }
        };
        count(ctx, p)?;
        simples.push(simple);
    }
    if simples.is_empty() {
        return Err(invalid(p));
    }
    if ctx.quirks() && (flags.depth == 0 || flags.relative) && !flags.compound_only && only_hover_or_active(&simples) {
        simples.push(Simple::State(IMPLIED_STATE, State::LINK));
    }
    if flags.has_default() {
        in_default_namespace(ctx, &mut simples);
    }
    if simples.iter().any(|s| match s {
        Simple::Id(atom, _) | Simple::Class(atom, _) => *atom == Atom::OVERFLOW,
        Simple::Type(ns, name) => name.lower == Atom::OVERFLOW || name.original == Atom::OVERFLOW || ns.atom() == Some(Atom::OVERFLOW),
        Simple::Universal(ns) => ns.atom() == Some(Atom::OVERFLOW),
        Simple::Attr(attr) => attr.ns.atom() == Some(Atom::OVERFLOW),
        _ => false,
    }) {
        simples.push(Simple::Unmatchable);
    }
    Ok((Compound(simples), last_pseudo.is_some()))
}

fn in_default_namespace(ctx: &ParseContext<'_>, simples: &mut Vec<Simple>) {
    let typed = matches!(simples.first(), Some(Simple::Type(..) | Simple::Universal(_)));
    let nesting = simples.iter().any(|s| matches!(s, Simple::Structural(Structural::Nesting)));
    let is_host = |s: &Simple| matches!(s, Simple::Host(_) | Simple::HostContext(_));
    let host = simples.iter().any(is_host) && simples.iter().all(|s| is_host(s) || matches!(s, Simple::PseudoElement(_)));
    if !typed
        && !nesting
        && !host
        && let ns @ NsMatch::Url { .. } = ctx.default_namespace()
    {
        simples.insert(0, Simple::Universal(ns));
    }
}

fn only_hover_or_active(simples: &[Simple]) -> bool {
    let pointer = State::HOVER.union(State::ACTIVE);
    simples.iter().all(|s| matches!(s, Simple::Universal(_)) || matches!(s, Simple::State(_, state) if pointer.contains(*state)))
        && simples.iter().any(|s| matches!(s, Simple::State(..)))
}

fn type_selector<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>) -> Result<Option<Simple>, Error> {
    let state = p.state();
    let first = match p.next_including_whitespace() {
        Ok(t) => t.clone(),
        Err(_) => return Ok(None),
    };
    let ns = match &first {
        Token::Delim('|') => Some(NsMatch::NoNamespace),
        Token::Ident(_) | Token::Delim('*') => {
            let after = p.state();
            match p.next_including_whitespace() {
                Ok(Token::Delim('|')) => match &first {
                    Token::Delim('*') if matches!(ctx.default_namespace(), NsMatch::Url { .. }) => Some(NsMatch::Any),
                    Token::Delim('*') => Some(NsMatch::Unspecified),
                    Token::Ident(prefix) => match ctx.prefixed(prefix) {
                        Some(ns) => Some(ns),
                        None => return Err(invalid(p)),
                    },
                    _ => return Err(invalid(p)),
                },
                _ => {
                    p.reset(&after);
                    None
                }
            }
        }
        _ => {
            p.reset(&state);
            return Ok(None);
        }
    };
    let name_token = match ns {
        Some(_) => p.next_including_whitespace()?.clone(),
        None => first,
    };
    let ns = ns.unwrap_or_else(|| ctx.default_namespace());
    match name_token {
        Token::Ident(name) => Ok(Some(Simple::Type(ns, ctx.name(&name)))),
        Token::Delim('*') => Ok(Some(Simple::Universal(ns))),
        _ => Err(invalid(p)),
    }
}

fn attribute<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>) -> Result<Simple, Error> {
    p.skip_whitespace();
    let first = p.next_including_whitespace()?.clone();
    let (ns, name) = match first {
        Token::Delim('|') => (NsMatch::NoNamespace, ident_now(p)?),
        Token::Delim('*') => match p.next_including_whitespace()? {
            Token::Delim('|') => (NsMatch::Any, ident_now(p)?),
            _ => return Err(invalid(p)),
        },
        Token::Ident(name) => {
            let state = p.state();
            match p.next_including_whitespace() {
                Ok(Token::Delim('|')) => match ctx.prefixed(&name) {
                    Some(ns) => (ns, ident_now(p)?),
                    None => return Err(invalid(p)),
                },
                _ => {
                    p.reset(&state);
                    (NsMatch::Unspecified, name)
                }
            }
        }
        _ => return Err(invalid(p)),
    };
    let name = ctx.name(&name);
    p.skip_whitespace();
    if p.is_exhausted() {
        return Ok(Simple::Attr(Box::new(Attr::new(ns, name, AttrOp::Exists, "".into(), CaseFlag::Default))));
    }
    let op = match p.next()? {
        Token::Delim('=') => AttrOp::Equals,
        Token::IncludeMatch => AttrOp::Includes,
        Token::DashMatch => AttrOp::DashMatch,
        Token::PrefixMatch => AttrOp::Prefix,
        Token::SuffixMatch => AttrOp::Suffix,
        Token::SubstringMatch => AttrOp::Substring,
        _ => return Err(invalid(p)),
    };
    let value: Box<str> = match p.next()? {
        Token::Ident(v) | Token::QuotedString(v) => v.as_ref().into(),
        _ => return Err(invalid(p)),
    };
    let case = match p.next() {
        Ok(Token::Ident(flag)) if flag.eq_ignore_ascii_case("i") => CaseFlag::Insensitive,
        Ok(Token::Ident(flag)) if flag.eq_ignore_ascii_case("s") => CaseFlag::Sensitive,
        Ok(_) => return Err(invalid(p)),
        Err(_) => CaseFlag::Default,
    };
    p.expect_exhausted()?;
    Ok(Simple::Attr(Box::new(Attr::new(ns, name, op, value, case))))
}

fn ident_now<'i>(p: &mut Parser<'i>) -> Result<cssparser::CowRcStr<'i>, Error> {
    match p.next_including_whitespace()?.clone() {
        Token::Ident(name) => Ok(name),
        _ => Err(invalid(p)),
    }
}

fn pseudo<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<Simple, Error> {
    let token = p.next_including_whitespace()?.clone();
    match token {
        Token::Colon => pseudo_element(ctx, p, flags),
        Token::Ident(name) => {
            let lower = name.to_ascii_lowercase();
            if flags.context == Context::Scrollbar {
                let state = SCROLLBAR_STATES.iter().find(|(name, _)| *name == lower);
                return state.map(|(name, state)| Simple::Scrollbar(name, *state)).ok_or_else(|| invalid(p));
            }
            if matches!(flags.context, Context::ScrollPart(_)) {
                let state = STATE_PSEUDO_CLASSES.iter().find(|(name, _)| *name == lower);
                return state.map(|(name, state)| Simple::PseudoState(name, *state)).ok_or_else(|| invalid(p));
            }
            if let Some((name, bits)) = STATE_PSEUDO_CLASSES.iter().find(|(n, _)| *n == lower) {
                return Ok(Simple::State(name, *bits));
            }
            if lower == "heading" {
                return Ok(Simple::Heading(Vec::new()));
            }
            let structural = match lower.as_str() {
                "root" => Some(Structural::Root),
                "empty" => Some(Structural::Empty),
                "scope" => {
                    if ctx.scoped {
                        ctx.nesting_seen = ctx.nesting_seen.saturating_add(1);
                    }
                    Some(Structural::Scope)
                }
                "first-child" => Some(Structural::FirstChild),
                "last-child" => Some(Structural::LastChild),
                "only-child" => Some(Structural::OnlyChild),
                "first-of-type" => Some(Structural::FirstOfType),
                "last-of-type" => Some(Structural::LastOfType),
                "only-of-type" => Some(Structural::OnlyOfType),
                _ => None,
            };
            if let Some(s) = structural {
                return Ok(Simple::Structural(s));
            }
            if ctx.user_agent && lower == "-moz-table-border-nonzero" {
                let border = ctx.name("border");
                return Ok(Simple::Attr(Box::new(Attr::new(NsMatch::Unspecified, border, AttrOp::HtmlNonzero, "".into(), CaseFlag::Default))));
            }
            if ctx.user_agent && lower == "-acss-base-select" {
                return Ok(Simple::BaseSelect);
            }
            if ctx.user_agent && lower == LIST_BOX {
                return Ok(Simple::State(LIST_BOX, State::LIST_BOX));
            }
            if lower == "host" {
                return Ok(Simple::Host(None));
            }
            if NEVER_PSEUDO_CLASSES.contains(&lower.as_str()) {
                return Ok(Simple::Never(format!(":{lower}").into()));
            }
            if LEGACY_PSEUDO_ELEMENTS.contains(&lower.as_str()) {
                return Ok(Simple::PseudoElement(format!("::{lower}").into()));
            }
            Err(invalid(p))
        }
        Token::Function(name) => {
            let lower = name.to_ascii_lowercase();
            if flags.depth >= limits::SELECTOR_NESTING {
                return Err(invalid(p));
            }
            p.parse_nested_block(|p| functional(ctx, p, flags, &lower))
        }
        _ => Err(invalid(p)),
    }
}

fn functional<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags, name: &str) -> Result<Simple, Error> {
    let simple = match name {
        "is" => Simple::Is(selector_list(ctx, p, flags.nested(false, true))?),
        "-webkit-any" => Simple::Is(selector_list(ctx, p, flags.nested(false, false))?),
        "where" => Simple::Where(selector_list(ctx, p, flags.nested(false, true))?),
        "not" => Simple::Not(selector_list(ctx, p, flags.nested(false, false))?),
        "has" if !flags.in_has => Simple::Has(selector_list(ctx, p, flags.nested(true, false))?),
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let kind = match name {
                "nth-child" => NthKind::Child,
                "nth-last-child" => NthKind::LastChild,
                "nth-of-type" => NthKind::OfType,
                _ => NthKind::LastOfType,
            };
            p.skip_whitespace();
            let (a, b) = parse_nth(p)?;
            p.skip_whitespace();
            let of = if matches!(kind, NthKind::Child | NthKind::LastChild) && !p.is_exhausted() {
                p.expect_ident_matching("of")?;
                Some(selector_list(ctx, p, Flags { takes_default: true, ..flags.nested(false, false) })?)
            } else {
                None
            };
            Simple::Nth(Box::new(Nth { kind, a, b, of }))
        }
        "lang" => {
            let ranges = p.parse_comma_separated(|p| {
                let token = p.next()?.clone();
                match token {
                    Token::Ident(text) => Ok(super::LangRange { text: text.as_ref().into(), quoted: false }),
                    Token::QuotedString(text) => Ok(super::LangRange { text: text.as_ref().into(), quoted: true }),
                    _ => Err(invalid(p)),
                }
            })?;
            Simple::Lang(ranges)
        }
        "dir" => {
            let ident = p.expect_ident()?.clone();
            if ident.eq_ignore_ascii_case("ltr") {
                Simple::Dir(Direction::Ltr)
            } else if ident.eq_ignore_ascii_case("rtl") {
                Simple::Dir(Direction::Rtl)
            } else {
                let mut text = String::from(":dir(");
                let _ = serialize_identifier(&ident, &mut text);
                text.push(')');
                Simple::Never(text.into())
            }
        }
        "state" => {
            let ident = p.expect_ident()?.clone();
            let name = ctx.name(&ident);
            Simple::Attr(Box::new(Attr::new(NsMatch::Unspecified, name, AttrOp::CustomState, "".into(), CaseFlag::Sensitive)))
        }
        "active-view-transition-type" => {
            let names = p.parse_comma_separated(|p| {
                let ident = p.expect_ident()?.clone();
                count(ctx, p)?;
                Ok::<_, Error>(ctx.name(&format!("{}{ident}", crate::VIEW_TRANSITION_TYPE)))
            })?;
            let one = |name| Attr::new(NsMatch::Unspecified, name, AttrOp::CustomState, "".into(), CaseFlag::Sensitive);
            Simple::TransitionType(names.into_iter().map(one).collect())
        }
        "heading" => {
            let levels = p.parse_comma_separated(|p| match p.next()? {
                Token::Number { int_value: Some(v), .. } => Ok::<_, Error>(*v),
                _ => Err(ParseError::custom(())),
            })?;
            Simple::Heading(levels)
        }
        "host" | "host-context" => {
            let (inner, _) = compound(ctx, p, Flags { compound_only: true, takes_default: true, ..flags.nested(false, false) })?;
            p.skip_whitespace();
            if name == "host" { Simple::Host(Some(Box::new(inner))) } else { Simple::HostContext(Box::new(inner)) }
        }
        _ => return Err(invalid(p)),
    };
    p.expect_exhausted()?;
    Ok(simple)
}

fn pseudo_element<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<Simple, Error> {
    match p.next_including_whitespace()?.clone() {
        Token::Ident(name) => {
            let lower = name.to_ascii_lowercase();
            if USER_AGENT_PARTS.contains(&lower.as_str()) {
                return Ok(Simple::Part([format!("::{lower}").into()].into()));
            }
            if lower == "view-transition" {
                let text = TransitionPseudo::Root.name();
                return Ok(Simple::Transition(Box::new(TransitionPart { text: text.into(), names: [text.into()].into(), weighs: true })));
            }
            if PSEUDO_ELEMENTS.contains(&lower.as_str()) || (lower.starts_with("-webkit-") && !ctx.supports) {
                let mut text = String::from("::");
                let _ = serialize_identifier(&lower, &mut text);
                Ok(Simple::PseudoElement(text.into()))
            } else {
                Err(invalid(p))
            }
        }
        Token::Function(name) => {
            let lower = name.to_ascii_lowercase();
            if flags.depth >= limits::SELECTOR_NESTING {
                return Err(invalid(p));
            }
            if lower == "slotted" {
                let inner = p.parse_nested_block(|p| {
                    p.skip_whitespace();
                    let (inner, _) = compound(ctx, p, flags.nested(false, false))?;
                    p.skip_whitespace();
                    p.expect_exhausted()?;
                    Ok::<_, Error>(inner)
                })?;
                return Ok(Simple::Slotted(Box::new(inner)));
            }
            if lower == "cue" {
                let list = p.parse_nested_block(|p| {
                    let list = selector_list(ctx, p, Flags { compound_only: true, in_has: true, ..flags.nested(false, false) })?;
                    p.expect_exhausted()?;
                    Ok::<_, Error>(list)
                })?;
                return Ok(Simple::Cue(list));
            }
            if lower == "part" {
                let names = p.parse_nested_block(|p| {
                    let mut names: Vec<Box<str>> = Vec::new();
                    while !p.is_exhausted() {
                        let name = p.expect_ident()?;
                        names.push(name.as_ref().into());
                        count(ctx, p)?;
                    }
                    Ok::<_, Error>(names)
                })?;
                if names.is_empty() {
                    return Err(invalid(p));
                }
                return Ok(Simple::Part(names.into()));
            }
            if lower == "highlight" {
                let name = p.parse_nested_block(|p| {
                    p.skip_whitespace();
                    let name = match p.next()?.clone() {
                        Token::Ident(name) => Some(name.as_ref().into()),
                        Token::Delim('*') => None,
                        _ => return Err(invalid(p)),
                    };
                    p.expect_exhausted()?;
                    Ok::<_, Error>(name)
                })?;
                return Ok(Simple::Highlight(name));
            }
            if let Some(of) = TransitionPseudo::NAMED.into_iter().find(|of| of.name().strip_prefix("::") == Some(&lower)) {
                return p.parse_nested_block(|p| transition_part(ctx, p, of));
            }
            if lower == "scroll-button" {
                let side = p.parse_nested_block(|p| {
                    p.skip_whitespace();
                    let side: Box<str> = match p.next()?.clone() {
                        Token::Ident(ident) if SCROLL_SIDES.iter().any(|side| ident.eq_ignore_ascii_case(side)) => ident.as_ref().into(),
                        Token::Delim('*') => "*".into(),
                        _ => return Err(invalid(p)),
                    };
                    p.expect_exhausted()?;
                    Ok::<_, Error>(side)
                })?;
                return Ok(Simple::ScrollButton(side));
            }
            if lower == "picker" {
                p.parse_nested_block(|p| {
                    p.skip_whitespace();
                    p.expect_ident_matching("select")?;
                    p.expect_exhausted()?;
                    Ok::<_, Error>(())
                })?;
                return Ok(Simple::Part([PICKER.into()].into()));
            }
            Err(invalid(p))
        }
        _ => Err(invalid(p)),
    }
}

fn transition_part<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, of: TransitionPseudo) -> Result<Simple, Error> {
    let refused =
        |ident: &str| ["default", "inherit", "initial", "revert", "revert-layer", "revert-rule", "unset"].iter().any(|word| ident.eq_ignore_ascii_case(word));
    p.skip_whitespace();
    let mut text = format!("{}(", of.name());
    let mut names: Vec<Box<str>> = vec![of.name().into()];
    let mut weighs = false;
    let before = p.state();
    match p.next()?.clone() {
        Token::Ident(ident) if !refused(&ident) => {
            let _ = serialize_identifier(&ident, &mut text);
            names.push(super::transition_name(&ident).into());
            weighs = true;
        }
        Token::Delim('*') => text.push('*'),
        Token::Delim('.') => {
            text.push('*');
            p.reset(&before);
        }
        _ => return Err(invalid(p)),
    }
    loop {
        match p.next_including_whitespace().ok().cloned() {
            None => break,
            Some(Token::Delim('.')) => {
                let class = ident_now(p)?;
                if refused(&class) {
                    return Err(invalid(p));
                }
                count(ctx, p)?;
                text.push('.');
                let _ = serialize_identifier(&class, &mut text);
                names.push(super::transition_class(&class).into());
                weighs = true;
            }
            Some(Token::WhiteSpace(_)) => {
                p.expect_exhausted()?;
                break;
            }
            Some(_) => return Err(invalid(p)),
        }
    }
    text.push(')');
    Ok(Simple::Transition(Box::new(TransitionPart { text: text.into(), names: names.into(), weighs })))
}

fn compound_specificity(compound: &Compound) -> Specificity {
    compound.0.iter().fold(Specificity::default(), |acc, s| acc.add(specificity(s)))
}

fn specificity(simple: &Simple) -> Specificity {
    const ID: Specificity = Specificity { ids: 1, classes: 0, types: 0 };
    const CLASS: Specificity = Specificity { ids: 0, classes: 1, types: 0 };
    const TYPE: Specificity = Specificity { ids: 0, classes: 0, types: 1 };
    let max = |list: &SelectorList| list.0.iter().map(|c| c.specificity).max().unwrap_or_default();
    match simple {
        Simple::Universal(_) | Simple::Where(_) | Simple::State(IMPLIED_STATE, _) => Specificity::default(),
        Simple::Highlight(None) => Specificity::default(),
        Simple::Transition(of) if !of.weighs => Specificity::default(),
        Simple::TransitionType(_) => CLASS,
        Simple::Type(..) | Simple::PseudoElement(_) | Simple::ScrollButton(_) | Simple::Highlight(_) | Simple::Part(_) | Simple::Transition(_) => TYPE,
        Simple::Id(..) => ID,
        Simple::Class(..)
        | Simple::Attr(_)
        | Simple::State(..)
        | Simple::Scrollbar(..)
        | Simple::PseudoState(..)
        | Simple::Structural(_)
        | Simple::Lang(_)
        | Simple::Dir(_) => CLASS,
        Simple::Unmatchable | Simple::Unparsed(_) => Specificity::default(),
        Simple::Heading(_) | Simple::BaseSelect => CLASS,
        Simple::Never(_) => CLASS,
        Simple::Host(inner) => CLASS.add(inner.as_deref().map(compound_specificity).unwrap_or_default()),
        Simple::HostContext(inner) => CLASS.add(compound_specificity(inner)),
        Simple::Slotted(inner) => TYPE.add(compound_specificity(inner)),
        Simple::Cue(list) => TYPE.add(max(list)),
        Simple::Nth(nth) => CLASS.add(nth.of.as_ref().map(max).unwrap_or_default()),
        Simple::Is(list) | Simple::Not(list) | Simple::Has(list) => max(list),
    }
}
