use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use cssparser::{AtRuleParser, CowRcStr, Parser, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, Token};

use crate::limits;
use crate::properties::block::{BlockBuilder, parse_declaration};
use crate::properties::{Animation, CssWide, Declaration, DeclarationBlock, LonghandId, ParseMode, PropertyId};
use crate::selectors::Namespaces;
use crate::style::Animates;
use crate::values::animation::{Composition, Easing, RANGE_NAMES};
use crate::values::calc::{Accept, Unit, is_math_function, parse_math_function};
use crate::values::{PResult, invalid};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct KeyframeOffset {
    pub range: Option<&'static str>,
    pub at: f64,
}

impl KeyframeOffset {
    pub(crate) fn new(range: Option<&str>, at: f64) -> Option<KeyframeOffset> {
        let known = |name: &str| RANGE_NAMES.iter().copied().find(|known| *known == name);
        let range = match range {
            Some(name) => Some(known(name)?),
            None => None,
        };
        at.is_finite().then_some(KeyframeOffset { range, at })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct KeyframeBlock {
    pub offsets: Box<[KeyframeOffset]>,
    pub block: Arc<DeclarationBlock>,
    pub timing: Option<Easing>,
    pub composition: Option<Composition>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    pub offset: f64,
    pub range: Option<&'static str>,
    pub timing: Option<Easing>,
    pub composition: Option<Composition>,
    pub block: Arc<DeclarationBlock>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct KeyframesRule {
    pub name: Box<str>,
    pub blocks: Vec<KeyframeBlock>,
    frames: Vec<Frame>,
    ranged: bool,
    pub(crate) animates: Animates,
}

impl KeyframesRule {
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub(crate) fn ranged(&self) -> bool {
        self.ranged
    }

    pub(crate) fn placed(&self, place: impl Fn(&'static str, f64) -> Option<f64>) -> KeyframesRule {
        let frames = self.frames.iter().filter_map(|frame| {
            let offset = match frame.range {
                Some(range) => place(range, frame.offset)?,
                None => frame.offset,
            };
            Some(Frame { offset, range: None, ..frame.clone() })
        });
        KeyframesRule::sorted(self.name.clone(), Vec::new(), frames.collect())
    }

    pub(crate) fn new(name: Box<str>, blocks: Vec<KeyframeBlock>) -> KeyframesRule {
        let mut frames: Vec<Option<Frame>> = Vec::new();
        let mut at: HashMap<(Option<&str>, u64), Vec<usize>> = HashMap::new();
        for b in &blocks {
            for KeyframeOffset { range, at: offset } in b.offsets.iter().copied() {
                let same = at.entry((range, offset.to_bits())).or_default();
                let alike = |i: &usize| frames.get(*i).and_then(Option::as_ref).is_some_and(|f| f.timing == b.timing && f.composition == b.composition);
                match same.iter().position(alike) {
                    Some(place) if range.is_none() => {
                        if let Some(Some(frame)) = same.get(place).and_then(|i| frames.get_mut(*i)) {
                            frame.block = joined(&frame.block, &b.block);
                        }
                    }
                    place => {
                        let earlier = place.map(|place| same.swap_remove(place)).and_then(|i| frames.get_mut(i)).and_then(Option::take);
                        let block = earlier.map_or_else(|| b.block.clone(), |frame| joined(&frame.block, &b.block));
                        same.push(frames.len());
                        frames.push(Some(Frame { offset, range, timing: b.timing.clone(), composition: b.composition, block }));
                    }
                }
            }
        }
        KeyframesRule::sorted(name, blocks, frames.into_iter().flatten().collect())
    }

    pub(crate) fn apart(blocks: Vec<KeyframeBlock>) -> KeyframesRule {
        let frames = blocks.iter().flat_map(|b| {
            b.offsets.iter().map(|offset| Frame {
                offset: offset.at,
                range: offset.range,
                timing: b.timing.clone(),
                composition: b.composition,
                block: b.block.clone(),
            })
        });
        let frames = frames.collect();
        KeyframesRule::sorted(Box::from(""), blocks, frames)
    }

    fn sorted(name: Box<str>, blocks: Vec<KeyframeBlock>, mut frames: Vec<Frame>) -> KeyframesRule {
        frames.sort_by(|a, b| a.range.is_some().cmp(&b.range.is_some()).then(if a.range.is_some() { Ordering::Equal } else { a.offset.total_cmp(&b.offset) }));
        let ranged = frames.last().is_some_and(|f| f.range.is_some());
        let mut animates = Animates::default();
        frames.iter().flat_map(|f| f.block.longhands().iter()).for_each(|id| animates.note(id));
        KeyframesRule { name, blocks, frames, ranged, animates }
    }
}

fn joined(earlier: &DeclarationBlock, later: &DeclarationBlock) -> Arc<DeclarationBlock> {
    let mut joined = BlockBuilder::from(earlier.clone());
    for entry in later.entries() {
        joined.push_parsed(entry.decl.clone(), false);
    }
    Arc::new(joined.finish())
}

pub(super) fn parse_name(input: &mut Parser) -> PResult<Box<str>> {
    let name = match input.next()?.clone() {
        Token::Ident(ident) if !ident.eq_ignore_ascii_case("none") && !ident.eq_ignore_ascii_case("default") && CssWide::from_ident(&ident).is_none() => {
            Box::from(ident.as_ref())
        }
        Token::QuotedString(text) if !text.is_empty() => Box::from(text.as_ref()),
        _ => return invalid(),
    };
    input.expect_exhausted()?;
    Ok(name)
}

fn offset(input: &mut Parser) -> PResult<KeyframeOffset> {
    let range = input
        .try_parse(|i| i.expect_ident().map_err(drop).and_then(|word| RANGE_NAMES.iter().copied().find(|name| word.eq_ignore_ascii_case(name)).ok_or(())))
        .ok();
    let start = input.position();
    let percent = match input.next()?.clone() {
        Token::Ident(word) if range.is_none() && word.eq_ignore_ascii_case("from") => 0.0,
        Token::Ident(word) if range.is_none() && word.eq_ignore_ascii_case("to") => 100.0,
        Token::Percentage { unit_value, .. } => {
            let written = input.slice_from(start).trim().strip_suffix('%').and_then(|n| n.parse::<f64>().ok());
            written.unwrap_or(f64::from(unit_value) * 100.0)
        }
        Token::Function(name) if is_math_function(&name) => {
            let calc = parse_math_function(input, &name, Accept::Percentage)?;
            if calc.has_random() {
                return invalid();
            }
            match calc.numeric() {
                Some(leaf) if leaf.unit == Unit::Percent => f64::from(leaf.value),
                _ => return invalid(),
            }
        }
        _ => return invalid(),
    };
    let percent = if percent.is_nan() { 0.0 } else { percent.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) };
    if range.is_some() || (0.0..=100.0).contains(&percent) { Ok(KeyframeOffset { range, at: percent / 100.0 }) } else { invalid() }
}

fn offsets(input: &mut Parser) -> PResult<Box<[KeyframeOffset]>> {
    let mut count = 0usize;
    let list = input.parse_comma_separated(|i| {
        count = count.saturating_add(1);
        if count > limits::KEYFRAME_SELECTORS {
            return invalid();
        }
        offset(i)
    })?;
    Ok(list.into_boxed_slice())
}

struct Declarations {
    block: BlockBuilder,
    timing: Option<Easing>,
    composition: Option<Composition>,
    mode: ParseMode,
}

impl<'i> cssparser::DeclarationParser<'i> for Declarations {
    type Declaration = ();
    type Error = ();

    fn parse_value(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>, _start: &ParserState) -> PResult<()> {
        let id = PropertyId::parse(&name);
        let (decls, important) = parse_declaration(&name, input, self.mode)?;
        if important {
            return invalid();
        }
        match id {
            Some(PropertyId::Longhand(LonghandId::AnimationTimingFunction)) => {
                for decl in decls {
                    self.timing = match decl {
                        Declaration::AnimationTimingFunction(list) => list.0.first().cloned(),
                        Declaration::Wide(_, CssWide::Initial | CssWide::Unset) => Some(Easing::Ease),
                        _ => None,
                    };
                }
            }
            Some(PropertyId::Longhand(LonghandId::AnimationComposition)) => {
                for decl in decls {
                    self.composition = match decl {
                        Declaration::AnimationComposition(list) => list.0.first().cloned(),
                        Declaration::Wide(_, CssWide::Initial | CssWide::Unset) => Some(Composition::Replace),
                        _ => None,
                    };
                }
            }
            _ => {
                for decl in decls {
                    if decl.longhand().is_none_or(|l| l.animation() != Animation::None) {
                        self.block.push_parsed(decl, false);
                    }
                }
            }
        }
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

struct Blocks<'a> {
    mode: ParseMode,
    namespaces: &'a Arc<Namespaces>,
    frames: usize,
    out: Vec<KeyframeBlock>,
}

impl<'i> QualifiedRuleParser<'i> for Blocks<'_> {
    type Prelude = Box<[KeyframeOffset]>;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> PResult<Box<[KeyframeOffset]>> {
        offsets(input)
    }

    fn parse_block(&mut self, offsets: Box<[KeyframeOffset]>, _start: &ParserState, input: &mut Parser<'i>) -> PResult<()> {
        let mut declarations = Declarations { block: BlockBuilder::default(), timing: None, composition: None, mode: self.mode };
        RuleBodyParser::new(input, &mut declarations).for_each(drop);
        let frames = self.frames.saturating_add(offsets.len());
        if frames > limits::KEYFRAMES {
            return Ok(());
        }
        self.frames = frames;
        let block = if self.namespaces.prefixes.is_empty() {
            declarations.block.finish()
        } else {
            let mut with = BlockBuilder::default();
            for decl in super::with_namespaces(declarations.block.finish().entries().iter().map(|e| e.decl.clone()).collect(), self.namespaces) {
                with.push_parsed(decl, false);
            }
            with.finish()
        };
        self.out.push(KeyframeBlock { offsets, block: Arc::new(block), timing: declarations.timing, composition: declarations.composition });
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for Blocks<'_> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl<'i> cssparser::DeclarationParser<'i> for Blocks<'_> {
    type Declaration = ();
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (), ()> for Blocks<'_> {
    fn parse_declarations(&self) -> bool {
        false
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

pub(crate) fn parse_keyframe(text: &str, mode: ParseMode, namespaces: &Arc<Namespaces>) -> Option<KeyframeBlock> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut blocks = Blocks { mode, namespaces, frames: 0, out: Vec::new() };
    cssparser::parse_one_rule(&mut parser, &mut blocks).ok()?;
    let mut out = blocks.out;
    if out.len() == 1 { out.pop() } else { None }
}

pub(crate) fn parse_keyframe_declarations(
    text: &str,
    mode: ParseMode,
    namespaces: &Arc<Namespaces>,
) -> (DeclarationBlock, Option<Easing>, Option<Composition>) {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut declarations = Declarations { block: BlockBuilder::default(), timing: None, composition: None, mode };
    RuleBodyParser::new(&mut parser, &mut declarations).for_each(drop);
    let block = if namespaces.prefixes.is_empty() {
        declarations.block.finish()
    } else {
        let mut with = BlockBuilder::default();
        for decl in super::with_namespaces(declarations.block.finish().entries().iter().map(|e| e.decl.clone()).collect(), namespaces) {
            with.push_parsed(decl, false);
        }
        with.finish()
    };
    (block, declarations.timing, declarations.composition)
}

pub(crate) fn parse_key_text(text: &str) -> Option<Box<[KeyframeOffset]>> {
    let mut parser = Parser::new(text);
    parser.parse_entirely(offsets).ok()
}

pub(super) fn parse_body(name: Box<str>, input: &mut Parser, mode: ParseMode, namespaces: &Arc<Namespaces>) -> (KeyframesRule, usize) {
    let mut blocks = Blocks { mode, namespaces, frames: 0, out: Vec::new() };
    let mut invalid_blocks = 0;
    for item in RuleBodyParser::new(input, &mut blocks) {
        if item.is_err() {
            invalid_blocks += 1;
        }
    }
    (KeyframesRule::new(name, blocks.out), invalid_blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (KeyframesRule, usize) {
        let mut parser = Parser::new(text);
        parse_body(Box::from("k"), &mut parser, ParseMode::Author, &Arc::new(Namespaces::default()))
    }

    fn props(block: &DeclarationBlock) -> Vec<&'static str> {
        block.entries().iter().filter_map(|e| e.decl.longhand()).map(LonghandId::name).collect()
    }

    #[test]
    fn selectors_and_bad_blocks() {
        let (rule, bad) = parse(
            "from, 50% { opacity: 0 } to { opacity: 1 } 120% { opacity: .5 } -1% { color: red } nowhere 10% { color: red } calc(25%) { color: blue } 75% { }",
        );
        assert_eq!(bad, 3);
        let offsets: Vec<Vec<f64>> = rule.blocks.iter().map(|b| b.offsets.iter().map(|o| o.at).collect()).collect();
        assert_eq!(offsets, [vec![0.0, 0.5], vec![1.0], vec![0.25], vec![0.75]]);
        let frames: Vec<f64> = rule.frames().iter().map(|f| f.offset).collect();
        assert_eq!(frames, [0.0, 0.25, 0.5, 0.75, 1.0]);
    }

    #[test]
    fn keyframes_drop_important_and_non_animatable_declarations() {
        let (rule, _) = parse(
            "from { margin-top: 10px; color: red !important; animation-timing-function: steps(2), ease; animation-composition: add; \
             animation-name: none; animation-duration: 1s; animation: bar 1s infinite; display: none; --x: 1 }",
        );
        let block = rule.blocks.first().map(|b| (props(&b.block), b.timing.clone(), b.composition));
        let (longhands, timing, composition) = block.unwrap_or_default();
        assert_eq!(longhands, ["margin-top", "display"]);
        assert!(matches!(timing, Some(Easing::Steps(..))));
        assert_eq!(composition, Some(Composition::Add));
        assert_eq!(rule.blocks.first().map(|b| b.block.len()), Some(3));
    }

    #[test]
    fn same_offsets_merge_unless_timing_differs() {
        let (rule, _) =
            parse("0% { opacity: 0; color: red } from { opacity: .5 } to { opacity: 1 } 0% { animation-timing-function: linear; margin-left: 1px }");
        let frames = rule.frames();
        assert_eq!(frames.len(), 3);
        let first = frames.first().map(|f| (f.offset, props(&f.block), f.timing.clone()));
        assert_eq!(first, Some((0.0, vec!["color", "opacity"], None)));
        assert_eq!(frames[0].block.property_value("opacity"), "0.5");
        let second = frames.get(1).map(|f| (f.offset, props(&f.block), f.timing.clone()));
        assert_eq!(second, Some((0.0, vec!["margin-left"], Some(Easing::Linear))));
        assert_eq!(frames.get(2).map(|f| f.offset), Some(1.0));
    }

    #[test]
    fn a_merged_frame_stands_where_it_was_and_one_of_a_range_where_it_came_last() {
        let order = |css: &str| parse(css).0.frames().iter().map(|f| props(&f.block)).collect::<Vec<_>>();
        assert_eq!(order("0% { color: red } 0% { left: 1px; animation-timing-function: linear } 0% { opacity: 0 }"), [vec!["color", "opacity"], vec!["left"]]);
        assert_eq!(order("entry 0% { color: red } contain 0% { left: 1px } entry 0% { opacity: 0 }"), [vec!["left"], vec!["color", "opacity"]]);
    }

    #[test]
    fn keyframe_counts_are_capped() {
        let many = vec!["1%"; limits::KEYFRAME_SELECTORS + 1].join(", ");
        let (rule, bad) = parse(&format!("{many} {{ opacity: 0 }} to {{ opacity: 1 }}"));
        assert_eq!((rule.blocks.len(), bad), (1, 1));
        let blocks = (0..=limits::KEYFRAMES).map(|_| "50% { opacity: 0 }").collect::<Vec<_>>().join(" ");
        let (rule, _) = parse(&blocks);
        assert_eq!(rule.blocks.len(), limits::KEYFRAMES);
        assert_eq!(rule.frames().len(), 1);
    }

    #[test]
    fn names() {
        let name = |text: &str| parse_name(&mut Parser::new(text)).ok();
        assert_eq!(name("spin").as_deref(), Some("spin"));
        assert_eq!(name("\"none\"").as_deref(), Some("none"));
        assert_eq!(name("auto").as_deref(), Some("auto"));
        for bad in ["none", "NONE", "default", "initial", "revert-layer", "\"\"", "12", "one two", "a, b"] {
            assert_eq!(name(bad), None, "{bad}");
        }
    }
}
