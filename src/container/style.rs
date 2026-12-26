use std::cell::Cell;
use std::sync::Arc;

use cssparser::{Parser, Token};

use crate::cascade::{Surroundings, settled};
use crate::limits;
use crate::properties::CssWide;
use crate::properties::custom::{CustomDeclaration, CustomValue, Name, trim_css};
use crate::properties::registry::Registration;
use crate::properties::substitute::{Scope, Substitution, lone_wide_keyword};
use crate::style::ComputedStyle;
use crate::stylesheets::media::{Cmp, Facts, Kleene, Value};
use crate::stylesheets::style_query::{Side, StyleQuery};
use crate::values::Context;
use crate::values::calc::{Accept, Base, Node, Unit, is_math_function, parse_math_function};
use crate::values::length::{LengthPercentage, Range};

pub(super) struct Queried<'a> {
    pub style: &'a ComputedStyle,
    pub scope: Scope<'a>,
    pub around: Surroundings<'a>,
    pub budget: Cell<usize>,
}

struct Mismatch;

type Wanted = Result<Option<Arc<str>>, Mismatch>;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Quantity {
    base: Option<Base>,
    value: f64,
}

impl Quantity {
    fn compare(self, cmp: Cmp, other: Quantity) -> bool {
        let zero = |a: Quantity, b: Quantity| a.base.is_none() && a.value == 0.0 && b.base == Some(Base::Length);
        (self.base == other.base || zero(self, other) || zero(other, self)) && cmp.holds(self.value, other.value)
    }

    fn read(text: &str, cx: &Context) -> Option<Quantity> {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let start = parser.state();
        let token = parser.next().ok()?.clone();
        let quantity = match token {
            Token::Number { value, .. } => Quantity { base: None, value: f64::from(value) },
            Token::Percentage { unit_value, .. } => Quantity { base: Some(Base::Percent), value: f64::from(unit_value) * 100.0 },
            Token::Dimension { value, ref unit, .. } => {
                let unit = Unit::from_name(unit)?;
                let base = unit.base()?;
                if base == Base::Length {
                    parser.reset(&start);
                    let length = LengthPercentage::parse_with(&mut parser, Range::All, false).ok()?;
                    Quantity { base: Some(base), value: f64::from(length.compute(cx, Range::All).resolve(0.0)) }
                } else {
                    Quantity { base: Some(base), value: f64::from(value * unit.canonical_factor()?) }
                }
            }
            Token::Function(ref name) if is_math_function(name) => {
                const KINDS: [(Accept, Option<Base>); 7] = [
                    (Accept::Length, Some(Base::Length)),
                    (Accept::Number, None),
                    (Accept::Percentage, Some(Base::Percent)),
                    (Accept::Angle, Some(Base::Angle)),
                    (Accept::Time, Some(Base::Time)),
                    (Accept::Resolution, Some(Base::Resolution)),
                    (Accept::Frequency, Some(Base::Frequency)),
                ];
                KINDS.into_iter().find_map(|(accept, base)| {
                    parser.reset(&start);
                    parser.next().ok()?;
                    let calc = parse_math_function(&mut parser, name, accept).ok().filter(|c| !c.random)?;
                    let Node::Leaf(leaf) = calc.compute(cx) else { return None };
                    Some(Quantity { base, value: f64::from(leaf.value * leaf.unit.canonical_factor().unwrap_or(1.0)) })
                })?
            }
            _ => return None,
        };
        parser.is_exhausted().then_some(quantity)
    }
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
        let mut substitution = Substitution::new(&style.custom, style.custom_own.as_deref(), &self.scope, self.budget.get(), style.custom_taint.as_deref())
            .with_namespaces(value.namespaces.as_deref());
        let text = match value.plan.as_deref() {
            Some(plan) => substitution.run_plan(plan),
            None => substitution.run(&value.css),
        };
        self.budget.set(substitution.budget);
        text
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

