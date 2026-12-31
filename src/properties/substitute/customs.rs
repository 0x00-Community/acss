use std::collections::HashMap;
use std::sync::Arc;

use super::{Measure, Pending, Readiness, Scope, Substitution, Taint, lone_wide_keyword, taints_a_url};

use crate::properties::CssWide;
use crate::properties::custom::{Name, trim_css};
use crate::style::CustomMap;

const PENDING_SCAN: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolution {
    Unresolved,
    InProgress,
    Done,
}

pub(crate) fn resolve_customs(
    map: &mut CustomMap,
    scope: &Scope,
    pending: Vec<Pending>,
    budget: &mut usize,
    taint: &mut Taint,
    measure: Option<Measure>,
) -> Vec<(Name, CssWide)> {
    let mut reverted = Vec::new();
    let index: HashMap<&Name, usize> =
        if pending.len() > PENDING_SCAN { pending.iter().enumerate().map(|(i, (n, _, _))| (n, i)).collect() } else { HashMap::new() };
    let position = |name: &Name| if pending.len() > PENDING_SCAN { index.get(name).copied() } else { pending.iter().position(|(n, _, _)| n == name) };
    let n = pending.len();
    let mut state = vec![Resolution::Unresolved; n];
    let mut cyclic = vec![false; n];
    let mut stack_at = vec![0usize; n];
    let mut stack: Vec<usize> = Vec::new();
    for root in 0..n {
        if state.get(root) != Some(&Resolution::Unresolved) {
            continue;
        }
        if let Some(at) = stack_at.get_mut(root) {
            *at = stack.len();
        }
        stack.push(root);
        if let Some(s) = state.get_mut(root) {
            *s = Resolution::InProgress;
        }
        while let Some(&v) = stack.last() {
            let Some((name, value, tree)) = pending.get(v) else {
                stack.pop();
                continue;
            };
            let (result, tainted, needs, cycles) = {
                let readiness = |name: &Name| match position(name).and_then(|i| state.get(i)) {
                    Some(Resolution::Unresolved) => Readiness::Unresolved,
                    Some(Resolution::InProgress) => Readiness::InProgress,
                    _ => Readiness::Ready,
                };
                let mut sub = Substitution::new(map, None, scope, *budget, Some(&*taint))
                    .with_namespaces(value.namespaces.clone())
                    .declared_by(name.as_str())
                    .called_from(*tree);
                sub.readiness = Some(&readiness);
                sub.measure = measure;
                sub.cyclic = cyclic.get(v) == Some(&true);
                let result = match value.plan.as_deref() {
                    Some(plan) => sub.run_plan(plan),
                    None => sub.run(&value.css),
                };
                *budget = sub.budget;
                let reads_again = if sub.has_called() { value.css.len() } else { 0 };
                (result, sub.tainted, sub.needs.map(|(name, walked)| (name, walked.max(reads_again))), sub.cycles)
            };
            let lowest = cycles.iter().filter_map(&position).filter_map(|w| stack_at.get(w).copied()).min();
            for u in lowest.and_then(|from| stack.get(from..)).unwrap_or_default() {
                if let Some(c) = cyclic.get_mut(*u) {
                    *c = true;
                }
            }
            if let Some((needed, walked)) = needs {
                *budget = budget.saturating_sub(walked);
                match position(&needed) {
                    Some(w) if state.get(w) == Some(&Resolution::Unresolved) => {
                        if let Some(at) = stack_at.get_mut(w) {
                            *at = stack.len();
                        }
                        stack.push(w);
                        if let Some(s) = state.get_mut(w) {
                            *s = Resolution::InProgress;
                        }
                    }
                    _ => {
                        stack.pop();
                        if let Some(s) = state.get_mut(v) {
                            *s = Resolution::Done;
                        }
                        scope.invalid_at_computed_value_time(map, name);
                    }
                }
                continue;
            }
            stack.pop();
            if let Some(s) = state.get_mut(v) {
                *s = Resolution::Done;
            }
            if cyclic.get(v) == Some(&true) {
                scope.invalid_at_computed_value_time(map, name);
                continue;
            }
            let from_parent = |taint: &mut Taint| {
                if scope.parent_taint.is_some_and(|t| t.contains(name)) && scope.registration(name).is_none_or(|r| r.inherits) {
                    taint.insert(name.clone());
                }
            };
            match result.as_deref().map(|text| (text, lone_wide_keyword(text))) {
                Some((text, None)) => {
                    let text = trim_css(text);
                    let url_from_attribute =
                        tainted && scope.registration(name).is_some_and(|r| !r.syntax.is_universal()) && taints_a_url(text, &[(0, text.len())]);
                    if !url_from_attribute && scope.accepts(name, text, budget) {
                        map.insert(name.clone(), Some(Arc::from(text)));
                        if tainted {
                            taint.insert(name.clone());
                        }
                    } else {
                        scope.invalid_at_computed_value_time(map, name);
                    }
                }
                Some((_, Some(CssWide::Inherit))) => {
                    scope.inherit(map, name);
                    from_parent(taint);
                }
                Some((_, Some(CssWide::Unset))) => {
                    scope.unset(map, name);
                    from_parent(taint);
                }
                Some((_, Some(wide @ (CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule)))) => {
                    map.remove(name);
                    reverted.push((name.clone(), wide));
                }
                Some((_, Some(CssWide::Initial))) => {
                    map.remove(name);
                }
                None => scope.invalid_at_computed_value_time(map, name),
            }
        }
    }
    reverted
}
