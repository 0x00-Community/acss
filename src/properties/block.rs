use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use cssparser::{CowRcStr, DeclarationParser, Parser, ParserState, RuleBodyItemParser, RuleBodyParser, Token, parse_important};

use super::custom::{self, CustomDeclaration, Name, Scan, trim_css};
use super::shorthand;
use super::{
    CssWide, Declaration, LogicalGroup, LonghandId, LonghandSet, ParseMode, PropertyId, ShorthandId, Unparsed, parse_longhand_value, parse_ua_longhand_value,
};
use crate::limits;
use crate::values::{Leniency, PResult, invalid};

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub decl: Declaration,
    pub important: bool,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Key {
    Long(LonghandId),
    Custom(custom::Name),
}

impl Key {
    fn of(decl: &Declaration) -> Option<Key> {
        match decl {
            Declaration::Custom(name, _) => Some(Key::Custom(name.clone())),
            other => other.longhand().map(Key::Long),
        }
    }

    fn from_id(id: &PropertyId) -> Option<Key> {
        match id {
            PropertyId::Longhand(l) => Some(Key::Long(*l)),
            PropertyId::Custom(n) => Some(Key::Custom(n.clone())),
            PropertyId::Shorthand(_) => None,
        }
    }

    fn name(&self) -> &str {
        match self {
            Key::Long(l) => l.name(),
            Key::Custom(n) => n.as_str(),
        }
    }

    fn names(&self, decl: &Declaration) -> bool {
        match (self, decl) {
            (Key::Custom(name), Declaration::Custom(other, _)) => name == other,
            (Key::Custom(_), _) | (Key::Long(_), Declaration::Custom(..)) => false,
            (Key::Long(l), other) => other.longhand() == Some(*l),
        }
    }
}

const INDEXED_FROM: usize = 12;

const LONGHAND_SLOTS: usize = super::LONGHAND_WORDS * 64;

#[derive(Clone, Debug, Default)]
pub struct DeclarationBlock {
    entries: Vec<Entry>,
    index: OnceLock<HashMap<Key, usize>>,
    longhands: LonghandSet,
    important: bool,
    customs: usize,
}

fn wide_alone(input: &mut Parser) -> Option<CssWide> {
    input
        .try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            i.expect_exhausted()?;
            CssWide::from_ident(&ident).ok_or_else(|| cssparser::ParseError::<()>::custom(()))
        })
        .ok()
}

pub fn parse_property_value(id: &PropertyId, input: &mut Parser, mode: ParseMode) -> PResult<Vec<Declaration>> {
    parse_property_value_in(id, input, mode, false)
}

pub(crate) fn plain_value(text: &str) -> bool {
    !text.bytes().any(|b| matches!(b, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b';' | b'!' | b'"' | b'\''))
}

