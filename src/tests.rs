use std::collections::HashMap;

use crate::{ElementFacts, Engine, Error, Field, HTML_NAMESPACE, Host, NodeId, State};

pub(crate) fn invariant_broken(what: &str) {
    panic!("acss invariant broken: {what}");
}

const SVG: &str = "http://www.w3.org/2000/svg";

#[derive(Clone)]
struct Node {
    element: bool,
    namespace: String,
    local: String,
    attributes: Vec<(String, String, String)>,
    state: State,
    text: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

#[derive(Default)]
struct Dom {
    nodes: HashMap<u64, Node>,
    generations: HashMap<u32, u32>,
    free: Vec<u32>,
    next_slot: u32,
    document: Option<NodeId>,
}

impl Dom {
    fn alloc(&mut self, node: Node) -> NodeId {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.next_slot += 1;
            self.next_slot - 1
        });
        let generation = self.generations.entry(slot).or_insert(0);
        *generation += 1;
        let id = NodeId::from_u64(u64::from(*generation) << 32 | u64::from(slot));
        self.nodes.insert(id.as_u64(), node);
        id
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[&id.as_u64()]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        self.nodes.get_mut(&id.as_u64()).unwrap()
    }

    fn is_element(&self, id: NodeId) -> bool {
        self.nodes.get(&id.as_u64()).is_some_and(|n| n.element)
    }

    fn next_element_sibling_from(&self, parent: NodeId, index: usize) -> Option<NodeId> {
        self.node(parent).children[index..].iter().copied().find(|c| self.is_element(*c))
    }

    fn attr<'a>(&'a self, id: NodeId, name: &str) -> Option<&'a str> {
        self.node(id).attributes.iter().find(|(ns, local, _)| ns.is_empty() && local == name).map(|(_, _, v)| v.as_str())
    }

    fn text_children(&self, id: NodeId) -> u32 {
        self.node(id).children.iter().filter(|c| !self.node(**c).element && !self.node(**c).text.is_empty()).count() as u32
    }
}

impl Host for Dom {
    fn document_element(&self) -> Option<NodeId> {
        self.document
    }

    fn elements(&self) -> Vec<NodeId> {
        let mut ids: Vec<NodeId> = self.nodes.iter().filter(|(_, n)| n.element).map(|(id, _)| NodeId::from_u64(*id)).collect();
        ids.sort_by_key(|n| n.as_u64());
        ids
    }

    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let n = self.nodes.get(&node.as_u64()).filter(|n| n.element)?;
        Some(ElementFacts {
            namespace: &n.namespace,
            local: &n.local,
            id: self.attr(node, "id"),
            class: self.attr(node, "class"),
            attributes: n.attributes.iter().map(|(ns, local, _)| (ns.as_str(), local.as_str())).collect(),
            state: n.state,
            text_children: self.text_children(node),
        })
    }

    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str> {
        let n = self.nodes.get(&node.as_u64())?;
        n.attributes.iter().find(|(ns, l, _)| l == local && namespace.is_none_or(|want| want == ns)).map(|(_, _, v)| v.as_str())
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes.get(&node.as_u64()).map(|n| n.children.iter().copied().filter(|c| self.is_element(*c)).collect()).unwrap_or_default()
    }
}

struct Page {
    dom: Dom,
    engine: Engine,
}

impl Page {
    fn new() -> Self {
        Page { dom: Dom::default(), engine: Engine::new() }
    }

    fn element(&mut self, local: &str) -> NodeId {
        self.element_ns(HTML_NAMESPACE, local)
    }

    fn element_ns(&mut self, namespace: &str, local: &str) -> NodeId {
        let id = self.dom.alloc(Node {
            element: true,
            namespace: namespace.into(),
            local: local.into(),
            attributes: Vec::new(),
            state: State::empty(),
            text: String::new(),
            parent: None,
            children: Vec::new(),
        });
        self.engine.create(id, namespace, local).unwrap();
        id
    }

    fn text(&mut self, text: &str) -> NodeId {
        self.dom.alloc(Node {
            element: false,
            namespace: String::new(),
            local: String::new(),
            attributes: Vec::new(),
            state: State::empty(),
            text: text.into(),
            parent: None,
            children: Vec::new(),
        })
    }

