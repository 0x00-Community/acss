use std::sync::Arc;

use super::{Rule, StyleRule, Stylesheet};
use crate::properties::Declaration;
use crate::properties::block::{BlockBuilder, Entry};
use crate::selectors::{CUE, Complex, Compound, INSIDE_CUE, NsMatch, PartNames, Parted, SelectorList, Simple};

fn matches_nameless(simple: &Simple) -> bool {
    let any = |list: &SelectorList| list.0.iter().any(|c| c.combinators.is_empty() && c.compounds.iter().all(|c| c.0.iter().all(matches_nameless)));
    match simple {
        Simple::Universal(ns) => !matches!(ns, NsMatch::Url { .. }),
        Simple::Is(list) | Simple::Where(list) => any(list),
        Simple::Not(list) => !any(list),
        _ => false,
    }
}

fn of_track(complex: &Complex, track: &str) -> Option<Complex> {
    let [compound] = complex.compounds.as_slice() else { return None };
    let Parted { host, names, part } = compound.parted()?;
    if !names.of_cue() || !host.iter().all(matches_nameless) || complex.relative.is_some() {
        return None;
    }
    let (name, inside) = match names {
        PartNames::Given(_) => (CUE, None),
        PartNames::Cue(list) => (INSIDE_CUE, Some(Simple::Is(list.clone()))),
    };
    let simples = std::iter::once(Simple::Part([name.into(), track.into()].into())).chain(inside).chain(part.iter().cloned());
    Some(Complex { compounds: vec![Compound(simples.collect())], ..complex.clone() })
}

fn loads_nothing(decl: &Declaration) -> bool {
    let mut css = String::new();
    decl.value_css(&mut css);
    css.make_ascii_lowercase();
    match decl {
        Declaration::Unparsed(..) | Declaration::Custom(..) => !["\\", "url(", "src(", "image-set("].iter().any(|text| css.contains(text)),
        _ => css.split("url(\"").skip(1).all(|url| url.starts_with("data:")),
    }
}

fn style(rule: StyleRule, track: &str) -> Option<StyleRule> {
    let selectors: Vec<Complex> = rule.selectors.0.iter().filter_map(|complex| of_track(complex, track)).collect();
    if selectors.is_empty() {
        return None;
    }
    let mut block = BlockBuilder::default();
    for Entry { decl, important } in rule.block.entries().iter().filter(|entry| loads_nothing(&entry.decl)) {
        block.push_parsed(decl.clone(), *important);
    }
    Some(StyleRule { selectors: Arc::new(SelectorList(selectors)), block: Arc::new(block.finish()), nest: None, nested: Vec::new(), ..rule })
}

fn rules_of(rules: Vec<Rule>, track: &str) -> Vec<Rule> {
    let kept = rules.into_iter().filter_map(|rule| match rule {
        Rule::Style(rule) => style(rule, track).map(Rule::Style),
        Rule::Media { media, rules } => Some(Rule::Media { media, rules: rules_of(rules, track) }),
        Rule::Supports { enabled, text, rules } => Some(Rule::Supports { enabled, text, rules: rules_of(rules, track) }),
        _ => None,
    });
    kept.collect()
}

impl Stylesheet {
    pub(crate) fn of_captions(self, track: &str) -> Stylesheet {
        Stylesheet { rules: rules_of(self.rules, track), sources: Vec::new(), ..self }
    }
}
