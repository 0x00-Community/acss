// The stage-4 judge (docs/verification.md, docs/incremental.md): a random sequence of DOM, sheet, inline-style and
// device changes is fed to one engine that restyles at random points; after every restyle each element's style must
// equal what a fresh engine computes from scratch for the same document. Driven by fuzz bytes (cargo-fuzz target
// `incremental`) or by a seeded generator (tests/fuzz_smoke.rs).

use acss::properties::LonghandId;
use acss::{Device, ElementFacts, Engine, HTML_NAMESPACE, Host, NodeId, Origin, Pseudo, SheetId, State, ValueSource};

const TAGS: &[&str] = &["div", "span", "p", "li", "section", "a"];
const CLASSES: &[&str] = &["a", "b", "c", "d"];
const IDS: &[&str] = &["x", "y"];
const ATTRS: &[(&str, &[&str])] = &[("data-k", &["1", "2", ""]), ("lang", &["en", "fr", "en-GB"]), ("dir", &["rtl", "ltr"])];
const STATES: &[State] = &[State::HOVER, State::FOCUS, State::CHECKED, State::DISABLED];
const CUSTOMS: &[&str] = &["--a", "--b", "--c"];

const SELECTORS: &[&str] = &[
    "div",
    "span",
    "p",
    "li",
    "section",
    "a",
    "*",
    ".a",
    ".b",
    ".c",
    ".d",
    "#x",
    "#y",
    "[data-k]",
    "[data-k=\"1\"]",
    "[lang|=en]",
    "[dir=rtl]",
    ":hover",
    ":focus",
    ":checked",
    ":disabled",
    ":first-child",
    ":last-child",
    ":only-child",
    ":empty",
    ":nth-child(2n)",
    ":nth-child(odd of .a)",
    ":nth-last-child(1)",
    ":first-of-type",
    ":not(.a)",
    ":is(.b, .c)",
    ":where(#x, .d)",
    ":has(> .a)",
    ":has(.b)",
    ":has(+ .c)",
    ":root",
    ":lang(en)",
    ":dir(rtl)",
];
const RANDOM_SEED: u64 = 0x5eed;
const COMBINATORS: &[&str] = &[" ", " > ", " + ", " ~ "];
const DECLARATIONS: &[&str] = &[
    "color: red",
    "color: green",
    "color: inherit",
    "background-color: currentcolor",
    "display: none",
    "display: contents",
    "display: flex",
    "display: inline",
    "display: block",
    "font-size: 1.5em",
    "font-size: 20px",
    "font-size: larger",
    "font-size: 2rem",
    "line-height: 2",
    "line-height: normal",
    "margin-top: 1lh",
    "margin-top: 1em",
    "margin-bottom: 2rem",
    "width: calc(1px + 1em)",
    "width: calc(sibling-index() * 1px)",
    "height: calc(sibling-count() * 2px)",
    "margin-left: random(1px, 100px)",
    "margin-right: random(--r, 1px, 100px, 3px)",
    "padding-left: random(element-scoped, 1px, 100px)",
    "--a: 7px",
    "--b: var(--a)",
    "--c: inherit",
    "margin-left: var(--a, 3px)",
    "padding-top: var(--b, 1px)",
    "text-align: match-parent",
    "text-align: center",
    "z-index: 2",
    "position: absolute",
    "float: left",
    "direction: rtl",
    "margin-inline-start: 5px",
    "writing-mode: vertical-rl",
    "border-top: solid",
    "border-top-width: medium",
    "outline: auto",
    "opacity: 0.5",
    "visibility: hidden",
    "content: 'x'",
    "all: initial",
    "color: revert-layer",
    "font-family: monospace",
    "letter-spacing: 1ex",
];
const PSEUDOS: &[&str] = &["", "", "", "", "::before", "::after", "::selection", "::marker"];

