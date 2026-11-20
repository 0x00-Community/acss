// Properties checked by the fuzz targets (fuzz/fuzz_targets) and by tests/fuzz_smoke.rs on stable.
#![allow(dead_code)]

mod custom_map;
mod incremental;
mod substitution;
pub use custom_map::custom_map;
pub use incremental::incremental;
pub use substitution::substitution;

use acss::properties::{DeclarationBlock, LonghandId};
use acss::{ElementFacts, Engine, HTML_NAMESPACE, Host, NodeId, Origin, State};

type Spec = (&'static str, Option<usize>, Vec<(&'static str, String)>);

pub struct Tree {
    nodes: Vec<Spec>,
}

fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

impl Tree {
    pub fn new(extra: &str) -> Tree {
        let mut nodes = vec![
            ("html", None, vec![]),
            ("body", Some(0), vec![("class", "page".to_owned())]),
            ("div", Some(1), vec![("id", "x".to_owned()), ("class", format!("a b {extra}"))]),
            ("span", Some(2), vec![("class", "b".to_owned()), ("lang", "en".to_owned())]),
            ("p", Some(1), vec![("style", extra.to_owned())]),
        ];
        for i in 0..6 {
            nodes.push(("li", Some(4), vec![("class", format!("i{i}"))]));
        }
        Tree { nodes }
    }

    pub fn engine(&self) -> Engine {
        let mut e = Engine::new();
        for (i, (local, _, attrs)) in self.nodes.iter().enumerate() {
            assert!(e.create(id(i), HTML_NAMESPACE, local).is_ok());
            for (name, value) in attrs {
                assert!(e.attribute_changed(id(i), "", name, None, Some(value)).is_ok());
                match *name {
                    "id" => assert!(e.set_id(id(i), Some(value)).is_ok()),
                    "class" => assert!(e.set_classes(id(i), Some(value)).is_ok()),
                    _ => {}
                }
            }
        }
        for (i, (_, parent, _)) in self.nodes.iter().enumerate() {
            let linked = match parent {
                Some(p) => e.insert(id(i), id(*p), None),
                None => e.set_document_element(Some(id(i))),
            };
            assert!(linked.is_ok());
        }
        e
    }

    pub fn ids(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).map(id).collect()
    }
}

