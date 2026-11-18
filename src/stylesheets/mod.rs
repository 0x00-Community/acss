pub mod media;
pub mod supports;

use std::sync::Arc;

use cssparser::{AtRuleParser, CowRcStr, Parser, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser};

use crate::atom::Atoms;
use crate::limits;
use crate::properties::block::parse_rule_body;
use crate::properties::custom::Name;
use crate::properties::registry::Registration;
use crate::properties::{DeclarationBlock, ParseMode};
use crate::selectors::{Namespaces, ParseContext, SelectorList, parse_list};
use crate::values::{PResult, invalid};
pub use media::MediaList;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Origin {
    UserAgent,
    User,
    Author,
}

pub type LayerName = Vec<Box<str>>;

#[derive(Debug)]
pub(crate) struct StyleRule {
    pub selectors: Arc<SelectorList>,
    pub block: Arc<DeclarationBlock>,
}

#[derive(Debug)]
pub(crate) enum Rule {
    Style(StyleRule),
    Media { media: MediaList, rules: Vec<Rule> },
    Supports { enabled: bool, rules: Vec<Rule> },
    LayerBlock { name: Option<LayerName>, rules: Vec<Rule> },
    LayerStatement(Vec<LayerName>),
    Import { url: String },
    Property { name: Name, registration: Arc<Registration> },
    Ignored,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseStats {
    pub pseudo_element_selectors: usize,
    pub nested_style_rules: usize,
    pub ignored_at_rules: usize,
    pub invalid_rules: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Stylesheet {
    pub rules: Vec<Rule>,
    pub stats: ParseStats,
}

const IGNORED_AT_RULES: &[&str] = &[
    "keyframes",
    "-webkit-keyframes",
    "font-face",
    "counter-style",
    "page",
    "container",
    "scope",
    "starting-style",
    "font-feature-values",
    "font-palette-values",
    "position-try",
    "view-transition",
];

enum Prelude {
    Media(MediaList),
    Supports(bool),
    Layer(Vec<LayerName>),
    Import(String),
    Namespace(Option<String>, String),
    Property(Name),
    Ignored,
}

#[derive(Default)]
struct Descriptors {
    syntax: Option<String>,
    inherits: Option<bool>,
    initial: Option<String>,
}

impl<'i> cssparser::DeclarationParser<'i> for Descriptors {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        match name.to_ascii_lowercase().as_str() {
            "syntax" => {
                let text = input.expect_string()?.as_ref().to_owned();
                input.expect_exhausted()?;
                self.syntax = Some(text);
            }
            "inherits" => {
                let ident = input.expect_ident()?.to_ascii_lowercase();
                input.expect_exhausted()?;
                self.inherits = Some(match ident.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return invalid(),
                });
            }
            "initial-value" => {
                let start = input.position();
                while input.next_including_whitespace_and_comments().is_ok() {}
                self.initial = Some(input.slice_from(start).to_owned());
            }
            _ => return invalid(),
        }
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for Descriptors {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Descriptors {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for Descriptors {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

fn property_descriptors(input: &mut Parser) -> Option<Registration> {
    let mut descriptors = Descriptors::default();
    RuleBodyParser::new(input, &mut descriptors).for_each(drop);
    let syntax = descriptors.syntax.take()?;
    let inherits = descriptors.inherits?;
    Registration::new(&syntax, inherits, descriptors.initial.as_deref()).ok()
}

struct TopParser<'a> {
    atoms: &'a mut Atoms,
    mode: ParseMode,
    stats: ParseStats,
    seen_other: bool,
    nested: bool,
    namespaces: Arc<Namespaces>,
}

fn parse_layer_name(input: &mut Parser) -> PResult<LayerName> {
    let mut name = vec![Box::<str>::from(input.expect_ident()?.as_ref())];
    loop {
        let state = input.state();
        match input.next_including_whitespace() {
            Ok(cssparser::Token::Delim('.')) => {}
            _ => {
                input.reset(&state);
                break;
            }
        }
        match input.next_including_whitespace() {
            Ok(cssparser::Token::Ident(segment)) => name.push(Box::from(segment.as_ref())),
            _ => return invalid(),
        }
    }
    Ok(name)
}

impl TopParser<'_> {
    fn rules_in(&mut self, input: &mut Parser) -> Vec<Rule> {
        let mut nested = TopParser {
            atoms: &mut *self.atoms,
            mode: self.mode,
            stats: ParseStats::default(),
            seen_other: true,
            nested: true,
            namespaces: Arc::clone(&self.namespaces),
        };
        let mut rules = Vec::new();
        let mut invalid_rules = 0;
        {
            let body = RuleBodyParser::new(input, &mut nested);
            for item in body {
                match item {
                    Ok(Some(rule)) => rules.push(rule),
                    Ok(None) => {}
                    Err(_) => invalid_rules += 1,
                }
            }
        }
        nested.stats.invalid_rules += invalid_rules;
        let inner = nested.stats;
        self.stats.nested_style_rules += inner.nested_style_rules;
        self.stats.ignored_at_rules += inner.ignored_at_rules;
        self.stats.invalid_rules += inner.invalid_rules;
        self.stats.pseudo_element_selectors += inner.pseudo_element_selectors;
        rules
    }
}

impl<'i> QualifiedRuleParser<'i> for TopParser<'_> {
    type Prelude = Arc<SelectorList>;
    type QualifiedRule = Option<Rule>;
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> PResult<Arc<SelectorList>> {
        let start = input.position();
        while input.next_including_whitespace_and_comments().is_ok() {}
        let text = input.slice_from(start);
        match parse_list(&mut ParseContext::with_namespaces(self.atoms, &self.namespaces), text) {
            Some(list) => {
                self.stats.pseudo_element_selectors += list.0.iter().filter(|c| c.has_pseudo_element && c.pseudo.is_none()).count();
                Ok(Arc::new(list))
            }
            None => invalid(),
        }
    }

    fn parse_block(&mut self, prelude: Arc<SelectorList>, _start: &ParserState, input: &mut Parser<'i>) -> PResult<Option<Rule>> {
        self.seen_other = true;
        let mut block = DeclarationBlock::default();
        self.stats.nested_style_rules += parse_rule_body(input, &mut block, self.mode);
        Ok(Some(Rule::Style(StyleRule { selectors: prelude, block: Arc::new(block) })))
    }
}

impl<'i> AtRuleParser<'i> for TopParser<'_> {
    type Prelude = Prelude;
    type AtRule = Option<Rule>;
    type Error = ();

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> PResult<Prelude> {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "media" => Ok(Prelude::Media(MediaList::parse(input))),
            "supports" => {
                let atoms = &mut *self.atoms;
                let enabled = supports::condition(input, 0, &mut |text| parse_list(&mut ParseContext::new(atoms), text).is_some(), self.mode)?;
                Ok(Prelude::Supports(enabled))
            }
            "layer" => {
                if input.is_exhausted() {
                    return Ok(Prelude::Layer(Vec::new()));
                }
                let mut names = vec![parse_layer_name(input)?];
                while input.try_parse(|i| i.expect_comma()).is_ok() {
                    names.push(parse_layer_name(input)?);
                }
                Ok(Prelude::Layer(names))
            }
            "namespace" if !self.nested && !self.seen_other && self.namespaces.prefixes.len() < limits::NAMESPACES => {
                let prefix = input.try_parse(|i| i.expect_ident().map(|p| p.as_ref().to_owned())).ok();
                let url = input.expect_url_or_string()?.as_ref().to_owned();
                input.expect_exhausted()?;
                Ok(Prelude::Namespace(prefix, url))
            }
            "import" if !self.nested && !self.seen_other && self.namespaces.default.is_none() && self.namespaces.prefixes.is_empty() => {
                let url = input.expect_url_or_string()?.as_ref().to_owned();
                while input.next().is_ok() {}
                Ok(Prelude::Import(url))
            }
            "property" => {
                let name = input.expect_ident()?.clone();
                input.expect_exhausted()?;
                if name.starts_with("--") { Ok(Prelude::Property(Name::new(&name))) } else { invalid() }
            }
            other if IGNORED_AT_RULES.contains(&other) => {
                while input.next().is_ok() {}
                Ok(Prelude::Ignored)
            }
            _ => invalid(),
        }
    }