pub struct Node {
    local: &'static str,
    parent: Option<usize>,
    children: Vec<usize>,
    attrs: Vec<(String, String)>,
    state: State,
    text: u32,
    inline: Option<String>,
    hints: Option<String>,
}

pub struct Doc {
    nodes: Vec<Node>,
    root: Option<usize>,
    sheets: Vec<(SheetId, String, String, bool)>,
    device: Device,
}

fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

fn index(n: NodeId) -> usize {
    (n.as_u64() & 0xffff_ffff) as usize
}

impl Host for Doc {
    fn document_element(&self) -> Option<NodeId> {
        self.root.map(id)
    }
    fn elements(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).map(id).collect()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let n = self.nodes.get(index(node))?;
        let get = |k: &str| n.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        Some(ElementFacts {
            namespace: HTML_NAMESPACE,
            local: n.local,
            id: get("id"),
            class: get("class"),
            attributes: n.attrs.iter().map(|(k, _)| ("", k.as_str())).collect(),
            state: n.state,
            text_children: n.text,
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes.get(index(node)).map(|n| n.children.iter().copied().map(id).collect()).unwrap_or_default()
    }
    fn attr(&self, node: NodeId, _namespace: Option<&str>, local: &str) -> Option<&str> {
        self.nodes.get(index(node))?.attrs.iter().find(|(k, _)| k == local).map(|(_, v)| v.as_str())
    }
}

struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
    has_on_subjects: bool,
}

impl Bytes<'_> {
    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
    fn below(&mut self, n: usize) -> usize {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b as usize % n.max(1)
    }
    fn pick<'s>(&mut self, items: &[&'s str]) -> &'s str {
        items[self.below(items.len())]
    }
}

impl Doc {
    fn in_document(&self, mut i: usize) -> bool {
        loop {
            if Some(i) == self.root {
                return true;
            }
            match self.nodes[i].parent {
                Some(p) => i = p,
                None => return false,
            }
        }
    }

    fn inside(&self, b: &mut Bytes) -> usize {
        let connected = self.connected();
        if b.below(8) == 0 || connected.is_empty() { b.below(self.nodes.len()) } else { connected[b.below(connected.len())] }
    }

    fn connected(&self) -> Vec<usize> {
        (0..self.nodes.len()).filter(|i| self.in_document(*i)).collect()
    }

    fn is_inside(&self, node: usize, ancestor: usize) -> bool {
        let mut cursor = Some(node);
        while let Some(c) = cursor {
            if c == ancestor {
                return true;
            }
            cursor = self.nodes[c].parent;
        }
        false
    }

    fn feed(&self, e: &mut Engine) {
        for (i, n) in self.nodes.iter().enumerate() {
            assert!(e.create(id(i), HTML_NAMESPACE, n.local).is_ok());
            for (k, v) in &n.attrs {
                assert!(e.attribute_changed(id(i), "", k, None, Some(v)).is_ok());
                match k.as_str() {
                    "id" => assert!(e.set_id(id(i), Some(v)).is_ok()),
                    "class" => assert!(e.set_classes(id(i), Some(v)).is_ok()),
                    _ => {}
                }
            }
            assert!(e.replace_state(id(i), n.state).is_ok());
            assert!(e.set_text_children(id(i), n.text).is_ok());
            assert!(e.set_inline_style(id(i), n.inline.as_deref()).is_ok());
            assert!(e.set_hints(id(i), n.hints.as_deref()).is_ok());
        }
        let mut stack: Vec<usize> = (0..self.nodes.len()).filter(|i| self.nodes[*i].parent.is_none()).collect();
        while let Some(p) = stack.pop() {
            for &c in &self.nodes[p].children {
                assert!(e.insert(id(c), id(p), None).is_ok());
                stack.push(c);
            }
        }
        assert!(e.set_document_element(self.root.map(id)).is_ok());
        e.set_device(self.device);
        for (_, text, media, disabled) in &self.sheets {
            if let Some(s) = e.add_sheet(text, Origin::Author, media, None) {
                e.set_sheet_disabled(s, *disabled);
            }
        }
    }

