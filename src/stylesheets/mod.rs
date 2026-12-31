mod captions;
pub(crate) mod container;
pub(crate) mod counter_style;
pub(crate) mod cssom;
pub mod font_face;
pub(crate) mod font_palette;
pub(crate) mod function;
pub mod keyframes;
pub mod media;
pub(crate) mod page;
pub(crate) mod page_selector;
pub(crate) mod sizes;
pub(crate) mod style_query;
pub mod supports;

use std::sync::Arc;

use cssparser::{AtRuleParser, CowRcStr, Parser, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser};

use crate::atom::Atoms;
use crate::limits;
use crate::properties::Declaration;
use crate::properties::block::{BlockBuilder, parse_declaration};
use crate::properties::custom::Name;
use crate::properties::registry::Registration;
use crate::properties::{DeclarationBlock, ParseMode};
use crate::selectors::{
    Namespaces, Nest, ParseContext, Scope, SelectorList, parse_list, parse_nested_list, parse_scope_end, parse_scope_start, supports_selector,
};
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
    pub nest: Option<Arc<Nest>>,
    pub scope: Option<Arc<Scope>>,
    pub nested: Vec<Rule>,
    pub declarations_only: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Descriptor {
    pub name: Box<str>,
    pub value: Box<str>,
    pub important: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Descriptors(pub Vec<Descriptor>);

impl Descriptors {
    pub fn iter(&self) -> impl Iterator<Item = &Descriptor> {
        self.0.iter()
    }

    pub fn get(&self, name: &str) -> Option<&Descriptor> {
        self.0.iter().find(|d| d.name.eq_ignore_ascii_case(name))
    }

    fn set_in_place(&mut self, descriptor: Descriptor) {
        match self.0.iter_mut().find(|d| d.name == descriptor.name) {
            Some(existing) => *existing = descriptor,
            None => self.0.push(descriptor),
        }
    }

    fn push(&mut self, descriptor: Descriptor) {
        self.0.retain(|d| !d.name.eq_ignore_ascii_case(&descriptor.name));
        self.0.push(descriptor);
    }

    pub fn set(&mut self, descriptor: Descriptor) -> bool {
        match self.0.iter_mut().find(|d| d.name.eq_ignore_ascii_case(&descriptor.name)) {
            Some(existing) if *existing == descriptor => false,
            Some(existing) => {
                *existing = descriptor;
                true
            }
            None => {
                self.0.push(descriptor);
                true
            }
        }
    }

    pub fn remove(&mut self, name: &str) -> Option<Descriptor> {
        let i = self.0.iter().position(|d| d.name.eq_ignore_ascii_case(name))?;
        Some(self.0.remove(i))
    }

    pub fn css_text(&self) -> String {
        let parts: Vec<String> = self.0.iter().map(|d| format!("{}: {}{};", d.name, d.value, if d.important { " !important" } else { "" })).collect();
        parts.join(" ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OtherKind {
    CounterStyle,
    Page,
    FontFeatureValues,
    FontPaletteValues,
    ViewTransition,
}

#[derive(Debug)]
pub(crate) struct OtherRule {
    pub kind: OtherKind,
    pub prelude: Box<str>,
    pub descriptors: Descriptors,
    pub feature_values: Vec<(Box<str>, Descriptors)>,
    pub rules: Vec<Rule>,
}

#[derive(Debug)]
pub(crate) struct ImportRule {
    pub url: Box<str>,
    pub media: Arc<MediaList>,
    pub supports: Option<(bool, Box<str>)>,
    pub layer: Option<Option<LayerName>>,
    pub state: ImportState,
}

#[derive(Debug)]
pub(crate) enum ImportState {
    Pending,
    Loaded(Box<ImportedSheet>),
    Failed,
}

#[derive(Debug)]
pub(crate) struct ImportedSheet {
    pub sheet: Stylesheet,
    pub url: Option<Arc<url::Url>>,
    pub bytes: usize,
    pub origin_clean: bool,
}

pub(crate) fn imported_bytes(rules: &[Rule]) -> usize {
    rules
        .iter()
        .filter_map(|rule| match rule {
            Rule::Import(import) => import.loaded().map(|l| l.bytes.saturating_add(imported_bytes(&l.sheet.rules))),
            _ => None,
        })
        .fold(0, usize::saturating_add)
}

impl ImportRule {
    pub fn enabled(&self) -> bool {
        self.supports.as_ref().is_none_or(|(enabled, _)| *enabled)
    }

    pub fn loaded(&self) -> Option<&ImportedSheet> {
        match &self.state {
            ImportState::Loaded(sheet) => Some(sheet),
            ImportState::Pending | ImportState::Failed => None,
        }
    }

    pub fn loaded_mut(&mut self) -> Option<&mut ImportedSheet> {
        match &mut self.state {
            ImportState::Loaded(sheet) => Some(sheet),
            ImportState::Pending | ImportState::Failed => None,
        }
    }

    pub fn readable(&self) -> Option<&ImportedSheet> {
        self.loaded().filter(|loaded| loaded.origin_clean)
    }

    pub fn readable_mut(&mut self) -> Option<&mut ImportedSheet> {
        self.loaded_mut().filter(|loaded| loaded.origin_clean)
    }
}

#[derive(Debug)]
pub(crate) struct FontFaceBody {
    pub descriptors: Descriptors,
}

#[derive(Debug)]
pub(crate) enum Rule {
    Style(StyleRule),
    Media { media: Arc<MediaList>, rules: Vec<Rule> },
    Supports { enabled: bool, text: Arc<str>, rules: Vec<Rule> },
    LayerBlock { name: Option<LayerName>, rules: Vec<Rule> },
    Scope { scope: Arc<Scope>, implicit_start: bool, rules: Vec<Rule> },
    Container { rule: Arc<container::ContainerRule>, rules: Vec<Rule> },
    StartingStyle { rules: Vec<Rule> },
    LayerStatement(Vec<LayerName>),
    Import(Box<ImportRule>),
    Namespace { prefix: Option<Box<str>>, url: Box<str> },
    Property { name: Name, registration: Arc<Registration>, initial: Option<Box<str>> },
    Keyframes(Arc<keyframes::KeyframesRule>),
    FontFace(Arc<FontFaceBody>),
    PositionTry { name: Box<str>, block: Arc<DeclarationBlock> },
    Function { signature: Arc<function::Signature>, rules: Vec<Rule> },
    FunctionDeclarations(Arc<function::FunctionDeclarations>),
    Margin { name: Box<str>, descriptors: Descriptors },
    Other(Box<OtherRule>),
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
    pub sources: Vec<u128>,
    pub namespaces: Arc<Namespaces>,
    pub edits: u64,
}

fn source_hash(context: u128, text: &str, nth: usize) -> u128 {
    use std::hash::{Hash, Hasher};
    let half = |salt: u8| {
        let mut h = std::hash::DefaultHasher::new();
        salt.hash(&mut h);
        context.hash(&mut h);
        text.hash(&mut h);
        nth.hash(&mut h);
        h.finish()
    };
    (u128::from(half(1)) << 64) | u128::from(half(2))
}

const MARGIN_RULES: &[&str] = &[
    "top-left-corner",
    "top-left",
    "top-center",
    "top-right",
    "top-right-corner",
    "bottom-left-corner",
    "bottom-left",
    "bottom-center",
    "bottom-right",
    "bottom-right-corner",
    "left-top",
    "left-middle",
    "left-bottom",
    "right-top",
    "right-middle",
    "right-bottom",
];

const FEATURE_VALUE_BLOCKS: &[&str] = &["stylistic", "historical-forms", "styleset", "character-variant", "swash", "ornaments", "annotation"];

enum Prelude {
    Media(MediaList),
    Supports(bool, Box<str>),
    Layer(Vec<LayerName>),
    Import(ImportRule),
    Namespace(Option<String>, String),
    Property(Name),
    Keyframes(Box<str>),
    Scope(Option<Arc<SelectorList>>, Option<Arc<SelectorList>>),
    Container(container::ContainerRule),
    StartingStyle,
    FontFace,
    PositionTry(Box<str>),
    Function(function::Signature),
    Other(OtherKind, Box<str>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DescriptorBody {
    Plain,
    Page,
    FeatureValues,
    FontFace,
    CounterStyle,
    FontPalette,
}

struct DescriptorParser {
    body: DescriptorBody,
    out: Descriptors,
    margins: Vec<Rule>,
    feature_values: Vec<(Box<str>, Descriptors)>,
}

pub(crate) fn descriptor_name(name: &str) -> Box<str> {
    if name.starts_with("--") { Box::from(name) } else { Box::from(name.to_ascii_lowercase()) }
}

pub(crate) fn descriptor_value(text: &str) -> Option<(Box<str>, bool)> {
    let (value, important) = crate::properties::block::split_important(text);
    let value = crate::properties::custom::trim_css(value);
    if value.is_empty() { None } else { Some((Box::from(value), important)) }
}

impl<'i> cssparser::DeclarationParser<'i> for DescriptorParser {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        let start = input.position();
        while input.next_including_whitespace_and_comments().is_ok() {}
        let Some((value, important)) = descriptor_value(input.slice_from(start)) else { return invalid() };
        let name = descriptor_name(&name);
        let (name, value) = match self.body {
            DescriptorBody::Page => {
                return if page::push(&mut self.out, &name, &value, important) { Ok(()) } else { invalid() };
            }
            DescriptorBody::FontFace => match font_face::normalize(&name, &value) {
                Some((name, value)) if !important => (Box::from(name), Box::from(value)),
                _ => return invalid(),
            },
            DescriptorBody::CounterStyle => match counter_style::normalize(&name, &value) {
                Some((name, value)) if !important => (Box::from(name), Box::from(value)),
                _ => return invalid(),
            },
            DescriptorBody::FontPalette => match font_palette::normalize(&name, &value) {
                Some((name, value)) if !important => (Box::from(name), Box::from(value)),
                _ => return invalid(),
            },
            _ => (name, value),
        };
        self.out.push(Descriptor { name, value, important });
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for DescriptorParser {
    type Prelude = Box<str>;
    type AtRule = ();
    type Error = ();

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> PResult<Box<str>> {
        let lower = name.to_ascii_lowercase();
        let allowed = match self.body {
            DescriptorBody::Page => MARGIN_RULES.contains(&lower.as_str()),
            DescriptorBody::FeatureValues => FEATURE_VALUE_BLOCKS.contains(&lower.as_str()),
            DescriptorBody::Plain | DescriptorBody::FontFace | DescriptorBody::CounterStyle | DescriptorBody::FontPalette => false,
        };
        if !allowed {
            return invalid();
        }
        input.expect_exhausted()?;
        Ok(Box::from(lower))
    }

    fn parse_block(&mut self, name: Box<str>, _start: &ParserState, input: &mut Parser<'i>) -> PResult<()> {
        match self.body {
            DescriptorBody::Page => {
                let descriptors = descriptor_block(input, DescriptorBody::Plain).out;
                self.margins.push(Rule::Margin { name, descriptors });
            }
            DescriptorBody::FeatureValues => {
                let mut parser = FeatureValueParser { counts: feature_value_counts(&name), out: Descriptors::default() };
                RuleBodyParser::new(input, &mut parser).for_each(drop);
                match self.feature_values.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, existing)) => {
                        for value in parser.out.0 {
                            existing.set_in_place(value);
                        }
                    }
                    None => self.feature_values.push((name, parser.out)),
                }
            }
            DescriptorBody::Plain | DescriptorBody::FontFace | DescriptorBody::CounterStyle | DescriptorBody::FontPalette => return invalid(),
        }
        Ok(())
    }
}

fn feature_value_counts(block: &str) -> (usize, usize) {
    match block {
        "styleset" => (1, usize::MAX),
        "character-variant" => (1, 2),
        _ => (1, 1),
    }
}

struct FeatureValueParser {
    counts: (usize, usize),
    out: Descriptors,
}

impl<'i> cssparser::DeclarationParser<'i> for FeatureValueParser {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        let mut values: Vec<String> = Vec::new();
        while !input.is_exhausted() {
            match input.next()? {
                cssparser::Token::Number { int_value: Some(n), .. } if *n >= 0 => values.push(n.to_string()),
                _ => return invalid(),
            }
            if values.len() > self.counts.1 {
                return invalid();
            }
        }
        if values.len() < self.counts.0 {
            return invalid();
        }
        let mut ident = String::new();
        crate::values::write_ident(&mut ident, &name);
        self.out.set_in_place(Descriptor { name: Box::from(ident), value: Box::from(values.join(" ")), important: false });
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for FeatureValueParser {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for FeatureValueParser {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for FeatureValueParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

impl<'i> QualifiedRuleParser<'i> for DescriptorParser {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for DescriptorParser {
    fn parse_declarations(&self) -> bool {
        self.body != DescriptorBody::FeatureValues
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

fn descriptor_block(input: &mut Parser, body: DescriptorBody) -> DescriptorParser {
    let mut parser = DescriptorParser { body, out: Descriptors::default(), margins: Vec::new(), feature_values: Vec::new() };
    RuleBodyParser::new(input, &mut parser).for_each(drop);
    parser
}

fn dashed_ident(input: &mut Parser) -> PResult<Box<str>> {
    let name = input.expect_ident()?.clone();
    input.expect_exhausted()?;
    if crate::properties::custom::is_custom_name(&name) { Ok(Box::from(name.as_ref())) } else { invalid() }
}

fn import_prelude(input: &mut Parser, mode: ParseMode, selector: supports::SelectorCheck) -> PResult<ImportRule> {
    let url = Box::<str>::from(input.expect_url_or_string()?.as_ref());
    let layer = if input.try_parse(|i| i.expect_ident_matching("layer")).is_ok() {
        Some(None)
    } else {
        let named = |i: &mut Parser| -> PResult<_> {
            i.expect_function_matching("layer")?;
            i.parse_nested_block(|i| {
                let name = parse_layer_name(i)?;
                i.expect_exhausted()?;
                Ok(name)
            })
        };
        input.try_parse(named).ok().map(Some)
    };
    let supports = match input.try_parse(|i| i.expect_function_matching("supports")) {
        Ok(()) => Some(input.parse_nested_block(|i| {
            let start = i.position();
            while i.next_including_whitespace_and_comments().is_ok() {}
            let text = crate::properties::custom::trim_css(i.slice_from(start));
            Ok::<_, cssparser::ParseError<()>>((supports::function_holds(text, mode, &mut *selector), Box::from(text)))
        })?),
        Err(_) => None,
    };
    Ok(ImportRule { url, media: Arc::new(MediaList::parse(input)), supports, layer, state: ImportState::Pending })
}

#[derive(Default)]
struct PropertyDescriptors {
    syntax: Option<String>,
    inherits: Option<bool>,
    initial: Option<String>,
}

impl<'i> cssparser::DeclarationParser<'i> for PropertyDescriptors {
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

impl<'i> AtRuleParser<'i> for PropertyDescriptors {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for PropertyDescriptors {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for PropertyDescriptors {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

fn mentions_attr(css: &str) -> bool {
    css.as_bytes().windows(5).any(|w| w.eq_ignore_ascii_case(b"attr("))
}

fn with_namespaces(decls: Vec<Declaration>, namespaces: &Arc<Namespaces>) -> Vec<Declaration> {
    use crate::properties::custom::{CustomDeclaration, CustomValue};
    let mut last: Option<(*const crate::properties::Unparsed, Arc<crate::properties::Unparsed>)> = None;
    decls
        .into_iter()
        .map(|decl| match decl {
            Declaration::Unparsed(long, u) if mentions_attr(&u.css) => {
                let shared = match &last {
                    Some((key, done)) if std::ptr::eq(*key, Arc::as_ptr(&u)) => done.clone(),
                    _ => {
                        let done = Arc::new(crate::properties::Unparsed { namespaces: Some(namespaces.clone()), ..(*u).clone() });
                        last = Some((Arc::as_ptr(&u), done.clone()));
                        done
                    }
                };
                Declaration::Unparsed(long, shared)
            }
            Declaration::Custom(name, CustomDeclaration::Value(v)) if mentions_attr(&v.css) => {
                Declaration::Custom(name, CustomDeclaration::Value(Arc::new(CustomValue { namespaces: Some(namespaces.clone()), ..(*v).clone() })))
            }
            other => other,
        })
        .collect()
}

fn property_descriptors(input: &mut Parser) -> Option<(Registration, Option<Box<str>>)> {
    let mut descriptors = PropertyDescriptors::default();
    RuleBodyParser::new(input, &mut descriptors).for_each(drop);
    let syntax = descriptors.syntax.take()?;
    let inherits = descriptors.inherits?;
    let registration = Registration::new(&syntax, inherits, descriptors.initial.as_deref()).ok()?;
    Some((registration, descriptors.initial.map(|i| Box::from(crate::properties::custom::trim_css(&i)))))
}

struct StyleContext {
    nest: Arc<Nest>,
    own: bool,
    scoped: bool,
    in_style_rule: bool,
}

struct TopParser<'a> {
    atoms: &'a mut Atoms,
    mode: ParseMode,
    stats: ParseStats,
    seen_other: bool,
    nested: bool,
    cssom: bool,
    namespaces: Arc<Namespaces>,
    style: Option<StyleContext>,
    scope: Option<Arc<Scope>>,
    lead: BlockBuilder,
    pending: BlockBuilder,
    seen_rule: bool,
    out: Vec<Rule>,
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
    fn flush(&mut self) {
        let Some(style) = &self.style else { return };
        if self.pending.is_empty() {
            return;
        }
        let block = std::mem::take(&mut self.pending).finish();
        self.out.push(Rule::Style(StyleRule {
            selectors: style.nest.list.clone(),
            block: Arc::new(block),
            nest: style.nest.parent.clone(),
            scope: self.scope.clone(),
            nested: Vec::new(),
            declarations_only: true,
        }));
    }

    fn emit(&mut self, rule: Rule) {
        self.flush();
        self.seen_rule = true;
        self.out.push(rule);
    }

    fn body(&mut self, input: &mut Parser, style: Option<StyleContext>) -> (DeclarationBlock, Vec<Rule>) {
        let scope = self.scope.clone();
        self.body_in(input, style, scope)
    }

    fn body_in(&mut self, input: &mut Parser, style: Option<StyleContext>, scope: Option<Arc<Scope>>) -> (DeclarationBlock, Vec<Rule>) {
        let mut nested = TopParser {
            atoms: &mut *self.atoms,
            mode: self.mode,
            stats: ParseStats::default(),
            seen_other: true,
            nested: true,
            cssom: false,
            namespaces: Arc::clone(&self.namespaces),
            style,
            scope,
            lead: BlockBuilder::default(),
            pending: BlockBuilder::default(),
            seen_rule: false,
            out: Vec::new(),
        };
        let mut invalid_rules = 0;
        {
            let body = RuleBodyParser::new(input, &mut nested);
            for item in body {
                if let Err((_, text, _)) = item {
                    invalid_rules += 1;
                    note_dropped(text);
                }
            }
        }
        nested.flush();
        nested.stats.invalid_rules += invalid_rules;
        let inner = nested.stats;
        self.stats.nested_style_rules += inner.nested_style_rules;
        self.stats.ignored_at_rules += inner.ignored_at_rules;
        self.stats.invalid_rules += inner.invalid_rules;
        self.stats.pseudo_element_selectors += inner.pseudo_element_selectors;
        (nested.lead.finish(), nested.out)
    }

    fn in_style_rule(&self) -> bool {
        self.style.as_ref().is_some_and(|s| s.in_style_rule)
    }

    fn rules_in(&mut self, input: &mut Parser) -> Vec<Rule> {
        let style = self.style.as_ref().map(|s| StyleContext { nest: s.nest.clone(), own: false, scoped: s.scoped, in_style_rule: s.in_style_rule });
        self.body(input, style).1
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
        let mut ctx = ParseContext::with_namespaces(self.atoms, &self.namespaces).user_agent(self.mode == ParseMode::UserAgent);
        let list = match &self.style {
            Some(style) => parse_nested_list(&mut ctx, text, style.nest.specificity(), style.scoped),
            None => parse_list(&mut ctx, text),
        };
        match list {
            Some(list) => {
                self.stats.pseudo_element_selectors += list.0.iter().filter(|c| c.has_pseudo_element && c.pseudo.is_none()).count();
                Ok(Arc::new(list))
            }
            None => invalid(),
        }
    }

    fn parse_block(&mut self, prelude: Arc<SelectorList>, _start: &ParserState, input: &mut Parser<'i>) -> PResult<Option<Rule>> {
        self.seen_other = true;
        let chain = self.style.as_ref().map(|s| s.nest.clone());
        let nest = Arc::new(Nest::new(prelude.clone(), chain.clone()));
        let (block, nested) = self.body(input, Some(StyleContext { nest, own: true, scoped: false, in_style_rule: true }));
        self.emit(Rule::Style(StyleRule {
            selectors: prelude,
            block: Arc::new(block),
            nest: chain,
            scope: self.scope.clone(),
            nested,
            declarations_only: false,
        }));
        Ok(None)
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
            "container" => Ok(Prelude::Container(container::parse_prelude(input)?)),
            "supports" => {
                let atoms = &mut *self.atoms;
                let namespaces = &*self.namespaces;
                let start = input.position();
                let enabled = supports::condition(input, 0, &mut |text| supports_selector(atoms, Some(namespaces), text), self.mode)?;
                Ok(Prelude::Supports(enabled, Box::from(input.slice_from(start).trim())))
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
            "namespace" if !self.nested && (self.cssom || !self.seen_other) && self.namespaces.prefixes.len() < limits::NAMESPACES => {
                let prefix = input.try_parse(|i| i.expect_ident().map(|p| p.as_ref().to_owned())).ok();
                let url = input.expect_url_or_string()?.as_ref().to_owned();
                input.expect_exhausted()?;
                Ok(Prelude::Namespace(prefix, url))
            }
            "import" if !self.nested && (self.cssom || (!self.seen_other && self.namespaces.default.is_none() && self.namespaces.prefixes.is_empty())) => {
                let atoms = &mut *self.atoms;
                let namespaces = &*self.namespaces;
                Ok(Prelude::Import(import_prelude(input, self.mode, &mut |text| supports_selector(atoms, Some(namespaces), text))?))
            }
            "scope" => {
                let mut selectors = |input: &mut Parser<'i>, end: bool| -> PResult<Arc<SelectorList>> {
                    input.expect_parenthesis_block()?;
                    let text = input.parse_nested_block(|i| {
                        let start = i.position();
                        while i.next_including_whitespace_and_comments().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(i.slice_from(start).to_owned())
                    })?;
                    let mut ctx = ParseContext::with_namespaces(self.atoms, &self.namespaces).user_agent(self.mode == ParseMode::UserAgent);
                    let list = match (end, &self.style) {
                        (true, _) => parse_scope_end(&mut ctx, &text),
                        (false, Some(style)) => {
                            parse_nested_list(&mut ctx, &text, style.nest.specificity(), style.scoped).filter(|l| !l.0.iter().any(|c| c.has_pseudo_element))
                        }
                        (false, None) => parse_scope_start(&mut ctx, &text),
                    };
                    list.map(Arc::new).ok_or_else(|| cssparser::ParseError::custom(()))
                };
                let start = if input.try_parse(|i| i.expect_ident_matching("to")).is_ok() {
                    None
                } else if input.is_exhausted() {
                    return Ok(Prelude::Scope(None, None));
                } else {
                    let start = selectors(input, false)?;
                    if input.is_exhausted() {
                        return Ok(Prelude::Scope(Some(start), None));
                    }
                    input.expect_ident_matching("to")?;
                    Some(start)
                };
                let end = selectors(input, true)?;
                input.expect_exhausted()?;
                Ok(Prelude::Scope(start, Some(end)))
            }
            "property" => {
                let name = input.expect_ident()?.clone();
                input.expect_exhausted()?;
                if crate::properties::custom::is_custom_name(&name) { Ok(Prelude::Property(Name::new(&name))) } else { invalid() }
            }
            "keyframes" | "-webkit-keyframes" if !self.in_style_rule() => Ok(Prelude::Keyframes(keyframes::parse_name(input)?)),
            "starting-style" => {
                input.expect_exhausted()?;
                Ok(Prelude::StartingStyle)
            }
            "font-face" if !self.in_style_rule() => {
                input.expect_exhausted()?;
                Ok(Prelude::FontFace)
            }
            "position-try" if !self.in_style_rule() => Ok(Prelude::PositionTry(dashed_ident(input)?)),
            "function" if !self.in_style_rule() => Ok(Prelude::Function(function::parse_signature(input)?)),
            "font-palette-values" if !self.in_style_rule() => {
                let name = input.expect_ident()?.clone();
                input.expect_exhausted()?;
                if name.starts_with("--") { Ok(Prelude::Other(OtherKind::FontPaletteValues, Box::from(name.as_ref()))) } else { invalid() }
            }
            "counter-style" if !self.in_style_rule() => {
                let name = input.expect_ident()?.clone();
                input.expect_exhausted()?;
                if !counter_style::rule_name_allowed(&name) {
                    return invalid();
                }
                Ok(Prelude::Other(OtherKind::CounterStyle, Box::from(name.as_ref())))
            }
            "view-transition" if !self.in_style_rule() => {
                input.expect_exhausted()?;
                Ok(Prelude::Other(OtherKind::ViewTransition, Box::from("")))
            }
            "page" if !self.in_style_rule() => Ok(Prelude::Other(OtherKind::Page, page_selector::page_selectors(input)?)),
            "font-feature-values" if !self.in_style_rule() => {
                let families = <crate::values::font::FontFamily as crate::values::Parse>::parse(input)?;
                input.expect_exhausted()?;
                let named_only = families.0.iter().all(|family| match family {
                    crate::values::font::Family::Named(name) => !name.starts_with("--"),
                    crate::values::font::Family::Generic(_) => false,
                });
                if !named_only {
                    return invalid();
                }
                let mut text = String::new();
                crate::values::ToCss::to_css(&families, &mut text);
                Ok(Prelude::Other(OtherKind::FontFeatureValues, Box::from(text)))
            }
            _ => invalid(),
        }
    }

    fn rule_without_block(&mut self, prelude: Prelude, _start: &ParserState) -> Result<Option<Rule>, ()> {
        match prelude {
            Prelude::Layer(names) if !names.is_empty() && !self.in_style_rule() => {
                self.emit(Rule::LayerStatement(names));
                Ok(None)
            }
            Prelude::Import(import) => {
                self.emit(Rule::Import(Box::new(import)));
                Ok(None)
            }
            Prelude::Namespace(prefix, url) => {
                let entry = (self.atoms.intern(&url), Box::<str>::from(url.as_str()));
                let namespaces = Arc::make_mut(&mut self.namespaces);
                match &prefix {
                    Some(p) => {
                        namespaces.prefixes.insert(p.as_str().into(), entry);
                    }
                    None => namespaces.default = Some(entry),
                }
                self.emit(Rule::Namespace { prefix: prefix.map(Box::from), url: Box::from(url) });
                Ok(None)
            }
            _ => Err(()),
        }
    }

    fn parse_block(&mut self, prelude: Prelude, _start: &ParserState, input: &mut Parser<'i>) -> PResult<Option<Rule>> {
        self.seen_other = true;
        match prelude {
            Prelude::Media(media) => {
                let rules = self.rules_in(input);
                self.emit(Rule::Media { media: Arc::new(media), rules });
            }
            Prelude::Supports(enabled, text) => {
                let rules = self.rules_in(input);
                self.emit(Rule::Supports { enabled, text: Arc::from(text), rules });
            }
            Prelude::Container(rule) => {
                let rules = self.rules_in(input);
                self.emit(Rule::Container { rule: Arc::new(rule), rules });
            }
            Prelude::Layer(mut names) if names.len() <= 1 => {
                let rules = self.rules_in(input);
                self.emit(Rule::LayerBlock { name: names.pop(), rules });
            }
            Prelude::Scope(start, end) => {
                let Some(root) = parse_list(&mut ParseContext::new(self.atoms), ":where(:scope)") else { return invalid() };
                let root_nest = Arc::new(Nest::new(Arc::new(root), None));
                let start_nest = self.style.as_ref().map(|s| s.nest.clone());
                let implicit_start = start.is_none();
                let start = match (start, &self.style) {
                    (None, Some(style)) if !style.scoped => {
                        let mut ctx = ParseContext::with_namespaces(self.atoms, &self.namespaces).user_agent(self.mode == ParseMode::UserAgent);
                        parse_nested_list(&mut ctx, "&", style.nest.specificity(), false).map(Arc::new)
                    }
                    (start, _) => start,
                };
                let scope = Arc::new(Scope { start, start_nest, end, root_nest: root_nest.clone(), parent: self.scope.clone() });
                let in_style_rule = self.in_style_rule();
                let style = StyleContext { nest: root_nest, own: false, scoped: true, in_style_rule };
                let rules = self.body_in(input, Some(style), Some(scope.clone())).1;
                self.emit(Rule::Scope { scope, implicit_start, rules });
            }
            Prelude::Property(name) => match property_descriptors(input) {
                Some((registration, initial)) => self.emit(Rule::Property { name, registration: Arc::new(registration), initial }),
                None => return invalid(),
            },
            Prelude::Keyframes(name) => {
                let (rule, invalid_blocks) = keyframes::parse_body(name, input, self.mode, &self.namespaces);
                self.stats.invalid_rules += invalid_blocks;
                self.emit(Rule::Keyframes(Arc::new(rule)));
            }
            Prelude::StartingStyle => {
                let rules = self.rules_in(input);
                self.emit(Rule::StartingStyle { rules });
            }
            Prelude::FontFace => {
                let descriptors = descriptor_block(input, DescriptorBody::FontFace).out;
                self.stats.ignored_at_rules += 1;
                self.emit(Rule::FontFace(Arc::new(FontFaceBody { descriptors })));
            }
            Prelude::PositionTry(name) => {
                let block = crate::properties::block::parse_position_try(input, self.mode);
                self.stats.ignored_at_rules += 1;
                self.emit(Rule::PositionTry { name, block: Arc::new(block) });
            }
            Prelude::Function(signature) => {
                let rules = FunctionBody::read(self, input);
                self.emit(Rule::Function { signature: Arc::new(signature), rules });
            }
            Prelude::Other(kind, prelude) => {
                let body = match kind {
                    OtherKind::Page => DescriptorBody::Page,
                    OtherKind::FontFeatureValues => DescriptorBody::FeatureValues,
                    OtherKind::CounterStyle => DescriptorBody::CounterStyle,
                    OtherKind::FontPaletteValues => DescriptorBody::FontPalette,
                    OtherKind::ViewTransition => DescriptorBody::Plain,
                };
                let parsed = descriptor_block(input, body);
                self.stats.ignored_at_rules += 1;
                self.emit(Rule::Other(Box::new(OtherRule {
                    kind,
                    prelude,
                    descriptors: parsed.out,
                    feature_values: parsed.feature_values,
                    rules: parsed.margins,
                })));
            }
            _ => return invalid(),
        }
        Ok(None)
    }
}

struct FunctionBody<'a, 'p> {
    top: &'a mut TopParser<'p>,
    pending: function::FunctionDeclarations,
    out: Vec<Rule>,
}

impl<'a, 'p> FunctionBody<'a, 'p> {
    fn new(top: &'a mut TopParser<'p>) -> FunctionBody<'a, 'p> {
        FunctionBody { top, pending: function::FunctionDeclarations::default(), out: Vec::new() }
    }

    fn read(top: &'a mut TopParser<'p>, input: &mut Parser) -> Vec<Rule> {
        let mut body = FunctionBody::new(top);
        let mut invalid_rules = 0;
        for item in RuleBodyParser::new(input, &mut body) {
            if let Err((_, text, _)) = item {
                invalid_rules += 1;
                note_dropped(text);
            }
        }
        body.flush();
        body.top.stats.invalid_rules += invalid_rules;
        body.out
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            self.out.push(Rule::FunctionDeclarations(Arc::new(std::mem::take(&mut self.pending).without_repeats())));
        }
    }
}

impl<'i> AtRuleParser<'i> for FunctionBody<'_, '_> {
    type Prelude = Prelude;
    type AtRule = ();
    type Error = ();

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> PResult<Prelude> {
        if ["media", "supports", "container"].iter().any(|allowed| name.eq_ignore_ascii_case(allowed)) {
            AtRuleParser::parse_prelude(self.top, name, input)
        } else {
            invalid()
        }
    }

    fn parse_block(&mut self, prelude: Prelude, _start: &ParserState, input: &mut Parser<'i>) -> PResult<()> {
        let rules = FunctionBody::read(self.top, input);
        self.flush();
        self.out.push(match prelude {
            Prelude::Media(media) => Rule::Media { media: Arc::new(media), rules },
            Prelude::Supports(enabled, text) => Rule::Supports { enabled, text: Arc::from(text), rules },
            Prelude::Container(rule) => Rule::Container { rule: Arc::new(rule), rules },
            _ => return invalid(),
        });
        Ok(())
    }
}

impl<'i> QualifiedRuleParser<'i> for FunctionBody<'_, '_> {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> cssparser::DeclarationParser<'i> for FunctionBody<'_, '_> {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        self.pending.parse_one(&name, input, &self.top.namespaces)
    }
}

impl<'i> RuleBodyItemParser<'i, (), ()> for FunctionBody<'_, '_> {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

impl<'i> cssparser::DeclarationParser<'i> for TopParser<'_> {
    type Declaration = Option<Rule>;
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<Option<Rule>> {
        let Some(own) = self.style.as_ref().map(|s| s.own) else { return invalid() };
        let (decls, important) = parse_declaration(&name, input, self.mode)?;
        let decls = if self.namespaces.prefixes.is_empty() { decls } else { with_namespaces(decls, &self.namespaces) };
        let block = if own && !self.seen_rule { &mut self.lead } else { &mut self.pending };
        for decl in decls {
            block.push_parsed(decl, important);
        }
        Ok(None)
    }
}

impl<'i> RuleBodyItemParser<'i, Option<Rule>, ()> for TopParser<'_> {
    fn parse_declarations(&self) -> bool {
        self.style.is_some()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

impl Stylesheet {
    pub(crate) fn parse(text: &str, atoms: &mut Atoms, mode: ParseMode) -> Stylesheet {
        Stylesheet::parse_within(text, atoms, mode, limits::PARSE_NESTING)
    }

    pub(crate) fn parse_within(text: &str, atoms: &mut Atoms, mode: ParseMode, nesting: u8) -> Stylesheet {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(nesting);
        let mut top = TopParser {
            atoms,
            mode,
            stats: ParseStats::default(),
            seen_other: false,
            nested: false,
            cssom: false,
            namespaces: Arc::new(Namespaces::default()),
            style: None,
            scope: None,
            lead: BlockBuilder::default(),
            pending: BlockBuilder::default(),
            seen_rule: false,
            out: Vec::new(),
        };
        let mut invalid_rules = 0;
        let mut sources = Vec::new();
        let mut context = 0u128;
        {
            let mut sheet = StyleSheetParser::new(&mut parser, &mut top);
            loop {
                let start = sheet.input.position();
                let before = sheet.parser.out.len();
                let namespaces = Arc::clone(&sheet.parser.namespaces);
                let Some(item) = sheet.next() else { break };
                if let Err((_, text, _)) = item {
                    invalid_rules += 1;
                    note_dropped(text);
                }
                let source = sheet.input.slice_from(start).trim();
                let after = sheet.parser.out.len();
                if after == before || *sheet.parser.namespaces != *namespaces {
                    context = source_hash(context, source, 0);
                }
                for nth in 0..after.saturating_sub(before) {
                    sources.push(source_hash(context, source, nth));
                }
            }
        }
        let mut stats = top.stats;
        stats.invalid_rules += invalid_rules;
        if sources.len() != top.out.len() {
            sources.clear();
        }
        Stylesheet { rules: top.out, stats, sources, namespaces: top.namespaces, edits: 0 }
    }

    pub fn mark_edited(&mut self, top: usize, change: SourceChange) {
        self.edits = self.edits.wrapping_add(1);
        let fresh = source_hash(u128::from(self.edits) | (1 << 127), "\u{0}cssom", top);
        let before = match change {
            SourceChange::Inserted => self.rules.len().saturating_sub(1),
            SourceChange::Removed => self.rules.len().saturating_add(1),
            SourceChange::Changed => self.rules.len(),
        };
        if self.sources.len() != before {
            self.sources.clear();
            return;
        }
        match change {
            SourceChange::Inserted if top <= self.sources.len() => self.sources.insert(top, fresh),
            SourceChange::Removed if top < self.sources.len() => {
                self.sources.remove(top);
            }
            SourceChange::Changed => {
                if let Some(slot) = self.sources.get_mut(top) {
                    *slot = fresh;
                }
            }
            _ => self.sources.clear(),
        }
    }

    pub fn imports(&self) -> Vec<String> {
        self.rules.iter().filter_map(|r| if let Rule::Import(import) = r { Some(import.url.to_string()) } else { None }).collect()
    }

    pub fn style_rule_count(&self) -> usize {
        fn count(rules: &[Rule]) -> usize {
            rules
                .iter()
                .map(|r| match r {
                    Rule::Style(s) => 1 + count(&s.nested),
                    Rule::Media { rules, .. }
                    | Rule::Supports { rules, .. }
                    | Rule::LayerBlock { rules, .. }
                    | Rule::Scope { rules, .. }
                    | Rule::Container { rules, .. } => count(rules),
                    Rule::StartingStyle { .. }
                    | Rule::LayerStatement(_)
                    | Rule::Import(_)
                    | Rule::Namespace { .. }
                    | Rule::Property { .. }
                    | Rule::Keyframes(_)
                    | Rule::FontFace(_)
                    | Rule::PositionTry { .. }
                    | Rule::Function { .. }
                    | Rule::FunctionDeclarations(_)
                    | Rule::Margin { .. }
                    | Rule::Other(_) => 0,
                })
                .sum()
        }
        count(&self.rules)
    }

    pub fn declaration_count(&self) -> usize {
        fn count(rules: &[Rule]) -> usize {
            rules
                .iter()
                .map(|r| match r {
                    Rule::Style(s) => s.block.len() + count(&s.nested),
                    Rule::Media { rules, .. }
                    | Rule::Supports { rules, .. }
                    | Rule::LayerBlock { rules, .. }
                    | Rule::Scope { rules, .. }
                    | Rule::Container { rules, .. } => count(rules),
                    Rule::StartingStyle { .. }
                    | Rule::LayerStatement(_)
                    | Rule::Import(_)
                    | Rule::Namespace { .. }
                    | Rule::Property { .. }
                    | Rule::Keyframes(_)
                    | Rule::FontFace(_)
                    | Rule::PositionTry { .. }
                    | Rule::Function { .. }
                    | Rule::FunctionDeclarations(_)
                    | Rule::Margin { .. }
                    | Rule::Other(_) => 0,
                })
                .sum()
        }
        count(&self.rules)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceChange {
    Inserted,
    Removed,
    Changed,
}

pub(crate) struct InsertContext {
    pub namespaces: Arc<Namespaces>,
    pub nest: Option<(Arc<Nest>, bool)>,
    pub in_style_rule: bool,
    pub scope: Option<Arc<Scope>>,
    pub in_function: bool,
    pub top_level: bool,
    pub depth: usize,
}

pub(crate) enum InsertError {
    Syntax,
    Limit,
}

pub(crate) fn starts_with_at_rule(text: &str, names: &[&str]) -> bool {
    let mut parser = Parser::new(text);
    matches!(parser.next(), Ok(cssparser::Token::AtKeyword(name)) if names.iter().any(|n| name.eq_ignore_ascii_case(n)))
}

fn nesting_budget(depth: usize) -> Result<u8, InsertError> {
    let left = usize::from(limits::PARSE_NESTING).checked_sub(depth).filter(|left| *left > 0).ok_or(InsertError::Limit)?;
    u8::try_from(left).map_err(|_| InsertError::Limit)
}

pub(crate) fn parse_rule_for_insert(
    text: &str,
    ctx: &InsertContext,
    atoms: &mut Atoms,
    mode: ParseMode,
) -> Result<(Rule, Option<Arc<Namespaces>>, ParseStats), InsertError> {
    let budget = nesting_budget(ctx.depth)?;
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(budget);
    let mut top = TopParser {
        atoms,
        mode,
        stats: ParseStats::default(),
        seen_other: false,
        nested: !ctx.top_level,
        cssom: true,
        namespaces: Arc::clone(&ctx.namespaces),
        style: ctx.nest.as_ref().map(|(nest, scoped)| StyleContext { nest: nest.clone(), own: false, scoped: *scoped, in_style_rule: ctx.in_style_rule }),
        scope: ctx.scope.clone(),
        lead: BlockBuilder::default(),
        pending: BlockBuilder::default(),
        seen_rule: false,
        out: Vec::new(),
    };
    if ctx.in_function {
        let rule = parse_in_function(text, &mut parser, &mut top, budget)?;
        return Ok((rule, None, top.stats));
    }
    let parsed = cssparser::parse_one_rule(&mut parser, &mut top).is_ok();
    let namespaces = (!Arc::ptr_eq(&top.namespaces, &ctx.namespaces)).then(|| top.namespaces.clone());
    let stats = top.stats;
    let mut out = std::mem::take(&mut top.out);
    if parsed
        && out.len() == 1
        && let Some(rule) = out.pop()
    {
        return Ok((rule, namespaces, stats));
    }
    let Some((nest, _)) = &ctx.nest else { return Err(InsertError::Syntax) };
    let mut block = DeclarationBlock::default();
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(budget);
    crate::properties::block::parse_declarations(&mut parser, &mut block, mode);
    if block.is_empty() {
        return Err(InsertError::Syntax);
    }
    let rule = Rule::Style(StyleRule {
        selectors: nest.list.clone(),
        block: Arc::new(block),
        nest: nest.parent.clone(),
        scope: ctx.scope.clone(),
        nested: Vec::new(),
        declarations_only: true,
    });
    Ok((rule, None, ParseStats::default()))
}

fn parse_in_function(text: &str, parser: &mut Parser, top: &mut TopParser, budget: u8) -> Result<Rule, InsertError> {
    let mut body = FunctionBody::new(top);
    if cssparser::parse_one_rule(parser, &mut body).is_ok()
        && let Some(rule) = body.out.pop()
    {
        return Ok(rule);
    }
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(budget);
    let mut rules = FunctionBody::read(top, &mut parser);
    match (rules.pop(), rules.is_empty()) {
        (Some(rule @ Rule::FunctionDeclarations(_)), true) => Ok(rule),
        _ => Err(InsertError::Syntax),
    }
}

pub(crate) fn parse_selector_in(text: &str, ctx: &InsertContext, atoms: &mut Atoms) -> Option<Arc<SelectorList>> {
    let mut parse = ParseContext::with_namespaces(atoms, &ctx.namespaces);
    let list = match &ctx.nest {
        Some((nest, scoped)) => parse_nested_list(&mut parse, text, nest.specificity(), *scoped),
        None => parse_list(&mut parse, text),
    };
    list.map(Arc::new)
}

pub(crate) struct Renest<'a> {
    pub atoms: &'a mut Atoms,
    pub namespaces: &'a Namespaces,
}

impl Renest<'_> {
    fn reparse(&mut self, list: &Arc<SelectorList>, nest: &Nest, scoped: bool) -> Arc<SelectorList> {
        let mut ctx = ParseContext::with_namespaces(self.atoms, self.namespaces);
        parse_nested_list(&mut ctx, &list.to_css(), nest.specificity(), scoped).map(Arc::new).unwrap_or_else(|| list.clone())
    }

    pub fn style_rule(&mut self, style: &mut StyleRule, selectors: Arc<SelectorList>) {
        style.selectors = selectors;
        let nest = Arc::new(Nest::new(style.selectors.clone(), style.nest.clone()));
        let scope = style.scope.clone();
        self.rules(&mut style.nested, &nest, false, &scope, 0);
    }

    fn rules(&mut self, rules: &mut [Rule], nest: &Arc<Nest>, scoped: bool, scope: &Option<Arc<Scope>>, depth: usize) {
        if depth > usize::from(limits::PARSE_NESTING) {
            return;
        }
        for rule in rules {
            match rule {
                Rule::Style(style) if style.declarations_only => {
                    style.selectors = nest.list.clone();
                    style.nest = nest.parent.clone();
                    style.scope = scope.clone();
                }
                Rule::Style(style) => {
                    style.selectors = self.reparse(&style.selectors, nest, scoped);
                    style.nest = Some(nest.clone());
                    style.scope = scope.clone();
                    let inner = Arc::new(Nest::new(style.selectors.clone(), Some(nest.clone())));
                    self.rules(&mut style.nested, &inner, false, scope, depth + 1);
                }
                Rule::Media { rules, .. }
                | Rule::Supports { rules, .. }
                | Rule::LayerBlock { rules, .. }
                | Rule::Container { rules, .. }
                | Rule::StartingStyle { rules } => self.rules(rules, nest, scoped, scope, depth + 1),
                Rule::Scope { scope: own, implicit_start, rules } => {
                    let start = if *implicit_start && !scoped {
                        let mut ctx = ParseContext::with_namespaces(self.atoms, self.namespaces);
                        parse_nested_list(&mut ctx, "&", nest.specificity(), false).map(Arc::new)
                    } else {
                        own.start.as_ref().map(|start| self.reparse(start, nest, scoped))
                    };
                    let rebuilt = Arc::new(Scope {
                        start,
                        start_nest: Some(nest.clone()),
                        end: own.end.clone(),
                        root_nest: own.root_nest.clone(),
                        parent: scope.clone(),
                    });
                    *own = rebuilt.clone();
                    let root = own.root_nest.clone();
                    self.rules(rules, &root, true, &Some(rebuilt), depth + 1);
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn parse_descriptors(text: &str, body: DescriptorBody) -> Descriptors {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    descriptor_block(&mut parser, body).out
}

pub(crate) fn parse_margin_rule(text: &str) -> Option<Rule> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut body = DescriptorParser { body: DescriptorBody::Page, out: Descriptors::default(), margins: Vec::new(), feature_values: Vec::new() };
    cssparser::parse_one_rule(&mut parser, &mut body).ok()?;
    let mut margins = body.margins;
    if margins.len() == 1 { margins.pop() } else { None }
}

pub(crate) fn add_stats(into: &mut ParseStats, more: ParseStats) {
    into.pseudo_element_selectors += more.pseudo_element_selectors;
    into.nested_style_rules += more.nested_style_rules;
    into.ignored_at_rules += more.ignored_at_rules;
    into.invalid_rules += more.invalid_rules;
}

fn note_dropped(text: &str) {
    if log::log_enabled!(log::Level::Debug) {
        let head: String = text.chars().take(160).collect();
        log::debug!("acss: dropped a rule or declaration that does not parse: {head:?}");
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
             @layer { i { color: blue } i::before, i::target-text, i { color: red } }
             @layer base { u { color: green } }
             @keyframes spin { from { opacity: 0 } }
             @import url(late.css);
             bad] { color: red }
             div { color: red; & span { color: blue } }
             @unknown { }",
            &mut atoms,
            ParseMode::Author,
        );
        assert_eq!(sheet.style_rule_count(), 8);
        assert_eq!(sheet.stats.pseudo_element_selectors, 1);
        assert_eq!(sheet.stats.nested_style_rules, 0);
        assert_eq!(sheet.stats.ignored_at_rules, 0);
        assert!(sheet.rules.iter().any(|r| matches!(r, Rule::Keyframes(k) if &*k.name == "spin" && k.frames().len() == 1)));
        assert!(matches!(sheet.rules.first(), Some(Rule::Import(import)) if &*import.url == "a.css" && import.layer == Some(Some(vec![Box::from("base")]))));
        assert!(matches!(sheet.rules.get(1), Some(Rule::LayerStatement(names)) if names.len() == 2));
        assert!(sheet.stats.invalid_rules >= 3);
    }
}
