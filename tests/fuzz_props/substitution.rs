// The var() substitution cache (docs/cascade.md "现在做到的"): one engine restyles with its shortcuts (and so the cache
// of substituted values, keyed by the declaration and checked against the custom values it looked up), a second engine
// with set_shortcuts(false) never caches; after every restyle each element's longhands and custom properties must be
// the same. The vocabulary leans on what a substituted value can depend on: custom values that differ between
// elements, @property registrations (inheriting or not, with initial values, typed values computed from em), values
// taken from attributes (tainted in url-taking functions), inherit(), ident() with em and sibling-index(), namespaced
// attr(), fallbacks, inline styles, and the same declaration reaching many elements.

use acss::properties::LonghandId;
use acss::{ElementFacts, Engine, HTML_NAMESPACE, Host, NodeId, Origin, State};

const NS: &str = "urn:x";
const TAGS: &[&str] = &["div", "i", "b"];
const CLASSES: &[&str] = &["c0", "c1", "c2", "c3"];
const CUSTOMS: &[&str] = &["--a", "--b", "--c", "--u", "--fs", "--n"];
const ATTR_A: &[&str] = &["x.png", "3", "", "red"];
const ATTR_N: &[&str] = &["1", "2.5", "-4", "x"];

const SELECTORS: &[&str] = &[":root", "*", ".c0", ".c1", ".c2", ".c3", "i", "b", "div > *", ":nth-child(2n)", "[data-a]", ".c0 .c1", ":first-child"];

const CUSTOM_VALUES: &[&str] = &[
    "1px",
    "2em",
    "10px",
    "var(--b)",
    "var(--c, 3px)",
    "attr(data-a)",
    "attr(data-n px)",
    "attr(x|data-a)",
    "\"x.png\"",
    "inherit",
    "initial",
    "unset",
    "calc(var(--a) + 1px)",
    "var(--a) var(--b)",
    "inherit(--a)",
    "red",
    "var(--a)",
    "revert-layer",
    "var(--missing)",
    "var(--fs, 1.5em)",
    "",
    "2",
    "var(--n, 3)",
];

const DECLARATIONS: &[&str] = &[
    "margin-left: var(--a, 1px)",
    "margin-left: calc(var(--a, 1px) * 2)",
    "padding: var(--b, 0px) var(--a, 2px)",
    "background-image: image-set(var(--u) 1x)",
    "background-image: image-set(var(--u, \"y.png\") 1x)",
    "list-style-image: image(var(--u))",
    "container-name: ident(\"n\" calc(1em / 1px))",
    "container-name: ident(\"s\" sibling-index())",
    "container-name: ident(\"v\" var(--n, 1))",
    "font-size: var(--fs, 12px)",
    "width: calc(var(--n, 1) * 1px)",
    "border: var(--b, 1px) solid var(--c, red)",
    "color: var(--c, blue)",
    "margin: var(--a) var(--b, 2px)",
    "box-shadow: var(--a, 0px) var(--b, 0px) var(--c, red)",
    "margin-left: inherit(--a)",
    "content: attr(data-a)",
    "margin-top: attr(data-n px)",
    "margin-top: attr(x|data-n px, 9px)",
    "margin-left: var(--a, attr(data-n px))",
    "line-height: var(--fs)",
    "margin-inline-start: var(--a)",
    "height: var(--b, var(--a, var(--fs)))",
    "outline-color: var(--c)",
    "opacity: var(--n)",
];

const REGISTRATIONS: &[(&str, &str)] =
    &[("\"<length>\"", "0px"), ("\"*\"", ""), ("\"<color>\"", "blue"), ("\"<number>\"", "1"), ("\"<length> | <color>\"", "5px")];

struct Node {
    local: &'static str,
    parent: Option<usize>,
    children: Vec<usize>,
    attrs: Vec<(&'static str, &'static str, String)>,
}

struct Doc {
    nodes: Vec<Node>,
}

fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

fn index(n: NodeId) -> usize {
    (n.as_u64() & 0xffff_ffff) as usize
}

