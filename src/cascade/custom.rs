use crate::hash::{FastMap, FastSet};
use std::sync::Arc;

use super::{Floor, Inputs, Pick, Sequence};

use crate::functions::{Calls, Reading};
use crate::limits;
use crate::properties::custom::{CustomDeclaration, Name};
use crate::properties::substitute::{Measure, Pending, Scope, Taint, resolve_customs};
use crate::properties::{CssWide, Declaration, LonghandId};
use crate::source::AppliedSource;
use crate::style::CustomMap;
use crate::tree::NodeId;
use crate::values::Context;

pub(super) struct Customs<'s> {
    pub(super) inherited: Arc<CustomMap>,
    pub(super) own: Option<Arc<CustomMap>>,
    pub(super) taint: Option<Arc<Taint>>,
    pub(super) typed: Vec<(Name, Option<&'s url::Url>)>,
    pub(super) readers: Vec<Pending>,
    pub(super) cycles: UnitCycles,
}

#[derive(Clone, Copy, Default)]
pub(super) struct UnitCycles {
    pub(super) font_size: bool,
    pub(super) line_height: bool,
}

fn unit_edges(text: &str, is_root: bool) -> (bool, bool) {
    fn scan(input: &mut cssparser::Parser, is_root: bool, depth: u8, found: &mut (bool, bool)) {
        if depth > limits::PARSE_NESTING {
            return;
        }
        while let Ok(token) = input.next_including_whitespace_and_comments() {
            match token.clone() {
                cssparser::Token::Dimension { unit, .. } => {
                    let unit = unit.to_ascii_lowercase();
                    let font = matches!(unit.as_str(), "em" | "ex" | "cap" | "ch" | "ic")
                        || (is_root && matches!(unit.as_str(), "rem" | "rex" | "rcap" | "rch" | "ric"));
                    let line = unit == "lh" || (is_root && unit == "rlh");
                    found.0 |= font;
                    found.1 |= line;
                }
                cssparser::Token::Function(_)
                | cssparser::Token::ParenthesisBlock
                | cssparser::Token::SquareBracketBlock
                | cssparser::Token::CurlyBracketBlock => {
                    let _ = input.parse_nested_block(|i| {
                        scan(i, is_root, depth.saturating_add(1), found);
                        Ok::<(), cssparser::ParseError<()>>(())
                    });
                }
                _ => {}
            }
        }
    }
    let mut found = (false, false);
    let mut parser = cssparser::Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    scan(&mut parser, is_root, 0, &mut found);
    found
}

type Read<'a> = dyn Fn(&Pick, &str) -> Vec<Name> + 'a;

fn readers_of_typed(
    typed: &[(Name, Option<&url::Url>)],
    order: &[&Name],
    picks: &FastMap<&Name, Pick>,
    read: &Read,
    value_of: &dyn Fn(&Name) -> Option<Pending>,
) -> Vec<Pending> {
    let mut reached: FastSet<&Name> = FastSet::default();
    let mut readers: FastMap<Name, Vec<&Name>> = FastMap::default();
    if typed.is_empty() {
        return Vec::new();
    }
    for &name in order {
        if let Some(pick) = picks.get(name)
            && let Some(Declaration::Custom(_, CustomDeclaration::Value(v))) = pick.get()
            && v.references
        {
            for source in v.names.iter().cloned().chain(read(pick, &v.css)) {
                readers.entry(source).or_default().push(name);
            }
        }
    }
    let mut todo: Vec<&Name> = typed.iter().map(|(name, _)| name).collect();
    while let Some(name) = todo.pop() {
        for &reader in readers.get(name).into_iter().flatten() {
            if reached.insert(reader) {
                todo.push(reader);
            }
        }
    }
    for (name, _) in typed {
        reached.remove(name);
    }
    order.iter().filter(|name| reached.contains(*name)).filter_map(|name| value_of(name)).collect()
}

pub(super) fn read_computed(custom: &mut Customs, inputs: &Inputs, measure: Measure) {
    let readers = std::mem::take(&mut custom.readers);
    if readers.is_empty() {
        return;
    }
    let scope = scope(inputs);
    let names: Vec<Name> = readers.iter().map(|(name, _, _)| name.clone()).collect();
    let mut map = CustomMap::over(&custom.inherited);
    for (name, value) in custom.own.iter().flat_map(|own| own.to_map()) {
        map.insert(name, value);
    }
    let before = custom.taint.take();
    let mut taint = before.as_deref().cloned().unwrap_or_default();
    for name in &names {
        taint.remove(name);
    }
    let mut budget = limits::VAR_ELEMENT;
    let reverted = resolve_customs(&mut map, &scope, readers, &mut budget, &mut taint, Some(measure));
    for name in names {
        if reverted.iter().any(|(reverted, _)| *reverted == name) {
            taint.remove(&name);
            if before.as_ref().is_some_and(|t| t.contains(&name)) {
                taint.insert(name);
            }
            continue;
        }
        let target = match custom.own.as_mut() {
            Some(own) if scope.registration(&name).is_some_and(|r| !r.inherits) => own,
            _ => &mut custom.inherited,
        };
        let value = map.get(&name);
        if target.get(&name) == value {
            continue;
        }
        match value.cloned() {
            Some(value) => Arc::make_mut(target).insert(name, value),
            None => _ = Arc::make_mut(target).remove(&name),
        }
    }
    custom.taint = match before {
        Some(before) if *before == taint => Some(before),
        _ if taint.is_empty() => None,
        _ => Some(Arc::new(taint)),
    };
}