    fn insert(&mut self, parent: NodeId, child: NodeId, index: usize) {
        self.dom.node_mut(child).parent = Some(parent);
        self.dom.node_mut(parent).children.insert(index, child);
        if self.dom.is_element(child) && self.dom.is_element(parent) {
            let before = self.dom.next_element_sibling_from(parent, index + 1);
            self.engine.insert(child, parent, before).unwrap();
        }
        if !self.dom.is_element(child) && self.dom.is_element(parent) {
            let count = self.dom.text_children(parent);
            self.engine.set_text_children(parent, count).unwrap();
        }
    }

    fn append(&mut self, parent: NodeId, child: NodeId) {
        let index = self.dom.node(parent).children.len();
        self.insert(parent, child, index);
    }

    fn detach(&mut self, child: NodeId) {
        let Some(parent) = self.dom.node(child).parent else { return };
        if self.dom.is_element(child) && self.dom.is_element(parent) {
            self.engine.remove(child).unwrap();
        }
        self.dom.node_mut(parent).children.retain(|c| *c != child);
        self.dom.node_mut(child).parent = None;
        if !self.dom.is_element(child) && self.dom.is_element(parent) {
            let count = self.dom.text_children(parent);
            self.engine.set_text_children(parent, count).unwrap();
        }
    }

    fn drop_subtree(&mut self, root: NodeId) {
        self.detach(root);
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            let n = self.dom.nodes.remove(&node.as_u64()).unwrap();
            stack.extend(n.children.iter().copied());
            self.dom.free.push((node.as_u64() & 0xffff_ffff) as u32);
            if n.element {
                self.engine.destroy(node).unwrap();
            }
        }
    }

    fn set_attr(&mut self, node: NodeId, name: &str, value: Option<&str>) {
        let old = self.dom.attr(node, name).map(str::to_owned);
        let attributes = &mut self.dom.node_mut(node).attributes;
        attributes.retain(|(ns, local, _)| !(ns.is_empty() && local == name));
        if let Some(v) = value {
            attributes.push((String::new(), name.into(), v.into()));
        }
        match name {
            "id" => self.engine.set_id(node, value).unwrap(),
            "class" => self.engine.set_classes(node, value).unwrap(),
            _ => {}
        }
        self.engine.attribute_changed(node, "", name, old.as_deref(), value).unwrap();
    }

    fn set_root(&mut self, root: Option<NodeId>) {
        self.dom.document = root;
        self.engine.set_document_element(root).unwrap();
    }

    fn assert_clean(&self) {
        let audit = self.engine.audit(&self.dom);
        assert_eq!(audit.mismatches, 0, "{audit:?}");
        assert_eq!(audit.elements, self.engine.len());
    }
}

#[test]
fn links_follow_inserts_and_removes() {
    let mut page = Page::new();
    let html = page.element("html");
    let body = page.element("body");
    let a = page.element("div");
    let b = page.element("p");
    let c = page.element("span");
    page.set_root(Some(html));
    page.append(html, body);
    page.append(body, a);
    page.append(body, c);
    page.insert(body, b, 1);
    page.assert_clean();
    assert!(page.engine.is_in_document(b));
    page.detach(b);
    page.assert_clean();
    assert!(!page.engine.is_in_document(b));
    page.detach(a);
    page.detach(c);
    page.assert_clean();
}

#[test]
fn text_nodes_count_but_do_not_link() {
    let mut page = Page::new();
    let root = page.element("div");
    page.set_root(Some(root));
    let t1 = page.text("hello");
    let t2 = page.text("");
    let span = page.element("span");
    page.append(root, t1);
    page.append(root, t2);
    page.append(root, span);
    let between = page.element("b");
    page.insert(root, between, 1);
    page.assert_clean();
    page.detach(t1);
    page.assert_clean();
}

#[test]
fn subtrees_move_in_and_out_of_the_document() {
    let mut page = Page::new();
    let root = page.element("html");
    page.set_root(Some(root));
    let outer = page.element("section");
    let inner = page.element("div");
    let leaf = page.element("i");
    page.append(outer, inner);
    page.append(inner, leaf);
    page.assert_clean();
    assert!(!page.engine.is_in_document(leaf));
    page.append(root, outer);
    page.assert_clean();
    assert!(page.engine.is_in_document(leaf));
    page.detach(outer);
    assert!(!page.engine.is_in_document(leaf));
    page.set_root(Some(outer));
    assert!(page.engine.is_in_document(leaf));
    assert!(!page.engine.is_in_document(root));
    page.assert_clean();
}

