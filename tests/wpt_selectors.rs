#![cfg(test)]

use std::borrow::Cow;
use std::cell::{Ref, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;

use acss::{ElementFacts, Engine, HTML_NAMESPACE, Host, NodeId, State};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, ParseOpts, QualName, parse_document};

#[derive(Clone)]
struct RawNode {
    name: QualName,
    element: bool,
    attrs: Vec<(String, String, String)>,
    text: Option<String>,
    parent: Option<usize>,
    children: Vec<usize>,
    template: Option<usize>,
}

struct Sink {
    nodes: RefCell<Vec<RawNode>>,
}

impl Sink {
    fn push(&self, node: RawNode) -> usize {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(node);
        nodes.len() - 1
    }

    fn plain(&self, text: Option<String>) -> usize {
        self.push(RawNode {
            name: QualName::new(None, "".into(), "".into()),
            element: false,
            attrs: vec![],
            text,
            parent: None,
            children: vec![],
            template: None,
        })
    }

    fn detach(&self, node: usize) {
        let mut nodes = self.nodes.borrow_mut();
        if let Some(parent) = nodes[node].parent.take() {
            nodes[parent].children.retain(|c| *c != node);
        }
    }

    fn insert(&self, parent: usize, index: Option<usize>, child: NodeOrText<usize>) {
        let id = match child {
            NodeOrText::AppendNode(n) => n,
            NodeOrText::AppendText(text) => {
                let last = {
                    let nodes = self.nodes.borrow();
                    let at = index.unwrap_or(nodes[parent].children.len());
                    at.checked_sub(1).and_then(|i| nodes[parent].children.get(i).copied()).filter(|c| nodes[*c].text.is_some() && !nodes[*c].element)
                };
                if let Some(prev) = last {
                    self.nodes.borrow_mut()[prev].text.as_mut().unwrap().push_str(&text);
                    return;
                }
                self.plain(Some(text.to_string()))
            }
        };
        self.detach(id);
        let mut nodes = self.nodes.borrow_mut();
        nodes[id].parent = Some(parent);
        let at = index.unwrap_or(nodes[parent].children.len());
        nodes[parent].children.insert(at, id);
    }
}

impl TreeSink for Sink {
    type Handle = usize;
    type Output = Vec<RawNode>;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Vec<RawNode> {
        self.nodes.into_inner()
    }
    fn parse_error(&self, _: Cow<'static, str>) {}
    fn get_document(&self) -> usize {
        0
    }
    fn elem_name<'a>(&'a self, target: &'a usize) -> Ref<'a, QualName> {
        Ref::map(self.nodes.borrow(), |n| &n[*target].name)
    }
    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> usize {
        let template = if flags.template { Some(self.plain(None)) } else { None };
        let attrs = attrs.into_iter().map(|a| (a.name.ns.to_string(), a.name.local.to_string(), a.value.to_string())).collect();
        self.push(RawNode { name, element: true, attrs, text: None, parent: None, children: vec![], template })
    }
    fn create_comment(&self, _: StrTendril) -> usize {
        self.plain(None)
    }
    fn create_pi(&self, _: StrTendril, _: StrTendril) -> usize {
        self.plain(None)
    }
    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        self.insert(*parent, None, child);
    }
    fn append_based_on_parent_node(&self, element: &usize, prev: &usize, child: NodeOrText<usize>) {
        if self.nodes.borrow()[*element].parent.is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev, child);
        }
    }
    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}
    fn get_template_contents(&self, target: &usize) -> usize {
        self.nodes.borrow()[*target].template.unwrap_or(*target)
    }
    fn same_node(&self, x: &usize, y: &usize) -> bool {
        x == y
    }
    fn set_quirks_mode(&self, _: QuirksMode) {}
    fn append_before_sibling(&self, sibling: &usize, child: NodeOrText<usize>) {
        let (parent, index) = {
            let nodes = self.nodes.borrow();
            let parent = nodes[*sibling].parent.unwrap();
            (parent, nodes[parent].children.iter().position(|c| c == sibling).unwrap())
        };
        self.insert(parent, Some(index), child);
    }
    fn add_attrs_if_missing(&self, target: &usize, attrs: Vec<Attribute>) {
        let mut nodes = self.nodes.borrow_mut();
        for a in attrs {
            let (ns, local) = (a.name.ns.to_string(), a.name.local.to_string());
            if !nodes[*target].attrs.iter().any(|(n, l, _)| *n == ns && *l == local) {
                nodes[*target].attrs.push((ns, local, a.value.to_string()));
            }
        }
    }
    fn remove_from_parent(&self, target: &usize) {
        self.detach(*target);
    }
    fn reparent_children(&self, node: &usize, new_parent: &usize) {
        let kids = std::mem::take(&mut self.nodes.borrow_mut()[*node].children);
        for k in kids {
            self.nodes.borrow_mut()[k].parent = None;
            self.append(new_parent, NodeOrText::AppendNode(k));
        }
    }
}