fn parse_property_value_in(id: &PropertyId, input: &mut Parser, mode: ParseMode, plain: bool) -> PResult<Vec<Declaration>> {
    if let PropertyId::Custom(name) = id {
        let value = custom::parse_custom(input)?;
        return Ok(vec![Declaration::Custom(name.clone(), value)]);
    }
    let longhands: Vec<LonghandId> = match id {
        PropertyId::Longhand(l) => vec![*l],
        PropertyId::Shorthand(s) => s.longhands().to_vec(),
        PropertyId::Custom(_) => vec![],
    };
    if let Some(wide) = wide_alone(input) {
        return Ok(longhands.into_iter().map(|l| Declaration::Wide(l, wide)).collect());
    }
    let start = input.position();
    let state = input.state();
    let mut found = Scan::default();
    if !plain {
        custom::scan_property_value(input, &mut found)?;
    }
    if found.references {
        let Some(css) = crate::text::close_open_blocks(trim_css(input.slice_from(start))) else { return invalid() };
        if css.is_empty() {
            return invalid();
        }
        let shorthand = match id {
            PropertyId::Shorthand(s) => Some(*s),
            _ => None,
        };
        let unparsed = Arc::new(Unparsed { css, shorthand, mode, namespaces: None });
        return Ok(longhands.into_iter().map(|l| Declaration::Unparsed(l, unparsed.clone())).collect());
    }
    if found.random {
        let Some(text) = crate::values::random::simplify_keys(input.slice_from(start), id.name()) else { return invalid() };
        let mut parser = Parser::new(&text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        return parser.parse_entirely(|p| parse_parsed_value(id, p, mode)).map_err(|_| cssparser::ParseError::custom(()));
    }
    input.reset(&state);
    parse_parsed_value(id, input, mode)
}

fn parse_parsed_value(id: &PropertyId, input: &mut Parser, mode: ParseMode) -> PResult<Vec<Declaration>> {
    let _leniency = match mode {
        ParseMode::SvgAttribute => Some(Leniency::SvgNumbers.enter()),
        ParseMode::Quirks => Some(super::quirks::leniency(id).enter()),
        ParseMode::Author | ParseMode::UserAgent | ParseMode::WebkitLegacy => None,
    };
    match id {
        PropertyId::Longhand(l) => {
            let decl = match (mode, l) {
                (ParseMode::WebkitLegacy, LonghandId::Perspective) => Declaration::Perspective(crate::values::Perspective::parse_webkit(input)?),
                (ParseMode::WebkitLegacy, LonghandId::Transform) => Declaration::Transform(crate::values::Transform::parse_webkit(input)?),
                (ParseMode::WebkitLegacy, LonghandId::LineBreak) if input.try_parse(|i| i.expect_ident_matching("after-white-space")).is_ok() => {
                    Declaration::LineBreak(super::keywords::LineBreak::Auto)
                }
                (ParseMode::WebkitLegacy, LonghandId::MaskComposite) => Declaration::MaskComposite(crate::values::Composites::parse_webkit(input)?),
                (ParseMode::WebkitLegacy, LonghandId::MaskClip) => Declaration::MaskClip(crate::values::MaskClips::parse_webkit(input)?),
                (ParseMode::WebkitLegacy, LonghandId::MaskOrigin) => Declaration::MaskOrigin(crate::values::MaskOrigins::parse_webkit(input)?),
                (ParseMode::Author | ParseMode::WebkitLegacy | ParseMode::SvgAttribute | ParseMode::Quirks, _) => parse_longhand_value(*l, input)?,
                (ParseMode::UserAgent, _) => parse_ua_longhand_value(*l, input)?,
            };
            input.expect_exhausted()?;
            Ok(vec![decl])
        }
        PropertyId::Shorthand(ShorthandId::BorderRadius) if mode == ParseMode::WebkitLegacy => super::decoration::parse_webkit_border_radius(input),
        PropertyId::Shorthand(s) => shorthand::parse(*s, input),
        PropertyId::Custom(_) => invalid(),
    }
}

pub(crate) fn split_important(full: &str) -> (&str, bool) {
    if !full.contains('!') {
        return (full, false);
    }
    split_important_tokens(full)
}

fn split_important_tokens(full: &str) -> (&str, bool) {
    let mut input = Parser::new(full);
    loop {
        let before = input.position();
        let state = input.state();
        let token = match input.next_including_whitespace_and_comments() {
            Ok(t) => t.clone(),
            Err(_) => return (full, false),
        };
        if matches!(
            token,
            cssparser::Token::Function(_) | cssparser::Token::ParenthesisBlock | cssparser::Token::SquareBracketBlock | cssparser::Token::CurlyBracketBlock
        ) {
            let _ = input.parse_nested_block(|block| {
                while block.next_including_whitespace_and_comments().is_ok() {}
                PResult::Ok(())
            });
            continue;
        }
        if token == cssparser::Token::Delim('!') {
            let after = input.state();
            input.reset(&state);
            if input.try_parse(parse_important).is_ok() && input.is_exhausted() {
                return (full.get(..before.byte_index()).unwrap_or(full), true);
            }
            input.reset(&after);
        }
    }
}

struct BlockParser {
    rules: bool,
    nested_rules: usize,
    mode: ParseMode,
}

impl<'i> DeclarationParser<'i> for BlockParser {
    type Declaration = (Vec<Declaration>, bool);
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<(Vec<Declaration>, bool)> {
        parse_declaration(&name, input, self.mode)
    }
}

pub(crate) fn parse_declaration(name: &str, input: &mut Parser, mode: ParseMode) -> PResult<(Vec<Declaration>, bool)> {
    let Some(id) = PropertyId::parse(name) else { return invalid() };
    let start = input.position();
    while input.next_including_whitespace_and_comments().is_ok() {}
    let (text, important) = split_important(input.slice_from(start));
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mode = mode.for_name(name);
    let plain = plain_value(text);
    let decls = parser.parse_entirely(|p| parse_property_value_in(&id, p, mode, plain))?;
    Ok((decls, important))
}

impl<'i> cssparser::AtRuleParser<'i> for BlockParser {
    type Prelude = ();
    type AtRule = (Vec<Declaration>, bool);
    type Error = ();

    fn parse_prelude(&mut self, _name: CowRcStr<'i>, input: &mut Parser<'i>) -> PResult<()> {
        if !self.rules {
            return invalid();
        }
        while input.next().is_ok() {}
        Ok(())
    }

    fn rule_without_block(&mut self, _prelude: (), _start: &ParserState) -> Result<(Vec<Declaration>, bool), ()> {
        self.nested_rules += 1;
        Ok((Vec::new(), false))
    }

    fn parse_block(&mut self, _prelude: (), _start: &ParserState, _input: &mut Parser<'i>) -> PResult<(Vec<Declaration>, bool)> {
        self.nested_rules += 1;
        Ok((Vec::new(), false))
    }
}

impl<'i> cssparser::QualifiedRuleParser<'i> for BlockParser {
    type Prelude = ();
    type QualifiedRule = (Vec<Declaration>, bool);
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> PResult<()> {
        while input.next().is_ok() {}
        Ok(())
    }

    fn parse_block(&mut self, _prelude: (), _start: &ParserState, _input: &mut Parser<'i>) -> PResult<(Vec<Declaration>, bool)> {
        self.nested_rules += 1;
        Ok((Vec::new(), false))
    }
}

impl<'i> RuleBodyItemParser<'i, (Vec<Declaration>, bool), ()> for BlockParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        self.rules
    }
}

fn skip_stray_braces(input: &mut Parser) {
    loop {
        let state = input.state();
        match input.next() {
            Ok(Token::Semicolon) => {}
            Ok(Token::CloseCurlyBracket) => {
                let _: PResult<()> = input.parse_until_after(cssparser::Delimiter::Semicolon, |rest| {
                    while rest.next().is_ok() {}
                    Ok(())
                });
            }
            _ => {
                input.reset(&state);
                return;
            }
        }
    }
}

fn parse_body(input: &mut Parser, block: &mut DeclarationBlock, rules: bool, mode: ParseMode, accepts: fn(&Declaration, bool) -> bool) -> usize {
    input.set_nested_block_limit(limits::PARSE_NESTING);
    let mut parser = BlockParser { rules, nested_rules: 0, mode };
    let mut builder = BlockBuilder::from(std::mem::take(block));
    {
        let mut body = RuleBodyParser::new(input, &mut parser);
        loop {
            if !rules {
                skip_stray_braces(body.input);
            }
            let Some(item) = body.next() else { break };
            let Ok((decls, important)) = item else { continue };
            for decl in decls.into_iter().filter(|decl| accepts(decl, important)) {
                builder.push_parsed(decl, important);
            }
        }
    }
    *block = builder.finish();
    parser.nested_rules
}

#[derive(Default)]
pub(crate) struct BlockBuilder {
    slots: Vec<Option<Entry>>,
    seen: LonghandSet,
    long_at: Option<Box<[usize]>>,
    custom_at: HashMap<custom::Name, usize>,
    customs: usize,
}

impl BlockBuilder {
    fn long_position(&mut self, id: LonghandId) -> Option<usize> {
        let table = self.long_at.get_or_insert_with(|| {
            let mut table = vec![usize::MAX; LONGHAND_SLOTS].into_boxed_slice();
            for (i, entry) in self.slots.iter().enumerate() {
                if let Some(at) = entry.as_ref().and_then(|e| match &e.decl {
                    Declaration::Custom(..) => None,
                    other => other.longhand(),
                }) && let Some(slot) = table.get_mut(at.index())
                {
                    *slot = i;
                }
            }
            table
        });
        table.get(id.index()).copied().filter(|i| *i != usize::MAX)
    }

