use std::sync::Arc;

use cssparser::{Delimiter, Parser};

use super::{Name, Substitution, lone_wide_keyword, strip_braces, taints_a_url};

use crate::functions::{Calls, Function};
use crate::hash::{FastMap, FastSet};
use crate::limits;
use crate::properties::CssWide;
use crate::properties::custom::{CustomDeclaration, CustomValue, trim_css};
use crate::properties::registry::Registration;
use crate::style_question::Element;
use crate::stylesheets::function::FunctionDeclarations;
use crate::tree::NodeId;

const SCANNED_LOCALS: usize = 16;

pub(super) type Found = (Option<Arc<str>>, bool);

type Written = Option<(String, bool)>;

#[derive(Default)]
pub(super) struct Running {
    pub frame: Option<usize>,
    frames: Vec<Frame>,
    contexts: Vec<Option<*const Function>>,
    pub cycle: Option<usize>,
    called: bool,
}

struct Frame {
    around: Option<usize>,
    caller: Option<usize>,
    arguments: Option<usize>,
    tree: Option<NodeId>,
    locals: Vec<Local>,
    index: FastMap<Name, usize>,
}

struct Local {
    name: Name,
    kind: Option<Arc<Registration>>,
    state: State,
}

#[derive(Clone)]
enum State {
    Waiting(CustomDeclaration),
    Open(usize),
    Settled(Option<Arc<str>>, bool),
}

impl Frame {
    fn position(&self, name: &Name) -> Option<usize> {
        if self.index.is_empty() { self.locals.iter().position(|local| local.name == *name) } else { self.index.get(name).copied() }
    }

    fn indexed(mut self) -> Frame {
        if self.locals.len() > SCANNED_LOCALS {
            for (i, local) in self.locals.iter().enumerate() {
                self.index.entry(local.name.clone()).or_insert(i);
            }
        }
        self
    }
}

impl Running {
    pub fn is_a_call(&self) -> bool {
        self.frame.is_some()
    }

    pub fn depends_on_a_running_property(&mut self) {
        if !self.contexts.is_empty() {
            self.cycle = Some(0);
        }
    }

    fn close(&mut self, at: usize, outer: Option<usize>) -> bool {
        self.contexts.truncate(at);
        let own = self.cycle;
        self.cycle = match (outer, own.filter(|from| *from < at)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        own.is_some_and(|from| from <= at)
    }

    fn joins_from(&mut self, at: usize) {
        self.cycle = Some(self.cycle.map_or(at, |from| from.min(at)));
    }

    fn local(&self, frame: usize, local: usize) -> Option<&Local> {
        self.frames.get(frame)?.locals.get(local)
    }

    fn set(&mut self, frame: usize, local: usize, state: State) {
        if let Some(local) = self.frames.get_mut(frame).and_then(|f| f.locals.get_mut(local)) {
            local.state = state;
        }
    }

    fn seen_from(&self, frame: Option<usize>, name: &Name) -> Option<(usize, usize)> {
        let mut current = frame;
        while let Some(at) = current {
            let frame = self.frames.get(at)?;
            if let Some(local) = frame.position(name) {
                return Some((at, local));
            }
            current = frame.around;
        }
        None
    }

    fn caller_of(&self, frame: usize) -> Option<usize> {
        self.frames.get(frame).and_then(|f| f.caller)
    }
}

impl Substitution<'_> {
    pub(crate) fn called_from(mut self, tree: Option<NodeId>) -> Self {
        self.tree = tree;
        self
    }

    pub(super) fn has_called(&self) -> bool {
        self.running.called
    }

    pub(super) fn explores(&self) -> bool {
        self.readiness.is_some() || self.running.frame.is_some()
    }

    pub(super) fn is_doomed(&self) -> bool {
        self.running.cycle.is_some() || (self.cyclic && self.readiness.is_some())
    }

    pub(super) fn aborts(&self) -> bool {
        self.needs.is_some() || self.attribute_cycle.is_some()
    }