    fn selector(b: &mut Bytes) -> String {
        let mut s = String::new();
        let parts = b.below(3) + 1;
        for part in 0..parts {
            if part > 0 {
                s.push_str(b.pick(COMBINATORS));
            }
            for _ in 0..b.below(2) + 1 {
                let mut simple = b.pick(SELECTORS);
                if b.has_on_subjects && ((part + 1 < parts && simple.contains(":has")) || simple.contains(" of ")) {
                    simple = ".d";
                }
                s.push_str(simple);
            }
        }
        s.push_str(b.pick(PSEUDOS));
        s
    }

    fn block(b: &mut Bytes, max: usize) -> String {
        (0..b.below(max) + 1).map(|_| b.pick(DECLARATIONS)).collect::<Vec<_>>().join("; ")
    }

    fn sheet_text(b: &mut Bytes) -> String {
        let mut css = String::new();
        for _ in 0..b.below(4) + 1 {
            let rule = format!("{} {{ {} }}", Doc::selector(b), Doc::block(b, 3));
            let kind = b.below(8);
            match if b.has_on_subjects && (kind >= 6 || kind == 1) { 5 } else { kind } {
                6 => {
                    let inner = format!("{}{} {{ {} }}", b.pick(&["& ", "& > ", "& + ", "&", "&:hover", ".b &", ""]), Doc::selector(b), Doc::block(b, 2));
                    css.push_str(&format!("{} {{ {}; {inner} }} ", Doc::selector(b), Doc::block(b, 2)));
                }
                7 => css.push_str(&format!("@scope ({}) {{ {rule} }} ", b.pick(SELECTORS))),
                0 => css.push_str(&format!("@media (min-width: {}px) {{ {rule} }} ", b.below(3) * 400)),
                1 => css.push_str(&format!("@layer l{} {{ {rule} }} ", b.below(2))),
                2 => css.push_str(&format!("@supports (display: {}) {{ {rule} }} ", b.pick(&["grid", "bogus"]))),
                _ => css.push_str(&format!("{rule} ")),
            }
        }
        css
    }

    fn new_element(&mut self, e: &mut Engine, b: &mut Bytes) -> usize {
        let local = b.pick(TAGS);
        let i = self.nodes.len();
        self.nodes.push(Node { local, parent: None, children: vec![], attrs: vec![], state: State::empty(), text: 0, inline: None, hints: None });
        assert!(e.create(id(i), HTML_NAMESPACE, local).is_ok());
        i
    }

    fn attach(&mut self, e: &mut Engine, child: usize, parent: usize, b: &mut Bytes) {
        if self.nodes[child].parent.is_some() || self.is_inside(parent, child) {
            return;
        }
        let siblings = self.nodes[parent].children.len();
        let at = b.below(siblings + 1);
        let before = self.nodes[parent].children.get(at).copied();
        self.nodes[parent].children.insert(at, child);
        self.nodes[child].parent = Some(parent);
        assert!(e.insert(id(child), id(parent), before.map(id)).is_ok());
    }

    fn detach(&mut self, e: &mut Engine, child: usize) {
        if let Some(p) = self.nodes[child].parent.take() {
            self.nodes[p].children.retain(|c| *c != child);
            assert!(e.remove(id(child)).is_ok());
        }
    }

    fn set_attr(&mut self, e: &mut Engine, i: usize, name: &str, value: Option<String>) {
        let old = self.nodes[i].attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        self.nodes[i].attrs.retain(|(k, _)| k != name);
        if let Some(v) = &value {
            self.nodes[i].attrs.push((name.to_owned(), v.clone()));
        }
        assert!(e.attribute_changed(id(i), "", name, old.as_deref(), value.as_deref()).is_ok());
        match name {
            "id" => assert!(e.set_id(id(i), value.as_deref()).is_ok()),
            "class" => assert!(e.set_classes(id(i), value.as_deref()).is_ok()),
            _ => {}
        }
    }