type TreeOf<'a> = dyn Fn(AppliedSource) -> Option<NodeId> + 'a;

fn read_by_calls<'a>(seq: &'a Sequence, calls: Option<&'a dyn Calls>, tree_of: &'a TreeOf) -> impl Fn(&Pick, &str) -> Vec<Name> + 'a {
    let reading = calls.map(Reading::new);
    move |pick, text| match (&reading, pick) {
        (Some(reading), Pick::Decided(item)) => reading.names(tree_of(seq.source_of(item)), text),
        _ => Vec::new(),
    }
}

fn referenced(pick: Pick, read: &Read) -> Vec<Name> {
    match pick.get() {
        Some(Declaration::Unparsed(_, u)) => {
            let mut names = crate::properties::substitute::references(&u.css);
            names.extend(read(&pick, &u.css));
            names
        }
        _ => Vec::new(),
    }
}

fn unit_cycles<'s>(
    seq: &'s Sequence<'s>,
    order: &[&Name],
    picks: &FastMap<&Name, Pick<'s>>,
    map: &CustomMap,
    scope: &Scope,
    is_root: bool,
    read: &Read,
) -> Option<(Vec<Name>, UnitCycles)> {
    let (mut font, mut line) = (Pick::Undecided(Floor::Open), Pick::Undecided(Floor::Open));
    for item in &seq.items {
        match item.decl.longhand() {
            Some(LonghandId::FontSize) => font.offer(item),
            Some(LonghandId::LineHeight) => line.offer(item),
            _ => {}
        }
    }
    let (font_refs, line_refs) = (referenced(font, read), referenced(line, read));
    if !font_refs.iter().chain(&line_refs).any(|n| picks.contains_key(n)) {
        return None;
    }
    let index: FastMap<&Name, usize> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let declared = |names: &[Name]| -> Vec<usize> { names.iter().filter_map(|n| index.get(n).copied()).collect() };
    let (font_node, line_node) = (order.len(), order.len() + 1);
    let mut edges: Vec<Vec<usize>> = Vec::with_capacity(order.len() + 2);
    for name in order {
        let mut out = Vec::new();
        if let Some(pick) = picks.get(name)
            && let Some(Declaration::Custom(_, CustomDeclaration::Value(v))) = pick.get()
        {
            out = declared(&v.names);
            out.extend(declared(&read(pick, &v.css)));
        }
        if scope.registration(name).is_some_and(|r| !r.syntax.is_universal())
            && let Some(Some(text)) = map.get(name)
        {
            let (to_font, to_line) = unit_edges(text, is_root);
            if to_font {
                out.push(font_node);
            }
            if to_line {
                out.push(line_node);
            }
        }
        edges.push(out);
    }
    edges.push(declared(&font_refs));
    edges.push(declared(&line_refs));
    let mut backward: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            if let Some(list) = backward.get_mut(to) {
                list.push(from);
            }
        }
    }
    let reach = |graph: &[Vec<usize>], start: usize| -> Vec<bool> {
        let mut seen = vec![false; graph.len()];
        let mut stack: Vec<usize> = graph.get(start).cloned().unwrap_or_default();
        while let Some(v) = stack.pop() {
            match seen.get_mut(v) {
                Some(s) if !*s => *s = true,
                _ => continue,
            }
            stack.extend(graph.get(v).into_iter().flatten().copied());
        }
        seen
    };
    let mut members = vec![false; edges.len()];
    for node in [font_node, line_node] {
        let (forward, back) = (reach(&edges, node), reach(&backward, node));
        for (i, m) in members.iter_mut().enumerate() {
            *m |= forward.get(i).copied().unwrap_or(false) && back.get(i).copied().unwrap_or(false);
        }
    }
    let cycles = UnitCycles { font_size: members.get(font_node).copied().unwrap_or(false), line_height: members.get(line_node).copied().unwrap_or(false) };
    let names: Vec<Name> = order.iter().enumerate().filter(|(i, _)| members.get(*i).copied().unwrap_or(false)).map(|(_, n)| (*n).clone()).collect();
    (cycles.font_size || cycles.line_height).then_some((names, cycles))
}