#[derive(Clone)]
struct Node {
    element: bool,
    ns: String,
    local: String,
    attrs: Vec<(String, String, String)>,
    text: String,
    parent: Option<usize>,
    children: Vec<usize>,
    state: State,
}

struct Dom {
    nodes: Vec<Node>,
    document: usize,
    engine: Engine,
}

fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

fn index(n: NodeId) -> usize {
    (n.as_u64() & 0xffff_ffff) as usize
}

impl Dom {
    fn load(raw: Vec<RawNode>) -> Dom {
        let nodes = raw
            .iter()
            .map(|r| Node {
                element: r.element,
                ns: r.name.ns.to_string(),
                local: r.name.local.to_string(),
                attrs: r.attrs.clone(),
                text: r.text.clone().unwrap_or_default(),
                parent: None,
                children: vec![],
                state: State::empty(),
            })
            .collect();
        let mut dom = Dom { nodes, document: 0, engine: Engine::new() };
        for (i, node) in raw.iter().enumerate() {
            if node.element {
                dom.created(i);
            }
        }
        let mut stack = vec![0usize];
        while let Some(parent) = stack.pop() {
            for &child in &raw[parent].children {
                dom.append(parent, child);
                stack.push(child);
            }
            if let Some(t) = raw[parent].template {
                stack.push(t);
                for &child in &raw[t].children {
                    dom.append(t, child);
                    stack.push(child);
                }
            }
        }
        dom
    }

    fn is_element(&self, i: usize) -> bool {
        self.nodes.get(i).is_some_and(|n| n.element)
    }

    fn attr_value(&self, i: usize, ns: &str, local: &str) -> Option<&str> {
        self.nodes[i].attrs.iter().find(|(n, l, _)| n == ns && l == local).map(|(_, _, v)| v.as_str())
    }

    fn created(&mut self, i: usize) {
        let n = self.nodes[i].clone();
        self.engine.create(id(i), &n.ns, &n.local).unwrap();
        for (ns, local, value) in &n.attrs {
            self.engine.attribute_changed(id(i), ns, local, None, Some(value)).unwrap();
        }
        let dom_id = self.attr_value(i, "", "id").map(str::to_owned);
        let class = self.attr_value(i, "", "class").map(str::to_owned);
        self.engine.set_id(id(i), dom_id.as_deref()).unwrap();
        self.engine.set_classes(id(i), class.as_deref()).unwrap();
    }

    fn text_count(&self, i: usize) -> u32 {
        self.nodes[i].children.iter().filter(|c| !self.nodes[**c].element && !self.nodes[**c].text.is_empty()).count() as u32
    }

    fn append(&mut self, parent: usize, child: usize) {
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
        if self.is_element(child) {
            if self.is_element(parent) {
                self.engine.insert(id(child), id(parent), None).unwrap();
            } else if parent == self.document {
                self.engine.set_document_element(Some(id(child))).unwrap();
            }
        } else if self.is_element(parent) {
            let count = self.text_count(parent);
            self.engine.set_text_children(id(parent), count).unwrap();
        }
    }

    fn create(&mut self, ns: &str, local: &str) -> usize {
        self.nodes.push(Node {
            element: true,
            ns: ns.into(),
            local: local.into(),
            attrs: vec![],
            text: String::new(),
            parent: None,
            children: vec![],
            state: State::empty(),
        });
        let i = self.nodes.len() - 1;
        self.created(i);
        i
    }

    fn fragment(&mut self) -> usize {
        self.nodes.push(Node {
            element: false,
            ns: String::new(),
            local: String::new(),
            attrs: vec![],
            text: String::new(),
            parent: None,
            children: vec![],
            state: State::empty(),
        });
        self.nodes.len() - 1
    }