    fn step(&mut self, e: &mut Engine, b: &mut Bytes) -> String {
        let any = |doc: &Doc, b: &mut Bytes| b.below(doc.nodes.len());
        match b.below(16) {
            0 | 1 => {
                let child = self.new_element(e, b);
                let parent = self.inside(b);
                if parent != child {
                    self.attach(e, child, parent, b);
                }
                format!("create {child} <{}> under {parent}", self.nodes[child].local)
            }
            2 => {
                let node = any(self, b);
                if Some(node) != self.root {
                    self.detach(e, node);
                }
                format!("remove {node}")
            }
            3 => {
                let node = any(self, b);
                let parent = self.inside(b);
                if Some(node) != self.root && !self.is_inside(parent, node) {
                    self.detach(e, node);
                    self.attach(e, node, parent, b);
                }
                format!("move {node} under {parent}")
            }
            4 => {
                let node = any(self, b);
                let classes: Vec<&str> = CLASSES.iter().copied().filter(|_| b.below(3) == 0).collect();
                let value = if classes.is_empty() && b.below(2) == 0 { None } else { Some(classes.join(" ")) };
                self.set_attr(e, node, "class", value.clone());
                format!("class of {node} = {value:?}")
            }
            5 => {
                let node = any(self, b);
                let value = if b.below(3) == 0 { None } else { Some(b.pick(IDS).to_owned()) };
                self.set_attr(e, node, "id", value.clone());
                format!("id of {node} = {value:?}")
            }
            6 => {
                let node = any(self, b);
                let (name, values) = ATTRS[b.below(ATTRS.len())];
                let value = if b.below(3) == 0 { None } else { Some(b.pick(values).to_owned()) };
                self.set_attr(e, node, name, value.clone());
                format!("{name} of {node} = {value:?}")
            }
            7 => {
                let node = any(self, b);
                let state = STATES[b.below(STATES.len())];
                let on = !self.nodes[node].state.contains(state);
                self.nodes[node].state.set(state, on);
                assert!(e.set_state(id(node), state, on).is_ok());
                format!("state {state:?} of {node} = {on}")
            }
            8 => {
                let node = any(self, b);
                self.nodes[node].text = b.below(3) as u32;
                assert!(e.set_text_children(id(node), self.nodes[node].text).is_ok());
                format!("text children of {node} = {}", self.nodes[node].text)
            }
            9 => {
                let node = any(self, b);
                let text = if b.below(3) == 0 { None } else { Some(Doc::block(b, 3)) };
                self.nodes[node].inline = text.clone();
                assert!(e.set_inline_style(id(node), text.as_deref()).is_ok());
                format!("style of {node} = {text:?}")
            }
            10 => {
                let node = any(self, b);
                let text = if b.below(2) == 0 { None } else { Some(b.pick(&["width: 10px", "text-align: center", "color: blue", "display: none"]).to_owned()) };
                self.nodes[node].hints = text.clone();
                assert!(e.set_hints(id(node), text.as_deref()).is_ok());
                format!("hints of {node} = {text:?}")
            }
            11 => {
                let text = Doc::sheet_text(b);
                let before = if self.sheets.is_empty() || b.below(2) == 0 { None } else { Some(b.below(self.sheets.len())) };
                let anchor = before.and_then(|i| self.sheets.get(i)).map(|s| s.0);
                if let Some(s) = e.add_sheet(&text, Origin::Author, "", anchor) {
                    let at = before.unwrap_or(self.sheets.len());
                    self.sheets.insert(at, (s, text.clone(), String::new(), false));
                }
                format!("add sheet before {before:?}: {text}")
            }
            12 if !self.sheets.is_empty() => {
                let at = b.below(self.sheets.len());
                let (s, ..) = self.sheets.remove(at);
                assert!(e.remove_sheet(s));
                format!("remove sheet {at}")
            }
            13 if !self.sheets.is_empty() => {
                let at = b.below(self.sheets.len());
                match b.below(3) {
                    0 => {
                        let text = Doc::sheet_text(b);
                        assert!(e.set_sheet_text(self.sheets[at].0, &text));
                        self.sheets[at].1 = text.clone();
                        format!("sheet {at} text = {text}")
                    }
                    1 => {
                        let media = b.pick(&["", "print", "(min-width: 500px)", "(prefers-color-scheme: dark)"]).to_owned();
                        assert!(e.set_sheet_media(self.sheets[at].0, &media));
                        self.sheets[at].2 = media.clone();
                        format!("sheet {at} media = {media}")
                    }
                    _ => {
                        self.sheets[at].3 = !self.sheets[at].3;
                        assert!(e.set_sheet_disabled(self.sheets[at].0, self.sheets[at].3));
                        format!("sheet {at} disabled = {}", self.sheets[at].3)
                    }
                }
            }
            14 => {
                self.device.width = (b.below(3) * 400 + 200) as f32;
                self.device.dark = b.below(2) == 0;
                e.set_device(self.device);
                format!("device width {} dark {}", self.device.width, self.device.dark)
            }
            _ => "nothing".to_owned(),
        }
    }
}