pub(super) fn font_referenced(seq: &Sequence, custom: &Customs, calls: Option<&dyn Calls>, tree_of: &TreeOf) -> FastSet<Name> {
    let mut found = FastSet::default();
    if custom.typed.is_empty() {
        return found;
    }
    let mut customs: FastMap<&Name, Pick> = FastMap::default();
    let mut fonts: FastMap<LonghandId, Pick> = FastMap::default();
    for item in &seq.items {
        match item.decl {
            Declaration::Custom(name, _) => customs.entry(name).or_insert(Pick::Undecided(Floor::Open)).offer(item),
            decl => {
                if let Some(id) = decl.longhand().filter(|id| id.name().starts_with("font-")) {
                    fonts.entry(id).or_insert(Pick::Undecided(Floor::Open)).offer(item);
                }
            }
        }
    }
    let read = read_by_calls(seq, calls, tree_of);
    let mut todo: Vec<Name> = fonts.into_values().flat_map(|pick| referenced(pick, &read)).collect();
    while let Some(name) = todo.pop() {
        if found.contains(&name) {
            continue;
        }
        if let Some(pick) = customs.get(&name)
            && let Some(Declaration::Custom(_, CustomDeclaration::Value(v))) = pick.get()
        {
            todo.extend(v.names.iter().filter(|n| !found.contains(*n)).cloned());
            todo.extend(read(pick, &v.css));
        }
        found.insert(name);
    }
    found
}

pub(super) fn compute_typed<'s: 'c, 'c>(
    custom: &mut Customs<'s>,
    inputs: &Inputs,
    cx: &Context<'c>,
    color: &crate::values::AbsoluteColor,
    budget: &mut usize,
) -> bool {
    let Some(registry) = inputs.registry else { return false };
    let scope = scope(inputs);
    let mut changed = false;
    for (name, base) in std::mem::take(&mut custom.typed) {
        cx.base.set(base);
        let Some(registration) = registry.get(&name) else { continue };
        let map = match (registration.inherits, custom.own.as_mut()) {
            (true, _) => &mut custom.inherited,
            (false, Some(own)) => own,
            (false, None) => continue,
        };
        let Some(Some(text)) = map.get(&name) else { continue };
        let mut simplified = None;
        if crate::values::random::may_contain_random(text) {
            simplified = crate::values::random::simplify_keys_charged(text, name.as_str(), 0, budget).map(|(text, _)| text);
        }
        let source: &str = simplified.as_deref().unwrap_or(text);
        let cost = registration.syntax.match_cost(source);
        let computed = if cost > *budget {
            None
        } else {
            *budget -= cost;
            match registration.syntax.compute(source, cx, Some(color)) {
                Ok(Some(computed)) if computed == **text => continue,
                Ok(Some(computed)) if computed.len() <= *budget => Some(computed),
                Ok(Some(_)) | Err(_) => None,
                Ok(None) => continue,
            }
        };
        changed = true;
        match computed {
            Some(computed) => {
                *budget -= computed.len();
                Arc::make_mut(map).insert(name, Some(Arc::from(computed)));
            }
            None => {
                let mut taint = custom.taint.take().map(Arc::unwrap_or_clone).unwrap_or_default();
                scope.invalid_at_computed_value_time(Arc::make_mut(map), &mut taint, &name);
                custom.taint = Some(taint).filter(|t| !t.is_empty()).map(Arc::new);
            }
        }
    }
    cx.base.set(None);
    changed
}

pub(super) fn scope<'a>(inputs: &'a Inputs) -> Scope<'a> {
    Scope {
        parent: inputs.parent.map(|p| &*p.custom),
        parent_own: inputs.parent.and_then(|p| p.custom_own.as_deref()),
        parent_taint: inputs.parent.and_then(|p| p.custom_taint.as_deref()),
        registry: inputs.registry.map(|r| &**r),
        attr: inputs.attr,
        env: inputs.env,
        calls: inputs.calls,
    }
}

