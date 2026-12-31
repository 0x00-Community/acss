use std::sync::Arc;

use cssparser::{Parser, Token};

use crate::limits;
use crate::properties::CssWide;
use crate::properties::custom::{CustomDeclaration, CustomValue, Name, trim_css};
use crate::properties::registry::Registration;
use crate::properties::substitute::lone_wide_keyword;
use crate::stylesheets::media::{Cmp, Kleene};
use crate::stylesheets::style_query::{Side, StyleQuery};
use crate::values::calc::{Accept, Base, Node, Unit, is_math_function, parse_math_function};
use crate::values::length::{LengthPercentage, Range};
use crate::values::{AbsoluteColor, Context};

pub(crate) struct Mismatch;

pub(crate) type Wanted = Result<Option<Arc<str>>, Mismatch>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Quantity {
    base: Option<Base>,
    value: f64,
}

impl Quantity {
    fn compare(self, cmp: Cmp, other: Quantity) -> bool {
        let zero = |a: Quantity, b: Quantity| a.base.is_none() && a.value == 0.0 && b.base == Some(Base::Length);
        (self.base == other.base || zero(self, other) || zero(other, self)) && cmp.holds(self.value, other.value)
    }

    fn read(text: &str, random: bool, cx: &Context) -> Option<Quantity> {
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
                    let calc = parse_math_function(&mut parser, name, accept).ok().filter(|c| random || !c.random)?;
                    let Node::Leaf(leaf) = calc.compute(cx) else { return None };
                    Some(Quantity { base, value: f64::from(leaf.value * leaf.unit.canonical_factor().unwrap_or(1.0)) })
                })?
            }
            _ => return None,
        };
        parser.is_exhausted().then_some(quantity)
    }
}

pub(crate) trait Element {
    const INVALID_IS_INITIAL: bool;
    const RANDOM: bool;

    fn spend(&mut self, amount: usize) -> bool;
    fn value(&mut self, name: &Name) -> Option<Arc<str>>;
    fn substituted(&mut self, value: &CustomValue) -> Option<String>;
    fn registration(&self, name: &Name) -> Option<Arc<Registration>>;
    fn initial(&mut self, name: &Name) -> Option<Arc<str>> {
        self.registration(name).and_then(|r| r.initial.clone())
    }
    fn parent_value(&mut self, name: &Name) -> Option<Arc<str>>;
    fn measure<T>(&mut self, then: impl FnOnce(&Context, &AbsoluteColor) -> T) -> Option<T>;

    fn text(&mut self, value: &CustomValue) -> Option<Arc<str>> {
        if !value.references {
            return self.spend(value.css.len()).then(|| value.css.clone());
        }
        self.substituted(value).map(|text| Arc::from(trim_css(&text)))
    }

    fn same(&mut self, a: Option<&Arc<str>>, b: Option<&Arc<str>>) -> Option<bool> {
        Some(match (a, b) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
            (Some(a), Some(b)) if a.len() == b.len() => self.spend(a.len()).then(|| a == b)?,
            (None, None) => true,
            _ => false,
        })
    }

    fn wide(&mut self, name: &Name, wide: CssWide) -> Wanted {
        let inherits = self.registration(name).is_none_or(|r| r.inherits);
        match wide {
            CssWide::Initial => Ok(self.initial(name)),
            CssWide::Unset if !inherits => Ok(self.initial(name)),
            CssWide::Inherit | CssWide::Unset => Ok(self.parent_value(name)),
            CssWide::Revert | CssWide::RevertLayer | CssWide::RevertRule => Err(Mismatch),
        }
    }

    fn wanted(&mut self, name: &Name, value: &CustomDeclaration) -> Wanted {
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
        let Some(registration) = self.registration(name).filter(|r| !r.syntax.is_universal()) else {
            return if text.is_some() || Self::INVALID_IS_INITIAL { Ok(text) } else { Err(Mismatch) };
        };
        let text = text.ok_or(Mismatch)?;
        if !self.spend(registration.syntax.match_cost(&text)) {
            return Err(Mismatch);
        }
        match self.measure(|cx, color| registration.syntax.compute(&text, cx, Some(color))) {
            Some(Ok(Some(computed))) => Ok(Some(computed.into())),
            _ => Err(Mismatch),
        }
    }

    fn quantity(&mut self, side: &Side) -> Option<Quantity> {
        let text = match side {
            Side::Name(name) => self.value(name)?,
            Side::Value(CustomDeclaration::Value(value)) => self.text(value)?,
            Side::Value(CustomDeclaration::Wide(_)) => return None,
        };
        if !self.spend(text.len()) {
            return None;
        }
        self.measure(|cx, _| Quantity::read(trim_css(&text), Self::RANDOM, cx)).flatten()
    }

    fn fold(&mut self, items: &[StyleQuery], decided: Kleene, join: impl Fn(Kleene, Kleene) -> Kleene) -> Kleene {
        let mut result = decided.not();
        for item in items {
            result = join(result, self.answer(item));
            if result == decided {
                break;
            }
        }
        result
    }

    fn answer(&mut self, query: &StyleQuery) -> Kleene {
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
                let value = self.value(name);
                let initial = self.registration(name).and_then(|r| r.initial.clone());
                match self.same(value.as_ref(), initial.as_ref()) {
                    Some(same) => Kleene::from_bool(value.is_some() && !same),
                    None => Kleene::Unknown,
                }
            }
            StyleQuery::Is(name, value) => {
                let actual = self.value(name);
                let Ok(wanted) = self.wanted(name, value) else { return Kleene::False };
                match self.same(actual.as_ref(), wanted.as_ref()) {
                    None => Kleene::Unknown,
                    Some(true) => Kleene::True,
                    Some(false) => Kleene::from_bool(match (&actual, &wanted) {
                        (Some(a), Some(b)) => same_color(self.registration(name).as_deref(), a, b),
                        _ => false,
                    }),
                }
            }
            StyleQuery::Range { first, second, third } => {
                let mut holds = || {
                    let middle = self.quantity(&second.1)?;
                    let start = self.quantity(first)?.compare(second.0, middle);
                    match third {
                        Some((cmp, side)) => {
                            let end = self.quantity(side)?;
                            Some(start && middle.compare(*cmp, end))
                        }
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