#[test]
fn fragment_children_have_no_parent_or_siblings() {
    let mut page = Page::new();
    let fragment = page.text("");
    page.dom.node_mut(fragment).text = String::new();
    let a = page.element("a");
    let b = page.element("b");
    page.append(fragment, a);
    page.append(fragment, b);
    page.assert_clean();
}

#[test]
fn bad_calls_change_nothing() {
    let mut page = Page::new();
    let root = page.element("div");
    let child = page.element("span");
    let other = page.element("p");
    page.append(root, child);
    assert_eq!(page.engine.insert(root, child, None), Err(Error::Cycle));
    assert_eq!(page.engine.insert(child, other, None), Err(Error::HasParent));
    assert_eq!(page.engine.insert(other, root, Some(other)), Err(Error::NotChild));
    assert_eq!(page.engine.remove(other), Err(Error::NoParent));
    assert_eq!(page.engine.create(root, HTML_NAMESPACE, "div"), Err(Error::SlotTaken));
    let stale = NodeId::from_u64(root.as_u64() + (1 << 32));
    assert_eq!(page.engine.set_id(stale, Some("x")), Err(Error::UnknownNode));
    assert_eq!(page.engine.set_document_element(Some(child)), Err(Error::HasParent));
    page.assert_clean();
}

#[test]
fn reused_slots_need_destroy_first() {
    let mut page = Page::new();
    let root = page.element("div");
    page.drop_subtree(root);
    let again = page.element("span");
    assert_eq!(again.as_u64() & 0xffff_ffff, root.as_u64() & 0xffff_ffff);
    assert_ne!(again, root);
    assert!(!page.engine.contains(root));
    page.assert_clean();
}

#[test]
fn destroying_a_parent_orphans_its_children() {
    let mut page = Page::new();
    let root = page.element("html");
    page.set_root(Some(root));
    let parent = page.element("div");
    let child = page.element("span");
    page.append(root, parent);
    page.append(parent, child);
    page.engine.destroy(parent).unwrap();
    assert!(!page.engine.is_in_document(child));
    assert_eq!(page.engine.remove(child), Err(Error::NoParent));
}

#[test]
fn id_classes_attributes_state_text() {
    let mut page = Page::new();
    let root = page.element("div");
    page.set_root(Some(root));
    page.set_attr(root, "id", Some("main"));
    page.set_attr(root, "class", Some("  a b\ta  c "));
    page.set_attr(root, "data-x", Some("1"));
    page.assert_clean();
    page.set_attr(root, "id", Some(""));
    page.set_attr(root, "class", None);
    page.set_attr(root, "data-x", None);
    page.assert_clean();
    page.dom.node_mut(root).state = State::HOVER.union(State::FOCUS);
    page.engine.set_state(root, State::HOVER, true).unwrap();
    page.engine.set_state(root, State::FOCUS, true).unwrap();
    page.assert_clean();
    page.engine.set_state(root, State::FOCUS, false).unwrap();
    assert_eq!(page.engine.audit(&page.dom).by_field.get(&Field::State), Some(&1));
}

#[test]
fn html_names_are_case_insensitive_svg_names_are_not() {
    let mut page = Page::new();
    let div = page.element("DIV");
    let svg = page.element_ns(SVG, "foreignObject");
    page.append(div, svg);
    page.set_attr(div, "DATA-Y", Some("1"));
    page.set_attr(svg, "viewBox", Some("0 0 1 1"));
    page.assert_clean();
}

#[test]
fn audit_reports_missed_notifications_and_rebuild_repairs() {
    let mut page = Page::new();
    let root = page.element("html");
    page.set_root(Some(root));
    let a = page.element("div");
    let b = page.element("div");
    page.append(root, a);
    page.append(root, b);
    page.assert_clean();

    page.dom.node_mut(a).attributes.push((String::new(), "class".into(), "x".into()));
    let ghost = page.dom.alloc(page.dom.node(a).clone());
    page.dom.node_mut(ghost).parent = None;
    page.dom.node_mut(ghost).children.clear();
    page.dom.node_mut(root).children.retain(|c| *c != b);
    page.dom.node_mut(b).parent = None;

    let audit = page.engine.audit(&page.dom);
    assert!(audit.mismatches > 0);
    assert_eq!(audit.by_field.get(&Field::Missing), Some(&1));
    assert!(audit.by_field.contains_key(&Field::Classes));
    assert!(audit.by_field.contains_key(&Field::Parent));
    assert!(audit.by_field.contains_key(&Field::InDocument));

    page.engine.rebuild(&page.dom);
    page.assert_clean();
    assert!(!page.engine.is_in_document(b));
}

