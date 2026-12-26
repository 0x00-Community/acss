use std::cell::Cell;
use std::sync::Arc;

use crate::cascade::{Surroundings, settled};
use crate::properties::custom::{CustomValue, Name};
use crate::properties::registry::Registration;
use crate::properties::substitute::{Scope, Substitution};
use crate::style::ComputedStyle;
use crate::style_question::Element;
use crate::stylesheets::media::{Facts, Kleene, Value};
use crate::stylesheets::style_query::StyleQuery;
use crate::values::{AbsoluteColor, Context};

pub(super) struct Queried<'a> {
    pub style: &'a ComputedStyle,
    pub scope: Scope<'a>,
    pub around: Surroundings<'a>,
    pub budget: Cell<usize>,
}

impl Queried<'_> {
    pub fn settled<T>(&self, then: impl FnOnce(&Context) -> T) -> T {
        settled(&self.around, &self.style.groups, then)
    }

    pub fn substituted(&self, value: &CustomValue) -> Option<String> {
        if !self.spend(value.css.len()) {
            return None;
        }
        let style = self.style;
        let measure = |then: &mut dyn FnMut(&Context, &AbsoluteColor)| self.settled(|cx| then(cx, style.color()));
        let mut substitution = Substitution::new(&style.custom, style.custom_own.as_deref(), &self.scope, self.budget.get(), style.custom_taint.as_deref())
            .with_namespaces(value.namespaces.as_deref())
            .measured_by(&measure);
        let text = match value.plan.as_deref() {
            Some(plan) => substitution.run_plan(plan),
            None => substitution.run(&value.css),
        };
        self.budget.set(substitution.budget);
        text
    }

    pub fn answer(&self, query: &StyleQuery) -> Kleene {
        Asked(self).answer(query)
    }

    fn spend(&self, amount: usize) -> bool {
        match self.budget.get().checked_sub(amount) {
            Some(left) => {
                self.budget.set(left);
                true
            }
            None => false,
        }
    }
}

impl Facts for Queried<'_> {
    fn actual(&self, _name: &str) -> Option<Value> {
        None
    }

    fn number(&self, _value: &Value) -> Option<f64> {
        None
    }

    fn style(&self, query: &StyleQuery) -> Kleene {
        self.answer(query)
    }
}

struct Asked<'q, 'a>(&'q Queried<'a>);

impl Element for Asked<'_, '_> {
    const INVALID_IS_INITIAL: bool = true;
    const RANDOM: bool = false;

    fn spend(&mut self, amount: usize) -> bool {
        self.0.spend(amount)
    }

    fn value(&mut self, name: &Name) -> Option<Arc<str>> {
        self.0.style.custom_value(name)
    }

    fn substituted(&mut self, value: &CustomValue) -> Option<String> {
        self.0.substituted(value)
    }

    fn registration(&self, name: &Name) -> Option<Arc<Registration>> {
        self.0.scope.registered(name).cloned()
    }

    fn parent_value(&self, name: &Name) -> Option<Arc<str>> {
        self.0.scope.parent_value(name)
    }

    fn measure<T>(&mut self, then: impl FnOnce(&Context, &AbsoluteColor) -> T) -> Option<T> {
        Some(self.0.settled(|cx| then(cx, self.0.style.color())))
    }
}