impl Host for Doc {
    fn document_element(&self) -> Option<NodeId> {
        Some(id(0))
    }
    fn elements(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).map(id).collect()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let n = self.nodes.get(index(node))?;
        let get = |k: &str| n.attrs.iter().find(|(ns, a, _)| ns.is_empty() && *a == k).map(|(_, _, v)| v.as_str());
        Some(ElementFacts {
            namespace: HTML_NAMESPACE,
            local: n.local,
            id: None,
            class: get("class"),
            attributes: n.attrs.iter().map(|(ns, k, _)| (*ns, *k)).collect(),
            state: State::empty(),
            text_children: 0,
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes.get(index(node)).map(|n| n.children.iter().copied().map(id).collect()).unwrap_or_default()
    }
    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str> {
        self.nodes.get(index(node))?.attrs.iter().find(|(ns, k, _)| *k == local && namespace.is_none_or(|want| want == *ns)).map(|(_, _, v)| v.as_str())
    }
}

struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    fn next(&mut self) -> u8 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b
    }

    fn below(&mut self, n: usize) -> usize {
        usize::from(self.next()) % n.max(1)
    }

    fn pick<'s>(&mut self, items: &[&'s str]) -> &'s str {
        items.get(self.below(items.len())).copied().unwrap_or("")
    }

    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
}

fn set_attr(doc: &mut Doc, engines: &mut [Engine; 2], node: usize, ns: &'static str, name: &'static str, value: Option<String>) {
    let Some(n) = doc.nodes.get_mut(node) else { return };
    let old = n.attrs.iter().find(|(s, k, _)| *s == ns && *k == name).map(|(_, _, v)| v.clone());
    n.attrs.retain(|(s, k, _)| !(*s == ns && *k == name));
    if let Some(v) = &value {
        n.attrs.push((ns, name, v.clone()));
    }
    for e in engines.iter_mut() {
        if name == "class" && ns.is_empty() {
            assert!(e.set_classes(id(node), value.as_deref()).is_ok());
        }
        assert!(e.attribute_changed(id(node), ns, name, old.as_deref(), value.as_deref()).is_ok());
    }
}

fn random_attr(b: &mut Bytes) -> (&'static str, &'static str, Option<String>) {
    match b.below(4) {
        0 => {
            let classes: Vec<&str> = CLASSES.iter().copied().filter(|_| b.next() & 1 == 1).collect();
            ("", "class", Some(classes.join(" ")))
        }
        1 => ("", "data-a", (b.next() & 3 != 0).then(|| b.pick(ATTR_A).to_owned())),
        2 => ("", "data-n", (b.next() & 3 != 0).then(|| b.pick(ATTR_N).to_owned())),
        _ => (NS, if b.next() & 1 == 0 { "data-a" } else { "data-n" }, (b.next() & 3 != 0).then(|| b.pick(ATTR_N).to_owned())),
    }
}

fn sheet(b: &mut Bytes) -> String {
    let mut css = String::new();
    if b.next() & 1 == 1 {
        css.push_str("@namespace x url(urn:x); ");
    }
    for _ in 0..b.below(4) {
        let name = b.pick(CUSTOMS);
        let (syntax, initial) = REGISTRATIONS.get(b.below(REGISTRATIONS.len())).copied().unwrap_or(("\"*\"", ""));
        let inherits = if b.next() & 1 == 0 { "true" } else { "false" };
        let initial = if initial.is_empty() { String::new() } else { format!("initial-value: {initial};") };
        css.push_str(&format!("@property {name} {{ syntax: {syntax}; inherits: {inherits}; {initial} }} "));
    }
    for _ in 0..b.below(10) + 3 {
        let layered = b.next() & 7 == 0;
        if layered {
            css.push_str("@layer l { ");
        }
        css.push_str(b.pick(SELECTORS));
        css.push_str(" { ");
        for _ in 0..b.below(4) + 1 {
            if b.next() & 1 == 0 {
                css.push_str(&format!("{}: {}; ", b.pick(CUSTOMS), b.pick(CUSTOM_VALUES)));
            } else {
                css.push_str(b.pick(DECLARATIONS));
                css.push_str("; ");
            }
        }
        css.push_str("} ");
        if layered {
            css.push_str("} ");
        }
    }
    css
}