impl Host for Tree {
    fn document_element(&self) -> Option<NodeId> {
        Some(id(0))
    }
    fn elements(&self) -> Vec<NodeId> {
        self.ids()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let (local, _, attrs) = self.nodes.get((node.as_u64() & 0xffff_ffff) as usize)?;
        let get = |n: &str| attrs.iter().find(|(k, _)| *k == n).map(|(_, v)| v.as_str());
        Some(ElementFacts {
            namespace: HTML_NAMESPACE,
            local,
            id: get("id"),
            class: get("class"),
            attributes: attrs.iter().map(|(k, _)| ("", *k)).collect(),
            state: State::empty(),
            text_children: 0,
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        let me = (node.as_u64() & 0xffff_ffff) as usize;
        (0..self.nodes.len()).filter(|i| self.nodes.get(*i).is_some_and(|n| n.1 == Some(me))).map(id).collect()
    }
    fn attr(&self, node: NodeId, _namespace: Option<&str>, local: &str) -> Option<&str> {
        let (_, _, attrs) = self.nodes.get((node.as_u64() & 0xffff_ffff) as usize)?;
        attrs.iter().find(|(k, _)| *k == local).map(|(_, v)| v.as_str())
    }
}

fn numeric(id: LonghandId) -> bool {
    !matches!(
        id,
        LonghandId::FontFamily
            | LonghandId::TextOverflow
            | LonghandId::ListStyleType
            | LonghandId::GridRowStart
            | LonghandId::GridRowEnd
            | LonghandId::GridColumnStart
            | LonghandId::GridColumnEnd
            | LonghandId::GridTemplateColumns
            | LonghandId::GridTemplateRows
            | LonghandId::GridTemplateAreas
            | LonghandId::AnimationName
            | LonghandId::AnimationTimeline
            | LonghandId::TransitionProperty
            | LonghandId::Content
            | LonghandId::CounterReset
            | LonghandId::CounterIncrement
            | LonghandId::CounterSet
            | LonghandId::WillChange
            | LonghandId::ContainerName
            | LonghandId::ViewTransitionName
            | LonghandId::ViewTransitionClass
            | LonghandId::FontVariantAlternates
            | LonghandId::FontPalette
    )
}

fn leaked_float(ident: &str) -> bool {
    let ident = ident.strip_prefix('-').unwrap_or(ident);
    ident.starts_with("NaN") || (ident.starts_with("inf") && !ident.starts_with("infinity"))
}

fn non_finite(input: &mut cssparser::Parser) -> bool {
    use cssparser::Token;
    while let Ok(token) = input.next_including_whitespace() {
        let token = token.clone();
        match token {
            Token::Number { value, .. } | Token::Percentage { unit_value: value, .. } if !value.is_finite() => return true,
            Token::Dimension { value, ref unit, .. } if !value.is_finite() || leaked_float(unit) => return true,
            Token::Ident(ref ident) if leaked_float(ident) => return true,
            Token::Function(ref name) if name.eq_ignore_ascii_case("url") => {}
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock
                if input.parse_nested_block(|i| Ok::<bool, cssparser::ParseError<()>>(non_finite(i))) == Ok(true) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn assert_finite_styles(engine: &mut Engine, tree: &Tree) {
    for node in tree.ids() {
        for long in LonghandId::ALL {
            let Some(v) = engine.computed_value(tree, node, long.name()) else { continue };
            if numeric(long) {
                let mut parser = cssparser::Parser::new(&v);
                assert!(!non_finite(&mut parser), "{}: {v:?}", long.name());
            }
        }
    }
}

pub fn stylesheet(data: &[u8]) {
    let css = String::from_utf8_lossy(data);
    let tree = Tree::new("");
    let mut engine = tree.engine();
    if let Some(sheet) = engine.add_sheet(&css, Origin::Author, "", None) {
        let _ = engine.sheet_stats(sheet);
        let _ = engine.sheet_imports(sheet);
    }
    engine.restyle(&tree);
    assert_finite_styles(&mut engine, &tree);
}

pub fn declaration(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let Some((name, value)) = text.split_once(':') else { return };
    let name = name.trim();
    let mut block = DeclarationBlock::default();
    if block.set_property(name, value, "") {
        let read = block.property_value(name);
        assert!(read.len() <= 64 + 24 * value.len(), "{name}: {} bytes of value serialize to {} bytes", value.len(), read.len());
        if !read.is_empty() {
            let mut again = DeclarationBlock::default();
            assert!(again.set_property(name, &read, "") || read.is_empty(), "{name}: {read:?} does not parse back");
            assert_eq!(again.property_value(name), read, "{name}: {value:?} -> {read:?} does not round-trip");
        }
        let css = block.css_text();
        let reparsed = DeclarationBlock::parse(&css);
        assert_eq!(reparsed.css_text(), css, "cssText {css:?} does not round-trip");
        let tree = Tree::new(&css);
        let mut engine = tree.engine();
        for node in tree.ids() {
            let _ = engine.set_inline_style(node, Some(&css));
        }
        engine.restyle(&tree);
        assert_finite_styles(&mut engine, &tree);
    }
}

pub fn selector(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let lower = text.to_ascii_lowercase();
    if lower.contains("scope") || text.contains('&') || text.contains('\\') {
        return;
    }
    let tree = Tree::new("");
    let mut engine = tree.engine();
    let Ok(serialized) = engine.selector_text(&text) else { return };
    assert_eq!(engine.selector_text(&serialized).as_deref(), Ok(serialized.as_str()), "{text:?} -> {serialized:?} does not round-trip");
    let roots: Vec<NodeId> = tree.ids().into_iter().take(1).collect();
    let Ok(all) = engine.query_all(&tree, &roots, None, &text) else { return };
    for node in tree.ids() {
        let matched = engine.matches(&tree, node, &text).unwrap_or(false);
        assert_eq!(matched, all.contains(&node), "{text:?}: matches() and querySelectorAll disagree");
    }
}