    fn set_attr(&mut self, i: usize, ns: &str, local: &str, value: &str) {
        let attrs = &mut self.nodes[i].attrs;
        attrs.retain(|(n, l, _)| !(n == ns && l == local));
        attrs.push((ns.into(), local.into(), value.into()));
        self.engine.attribute_changed(id(i), ns, local, None, Some(value)).unwrap();
        if ns.is_empty() && local == "id" {
            self.engine.set_id(id(i), Some(value)).unwrap();
        }
        if ns.is_empty() && local == "class" {
            self.engine.set_classes(id(i), Some(value)).unwrap();
        }
    }

    fn set_state(&mut self, i: usize, state: State) {
        self.nodes[i].state = state;
        self.engine.replace_state(id(i), state).unwrap();
    }

    fn clone_tree(&mut self, i: usize) -> usize {
        let mut copy = self.nodes[i].clone();
        copy.parent = None;
        copy.children = vec![];
        let kids = self.nodes[i].children.clone();
        self.nodes.push(copy);
        let new = self.nodes.len() - 1;
        if self.nodes[new].element {
            self.created(new);
            let mut state = self.nodes[new].state;
            state.set(State::TARGET, false);
            self.set_state(new, state);
        }
        for k in kids {
            let c = self.clone_tree(k);
            self.append(new, c);
        }
        new
    }

    fn descendants(&self, i: usize, out: &mut Vec<usize>) {
        for &c in &self.nodes[i].children {
            out.push(c);
            self.descendants(c, out);
        }
    }

    fn by_id(&self, i: usize, wanted: &str) -> Option<usize> {
        let mut all = vec![i];
        self.descendants(i, &mut all);
        all.into_iter().find(|n| self.is_element(*n) && self.attr_value(*n, "", "id") == Some(wanted))
    }

    fn element_children(&self, i: usize) -> Vec<NodeId> {
        self.nodes[i].children.iter().copied().filter(|c| self.is_element(*c)).map(id).collect()
    }

    fn html_states(&mut self, root: usize) {
        let mut all = vec![root];
        self.descendants(root, &mut all);
        for i in all {
            if !self.is_element(i) || self.nodes[i].ns != HTML_NAMESPACE {
                continue;
            }
            let local = self.nodes[i].local.clone();
            let has = |d: &Dom, a: &str| d.attr_value(i, "", a).is_some();
            let mut state = State::empty();
            if matches!(local.as_str(), "a" | "area") && has(self, "href") {
                state = state.union(State::LINK);
            }
            if (local == "input"
                && has(self, "checked")
                && matches!(self.attr_value(i, "", "type"), Some(t) if t.eq_ignore_ascii_case("checkbox") || t.eq_ignore_ascii_case("radio")))
                || (local == "option" && has(self, "selected"))
            {
                state = state.union(State::CHECKED);
            }
            if matches!(local.as_str(), "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset") {
                state = state.union(if has(self, "disabled") || self.in_disabled_fieldset(i) { State::DISABLED } else { State::ENABLED });
            }
            self.set_state(i, state);
        }
    }

    fn in_disabled_fieldset(&self, i: usize) -> bool {
        let mut child = i;
        let mut cursor = self.nodes[i].parent;
        while let Some(p) = cursor {
            if self.is_element(p) && self.nodes[p].local == "fieldset" && self.attr_value(p, "", "disabled").is_some() {
                let first_legend = self.nodes[p].children.iter().copied().find(|c| self.is_element(*c) && self.nodes[*c].local == "legend");
                return first_legend != Some(child);
            }
            child = p;
            cursor = self.nodes[p].parent;
        }
        false
    }
}