    pub(super) fn registration_seen(&self, name: &Name) -> Option<Arc<Registration>> {
        match self.running.seen_from(self.running.frame, name) {
            Some((frame, local)) => self.running.local(frame, local).and_then(|local| local.kind.clone()),
            None => self.scope.registered(name).cloned(),
        }
    }

    pub(super) fn variable(&mut self, name: &Name, at: usize) -> Result<Found, ()> {
        self.variable_from(self.running.frame, name, at)
    }

    pub(super) fn inherited_variable(&mut self, name: &Name, at: usize) -> Result<Found, ()> {
        match self.running.frame {
            Some(frame) => self.variable_from(self.running.caller_of(frame), name, at),
            None => {
                let found = self.scope.parent_value(name);
                let tainted = found.is_some() && self.scope.parent_taint.is_some_and(|t| t.contains(name));
                Ok((found, tainted))
            }
        }
    }

    fn variable_from(&mut self, frame: Option<usize>, name: &Name, at: usize) -> Result<Found, ()> {
        match self.running.seen_from(frame, name) {
            Some((frame, local)) => self.local(frame, local),
            None => self.settled(name, at).map(|(found, tainted)| (found.cloned(), tainted)),
        }
    }

    fn local(&mut self, frame: usize, local: usize) -> Result<Found, ()> {
        let Some(found) = self.running.local(frame, local) else { return Ok((None, false)) };
        let declaration = match &found.state {
            State::Settled(value, tainted) => return Ok((value.clone(), *tainted)),
            State::Open(at) => {
                let at = *at;
                self.running.joins_from(at);
                return Ok((None, false));
            }
            State::Waiting(declaration) => declaration.clone(),
        };
        let (name, kind) = (found.name.clone(), found.kind.clone());
        let (at, outer) = (self.running.contexts.len(), self.running.cycle.take());
        self.running.set(frame, local, State::Open(at));
        self.running.contexts.push(None);
        let resolved = self.declared(frame, &declaration).and_then(|written| match written {
            Some(written) => self.resolved(frame, &name, kind.as_ref(), written),
            None => Ok((None, false)),
        });
        let doomed = self.running.close(at, outer);
        let (value, tainted) = if doomed { (None, false) } else { resolved? };
        if self.aborts() {
            return Err(());
        }
        self.running.set(frame, local, State::Settled(value.clone(), tainted));
        Ok((value, tainted))
    }

    fn enter(&mut self) -> Option<(usize, u8)> {
        let nesting = self.nesting.saturating_add(usize::from(self.depth)).saturating_add(1);
        if nesting > limits::FUNCTION_NESTING {
            return None;
        }
        Some((std::mem::replace(&mut self.nesting, nesting), std::mem::replace(&mut self.depth, 0)))
    }

    fn leave(&mut self, (nesting, depth): (usize, u8)) {
        self.nesting = nesting;
        self.depth = depth;
    }

    fn declared(&mut self, frame: usize, declaration: &CustomDeclaration) -> Result<Written, ()> {
        match declaration {
            CustomDeclaration::Wide(wide) => Ok(Some((wide.name().to_owned(), false))),
            CustomDeclaration::Value(value) => {
                let caller = self.running.frame.replace(frame);
                let written = self.evaluated(value);
                self.running.frame = caller;
                written
            }
        }
    }

    fn evaluated(&mut self, value: &CustomValue) -> Result<Written, ()> {
        if !self.spend(value.css.len().saturating_add(1)) {
            return Err(());
        }
        if !value.references {
            return Ok(Some((value.css.to_string(), false)));
        }
        let Some(entered) = self.enter() else { return Err(()) };
        let namespaces = std::mem::replace(&mut self.namespaces, value.namespaces.clone());
        let events = self.taint_events;
        let written = self.separately(|sub| {
            let keeps = std::mem::replace(&mut sub.keeps_style_queries, false);
            let text = match value.plan.as_deref() {
                Some(plan) => sub.plan_text(plan),
                None => sub.walk_text(&value.css, 0),
            };
            sub.keeps_style_queries = keeps;
            text
        });
        self.namespaces = namespaces;
        self.leave(entered);
        Ok(written?.map(|text| (text, self.taint_events > events)))
    }