    pub(crate) fn push_parsed(&mut self, decl: Declaration, important: bool) {
        let Some(key) = Key::of(&decl) else { return };
        let previous = match &key {
            Key::Long(l) if self.seen.contains(*l) => self.long_position(*l),
            Key::Long(_) => None,
            Key::Custom(name) => self.custom_at.get(name).copied(),
        };
        match previous {
            Some(i) => {
                let Some(slot) = self.slots.get_mut(i) else { return };
                if slot.as_ref().is_some_and(|e| e.important) && !important {
                    return;
                }
                *slot = None;
            }
            None => {
                if matches!(key, Key::Custom(_)) {
                    if self.customs >= limits::BLOCK_CUSTOM_PROPERTIES {
                        return;
                    }
                    self.customs += 1;
                }
            }
        }
        let at = self.slots.len();
        match key {
            Key::Long(l) => {
                self.seen.insert(l);
                if let Some(slot) = self.long_at.as_mut().and_then(|t| t.get_mut(l.index())) {
                    *slot = at;
                }
            }
            Key::Custom(name) => {
                self.custom_at.insert(name, at);
            }
        }
        self.slots.push(Some(Entry { decl, important }));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(crate) fn finish(self) -> DeclarationBlock {
        let mut block = DeclarationBlock { entries: self.slots.into_iter().flatten().collect(), ..DeclarationBlock::default() };
        block.reindex();
        block
    }
}

impl From<DeclarationBlock> for BlockBuilder {
    fn from(block: DeclarationBlock) -> BlockBuilder {
        let mut builder = BlockBuilder::default();
        for entry in block.entries {
            builder.push_parsed(entry.decl, entry.important);
        }
        builder
    }
}

pub fn parse_declarations(input: &mut Parser, block: &mut DeclarationBlock, mode: ParseMode) {
    parse_body(input, block, false, mode, |_, _| true);
}

const POSITION_TRY_PROPERTIES: &[&str] = &[
    "top",
    "right",
    "bottom",
    "left",
    "inset-block-start",
    "inset-block-end",
    "inset-inline-start",
    "inset-inline-end",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "margin-block-start",
    "margin-block-end",
    "margin-inline-start",
    "margin-inline-end",
    "width",
    "height",
    "block-size",
    "inline-size",
    "min-width",
    "min-height",
    "min-block-size",
    "min-inline-size",
    "max-width",
    "max-height",
    "max-block-size",
    "max-inline-size",
    "align-self",
    "justify-self",
    "position-anchor",
    "position-area",
];

pub(crate) fn position_try_accepts(decl: &Declaration, important: bool) -> bool {
    !important && decl.longhand().is_some_and(|l| POSITION_TRY_PROPERTIES.contains(&l.name()))
}

pub(crate) fn parse_position_try(input: &mut Parser, mode: ParseMode) -> DeclarationBlock {
    let mut block = DeclarationBlock::default();
    parse_body(input, &mut block, false, mode, position_try_accepts);
    block
}

pub fn parse_rule_body(input: &mut Parser, block: &mut DeclarationBlock, mode: ParseMode) -> usize {
    parse_body(input, block, true, mode, |_, _| true)
}

impl PartialEq for DeclarationBlock {
    fn eq(&self, other: &DeclarationBlock) -> bool {
        self.entries == other.entries
    }
}

fn presentation_attribute(name: &str, value: &str) -> Vec<Declaration> {
    match PropertyId::parse(name) {
        Some(PropertyId::Longhand(LonghandId::D)) => vec![Declaration::D(crate::values::svg::path_attribute(value))],
        Some(PropertyId::Longhand(LonghandId::Transform)) => crate::values::svg::transform_attribute(value).map(Declaration::Transform).into_iter().collect(),
        Some(id @ (PropertyId::Longhand(_) | PropertyId::Shorthand(_))) => {
            let mut parser = Parser::new(value);
            parser.set_nested_block_limit(limits::PARSE_NESTING);
            parser.parse_entirely(|p| parse_property_value(&id, p, ParseMode::SvgAttribute)).unwrap_or_default()
        }
        Some(PropertyId::Custom(_)) | None => Vec::new(),
    }
}

impl DeclarationBlock {
    pub fn parse(text: &str) -> DeclarationBlock {
        DeclarationBlock::parse_in(text, ParseMode::Author)
    }

    pub fn parse_in(text: &str, mode: ParseMode) -> DeclarationBlock {
        let mut block = DeclarationBlock::default();
        let mut parser = Parser::new(text);
        parse_declarations(&mut parser, &mut block, mode);
        block
    }

