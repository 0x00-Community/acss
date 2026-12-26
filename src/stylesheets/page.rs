use cssparser::{Parser, match_ignore_ascii_case};

use super::{Descriptor, Descriptors, supports};
use crate::properties::block::DeclarationBlock;
use crate::properties::{Declaration, LonghandSet, ParseMode, PropertyId};
use crate::values::length::Range;
use crate::values::{LengthPercentage, PResult, ToCss, invalid};

const SIZES: [&str; 10] = ["a5", "a4", "a3", "b5", "b4", "jis-b5", "jis-b4", "letter", "legal", "ledger"];

const PROPERTY_PREFIXES: [&str; 4] = ["margin", "padding", "border", "background"];

fn keyword(input: &mut Parser, among: &[&'static str]) -> PResult<&'static str> {
    let ident = input.expect_ident()?;
    among.iter().find(|k| ident.eq_ignore_ascii_case(k)).copied().map_or_else(invalid, Ok)
}

fn length(input: &mut Parser) -> PResult<String> {
    Ok(LengthPercentage::parse_with(input, Range::NonNegative, false)?.css())
}

fn size(input: &mut Parser) -> PResult<String> {
    if let Ok(width) = input.try_parse(length) {
        let height = input.try_parse(length).ok().filter(|height| *height != width);
        return Ok(height.map_or_else(|| width.clone(), |height| format!("{width} {height}")));
    }
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok("auto".into());
    }
    let turned = |i: &mut Parser| keyword(i, &["portrait", "landscape"]);
    let mut turn = input.try_parse(turned).ok();
    let named = input.try_parse(|i| keyword(i, &SIZES)).ok();
    if turn.is_none() {
        turn = input.try_parse(turned).ok();
    }
    match (named, turn) {
        (Some(named), Some("landscape")) => Ok(format!("{named} landscape")),
        (Some(only), _) | (None, Some(only)) => Ok(only.into()),
        (None, None) => invalid(),
    }
}

fn marks(input: &mut Parser) -> PResult<String> {
    let first = keyword(input, &["none", "crop", "cross"])?;
    if first != "none" && input.try_parse(|i| keyword(i, &["crop", "cross"])).is_ok_and(|second| second != first) {
        return Ok("crop cross".into());
    }
    Ok(first.into())
}

fn own(name: &str, value: &str) -> Option<PResult<String>> {
    let mut input = Parser::new(value);
    input.set_nested_block_limit(crate::limits::PARSE_NESTING);
    Some(match_ignore_ascii_case! { name,
        "size" => input.parse_entirely(size),
        "page-orientation" => input.parse_entirely(|i| keyword(i, &["upright", "rotate-left", "rotate-right"]).map(String::from)),
        "marks" => input.parse_entirely(marks),
        "bleed" => input.parse_entirely(|i| i.try_parse(|i| i.expect_ident_matching("auto").map(|()| String::from("auto"))).or_else(|_| length(i))),
        _ => return None,
    })
}

fn is_property(name: &str) -> bool {
    name == "color" || PROPERTY_PREFIXES.iter().any(|p| name.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with('-')))
}

fn descriptors(name: &str, value: &str, important: bool) -> Vec<Descriptor> {
    if crate::text::contains_function(value, crate::text::TREE_COUNTING) {
        return Vec::new();
    }
    let one = |name: &str, value: &str| Descriptor { name: name.into(), value: value.into(), important };
    if let Some(parsed) = own(name, value) {
        return parsed.map(|value| one(name, &value)).into_iter().collect();
    }
    if !is_property(name) || !supports::declaration_supported(name, value, ParseMode::Author) {
        return Vec::new();
    }
    let mut block = DeclarationBlock::default();
    block.set_property(name, value, "");
    if block.entries().iter().any(|e| matches!(&e.decl, Declaration::Unparsed(_, u) if u.shorthand.is_some())) {
        return vec![one(name, value)];
    }
    let longhands = (0..block.len()).filter_map(|i| block.item(i)).map(|name| one(&name, &block.property_value(&name)));
    longhands.collect()
}

fn block_of<'a>(descriptors: impl Iterator<Item = &'a Descriptor>) -> DeclarationBlock {
    let mut block = DeclarationBlock::default();
    for d in descriptors {
        block.set_property(&d.name, &d.value, if d.important { "important" } else { "" });
    }
    block
}

pub(crate) fn value(all: &Descriptors, name: &str) -> (String, bool) {
    if !is_property(name) {
        return all.get(name).map(|d| (d.value.to_string(), d.important)).unwrap_or_default();
    }
    let block = block_of(all.0.iter().filter(|d| is_property(&d.name)));
    (block.property_value(name), block.property_priority(name) == "important")
}

fn longhands(name: &str) -> LonghandSet {
    let mut set = LonghandSet::default();
    match PropertyId::parse(name) {
        Some(PropertyId::Shorthand(s)) => s.longhands().iter().for_each(|l| set.insert(*l)),
        Some(PropertyId::Longhand(l)) => set.insert(l),
        _ => {}
    }
    set
}

fn drop_covered(all: &mut Descriptors, name: &str, keep: &[Descriptor]) -> bool {
    let before = all.0.len();
    let covering = longhands(name);
    all.0.retain(|d| {
        let own = longhands(&d.name);
        let covered = d.name.eq_ignore_ascii_case(name) || (!own.is_empty() && covering.contains_all(&own));
        !covered || keep.iter().any(|k| k.name == d.name)
    });
    all.0.len() != before
}

pub(crate) fn remove(all: &mut Descriptors, name: &str) -> bool {
    drop_covered(all, name, &[])
}

pub(crate) fn push(all: &mut Descriptors, name: &str, value: &str, important: bool) -> bool {
    let parsed = descriptors(name, value, important);
    if parsed.is_empty() {
        return false;
    }
    drop_covered(all, name, &[]);
    all.0.extend(parsed);
    true
}

pub(crate) fn set(all: &mut Descriptors, name: &str, value: &str, important: bool) -> bool {
    let parsed = descriptors(name, value, important);
    if parsed.is_empty() {
        return false;
    }
    let dropped = drop_covered(all, name, &parsed);
    parsed.into_iter().fold(dropped, |changed, d| all.set(d) || changed)
}

pub(crate) fn css_text(all: &Descriptors) -> String {
    let parts = all.0.chunk_by(|a, b| is_property(&a.name) && is_property(&b.name)).map(|run| match run {
        [only] => Descriptors(vec![only.clone()]).css_text(),
        run => block_of(run.iter()).css_text(),
    });
    parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}