    fn resolved(&mut self, frame: usize, name: &Name, kind: Option<&Arc<Registration>>, (text, tainted): (String, bool)) -> Result<Found, ()> {
        let text = trim_css(&text);
        let (value, tainted) = match lone_wide_keyword(text) {
            None => (Some(Arc::from(text)), tainted),
            Some(CssWide::Inherit) => self.variable_from(self.running.caller_of(frame), name, 0)?,
            Some(CssWide::Initial) => self.parameter_of(frame, name)?,
            Some(_) => (None, false),
        };
        let value = match (value, kind) {
            (Some(value), Some(kind)) => self.typed(kind, &value, tainted),
            (value, _) => value,
        };
        let tainted = tainted && value.is_some();
        Ok((value, tainted))
    }

    pub(super) fn parameter(&mut self, name: &Name) -> Result<Found, ()> {
        match self.running.frame {
            Some(frame) => self.parameter_of(frame, name),
            None => Ok((None, false)),
        }
    }

    fn parameter_of(&mut self, frame: usize, name: &Name) -> Result<Found, ()> {
        let Some(arguments) = self.running.frames.get(frame).and_then(|f| f.arguments) else { return Ok((None, false)) };
        match self.running.frames.get(arguments).and_then(|f| f.position(name)) {
            Some(parameter) => self.local(arguments, parameter),
            None => Ok((None, false)),
        }
    }

    fn typed(&mut self, kind: &Registration, text: &Arc<str>, tainted: bool) -> Option<Arc<str>> {
        if tainted && taints_a_url(text, &[(0, text.len())]) {
            return None;
        }
        let keyed = self.with_random_keys(text.to_string()).ok()?;
        if !self.spend(kind.syntax.match_cost(&keyed)) {
            return None;
        }
        let computed = match self.measure(|cx, _| kind.syntax.compute(&keyed, cx, None)) {
            Some(computed) => computed.ok().flatten(),
            None => kind.syntax.specified(&keyed),
        }?;
        Some(Arc::from(computed))
    }

    pub(super) fn call(&mut self, input: &mut Parser, name: &str, depth: u8) -> Result<(String, bool), ()> {
        self.element_dependent = true;
        self.running.called = true;
        let mut arguments = Vec::new();
        if !input.is_exhausted() {
            loop {
                let argument = input.parse_until_before(Delimiter::Comma, |i| {
                    let start = i.position();
                    while i.next_including_whitespace_and_comments().is_ok() {}
                    Ok::<_, cssparser::ParseError<()>>(i.slice_from(start))
                });
                arguments.push(argument.map_err(|_| ())?);
                if input.is_exhausted() {
                    break;
                }
                input.expect_comma().map_err(|_| ())?;
            }
        }
        let found = self.scope.calls.and_then(|calls| {
            let tree = match self.running.frame {
                Some(frame) => self.running.frames.get(frame).and_then(|f| f.tree),
                None => self.tree,
            };
            calls.find(tree, &Name::new(name)).map(|function| (calls, function))
        });
        let Some((calls, function)) = found.filter(|(_, function)| arguments.len() <= function.signature.parameters.len()) else {
            self.invalid_result = true;
            return Err(());
        };
        let work = limits::FUNCTION_CALL.saturating_add(function.body.len()).saturating_add(function.signature.parameters.len());
        if !self.spend(work) {
            return Err(());
        }
        let Some(entered) = self.enter() else { return Err(()) };
        let (base, caller) = (self.running.frames.len(), self.running.frame);
        let returned = self.called(calls, &function, &arguments, depth);
        self.running.frames.truncate(base);
        self.running.frame = caller;
        self.leave(entered);
        match returned? {
            Some(written) => Ok(written),
            None => {
                self.invalid_result = true;
                Err(())
            }
        }
    }