    pub fn presentation_attributes(attributes: &[(&str, &str)]) -> DeclarationBlock {
        let mut builder = BlockBuilder::default();
        for (name, value) in attributes {
            for decl in presentation_attribute(name, value) {
                builder.push_parsed(decl, false);
            }
        }
        builder.finish()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn longhands(&self) -> &LonghandSet {
        &self.longhands
    }

    pub fn has_important(&self) -> bool {
        self.important
    }

    pub fn has_custom(&self) -> bool {
        self.customs > 0
    }

    fn position(&self, key: &Key) -> Option<usize> {
        match key {
            Key::Long(l) if !self.longhands.contains(*l) => return None,
            Key::Custom(_) if self.customs == 0 => return None,
            _ => {}
        }
        if self.entries.len() < INDEXED_FROM {
            return self.entries.iter().position(|e| key.names(&e.decl));
        }
        self.index.get_or_init(|| self.entries.iter().enumerate().filter_map(|(i, e)| Key::of(&e.decl).map(|k| (k, i))).collect()).get(key).copied()
    }

    fn reindex(&mut self) {
        self.index = OnceLock::new();
        self.longhands = LonghandSet::EMPTY;
        self.important = false;
        self.customs = 0;
        for e in &self.entries {
            match &e.decl {
                Declaration::Custom(..) => self.customs += 1,
                other => {
                    if let Some(l) = other.longhand() {
                        self.longhands.insert(l);
                    }
                }
            }
            self.important |= e.important;
        }
    }

    fn append(&mut self, entry: Entry) {
        let Some(key) = Key::of(&entry.decl) else { return };
        match &key {
            Key::Custom(_) if self.customs >= limits::BLOCK_CUSTOM_PROPERTIES => return,
            Key::Custom(_) => self.customs += 1,
            Key::Long(l) => self.longhands.insert(*l),
        }
        self.important |= entry.important;
        let at = self.entries.len();
        self.entries.push(entry);
        if let Some(index) = self.index.get_mut() {
            index.insert(key, at);
        }
    }

    fn other_mapping_follows(&self, key: &Key, at: usize) -> bool {
        let Key::Long(id) = key else { return false };
        let Some((group, logical)) = mapping(*id) else { return false };
        let later = self.entries.get(at + 1..).unwrap_or_default();
        later.iter().filter_map(|e| e.decl.longhand()).filter_map(mapping).any(|other| other == (group, !logical))
    }

    fn set_in_place(&mut self, decl: Declaration, important: bool) -> bool {
        let Some(key) = Key::of(&decl) else { return false };
        let entry = Entry { decl, important };
        if let Some(i) = self.position(&key)
            && self.other_mapping_follows(&key, i)
        {
            self.entries.remove(i);
            self.reindex();
            self.append(entry);
            return true;
        }
        match self.position(&key) {
            Some(i) => match self.entries.get_mut(i) {
                Some(existing) if *existing == entry => false,
                Some(existing) => {
                    *existing = entry;
                    self.important = self.entries.iter().any(|e| e.important);
                    true
                }
                None => false,
            },
            None => {
                let before = self.entries.len();
                self.append(entry);
                self.entries.len() != before
            }
        }
    }

    pub fn set_property(&mut self, name: &str, value: &str, priority: &str) -> bool {
        self.set_property_in(name, value, priority, ParseMode::Author)
    }

    pub(crate) fn taint_custom(&mut self, name: &Name) {
        let at = self.entries.iter().position(|e| matches!(&e.decl, Declaration::Custom(n, _) if n == name));
        if let Some(Entry { decl: Declaration::Custom(_, CustomDeclaration::Value(value)), .. }) = at.and_then(|at| self.entries.get_mut(at)) {
            Arc::make_mut(value).tainted = true;
        }
    }

    pub(crate) fn set_property_in(&mut self, name: &str, value: &str, priority: &str, mode: ParseMode) -> bool {
        let Some(id) = PropertyId::parse(name) else { return false };
        if value.is_empty() {
            return self.remove(&id);
        }
        let important = if priority.is_empty() {
            false
        } else if priority.eq_ignore_ascii_case("important") {
            true
        } else {
            return false;
        };
        let mut parser = Parser::new(value);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        if split_important(value).1 {
            return false;
        }
        let mode = mode.for_name(name);
        let Ok(decls) = parser.parse_entirely(|p| parse_property_value(&id, p, mode)) else { return false };
        let mut changed = false;
        for decl in decls {
            changed |= self.set_in_place(decl, important);
        }
        changed
    }

    fn remove(&mut self, id: &PropertyId) -> bool {
        let keys: Vec<Key> = match id {
            PropertyId::Shorthand(s) => s.longhands().iter().map(|l| Key::Long(*l)).collect(),
            other => Key::from_id(other).into_iter().collect(),
        };
        let before = self.entries.len();
        self.entries.retain(|e| Key::of(&e.decl).is_none_or(|k| !keys.contains(&k)));
        if before == self.entries.len() {
            return false;
        }
        self.reindex();
        true
    }

    pub fn remove_property(&mut self, name: &str) -> String {
        let Some(id) = PropertyId::parse(name) else { return String::new() };
        let old = self.property_value(name);
        self.remove(&id);
        old
    }

    fn longhand_entry(&self, id: LonghandId) -> Option<&Entry> {
        self.position(&Key::Long(id)).and_then(|i| self.entries.get(i))
    }

    pub fn property_value(&self, name: &str) -> String {
        let Some(id) = PropertyId::parse(name) else { return String::new() };
        match id {
            PropertyId::Shorthand(s) => {
                let entries: Option<Vec<&Entry>> = s.longhands().iter().map(|l| self.longhand_entry(*l)).collect();
                match entries {
                    Some(entries) if entries.windows(2).all(|w| matches!(w, [a, b] if a.important == b.important)) => {
                        super::decoration::read_as(name, shorthand::serialize(s, &entries.iter().map(|e| &e.decl).collect::<Vec<_>>()))
                    }
                    _ => String::new(),
                }
            }
            other => match Key::from_id(&other).and_then(|k| self.position(&k)).and_then(|i| self.entries.get(i)) {
                Some(Entry { decl: Declaration::Unparsed(_, u), .. }) if u.shorthand.is_some() => String::new(),
                Some(e) => {
                    let mut s = String::new();
                    e.decl.value_css(&mut s);
                    s
                }
                None => String::new(),
            },
        }
    }

    pub fn property_priority(&self, name: &str) -> &'static str {
        let Some(id) = PropertyId::parse(name) else { return "" };
        let important = match id {
            PropertyId::Shorthand(s) => {
                let all: Option<Vec<&Entry>> = s.longhands().iter().map(|l| self.longhand_entry(*l)).collect();
                all.is_some_and(|all| !all.is_empty() && all.iter().all(|e| e.important))
            }
            other => Key::from_id(&other).and_then(|k| self.position(&k)).and_then(|i| self.entries.get(i)).is_some_and(|e| e.important),
        };
        if important { "important" } else { "" }
    }

    pub fn item(&self, index: usize) -> Option<String> {
        self.entries.get(index).and_then(|e| Key::of(&e.decl)).map(|k| k.name().to_owned())
    }

    pub fn set_css_text(&mut self, text: &str) {
        *self = DeclarationBlock::parse(text);
    }