fn style_text(engine: &Engine, node: NodeId, pseudo: Option<Pseudo>) -> Option<String> {
    let style = match pseudo {
        Some(p) => engine.pseudo_style(node, p),
        None => engine.style(node),
    }?;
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

fn first_difference(a: &str, b: &str) -> String {
    a.split(';').zip(b.split(';')).find(|(x, y)| x != y).map(|(x, y)| format!("{x} vs from scratch {y}")).unwrap_or_default()
}

fn check(doc: &Doc, incremental: &mut Engine, b: &mut Bytes, log: &[String]) {
    let mut fresh = Engine::new();
    fresh.set_random_seed(RANDOM_SEED);
    fresh.set_shortcuts(false);
    doc.feed(&mut fresh);
    fresh.restyle(doc);
    for i in doc.connected() {
        for pseudo in [None, Some(Pseudo::Before), Some(Pseudo::After), Some(Pseudo::Selection)] {
            let ours = style_text(incremental, id(i), pseudo);
            let theirs = style_text(&fresh, id(i), pseudo);
            if ours != theirs {
                let what = match (&ours, &theirs) {
                    (Some(a), Some(b)) => first_difference(a, b),
                    _ => format!("style present {} vs from scratch {}", ours.is_some(), theirs.is_some()),
                };
                let mut chain = Vec::new();
                let mut cursor = Some(i);
                while let Some(c) = cursor {
                    let display = |e: &Engine| e.style(id(c)).map(|s| s.longhand_css(LonghandId::Display)).unwrap_or_else(|| "-".to_owned());
                    chain.push(format!("{c}:{} ours={} scratch={}", doc.nodes[c].local, display(incremental), display(&fresh)));
                    cursor = doc.nodes[c].parent;
                }
                let name = what.split(':').next().unwrap_or("").to_owned();
                let source = |e: &mut Engine| e.value_source(doc, id(i), pseudo, &name);
                let (ours_from, theirs_from) = (source(incremental), source(&mut fresh));
                let sheets: Vec<String> = doc.sheets.iter().map(|(_, t, m, d)| format!("[media {m:?} disabled {d}] {t}")).collect();
                let tree: Vec<String> =
                    (0..doc.nodes.len()).map(|n| format!("{n}<{}> parent {:?} {:?}", doc.nodes[n].local, doc.nodes[n].parent, doc.nodes[n].attrs)).collect();
                panic!(
                    "element {i} ({}) {pseudo:?}: {what}\nours from {ours_from:?}\nscratch from {theirs_from:?}\nancestors: {}\nsheets:\n{}\ntree:\n{}\nsteps:\n{}",
                    doc.nodes[i].local,
                    chain.join(" < "),
                    sheets.join("\n"),
                    tree.join("\n"),
                    log.join("\n")
                );
            }
        }
    }
    if doc.nodes.is_empty() {
        return;
    }
    let node = id(b.below(doc.nodes.len()));
    let undisplayed = |e: &mut Engine| e.style_of_undisplayed(doc, node).map(|s| LonghandId::ALL.map(|l| s.longhand_css(l)).join(";"));
    assert_eq!(undisplayed(incremental), undisplayed(&mut fresh), "style_of_undisplayed of {node:?}\nsteps:\n{}", log.join("\n"));
    let marker = |e: &mut Engine| e.pseudo_style_of(doc, node, Pseudo::Marker).map(|s| s.longhand_css(LonghandId::Color));
    assert_eq!(marker(incremental), marker(&mut fresh), "::marker of {node:?}\nsteps:\n{}", log.join("\n"));
    let long = LonghandId::ALL[b.below(LonghandId::ALL.len())].name();
    let source = |e: &mut Engine| -> Option<ValueSource> { e.value_source(doc, node, None, long) };
    let (a, f) = (source(incremental), source(&mut fresh));
    let comparable = |s: &Option<ValueSource>| match s {
        Some(ValueSource::Rule(r)) => Some(format!("rule {} {} {:?} {}", r.selector, r.value, r.conditions, r.important)),
        other => other.as_ref().map(|o| format!("{o:?}")),
    };
    assert_eq!(comparable(&a), comparable(&f), "value_source of {long} on {node:?}\nsteps:\n{}", log.join("\n"));
}

pub fn incremental(data: &[u8]) {
    let mut b = Bytes { data, at: 0, has_on_subjects: data.first().is_some_and(|x| x % 2 == 0) };
    let mut doc = Doc { nodes: vec![], root: None, sheets: vec![], device: Device::default() };
    let mut engine = Engine::new();
    engine.set_random_seed(RANDOM_SEED);
    let html = doc.new_element(&mut engine, &mut Bytes { data: &[0], at: 0, has_on_subjects: false });
    doc.nodes[html].local = "div";
    doc.root = Some(html);
    assert!(engine.set_document_element(Some(id(html))).is_ok());
    engine.set_device(doc.device);
    for _ in 0..b.below(10) + 8 {
        let child = doc.new_element(&mut engine, &mut b);
        let parent = doc.inside(&mut b);
        doc.attach(&mut engine, child, parent, &mut b);
        let classes: Vec<&str> = CLASSES.iter().copied().filter(|_| b.below(3) == 0).collect();
        doc.set_attr(&mut engine, child, "class", Some(classes.join(" ")));
    }
    for _ in 0..2 {
        let text = Doc::sheet_text(&mut b);
        if let Some(s) = engine.add_sheet(&text, Origin::Author, "", None) {
            doc.sheets.push((s, text, String::new(), false));
        }
    }
    let mut log = Vec::new();
    let mut steps = 0;
    while !b.done() && steps < 200 {
        steps += 1;
        let before = b.at;
        if b.below(4) == 0 {
            engine.restyle(&doc);
            log.push("restyle".to_owned());
            check(&doc, &mut engine, &mut b, &log);
            continue;
        }
        let what = doc.step(&mut engine, &mut b);
        log.push(format!("byte {before}: {what}"));
    }
    engine.restyle(&doc);
    check(&doc, &mut engine, &mut b, &log);
    if std::env::var_os("INC_STATS").is_some() {
        let styled = doc.connected().len();
        eprintln!(
            "STATS nodes {} connected {} sheets {} steps {} restyles {} full {} marked {} elements {}",
            doc.nodes.len(),
            styled,
            doc.sheets.len(),
            steps,
            log.iter().filter(|l| *l == "restyle").count(),
            engine.restyle_stats().full,
            engine.restyle_stats().marked,
            engine.restyle_stats().elements
        );
    }
}