impl Host for Dom {
    fn document_element(&self) -> Option<NodeId> {
        self.nodes[self.document].children.iter().copied().find(|c| self.is_element(*c)).map(id)
    }
    fn elements(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).filter(|i| self.is_element(*i)).map(id).collect()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let i = index(node);
        let n = self.nodes.get(i).filter(|n| n.element)?;
        Some(ElementFacts {
            namespace: &n.ns,
            local: &n.local,
            id: self.attr_value(i, "", "id"),
            class: self.attr_value(i, "", "class"),
            attributes: n.attrs.iter().map(|(ns, l, _)| (ns.as_str(), l.as_str())).collect(),
            state: n.state,
            text_children: self.text_count(i),
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.element_children(index(node))
    }
    fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str> {
        self.nodes.get(index(node))?.attrs.iter().find(|(n, l, _)| l == local && namespace.is_none_or(|w| w == n)).map(|(_, _, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
enum Value {
    Str(String),
    Num(i64),
    Arr(Vec<Value>),
    Obj(BTreeMap<String, Value>),
}

struct Js<'a> {
    s: &'a [u8],
    i: usize,
}

impl Js<'_> {
    fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && (self.s[self.i] as char).is_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                self.i += 2;
                while !self.s[self.i..].starts_with(b"*/") {
                    self.i += 1;
                }
                self.i += 2;
            } else {
                return;
            }
        }
    }