fn style_text(engine: &Engine, node: NodeId) -> Option<String> {
    let style = engine.style(node)?;
    let mut out = String::new();
    for long in LonghandId::ALL {
        out.push_str(long.name());
        out.push(':');
        out.push_str(&style.longhand_css(long));
        out.push(';');
    }
    for name in CUSTOMS {
        out.push_str(name);
        out.push(':');
        out.push_str(&style.value(name).unwrap_or_default());
        out.push(';');
    }
    Some(out)
}

fn compare(doc: &Doc, engines: &[Engine; 2], css: &[String], log: &[String]) {
    for i in 0..doc.nodes.len() {
        let [cached, plain] = engines;
        let (a, b) = (style_text(cached, id(i)), style_text(plain, id(i)));
        if a != b {
            let what = match (&a, &b) {
                (Some(a), Some(b)) => {
                    a.split(';').zip(b.split(';')).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} vs uncached {y}")).take(6).collect::<Vec<_>>().join(", ")
                }
                _ => format!("style present {} vs uncached {}", a.is_some(), b.is_some()),
            };
            let tree: Vec<String> = doc.nodes.iter().enumerate().map(|(n, d)| format!("{n}<{}> parent {:?} {:?}", d.local, d.parent, d.attrs)).collect();
            panic!("element {i}: {what}\nsheets:\n{}\ntree:\n{}\nsteps:\n{}", css.join("\n"), tree.join("\n"), log.join("\n"));
        }
    }
}

pub fn substitution(data: &[u8]) {
    let mut b = Bytes { data, at: 0 };
    let mut doc = Doc { nodes: Vec::new() };
    let mut engines = [Engine::new(), Engine::new()];
    engines[1].set_shortcuts(false);
    let count = b.below(12) + 6;
    for i in 0..count {
        let local = if i == 0 { "html" } else { b.pick(TAGS) };
        let parent = (i > 0).then(|| b.below(i));
        doc.nodes.push(Node { local, parent, children: Vec::new(), attrs: Vec::new() });
        for e in engines.iter_mut() {
            assert!(e.create(id(i), HTML_NAMESPACE, local).is_ok());
        }
        for _ in 0..b.below(4) {
            let (ns, name, value) = random_attr(&mut b);
            set_attr(&mut doc, &mut engines, i, ns, name, value);
        }
    }
    for i in 0..count {
        let parent = doc.nodes.get(i).and_then(|n| n.parent);
        if let Some(p) = parent
            && let Some(pn) = doc.nodes.get_mut(p)
        {
            pn.children.push(i);
        }
        for e in engines.iter_mut() {
            let linked = match parent {
                Some(p) => e.insert(id(i), id(p), None),
                None => e.set_document_element(Some(id(i))),
            };
            assert!(linked.is_ok());
        }
    }
    let mut css = Vec::new();
    for _ in 0..b.below(2) + 1 {
        let text = sheet(&mut b);
        for e in engines.iter_mut() {
            let _ = e.add_sheet(&text, Origin::Author, "", None);
        }
        css.push(text);
    }
    let mut log = Vec::new();
    for _ in 0..b.below(3) {
        let node = b.below(count);
        let inline = format!("{}; {}: {}", b.pick(DECLARATIONS), b.pick(CUSTOMS), b.pick(CUSTOM_VALUES));
        for e in engines.iter_mut() {
            assert!(e.set_inline_style(id(node), Some(&inline)).is_ok());
        }
        log.push(format!("inline style of {node}: {inline}"));
    }
    for e in engines.iter_mut() {
        e.restyle(&doc);
    }
    compare(&doc, &engines, &css, &log);
    for _ in 0..8 {
        if b.done() {
            break;
        }
        let node = b.below(count);
        let (ns, name, value) = random_attr(&mut b);
        log.push(format!("set {ns}|{name} of {node} to {value:?}"));
        set_attr(&mut doc, &mut engines, node, ns, name, value);
        for e in engines.iter_mut() {
            e.restyle(&doc);
        }
        compare(&doc, &engines, &css, &log);
    }
}