#[test]
fn wide_trees_audit_in_linear_time() {
    let mut page = Page::new();
    let root = page.element("ul");
    page.set_root(Some(root));
    for _ in 0..30_000 {
        let li = page.element("li");
        page.append(root, li);
    }
    let started = std::time::Instant::now();
    page.assert_clean();
    page.engine.rebuild(&page.dom);
    page.assert_clean();
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
}

#[test]
fn atoms_are_swept_when_classes_churn() {
    let mut page = Page::new();
    let root = page.element("div");
    for i in 0..20_000 {
        page.set_attr(root, "class", Some(&format!("css-{i}")));
        page.engine.restyle(&page.dom);
    }
    assert!(page.engine.atom_count() < 10_000, "{}", page.engine.atom_count());
    page.assert_clean();
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn random_mutations_keep_the_table_in_sync() {
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut page = Page::new();
        let root = page.element("html");
        page.set_root(Some(root));
        let mut live = vec![root];
        for step in 0..400 {
            match rng.below(10) {
                0..=2 => {
                    let n =
                        if rng.below(4) == 0 { page.text(if rng.below(2) == 0 { "" } else { "t" }) } else { page.element(["div", "span", "P"][rng.below(3)]) };
                    let parent = live[rng.below(live.len())];
                    let len = page.dom.node(parent).children.len();
                    let at = rng.below(len + 1);
                    page.insert(parent, n, at);
                    live.push(n);
                }
                3 => {
                    let n = live[rng.below(live.len())];
                    let target = live[rng.below(live.len())];
                    let cyclic = {
                        let mut cursor = Some(target);
                        let mut hit = false;
                        while let Some(c) = cursor {
                            if c == n {
                                hit = true;
                            }
                            cursor = page.dom.node(c).parent;
                        }
                        hit
                    };
                    if n != root && page.dom.is_element(target) && !cyclic {
                        page.detach(n);
                        let len = page.dom.node(target).children.len();
                        let at = rng.below(len + 1);
                        page.insert(target, n, at);
                    }
                }
                4 => {
                    let n = live[rng.below(live.len())];
                    if n != root {
                        page.detach(n);
                    }
                }
                5 => {
                    let n = live[rng.below(live.len())];
                    if n != root {
                        page.drop_subtree(n);
                        live.retain(|l| page.dom.nodes.contains_key(&l.as_u64()));
                    }
                }
                6 | 7 => {
                    let n = live[rng.below(live.len())];
                    if page.dom.is_element(n) {
                        let name = ["id", "class", "data-a", "hidden"][rng.below(4)];
                        let value = if rng.below(3) == 0 { None } else { Some(["a", "b c", "", "a a"][rng.below(4)]) };
                        page.set_attr(n, name, value);
                    }
                }
                8 => {
                    let n = live[rng.below(live.len())];
                    if page.dom.is_element(n) {
                        let bit = [State::HOVER, State::FOCUS, State::CHECKED][rng.below(3)];
                        let on = rng.below(2) == 0;
                        page.dom.node_mut(n).state.set(bit, on);
                        page.engine.set_state(n, bit, on).unwrap();
                    }
                }
                _ => {
                    let n = live[rng.below(live.len())];
                    if !page.dom.is_element(n) {
                        let text = if page.dom.node(n).text.is_empty() { "x" } else { "" };
                        page.dom.node_mut(n).text = text.into();
                        if let Some(parent) = page.dom.node(n).parent.filter(|p| page.dom.is_element(*p)) {
                            let count = page.dom.text_children(parent);
                            page.engine.set_text_children(parent, count).unwrap();
                        }
                    }
                }
            }
            let audit = page.engine.audit(&page.dom);
            assert_eq!(audit.mismatches, 0, "seed {seed} step {step}: {audit:?}");
        }
    }
}

mod selectors {
    use super::*;
    use crate::InvalidSelector;
    use crate::atom::Atoms;
    use crate::selectors::{ParseContext, Specificity, parse_list};

    fn serialize(text: &str) -> Option<String> {
        let mut atoms = Atoms::default();
        parse_list(&mut ParseContext::new(&mut atoms), text).map(|l| l.to_css())
    }