    fn rule_without_block(&mut self, prelude: Prelude, _start: &ParserState) -> Result<Option<Rule>, ()> {
        match prelude {
            Prelude::Layer(names) if !names.is_empty() => Ok(Some(Rule::LayerStatement(names))),
            Prelude::Import(url) => Ok(Some(Rule::Import { url })),
            Prelude::Namespace(prefix, url) => {
                let entry = (self.atoms.intern(&url), Box::<str>::from(url.as_str()));
                let namespaces = Arc::make_mut(&mut self.namespaces);
                match prefix {
                    Some(p) => {
                        namespaces.prefixes.insert(p.into(), entry);
                    }
                    None => namespaces.default = Some(entry),
                }
                Ok(Some(Rule::Ignored))
            }
            Prelude::Ignored => {
                self.stats.ignored_at_rules += 1;
                Ok(Some(Rule::Ignored))
            }
            _ => Err(()),
        }
    }

    fn parse_block(&mut self, prelude: Prelude, _start: &ParserState, input: &mut Parser<'i>) -> PResult<Option<Rule>> {
        self.seen_other = true;
        match prelude {
            Prelude::Media(media) => Ok(Some(Rule::Media { media, rules: self.rules_in(input) })),
            Prelude::Supports(enabled) => Ok(Some(Rule::Supports { enabled, rules: self.rules_in(input) })),
            Prelude::Layer(mut names) if names.len() <= 1 => Ok(Some(Rule::LayerBlock { name: names.pop(), rules: self.rules_in(input) })),
            Prelude::Property(name) => match property_descriptors(input) {
                Some(registration) => Ok(Some(Rule::Property { name, registration: Arc::new(registration) })),
                None => invalid(),
            },
            Prelude::Ignored => {
                while input.next().is_ok() {}
                self.stats.ignored_at_rules += 1;
                Ok(Some(Rule::Ignored))
            }
            _ => invalid(),
        }
    }
}