    fn called(&mut self, calls: &dyn Calls, function: &Arc<Function>, arguments: &[&str], depth: u8) -> Result<Written, ()> {
        let caller = self.running.frame;
        let mut given = Vec::with_capacity(arguments.len());
        for argument in arguments {
            let events = self.taint_events;
            let text = self.separately(|sub| {
                let keeps = std::mem::replace(&mut sub.keeps_style_queries, false);
                let text = sub.walk_text(argument, depth);
                sub.keeps_style_queries = keeps;
                text
            })?;
            given.push(text.map(|text| (strip_braces(trim_css(&text)).to_owned(), self.taint_events > events)));
        }
        let base = self.running.frames.len();
        let frame = Frame { around: caller, caller, arguments: None, tree: function.tree, locals: Vec::new(), index: FastMap::default() };
        self.running.frames.push(frame);
        let mut given = given.into_iter();
        let mut locals = Vec::with_capacity(function.signature.parameters.len());
        for parameter in &function.signature.parameters {
            let settled = match (given.next(), &parameter.kind) {
                (None, _) if parameter.default.is_none() => return Ok(None),
                (Some(Some((text, tainted))), Some(kind)) => {
                    let value = self.typed(kind, &Arc::from(text), tainted);
                    let tainted = tainted && value.is_some();
                    (value, tainted)
                }
                (Some(Some((text, tainted))), None) => (Some(Arc::from(text)), tainted),
                (Some(None) | None, _) => (None, false),
            };
            let state = match (settled, &parameter.default) {
                ((None, _), Some(default)) => State::Waiting(default.clone()),
                ((value, tainted), _) => State::Settled(value, tainted),
            };
            locals.push(Local { name: parameter.name.clone(), kind: parameter.kind.clone(), state });
        }
        if let Some(frame) = self.running.frames.pop() {
            self.running.frames.push(Frame { locals, ..frame }.indexed());
        }
        let identity = Arc::as_ptr(function);
        if let Some(at) = self.running.contexts.iter().position(|context| *context == Some(identity)) {
            self.running.joins_from(at);
            return Ok(None);
        }
        let (at, outer) = (self.running.contexts.len(), self.running.cycle.take());
        self.running.contexts.push(Some(identity));
        let result = self.body(calls, function, base);
        if self.running.close(at, outer) { Ok(None) } else { result }
    }

    fn body(&mut self, calls: &dyn Calls, function: &Function, base: usize) -> Result<Written, ()> {
        for parameter in 0..function.signature.parameters.len() {
            self.local(base, parameter)?;
        }
        let mut seen = FastSet::default();
        let mut locals = Vec::new();
        let mut result = None;
        for block in function.body.iter().rev() {
            if block.containers.as_deref().is_some_and(|containers| !calls.holds(containers)) {
                continue;
            }
            for (name, declaration) in block.declarations.iter().rev() {
                if !self.spend(1) {
                    return Err(());
                }
                if FunctionDeclarations::is_result(name) {
                    result = result.or(Some(declaration));
                } else if seen.insert(name) {
                    let kind =
                        self.running.frames.get(base).and_then(|f| f.position(name)).and_then(|at| self.running.local(base, at)).and_then(|l| l.kind.clone());
                    locals.push(Local { name: name.clone(), kind, state: State::Waiting(declaration.clone()) });
                }
            }
        }
        locals.reverse();
        let declared = locals.len();
        let caller = self.running.caller_of(base);
        let frame = Frame { around: Some(base), caller, arguments: Some(base), tree: function.tree, locals, index: FastMap::default() };
        self.running.frames.push(frame.indexed());
        for local in 0..declared {
            self.local(base + 1, local)?;
        }
        let Some(result) = result else { return Ok(None) };
        let Some((text, tainted)) = self.declared(base + 1, result)? else { return Ok(None) };
        let text = trim_css(&text);
        Ok(match &function.signature.returns {
            Some(kind) => self.typed(kind, &Arc::from(text), tainted).map(|text| (text.to_string(), tainted)),
            None => Some((text.to_owned(), tainted)),
        })
    }
}