    fn specificity(text: &str) -> (u16, u16, u16) {
        let mut atoms = Atoms::default();
        let list = parse_list(&mut ParseContext::new(&mut atoms), text).unwrap();
        let Specificity { ids, classes, types } = list.0[0].specificity;
        (ids, classes, types)
    }

    #[test]
    fn serialization_round_trips() {
        for (input, expected) in [
            ("div", "div"),
            ("*", "*"),
            ("*.a", ".a"),
            ("*|*.a", ".a"),
            ("*|*", "*"),
            ("[|a]", "[a]"),
            (":is(.a, 123, :bogus)", ":is(.a, 123, :bogus)"),
            ("::before::marker", "::before::marker"),
            ("::part(x):hover::before", "::part(x):hover::before"),
            (":state(--x)", ":state(--x)"),
            (":heading(1, 2)", ":heading(1, 2)"),
            ("DIV.Foo#Bar", "DIV.Foo#Bar"),
            ("a>b+c~d   e", "a > b + c ~ d e"),
            ("[href]", "[href]"),
            ("[a=b]", "[a=\"b\"]"),
            ("[a='b' I]", "[a=\"b\" i]"),
            ("[a|=\"x\" s]", "[a|=\"x\" s]"),
            ("[*|a^=b]", "[*|a^=\"b\"]"),
            ("[|a$=b]", "[a$=\"b\"]"),
            (":nth-child(odd)", ":nth-child(2n+1)"),
            (":nth-child(even)", ":nth-child(2n)"),
            (":nth-child( -n + 3 )", ":nth-child(-n+3)"),
            (":nth-child(0n+5)", ":nth-child(5)"),
            (":nth-last-of-type(3n-1)", ":nth-last-of-type(3n-1)"),
            (":nth-child(2n of .a, p)", ":nth-child(2n of .a, p)"),
            (":is(.a,.b)", ":is(.a, .b)"),
            (":is(:bogus, .a)", ":is(:bogus, .a)"),
            (":where(:HOVER)", ":where(:hover)"),
            (":not(p, .x)", ":not(p, .x)"),
            (":has(> img)", ":has(> img)"),
            (":has(+ .a .b, ~ i)", ":has(+ .a .b, ~ i)"),
            ("p:before", "p::before"),
            ("p::AFTER:hover", "p::after:hover"),
            ("::-webkit-scrollbar", "::-webkit-scrollbar"),
            (".a\\.b", ".a\\.b"),
            ("#\\31 x", "#\\31 x"),
            ("& > .x", "& > .x"),
            (":visited", ":visited"),
            ("a, b ,c", "a, b, c"),
            ("::part( a  b )", "::part(a b)"),
            ("::slotted(  span.x )", "::slotted(span.x)"),
            ("::highlight(spell)", "::highlight(spell)"),
            (":host(.a)", ":host(.a)"),
        ] {
            assert_eq!(serialize(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn invalid_selectors_are_rejected() {
        let deep = format!("{}a{}", ":not(".repeat(20), ")".repeat(20));
        for input in [
            "",
            " ",
            "div,",
            ",div",
            "a >",
            "> a",
            "a > > b",
            "::before p",
            "::before.a",
            ":nth-child(of .a)",
            ":nth-of-type(2n of .a)",
            ":not()",
            ":not(::before)",
            ":has()",
            ":has(:has(a))",
            "[a=]",
            "[a=b c]",
            "[ns|a]",
            "ns|a",
            "#1a",
            "::bogus",
            ":bogus",
            ":bogus()",
            "a::before::after",
            "::part()",
            "::part(a;}) b{",
            "::part(\"a\")",
            "::slotted(a b)",
            "::slotted()",
            "::highlight(a b)",
            "::slotted(a):hover",
            "::before.a",
            "::after::before",
            ":host(a b)",
            ":host(:not(a b))",
            deep.as_str(),
        ] {
            assert_eq!(serialize(input), None, "{input:?}");
        }
    }

    #[test]
    fn specificity_follows_selectors_4() {
        assert_eq!(specificity("div"), (0, 0, 1));
        assert_eq!(specificity("#a.b[c]:hover"), (1, 3, 0));
        assert_eq!(specificity("ul li::before"), (0, 0, 3));
        assert_eq!(specificity(":is(#a, .b) p"), (1, 0, 1));
        assert_eq!(specificity(":where(#a) p"), (0, 0, 1));
        assert_eq!(specificity(":not(.a, #b)"), (1, 0, 0));
        assert_eq!(specificity(":nth-child(2n of #a, p)"), (1, 1, 0));
        assert_eq!(specificity(":has(> .a)"), (0, 1, 0));
        assert_eq!(specificity("*"), (0, 0, 0));
    }

    struct Doc {
        page: Page,
        ids: HashMap<&'static str, NodeId>,
    }

    impl Doc {
        fn new() -> Self {
            let mut page = Page::new();
            let mut ids = HashMap::new();
            let html = page.element("html");
            page.set_root(Some(html));
            page.set_attr(html, "lang", Some("en-US"));
            let body = page.element("body");
            page.append(html, body);
            let main = page.element("div");
            page.set_attr(main, "id", Some("main"));
            page.set_attr(main, "class", Some("box wide"));
            page.append(body, main);
            let mut add = |page: &mut Page, parent: NodeId, tag: &str, key: &'static str, attrs: &[(&str, &str)]| {
                let n = page.element(tag);
                for (k, v) in attrs {
                    page.set_attr(n, k, Some(v));
                }
                page.append(parent, n);
                ids.insert(key, n);
                n
            };
            add(&mut page, main, "p", "p1", &[("class", "x")]);
            let t = page.text("text");
            page.append(main, t);
            add(&mut page, main, "span", "s1", &[("data-k", "a-b c"), ("lang", "fr")]);
            add(&mut page, main, "p", "p2", &[("class", "y"), ("type", "TEXT")]);
            let list = add(&mut page, main, "ul", "ul", &[]);
            for key in ["li1", "li2", "li3", "li4", "li5"] {
                add(&mut page, list, "li", key, &[]);
            }
            add(&mut page, body, "img", "img", &[("alt", "")]);
            let empty = add(&mut page, body, "section", "empty", &[]);
            let blank = page.text("");
            page.append(empty, blank);
            ids.insert("html", html);
            ids.insert("body", body);
            ids.insert("main", main);
            Doc { page, ids }
        }

        fn all(&mut self, selector: &str) -> Vec<&'static str> {
            let root = self.ids["html"];
            let found = self.page.engine.query_all(&self.page.dom, &[root], None, selector).unwrap();
            found.iter().map(|n| *self.ids.iter().find(|(_, v)| *v == n).map(|(k, _)| k).unwrap()).collect()
        }
    }

    #[test]
    fn matching_follows_the_tree() {
        let mut doc = Doc::new();
        let cases: &[(&str, &[&str])] = &[
            ("p", &["p1", "p2"]),
            ("P", &["p1", "p2"]),
            ("#main > p", &["p1", "p2"]),
            ("body p", &["p1", "p2"]),
            ("html > p", &[]),
            (".box.wide", &["main"]),
            (".box.narrow", &[]),
            ("p + span", &["s1"]),
            ("p ~ ul", &["ul"]),
            ("span ~ p", &["p2"]),
            ("li:first-child", &["li1"]),
            ("li:last-child", &["li5"]),
            ("li:nth-child(2n+1)", &["li1", "li3", "li5"]),
            ("li:nth-last-child(-n+2)", &["li4", "li5"]),
            ("li:nth-child(3)", &["li3"]),
            ("p:first-of-type", &["p1"]),
            ("p:last-of-type", &["p2"]),
            ("span:only-of-type", &["s1"]),
            ("#main > :nth-child(2 of p)", &["p2"]),
            ("section:empty", &["empty"]),
            ("img:empty", &["img"]),
            ("li:empty", &["li1", "li2", "li3", "li4", "li5"]),
            ("p:empty", &["p1", "p2"]),
            (":root", &["html"]),
            ("[data-k]", &["s1"]),
            ("[data-k~=c]", &["s1"]),
            ("[data-k|=a]", &["s1"]),
            ("[data-k^=a-]", &["s1"]),
            ("[data-k$=\" c\"]", &["s1"]),
            ("[data-k*=\"-b\"]", &["s1"]),
            ("[data-k=\"A-B C\"]", &[]),
            ("[data-k=\"A-B C\" i]", &["s1"]),
            ("[type=text]", &["p2"]),
            ("[type=text s]", &[]),
            ("[alt=\"\"]", &["img"]),
            ("[alt^=\"\"]", &[]),
            (":is(.x, .y)", &["p1", "p2"]),
            ("div :where(span)", &["s1"]),
            ("#main > :not(p, ul)", &["s1"]),
            ("div:has(> ul)", &["main"]),
            ("body:has(li:nth-child(5))", &["body"]),
            ("p:has(+ span)", &["p1"]),
            ("p:has(~ ul > li)", &["p1", "p2"]),
            (":has(> img)", &["body"]),
            ("ul:has(+ p)", &[]),
            ("span:lang(fr)", &["s1"]),
            ("p:lang(en)", &["p1", "p2"]),
            ("p:lang(\"*-US\")", &["p1", "p2"]),
            ("p:lang(de)", &[]),
            ("p::before", &[]),
            ("a:visited, :hover", &[]),
            ("li:nth-child(n+2):nth-child(-n+4)", &["li2", "li3", "li4"]),
        ];
        for (selector, expected) in cases {
            assert_eq!(&doc.all(selector), expected, "{selector}");
        }
    }

    #[test]
    fn scope_matches_and_closest() {
        let mut doc = Doc::new();
        let main = doc.ids["main"];
        let li3 = doc.ids["li3"];
        let ul = doc.ids["ul"];
        let engine = &mut doc.page.engine;
        let dom = &doc.page.dom;
        assert_eq!(engine.query_all(dom, &[ul], Some(main), ":scope > ul > li").unwrap().len(), 5);
        assert_eq!(engine.query_all(dom, &[ul], Some(main), ":scope > li").unwrap().len(), 0);
        assert_eq!(engine.query_first(dom, &[ul], Some(main), "& li:nth-child(3)").unwrap(), Some(li3));
        assert!(engine.matches(dom, li3, "ul > li").unwrap());
        assert!(engine.matches(dom, li3, ":scope").unwrap());
        assert!(!engine.matches(dom, li3, "p").unwrap());
        assert_eq!(engine.closest(dom, li3, "div").unwrap(), Some(main));
        assert_eq!(engine.closest(dom, li3, "li").unwrap(), Some(li3));
        assert_eq!(engine.closest(dom, li3, "table").unwrap(), None);
        assert_eq!(engine.matches(dom, li3, "li >"), Err(InvalidSelector));
        assert_eq!(engine.selector_text("A>B").unwrap(), "A > B");
    }

    #[test]
    fn selectors_survive_atom_sweeps() {
        let mut page = Page::new();
        let root = page.element("div");
        page.set_root(Some(root));
        let target = page.element("p");
        page.append(root, target);
        assert!(!page.engine.matches(&page.dom, target, ".keep").unwrap());
        for i in 0..20_000 {
            page.set_attr(root, "class", Some(&format!("churn-{i}")));
            page.engine.restyle(&page.dom);
        }
        page.set_attr(target, "class", Some("keep"));
        assert!(page.engine.matches(&page.dom, target, ".keep").unwrap());
        assert!(!page.engine.matches(&page.dom, target, ".churn-3").unwrap());
        assert!(page.engine.atom_count() < 10_000);
    }

    #[test]
    fn running_out_of_budget_never_matches() {
        let mut page = Page::new();
        let root = page.element("ul");
        page.set_root(Some(root));
        let mut last = root;
        for _ in 0..150 {
            last = page.element("li");
            page.append(root, last);
        }
        let costly = "x ~ li ~ li ~ li ~ li";
        assert!(!page.engine.matches(&page.dom, last, costly).unwrap());
        assert!(!page.engine.matches(&page.dom, last, &format!(":not({costly})")).unwrap());
        assert!(!page.engine.matches(&page.dom, last, &format!(":is(:not({costly}))")).unwrap());
        assert!(page.engine.matches(&page.dom, last, ":not(x ~ li)").unwrap());
    }

    #[test]
    fn long_descendant_chains_stay_linear() {
        let mut page = Page::new();
        let root = page.element("a");
        page.set_root(Some(root));
        let mut parent = root;
        for _ in 0..2000 {
            let n = page.element("a");
            page.append(parent, n);
            parent = n;
        }
        let selector = format!("{} b", "a ".repeat(40));
        let started = std::time::Instant::now();
        assert!(page.engine.query_all(&page.dom, &[root], None, &selector).unwrap().is_empty());
        let deep = format!("{}a", "a ".repeat(40));
        assert_eq!(page.engine.query_all(&page.dom, &[root], None, &deep).unwrap().len(), 2001 - 40);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }
}