    pub fn css_text(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut done = vec![false; self.entries.len()];
        for (i, entry) in self.entries.iter().enumerate() {
            if done.get(i).copied().unwrap_or(true) {
                continue;
            }
            let mut emitted = false;
            if let Some(long) = entry.decl.longhand() {
                for s in folding_shorthands(long) {
                    let idx: Option<Vec<usize>> = s.longhands().iter().map(|l| self.position(&Key::Long(*l))).collect();
                    let Some(idx) = idx else { continue };
                    if idx.iter().any(|j| done.get(*j).copied().unwrap_or(true)) {
                        continue;
                    }
                    let between = idx.iter().min().zip(idx.iter().max()).and_then(|(first, last)| self.entries.get(*first..=*last)).unwrap_or_default();
                    if between.len() > idx.len() && others_of_its_groups(*s, between) {
                        continue;
                    }
                    let members: Vec<&Entry> = idx.iter().filter_map(|j| self.entries.get(*j)).collect();
                    if !members.iter().all(|e| e.important == entry.important) {
                        continue;
                    }
                    let value = shorthand::serialize(*s, &members.iter().map(|e| &e.decl).collect::<Vec<_>>());
                    if value.is_empty() {
                        continue;
                    }
                    out.push(format!("{}: {}{};", s.name(), value, if entry.important { " !important" } else { "" }));
                    for j in idx {
                        if let Some(d) = done.get_mut(j) {
                            *d = true;
                        }
                    }
                    emitted = true;
                    break;
                }
            }
            if emitted {
                continue;
            }
            if let Some(d) = done.get_mut(i) {
                *d = true;
            }
            let mut value = String::new();
            entry.decl.value_css(&mut value);
            if matches!(&entry.decl, Declaration::Unparsed(_, u) if u.shorthand.is_some()) {
                continue;
            }
            let Some(key) = Key::of(&entry.decl) else { continue };
            let mut name = String::new();
            match &key {
                Key::Custom(_) => crate::values::write_ident(&mut name, key.name()),
                Key::Long(_) => name.push_str(key.name()),
            }
            out.push(format!("{name}: {}{};", value, if entry.important { " !important" } else { "" }));
        }
        out.join(" ")
    }

    pub fn custom(&self, name: &custom::Name) -> Option<&CustomDeclaration> {
        match self.position(&Key::Custom(name.clone())).and_then(|i| self.entries.get(i)).map(|e| &e.decl) {
            Some(Declaration::Custom(_, v)) => Some(v),
            _ => None,
        }
    }
}

fn mapping(id: LonghandId) -> Option<(LogicalGroup, bool)> {
    match (id.logical(), id.physical()) {
        (Some((group, _)), _) => Some((group, true)),
        (None, Some((group, _))) => Some((group, false)),
        (None, None) => None,
    }
}

fn others_of_its_groups(shorthand: ShorthandId, entries: &[Entry]) -> bool {
    let own = shorthand.longhands();
    let grouped = |l: LonghandId| mapping(l).is_some_and(|(group, _)| own.iter().filter_map(|o| mapping(*o)).any(|(of, _)| of == group));
    entries.iter().filter_map(|e| e.decl.longhand()).any(|l| !own.contains(&l) && grouped(l))
}

fn folding_shorthands(long: LonghandId) -> &'static [ShorthandId] {
    static TABLE: std::sync::LazyLock<Vec<Vec<ShorthandId>>> = std::sync::LazyLock::new(|| {
        let mut folding: Vec<ShorthandId> = ShorthandId::ALL.into_iter().filter(|s| !s.legacy() && s.folds()).collect();
        folding.sort_by_key(|s| std::cmp::Reverse(s.longhands().len()));
        let mut table = vec![Vec::new(); LonghandId::COUNT];
        for s in folding {
            for l in s.longhands().iter() {
                if let Some(list) = table.get_mut(l.index())
                    && !list.contains(&s)
                {
                    list.push(s);
                }
            }
        }
        table
    });
    TABLE.get(long.index()).map(Vec::as_slice).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::growth;

    #[test]
    fn repeated_declarations_parse_in_linear_time() {
        growth::assert_linear(750, |times| {
            let text = "all: inherit; color: red; --x: 1; ".repeat(times);
            let (took, block) = growth::timed(|| DeclarationBlock::parse(&text));
            assert_eq!(block.entries().len(), DeclarationBlock::parse("all: inherit; color: red; --x: 1;").entries().len());
            assert_eq!(block.property_value("color"), "red");
            assert_eq!(block.property_value("--x"), "1");
            took
        });
    }

    #[test]
    fn a_stray_closing_brace_takes_its_declaration_with_it() {
        for (text, wanted) in [
            ("}color: red", ""),
            ("} color: red; z-index: 1", "z-index: 1;"),
            ("; }; z-index: 1", "z-index: 1;"),
            ("z-index: 1; }color: red; } a(;) ;", "z-index: 1;"),
            ("{}color: red; z-index: 1", "z-index: 1;"),
            ("@foo{}z-index: 1", "z-index: 1;"),
        ] {
            assert_eq!(DeclarationBlock::parse(text).css_text(), wanted, "{text}");
        }
    }

    #[test]
    fn a_set_property_goes_after_those_of_the_other_mapping() {
        let mut block = DeclarationBlock::parse("padding: 1px; padding-inline-start: 2px; color: red");
        assert!(block.set_property("padding-top", "1px", ""));
        assert_eq!(block.item(5).as_deref(), Some("padding-top"));
        assert!(!block.set_property("padding-top", "1px", ""));
        assert!(!block.set_property("color", "red", ""));
        assert!(block.set_property("--x", " ", "") && !block.set_property("color", " ", ""));
        assert_eq!((block.property_value("--x").as_str(), block.property_value("color").as_str()), ("", "red"));
    }

    #[test]
    fn a_repeated_declaration_moves_to_the_end_unless_it_loses_to_important() {
        let block = DeclarationBlock::parse("color: red; margin-top: 1px; color: blue");
        assert_eq!(block.css_text(), "margin-top: 1px; color: blue;");
        let block = DeclarationBlock::parse("color: red !important; margin-top: 1px; color: blue");
        assert_eq!(block.css_text(), "color: red !important; margin-top: 1px;");
    }