impl<'i> cssparser::DeclarationParser<'i> for TopParser<'_> {
    type Declaration = Option<Rule>;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Option<Rule>, ()> for TopParser<'_> {
    fn parse_declarations(&self) -> bool {
        false
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

impl Stylesheet {
    pub(crate) fn parse(text: &str, atoms: &mut Atoms, mode: ParseMode) -> Stylesheet {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let mut top = TopParser { atoms, mode, stats: ParseStats::default(), seen_other: false, nested: false, namespaces: Arc::new(Namespaces::default()) };
        let mut rules = Vec::new();
        let mut invalid_rules = 0;
        {
            let sheet = StyleSheetParser::new(&mut parser, &mut top);
            for item in sheet {
                match item {
                    Ok(Some(rule)) => {
                        rules.push(rule);
                    }
                    Ok(None) => {}
                    Err(_) => invalid_rules += 1,
                }
            }
        }
        let mut stats = top.stats;
        stats.invalid_rules += invalid_rules;
        Stylesheet { rules, stats }
    }

    pub fn imports(&self) -> Vec<String> {
        self.rules.iter().filter_map(|r| if let Rule::Import { url } = r { Some(url.clone()) } else { None }).collect()
    }

    pub fn style_rule_count(&self) -> usize {
        fn count(rules: &[Rule]) -> usize {
            rules
                .iter()
                .map(|r| match r {
                    Rule::Style(_) => 1,
                    Rule::Media { rules, .. } | Rule::Supports { rules, .. } | Rule::LayerBlock { rules, .. } => count(rules),
                    _ => 0,
                })
                .sum()
        }
        count(&self.rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rules() {
        let mut atoms = Atoms::default();
        let sheet = Stylesheet::parse(
            "@import url(a.css) layer(base) supports(display: grid) screen;
             @layer reset, base.x;
             a, b > c { color: red; margin: 1px !important }
             @media (min-width: 10px) { p { opacity: .5 } @supports (color: red) { q { z-index: 1 } } }
             @layer { i { color: blue } i::before, i::marker, i { color: red } }
             @layer base { u { color: green } }
             @keyframes spin { from { opacity: 0 } }
             @import url(late.css);
             bad] { color: red }
             div { color: red; & span { color: blue } }
             @unknown { }",
            &mut atoms,
            ParseMode::Author,
        );
        assert_eq!(sheet.style_rule_count(), 7);
        assert_eq!(sheet.stats.pseudo_element_selectors, 1);
        assert_eq!(sheet.stats.nested_style_rules, 1);
        assert_eq!(sheet.stats.ignored_at_rules, 1);
        assert!(matches!(sheet.rules.first(), Some(Rule::Import { url }) if url == "a.css"));
        assert!(matches!(sheet.rules.get(1), Some(Rule::LayerStatement(names)) if names.len() == 2));
        assert!(sheet.stats.invalid_rules >= 3);
    }
}