pub(super) fn customs<'s>(seq: &'s Sequence<'s>, inputs: &Inputs, budget: &mut usize, measure: Measure) -> Customs<'s> {
    let parent_map = inputs.parent.map(|p| p.custom.clone()).unwrap_or_default();
    let scope = scope(inputs);
    let mut starts: FastMap<&Name, Pick> = FastMap::default();
    let mut rounds = 0;
    let mut forced: FastSet<Name> = FastSet::default();
    let mut cycles: Option<UnitCycles> = None;
    let start_budget = *budget;
    loop {
        let mut picks: FastMap<&Name, Pick> = FastMap::default();
        let mut order: Vec<&Name> = Vec::new();
        for item in &seq.items {
            if let Declaration::Custom(name, _) = item.decl {
                let pick = picks.entry(name).or_insert_with(|| {
                    order.push(name);
                    starts.get(name).copied().unwrap_or(Pick::Undecided(Floor::Open))
                });
                pick.offer(item);
            }
        }
        let mut taint: Taint = match scope.parent_taint {
            Some(parent) => parent.iter().filter(|n| scope.registration(n).is_none_or(|r| r.inherits)).cloned().collect(),
            None => Taint::new(),
        };
        let shared = |taint: Taint| match (inputs.parent.and_then(|p| p.custom_taint.as_ref()), taint.is_empty()) {
            (_, true) => None,
            (Some(parent), false) if **parent == taint => Some(parent.clone()),
            (_, false) => Some(Arc::new(taint)),
        };
        if order.is_empty() {
            return Customs { inherited: parent_map, own: None, taint: shared(taint), typed: Vec::new(), readers: Vec::new(), cycles: UnitCycles::default() };
        }
        let mut map = CustomMap::over(&parent_map);
        let mut pending = Vec::new();
        let tree_of = |pick: &Pick| match pick {
            Pick::Decided(item) => inputs.calls.and_then(|_| (inputs.tree_of)(seq.source_of(item))),
            _ => None,
        };
        for name in &order {
            let Some(pick) = picks.get(name) else { continue };
            taint.remove(*name);
            if forced.contains(*name) {
                scope.invalid_at_computed_value_time(&mut map, &mut taint, name);
                continue;
            }
            match pick.get() {
                Some(Declaration::Custom(_, CustomDeclaration::Value(v))) if v.references => {
                    pending.push(((*name).clone(), v.clone(), tree_of(pick)));
                }
                Some(Declaration::Custom(_, CustomDeclaration::Value(v))) => {
                    if scope.accepts(name, &v.css, budget) {
                        map.insert((*name).clone(), Some(v.css.clone()));
                        if v.tainted {
                            taint.insert((*name).clone());
                        }
                    } else {
                        scope.invalid_at_computed_value_time(&mut map, &mut taint, name);
                    }
                }
                Some(Declaration::Custom(_, CustomDeclaration::Wide(CssWide::Initial))) => {
                    map.remove(name);
                }
                Some(Declaration::Custom(_, CustomDeclaration::Wide(CssWide::Inherit))) => scope.inherit(&mut map, &mut taint, name),
                _ => scope.unset(&mut map, &mut taint, name),
            }
        }
        let reverted = resolve_customs(&mut map, &scope, pending, budget, &mut taint, Some(measure));
        if reverted.is_empty() || rounds == limits::VAR_REVERTS {
            if cycles.is_none() {
                let found = unit_cycles(seq, &order, &picks, &map, &scope, inputs.is_root, &read_by_calls(seq, inputs.calls, inputs.tree_of));
                cycles = Some(found.as_ref().map(|(_, c)| *c).unwrap_or_default());
                if let Some((names, _)) = found {
                    forced = names.into_iter().collect();
                    *budget = start_budget;
                    continue;
                }
            }
            let mut own = CustomMap::new();
            for name in &order {
                if scope.registration(name).is_some_and(|r| !r.inherits)
                    && let Some(value) = map.remove(name)
                {
                    own.insert((*name).clone(), value);
                }
            }
            let typed: Vec<_> = order
                .iter()
                .filter(|n| scope.registration(n).is_some_and(|r| !r.syntax.is_universal()))
                .map(|n| {
                    let base = match picks.get(n) {
                        Some(Pick::Decided(item)) => item.base,
                        _ => None,
                    };
                    ((*n).clone(), base)
                })
                .collect();
            let readers = readers_of_typed(&typed, &order, &picks, &read_by_calls(seq, inputs.calls, inputs.tree_of), &|name| {
                let pick = picks.get(name).filter(|_| !forced.contains(name))?;
                match pick.get() {
                    Some(Declaration::Custom(_, CustomDeclaration::Value(v))) => Some((name.clone(), v.clone(), tree_of(pick))),
                    _ => None,
                }
            });
            let inherited = if map.adds_nothing_to(&parent_map) { parent_map.clone() } else { Arc::new(map) };
            return Customs {
                inherited,
                own: if own.is_empty() { None } else { Some(Arc::new(own)) },
                taint: shared(taint),
                typed,
                readers,
                cycles: cycles.unwrap_or_default(),
            };
        }
        rounds += 1;
        for (name, wide) in reverted {
            if let Some((name, Pick::Decided(item))) = picks.get_key_value(&name) {
                starts.insert(*name, Pick::below(wide, &item.priority));
            }
        }
    }
}