    #[test]
    fn cssom_round_trip() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("margin", "10px 20% calc(2em + 3ex) auto", ""));
        assert_eq!(b.property_value("margin"), "10px 20% calc(2em + 3ex) auto");
        assert_eq!(b.property_value("margin-left"), "auto");
        assert_eq!(b.len(), 4);
        b.set_property("margin-left", "20%", "");
        assert_eq!(b.property_value("margin"), "10px 20% calc(2em + 3ex)");
        assert_eq!(b.css_text(), "margin: 10px 20% calc(2em + 3ex);");
        assert!(!b.set_property("opacity", "red", ""));
        assert!(b.set_property("opacity", "50%", "important"));
        assert_eq!(b.property_value("opacity"), "0.5");
        assert_eq!(b.property_priority("opacity"), "important");
        assert_eq!(b.css_text(), "margin: 10px 20% calc(2em + 3ex); opacity: 0.5 !important;");
        b.set_property("margin-top", "var(--x)", "");
        assert_eq!(b.property_value("margin-top"), "var(--x)");
        assert_eq!(b.property_value("margin"), "");
        b.set_property("margin", "var(--y) 1px", "");
        assert_eq!(b.property_value("margin"), "var(--y) 1px");
        assert_eq!(b.property_value("margin-top"), "");
        assert_eq!(b.remove_property("margin"), "var(--y) 1px");
        assert_eq!(b.css_text(), "opacity: 0.5 !important;");
    }

    #[test]
    fn unshipped_pair_shorthands_do_not_fold_in_css_text() {
        let b = DeclarationBlock::parse("width: 100px; height: 200px; min-width: 1px; min-height: 2px; max-width: 3px; max-height: 4px");
        assert_eq!(b.css_text(), "width: 100px; height: 200px; min-width: 1px; min-height: 2px; max-width: 3px; max-height: 4px;");
        assert_eq!(b.property_value("size"), "100px 200px");
    }

    #[test]
    fn parsing_a_block() {
        let b = DeclarationBlock::parse("color: red; margin: 1px; color: bogus; z-index: 3 !important; z-index: 4; --a:  foo  bar ; width: inherit");
        assert_eq!(b.css_text(), "color: red; margin: 1px; z-index: 3 !important; --a: foo  bar; width: inherit;");
        assert_eq!(b.property_value("--a"), "foo  bar");
    }

    #[test]
    fn top_level_bang_is_not_a_declaration_value() {
        let b = DeclarationBlock::parse("--a: whee!; --b: f(!); --c: x !important; --d: y ! ie; margin: var(--m) !; --e: [!]");
        assert_eq!(b.css_text(), "--b: f(!); --c: x !important; --e: [!];");
    }

    #[test]
    fn many_custom_properties_stay_linear() {
        growth::assert_linear(5000, |count| {
            let text: String = (0..count).map(|i| format!("--v{i}: {i};")).collect();
            let (took, b) = growth::timed(|| DeclarationBlock::parse(&text));
            assert_eq!(b.len(), count);
            assert_eq!(b.property_value(&format!("--v{}", count - 1)), (count - 1).to_string());
            took
        });
    }

    #[test]
    fn custom_names_are_escaped_in_css_text() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("--\u{1c}", ":", ""));
        let css = b.css_text();
        assert_eq!(css, "--\\1c : :;");
        assert_eq!(DeclarationBlock::parse(&css).css_text(), css);
    }

    #[test]
    fn wide_keywords_on_shorthands() {
        let mut b = DeclarationBlock::default();
        b.set_property("margin", "inherit", "");
        assert_eq!(b.property_value("margin"), "inherit");
        assert_eq!(b.property_value("margin-top"), "inherit");
        b.set_property("margin-top", "initial", "");
        assert_eq!(b.property_value("margin"), "");
    }

    #[test]
    fn legacy_page_break_shorthands() {
        for (legacy, new) in [("page-break-before", "break-before"), ("page-break-after", "break-after")] {
            for (value, mapped) in [("always", "page"), ("auto", "auto"), ("left", "left"), ("right", "right"), ("avoid", "avoid")] {
                let mut b = DeclarationBlock::default();
                assert!(b.set_property(legacy, value, ""));
                assert_eq!(b.property_value(legacy), value);
                assert_eq!(b.property_value(new), mapped);
                assert_eq!(b.css_text(), format!("{new}: {mapped};"));
            }
            let mut b = DeclarationBlock::default();
            for value in ["page", "column"] {
                assert!(b.set_property(new, value, ""));
                assert_eq!(b.property_value(legacy), if value == "page" { "always" } else { "" });
                assert!(!b.set_property(legacy, value, ""));
            }
            let mut b = DeclarationBlock::default();
            assert!(b.set_property(legacy, "inherit", ""));
            assert_eq!(b.property_value(new), "inherit");
            assert_eq!(b.css_text(), format!("{new}: inherit;"));
            let mut b = DeclarationBlock::default();
            assert!(b.set_property(legacy, "var(--a)", ""));
            assert_eq!(b.property_value(legacy), "var(--a)");
            assert_eq!(b.property_value(new), "");
            assert!(!b.css_text().contains(legacy));
        }
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("page-break-inside", "avoid", ""));
        assert_eq!(b.property_value("break-inside"), "avoid");
        assert!(!b.set_property("page-break-inside", "always", ""));
        assert!(b.set_property("break-inside", "avoid-page", ""));
        assert_eq!(b.property_value("page-break-inside"), "");
    }

    #[test]
    fn flex_wrap_balance() {
        let mut b = DeclarationBlock::default();
        for (value, expected) in
            [("balance", "balance"), ("wrap balance", "balance"), ("balance wrap-reverse", "wrap-reverse balance"), ("wrap", "wrap"), ("nowrap", "nowrap")]
        {
            let mut b = DeclarationBlock::default();
            assert!(b.set_property("flex-wrap", value, ""), "{value}");
            assert_eq!(b.property_value("flex-wrap"), expected);
        }
        for bad in ["nowrap balance", "balance balance", "wrap wrap-reverse", "auto"] {
            assert!(!b.set_property("flex-wrap", bad, ""), "{bad}");
        }
        assert!(b.set_property("flex-flow", "wrap-reverse balance column", ""));
        assert_eq!(b.property_value("flex-direction"), "column");
        assert_eq!(b.property_value("flex-wrap"), "wrap-reverse balance");
        assert_eq!(b.property_value("flex-flow"), "column wrap-reverse balance");
        assert!(!b.set_property("flex-flow", "wrap column balance", ""));
        assert!(b.set_property("flex-line-count", "3", ""));
        assert!(!b.set_property("flex-line-count", "0", ""));
    }

    #[test]
    fn deeply_nested_relative_colours_are_rejected_not_overflowed() {
        let deep = format!("color: {}red{}", "rgb(from ".repeat(5000), " r g b)".repeat(5000));
        let b = DeclarationBlock::parse(&deep);
        assert_eq!(b.len(), 0);
        let mut b = DeclarationBlock::default();
        assert!(!b.set_property("color", &deep["color: ".len()..], ""));
        let fine = format!("{}red{}", "rgb(from ".repeat(4), " r g b)".repeat(4));
        assert!(b.set_property("color", &fine, ""));
        assert!(!crate::stylesheets::supports::parse_condition_text(&format!("({deep})"), &mut |_| false).unwrap_or(false));
    }

    #[test]
    fn scroll_and_view_timelines() {
        for (value, css) in [
            ("scroll()", "scroll()"),
            (" scroll() ", "scroll()"),
            ("scroll(block)", "scroll()"),
            ("scroll(inline)", "scroll(inline)"),
            ("scroll(nearest)", "scroll()"),
            ("scroll(self)", "scroll(self)"),
            ("scroll(inline nearest)", "scroll(inline)"),
            ("scroll(self block)", "scroll(self)"),
            ("scroll(y root)", "scroll(root y)"),
            ("view()", "view()"),
            ("view(block)", "view()"),
            ("view(y 1px 2px)", "view(y 1px 2px)"),
            ("view(y auto)", "view(y)"),
            ("view(y auto auto)", "view(y)"),
            ("view(y auto 1px)", "view(y auto 1px)"),
            ("view(1px 2px y)", "view(y 1px 2px)"),
            ("view(1px 1px)", "view(1px)"),
            ("view(1px auto)", "view(1px auto)"),
            ("view(auto calc(1% + 1px))", "view(auto calc(1% + 1px))"),
            ("--a, scroll(self), auto", "--a, scroll(self), auto"),
        ] {
            let mut b = DeclarationBlock::default();
            assert!(b.set_property("animation-timeline", value, ""), "{value}");
            assert_eq!(b.property_value("animation-timeline"), css, "{value}");
        }
        let mut b = DeclarationBlock::default();
        for bad in [
            "scroll(abc root)",
            "scroll(abc)",
            "scroll(y abc)",
            "scroll(\"string\")",
            "view(y 1px 2px 3px)",
            "view(1px y 3px)",
            "view(1px 2px 3px)",
            "view(abc)",
        ] {
            assert!(!b.set_property("animation-timeline", bad, ""), "{bad}");
        }
    }

    #[test]
    fn animation_ranges() {
        for (value, start, end, css) in [
            ("normal", "normal", "normal", "normal"),
            ("0% 100%", "0%", "100%", "0%"),
            ("100px normal", "100px", "normal", "100px"),
            ("entry 0% entry 100%", "entry", "entry", "entry"),
            ("entry 0% exit 100%", "entry", "exit", "entry exit"),
            ("normal cover 100%", "normal", "cover", "normal cover"),
            ("normal entry 10%", "normal", "entry 10%", "normal entry 10%"),
            ("contain 100% contain 0%", "contain 100%", "contain 0%", "contain 100% contain 0%"),
            ("exit calc(10% + 50px)", "exit calc(10% + 50px)", "exit", "exit calc(10% + 50px)"),
            ("entry 0%, exit", "entry, exit", "entry, exit", "entry, exit"),
            ("entry min(10%, 20px) exit max(1px, 2%)", "entry min(10%, 20px)", "exit max(1px, 2%)", "entry min(10%, 20px) exit max(1px, 2%)"),
            (
                "cover clamp(1px, 5%, 9px), contain 10% exit 90%",
                "cover clamp(1px, 5%, 9px), contain 10%",
                "cover, exit 90%",
                "cover clamp(1px, 5%, 9px), contain 10% exit 90%",
            ),
        ] {
            let mut b = DeclarationBlock::default();
            assert!(b.set_property("animation-range", value, ""), "{value}");
            assert_eq!(b.property_value("animation-range-start"), start, "{value}");
            assert_eq!(b.property_value("animation-range-end"), end, "{value}");
            assert_eq!(b.property_value("animation-range"), css, "{value}");
        }
        let mut b = DeclarationBlock::default();
        for bad in ["entry 50% 0s", "thing", "100% thing", "normal foo normal 100%", "normal normal 100%", "1s, 2px"] {
            assert!(!b.set_property("animation-range", bad, ""), "{bad}");
        }
        assert!(b.set_property("animation", "1s a", ""));
        assert_eq!(b.property_value("animation-range-start"), "normal");
        assert!(b.set_property("animation-range", "cover", ""));
        assert_eq!(b.property_value("animation"), "");
    }

    #[test]
    fn url_request_modifiers() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("background-image", "url(\"a.png\" referrer-policy(no-referrer) integrity(\"sha384-x\") cross-origin(anonymous))", ""));
        assert_eq!(b.property_value("background-image"), "url(\"a.png\" cross-origin(anonymous) integrity(\"sha384-x\") referrer-policy(no-referrer))");
        for bad in [
            "url(\"a.png\" cross-origin())",
            "url(\"a.png\" cross-origin(anonymous) cross-origin(use-credentials))",
            "url(\"a.png\" integrity(\"x\",))",
            "url(\"a.png\" referrer-policy(nope))",
            "url(cross-origin(anonymous) \"a.png\")",
        ] {
            assert!(!b.set_property("background-image", bad, ""), "{bad}");
        }
    }

    #[test]
    fn object_fit_and_hairline() {
        let mut b = DeclarationBlock::default();
        for (value, css) in [("contain scale-down", "scale-down"), ("scale-down cover", "cover scale-down"), ("scale-down", "scale-down"), ("fill", "fill")] {
            let mut b = DeclarationBlock::default();
            assert!(b.set_property("object-fit", value, ""), "{value}");
            assert_eq!(b.property_value("object-fit"), css);
        }
        for bad in ["fill scale-down", "contain cover", "scale-down scale-down"] {
            assert!(!b.set_property("object-fit", bad, ""), "{bad}");
        }
        assert!(b.set_property("border-width", "5px hairline", ""));
        assert_eq!(b.property_value("border-width"), "5px hairline");
        assert!(b.set_property("border", "hairline dotted green", ""));
        assert_eq!(b.property_value("border"), "hairline dotted green");
    }

    #[test]
    fn white_space_trim() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("white-space-trim", "discard-inner discard-after discard-before", ""));
        assert_eq!(b.property_value("white-space-trim"), "discard-before discard-after discard-inner");
        for bad in ["auto", "discard", "none discard-before", "discard-before discard-before"] {
            assert!(!b.set_property("white-space-trim", bad, ""), "{bad}");
        }
    }

    #[test]
    fn palette_mix() {
        let mut b = DeclarationBlock::default();
        for (value, css) in [
            ("palette-mix(in oklab, 30% light, dark)", "palette-mix(light 30%, dark 70%)"),
            ("palette-mix(in srgb, light 50%, dark 50%)", "palette-mix(in srgb, light, dark)"),
            ("palette-mix(in srgb, dark 50%, light, --foo)", "palette-mix(in srgb, dark 50%, light 25%, --foo 25%)"),
            ("palette-mix(in oklch longer hue, light 10%, dark)", "palette-mix(in oklch longer hue, light 10%, dark 90%)"),
        ] {
            assert!(b.set_property("font-palette", value, ""), "{value}");
            assert_eq!(b.property_value("font-palette"), css);
        }
        for bad in
            ["palette-mix(in oklab, dark -10%, light 40%)", "palette-mix(in oklch hue, dark 60%, light 40%)", "palette-mix(dark 60%, light 40%, in oklab)"]
        {
            assert!(!b.set_property("font-palette", bad, ""), "{bad}");
        }
    }

    #[test]
    fn mask_border_shorthand() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("mask-border", "url(m.png) 30 / 10px round luminance", ""));
        assert_eq!(b.property_value("mask-border-mode"), "luminance");
        assert_eq!(b.property_value("mask-border-outset"), "0");
        assert_eq!(b.property_value("mask-border"), "url(\"m.png\") 30 / 10px round luminance");
        assert!(b.set_property("mask-border-mode", "alpha", ""));
        assert_eq!(b.property_value("mask-border"), "url(\"m.png\") 30 / 10px round");
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("mask-border", "alpha", ""));
        assert_eq!(b.property_value("mask-border-slice"), "0");
        assert_eq!(b.property_value("mask-border-width"), "auto");
        assert!(!b.set_property("border-image", "url(a.png) luminance", ""));
    }

    #[test]
    fn border_resets_border_image() {
        let mut b = DeclarationBlock::default();
        assert!(b.set_property("border-image", "url(a.png) 10 / 2 round", ""));
        assert!(b.set_property("border", "1px solid red", ""));
        assert_eq!(b.property_value("border-image-source"), "none");
        assert_eq!(b.property_value("border-image-repeat"), "stretch");
        assert_eq!(b.property_value("border"), "1px solid red");
        assert_eq!(b.css_text(), "border: 1px solid red;");
        assert!(b.set_property("border-image-repeat", "round", ""));
        assert_eq!(b.property_value("border"), "");
        assert_eq!(b.property_value("border-top"), "1px solid red");
        assert!(!b.css_text().starts_with("border: "));
        assert_eq!(b.remove_property("border"), "");
        assert_eq!(b.css_text(), "");
    }

    #[test]
    fn plain_values_need_no_scan() {
        let pieces = [
            "1px",
            " ",
            "\t",
            "red",
            "a",
            "-",
            "+",
            "*",
            "/",
            ",",
            ":",
            "#a0",
            "@x",
            "%",
            ".5",
            "1e3",
            "\\",
            "\\(",
            "\\!",
            "/*",
            "*/",
            "/* ( */",
            "<!--",
            "-->",
            "u+1?",
            "var(",
            "env(",
            "attr(",
            "random(",
            "url(",
            "url(x)",
            "calc(",
            ")",
            "(",
            "[",
            "]",
            "{",
            "}",
            ";",
            "!",
            "!important",
            "\"",
            "'",
            "\"a\"",
            "'b'",
            "--x",
            "inherit",
            "if(",
            "ident(",
            "random-item(",
            "\n",
            "\r",
            "\x0c",
            "\0",
            "é",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut plain = 0;
        for _ in 0..200_000 {
            let mut text = String::new();
            for _ in 0..(1 + next() % 8) {
                text.push_str(pieces[(next() % pieces.len() as u64) as usize]);
            }
            let names = ["var", "random", "sibling-index"];
            assert_eq!(crate::text::contains_function(&text, &names), crate::text::contains_function_tokens(&text, &names), "{text:?}");
            for delim in ['!', '&', '*', '/'] {
                if !text.contains(delim) {
                    assert!(!crate::text::contains_delim_tokens(&text, delim), "{text:?} {delim}");
                }
            }
            if !text.contains('!') {
                assert_eq!(split_important_tokens(&text), (text.as_str(), false), "{text:?}");
            }
            if !plain_value(&text) {
                continue;
            }
            plain += 1;
            let mut input = Parser::new(&text);
            input.set_nested_block_limit(limits::PARSE_NESTING);
            let mut found = Scan::default();
            let scanned = custom::scan_property_value(&mut input, &mut found);
            assert!(scanned.is_ok() && !found.references && !found.random, "{text:?}");
            assert_eq!(split_important_tokens(&text), (text.as_str(), false), "{text:?}");
            assert!(!crate::text::contains_function_tokens(&text, &["var", "random", "sibling-index"]), "{text:?}");
            assert!(!crate::text::contains_delim_tokens(&text, '!'), "{text:?}");
        }
        assert!(plain > 20_000);
        for text in ["SIBLING-INDEX()", "a(sibling-count(", "x(sibl\\69ng-index()", "[ sibling-index() ]"] {
            assert_eq!(
                crate::text::contains_function(text, crate::text::TREE_COUNTING),
                crate::text::contains_function_tokens(text, crate::text::TREE_COUNTING),
                "{text}"
            );
        }
        for deep in ["[".repeat(300), "{".repeat(300), "(".repeat(300)] {
            let names = ["var"];
            assert_eq!(crate::text::contains_function(&deep, &names), crate::text::contains_function_tokens(&deep, &names));
            assert_eq!(crate::text::contains_delim(&deep, '!'), crate::text::contains_delim_tokens(&deep, '!'));
        }
    }
}