    fn same(&self, a: Option<&Arc<str>>, b: Option<&Arc<str>>) -> Option<bool> {
        Some(match (a, b) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
            (Some(a), Some(b)) if a.len() == b.len() => self.spend(a.len()).then(|| a == b)?,
            (None, None) => true,
            _ => false,
        })
    }

    fn text(&self, value: &CustomValue) -> Option<Arc<str>> {
        if !value.references {
            return self.spend(value.css.len()).then(|| value.css.clone());
        }
        self.substituted(value).map(|text| Arc::from(trim_css(&text)))
    }

    fn wide(&self, name: &Name, wide: CssWide) -> Wanted {
        let registration = self.scope.registration(name);
        let initial = || registration.and_then(|r| r.initial.clone());
        let inherits = registration.is_none_or(|r| r.inherits);
        match wide {
            CssWide::Initial => Ok(initial()),
            CssWide::Unset if !inherits => Ok(initial()),
            CssWide::Inherit | CssWide::Unset => Ok(self.scope.parent_value(name)),
            CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule => Err(Mismatch),
        }
    }

    fn wanted(&self, name: &Name, value: &CustomDeclaration) -> Wanted {
        let value = match value {
            CustomDeclaration::Wide(wide) => return self.wide(name, *wide),
            CustomDeclaration::Value(value) => value,
        };
        let text = self.text(value);
        if value.references
            && let Some(wide) = text.as_deref().and_then(lone_wide_keyword)
        {
            return self.wide(name, wide);
        }
        let Some(registration) = self.scope.registration(name).filter(|r| !r.syntax.is_universal()) else { return Ok(text) };
        let text = text.ok_or(Mismatch)?;
        if !self.spend(registration.syntax.match_cost(&text)) {
            return Err(Mismatch);
        }
        match self.settled(|cx| registration.syntax.compute(&text, cx, self.style.color())) {
            Ok(Some(computed)) => Ok(Some(computed.into())),
            _ => Err(Mismatch),
        }
    }

    fn quantity(&self, side: &Side) -> Option<Quantity> {
        let text = match side {
            Side::Name(name) => self.style.custom_value(name)?,
            Side::Value(CustomDeclaration::Value(value)) => self.text(value)?,
            Side::Value(CustomDeclaration::Wide(_)) => return None,
        };
        if !self.spend(text.len()) {
            return None;
        }
        self.settled(|cx| Quantity::read(trim_css(&text), cx))
    }

    fn fold(&self, items: &[StyleQuery], decided: Kleene, join: impl Fn(Kleene, Kleene) -> Kleene) -> Kleene {
        let mut result = decided.not();
        for item in items {
            result = join(result, self.answer(item));
            if result == decided {
                break;
            }
        }
        result
    }

    pub fn answer(&self, query: &StyleQuery) -> Kleene {
        if !self.spend(limits::STYLE_QUERY_STEP) {
            return Kleene::Unknown;
        }
        match query {
            StyleQuery::Unknown(_) => Kleene::Unknown,
            StyleQuery::Parens(q) => self.answer(q),
            StyleQuery::Not(q) => self.answer(q).not(),
            StyleQuery::And(items) => self.fold(items, Kleene::False, Kleene::and),
            StyleQuery::Or(items) => self.fold(items, Kleene::True, Kleene::or),
            StyleQuery::Has(name) => {
                let value = self.style.custom_value(name);
                let initial = self.scope.registration(name).and_then(|r| r.initial.as_ref());
                match self.same(value.as_ref(), initial) {
                    Some(same) => Kleene::from_bool(value.is_some() && !same),
                    None => Kleene::Unknown,
                }
            }
            StyleQuery::Is(name, value) => {
                let actual = self.style.custom_value(name);
                let Ok(wanted) = self.wanted(name, value) else { return Kleene::False };
                match self.same(actual.as_ref(), wanted.as_ref()) {
                    None => Kleene::Unknown,
                    Some(true) => Kleene::True,
                    Some(false) => Kleene::from_bool(match (&actual, &wanted) {
                        (Some(a), Some(b)) => same_color(self.scope.registration(name), a, b),
                        _ => false,
                    }),
                }
            }
            StyleQuery::Range { first, second, third } => {
                let holds = || {
                    let middle = self.quantity(&second.1)?;
                    let start = self.quantity(first)?.compare(second.0, middle);
                    match third {
                        Some((cmp, side)) => Some(start && middle.compare(*cmp, self.quantity(side)?)),
                        None => Some(start),
                    }
                };
                Kleene::from_bool(holds().unwrap_or(false))
            }
        }
    }
}

fn same_color(registration: Option<&Registration>, a: &str, b: &str) -> bool {
    registration.is_some_and(|r| r.syntax.is_one_color()) && crate::values::color::equivalent(a, b)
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