    fn value(&mut self) -> Value {
        self.skip();
        match self.s[self.i] {
            b'[' => {
                self.i += 1;
                let mut items = vec![];
                loop {
                    self.skip();
                    if self.s[self.i] == b']' {
                        self.i += 1;
                        return Value::Arr(items);
                    }
                    items.push(self.value());
                    self.skip();
                    if self.s[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut map = BTreeMap::new();
                loop {
                    self.skip();
                    if self.s[self.i] == b'}' {
                        self.i += 1;
                        return Value::Obj(map);
                    }
                    let start = self.i;
                    while self.s[self.i] != b':' {
                        self.i += 1;
                    }
                    let key = std::str::from_utf8(&self.s[start..self.i]).unwrap().trim().to_owned();
                    self.i += 1;
                    let v = self.value();
                    map.insert(key, v);
                    self.skip();
                    if self.s[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'"' | b'\'' => {
                let quote = self.s[self.i];
                self.i += 1;
                let mut out = Vec::new();
                while self.s[self.i] != quote {
                    if self.s[self.i] == b'\\' {
                        self.i += 1;
                        match self.s[self.i] {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'f' => out.push(0x0c),
                            b'v' => out.push(0x0b),
                            b'b' => out.push(0x08),
                            b'0' => out.push(0),
                            b'u' => {
                                let hex = std::str::from_utf8(&self.s[self.i + 1..self.i + 5]).unwrap();
                                let c = char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap();
                                out.extend(c.to_string().as_bytes());
                                self.i += 4;
                            }
                            other => out.push(other),
                        }
                    } else {
                        out.push(self.s[self.i]);
                    }
                    self.i += 1;
                }
                self.i += 1;
                Value::Str(String::from_utf8(out).unwrap())
            }
            _ => {
                let mut total = 0;
                loop {
                    self.skip();
                    let start = self.i;
                    while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
                        self.i += 1;
                    }
                    let word = std::str::from_utf8(&self.s[start..self.i]).unwrap();
                    total |= match word {
                        "TEST_QSA" => 0x01,
                        "TEST_FIND" => 0x04,
                        "TEST_MATCH" => 0x10,
                        n => n.parse::<i64>().unwrap_or_else(|_| panic!("unexpected `{n}`")),
                    };
                    self.skip();
                    if self.s[self.i] == b'|' {
                        self.i += 1;
                    } else {
                        return Value::Num(total);
                    }
                }
            }
        }
    }
}

fn array(source: &str, name: &str) -> Vec<Value> {
    let start = source.find(&format!("var {name} = [")).unwrap() + format!("var {name} = ").len();
    let mut js = Js { s: source.as_bytes(), i: start };
    match js.value() {
        Value::Arr(items) => items,
        _ => panic!(),
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Obj(m) => m.get(key),
        _ => None,
    }
}

fn string(v: &Value, key: &str) -> String {
    match field(v, key) {
        Some(Value::Str(s)) => s.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    match field(v, key) {
        Some(Value::Arr(items)) => items.iter().map(|i| if let Value::Str(s) = i { s.clone() } else { panic!() }).collect(),
        None => vec![],
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
#[ignore = "needs a WPT checkout: WPT_DIR=<wpt> cargo test --test wpt_selectors -- --ignored --nocapture"]
fn wpt_parentnode_query_selector_all() {
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let dir = wpt.join("dom/nodes");
    let content = std::fs::read_to_string(dir.join("ParentNode-querySelector-All-content.html")).unwrap();
    let selectors = std::fs::read_to_string(dir.join("selectors.js")).unwrap();

    let sink = Sink { nodes: RefCell::new(vec![]) };
    sink.plain(None);
    let raw = parse_document(sink, ParseOpts::default()).one(content);
    let mut dom = Dom::load(raw);
    let html = dom.document_element().map(index).unwrap();
    dom.html_states(html);
    let target = dom.by_id(html, "target").unwrap();
    let s = dom.nodes[target].state.union(State::TARGET);
    dom.set_state(target, s);

    let element = dom.by_id(html, "root").unwrap();
    for name in ["null", "undefined"] {
        let n = dom.create(HTML_NAMESPACE, name);
        dom.append(element, n);
    }
    for prefix in ["any-namespace", "no-namespace"] {
        let holder = dom.create(HTML_NAMESPACE, "div");
        dom.set_attr(holder, "", "id", prefix);
        for (k, ns) in [HTML_NAMESPACE, HTML_NAMESPACE, "", "http://www.example.org/ns"].iter().enumerate() {
            let d = dom.create(ns, "div");
            dom.set_attr(d, "", "id", &format!("{prefix}-div{}", k + 1));
            dom.append(holder, d);
        }
        dom.append(element, holder);
    }
    let span = dom.by_id(html, "attr-presence-i1").unwrap();
    dom.set_attr(span, "http://www.example.org/ns", "title", "");

    let out_of_scope = dom.clone_tree(element);
    let mut all = vec![out_of_scope];
    dom.descendants(out_of_scope, &mut all);
    for i in all {
        if dom.is_element(i) {
            dom.set_attr(i, "", "data-clone", "");
        }
    }
    let detached = dom.clone_tree(element);
    let fragment = dom.fragment();
    let fragment_root = dom.clone_tree(element);
    dom.append(fragment, fragment_root);

    let invalid = array(&selectors, "invalidSelectors");
    let valid = array(&selectors, "validSelectors");
    let (mut invalid_ok, mut valid_ok, mut valid_run) = (0, 0, 0);
    let mut failed = Vec::new();

    for s in &invalid {
        let q = string(s, "selector");
        if dom.engine.selector_text(&q).is_err() {
            invalid_ok += 1;
        } else {
            failed.push(format!("invalid accepted: {q:?}"));
        }
    }

    let body = dom.by_id(html, "body").unwrap();
    for (context, kind) in [("Document", "document"), ("Detached Element", "detached"), ("Fragment", "fragment"), ("In-document Element", "element")] {
        if kind == "element" {
            dom.append(body, out_of_scope);
        }
        let (roots, scope) = match kind {
            "document" => (vec![id(html)], None),
            "detached" => (dom.element_children(detached), Some(id(detached))),
            "fragment" => (vec![id(fragment_root)], None),
            _ => (dom.element_children(element), Some(id(element))),
        };
        for s in &valid {
            let exclude = strings(s, "exclude");
            let test_type = match field(s, "testType") {
                Some(Value::Num(n)) => *n,
                _ => 0,
            };
            if exclude.iter().any(|e| e == kind || e == "html") || test_type & 0x01 == 0 {
                continue;
            }
            let q = string(s, "selector");
            let expect = strings(s, "expect");
            valid_run += 1;
            let mut engine = std::mem::take(&mut dom.engine);
            let result = engine.query_all(&dom, &roots, scope, &q);
            dom.engine = engine;
            let got = match result {
                Ok(found) => found,
                Err(_) => {
                    failed.push(format!("{context}: {q:?} rejected as invalid"));
                    continue;
                }
            };
            let ids: Vec<String> = got.iter().map(|n| dom.attr_value(index(*n), "", "id").unwrap_or("<no id>").to_owned()).collect();
            let clean = got.iter().all(|n| dom.attr_value(index(*n), "", "data-clone").is_none());
            if ids == expect && clean {
                valid_ok += 1;
            } else {
                failed.push(format!("{context}: {q:?}\n    expected {expect:?}\n    got      {ids:?}{}", if clean { "" } else { " (clones)" }));
            }
        }
    }
    println!("invalid selectors rejected: {invalid_ok} of {}; valid selector cases (4 contexts) right: {valid_ok} of {valid_run}", invalid.len());
    for f in &failed {
        println!("FAIL {f}");
    }
    assert!(failed.is_empty(), "{} failures", failed.len());
}
