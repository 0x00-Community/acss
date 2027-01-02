use std::collections::HashMap;

use crate::{ElementFacts, Engine, Error, Field, HTML_NAMESPACE, Host, NodeId, State};

pub(crate) fn invariant_broken(what: &str) {
    panic!("acss invariant broken: {what}");
}

pub(crate) const SVG: &str = "http://www.w3.org/2000/svg";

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
    font_metrics: bool,
    xml: std::collections::HashSet<u64>,
    sizes: HashMap<u64, (f32, f32)>,
    states: HashMap<u64, crate::ScrollState>,
    shadow: HashMap<u64, Vec<NodeId>>,
    assigned: HashMap<u64, Vec<NodeId>>,
    scrolls: HashMap<u64, crate::ScrollGeometry>,
    sticky: HashMap<u64, Vec<crate::StickyRoom>>,
    language: Option<String>,
    boxes: HashMap<(u64, u64), [f32; 4]>,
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
    fn font_metrics(&self, face: &crate::FontFace, size: f32) -> Option<crate::FontMetrics> {
        let size = match face.size_adjust {
            Some(("ex-height", ratio)) => size * ratio / 0.4,
            _ => size,
        };
        let wide = face.family.is_monospace();
        self.font_metrics.then_some(crate::FontMetrics {
            line_spacing: Some(size * if wide { 1.5 } else { 1.25 }),
            x_height: Some(size * 0.4),
            zero_advance: Some(size * if wide { 0.75 } else { 0.6 }),
            cap_height: None,
            ic_width: Some(size * if face.weight >= 700.0 { 1.25 } else { 1.0 }),
            zero_height: Some(size * 1.5),
            ic_height: Some(size * 2.0),
            script_scales: None,
        })
    }

    fn document_element(&self) -> Option<NodeId> {
        self.document
    }

    fn scroll_state(&self, node: NodeId) -> crate::ScrollState {
        self.states.get(&node.as_u64()).copied().unwrap_or_default()
    }

    fn container_size(&self, node: NodeId) -> Option<(f32, f32)> {
        self.sizes.get(&node.as_u64()).copied()
    }

    fn in_xml_document(&self, node: NodeId) -> bool {
        self.xml.contains(&node.as_u64())
    }

    fn shadow_children(&self, host: NodeId) -> Option<Vec<NodeId>> {
        self.shadow.get(&host.as_u64()).cloned()
    }

    fn assigned(&self, slot: NodeId) -> Option<Vec<NodeId>> {
        self.assigned.get(&slot.as_u64()).cloned()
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
        n.attributes.iter().find(|(ns, l, _)| l == local && namespace.map_or(ns != crate::CUSTOM_STATES, |want| want == ns)).map(|(_, _, v)| v.as_str())
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes.get(&node.as_u64()).map(|n| n.children.iter().copied().filter(|c| self.is_element(*c)).collect()).unwrap_or_default()
    }

    fn default_language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    fn auto_direction(&self, node: NodeId) -> Option<crate::properties::keywords::Direction> {
        self.first_strong(node)
    }

    fn sticky_in_scroller(&self, subject: NodeId, _scroller: NodeId, vertical: bool) -> Vec<crate::StickyRoom> {
        self.sticky.get(&subject.as_u64()).filter(|_| vertical).cloned().unwrap_or_default()
    }
    fn scroll_geometry(&self, scroller: NodeId) -> Option<crate::ScrollGeometry> {
        self.scrolls.get(&scroller.as_u64()).copied()
    }

    fn box_in_scroller(&self, subject: NodeId, scroller: NodeId) -> Option<[f32; 4]> {
        self.boxes.get(&(subject.as_u64(), scroller.as_u64())).copied()
    }
}

impl Dom {
    fn first_strong(&self, node: NodeId) -> Option<crate::properties::keywords::Direction> {
        use crate::properties::keywords::Direction;
        let n = self.node(node);
        if !n.element {
            let strong = n.text.chars().find(|c| c.is_alphabetic())?;
            return Some(if matches!(u32::from(strong), 0x0590..=0x08FF) { Direction::Rtl } else { Direction::Ltr });
        }
        n.children
            .iter()
            .filter(|c| !self.is_element(**c) || (self.attr(**c, "dir").is_none() && self.node(**c).local != "bdi"))
            .find_map(|c| self.first_strong(*c))
    }
}

pub(crate) type Spec<'a> = (&'a str, Option<usize>, &'a [(&'a str, &'a str)]);

struct Page {
    dom: Dom,
    engine: Engine,
}

fn page_of(css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(spec);
    (p, ids)
}

fn specified(property: &str, value: &str) -> String {
    let mut block = crate::properties::DeclarationBlock::default();
    block.set_property(property, value, "");
    block.property_value(property)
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

    fn append_shadow(&mut self, host: NodeId, child: NodeId) {
        self.dom.node_mut(child).parent = Some(host);
        self.dom.shadow.entry(host.as_u64()).or_default().push(child);
        self.engine.insert_shadow(child, host, None).unwrap();
    }

    fn assign(&mut self, slot: NodeId, nodes: Option<&[NodeId]>) {
        match nodes {
            Some(nodes) => _ = self.dom.assigned.insert(slot.as_u64(), nodes.to_vec()),
            None => _ = self.dom.assigned.remove(&slot.as_u64()),
        }
        self.engine.set_assigned(slot, nodes).unwrap();
    }

    fn append(&mut self, parent: NodeId, child: NodeId) {
        let index = self.dom.node(parent).children.len();
        self.insert(parent, child, index);
    }

    fn detach(&mut self, child: NodeId) {
        self.take_out(child, false);
    }

    fn take_out(&mut self, child: NodeId, lifted: bool) {
        let Some(parent) = self.dom.node(child).parent else { return };
        self.dom.assigned.values_mut().for_each(|list| list.retain(|c| *c != child));
        if let Some(list) = self.dom.shadow.get_mut(&parent.as_u64()) {
            list.retain(|c| *c != child);
        }
        if self.dom.is_element(child) && self.dom.is_element(parent) {
            if lifted { self.engine.lift(child).unwrap() } else { self.engine.remove(child).unwrap() }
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

    fn set_attr_ns(&mut self, node: NodeId, namespace: &str, name: &str, value: Option<&str>) {
        let attributes = &mut self.dom.node_mut(node).attributes;
        attributes.retain(|(ns, local, _)| !(ns == namespace && local == name));
        attributes.extend(value.map(|v| (namespace.into(), name.into(), v.into())));
        self.engine.attribute_changed(node, namespace, name, None, value).unwrap();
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

    fn value(&mut self, node: NodeId, property: &str) -> String {
        self.engine.restyle(&self.dom);
        self.engine.computed_value(&self.dom, node, property).unwrap_or_else(|| panic!("no value for {property}"))
    }

    fn sheet(&mut self, css: &str) -> crate::SheetId {
        self.engine.add_sheet(css, crate::Origin::Author, "", None).unwrap()
    }

    fn tree(&mut self, spec: &[Spec]) -> Vec<NodeId> {
        let mut ids = Vec::new();
        for (local, parent, attrs) in spec {
            let id = self.element(local);
            for (k, v) in *attrs {
                self.set_attr(id, k, Some(v));
            }
            match parent {
                Some(p) => {
                    let parent = ids[*p];
                    self.append(parent, id);
                }
                None => self.set_root(Some(id)),
            }
            ids.push(id);
        }
        ids
    }

    fn assert_clean(&self) {
        let audit = self.engine.audit(&self.dom);
        assert_eq!(audit.mismatches, 0, "{audit:?}");
        assert_eq!(audit.elements, self.engine.len());
    }
}

mod anchoring;
mod conditional;
mod controls;
mod counters;
mod cssom;
mod document_settings;
mod font_rules;
mod functions;
pub(crate) mod growth;
mod keyframes;
mod math;
mod media;
mod nth_of;
mod page_schemes;
mod props;
mod scroll_parts;
mod shadow;
mod sheets;
mod starting;
mod style_queries;
mod svg_effects;
mod timelines;
mod values;
mod view_transitions;
mod webkit;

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
fn destroying_a_tall_detached_tree_from_the_top_takes_linear_time() {
    growth::assert_linear(60_000, |depth| {
        let mut page = Page::new();
        let mut top = page.element("div");
        for _ in 1..depth {
            let parent = page.element("div");
            page.append(parent, top);
            top = parent;
        }
        let (took, ()) = growth::timed(|| page.drop_subtree(top));
        assert_eq!(page.engine.len(), 0);
        took
    });
}

#[test]
fn destroying_a_connected_parent_still_takes_its_subtree_out_of_the_document() {
    let mut page = Page::new();
    let root = page.element("html");
    page.set_root(Some(root));
    let parent = page.element("div");
    let child = page.element("span");
    let leaf = page.element("i");
    page.append(root, parent);
    page.append(parent, child);
    page.append(child, leaf);
    page.sheet("i { color: red }");
    assert_eq!(page.value(leaf, "color"), "rgb(255, 0, 0)");
    page.engine.destroy(parent).unwrap();
    assert!(!page.engine.is_in_document(child) && !page.engine.is_in_document(leaf));
    assert!(page.engine.style(leaf).is_none());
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
    growth::assert_linear(7500, |width| {
        let mut page = Page::new();
        let root = page.element("ul");
        page.set_root(Some(root));
        for _ in 0..width {
            let li = page.element("li");
            page.append(root, li);
        }
        let (took, ()) = growth::timed(|| {
            page.assert_clean();
            page.engine.rebuild(&page.dom);
            page.assert_clean();
        });
        took
    });
}

fn emptied_and_filled(css: &str, count: usize) -> std::time::Duration {
    let mut page = Page::new();
    page.sheet(css);
    let root = page.element("ul");
    page.set_root(Some(root));
    let fill = |page: &mut Page| -> Vec<NodeId> {
        let items: Vec<NodeId> = (0..count).map(|_| page.element("li")).collect();
        items.iter().for_each(|li| page.append(root, *li));
        items
    };
    let old = fill(&mut page);
    page.engine.restyle(&page.dom);
    let (emptied, ()) = growth::timed(|| old.iter().for_each(|li| page.engine.remove(*li).unwrap()));
    page.dom.node_mut(root).children.clear();
    old.iter().for_each(|li| page.dom.node_mut(*li).parent = None);
    let (filled, new) = growth::timed(|| {
        let new = fill(&mut page);
        page.engine.restyle(&page.dom);
        new
    });
    page.assert_clean();
    assert_eq!(page.value(new[1], "color"), "rgb(0, 128, 0)");
    emptied + filled
}

#[test]
fn a_list_whose_items_look_at_their_places_is_emptied_and_filled_in_linear_time() {
    for css in ["li { color: grey } li:nth-child(even) { color: green }", "li { color: grey } li ~ li { color: green }"] {
        growth::assert_linear(2000, |count| emptied_and_filled(css, count));
    }
}

#[test]
fn places_count_after_moves_between_parents_and_within_shadow_trees() {
    let mut p = Page::new();
    p.sheet("li { color: grey } li:nth-child(even) { color: green }");
    let ids = p.tree(&[
        ("html", None, &[]),
        ("ul", Some(0), &[]),
        ("li", Some(1), &[]),
        ("li", Some(1), &[]),
        ("li", Some(1), &[]),
        ("ul", Some(0), &[]),
        ("li", Some(5), &[]),
        ("li", Some(5), &[]),
    ]);
    let greens = |p: &mut Page| -> Vec<usize> { (2..8).filter(|i| p.value(ids[*i], "color") == "rgb(0, 128, 0)").collect() };
    assert_eq!(greens(&mut p), [3, 7]);
    let full = p.engine.restyle_stats().full;
    p.detach(ids[2]);
    p.insert(ids[5], ids[2], 0);
    assert_eq!(greens(&mut p), [4, 6]);
    p.detach(ids[1]);
    p.detach(ids[3]);
    p.insert(ids[0], ids[1], 0);
    p.detach(ids[6]);
    p.append(ids[1], ids[6]);
    p.append(ids[1], ids[3]);
    assert_eq!(greens(&mut p), [6, 7]);
    assert_eq!(p.engine.restyle_stats().full, full);
    p.assert_clean();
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
            ("input::-WEBKIT-datetime-edit:hover", "input::-webkit-datetime-edit:hover"),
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
    fn a_document_fragment_is_no_element() {
        let mut p = Page::new();
        let fragment = p.element("#document-fragment");
        let (first, second) = (p.element("p"), p.element("p"));
        p.append(fragment, first);
        p.append(fragment, second);
        let mut found = |selector: &str| p.engine.query_all(&p.dom, &[first, second], Some(fragment), selector).unwrap();
        assert_eq!(found("p"), [first, second]);
        assert_eq!(found("p + p"), [second]);
        assert_eq!(found("p:last-child"), [second]);
        for selector in [":scope", ":scope > p", "& > p", "* > p", ":not(b) p", ":root"] {
            assert_eq!(found(selector), [], "{selector}");
        }
        assert_eq!(p.engine.closest(&p.dom, first, ":not(p)").unwrap(), None);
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
        super::growth::assert_linear(1000, |depth| {
            let mut page = Page::new();
            let root = page.element("a");
            page.set_root(Some(root));
            let mut parent = root;
            for _ in 0..depth {
                let n = page.element("a");
                page.append(parent, n);
                parent = n;
            }
            let (took, ()) = super::growth::timed(|| {
                let unmatched = format!("{} b", "a ".repeat(40));
                assert!(page.engine.query_all(&page.dom, &[root], None, &unmatched).unwrap().is_empty());
                let deep = format!("{}a", "a ".repeat(40));
                assert_eq!(page.engine.query_all(&page.dom, &[root], None, &deep).unwrap().len(), depth + 1 - 40);
            });
            took
        });
    }
}

#[test]
fn a_new_engine_is_cheap() {
    growth::assert_within(std::time::Duration::from_millis(500), || {
        let (took, ()) = growth::timed(|| {
            for _ in 0..10_000 {
                let _ = Engine::new();
            }
        });
        took
    });
}

#[test]
fn query_budget_is_per_element() {
    let mut p = Page::new();
    let root = p.element("ul");
    p.set_root(Some(root));
    let mut items = Vec::new();
    for _ in 0..5000 {
        let li = p.element("li");
        p.append(root, li);
        items.push(li);
    }
    let found = p.engine.query_all(&p.dom, &[root], None, "li:nth-child(odd)").unwrap();
    assert_eq!(found, items.into_iter().step_by(2).collect::<Vec<_>>());
}

#[test]
fn nth_child_over_long_sibling_lists_is_linear() {
    growth::assert_linear(24_000, |width| {
        let mut p = Page::new();
        let root = p.element("ul");
        p.set_root(Some(root));
        let mut items = Vec::new();
        for _ in 0..width {
            let li = p.element("li");
            p.append(root, li);
            items.push(li);
        }
        let (took, ()) = growth::timed(|| {
            let found = p.engine.query_all(&p.dom, &[root], None, "li:nth-child(odd)").unwrap();
            assert_eq!(found.len(), width / 2);
            let last = p.engine.query_all(&p.dom, &[root], None, "li:nth-last-of-type(1)").unwrap();
            assert_eq!(last, vec![*items.last().unwrap()]);
            p.sheet("li:nth-child(3n) { color: red }");
            p.engine.restyle(&p.dom);
        });
        assert_eq!(p.value(items[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(items[width - 2], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(items[width - 1], "color"), "rgb(255, 0, 0)");
        took
    });
}

#[test]
fn gap_rule_shorthands_expand_and_line_up() {
    use crate::properties::DeclarationBlock;
    let cases: &[(&str, &str, &str)] = &[
        ("column-rule: currentcolor none medium", "column-rule", "medium"),
        ("column-rule: repeat(3, lime 16px, dashed purple, 10px dotted)", "column-rule-width", "repeat(3, 16px, medium, 10px)"),
        ("column-rule: repeat(3, lime 16px, dashed purple, 10px dotted)", "column-rule-color", "repeat(3, lime, purple, currentcolor)"),
        ("column-rule: repeat(3, lime 16px, dashed purple, 10px dotted)", "column-rule", "repeat(3, 16px lime, dashed purple, 10px dotted)"),
        ("column-rule-width: repeat(2, 1px, 3px, 5px); column-rule-style: repeat(2, solid, double); column-rule-color: repeat(2, red)", "column-rule", ""),
        ("column-rule-width: 15px, 25px; column-rule-style: solid, dotted; column-rule-color: red, blue", "column-rule", "15px solid red, 25px dotted blue"),
        ("rule: 5px solid red", "row-rule-style", "solid"),
        ("rule: 5px solid red; row-rule-color: blue", "rule", ""),
        ("rule-inset: 10px / 20px", "column-rule-inset", "10px 10px / 20px 20px"),
        ("rule-inset: overlap-join overlap-join / overlap-join overlap-join", "rule-inset", "overlap-join"),
        ("rule-inset-cap: 1px 2px", "row-rule-inset-cap-end", "2px"),
        ("rule-inset-cap: 1px 2px", "rule-inset-cap", "1px 2px"),
    ];
    for (style, property, expected) in cases {
        assert_eq!(&DeclarationBlock::parse(style).property_value(property), expected, "{style} -> {property}");
    }
    for invalid in
        ["column-rule: repeat(auto, 5px), 5px, repeat(auto, 5px)", "column-rule: repeat(0, red)", "column-rule-width: 30%", "rule-inset: 10px 20px 30px"]
    {
        assert!(DeclarationBlock::parse(invalid).is_empty(), "{invalid}");
    }
    let many = format!("column-rule-width: {}", vec!["1px"; 1025].join(", "));
    assert!(DeclarationBlock::parse(&many).is_empty(), "more values than GAP_LIST_VALUES");
}

#[test]
fn background_shorthand_serialization() {
    use crate::properties::DeclarationBlock;
    let cases: &[(&str, &str, &str)] = &[
        ("background: yellow;", "background", "yellow"),
        ("background: no-repeat url(/favicon.ico);", "background", "url(\"/favicon.ico\") no-repeat"),
        (
            "background: url(/favicon.ico) no-repeat, url(/favicon.ico) no-repeat;",
            "background",
            "url(\"/favicon.ico\") no-repeat, url(\"/favicon.ico\") no-repeat",
        ),
        ("background: url(\"/favicon.ico\") 0% 0% / 10rem;", "background", "url(\"/favicon.ico\") 0% 0% / 10rem auto"),
        (
            "background: url(/favicon.ico) top left no-repeat, url(/favicon.ico) center / 100% 100% no-repeat, url(/favicon.ico) white;",
            "background",
            "url(\"/favicon.ico\") left top no-repeat, url(\"/favicon.ico\") center center / 100% 100% no-repeat, url(\"/favicon.ico\") white",
        ),
        ("background: padding-box border-box;", "background", "none"),
        ("background: 0% 0%;", "background", "none"),
        ("background: 0% 0% / auto;", "background", "none"),
        ("background: repeat;", "background", "none"),
        ("background: scroll;", "background", "none"),
        ("background: transparent;", "background", "none"),
        ("background: repeat red;", "background", "red"),
        ("background: scroll url(/favicon.ico);", "background", "url(\"/favicon.ico\")"),
        ("background: url(/favicon.ico), none, url(/favicon.ico);", "background", "url(\"/favicon.ico\"), none, url(\"/favicon.ico\")"),
        ("background: initial; background-color: black;", "background", ""),
        ("background: border-area border-box;", "background", "border-area"),
        ("background: border-area padding-box;", "background", "padding-box border-area"),
        ("background: border-area text;", "background-clip", "border-area text"),
        ("background: text border-area;", "background-clip", "border-area text"),
        ("background: border-area text;", "background-origin", "border-box"),
        ("background: none; background-size: contain;", "background", "0% 0% / contain"),
        ("background: none; background-position-x: right 10px;", "background", "right 10px top 0%"),
        ("background: none; background-position-y: bottom 20px;", "background", "left 0% bottom 20px"),
    ];
    for (style, property, expected) in cases {
        let block = DeclarationBlock::parse(style);
        let got = block.property_value(property);
        assert_eq!(&got, expected, "{style} -> {property}");
        if *property == "background" && !got.is_empty() {
            let again = DeclarationBlock::parse(&format!("background: {got}"));
            assert_eq!(again.property_value("background"), got, "round trip of {got}");
        }
    }
}

#[test]
fn webkit_aliases_take_unitless_perspective() {
    use crate::properties::DeclarationBlock;
    let block = DeclarationBlock::parse("-webkit-perspective: 1000; -webkit-transform: perspective(25) translate(1px)");
    assert_eq!(block.property_value("perspective"), "1000px");
    assert_eq!(block.property_value("transform"), "perspective(25px) translate(1px)");
    assert!(DeclarationBlock::parse("perspective: 1000").is_empty());
    assert!(DeclarationBlock::parse("transform: perspective(25)").is_empty());
    assert!(DeclarationBlock::parse("-webkit-perspective: -5").is_empty());
    let mut b = DeclarationBlock::default();
    assert!(b.set_property("-webkit-perspective", "25", ""));
    assert!(!b.set_property("perspective", "30", ""));
    assert_eq!(b.property_value("-webkit-perspective"), "25px");
    let engine = Engine::new();
    assert!(engine.supports_declaration("-webkit-transform", "perspective(25)"));
    assert!(!engine.supports_declaration("transform", "perspective(25)"));
}

mod cascade {
    use super::*;

    #[test]
    fn removing_the_last_custom_property_past_the_layer_limit() {
        for depth in 1..=2 * crate::limits::CUSTOM_LAYERS + 2 {
            removing_the_last_custom_property_at(depth);
        }
    }

    fn removing_the_last_custom_property_at(depth: usize) {
        let mut p = Page::new();
        let mut css: String = (0..depth).map(|i| format!(".l{i} {{ --a: {i}px }}")).collect();
        css.push_str(".end { --a: initial } div { width: var(--a, 77px) }");
        p.sheet(&css);
        let classes: Vec<String> = (0..depth).map(|i| format!("l{i}")).chain(["end".to_owned()]).collect();
        let attrs: Vec<[(&str, &str); 1]> = classes.iter().map(|c| [("class", c.as_str())]).collect();
        let spec: Vec<Spec> = attrs.iter().enumerate().map(|(i, a)| ("div", i.checked_sub(1), &a[..])).collect();
        let ids = p.tree(&spec);
        assert_eq!(p.value(ids[depth - 1], "width"), format!("{}px", depth - 1));
        assert_eq!(p.value(ids[depth], "width"), "77px");
    }
    use crate::{Device, Origin, Shared};

    fn page(css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(spec);
        (p, ids)
    }

    #[test]
    fn value_source_names_the_winning_declaration() {
        use crate::{RuleCondition, ValueSource};
        let spec: &[Spec] = &[("div", None, &[("id", "x"), ("class", "a")]), ("span", Some(0), &[("class", "b")])];
        let (mut p, ids) = page(
            "@media screen { @layer base { .a { color: green } } } @supports (display: flex) { .a { margin-top: 1px } }
             .a { padding-top: 2px !important } #x { padding-top: 3px }
             @layer lo { .a { border-top-color: blue } } @layer hi { .a { border-top-color: revert-layer } }
             .a { margin-inline-start: 4px; --c: red; outline-color: var(--c) }
             .a { @media all { .b { margin-bottom: 5px } } }
             .a::before { content: 'x'; color: teal }",
            spec,
        );
        p.engine.restyle(&p.dom);
        let rule = |p: &mut Page, node: NodeId, pseudo: Option<crate::Pseudo>, name: &str| match p.engine.value_source(&p.dom, node, pseudo, name) {
            Some(ValueSource::Rule(r)) => r,
            other => panic!("{name}: {other:?}"),
        };
        let color = rule(&mut p, ids[0], None, "color");
        assert_eq!((color.selector.as_str(), color.value.as_str(), color.important), (".a", "green", false));
        assert_eq!(color.origin, Origin::Author);
        assert_eq!(color.conditions, [RuleCondition::Media("screen".into()), RuleCondition::Layer(Some("base".into()))]);
        assert_eq!(rule(&mut p, ids[0], None, "margin-top").conditions, [RuleCondition::Supports("(display: flex)".into())]);
        let padding = rule(&mut p, ids[0], None, "padding-top");
        assert_eq!((padding.selector.as_str(), padding.value.as_str(), padding.important), (".a", "2px", true));
        let border = rule(&mut p, ids[0], None, "border-top-color");
        assert_eq!((border.value.as_str(), border.conditions.as_slice()), ("blue", &[RuleCondition::Layer(Some("lo".into()))][..]));
        assert_eq!(rule(&mut p, ids[0], None, "margin-left").value, "4px");
        assert_eq!(rule(&mut p, ids[0], None, "margin-inline-start").value, "4px");
        assert_eq!(rule(&mut p, ids[0], None, "outline-color").value, "var(--c)");
        assert_eq!(rule(&mut p, ids[1], None, "margin-bottom").conditions, [RuleCondition::Media("all".into())]);
        let before = rule(&mut p, ids[0], Some(crate::Pseudo::Before), "color");
        assert_eq!((before.selector.as_str(), before.value.as_str()), (".a::before", "teal"));
        assert_eq!(p.engine.value_source(&p.dom, ids[1], None, "color"), Some(ValueSource::Inherited));
        assert_eq!(p.engine.value_source(&p.dom, ids[1], None, "padding-top"), Some(ValueSource::Initial));
        assert_eq!(p.engine.value_source(&p.dom, ids[0], None, "background-color"), Some(ValueSource::Initial));
        assert_eq!(p.engine.value_source(&p.dom, ids[0], None, "margin"), None);
        assert_eq!(p.engine.value_source(&p.dom, ids[0], None, "no-such-property"), None);
        p.engine.set_inline_style(ids[0], Some("color: red; padding-top: 9px !important")).unwrap();
        p.engine.set_hints(ids[1], Some("width: 10px")).unwrap();
        p.engine.restyle(&p.dom);
        assert_eq!(p.engine.value_source(&p.dom, ids[0], None, "color"), Some(ValueSource::Inline { important: false }));
        assert_eq!(p.engine.value_source(&p.dom, ids[0], None, "padding-top"), Some(ValueSource::Inline { important: true }));
        assert_eq!(p.engine.value_source(&p.dom, ids[1], None, "width"), Some(ValueSource::Hints));
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn anonymous_boxes_inherit_and_reset_the_rest() {
        let spec: &[Spec] = &[("div", None, &[("id", "x")])];
        let (mut p, ids) = page("#x { color: green; font-size: 20px; padding-top: 7px; display: flex; border-top: 3px solid red }", spec);
        p.engine.restyle(&p.dom);
        let parent = p.engine.style(ids[0]).expect("styled");
        use crate::values::display::{Display, Inside, Outside};
        let anon = p.engine.anonymous_style(&parent, Display::BLOCK).expect("anonymous");
        assert_eq!(anon.value("color").as_deref(), Some("rgb(0, 128, 0)"));
        assert_eq!(anon.value("font-size").as_deref(), Some("20px"));
        assert_eq!(anon.value("padding-top").as_deref(), Some("0px"));
        assert_eq!(anon.value("border-top-width").as_deref(), Some("0px"));
        assert_eq!(anon.value("display").as_deref(), Some("block"));
        let inline_block = Display::Pair { outside: Outside::Inline, inside: Inside::FlowRoot, list_item: false };
        assert_eq!(p.engine.anonymous_style(&parent, inline_block).and_then(|s| s.value("display")).as_deref(), Some("inline-block"));
    }

    #[test]
    fn declarations_are_computed_without_an_element() {
        let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[("id", "x")])];
        let (mut p, ids) = page("html { font-size: 20px } #x { color: green; font-size: 24px; padding-top: 7px }", spec);
        p.engine.restyle(&p.dom);
        let parent = p.engine.style(ids[1]).expect("styled");
        let metrics = |_: &crate::FontFace, size: f32| Some(crate::FontMetrics { x_height: Some(size * 0.25), ..Default::default() });
        let mut value = |css: &str, parent: Option<&crate::ComputedStyle>, name: &str| {
            let block = std::sync::Arc::new(crate::properties::DeclarationBlock::parse(css));
            p.engine.detached_style(&block, parent, &metrics).and_then(|s| s.value(name)).expect("computed")
        };
        assert_eq!(value("font: bolder 2em Arial", Some(&parent), "font-size"), "48px");
        assert_eq!(value("font: 2rem Arial", Some(&parent), "font-size"), "40px");
        assert_eq!(value("font: 4ex Arial", Some(&parent), "font-size"), "24px");
        assert_eq!(value("font: 20px Arial; letter-spacing: 1ex", None, "letter-spacing"), "5px");
        assert_eq!(value("color: currentcolor", Some(&parent), "color"), "rgb(0, 128, 0)");
        assert_eq!(value("padding-top: inherit", None, "padding-top"), "0px");
        assert_eq!(value("", Some(&parent), "padding-top"), "0px");
    }

    #[test]
    fn logical_position_keywords_follow_the_writing_mode() {
        let one: &[Spec] = &[("div", None, &[("id", "t")])];
        let value = |css: &str| {
            let (mut p, ids) = page(css, one);
            p.value(ids[0], "object-position")
        };
        assert_eq!(value("#t { object-position: x-start }"), "0% 50%");
        assert_eq!(value("#t { object-position: x-end 10px top 20px }"), "calc(100% - 10px) 20px");
        assert_eq!(value("#t { object-position: x-start; direction: rtl }"), "100% 50%");
        assert_eq!(value("#t { object-position: y-end; direction: rtl }"), "50% 100%");
        assert_eq!(value("#t { object-position: x-start y-start; writing-mode: vertical-rl }"), "100% 0%");
        assert_eq!(value("#t { object-position: x-start y-start; writing-mode: vertical-lr; direction: rtl }"), "0% 100%");
        assert_eq!(value("#t { object-position: x-start y-start; writing-mode: sideways-lr }"), "0% 100%");
    }

    #[test]
    fn lang_change_reaches_later_siblings_of_a_lang_compound() {
        let spec: &[Spec] = &[("div", None, &[]), ("p", Some(0), &[("lang", "fr")]), ("span", Some(0), &[("class", "a")])];
        let (mut p, ids) = page(":lang(en) + .a { color: green }", spec);
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
        p.set_attr(ids[1], "lang", Some("en"));
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
        p.set_attr(ids[1], "lang", Some("fr"));
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
    }

    #[test]
    fn heading_levels_add_headingoffset_up_to_headingreset() {
        let spec: &[Spec] = &[
            ("html", None, &[]),
            ("div", Some(0), &[("headingoffset", "1")]),
            ("h1", Some(1), &[]),
            ("h3", Some(1), &[]),
            ("div", Some(1), &[("headingoffset", "2")]),
            ("h1", Some(4), &[]),
            ("div", Some(4), &[("headingreset", "")]),
            ("h1", Some(6), &[]),
            ("h1", Some(4), &[("headingoffset", "2"), ("headingreset", "")]),
            ("div", Some(0), &[("headingoffset", "8")]),
            ("h2", Some(9), &[]),
            ("div", Some(0), &[("headingoffset", "-3")]),
            ("h2", Some(11), &[]),
            ("h1", Some(0), &[("headingoffset", " +2px")]),
            ("h1", Some(0), &[("headingoffset", "-0")]),
            ("h1", Some(0), &[("headingoffset", "x")]),
            ("h1", Some(0), &[("headingoffset", "99999999999999999999")]),
        ];
        let (mut p, ids) = page("", spec);
        let mut level = |node: NodeId| (1..=9).find(|l| p.engine.matches(&p.dom, node, &format!(":heading({l})")).unwrap());
        let expected = [(2, 2), (3, 4), (5, 4), (7, 1), (8, 3), (10, 9), (12, 2), (13, 3), (14, 1), (15, 1), (16, 9)];
        for (i, want) in expected {
            assert_eq!(level(ids[i]), Some(want), "element {i}");
        }
        assert!(p.engine.matches(&p.dom, ids[10], ":heading").unwrap(), "a level past 6 is still a heading");
        assert!(!p.engine.matches(&p.dom, ids[1], ":heading").unwrap());
    }

    #[test]
    fn matches_sees_heading_attribute_changes_without_a_restyle() {
        let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[("headingoffset", "8")]), ("dialog", Some(1), &[]), ("h1", Some(2), &[])];
        let (mut p, ids) = page("", spec);
        assert!(p.engine.matches(&p.dom, ids[3], ":heading(9)").unwrap());
        p.set_attr(ids[2], "headingreset", Some(""));
        assert!(p.engine.matches(&p.dom, ids[3], ":heading(1)").unwrap());
        p.set_attr(ids[2], "headingreset", None);
        p.set_attr(ids[1], "headingoffset", Some("2"));
        assert!(p.engine.matches(&p.dom, ids[3], ":heading(3)").unwrap());
        assert!(!p.engine.matches(&p.dom, ids[3], ":heading(9)").unwrap());
    }

    #[test]
    fn cousins_under_different_headingoffsets_do_not_share_hits() {
        let mut spec: Vec<Spec> = vec![("html", None, &[]), ("body", Some(0), &[])];
        for offset in [&[("headingoffset", "1")][..], &[("headingoffset", "2")][..], &[("headingoffset", "1")][..], &[("headingoffset", "2")][..]] {
            let parent = spec.len();
            spec.push(("section", Some(1), offset));
            spec.push(("h1", Some(parent), &[]));
        }
        let (mut p, ids) = page(":heading(2) { color: green } :heading(3) { color: blue }", &spec);
        let colors: Vec<String> = [3, 5, 7, 9].iter().map(|&i| p.value(ids[i], "color")).collect();
        assert_eq!(colors, ["rgb(0, 128, 0)", "rgb(0, 0, 255)", "rgb(0, 128, 0)", "rgb(0, 0, 255)"]);
        p.assert_clean();
    }

    #[test]
    fn headingoffset_changes_restyle_heading_selectors_in_has() {
        let css = "div { color: grey }
            #ancestor:has(:heading(1)) ~ #one { color: red }
            #ancestor:has(:heading(2)) ~ #two { color: orange }
            #ancestor:has(:heading(3)) ~ #three { color: yellow }
            #ancestor:has(:heading(1, 2)) ~ #both { color: green }
            :heading(2) + .after { color: blue }";
        let spec: &[Spec] = &[
            ("html", None, &[]),
            ("body", Some(0), &[]),
            ("div", Some(1), &[("id", "ancestor")]),
            ("h1", Some(2), &[]),
            ("div", Some(2), &[("class", "after")]),
            ("div", Some(1), &[("id", "one")]),
            ("div", Some(1), &[("id", "two")]),
            ("div", Some(1), &[("id", "three")]),
            ("div", Some(1), &[("id", "both")]),
        ];
        let (mut p, ids) = page(css, spec);
        let (grey, red, orange, yellow, green, blue) =
            ("rgb(128, 128, 128)", "rgb(255, 0, 0)", "rgb(255, 165, 0)", "rgb(255, 255, 0)", "rgb(0, 128, 0)", "rgb(0, 0, 255)");
        let check = |p: &mut Page, step: &str, want: [&str; 5]| {
            let got: Vec<String> = [5, 6, 7, 8, 4].iter().map(|&i| p.value(ids[i], "color")).collect();
            assert_eq!(got, want, "{step}");
            p.assert_clean();
        };
        check(&mut p, "initial", [red, grey, grey, green, grey]);
        p.set_attr(ids[3], "headingoffset", Some("1"));
        check(&mut p, "h1[headingoffset=1]", [grey, orange, grey, green, blue]);
        p.set_attr(ids[3], "headingoffset", Some("2"));
        check(&mut p, "h1[headingoffset=2]", [grey, grey, yellow, grey, grey]);
        p.set_attr(ids[3], "headingoffset", None);
        check(&mut p, "offset removed", [red, grey, grey, green, grey]);
        p.set_attr(ids[2], "headingoffset", Some("1"));
        check(&mut p, "ancestor[headingoffset=1]", [grey, orange, grey, green, blue]);
        p.set_attr(ids[3], "headingreset", Some(""));
        check(&mut p, "h1[headingreset]", [red, grey, grey, green, grey]);
        p.set_attr(ids[3], "headingreset", None);
        p.set_attr(ids[2], "headingoffset", None);
        p.set_attr(ids[1], "headingoffset", Some("2"));
        check(&mut p, "body[headingoffset=2]", [grey, grey, yellow, grey, grey]);
    }

    #[test]
    fn shared_styles_respect_the_display_seen_through_contents() {
        let spec: &[Spec] = &[
            ("div", None, &[]),
            ("section", Some(0), &[("class", "flex")]),
            ("div", Some(1), &[("class", "w")]),
            ("span", Some(2), &[]),
            ("section", Some(0), &[("class", "block")]),
            ("div", Some(4), &[("class", "w")]),
            ("span", Some(5), &[]),
        ];
        let (mut p, ids) = page(".flex { display: flex } .block { display: block } .w { display: contents }", spec);
        assert_eq!(p.value(ids[3], "display"), "block");
        assert_eq!(p.value(ids[6], "display"), "inline");
        p.engine.rebuild(&p.dom);
        p.engine.restyle(&p.dom);
        assert_eq!(p.value(ids[3], "display"), "block");
        assert_eq!(p.value(ids[6], "display"), "inline");
    }

    #[test]
    fn a_new_sheet_is_keyed_by_the_rarest_class_in_the_document() {
        let spec: &[Spec] = &[
            ("div", None, &[]),
            ("p", Some(0), &[("class", "common")]),
            ("p", Some(0), &[("class", "common")]),
            ("p", Some(0), &[("class", "common rare")]),
            ("p", Some(0), &[("class", "common"), ("data-n", "1")]),
        ];
        let (mut p, ids) = page("p { color: blue }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        let before = p.engine.restyle_stats();
        p.sheet(".common.absent { color: red } .common[data-absent] { color: red }");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.engine.restyle_stats().elements - before.elements, 0);
        let before = p.engine.restyle_stats();
        let sheet = p.sheet(".common.rare { color: green } .common[data-n] { color: red }");
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[4], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.engine.restyle_stats().elements - before.elements, 2);
        let before = p.engine.restyle_stats();
        p.engine.remove_sheet(sheet);
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[4], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.engine.restyle_stats().elements - before.elements, 2);
    }

    #[test]
    fn appended_rules_reuse_the_stored_match_list() {
        let spec: &[Spec] = &[
            ("div", None, &[("class", "root")]),
            ("p", Some(0), &[("class", "a b")]),
            ("p", Some(0), &[("class", "a")]),
            ("span", Some(1), &[("class", "b")]),
            ("p", Some(0), &[("class", "c")]),
        ];
        let (mut p, ids) = page(".a { color: blue } .b { margin-left: 1px } p:first-child { padding-top: 2px } .a:not(.c) { width: 5px !important }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        let before = p.engine.restyle_stats();
        p.sheet("p { outline-color: rgb(1, 2, 3) } .a { color: green; width: 9px } .b { margin-left: 3px !important }");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "width"), "5px");
        assert_eq!(p.value(ids[1], "margin-left"), "3px");
        assert_eq!(p.value(ids[1], "padding-top"), "2px");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "margin-left"), "0px");
        assert_eq!(p.value(ids[3], "margin-left"), "3px");
        assert_eq!(p.value(ids[4], "outline-color"), "rgb(1, 2, 3)");
        assert!(p.engine.restyle_stats().reused_matches - before.reused_matches >= 3);
        let before = p.engine.restyle_stats();
        p.sheet(".c { color: purple }");
        assert_eq!(p.value(ids[4], "color"), "rgb(128, 0, 128)");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert!(p.engine.restyle_stats().reused_matches - before.reused_matches >= 1);
    }

    #[test]
    fn specificity_order_and_importance() {
        let (mut p, ids) = page(
            "#x { color: green } .a { color: blue } div { color: red } span { color: red !important } span { color: blue }",
            &[("div", None, &[("id", "x"), ("class", "a")]), ("span", Some(0), &[])],
        );
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        p.engine.set_inline_style(ids[0], Some("color: purple")).unwrap();
        assert_eq!(p.value(ids[0], "color"), "rgb(128, 0, 128)");
        p.sheet(".a { color: orange !important }");
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 165, 0)");
        p.engine.set_inline_style(ids[0], Some("color: teal !important")).unwrap();
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 128)");
    }

    #[test]
    fn inheritance_and_currentcolor() {
        let (mut p, ids) = page(
            "div { color: red; margin-top: 5px } span { background-color: currentcolor } i { color: currentcolor } b { color: inherit; margin-top: inherit }",
            &[("div", None, &[]), ("span", Some(0), &[]), ("i", Some(0), &[]), ("b", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        assert_eq!(p.value(ids[1], "background-color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[3], "margin-top"), "5px");
        assert_eq!(p.value(ids[0], "background-color"), "rgba(0, 0, 0, 0)");
    }

    #[test]
    fn font_relative_units() {
        let (mut p, ids) = page(
            "html { font-size: 20px } body { font-size: 2em; margin-top: 1rem; margin-left: 1em; line-height: 1.5 } p { font-size: 50%; width: calc(10% + 1em) }",
            &[("html", None, &[]), ("body", Some(0), &[]), ("p", Some(1), &[])],
        );
        assert_eq!(p.value(ids[1], "font-size"), "40px");
        assert_eq!(p.value(ids[1], "margin-top"), "20px");
        assert_eq!(p.value(ids[1], "margin-left"), "40px");
        assert_eq!(p.value(ids[1], "line-height"), "60px");
        assert_eq!(p.value(ids[2], "font-size"), "20px");
        assert_eq!(p.value(ids[2], "line-height"), "30px");
        assert_eq!(p.value(ids[2], "width"), "calc(10% + 20px)");
    }

    #[test]
    fn layers() {
        let (mut p, ids) = page(
            "@layer a, b; @layer b { p { color: red } } @layer a { p { color: blue } }
             @layer a { q { color: blue !important } } q { color: red !important }
             s { color: green } @layer z { s { color: red } }
             @layer outer { u { color: red } @layer inner { u { color: blue } } }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[]), ("s", Some(0), &[]), ("u", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[4], "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn revert_and_revert_layer() {
        let shared = Shared::new(&["p { color: green } q { margin-top: 3px }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        p.sheet("p { color: red } p.x { color: revert } @layer l1 { q { margin-top: 7px } } @layer l2 { q { margin-top: revert-layer } } q.y { margin-top: revert }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[("class", "x")]), ("q", Some(0), &[]), ("q", Some(0), &[("class", "y")])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "margin-top"), "7px");
        assert_eq!(p.value(ids[3], "margin-top"), "3px");
    }

    #[test]
    fn nesting_that_fans_out_runs_into_the_match_budget() {
        let mut css = String::from(".a, .a ");
        for _ in 0..28 {
            css.push_str("{ & &, & & ");
        }
        css.push_str("{ color: red }");
        css.push_str(&"}".repeat(28));
        css.push_str(" .a { margin-top: 1px }");
        let (mut p, ids) = page(&css, &[("div", None, &[("class", "a")]), ("p", Some(0), &[("class", "a")])]);
        let started = crate::tests::growth::CpuTimer::start();
        assert_eq!(p.value(ids[1], "margin-top"), "1px");
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
    }

    #[test]
    fn nested_rules() {
        let spec: &[Spec] = &[
            ("div", None, &[("class", "a")]),
            ("p", Some(0), &[("class", "b")]),
            ("q", Some(1), &[("class", "c")]),
            ("p", Some(0), &[("class", "a b")]),
            ("i", Some(0), &[("class", "d")]),
        ];
        let css = ".a { color: red; .b { color: green } &.b { margin-top: 1px } > .d { margin-top: 2px } .b { .c { margin-top: 3px } } }";
        let (mut p, ids) = page(css, spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        assert_eq!(p.value(ids[3], "margin-top"), "1px");
        assert_eq!(p.value(ids[4], "margin-top"), "2px");
        assert_eq!(p.value(ids[2], "margin-top"), "3px");
        let (mut p, ids) = page(".a { color: red; .zz { color: red } color: green; & { margin-top: 5px } margin-top: 6px }", spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[0], "margin-top"), "6px");
        let (mut p, ids) = page(".a { @media all { color: green } @media not all { color: red } @supports (color: red) { .b { margin-top: 7px } } }", spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "7px");
        let (mut p, ids) = page("#nope, .a { & .b { color: green } } .a .b.b { color: red } .d { .a & { margin-top: 8px } }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[4], "margin-top"), "8px");
        let (mut p, ids) = page(".a { &::before { content: 'x'; color: green } + .zz, ~ .zz { color: red } }", spec);
        p.engine.restyle(&p.dom);
        assert_eq!(p.engine.pseudo_style(ids[0], crate::Pseudo::Before).and_then(|s| s.value("color")).as_deref(), Some("rgb(0, 128, 0)"));
        let deep = format!("{}{}", ".a { ".repeat(40), "}".repeat(40));
        let (mut p, ids) = page(&format!("{deep} .a {{ color: green }}"), spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn legacy_names_set_the_real_property() {
        let css =
            "div { -webkit-transform: scale(2); -webkit-box-shadow: 1px 1px red; -webkit-transition: color 1s; -webkit-flex: 2; -webkit-border-radius: 3px }";
        let (mut p, ids) = page(css, &[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "transform"), "scale(2)");
        assert_eq!(p.value(ids[0], "box-shadow"), "rgb(255, 0, 0) 1px 1px 0px 0px");
        assert_eq!(p.value(ids[0], "transition-duration"), "1s");
        assert_eq!(p.value(ids[0], "flex-grow"), "2");
        assert_eq!(p.value(ids[0], "border-top-left-radius"), "3px");
    }

    #[test]
    fn other_pseudo_elements_get_styles() {
        use crate::Pseudo;
        let css = "li::marker { color: red; display: none; font-size: 20px; margin-left: 5px } input::placeholder { color: blue; opacity: 0.5 } \
                   p::selection { background-color: green } p:first-line { letter-spacing: 2px } input::file-selector-button { padding-left: 3px } \
                   div::backdrop { background-color: black } p::first-letter { font-weight: 700 }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("li", Some(0), &[]), ("input", Some(0), &[]), ("p", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        let value = |p: &mut Page, node: NodeId, pseudo: Pseudo, name: &str| p.engine.pseudo_computed_value(&p.dom, node, pseudo, name);
        assert_eq!(value(&mut p, ids[1], Pseudo::Marker, "color").as_deref(), Some("rgb(255, 0, 0)"));
        assert_eq!(value(&mut p, ids[1], Pseudo::Marker, "font-size").as_deref(), Some("20px"));
        assert_eq!(value(&mut p, ids[1], Pseudo::Marker, "display").as_deref(), Some("inline"));
        assert_eq!(value(&mut p, ids[1], Pseudo::Marker, "margin-left").as_deref(), Some("0px"));
        assert_eq!(value(&mut p, ids[2], Pseudo::Placeholder, "color").as_deref(), Some("rgb(0, 0, 255)"));
        assert_eq!(value(&mut p, ids[2], Pseudo::Placeholder, "opacity").as_deref(), Some("0.5"));
        assert_eq!(value(&mut p, ids[2], Pseudo::FileSelectorButton, "padding-left").as_deref(), Some("3px"));
        assert_eq!(value(&mut p, ids[3], Pseudo::Selection, "background-color").as_deref(), Some("rgb(0, 128, 0)"));
        assert_eq!(value(&mut p, ids[3], Pseudo::FirstLine, "letter-spacing").as_deref(), Some("2px"));
        assert_eq!(value(&mut p, ids[3], Pseudo::FirstLetter, "font-weight").as_deref(), Some("700"));
        assert_eq!(value(&mut p, ids[0], Pseudo::Backdrop, "background-color").as_deref(), Some("rgb(0, 0, 0)"));
        assert_eq!(value(&mut p, ids[0], Pseudo::Marker, "color"), None);
        assert_eq!(value(&mut p, ids[3], Pseudo::Before, "color"), None);
    }

    #[test]
    fn block_containers_keep_the_style_of_their_first_line() {
        use crate::Pseudo;
        let css = "p { display: block; font-size: 10px } span { display: inline } .on > span > b { font-size: .5em } .on::first-line { font-size: 2em; color: red; margin: 5px }";
        let (mut p, ids) = page(css, &[("p", None, &[]), ("span", Some(0), &[("class", "on")]), ("b", Some(1), &[])]);
        p.engine.restyle(&p.dom);
        assert!(ids.iter().all(|&id| p.engine.pseudo_style(id, Pseudo::FirstLine).is_none()), "an inline has none");
        p.engine.take_changes();
        p.set_attr(ids[0], "class", Some("on"));
        p.engine.restyle(&p.dom);
        let line = p.engine.pseudo_style(ids[0], Pseudo::FirstLine).unwrap();
        assert_eq!(["font-size", "margin-left"].map(|name| line.value(name).unwrap()), ["20px", "0px"]);
        assert!(p.engine.take_changes().0.iter().any(|c| c.node == ids[0] && c.pseudo == Some(Pseudo::FirstLine)));
        let span = p.engine.style_in(&p.dom, ids[1], &line).unwrap();
        let bold = p.engine.style_in(&p.dom, ids[2], &span).unwrap();
        assert_eq!(["font-size", "color"].map(|name| bold.value(name).unwrap()), ["10px", "rgb(255, 0, 0)"], "what is in the line inherits from it");
        p.set_attr(ids[0], "class", None);
        p.engine.restyle(&p.dom);
        assert!(p.engine.take_changes().0.iter().any(|c| c.pseudo == Some(Pseudo::FirstLine)));
    }

    #[test]
    fn block_containers_keep_the_style_of_their_first_letter() {
        use crate::Pseudo;
        let css = "p { display: block; font-size: 10px } span { display: inline } b { font-size: 30px } .on::first-letter { font-size: 2em; float: left; position: fixed }";
        let (mut p, ids) = page(css, &[("p", None, &[]), ("span", Some(0), &[("class", "on")]), ("b", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        assert!(ids.iter().all(|&id| p.engine.pseudo_style(id, Pseudo::FirstLetter).is_none()), "an inline has none");
        p.engine.take_changes();
        p.set_attr(ids[0], "class", Some("on"));
        p.engine.restyle(&p.dom);
        let style = p.engine.pseudo_style(ids[0], Pseudo::FirstLetter).unwrap();
        let of = |name: &str| style.value(name).unwrap();
        assert_eq!([of("font-size"), of("display"), of("position")], ["20px", "block", "static"]);
        assert!(p.engine.take_changes().0.iter().any(|c| c.node == ids[0] && c.pseudo == Some(Pseudo::FirstLetter)));
        let inner = p.engine.style(ids[2]).unwrap();
        let style = p.engine.pseudo_style_in(&p.dom, ids[0], Pseudo::FirstLetter, &inner).unwrap();
        assert_eq!(style.value("font-size").as_deref(), Some("60px"), "of the element the letter is in");
    }

    #[test]
    fn a_highlight_tells_what_its_rules_declare() {
        let css = "p::selection { background: none } p.a::selection { color: red } b::selection { text-shadow: 1px 1px; opacity: 0 } i::selection { background: red; background: revert; color: var(--c, revert) }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("p", Some(0), &[]), ("p", Some(0), &[("class", "a")]), ("b", Some(0), &[]), ("i", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        use crate::{HighlightOf, Pseudo};
        let mut declared = |node: NodeId| p.engine.highlight_style(&p.dom, node, HighlightOf::Selection, None).map(|h| (h.background, h.color, h.shadow));
        assert_eq!(declared(ids[0]), None);
        assert_eq!(declared(ids[1]), Some((true, false, false)));
        assert_eq!(declared(ids[2]), Some((true, true, false)));
        assert_eq!(declared(ids[3]), Some((false, false, true)));
        assert_eq!(declared(ids[4]), Some((false, false, false)), "a rolled back declaration is none");
        assert!(p.engine.has_rules_for(Pseudo::Selection) && !p.engine.has_rules_for(Pseudo::Placeholder));
    }

    #[test]
    fn a_highlight_inherits_from_that_of_the_element_above() {
        use crate::HighlightOf::{self, Custom, Selection};
        let css = "div { color: teal; font-size: 10px; text-shadow: 1px 1px red; --c: green } b, i { color: lime; font-size: 20px } \
                   div::selection { background: blue; color: red; text-shadow: 1em 0 green; text-decoration: underline; --c: red } \
                   b::selection { color: currentcolor; background: var(--c) } i::selection { color: inherit; background: unset; text-shadow: initial } \
                   div::highlight(a) { background: currentcolor }";
        let (mut p, ids) = page(
            css,
            &[("div", None, &[]), ("p", Some(0), &[]), ("b", Some(1), &[]), ("u", Some(2), &[]), ("i", Some(1), &[]), ("b", Some(1), &[("id", "x")])],
        );
        p.engine.restyle(&p.dom);
        let names = ["color", "background-color", "text-shadow", "text-decoration-line", "font-size"];
        let mut values = |node: usize, of: HighlightOf| {
            let style = p.engine.whole_highlight_style(&p.dom, ids[node], of)?;
            Some(names.map(|name| style.value(name).unwrap_or_default()))
        };
        let (red, blue, lime, teal, shadow) = ("rgb(255, 0, 0)", "rgb(0, 0, 255)", "rgb(0, 255, 0)", "rgb(0, 128, 128)", "rgb(0, 128, 0) 10px 0px 0px");
        assert_eq!(values(0, Selection).unwrap(), [red, blue, shadow, "underline", "10px"]);
        assert_eq!(values(1, Selection).unwrap(), [red, blue, shadow, "underline", "10px"]);
        assert_eq!(values(2, Selection).unwrap(), [lime, "rgb(0, 128, 0)", shadow, "underline", "20px"], "the variables are those of the element");
        assert_eq!(values(3, Selection).unwrap(), [lime, "rgb(0, 128, 0)", shadow, "underline", "20px"]);
        assert_eq!(values(4, Selection).unwrap(), [red, blue, "none", "underline", "20px"]);
        assert_eq!(values(0, Custom("a")).unwrap(), [teal, teal, "none", "none", "10px"], "the shadows of the text are not its own");
        assert_eq!(values(5, Custom("a")).unwrap(), [lime, lime, "none", "none", "20px"], "currentcolor is that of each element");
        assert_eq!(values(0, Custom("b")), None);
        let of = |p: &mut Page, node: usize, above| p.engine.highlight_style(&p.dom, ids[node], Selection, above);
        let div = of(&mut p, 0, None).unwrap();
        let inner = of(&mut p, 1, Some(&div)).unwrap();
        assert!(std::sync::Arc::ptr_eq(&inner.style, &div.style) && inner.color && !inner.color_from_text);
        let bold = of(&mut p, 2, Some(&inner)).unwrap();
        assert!(bold.color_from_text && bold.shadow);
    }

    #[test]
    fn highlights_match_by_their_name() {
        use crate::HighlightOf::Custom;
        let css = "p::highlight(foo) { color: red } p::highlight(*) { color: green; background: blue } p::highlight(\\*) { color: lime } :root::highlight(Foo) { color: teal }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        let mut values = |name: &str| {
            let style = p.engine.whole_highlight_style(&p.dom, ids[1], Custom(name)).unwrap();
            ["color", "background-color"].map(|name| style.value(name).unwrap())
        };
        let blue = "rgb(0, 0, 255)";
        assert_eq!(values("foo"), ["rgb(255, 0, 0)", blue], "a name goes before `*` whatever the order");
        assert_eq!(values("bar"), ["rgb(0, 128, 0)", blue]);
        assert_eq!(values("*"), ["rgb(0, 255, 0)", blue]);
        assert_eq!(values("Foo"), ["rgb(0, 128, 0)", blue]);
        let mut supports = |text: &str| p.engine.supports(&format!("selector({text})"));
        for text in ["::highlight(*)", "div::highlight(a)", "::part(x)::highlight(a)", "::highlight( a )", "::selection"] {
            assert!(supports(text), "{text}");
        }
        for text in [
            "::highlight",
            "::highlight()",
            "::highlight(* a)",
            "::highlight(a b)",
            "::highlight(**)",
            "::before::highlight(a)",
            "::highlight(a):hover",
            "::selection:hover",
            ":not(::highlight(a))",
        ] {
            assert!(!supports(text), "{text}");
        }
        let names =
            ["::highlight(foo)", "::HIGHLIGHT( \\*)", "::highlight(*)", "::highlight(foo)a", "p::highlight(foo)", ":highlight(foo)", "::highlight(foo)):"];
        let names = names.map(crate::Pseudo::highlight_name);
        assert_eq!(names, [Some("foo".to_owned()), Some("*".to_owned()), None, None, None, None, None]);
        assert_eq!(["::highlight()", "highlight", "::selection"].map(crate::Pseudo::parse), [None, None, Some(crate::Pseudo::Selection)]);
    }

    #[test]
    fn pseudo_elements_take_the_properties_that_apply_to_them() {
        use crate::Pseudo;
        let all = "order: 2; margin: 4px; border: 3px solid red; float: right; background: green; color: red; opacity: 0.5; font-size: 30px; \
                   word-break: break-all; text-decoration: underline; position: absolute; --own: 1";
        let css = format!("p::first-line {{ {all} }} p::first-letter {{ {all} }} p::selection {{ {all} }} p::placeholder {{ {all} }}");
        let (mut p, ids) = page(&css, &[("p", None, &[])]);
        p.engine.restyle(&p.dom);
        let names = ["order", "margin-top", "border-top-width", "float", "word-break", "position", "opacity", "font-size", "background-color", "color"];
        let mut values = |pseudo: Pseudo| names.map(|name| p.engine.pseudo_computed_value(&p.dom, ids[0], pseudo, name).unwrap_or_default());
        let (green, red) = ("rgb(0, 128, 0)", "rgb(255, 0, 0)");
        assert_eq!(values(Pseudo::FirstLine), ["0", "0px", "0px", "none", "normal", "static", "0.5", "30px", green, red]);
        assert_eq!(values(Pseudo::FirstLetter), ["0", "4px", "3px", "right", "normal", "static", "0.5", "30px", green, red]);
        assert_eq!(values(Pseudo::Selection), ["0", "0px", "0px", "none", "normal", "static", "1", "16px", green, red]);
        assert_eq!(values(Pseudo::Placeholder), ["2", "4px", "3px", "none", "break-all", "absolute", "0.5", "30px", green, red]);
        let own = |p: &mut Page, pseudo| p.engine.pseudo_computed_value(&p.dom, ids[0], pseudo, "--own");
        assert_eq!(own(&mut p, Pseudo::Selection).as_deref(), Some("1"));
    }

    #[test]
    fn text_properties_of_markers_first_lines_and_first_letters() {
        use crate::Pseudo;
        let all = "text-orientation: upright; text-autospace: no-autospace; visibility: hidden; ruby-position: under; -webkit-font-smoothing: antialiased";
        let css = format!("p::marker {{ {all} }} p::first-line {{ {all} }} p::first-letter {{ {all} }}");
        let (mut p, ids) = page(&css, &[("p", None, &[])]);
        p.engine.restyle(&p.dom);
        let names = ["text-orientation", "text-autospace", "visibility", "ruby-position", "-webkit-font-smoothing"];
        let mut values = |pseudo: Pseudo| names.map(|name| p.engine.pseudo_computed_value(&p.dom, ids[0], pseudo, name).unwrap_or_default());
        assert_eq!(values(Pseudo::Marker), ["upright", "no-autospace", "visible", "alternate", "auto"]);
        assert_eq!(values(Pseudo::FirstLine), ["mixed", "no-autospace", "hidden", "under", "antialiased"]);
        assert_eq!(values(Pseudo::FirstLetter), ["mixed", "no-autospace", "hidden", "alternate", "antialiased"]);
    }

    #[test]
    fn font_shorthand_resets_the_feature_longhands() {
        let css = "div { font-kerning: none; font-feature-settings: 'liga' 0; font-variant: historical-forms jis78 slashed-zero; font-size-adjust: 0.5; font: 12px serif }";
        let (mut p, ids) = page(css, &[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "font-kerning"), "auto");
        assert_eq!(p.value(ids[0], "font-feature-settings"), "normal");
        assert_eq!(p.value(ids[0], "font-variant-east-asian"), "normal");
        assert_eq!(p.value(ids[0], "font-variant-alternates"), "normal");
        assert_eq!(p.value(ids[0], "font-size-adjust"), "none");
        let (mut p, ids) = page(
            "div { font: 12px serif; font-variant: oldstyle-nums historical-forms all-small-caps; font-feature-settings: 'smcp' 2, 'dlig', 'smcp' 0 }",
            &[("div", None, &[])],
        );
        assert_eq!(p.value(ids[0], "font-variant-numeric"), "oldstyle-nums");
        assert_eq!(p.value(ids[0], "font-variant-caps"), "all-small-caps");
        assert_eq!(p.value(ids[0], "font-variant-alternates"), "historical-forms");
        assert_eq!(p.value(ids[0], "font-feature-settings"), "\"dlig\", \"smcp\" 0");
        let block = crate::properties::DeclarationBlock::parse("font: 12px serif; font-kerning: none");
        assert_eq!(block.property_value("font"), "");
        let block = crate::properties::DeclarationBlock::parse("font-variant: none");
        assert_eq!(block.property_value("font-variant-ligatures"), "none");
        assert_eq!(block.property_value("font-variant"), "none");
    }

    #[test]
    fn a_reset_rule_does_not_store_pseudo_styles_for_every_element() {
        use crate::Pseudo;
        let mut spec: Vec<Spec> = vec![("div", None, &[])];
        for i in 0..200usize {
            spec.push(("p", Some(i / 20), &[]));
        }
        let reset = "*, ::after, ::before, ::backdrop, ::file-selector-button, ::marker, ::placeholder { margin: 0; color: green } p:first-child::before { content: 'x' }";
        let (mut p, ids) = page(reset, &spec);
        p.engine.restyle(&p.dom);
        let stored = |p: &Page| ids.iter().map(|id| Pseudo::ALL.into_iter().filter(|ps| p.engine.pseudo_style(*id, *ps).is_some()).count()).sum::<usize>();
        assert_eq!(stored(&p), 10);
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[5], Pseudo::Before, "color").as_deref(), Some("rgb(0, 128, 0)"));
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[5], Pseudo::Backdrop, "color").as_deref(), Some("rgb(0, 128, 0)"));
        assert_eq!(stored(&p), 10);
        let (mut p, ids) = page("::selection { color: red }", &spec);
        p.engine.restyle(&p.dom);
        assert_eq!(ids.iter().filter(|id| p.engine.pseudo_style(**id, Pseudo::Selection).is_some()).count(), 0, "::selection is computed on demand");
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[5], Pseudo::Selection, "color").as_deref(), Some("rgb(255, 0, 0)"));
    }

    #[test]
    fn font_relative_units_ask_the_host_for_metrics() {
        let css = "div { font: 20px serif; width: 10ch; height: 2ex; margin-left: 1cap; margin-right: 1ic } \
                   p { font-size: 2ch; font-family: monospace; width: 1ch; margin-left: 1rch; font-weight: 700; margin-right: 1ic }";
        let spec: &[Spec] = &[("div", None, &[]), ("p", Some(0), &[])];
        let (mut p, ids) = page(css, spec);
        assert_eq!(p.value(ids[0], "width"), "100px");
        assert_eq!(p.value(ids[0], "height"), "20px");
        let (mut p, ids) = page(css, spec);
        p.dom.font_metrics = true;
        assert_eq!(p.value(ids[0], "width"), "120px");
        assert_eq!(p.value(ids[0], "height"), "16px");
        assert_eq!(p.value(ids[0], "margin-left"), "14px");
        assert_eq!(p.value(ids[0], "margin-right"), "20px");
        assert_eq!(p.value(ids[1], "font-size"), "24px");
        assert_eq!(p.value(ids[1], "width"), "18px");
        assert_eq!(p.value(ids[1], "margin-left"), "12px");
        assert_eq!(p.value(ids[1], "margin-right"), "30px");
    }

    #[test]
    fn sizes_of_a_font_follow_when_its_metrics_change() {
        let css = "div { font: 20px serif; width: 10ch } p { font-size: 2ch; width: 2em } b { height: 1lh; width: 1em } \
                   i::before { content: ''; width: 5rch } s { font-size-adjust: from-font }";
        let mut spec: Vec<Spec> =
            vec![("html", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[]), ("b", Some(1), &[]), ("i", Some(1), &[]), ("s", Some(1), &[])];
        spec.extend(std::iter::repeat_n(("u", Some(1), &[] as &[(&str, &str)]), 40));
        let (mut p, ids) = page(css, &spec);
        let values = |p: &mut Page| {
            [(1, "width"), (2, "width"), (3, "height"), (5, "font-size-adjust")].map(|(i, name)| ids.get(i).map(|id| p.value(*id, name)).unwrap_or_default())
        };
        assert_eq!(values(&mut p), ["100px", "40px", "24px", "0.5"]);
        let before = p.engine.restyle_stats().elements;
        p.dom.font_metrics = true;
        p.engine.font_metrics_changed();
        assert_eq!(values(&mut p), ["120px", "48px", "25px", "0.4"]);
        assert_eq!(p.engine.restyle_stats().elements - before, 5, "only what is measured in a font is computed again");
    }

    #[test]
    fn font_size_adjust_from_font_computes_to_the_fonts_ratio() {
        let css = "div { font: 20px serif; font-size-adjust: from-font } #c { font-size-adjust: cap-height from-font } \
                   #m { font: bold 10px monospace; font-size-adjust: ch-width from-font } #i { font-weight: 700; font-size-adjust: ic-width from-font } \
                   #h { font-size-adjust: ic-height from-font } #n { font-size-adjust: none }";
        let spec: &[Spec] = &[
            ("div", None, &[]),
            ("p", Some(0), &[]),
            ("p", Some(0), &[("id", "c")]),
            ("p", Some(0), &[("id", "m")]),
            ("p", Some(0), &[("id", "i")]),
            ("p", Some(0), &[("id", "h")]),
            ("p", Some(0), &[("id", "n")]),
        ];
        let (mut p, ids) = page(css, spec);
        assert_eq!(p.value(ids[0], "font-size-adjust"), "0.5");
        assert_eq!(p.value(ids[3], "font-size-adjust"), "ch-width 0.5");
        let (mut p, ids) = page(css, spec);
        p.dom.font_metrics = true;
        assert_eq!(p.value(ids[0], "font-size-adjust"), "0.4");
        assert_eq!(p.value(ids[1], "font-size-adjust"), "0.4", "the child inherits the number");
        assert_eq!(p.value(ids[2], "font-size-adjust"), "cap-height 0.7");
        assert_eq!(p.value(ids[3], "font-size-adjust"), "ch-width 0.75");
        assert_eq!(p.value(ids[4], "font-size-adjust"), "ic-width 1.25");
        assert_eq!(p.value(ids[5], "font-size-adjust"), "ic-height 2");
        assert_eq!(p.value(ids[6], "font-size-adjust"), "none");
    }

    #[test]
    fn units_of_the_font_are_those_of_its_adjusted_size() {
        let css = "div { width: 10ex; height: 10em; font: 20px serif; font-size-adjust: 0.8 } \
                   #a { font-size-adjust: 0.4 } #b { font-size-adjust: from-font } #c { font-size: 1ex }";
        let spec: &[Spec] = &[("div", None, &[]), ("div", Some(0), &[("id", "a")]), ("div", Some(0), &[("id", "b")]), ("div", Some(0), &[("id", "c")])];
        let (mut p, ids) = page(css, spec);
        p.dom.font_metrics = true;
        let widths: Vec<String> = ids.iter().map(|id| p.value(*id, "width")).collect();
        assert_eq!(widths, ["160px", "80px", "80px", "128px"]);
        assert_eq!(p.value(ids[2], "font-size-adjust"), "0.4", "that of the font without the one of the parent");
        assert_eq!(p.value(ids[0], "height"), "200px");
    }

    #[test]
    fn lh_with_normal_line_height_uses_the_fonts_line_spacing() {
        let css = "html { font: 16px serif } div { font: 20px serif; width: 2lh; height: 1rlh } \
                   p { font: 10px monospace; line-height: 1lh; width: 1lh; margin-left: 2rlh } \
                   span { line-height: 30px; width: 1lh }";
        let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[]), ("span", Some(1), &[])];
        let (mut p, ids) = page(css, spec);
        assert_eq!(p.value(ids[1], "width"), "48px");
        assert_eq!(p.value(ids[1], "height"), "19.2px");
        let (mut p, ids) = page(css, spec);
        p.dom.font_metrics = true;
        assert_eq!(p.value(ids[1], "width"), "50px");
        assert_eq!(p.value(ids[1], "height"), "20px");
        assert_eq!(p.value(ids[2], "line-height"), "25px");
        assert_eq!(p.value(ids[2], "width"), "25px");
        assert_eq!(p.value(ids[2], "margin-left"), "40px");
        assert_eq!(p.value(ids[3], "width"), "30px");
    }

    #[test]
    fn lh_and_rlh_of_the_roots_own_font_are_those_of_the_initial_one() {
        for unit in ["lh", "rlh"] {
            let css = format!("html {{ font: 100px monospace; line-height: 2{unit}; width: 1{unit} }}");
            let (mut p, ids) = page(&css, &[("html", None, &[])]);
            p.dom.font_metrics = true;
            assert_eq!(p.value(ids[0], "line-height"), "40px");
            assert_eq!(p.value(ids[0], "width"), "40px");
            let css = format!("html {{ line-height: 100px; font-size: 2{unit}; width: 1{unit} }}");
            let (mut p, ids) = page(&css, &[("html", None, &[])]);
            p.dom.font_metrics = true;
            assert_eq!(p.value(ids[0], "font-size"), "40px");
            assert_eq!(p.value(ids[0], "width"), "100px");
        }
    }

    #[test]
    fn revert_rule_goes_to_the_previous_rule() {
        let one: &[Spec] = &[("div", None, &[("id", "t")])];
        let color = |css: &str| {
            let (mut p, ids) = page(css, one);
            p.value(ids[0], "color")
        };
        let green = "rgb(0, 128, 0)";
        assert_eq!(color("#t { color: green } #t { color: red; color: revert-rule }"), green);
        assert_eq!(color("#t { color: red } #t#t#t { color: red; color: revert-rule } #t#t { color: green }"), green);
        assert_eq!(color("#t { color: revert-rule !important } #t { color: green }"), green);
        assert_eq!(color("@layer { #t { color: revert-rule !important } } #t { color: green }"), green);
        assert_eq!(color("#t { color: green } #t { color: revert-rule !important }"), green);
        assert_eq!(color("@layer { #t { color: green } } @layer { #t { color: red; color: revert-rule } }"), green);
        assert_eq!(color("@layer { #t { color: red } } @layer { #t { color: green } #t { color: red; color: revert-rule } }"), green);
        assert_eq!(color("@layer { #t { color: green } } @layer { #t { color: red } #t { color: revert-layer } } @layer { #t { color: revert-rule } }"), green);
        assert_eq!(color("#t { color: revert-rule }"), "rgb(0, 0, 0)");
        let (mut p, ids) = page("#t { color: red } #t { color: green }", one);
        p.engine.set_inline_style(ids[0], Some("color: red; color: revert-rule")).unwrap();
        assert_eq!(p.value(ids[0], "color"), green);
        let (mut p, ids) = page("#t { --a: red; --b: green } #t { --a: green; --b: revert-rule } #t { --a: revert-rule; --b: revert-rule }", one);
        assert_eq!(p.value(ids[0], "--a"), "green");
        assert_eq!(p.value(ids[0], "--b"), "green");
        let (mut p, ids) =
            page("#t { z-index: 1 } #t { z-index: 2 } #t { z-index: revert-rule } #t { z-index: revert-rule } #t { will-change: revert-rule, top }", one);
        assert_eq!(p.value(ids[0], "z-index"), "2");
        assert_eq!(p.value(ids[0], "will-change"), "auto");
    }

    fn greens(css: &str, spec: &[Spec]) -> Vec<bool> {
        let (mut p, ids) = page(&format!(":where(*) {{ background-color: black }} {css}"), spec);
        ids.iter().map(|id| p.value(*id, "background-color") == "rgb(0, 128, 0)").collect()
    }

    #[test]
    fn scope_roots_and_limits() {
        let g = "{ background-color: green }";
        let a_span: &[Spec] = &[("div", None, &[("class", "a")]), ("span", Some(0), &[])];
        assert_eq!(greens(&format!("@scope (.a) {{ span {g} }}"), a_span), [false, true]);
        assert_eq!(greens(&format!("@scope (.a) {{ .a {g} }}"), a_span), [false, false]);
        assert_eq!(greens(&format!("@scope (.a) {{ :scope {g} }}"), a_span), [true, false]);
        assert_eq!(greens(&format!("@scope (.a) {{ > span {g} }}"), a_span), [false, true]);
        assert_eq!(greens(&format!("@scope (.a) {{ & > span {g} }}"), a_span), [false, true]);
        assert_eq!(greens("@scope (.a) { background-color: green }", a_span), [true, false]);
        assert_eq!(greens(&format!("@scope (.a) {{ @media all {{ span {g} }} }}"), a_span), [false, true]);
        assert_eq!(greens(&format!("@scope (.zz) {{ span {g} }}"), a_span), [false, false]);
        let limited: &[Spec] = &[
            ("div", None, &[("class", "a")]),
            ("div", Some(0), &[("class", "b")]),
            ("span", Some(1), &[]),
            ("div", Some(0), &[("class", "c")]),
            ("span", Some(3), &[]),
        ];
        assert_eq!(greens(&format!("@scope (.a) to (.c) {{ span {g} }}"), limited), [false, false, true, false, false]);
        assert_eq!(greens(&format!("@scope (.a) to (.b, .c) {{ * {g} }}"), limited), [false, false, false, false, false]);
        assert_eq!(greens(&format!("@scope (.a) to (:scope > .b) {{ * {g} }}"), limited), [false, false, false, true, true]);
        assert_eq!(greens(&format!("@scope (.a) to (> .b) {{ * {g} }}"), limited), [false, false, false, true, true]);
        assert_eq!(greens(&format!("@scope (.a) to (:scope) {{ * {g} }}"), limited), [false, false, false, false, false]);
        assert_eq!(greens(&format!("@scope (.a) to (.b > *) {{ * {g} }}"), limited), [false, true, false, true, true]);
        let two_roots: &[Spec] = &[
            ("div", None, &[("class", "a")]),
            ("div", Some(0), &[]),
            ("div", Some(1), &[("class", "a")]),
            ("div", Some(2), &[("class", "b")]),
            ("div", Some(3), &[("class", "c")]),
        ];
        assert_eq!(greens(&format!("@scope (.a) to (:scope > .b) {{ .c {g} }}"), two_roots), [false, false, false, false, true]);
        assert_eq!(greens(&format!("@scope (.a) to (.b) {{ .c {g} }}"), two_roots), [false, false, false, false, false]);
        let siblings: &[Spec] = &[("div", None, &[("class", "a")]), ("div", Some(0), &[("class", "a")]), ("div", Some(0), &[("class", "c")])];
        assert_eq!(greens(&format!("@scope (.a) {{ :scope + .c {g} }}"), siblings), [false, false, false]);
        assert_eq!(greens(&format!("@scope (.a) {{ :scope > :scope {g} }}"), siblings), [false, false, false]);
    }

    #[test]
    fn nested_scopes() {
        let g = "{ background-color: green }";
        let spec: &[Spec] = &[
            ("main", None, &[]),
            ("div", Some(0), &[("class", "a")]),
            ("div", Some(1), &[("class", "b")]),
            ("span", Some(2), &[]),
            ("span", Some(1), &[]),
            ("div", Some(0), &[("class", "b")]),
            ("span", Some(5), &[]),
            ("div", Some(1), &[]),
            ("div", Some(7), &[("class", "b")]),
            ("span", Some(8), &[]),
        ];
        let only = |css: &str| greens(css, spec).iter().enumerate().filter(|(_, g)| **g).map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(only(&format!("@scope (.a) {{ @scope (.b) {{ span {g} }} }}")), [3, 9]);
        assert_eq!(only(&format!("@scope (.b) {{ @scope (.a) {{ span {g} }} }}")), Vec::<usize>::new());
        assert_eq!(only(&format!("@scope (.a) {{ @scope (:scope > .b) {{ span {g} }} }}")), [3]);
        assert_eq!(only(&format!("@scope (.a) {{ @scope (:scope) {{ span {g} }} }}")), [3, 4, 9]);
        assert_eq!(only(&format!("@scope (.a) to (.b) {{ @scope (div) {{ span {g} }} }}")), [9]);
        assert_eq!(only(&format!("@scope (.a) {{ @scope (> .b) {{ :scope {g} span {g} }} }}")), [2, 3]);
        assert_eq!(only(&format!("@scope (.a) {{ @scope (> div > .b) {{ span {g} }} }}")), [9]);
        assert_eq!(only(&format!(".a {{ @scope (.b) {{ span {g} }} }}")), [3, 9]);
        assert_eq!(only(&format!(".a {{ @scope (> .b) {{ span {g} }} }}")), [3]);
        assert_eq!(only(&format!("main > .b {{ @scope {{ span {g} }} }}")), [6]);
        assert_eq!(only(&format!("@scope (.a) to (.b) {{ @scope (.b) {{ span {g} }} }}")), Vec::<usize>::new());
        assert_eq!(only(&format!("@scope (.a) {{ .b {{ span {g} }} }}")), [3, 9]);
        assert_eq!(only(&format!(".a {{ @scope (& > .b) {{ span {g} }} }}")), [3]);
        let deep = format!("@scope (.a) {{ {}span {g}{} }}", "@scope (:scope) { ".repeat(29), " }".repeat(29));
        assert_eq!(only(&deep), [3, 4, 9]);
        let never = format!("{}span {g}{}", "@scope (.a) { ".repeat(30), " }".repeat(30));
        assert_eq!(only(&never), Vec::<usize>::new());
    }

    #[test]
    fn scope_proximity_and_specificity() {
        let spec: &[Spec] = &[
            ("div", None, &[("class", "light")]),
            ("p", Some(0), &[("id", "i1")]),
            ("div", Some(1), &[("class", "dark")]),
            ("p", Some(2), &[("id", "i2")]),
            ("div", Some(3), &[("class", "light")]),
            ("p", Some(4), &[("id", "i3")]),
        ];
        let css = "@scope (.light) { [id] { z-index: 1 } } @scope (.dark) { [id] { z-index: 2 } }";
        let (mut p, ids) = page(css, spec);
        assert_eq!([p.value(ids[1], "z-index"), p.value(ids[3], "z-index"), p.value(ids[5], "z-index")], ["1", "2", "1"]);
        let one: &[Spec] = &[("div", None, &[("class", "a"), ("id", "m")]), ("div", Some(0), &[("class", "b")]), ("span", Some(1), &[("id", "item")])];
        let z = |css: &str, node: usize| {
            let (mut p, ids) = page(css, one);
            p.value(ids[node], "z-index")
        };
        assert_eq!(z("@scope (.b) { [id] { z-index: 1 } } @scope (.a) { [id] { z-index: 2 } }", 2), "1");
        assert_eq!(z("@scope (.a) { span[id] { z-index: 1 } } @scope (.b) { [id] { z-index: 2 } }", 2), "1");
        assert_eq!(z("@scope (#m) { .b { z-index: 1 } } .b { z-index: 2 }", 1), "1");
        assert_eq!(z(".b { z-index: 2 } @scope (#m) { .b { z-index: 1 } }", 1), "1");
        assert_eq!(z("div.b { z-index: 2 } @scope (#m) { .b { z-index: 1 } }", 1), "2");
        assert_eq!(z("@scope (#m) { & .b { z-index: 1 } } :where(#m) .b { z-index: 2 }", 1), "1");
        assert_eq!(z("@scope (#m) { :scope .b { z-index: 1 } } .a .b { z-index: 2 }", 1), "1");
        assert_eq!(z("@scope (#m) { :scope .b { z-index: 1 } } div.a .b { z-index: 2 }", 1), "2");
        assert_eq!(z("@scope (#m) { > .b { z-index: 1 } } :where(#m) > .b { z-index: 2 }", 1), "1");
        assert_eq!(z("@layer x { .b { z-index: 2 } } @layer y { @scope (#m) { .b { z-index: 1 !important } } } .b { z-index: 3 }", 1), "1");
    }

    #[test]
    fn scope_without_a_start_and_bad_preludes() {
        let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[("class", "a")]), ("span", Some(1), &[]), ("div", Some(0), &[]), ("span", Some(3), &[])];
        let mut p = Page::new();
        let sheet = p.sheet("@scope { span { z-index: 1 } } @scope to (.a) { div { z-index: 2 } }");
        let ids = p.tree(spec);
        assert_eq!([p.value(ids[2], "z-index"), p.value(ids[4], "z-index")], ["1", "1"]);
        assert_eq!([p.value(ids[1], "z-index"), p.value(ids[3], "z-index")], ["auto", "2"]);
        assert!(p.engine.set_sheet_scope_root(sheet, Some(ids[1])));
        assert_eq!([p.value(ids[2], "z-index"), p.value(ids[4], "z-index")], ["1", "auto"]);
        for bad in [
            "@scope ()",
            "@scope to ()",
            "@scope (.c <> .d)",
            "@scope (.a, .c <> .d)",
            "@scope (div::before)",
            "@scope (.a) to (div::before)",
            "@scope div",
            "@scope (.a) unknown (.c)",
            "@scope (.a) to unknown (.c)",
            "@scope 1px",
            "@scope to",
            "@scope (.a) from (.c)",
        ] {
            let (mut p, ids) = page(&format!("{bad} {{ span {{ z-index: 1 }} }} span {{ color: green }}"), spec);
            assert_eq!(p.value(ids[2], "z-index"), "auto", "{bad}");
            assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)", "{bad}");
        }
        for good in [
            "@scope (.a)",
            "@scope (.a + .b)",
            "@scope (.a:hover, #b, div)",
            "@scope (.a)to (.b)",
            "@scope",
            "@scope to (.zz)",
            "@scope (.a) to (&)",
            "@scope (.a) to (> .b)",
        ] {
            let mut p = Page::new();
            let sheet = p.sheet(&format!("{good} {{ span {{ z-index: 1 }} }}"));
            assert_eq!(p.engine.sheet_stats(sheet).map(|s| (s.invalid_rules, s.ignored_at_rules, s.style_rules)), Some((0, 0, 1)), "{good}");
        }
    }

    #[test]
    fn nested_scopes_on_a_deep_tree_run_into_the_match_budget() {
        let mut spec: Vec<Spec> = vec![("div", None, &[])];
        for i in 0..400usize {
            spec.push(("div", Some(i), &[]));
        }
        let css = format!("{}* {{ z-index: 1 }}{}", "@scope (div) to (:scope div div div) { ".repeat(12), " }".repeat(12));
        let start = crate::tests::growth::CpuTimer::start();
        let (mut p, ids) = page(&css, &spec);
        let _ = p.value(ids[400], "z-index");
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "took {:?}", start.elapsed());
    }

    #[test]
    fn attr_takes_types_and_defaults_to_the_empty_string() {
        let spec: &[Spec] =
            &[("div", None, &[("data-n", "10"), ("data-len", "calc(1px + 3px)"), ("data-color", "red"), ("data-bad", "var(--x)"), ("data-s", "a\"b")])];
        let value = |decl: &str, name: &str| {
            let (mut p, ids) = page(&format!("div {{ {decl} }}"), spec);
            p.value(ids[0], name)
        };
        assert_eq!(value("width: attr(data-n px)", "width"), "10px");
        assert_eq!(value("width: calc(attr(data-n px) + 1px)", "width"), "11px");
        assert_eq!(value("width: attr(data-n %)", "width"), "10%");
        assert_eq!(value("z-index: attr(data-n number)", "z-index"), "10");
        assert_eq!(value("width: attr(data-len type(<length>))", "width"), "4px");
        assert_eq!(value("width: attr(data-color type(<length>), 7px)", "width"), "7px");
        assert_eq!(value("width: attr(data-color type(<length>))", "width"), "auto");
        assert_eq!(value("background-color: attr(data-color type(<color>))", "background-color"), "rgb(255, 0, 0)");
        assert_eq!(value("background-color: attr(data-bad type(<color>), green)", "background-color"), "rgb(0, 128, 0)");
        assert_eq!(value("width: attr(data-n type(nonsense), 3px)", "width"), "3px");
        assert_eq!(value("width: attr(missing px, 5px)", "width"), "5px");
        assert_eq!(value("width: attr(missing px)", "width"), "auto");
        for (text, syntax, initial, computed) in [
            ("1px   2px", "<length>+", "0px", "1px 2px"),
            ("1px, calc(1px + 1px)", "<length>#", "0px", "1px, 2px"),
            ("50%", "<percentage>", "0%", "50%"),
            ("calc(20% + 5%)", "<percentage>", "0%", "25%"),
            ("0.5turn", "<angle>", "0deg", "180deg"),
            ("calc(1turn / 4)", "<angle>", "0deg", "90deg"),
            ("100ms", "<time>", "0s", "0.1s"),
            ("96dpi", "<resolution>", "3dppx", "1dppx"),
            ("-1dppx", "<resolution>", "3dppx", "3dppx"),
            ("Some-Name", "<custom-ident>", "unset-name", "Some-Name"),
            ("inherit", "<custom-ident>", "unset-name", "unset-name"),
            ("'a b'", "<string>", "'none'", "\"a b\""),
            ("big", "small | big", "small", "big"),
            ("BIG", "small | big", "small", "small"),
            ("7", "<integer>", "0", "7"),
            ("7.5", "<integer>", "0", "0"),
            ("rotate(1turn)", "<transform-function>", "scale(3)", "rotate(360deg)"),
            ("scale(2) skewX(0deg)", "<transform-list>", "scale(3)", "scale(2) skewX(0deg)"),
            ("1px 2px", "<length>", "0px", "0px"),
        ] {
            let mut p = Page::new();
            p.engine.register_property("--typed", syntax, false, Some(initial)).unwrap();
            p.sheet(&format!("div {{ --typed: attr(data-v type({syntax})) }}"));
            let ids = p.tree(&[("div", None, &[("data-v", text)])]);
            assert_eq!(p.value(ids[0], "--typed"), computed, "{text} as {syntax}");
        }
        let (mut p, ids) = page("div::before { content: attr(missing) } div::after { content: attr(data-s) attr(data-n raw-string) attr(missing, 'f') }", spec);
        p.engine.restyle(&p.dom);
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[0], crate::Pseudo::Before, "content").as_deref(), Some("\"\""));
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[0], crate::Pseudo::After, "content").as_deref(), Some("\"a\\\"b\" \"10\" \"f\""));
    }

    #[test]
    fn hidden_lines_keep_their_width_for_inheritance() {
        let css = "div { border-top: 5px none; outline: 4px none } p { border-top-style: solid; border-top-width: inherit; outline-style: solid; outline-width: inherit }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "border-top-width"), "0px");
        assert_eq!(p.value(ids[0], "border-block-start-width"), "0px");
        assert_eq!(p.value(ids[0], "outline-width"), "4px", "css-ui-4 and Chrome 158 keep it with outline-style: none");
        assert_eq!(p.value(ids[1], "border-top-width"), "5px");
        assert_eq!(p.value(ids[1], "outline-width"), "4px");
        let (mut p, ids) = page("div { border-style: hidden; border-width: 5px }", &[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "border-left-width"), "0px");
        assert_eq!(p.value(ids[0], "border-width"), "0px");
    }

    #[test]
    fn attribute_values_cannot_become_urls() {
        let spec: &[Spec] = &[
            ("div", None, &[("data-u", "http://example.test/a.png"), ("data-url", "url(http://example.test/a.png)"), ("data-set", "image-set('x.png' 1x)")]),
            ("p", Some(0), &[]),
        ];
        let image = |css: &str, node: usize| {
            let (mut p, ids) = page(css, spec);
            p.value(ids[node], "background-image")
        };
        assert_eq!(image("div { background-image: image-set(attr(data-u)) }", 0), "none");
        assert_eq!(image("div { background-image: image-set(attr(data-u, 'x.png') 1x) }", 0), "none");
        assert_eq!(image("div { background-image: src(attr(data-u)) }", 0), "none");
        assert_eq!(image("div { --x: attr(data-u); background-image: image-set(var(--x)) }", 0), "none");
        assert_eq!(image("div { --x: attr(data-u); --y: var(--x); background-image: image-set(var(--y) 2x) }", 0), "none");
        assert_eq!(image("div { --x: attr(data-u) } p { background-image: image-set(var(--x)) }", 1), "none");
        assert_eq!(image("div { --x: attr(data-u) } p { background-image: image-set(inherit(--x)) }", 1), "none");
        assert_eq!(image("div { background-image: attr(data-url type(<url>)) }", 0), "none");
        assert_eq!(image("div { background-image: attr(data-url type(*)) }", 0), "none");
        assert_eq!(image("div { background-image: attr(data-set type(<image>)) }", 0), "none");
        assert_eq!(image("div { --x: attr(data-u) } p { --x: 'ok.png'; background-image: image-set(var(--x)) }", 1), "image-set(url(\"ok.png\") 1dppx)");
        assert_eq!(image("div { --img: 'a.png'; background-image: image-set(var(--img) 2x) }", 0), "image-set(url(\"a.png\") 2dppx)");
        assert_eq!(image("div { --x: attr(data-u); background-image: image-set('b.png' 1x); color: var(--x, red) }", 0), "image-set(url(\"b.png\") 1dppx)");
        let (mut p, ids) = page("div { --x: attr(data-u) } div::before { content: var(--x) attr(data-u) }", spec);
        p.engine.restyle(&p.dom);
        assert_eq!(
            p.engine.pseudo_computed_value(&p.dom, ids[0], crate::Pseudo::Before, "content").as_deref(),
            Some("\"http://example.test/a.png\" \"http://example.test/a.png\"")
        );
    }

    #[test]
    fn logical_border_radii_follow_the_writing_mode() {
        let css = "div { border-start-start-radius: 1px; border-start-end-radius: 2px; border-end-end-radius: 3px; border-end-start-radius: 4px } \
                   .rtl { direction: rtl } .vrl { writing-mode: vertical-rl } .vlr { writing-mode: vertical-lr }";
        let spec: &[Spec] =
            &[("div", None, &[]), ("div", Some(0), &[("class", "rtl")]), ("div", Some(0), &[("class", "vrl")]), ("div", Some(0), &[("class", "vlr rtl")])];
        let (mut p, ids) = page(css, spec);
        let corners = |p: &mut Page, node: NodeId| {
            ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"].map(|name| p.value(node, name))
        };
        assert_eq!(corners(&mut p, ids[0]), ["1px", "2px", "3px", "4px"]);
        assert_eq!(corners(&mut p, ids[1]), ["2px", "1px", "4px", "3px"]);
        assert_eq!(corners(&mut p, ids[2]), ["4px", "1px", "2px", "3px"]);
        assert_eq!(corners(&mut p, ids[3]), ["2px", "3px", "4px", "1px"]);
        assert_eq!(p.value(ids[1], "border-start-start-radius"), "1px");
        assert_eq!(p.value(ids[0], "border-radius"), "1px 2px 3px 4px");
        let (mut p, ids) = page("div { border-radius: 9px; border-end-end-radius: 5px 6px; border-top-left-radius: 7px }", &[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "border-radius"), "7px 9px 5px / 7px 9px 6px");
    }

    #[test]
    fn registered_custom_properties_compute_by_type() {
        let css = "@property --w { syntax: '<length>'; inherits: true; initial-value: 0px } \
                   @property --c { syntax: '<color>'; inherits: false; initial-value: black } \
                   @property --n { syntax: '<number>+'; inherits: true; initial-value: 1 } \
                   @property --p { syntax: '<length-percentage> | auto'; inherits: true; initial-value: auto } \
                   @property --a { syntax: '<angle>#'; inherits: true; initial-value: 0deg } \
                   @property --u { syntax: '*'; inherits: true } \
                   div { font-size: 20px; --w: 2em; --c: RED; --n: calc(1 + 1) 3.0; --p: calc(1em + 10%); --a: 0.5turn, 100grad; --u: 2em; --t: 1em } \
                   p { font-size: 10px; width: var(--w); margin-left: var(--u); padding-left: var(--p); --c: currentColor }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "--w"), "40px");
        assert_eq!(p.value(ids[0], "--c"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[0], "--n"), "2 3");
        assert_eq!(p.value(ids[0], "--p"), "calc(10% + 20px)");
        assert_eq!(p.value(ids[0], "--a"), "180deg, 90deg");
        assert_eq!(p.value(ids[0], "--u"), "2em");
        assert_eq!(p.value(ids[0], "--t"), "1em");
        assert_eq!(p.value(ids[1], "--w"), "40px");
        assert_eq!(p.value(ids[1], "width"), "40px");
        assert_eq!(p.value(ids[1], "margin-left"), "20px");
        assert_eq!(p.value(ids[1], "padding-left"), "calc(10% + 20px)");
        assert_eq!(p.value(ids[1], "--c"), "rgb(0, 0, 0)");
    }

    #[test]
    fn registered_values_compute_as_wpt_expects() {
        let cases: &[(&str, &str, &str)] = &[
            ("<length>", "12px", "12px"),
            ("<length>", "14em", "140px"),
            ("<length>", "1in", "96px"),
            ("<length>", "2.54cm", "96px"),
            ("<length>", "6pc", "96px"),
            ("<length>", "72pt", "96px"),
            ("<length>", "10lh", "200px"),
            ("<length-percentage>", "17em", "170px"),
            ("<length-percentage>", "18%", "18%"),
            ("<length-percentage>", "calc(19em - 2%)", "calc(-2% + 190px)"),
            ("<length>#", "10px, 3em", "10px, 30px"),
            ("<length>#", "4em ,9px", "40px, 9px"),
            ("<length-percentage>#", "calc(50% + 1em), 4px", "calc(50% + 10px), 4px"),
            ("<length>+", "10px 3em", "10px 30px"),
            ("<length-percentage>+", "calc(50% + 1em) 4px", "calc(50% + 10px) 4px"),
            ("<integer>", "calc(15 + 15)", "30"),
            ("<integer>", "calc(2.4)", "2"),
            ("<integer>", "calc(2.6)", "3"),
            ("<integer>", "calc(2.6 + 3.1)", "6"),
            ("<integer>+", "15 calc(2.4) calc(2.6)", "15 2 3"),
            ("<number>", "calc(24 / 10)", "2.4"),
            ("<number>+", "15 calc(15 + 15) calc(24 / 10)", "15 30 2.4"),
            ("<color>", "#ff0000", "rgb(255, 0, 0)"),
            ("<color>", "#badbee33", "rgba(186, 219, 238, 0.2)"),
            ("<color>", "tomato", "rgb(255, 99, 71)"),
            ("<color>", "currentcolor", "rgb(0, 0, 255)"),
            ("<color>", "color-mix(in srgb, black, white)", "color(srgb 0.5 0.5 0.5)"),
            ("<color>", "color-mix(in srgb, currentcolor, red)", "color(srgb 0.5 0 0.5)"),
            ("<color>", "light-dark(currentcolor, red)", "rgb(0, 0, 255)"),
            ("<color>", "light-dark(lime, red)", "rgb(0, 255, 0)"),
            ("*", "tomato", "tomato"),
            ("tomato | plum", "plum", "plum"),
            ("tomato | plum | <color>", "plum", "plum"),
            ("*", "-50grad", "-50grad"),
            ("<angle>", "400grad", "360deg"),
            ("<angle>", "calc(360deg + 400grad)", "720deg"),
            ("<time>", "1000ms", "1s"),
            ("<time>", "calc(1000ms + 1s)", "2s"),
            ("<resolution>", "96dpi", "1dppx"),
            ("<resolution>", "calc(1dppx + 96dpi)", "2dppx"),
            ("*", "url(why)", "url(why)"),
        ];
        for (syntax, value, expected) in cases {
            let css = format!(
                "@property --x {{ syntax: '{syntax}'; inherits: false{} }} div {{ font-size: 10px; line-height: 20px; color: blue; --x: {value} }}",
                if *syntax == "*" { "" } else { "; initial-value: plum" }
            );
            let css = if syntax.contains("plum") || *syntax == "*" {
                css
            } else {
                css.replace("; initial-value: plum", &format!("; initial-value: {}", initial_for(syntax)))
            };
            let (mut p, ids) = page(&css, &[("div", None, &[])]);
            assert_eq!(p.value(ids[0], "--x"), *expected, "{syntax}: {value}");
        }
        let mut p = Page::new();
        let a = p.sheet("@property --u { syntax: '<url>'; inherits: true; initial-value: url(about:blank) } div { --u: url(pic.png) }");
        let b = p.sheet("p { background-image: var(--u) }");
        assert!(p.engine.set_sheet_base_url(a, Some("https://a.test/one/sheet.css")));
        assert!(p.engine.set_sheet_base_url(b, Some("https://b.test/two/sheet.css")));
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "--u"), "url(\"https://a.test/one/pic.png\")");
        assert_eq!(p.value(ids[1], "background-image"), "url(\"https://a.test/one/pic.png\")");
    }

    fn initial_for(syntax: &str) -> &'static str {
        let kind = syntax.trim_end_matches(['#', '+']);
        match kind {
            "<length>" | "<length-percentage>" => "0px",
            "<integer>" | "<number>" => "0",
            "<color>" => "black",
            "<angle>" => "0deg",
            "<time>" => "0s",
            "<resolution>" => "1dppx",
            _ => "plum",
        }
    }

    #[test]
    fn typed_values_that_grow_past_the_cap_are_invalid() {
        let reds = "red ".repeat(400_000);
        let css =
            format!("@property --c {{ syntax: '<color>+'; inherits: true; initial-value: black }} div {{ --c: {reds}; color: green }} p {{ --c: red blue }}");
        let (mut p, ids) = page(&css, &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "--c"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "--c"), "rgb(255, 0, 0) rgb(0, 0, 255)");
    }

    #[test]
    fn nesting_selector_edge_cases() {
        let spec: &[Spec] = &[("div", None, &[("class", "a")]), ("p", Some(0), &[("class", "b")]), ("q", Some(1), &[("class", "c")])];
        let (mut p, ids) = page("p { color: green } *, ::before { & * { color: red } }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        let (mut p, ids) = page(".zz { :is(.b, !&) { color: green } :is(.c, :unknown(div, &)) { color: green } .b { margin-top: 1px } }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        let (mut p, ids) = page("& { color: red } :where(&) { color: green } & { margin-top: 1px } div { margin-top: 2px }", spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[0], "margin-top"), "2px");
        let (mut p, ids) = page("div { color: green } p:has(q) { :has(> &) { color: red } & { margin-top: 3px } }", spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "3px");
        let (mut p, ids) = page("p { :has(> &) { color: green } }", spec);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn before_and_after_get_their_own_styles() {
        use crate::Pseudo;
        let css = "q { color: blue; font-size: 20px } q::before { content: 'x'; color: red; margin-left: 1em } q:after { color: inherit } \
                   p::before:hover { color: red } div::before { color: red !important; color: green }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("q", Some(0), &[]), ("p", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        let value = |p: &Page, node: NodeId, pseudo: Pseudo, name: &str| p.engine.pseudo_style(node, pseudo).and_then(|s| s.value(name));
        assert_eq!(value(&p, ids[1], Pseudo::Before, "color").as_deref(), Some("rgb(255, 0, 0)"));
        assert_eq!(value(&p, ids[1], Pseudo::Before, "content").as_deref(), Some("\"x\""));
        assert_eq!(value(&p, ids[1], Pseudo::Before, "font-size").as_deref(), Some("20px"));
        assert_eq!(value(&p, ids[1], Pseudo::Before, "margin-left").as_deref(), Some("20px"));
        assert!(p.engine.pseudo_style(ids[1], Pseudo::After).is_none());
        assert!(p.engine.pseudo_style(ids[0], Pseudo::Before).is_none());
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[1], Pseudo::After, "color").as_deref(), Some("rgb(0, 0, 255)"));
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[1], Pseudo::After, "content").as_deref(), Some("none"));
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::Before, "color").as_deref(), Some("rgb(255, 0, 0)"));
        assert!(p.engine.pseudo_style_of(&p.dom, ids[2], Pseudo::Before).is_none());
        assert!(p.engine.pseudo_style_of(&p.dom, ids[0], Pseudo::After).is_none());
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[1], "content"), "normal");
        let (mut p, ids) = page("q { display: none } q::before { content: 'x' }", &[("div", None, &[]), ("q", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        assert!(p.engine.pseudo_style(ids[1], Pseudo::Before).is_none());
    }

    #[test]
    fn content_none_on_an_element_computes_to_normal() {
        use crate::Pseudo;
        let (mut p, ids) = page("div, div::before, div::marker { content: none } p::before { content: 'x' }", &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "content"), "normal");
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::Before, "content").as_deref(), Some("none"));
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::Marker, "content").as_deref(), Some("none"));
        assert_eq!(p.value(ids[1], "content"), "normal");
    }

    #[test]
    fn property_rules_follow_layer_order() {
        let green = "@property --foo { syntax: '<color>'; inherits: false; initial-value: green }";
        let red = "@property --foo { syntax: '<color>'; inherits: false; initial-value: red }";
        let spec: &[Spec] = &[("div", None, &[]), ("q", Some(0), &[])];
        let (mut p, ids) = page(&format!("q {{ color: var(--foo) }} {green} @layer {{ {red} }}"), spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        let (mut p, ids) = page(&format!("@layer base, override; q {{ color: var(--foo) }} @layer override {{ {green} }} @layer base {{ {red} }}"), spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        let (mut p, ids) = page(&format!("q {{ color: var(--foo) }} @layer a {{ {red} {green} }}"), spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
    }

    fn keyframe_opacity(p: &mut Page, name: &str) -> Vec<(f64, String)> {
        p.engine.keyframes(name).unwrap().frames().iter().map(|frame| (frame.offset, frame.block.property_value("opacity"))).collect()
    }

    #[test]
    fn keyframes_names_cascade_by_layer_then_order() {
        let mut p = Page::new();
        p.sheet("@keyframes a { from { opacity: 0.1 } } @keyframes \"a\" { from { opacity: 0.2 } }");
        assert_eq!(keyframe_opacity(&mut p, "a"), [(0.0, "0.2".into())]);
        let mut p = Page::new();
        p.sheet("@keyframes b { to { opacity: 0.3 } } @layer { @keyframes b { to { opacity: 0.4 } } }");
        assert_eq!(keyframe_opacity(&mut p, "b"), [(1.0, "0.3".into())]);
        let mut p = Page::new();
        p.sheet("@layer low, high; @layer high { @keyframes c { to { opacity: 0.5 } } } @layer low { @keyframes c { to { opacity: 0.6 } } }");
        assert_eq!(keyframe_opacity(&mut p, "c"), [(1.0, "0.5".into())]);
        assert!(p.engine.keyframes("C").is_none());
        assert!(p.engine.keyframes("none").is_none());
    }

    #[test]
    fn keyframes_follow_media_supports_and_sheet_state() {
        let mut p = Page::new();
        p.sheet("@media (min-width: 1000px) { @keyframes wide { to { opacity: 1 } } } @supports (bogus: 1) { @keyframes never { to { opacity: 1 } } }");
        assert!(p.engine.keyframes("wide").is_none());
        assert!(p.engine.keyframes("never").is_none());
        p.engine.set_device(Device { width: 1200.0, ..Device::default() });
        assert!(p.engine.keyframes("wide").is_some());
        let sheet = p.engine.add_sheet("@keyframes printed { to { opacity: 1 } }", Origin::Author, "print", None).unwrap();
        assert!(p.engine.keyframes("printed").is_none());
        p.engine.set_sheet_media(sheet, "all");
        assert!(p.engine.keyframes("printed").is_some());
        p.engine.set_sheet_disabled(sheet, true);
        assert!(p.engine.keyframes("printed").is_none());
        p.engine.set_sheet_disabled(sheet, false);
        p.engine.set_sheet_text(sheet, "@keyframes renamed { to { opacity: 1 } }");
        assert!(p.engine.keyframes("printed").is_none());
        assert!(p.engine.keyframes("renamed").is_some());
        p.engine.remove_sheet(sheet);
        assert!(p.engine.keyframes("renamed").is_none());
        let nested = p.sheet("div { @keyframes inner { to { opacity: 1 } } }");
        assert!(p.engine.keyframes("inner").is_none());
        assert_eq!(p.engine.sheet_stats(nested).map(|s| s.ignored_at_rules), Some(0));
    }

    #[test]
    fn author_keyframes_win_over_user_agent_ones() {
        let mut p = Page::new();
        p.engine.add_sheet("@keyframes k { to { opacity: 0.7 } }", Origin::UserAgent, "", None).unwrap();
        p.sheet("@keyframes k { to { opacity: 0.8 } }");
        p.engine.add_sheet("@keyframes k { to { opacity: 0.9 } }", Origin::UserAgent, "", None).unwrap();
        assert_eq!(keyframe_opacity(&mut p, "k"), [(1.0, "0.8".into())]);
    }

    #[test]
    fn a_sheet_with_keyframes_restyles_only_the_elements_that_name_them() {
        let spec: &[Spec] = &[("div", None, &[]), ("p", Some(0), &[])];
        let (mut p, ids) = page("p { color: blue }", spec);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        let before = p.engine.restyle_stats();
        let sheet = p.sheet("@keyframes spin { to { opacity: 0 } }");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!((p.engine.restyle_stats().full - before.full, p.engine.restyle_stats().elements - before.elements), (0, 0));
        assert_eq!(p.engine.sheet_stats(sheet).map(|s| (s.ignored_at_rules, s.invalid_rules)), Some((0, 0)));
        let before = p.engine.restyle_stats();
        p.engine.remove_sheet(sheet);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!((p.engine.restyle_stats().full - before.full, p.engine.restyle_stats().elements - before.elements), (0, 0));
    }

    #[test]
    fn replacing_a_sheet_forgets_its_layer_order() {
        let mut p = Page::new();
        let ids = p.tree(&[("div", None, &[]), ("q", Some(0), &[])]);
        let old = p
            .engine
            .add_sheet("@layer second, first; @layer second { q { color: green } } @layer first { q { color: red } }", Origin::Author, "", None)
            .unwrap();
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        p.engine.remove_sheet(old);
        p.engine.add_sheet("@layer first { q { color: red } } @layer second { q { color: green } }", Origin::Author, "", None).unwrap();
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn important_revert_layer_goes_to_earlier_layers() {
        let css = "@layer { q { color: green } } @layer { q { color: red; color: red !important; color: revert-layer !important } } \
                   @layer { q { color: red; color: red !important } }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("q", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        let css = "@layer a { q { color: green !important } } @layer b { q { color: revert-layer !important } } q { color: red }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("q", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        let css = "@layer a { q { color: green } } @layer b { q { color: revert-layer } } @layer a { q { margin-top: 1px } }";
        let (mut p, ids) = page(css, &[("div", None, &[]), ("q", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn revert_layer_from_var_fallback() {
        let (mut p, ids) = page(
            "@layer { #child { --x:PASS; margin: 1px; padding-left: 1px; } }
             @layer { #parent { --x:FAIL; margin: -1px; padding-left: -1px; }
                      #child { --x: var(--unknown, revert-layer); margin: var(--unknown, revert-layer); padding-left: var(--unknown, revert-layer); } }",
            &[("div", None, &[("id", "parent")]), ("div", Some(0), &[("id", "child")])],
        );
        assert_eq!(p.value(ids[1], "--x"), "PASS");
        assert_eq!(p.value(ids[1], "margin"), "1px");
        assert_eq!(p.value(ids[1], "margin-left"), "1px");
        assert_eq!(p.value(ids[1], "padding-left"), "1px");
    }

    #[test]
    fn revert_from_var_fallback() {
        let shared = Shared::new(&["body { display: block; margin: 8px }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        p.sheet("body.revert { --x:FAIL; margin: -1px; display: grid; --x: var(--unknown, revert); margin: var(--unknown, revert); display: var(--unknown, revert); }");
        let ids = p.tree(&[("html", None, &[]), ("body", Some(0), &[("class", "revert")])]);
        assert_eq!(p.value(ids[1], "--x"), "");
        assert_eq!(p.value(ids[1], "margin"), "8px");
        assert_eq!(p.value(ids[1], "margin-left"), "8px");
        assert_eq!(p.value(ids[1], "display"), "block");
    }

    #[test]
    fn wide_keywords_from_var_fallback() {
        let (mut p, ids) = page(
            "#outer { color: transparent; border: 10px solid; } #inner { color: var(--unknown, initial); border-width: 10px; border-style: var(--unknown, inherit); }
             .outer1 { --color: green; } .outer2 { --color: var(--foo, unset); } .inner { color: var(--color); }
             .c { --a: var(--foo, inherit); --b: var(--a); }",
            &[
                ("body", None, &[]),
                ("div", Some(0), &[("id", "outer")]),
                ("div", Some(1), &[("id", "inner")]),
                ("div", Some(0), &[("class", "outer1")]),
                ("div", Some(3), &[("class", "outer2")]),
                ("div", Some(4), &[("class", "inner c")]),
            ],
        );
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[2], "border-top-style"), "solid");
        assert_eq!(p.value(ids[2], "border-top-width"), "10px");
        assert_eq!(p.value(ids[5], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[5], "--b"), "");
    }

    #[test]
    fn reverts_from_var_are_capped() {
        let layers = |n: usize| -> String {
            let mut css = String::from("@layer base { q { margin-top: 5px; --x: base } }");
            for i in 0..n {
                css.push_str(&format!("@layer l{i} {{ q {{ margin-top: var(--u, revert-layer); --x: var(--u, revert-layer) }} }}"));
            }
            css
        };
        let (mut p, ids) = page(&layers(crate::limits::VAR_REVERTS), &[("div", None, &[]), ("q", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "margin-top"), "5px");
        assert_eq!(p.value(ids[1], "--x"), "base");
        let (mut p, ids) = page(&layers(5000), &[("div", None, &[]), ("q", Some(0), &[])]);
        let started = crate::tests::growth::CpuTimer::start();
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        assert_eq!(p.value(ids[1], "--x"), "");
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
        let mut css = String::from("@layer base { q { margin-top: 5px } }");
        for i in 0..3_000_000 / crate::properties::LonghandId::ALL.len() {
            css.push_str(&format!("@layer a{i} {{ q {{ all: var(--u, revert-layer) }} }}"));
        }
        let (mut p, ids) = page(&css, &[("div", None, &[]), ("q", Some(0), &[])]);
        let started = crate::tests::growth::CpuTimer::start();
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
    }

    #[test]
    fn legacy_text_align_resets_on_tables() {
        let shared = Shared::new(&["center { text-align: -moz-center }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        let tables = p.tree(&[
            ("center", None, &[]),
            ("table", Some(0), &[]),
            ("td", Some(1), &[]),
            ("span", Some(0), &[]),
            ("table", Some(0), &[]),
            ("table", Some(0), &[]),
            ("div", Some(0), &[]),
            ("div", Some(0), &[]),
            ("table", Some(0), &[]),
            ("table", Some(0), &[]),
        ]);
        let styles = [
            (1, "display: table"),
            (3, "display: inline-table"),
            (4, "display: table; text-align: -webkit-right"),
            (5, "display: table; text-align: center"),
            (7, "display: table"),
            (8, "display: block"),
            (9, "display: none"),
        ];
        for (i, style) in styles {
            p.engine.set_inline_style(tables[i], Some(style)).unwrap();
        }
        let want = ["start", "start", "-webkit-center", "start", "center", "-webkit-center", "-webkit-center", "start", "-webkit-center"];
        let got: Vec<String> = (1..=9).map(|i| p.value(tables[i], "text-align")).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn ua_only_table_border_nonzero() {
        let shared = Shared::new(&["table:-moz-table-border-nonzero { margin-left: 1px } table:-moz-table-border-nonzero > tr > td { margin-left: 2px }
             table[frame] { margin-left: 3px }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        let author = p.sheet("table:-moz-table-border-nonzero { margin-top: 4px } td { margin-top: 5px }");
        assert_eq!(p.engine.sheet_stats(author).map(|s| s.style_rules), Some(1));
        let borders: [(Option<&str>, bool); 13] = [
            (Some("1"), true),
            (Some("0"), false),
            (Some("0px"), false),
            (Some("00"), false),
            (Some("+0"), false),
            (Some("-0"), false),
            (Some(" \t2"), true),
            (Some("3px"), true),
            (Some("abc"), true),
            (Some(""), true),
            (Some("-1"), true),
            (Some("99999999999999999999999"), true),
            (None, false),
        ];
        let mut spec: Vec<Spec> = vec![("div", None, &[])];
        for i in 0..borders.len() {
            spec.push(("table", Some(0), &[]));
            spec.push(("tr", Some(1 + 3 * i), &[]));
            spec.push(("td", Some(2 + 3 * i), &[]));
        }
        let ids = p.tree(&spec);
        for (i, (border, _)) in borders.iter().enumerate() {
            p.set_attr(ids[1 + 3 * i], "border", *border);
        }
        for (i, (border, nonzero)) in borders.iter().enumerate() {
            let (table, td) = (ids[1 + 3 * i], ids[3 + 3 * i]);
            let want = if *nonzero { ("1px", "2px") } else { ("0px", "0px") };
            assert_eq!((p.value(table, "margin-left").as_str(), p.value(td, "margin-left").as_str()), want, "border={border:?}");
            assert_eq!(p.value(table, "margin-top"), "0px");
        }
        let (table, td) = (ids[4], ids[6]);
        p.set_attr(table, "border", Some("5"));
        assert_eq!((p.value(table, "margin-left"), p.value(td, "margin-left")), ("1px".into(), "2px".into()));
        p.set_attr(table, "frame", Some("box"));
        assert_eq!(p.value(table, "margin-left"), "3px");
        p.set_attr(table, "border", None);
        assert_eq!((p.value(table, "margin-left"), p.value(td, "margin-left")), ("3px".into(), "0px".into()));
        let ua = p.engine.add_sheet("p:-moz-table-border-nonzero, q { color: red }", Origin::UserAgent, "", None).unwrap();
        assert_eq!(p.engine.sheet_stats(ua).map(|s| (s.style_rules, s.invalid_rules)), Some((1, 0)));
    }

    #[test]
    fn ua_only_text_align_values() {
        let shared = Shared::new(&["center { text-align: -moz-center } th { text-align: -moz-center-or-inherit }
             @supports (text-align: -moz-center-or-inherit) { q { text-align: right } }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        p.sheet(
            "u { text-align: -moz-center } s { text-align: -moz-center-or-inherit } b { text-align: -webkit-center }
             @supports (text-align: -moz-center) { i { text-align: right } }",
        );
        let ids = p.tree(&[
            ("div", None, &[]),
            ("center", Some(0), &[]),
            ("th", Some(0), &[]),
            ("div", Some(0), &[("style", "text-align: left")]),
            ("th", Some(3), &[]),
            ("u", Some(0), &[]),
            ("s", Some(0), &[]),
            ("b", Some(0), &[]),
            ("i", Some(0), &[]),
            ("q", Some(0), &[]),
        ]);
        p.engine.set_inline_style(ids[3], Some("text-align: left")).unwrap();
        assert_eq!(p.value(ids[1], "text-align"), "-webkit-center");
        assert_eq!(p.value(ids[2], "text-align"), "center");
        assert_eq!(p.value(ids[4], "text-align"), "left");
        assert_eq!(p.value(ids[5], "text-align"), "start");
        assert_eq!(p.value(ids[6], "text-align"), "start");
        assert_eq!(p.value(ids[7], "text-align"), "-webkit-center");
        assert_eq!(p.value(ids[8], "text-align"), "start");
        assert_eq!(p.value(ids[9], "text-align"), "right");
        assert!(!p.engine.supports_declaration("text-align", "-moz-center-or-inherit"));
        assert!(p.engine.supports_declaration("text-align", "-webkit-center"));
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(!block.set_property("text-align", "-moz-center", ""));
        let ua = p.engine.add_sheet("p { text-align: -moz-center-or-inherit }", Origin::UserAgent, "", None).unwrap();
        assert_eq!(p.engine.sheet_stats(ua).map(|s| s.style_rules), Some(1));
        let counted = p.sheet("a { color: red; margin: 0 } @media all { b { z-index: 1; & c { order: 2 } } }");
        assert_eq!(p.engine.sheet_stats(counted).map(|s| (s.style_rules, s.declarations)), Some((3, 7)));
        p.engine.remove_sheet(counted);
        assert!(p.engine.set_sheet_text(ua, "th { text-align: -moz-right }"));
        let author = p.sheet("th { color: red }");
        assert!(p.engine.set_sheet_text(author, "th { text-align: -moz-right }"));
        p.engine.remove_sheet(author);
        assert_eq!(p.value(ids[2], "text-align"), "-webkit-right");
        p.engine.set_hints(ids[8], Some("text-align: -moz-center")).unwrap();
        assert_eq!(p.value(ids[8], "text-align"), "-webkit-center");
    }

    #[test]
    fn registered_properties_follow_their_inherits_flag() {
        let (mut p, ids) = page(
            "#outer { --inherited-length-1: 10px; --inherited-length-2: var(--non-inherited-length-1); --inherited-length-3: 30px; --non-inherited-length-1: 22px; }
             #inner { --inherited-length-3: 15px; --non-inherited-length-1: 40px; --non-inherited-length-2: 90px; }",
            &[("div", None, &[("id", "outer")]), ("div", Some(0), &[("id", "inner")])],
        );
        for (name, inherits, initial) in [
            ("--inherited-length-1", true, "1px"),
            ("--inherited-length-2", true, "2px"),
            ("--inherited-length-3", true, "3px"),
            ("--non-inherited-length-1", false, "4px"),
            ("--non-inherited-length-2", false, "5px"),
        ] {
            p.engine.register_property(name, "<length>", inherits, Some(initial)).unwrap();
        }
        let (outer, inner) = (ids[0], ids[1]);
        assert_eq!(p.value(outer, "--inherited-length-1"), "10px");
        assert_eq!(p.value(outer, "--inherited-length-2"), "22px");
        assert_eq!(p.value(outer, "--inherited-length-3"), "30px");
        assert_eq!(p.value(outer, "--non-inherited-length-1"), "22px");
        assert_eq!(p.value(outer, "--non-inherited-length-2"), "5px");
        assert_eq!(p.value(inner, "--inherited-length-1"), "10px");
        assert_eq!(p.value(inner, "--inherited-length-2"), "22px");
        assert_eq!(p.value(inner, "--inherited-length-3"), "15px");
        assert_eq!(p.value(inner, "--non-inherited-length-1"), "40px");
        assert_eq!(p.value(inner, "--non-inherited-length-2"), "90px");
        p.engine.register_property("--initial-length-1", "<length>", false, Some("0px")).unwrap();
        p.engine.set_inline_style(outer, Some("--initial-length-1: notalength")).unwrap();
        p.engine.set_inline_style(inner, Some("--initial-length-1: inherit")).unwrap();
        assert_eq!(p.value(inner, "--initial-length-1"), "0px");
        p.engine.register_property("--initial-length-2", "<length>", false, Some("0px")).unwrap();
        p.engine.set_inline_style(inner, Some("--initial-length-2: inherit")).unwrap();
        assert_eq!(p.value(inner, "--initial-length-2"), "0px");
        assert_eq!(p.engine.register_property("--initial-length-2", "*", true, None), Err(crate::properties::registry::RegisterError::AlreadyRegistered));
    }

    #[test]
    fn invalid_at_computed_value_time_for_registered_properties() {
        let (mut p, ids) = page("", &[("html", None, &[]), ("div", Some(0), &[("id", "outer")]), ("div", Some(1), &[("id", "inner")])]);
        let (root, outer, inner) = (ids[0], ids[1], ids[2]);
        let check = |p: &mut Page, name: &str, syntax: &str, inherits: bool, outer_style: &str, inner_style: &str, expected: &str| {
            p.engine.register_property(name, syntax, inherits, Some("0px")).unwrap();
            p.engine.set_inline_style(outer, Some(outer_style)).unwrap();
            p.engine.set_inline_style(inner, Some(inner_style)).unwrap();
            assert_eq!(p.value(inner, name), expected, "{name}");
        };
        check(&mut p, "--p1", "*", true, "--p1: 42px", "--p1: var(--undefined)", "");
        check(&mut p, "--p2", "*", false, "--p2: 42px", "--p2: var(--undefined)", "");
        check(&mut p, "--p3", "<length>", true, "--p3: 42px", "--p3: var(--undefined)", "42px");
        check(&mut p, "--p4", "<length>", false, "--p4: 42px", "--incompatible: nolength; --p4: var(--undefined)", "0px");
        check(&mut p, "--p5", "<length>", true, "--p5: 42px", "--incompatible: nolength; --p5: var(--incompatible)", "42px");
        check(&mut p, "--p6", "<length>", false, "--p6: 42px", "--incompatible: nolength; --p6: var(--incompatible)", "0px");
        check(&mut p, "--p7", "<length>", true, "--p7: 42px", "--p7: var(--undefined, nolength)", "42px");
        for (name, style) in [
            ("--p9", "--p9: var(--undefined);"),
            ("--p10", "--incompatible: nolength; --p10: var(--incompatible)"),
            ("--p11", "--p11: var(--undefined, nolength)"),
        ] {
            p.engine.register_property(name, "<length>", true, Some("0px")).unwrap();
            p.engine.set_inline_style(root, Some(style)).unwrap();
            assert_eq!(p.value(root, name), "0px", "{name}");
        }
    }

    #[test]
    fn syntax_matching_draws_on_the_element_budget() {
        let syntax: Vec<String> = std::iter::once("<length>+".to_owned()).chain((1..64).map(|i| format!("k{i}"))).collect();
        let long = "1px ".repeat(80_000);
        let (mut p, ids) = page(&format!("div {{ --big: {long}; --small: 1px 2px }}"), &[("div", None, &[]), ("div", Some(0), &[])]);
        p.engine.register_property("--big", &syntax.join(" | "), false, Some("0px")).unwrap();
        p.engine.register_property("--small", &syntax.join(" | "), false, Some("0px")).unwrap();
        let started = crate::tests::growth::CpuTimer::start();
        assert_eq!(p.value(ids[1], "--big"), "0px");
        assert_eq!(p.value(ids[1], "--small"), "1px 2px");
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
    }

    #[test]
    fn at_property_rules_register() {
        let (mut p, ids) = page(
            "@property --a { syntax: \"<length>\"; inherits: false; initial-value: 1px }
             @property --b { syntax: \"<length>\"; inherits: false; initial-value: 1em }
             @property --c { syntax: \"*\"; inherits: false }
             @property --d { syntax: \"<color>\"; inherits: true; initial-value: red }
             @property --d { syntax: \"<color>\"; inherits: true; initial-value: green }
             @media (max-width: 1px) { @property --e { syntax: \"<length>\"; inherits: false; initial-value: 3px } }
             @supports (display: grid) { @property --f { syntax: \"<number>\"; inherits: false; initial-value: 4 } }
             @property not-dashed { syntax: \"*\"; inherits: true }
             @property --g { syntax: \"<length>\"; initial-value: 1px }
             #p { --a: 7px; --c: x }",
            &[("div", None, &[("id", "p")]), ("div", Some(0), &[])],
        );
        assert_eq!(p.value(ids[0], "--a"), "7px");
        assert_eq!(p.value(ids[1], "--a"), "1px");
        assert_eq!(p.value(ids[1], "--b"), "");
        assert_eq!(p.value(ids[1], "--c"), "");
        assert_eq!(p.value(ids[1], "--d"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "--e"), "");
        assert_eq!(p.value(ids[1], "--f"), "4");
        assert_eq!(p.value(ids[1], "--g"), "");
        p.engine.register_property("--a", "<length>", true, Some("9px")).unwrap();
        assert_eq!(p.value(ids[1], "--a"), "7px");
    }

    #[test]
    fn urls_resolve_against_their_sheet_or_the_document() {
        let mut p = Page::new();
        p.engine.set_base_url(Some("http://a.test/dir/page.html"));
        p.sheet("p { background-image: url(img.png), url(\"data:image/png;base64,AAAA\"), none }");
        let cdn = p.sheet("q { background-image: url(i.png) }");
        assert!(p.engine.set_sheet_base_url(cdn, Some("http://cdn.test/css/site.css")));
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[]), ("s", Some(0), &[])]);
        p.engine.set_inline_style(ids[3], Some("background: url(/x.png) no-repeat")).unwrap();
        assert_eq!(p.value(ids[1], "background-image"), "url(\"http://a.test/dir/img.png\"), url(\"data:image/png;base64,AAAA\"), none");
        assert_eq!(p.value(ids[2], "background-image"), "url(\"http://cdn.test/css/i.png\")");
        assert_eq!(p.value(ids[3], "background-image"), "url(\"http://a.test/x.png\")");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("background-image", "url(/x.png)", ""));
        assert_eq!(block.property_value("background-image"), "url(\"/x.png\")");
    }

    #[test]
    fn a_gradient_mixes_old_colors_in_srgb_and_others_in_oklab() {
        use crate::values::color::{HueMethod, Space};
        let mixed = |text: &str| {
            let (mut p, ids) = page(&format!("b {{ background-image: {text} }}"), &[("b", None, &[])]);
            p.engine.restyle(&p.dom);
            let style = p.engine.style(ids[0]).unwrap();
            match &style.groups.background_image().0[..] {
                [crate::values::image::ImageOf::Gradient(gradient)] => gradient.interpolation(),
                other => panic!("{text}: {other:?}"),
            }
        };
        assert_eq!(mixed("linear-gradient(red, 20%, hsl(120 50% 50%), currentcolor)"), (Space::Srgb, HueMethod::Shorter));
        assert_eq!(mixed("linear-gradient(red, oklch(0.5 0.1 20))"), (Space::Oklab, HueMethod::Shorter));
        assert_eq!(mixed("conic-gradient(in hsl longer hue, red, color(srgb 1 0 0))"), (Space::Hsl, HueMethod::Longer));
    }

    #[test]
    fn computed_linear_gradients_leave_out_a_downward_angle() {
        let mut p = Page::new();
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        for (written, computed) in [
            ("linear-gradient(180deg, red, blue)", "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))"),
            ("linear-gradient(0.5turn, red, blue)", "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))"),
            ("linear-gradient(to bottom, red, blue)", "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))"),
            ("linear-gradient(90deg, red, blue)", "linear-gradient(90deg, rgb(255, 0, 0), rgb(0, 0, 255))"),
            ("linear-gradient(-180deg, red, blue)", "linear-gradient(-180deg, rgb(255, 0, 0), rgb(0, 0, 255))"),
            ("repeating-linear-gradient(180deg, red, blue 10px)", "repeating-linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255) 10px)"),
        ] {
            p.engine.set_inline_style(ids[1], Some(&format!("background-image: {written}"))).unwrap();
            assert_eq!(p.value(ids[1], "background-image"), computed, "{written}");
        }
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("background-image", "linear-gradient(180deg, red, blue)", ""));
        assert_eq!(block.property_value("background-image"), "linear-gradient(180deg, red, blue)");
    }

    #[test]
    fn fragment_only_urls_stay_as_written() {
        let mut p = Page::new();
        p.engine.set_base_url(Some("http://a.test/dir/page.html"));
        let cdn = p.sheet("p { background-image: url(#foo); cursor: url(\"#foo\"), pointer; clip-path: url(#c); fill: url(#g) red; filter: url(#f) }");
        assert!(p.engine.set_sheet_base_url(cdn, Some("http://cdn.test/css/site.css")));
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "background-image"), "url(\"#foo\")");
        assert_eq!(p.value(ids[1], "cursor"), "url(\"#foo\"), pointer");
        assert_eq!(p.value(ids[1], "clip-path"), "url(\"#c\")");
        assert_eq!(p.value(ids[1], "fill"), "url(\"#g\") rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "filter"), "url(\"#f\")");
        p.engine.set_inline_style(ids[1], Some("fill: url(' #g ') red")).unwrap();
        assert_eq!(p.value(ids[1], "fill"), "url(\"#g\") rgb(255, 0, 0)");
    }

    #[test]
    fn svg_presentation_attributes_follow_svg_2() {
        let mut p = Page::new();
        p.sheet(".css { x: 5px; d: path(\"M 1 1\") } g { --r: 7 }");
        let ids = p.tree(&[("g", None, &[]), ("rect", Some(0), &[]), ("path", Some(0), &[]), ("rect", Some(0), &[("class", "css")]), ("circle", Some(0), &[])]);
        let (rect, path, css, circle) = (ids[1], ids[2], ids[3], ids[4]);
        let attrs: &[(&str, &str)] = &[
            ("x", "10"),
            ("width", "1"),
            ("stroke-width", "2"),
            ("baseline-shift", "1"),
            ("font-size", "20"),
            ("letter-spacing", "2"),
            ("transform-origin", "1 1"),
            ("font-style", "oblique 10"),
            ("y", "3 !important"),
            ("fill", "url(#g) blue"),
            ("transform", "translate(20, 0.5) scale(-1 1)"),
        ];
        p.engine.set_presentation_attributes(rect, attrs).unwrap();
        for (property, expected) in [
            ("x", "10px"),
            ("width", "1px"),
            ("stroke-width", "2px"),
            ("baseline-shift", "1px"),
            ("font-size", "20px"),
            ("letter-spacing", "2px"),
            ("transform-origin", "1px 1px"),
            ("font-style", "oblique 10deg"),
            ("y", "0px"),
            ("fill", "url(\"#g\") rgb(0, 0, 255)"),
            ("transform", "translate(20px, 0.5px) scale(-1, 1)"),
        ] {
            assert_eq!(p.value(rect, property), expected, "{property}");
        }
        p.engine.set_inline_style(circle, Some("cx: 10")).unwrap();
        assert_eq!(p.value(circle, "cx"), "0px");
        p.engine.set_presentation_attributes(circle, &[("cy", "calc(10)")]).unwrap();
        assert_eq!(p.value(circle, "cy"), "0px");
        p.engine.set_presentation_attributes(circle, &[("r", "var(--r)"), ("transform", "rotate(90 10 10)")]).unwrap();
        assert_eq!(p.value(circle, "r"), "7px");
        for (filter, expected) in [("blur(3)", "none"), ("hue-rotate(45)", "none"), ("drop-shadow(1 2 0 red)", "drop-shadow(rgb(255, 0, 0) 1px 2px 0px)")] {
            p.engine.set_presentation_attributes(circle, &[("filter", filter)]).unwrap();
            assert_eq!(p.value(circle, "filter"), expected, "{filter}: as in Chrome 159");
        }
        p.engine.set_presentation_attributes(circle, &[("transform", "rotate(90 10 10)")]).unwrap();
        assert_eq!(p.value(circle, "transform"), "translate(10px, 10px) rotate(90deg) translate(-10px, -10px)");
        p.engine.set_presentation_attributes(css, &[("x", "10"), ("d", "M 0 0")]).unwrap();
        assert_eq!(p.value(css, "x"), "5px");
        assert_eq!(p.value(css, "d"), "path(\"M 1 1\")");
        for (data, expected) in [
            ("M0,0 L1,1", "path(\"M 0 0 L 1 1\")"),
            ("m 10 20 l 5 5 h 3", "path(\"M 10 20 L 15 25 H 18\")"),
            ("M 0 0 L 10 10 20", "path(\"M 0 0 L 10 10\")"),
            ("M 0 0 L 10 10 X 3", "path(\"M 0 0 L 10 10\")"),
            ("L 1 1", "none"),
            ("", "none"),
        ] {
            p.engine.set_presentation_attributes(path, &[("d", data)]).unwrap();
            assert_eq!(p.value(path, "d"), expected, "{data}");
        }
        for (transform, expected) in [
            ("matrix(1 0 0 1 5 6)", "matrix(1, 0, 0, 1, 5, 6)"),
            ("  translate(10-5)  skewX(0)", "translate(10px, -5px) skewX(0deg)"),
            ("scale(2),translate(1)", "scale(2) translate(1px)"),
            ("translate(10px)", "none"),
            ("scale(2),", "none"),
            ("Scale(2)", "none"),
            ("translate(1 2 3)", "none"),
            ("rotate(1 2)", "none"),
            ("", "none"),
        ] {
            p.engine.set_presentation_attributes(path, &[("transform", transform)]).unwrap();
            assert_eq!(p.value(path, "transform"), expected, "{transform}");
        }
    }

    #[test]
    fn namespaces_scope_type_selectors() {
        const SVG: &str = "http://www.w3.org/2000/svg";
        let mut p = Page::new();
        p.sheet(
            "@namespace url(http://www.w3.org/1999/xhtml); @namespace svg url(http://www.w3.org/2000/svg);
             div { margin-top: 1px } svg|rect { margin-top: 2px } svg|*:not(svg|svg) { margin-left: 3px }
             *|div { margin-right: 4px } nope|div { margin-bottom: 9px } svg|svg > svg|div { padding-top: 5px }
             .x { padding-left: 7px } svg|svg:is(.x) { padding-right: 8px } :not(.y) { padding-bottom: 6px }
             @namespace late url(http://example.test/); late|div { margin-bottom: 9px }",
        );
        let root = p.element("html");
        p.set_root(Some(root));
        let html_div = p.element("div");
        let svg = p.element_ns(SVG, "svg");
        let rect = p.element_ns(SVG, "rect");
        let svg_div = p.element_ns(SVG, "div");
        p.append(root, html_div);
        p.append(root, svg);
        p.append(svg, rect);
        p.append(svg, svg_div);
        p.set_attr(html_div, "class", Some("x"));
        p.set_attr(svg, "class", Some("x"));
        assert_eq!(p.value(html_div, "margin-top"), "1px");
        assert_eq!(p.value(html_div, "margin-left"), "0px");
        assert_eq!(p.value(html_div, "margin-right"), "4px");
        assert_eq!(p.value(svg_div, "margin-top"), "0px");
        assert_eq!(p.value(svg_div, "margin-right"), "4px");
        assert_eq!(p.value(svg_div, "padding-top"), "5px");
        assert_eq!(p.value(rect, "margin-top"), "2px");
        assert_eq!(p.value(rect, "margin-left"), "3px");
        assert_eq!(p.value(svg, "margin-left"), "0px");
        assert_eq!(p.value(html_div, "padding-left"), "7px");
        assert_eq!(p.value(svg, "padding-left"), "0px");
        assert_eq!(p.value(svg, "padding-right"), "8px");
        assert_eq!(p.value(html_div, "padding-bottom"), "6px");
        assert_eq!(p.value(rect, "padding-bottom"), "0px");
        for node in [html_div, svg_div, rect] {
            assert_eq!(p.value(node, "margin-bottom"), "0px");
        }
        let found = p.engine.query_all(&p.dom, &[root], None, "div").unwrap();
        assert_eq!(found, vec![html_div, svg_div]);
        assert!(p.engine.query_all(&p.dom, &[root], None, "svg|rect").is_err());
    }

    #[test]
    fn namespace_atoms_survive_sweeps() {
        let mut p = Page::new();
        p.sheet("@namespace s url(urn:x-acss-test); s|item { margin-top: 3px } s|*:not(s|item) { margin-top: 4px }");
        let root = p.element("div");
        p.set_root(Some(root));
        for i in 0..20_000 {
            p.set_attr(root, "class", Some(&format!("churn-{i}")));
            p.engine.restyle(&p.dom);
        }
        let item = p.element_ns("urn:x-acss-test", "item");
        let other = p.element_ns("urn:x-acss-test", "other");
        let html_item = p.element("item");
        p.append(root, item);
        p.append(root, other);
        p.append(root, html_item);
        assert_eq!(p.value(item, "margin-top"), "3px");
        assert_eq!(p.value(other, "margin-top"), "4px");
        assert_eq!(p.value(html_item, "margin-top"), "0px");
        assert!(p.engine.atom_count() < 10_000);
    }

    #[test]
    fn color_mix_interpolates_without_f32_drift() {
        let (mut p, ids) = page("p { color: color-mix(in oklab, red 50%, blue) }", &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "oklab(0.539985 0.096203 -0.0928409)");
    }

    #[test]
    fn color_scheme_picks_the_light_dark_branch() {
        let (mut p, ids) = page(
            "p { color: light-dark(black, white) } .d { color-scheme: dark } .ld { color-scheme: light dark } .only { color-scheme: dark only }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[]),
                ("p", Some(0), &[("class", "d")]),
                ("p", Some(0), &[("class", "ld")]),
                ("p", Some(0), &[("class", "only")]),
            ],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 255, 255)");
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[4], "color"), "rgb(255, 255, 255)");
        assert_eq!(p.value(ids[4], "color-scheme"), "dark only");
        p.engine.set_device(Device { dark: true, ..Device::default() });
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[3], "color"), "rgb(255, 255, 255)");
    }

    #[test]
    fn custom_properties() {
        let (mut p, ids) = page(
            "div { --c: red; --m: 4px; --loop1: var(--loop2); --loop2: var(--loop1); color: blue }
             span { color: var(--c); margin-top: calc(var(--m) * 2); background-color: var(--missing, green) }
             i { color: var(--loop1) } b { margin: var(--m) 1px }",
            &[("div", None, &[]), ("span", Some(0), &[]), ("i", Some(0), &[]), ("b", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "8px");
        assert_eq!(p.value(ids[1], "background-color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "--m"), "4px");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[2], "--loop1"), "");
        assert_eq!(p.value(ids[3], "margin-top"), "4px");
        assert_eq!(p.value(ids[3], "margin-left"), "1px");
    }

    #[test]
    fn inherit_function_and_unknown_substitutions() {
        let (mut p, ids) = page(
            "div { --a: 3px } span { --a: 9px; margin-top: inherit(--a); margin-left: inherit(--nope, 2px); margin-right: --f(1px); padding-top: if(media(print): 1px; else: 2px) }",
            &[("div", None, &[]), ("span", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "margin-top"), "3px");
        assert_eq!(p.value(ids[1], "margin-left"), "2px");
        assert_eq!(p.value(ids[1], "margin-right"), "0px");
        assert_eq!(p.value(ids[1], "padding-top"), "2px");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("top", "--func(auto,100px,#fff)", ""));
        assert!(block.set_property("left", "inherit(--x)", ""));
    }

    #[test]
    fn a_table_does_not_scroll() {
        for (declared, x, y) in [
            ("hidden", "hidden", "hidden"),
            ("clip", "clip", "clip"),
            ("clip visible", "clip", "visible"),
            ("auto", "visible", "visible"),
            ("visible scroll", "visible", "visible"),
            ("hidden visible", "visible", "visible"),
            ("hidden clip", "visible", "visible"),
        ] {
            for display in ["table", "inline-table"] {
                let css = format!("div {{ display: {display}; overflow: {declared} }}");
                let (mut p, ids) = page(&css, &[("div", None, &[])]);
                assert_eq!([p.value(ids[0], "overflow-x"), p.value(ids[0], "overflow-y")], [x, y], "{display} {declared}");
            }
        }
    }

    #[test]
    fn overflow_axes_and_keywords() {
        let (mut p, ids) = page(
            ".a { overflow-x: scroll } .b { overflow: clip hidden } .c { overflow-inline: hidden; writing-mode: vertical-lr } div { visibility: hidden; white-space-collapse: preserve }",
            &[("div", None, &[]), ("p", Some(0), &[("class", "a")]), ("p", Some(0), &[("class", "b")]), ("p", Some(0), &[("class", "c")])],
        );
        assert_eq!(p.value(ids[1], "overflow-y"), "auto");
        assert_eq!(p.value(ids[1], "overflow"), "scroll auto");
        assert_eq!(p.value(ids[2], "overflow-x"), "clip");
        assert_eq!(p.value(ids[3], "overflow-y"), "hidden");
        assert_eq!(p.value(ids[3], "overflow-x"), "auto");
        assert_eq!(p.value(ids[1], "visibility"), "hidden");
        assert_eq!(p.value(ids[1], "white-space-collapse"), "preserve");
        assert_eq!(p.value(ids[0], "box-sizing"), "content-box");
    }

    #[test]
    fn all_shorthand() {
        let shared = Shared::new(&["button { display: inline-block; margin-top: 2px } div { direction: rtl; color: red }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        let ids = p.tree(&[("div", None, &[]), ("button", Some(0), &[("style", "all: initial")]), ("button", Some(0), &[("style", "all: inherit")])]);
        p.engine.set_inline_style(ids[1], Some("all: initial")).unwrap();
        p.engine.set_inline_style(ids[2], Some("all: inherit")).unwrap();
        assert_eq!(p.value(ids[1], "display"), "inline");
        assert_eq!(p.value(ids[1], "margin-top"), "0px");
        assert_eq!(p.value(ids[1], "direction"), "rtl");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("all", "revert", ""));
        assert_eq!(block.css_text(), "all: revert;");
        assert!(!block.set_property("all", "red", ""));
    }

    #[test]
    fn fonts() {
        let (mut p, ids) = page(
            "div { font: italic bold 20px/1.5 \"Helvetica Neue\", sans-serif } code { font-family: monospace } p { font-weight: bolder; font-stretch: condensed } q { font-size: 2em; font-family: monospace }",
            &[("div", None, &[]), ("code", Some(0), &[]), ("p", Some(0), &[])],
        );
        assert_eq!(p.value(ids[0], "font-size"), "20px");
        assert_eq!(p.value(ids[0], "line-height"), "30px");
        assert_eq!(p.value(ids[0], "font-family"), "Helvetica Neue, sans-serif");
        assert_eq!(p.value(ids[0], "font-weight"), "700");
        assert_eq!(p.value(ids[0], "font"), "italic 700 20px / 30px Helvetica Neue, sans-serif");
        assert_eq!(p.value(ids[1], "font-size"), "20px");
        assert_eq!(p.value(ids[2], "font-weight"), "900");
        assert_eq!(p.value(ids[2], "font-width"), "75%");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("font", "12px/2 serif", ""));
        assert_eq!(block.property_value("font"), "12px / 2 serif");
        assert!(block.set_property("font", "small-caps condensed 300 12px monospace", ""));
        assert_eq!(block.property_value("font"), "small-caps 300 condensed 12px monospace");
        assert!(block.set_property("font", "caption", ""));
        assert!(!block.set_property("font", "bold serif", ""));
    }

    #[test]
    fn borders() {
        let (mut p, ids) = page(
            "div { border: 2px solid red; font-size: 40px } p { border-top: thin dotted; border-bottom-width: 0.5em; border-inline-start: 3.7px dashed blue } q { border-width: 9px }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[])],
        );
        assert_eq!(p.value(ids[0], "border-left-width"), "2px");
        assert_eq!(p.value(ids[0], "border-top-color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[0], "border"), "2px solid rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "border-top-width"), "1px");
        assert_eq!(p.value(ids[1], "border-bottom-width"), "0px");
        assert_eq!(p.value(ids[1], "border-left-width"), "3px");
        assert_eq!(p.value(ids[1], "border-left-color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[2], "border-top-width"), "0px");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("border", "green double thin", ""));
        assert_eq!(block.property_value("border"), "thin double green");
        assert_eq!(block.property_value("border-top"), "thin double green");
        assert!(block.set_property("border-left-style", "solid", ""));
        assert_eq!(block.property_value("border"), "");
        assert!(block.set_property("border-right", "double", ""));
        assert_eq!(block.property_value("border-right"), "double");
    }

    #[test]
    fn monospace_keyword_sizes() {
        let (mut p, ids) = page(
            "code { font-family: monospace } .px { font-size: 20px } .big { font-size: large }",
            &[
                ("div", None, &[]),
                ("code", Some(0), &[]),
                ("code", Some(0), &[("class", "px")]),
                ("code", Some(0), &[("class", "big")]),
                ("span", Some(1), &[]),
            ],
        );
        assert_eq!(p.value(ids[0], "font-size"), "16px");
        assert_eq!(p.value(ids[1], "font-size"), "13px");
        assert_eq!(p.value(ids[2], "font-size"), "20px");
        assert_eq!(p.value(ids[3], "font-size"), "16px");
        assert_eq!(p.value(ids[4], "font-size"), "13px");
    }

    #[test]
    fn generic_family_changes_rescale_relative_sizes() {
        let chains: &[(&[&str], &str)] = &[
            (&["font-size: large", "font-size: 1.5em", "font-family: monospace"], "21.9375px"),
            (&["font-size: large", "font-size: 1.5em", "font-family: monospace; font-size: 1em"], "21.9375px"),
            (&["font-family: monospace; font-size: large", "font-family: serif"], "18px"),
            (&["font-family: monospace; font-size: large", "font-family: serif; font-size: 1em"], "19.6923px"),
            (&["font-family: monospace; font-size: large", "font-size: 1.5em", "font-family: serif"], "29.5385px"),
            (&["font-size: large", "font-family: monospace; font-size: larger"], "17.55px"),
            (&["font-size: large", "font-family: monospace; font-size: 2rem"], "32px"),
            (&["font-size: 20px", "font-family: monospace; font-size: 1.5em"], "30px"),
            (&["font-size: 20px", "font-family: monospace"], "20px"),
            (&["font-family: monospace", "font-family: serif; font-size: 1em"], "16px"),
            (&["font-family: monospace", "font-family: serif"], "16px"),
            (&["font-size: large", "font-family: monospace; font-size: 1.5em", "font-size: 2em"], "43.875px"),
            (&["font-size: large", "font-family: monospace; font-size: 1.5em", "font-family: serif"], "27px"),
            (&["font-size: small", "font-family: monospace; font-size: calc(1em + 1px)"], "14px"),
            (&["font-size: large", "font-family: monospace; font-size: 100%"], "14.625px"),
            (&["font-size: large", "font-family: monospace"], "16px"),
        ];
        for (chain, want) in chains {
            let mut spec: Vec<Spec> = vec![("div", None, &[])];
            for i in 0..chain.len() {
                spec.push(("div", Some(i), &[]));
            }
            let (mut p, ids) = page("", &spec);
            for (i, css) in chain.iter().enumerate() {
                p.engine.set_inline_style(ids[i + 1], Some(css)).unwrap();
            }
            assert_eq!(p.value(ids[chain.len()], "font-size"), *want, "{chain:?}");
        }
    }

    #[test]
    fn keyword_sizes_follow_the_browser_table() {
        let keywords = ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"];
        let css: String = keywords.iter().map(|k| format!(".{k} {{ font-size: {k} }} ")).collect();
        let mut spec: Vec<Spec> = vec![("div", None, &[])];
        let classes: Vec<[(&str, &str); 1]> = keywords.iter().map(|k| [("class", *k)]).collect();
        for c in &classes {
            spec.push(("div", Some(0), c));
        }
        for c in &classes {
            spec.push(("code", Some(0), c));
        }
        spec.push(("code", Some(0), &[("class", "small")]));
        let small_code = spec.len() - 1;
        spec.push(("span", Some(small_code), &[("style", "font-size: 2em")]));
        spec.push(("div", Some(0), &[("class", "small")]));
        let small_div = spec.len() - 1;
        spec.push(("code", Some(small_div), &[]));
        let (mut p, ids) = page(&format!("code {{ font-family: monospace }} {css}"), &spec);
        p.engine.set_inline_style(ids[small_code + 1], Some("font-size: 2em")).unwrap();
        let sizes: Vec<String> = (1..=16).map(|i| p.value(ids[i], "font-size")).collect();
        let want = ["9px", "10px", "13px", "16px", "18px", "24px", "32px", "48px", "9px", "10px", "12px", "13px", "16px", "20px", "26px", "39px"];
        assert_eq!(sizes, want);
        assert_eq!(p.value(ids[small_code + 1], "font-size"), "24px");
        assert_eq!(p.value(ids[small_div + 1], "font-size"), "12px");
    }

    #[test]
    fn family_names_with_generic_words() {
        let mut b = crate::properties::DeclarationBlock::default();
        assert!(b.set_property("font-family", "ui-sans-serif,system-ui,sans-serif,Apple Color Emoji,Segoe UI Emoji", ""));
        assert_eq!(b.property_value("font-family"), "ui-sans-serif, system-ui, sans-serif, Apple Color Emoji, Segoe UI Emoji");
        assert!(b.set_property("font-family", "\"serif sans\", Noto Serif", ""));
        assert_eq!(b.property_value("font-family"), "\"serif sans\", Noto Serif");
        for bad in ["cursive serif", "serif bongo", "FirstName, Initial, LastName", "simple, default"] {
            assert!(!b.set_property("font-family", bad, ""), "{bad}");
        }
        for (good, written) in [("foo initial", "foo initial"), ("simple, default bongo", "simple, default bongo"), ("unset simple", "unset simple")] {
            assert!(b.set_property("font-family", good, ""), "{good}");
            assert_eq!(b.property_value("font-family"), written);
        }
    }

    #[test]
    fn ident_function() {
        let (mut p, ids) = page(
            "div { --n: 7; view-transition-name: ident(\"item-\" var(--n) -x) } p { view-transition-name: ident(5px) } q { view-transition-name: ident(-- myident) }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[])],
        );
        assert_eq!(p.value(ids[0], "view-transition-name"), "item-7-x");
        assert_eq!(p.value(ids[1], "view-transition-name"), "none");
        assert_eq!(p.value(ids[2], "view-transition-name"), "--myident");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("view-transition-name", "ident( myident)", ""));
        assert_eq!(block.property_value("view-transition-name"), "ident( myident)");
        for bad in ["ident()", "ident( )", "ident({})", "ident(a, b)"] {
            assert!(!block.set_property("view-transition-name", bad, ""), "{bad}");
        }
    }

    #[test]
    fn attr_with_a_namespace_prefix() {
        let mut p = Page::new();
        p.sheet(
            "@namespace color \"http://www.example.com/\"; div { --c: attr(color|myAttr type(*), red); background-color: attr(color|myAttr type(*), red) }
             p { background-color: attr(foo|bar type(*), green) } q { background-color: attr(|plain type(*), red) }",
        );
        let ids = p.tree(&[("div", None, &[("plain", "blue")]), ("p", Some(0), &[]), ("q", Some(0), &[("plain", "blue")])]);
        p.dom.node_mut(ids[0]).attributes.push(("http://www.example.com/".into(), "myAttr".into(), "green".into()));
        p.engine.attribute_changed(ids[0], "http://www.example.com/", "myAttr", None, Some("green")).unwrap();
        assert_eq!(p.value(ids[0], "background-color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[0], "--c"), "green");
        assert_eq!(p.value(ids[1], "background-color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "background-color"), "rgb(0, 0, 255)");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("background-color", "attr(*|bar type(*))", ""));
    }

    #[test]
    fn percentages_in_comparisons_stay_unfolded() {
        let (mut p, ids) = page(
            "p { text-indent: min(3%, 2%, 1%); background-position: min(0%, 100%) max(0%, 100%); margin-left: min(1%) } q { opacity: clamp(50%, 0%, 70%) }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "text-indent"), "min(3%, 2%, 1%)");
        assert_eq!(p.value(ids[1], "background-position-x"), "min(0%, 100%)");
        assert_eq!(p.value(ids[1], "background-position-y"), "max(0%, 100%)");
        assert_eq!(p.value(ids[2], "opacity"), "0.5");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("text-indent", "min(1%)", ""));
        assert_eq!(block.property_value("text-indent"), "calc(1%)");
        assert!(block.set_property("text-indent", "min(-1%, 1%)", ""));
        assert_eq!(block.property_value("text-indent"), "min(-1%, 1%)");
    }

    #[test]
    fn registered_initial_values_are_computed() {
        let mut p = Page::new();
        for (name, syntax, initial) in [
            ("--a", "<length>", "1in"),
            ("--b", "<length-percentage>", "calc(1in + 10% + 4px)"),
            ("--c", "<color>", " pink "),
            ("--d", "<transform-list>", "scale(calc(2 + 1)) translateX(calc(3px + 1px))"),
            ("--e", "<integer>", "calc(20 + 20 + 10)"),
            ("--f", "<color>", "currentcolor"),
        ] {
            assert!(p.engine.register_property(name, syntax, false, Some(initial)).is_ok(), "{name}");
        }
        p.sheet("div { color: blue; --g: var(--f) }");
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "--a"), "96px");
        assert_eq!(p.value(ids[0], "--b"), "calc(10% + 100px)");
        assert_eq!(p.value(ids[0], "--c"), "rgb(255, 192, 203)");
        assert_eq!(p.value(ids[0], "--d"), "scale(3) translateX(4px)");
        assert_eq!(p.value(ids[0], "--e"), "50");
    }

    #[test]
    fn registered_images_and_transforms() {
        let mut p = Page::new();
        assert!(p.engine.register_property("--t", "<transform-list>", false, Some("scale(1)")).is_ok());
        assert!(p.engine.register_property("--f", "<transform-function>+", false, Some("scale(1)")).is_ok());
        assert!(p.engine.register_property("--i", "<image>", false, Some("url(a.png)")).is_ok());
        assert!(p.engine.register_property("--n", "<image>", false, Some("none")).is_err());
        p.sheet("div { --t: translateX(1em) rotate(0.5turn); --f: scale(2) rotate(90deg); --i: image(red) }");
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "--t"), "translateX(16px) rotate(180deg)");
        assert_eq!(p.value(ids[0], "--f"), "scale(2) rotate(90deg)");
        assert_eq!(p.value(ids[0], "--i"), "image(rgb(255, 0, 0))");
    }

    #[test]
    fn light_dark_images_and_image_function() {
        let (mut p, ids) = page(
            ".a { background-image: light-dark(url(l.png), url(d.png)) } .b { background-image: light-dark(none, none) }
             .c { background-image: image(red), image(currentcolor); color: blue } .d { color-scheme: dark; background-image: light-dark(url(l.png), image(url(d.png))) }",
            &[("div", None, &[]), ("p", Some(0), &[("class", "a")]), ("p", Some(0), &[("class", "b")]), ("p", Some(0), &[("class", "c")]), ("p", Some(0), &[("class", "d")])],
        );
        assert_eq!(p.value(ids[1], "background-image"), "url(\"l.png\")");
        assert_eq!(p.value(ids[2], "background-image"), "image(rgba(0, 0, 0, 0))");
        assert_eq!(p.value(ids[3], "background-image"), "image(rgb(255, 0, 0)), image(rgb(0, 0, 255))");
        assert_eq!(p.value(ids[4], "background-image"), "image(url(\"d.png\"))");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("cursor", "light-dark(url(a.png), url(b.png)) 5 6, grab", ""));
        assert!(!block.set_property("cursor", "light-dark(linear-gradient(red), none), pointer", ""));
        for bad in ["image()", "image(none)", "image(red, blue)", "light-dark(url(a.png), red)", "light-dark(url(a.png))"] {
            assert!(!block.set_property("background-image", bad, ""), "{bad}");
        }
    }

    #[test]
    fn webkit_box_display_values() {
        let (mut p, ids) = page(
            "#a { display: -webkit-box } #b { display: -WEBKIT-INLINE-BOX } #c { display: -webkit-inline-box; position: absolute } #d { display: -webkit-inline-box; float: left } \
             #e { display: block -webkit-box } #f { display: inline-block }",
            &[
                ("div", None, &[]),
                ("div", Some(0), &[("id", "a")]),
                ("span", Some(1), &[("id", "f")]),
                ("span", Some(0), &[("id", "b")]),
                ("span", Some(0), &[("id", "c")]),
                ("span", Some(0), &[("id", "d")]),
                ("span", Some(0), &[("id", "e")]),
            ],
        );
        assert_eq!(p.value(ids[1], "display"), "-webkit-box");
        assert_eq!(p.value(ids[2], "display"), "inline-block", "Chrome does not blockify children of -webkit-box");
        assert_eq!(p.value(ids[3], "display"), "-webkit-inline-box");
        assert_eq!(p.value(ids[4], "display"), "-webkit-box");
        assert_eq!(p.value(ids[5], "display"), "-webkit-box");
        assert_eq!(p.value(ids[6], "display"), "inline");
    }

    #[test]
    fn webkit_fill_available_is_stretch_for_sizes_only() {
        let (mut p, ids) = page(
            "#a { width: -webkit-fill-available; min-height: -WEBKIT-FILL-AVAILABLE; max-width: -webkit-fill-available; block-size: -webkit-fill-available } \
             #b { flex-basis: 10px; flex-basis: -webkit-fill-available; height: -moz-available }",
            &[("div", None, &[]), ("div", Some(0), &[("id", "a")]), ("div", Some(0), &[("id", "b")])],
        );
        assert_eq!(p.value(ids[1], "width"), "stretch");
        assert_eq!(p.value(ids[1], "min-height"), "stretch");
        assert_eq!(p.value(ids[1], "max-width"), "stretch");
        assert_eq!(p.value(ids[1], "height"), "stretch");
        assert_eq!(p.value(ids[2], "flex-basis"), "10px");
        assert_eq!(p.value(ids[2], "height"), "auto");
    }

    #[test]
    fn cursor_hotspots_take_math_resolved_at_computed_time() {
        let (mut p, ids) = page(
            "div { font-size: 20px } #a { cursor: url(data:image/x-icon,) calc(7 * sign(1em - 18px)) 0, auto } \
             p { cursor: url(data:image/x-icon,) calc(4 * sibling-index()) calc(2 * 3) , pointer } #c { cursor: url(x) calc(9) 0, auto }",
            &[("div", None, &[]), ("div", Some(0), &[("id", "a")]), ("p", Some(0), &[]), ("p", Some(0), &[]), ("div", Some(0), &[("id", "c")])],
        );
        assert_eq!(p.value(ids[1], "cursor"), "url(\"data:image/x-icon,\") 7 0, auto");
        assert_eq!(p.value(ids[3], "cursor"), "url(\"data:image/x-icon,\") 12 6, pointer");
        assert_eq!(p.value(ids[4], "cursor"), "url(\"x\") 9 0, auto");
    }

    #[test]
    fn sibling_index_and_count() {
        let (mut p, ids) = page(
            "p { z-index: sibling-index(); width: calc(10px * sibling-count()); rotate: calc(sibling-index() * 2rad * pi) }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("p", Some(0), &[]), ("p", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "z-index"), "1");
        assert_eq!(p.value(ids[3], "z-index"), "3");
        assert_eq!(p.value(ids[2], "width"), "30px");
        assert_eq!(p.value(ids[2], "rotate"), "720deg");
        let extra = p.element("p");
        p.insert(ids[0], extra, 0);
        assert_eq!(p.value(ids[3], "z-index"), "4");
        assert_eq!(p.value(extra, "width"), "40px");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("rotate", "calc(sibling-index() * 2rad * pi)", ""));
        assert_eq!(block.property_value("rotate"), "calc(360deg * sibling-index())");
        assert!(block.set_property("z-index", "calc(sibling-count())", ""));
        assert_eq!(block.property_value("z-index"), "sibling-count()");
        assert!(!block.set_property("z-index", "sibling-index(1)", ""));
        assert!(!block.set_property("left", "calc(10 * sibling-index())", ""));
    }

    #[test]
    fn random_values_share_by_cache_name() {
        let (mut p, ids) = page(
            "p { width: random(--foo, 0px, 1000px); height: random(--foo, 0px, 1000px); margin-left: random(0px, 1000px); margin-right: random(element-scoped, 0px, 1000px); \
             min-width: random(--bar property-scoped, 0px, 1000px); padding-left: random(fixed 0.25, 0px, 100px, 30px); font-weight: random(300, 100); \
             max-width: random(--foo, 0px, 50%); z-index: random(--foo, 25, 50, 5) }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("p", Some(0), &[])],
        );
        let (a, b) = (ids[1], ids[2]);
        let px = |p: &mut Page, id, name: &str| p.value(id, name).trim_end_matches("px").parse::<f64>().unwrap_or(f64::NAN);
        let width = px(&mut p, a, "width");
        assert!((0.0..=1000.0).contains(&width), "{width}");
        assert_eq!(p.value(a, "width"), p.value(a, "height"));
        assert_eq!(p.value(a, "width"), p.value(b, "width"));
        assert_ne!(p.value(a, "margin-left"), p.value(b, "margin-left"));
        assert_ne!(p.value(a, "margin-right"), p.value(b, "margin-right"));
        assert_eq!(p.value(a, "min-width"), p.value(b, "min-width"));
        assert_eq!(p.value(a, "padding-left"), "30px");
        assert_eq!(p.value(a, "font-weight"), "300");
        let max = p.value(a, "max-width");
        assert!(max.starts_with("random(fixed ") && max.ends_with(", 0px, 50%)"), "{max}");
        let z: i32 = p.value(a, "z-index").parse().unwrap_or(-1);
        assert!((25..=50).contains(&z) && z % 5 == 0, "{z}");
        let (mut p, ids) = page(
            "@property --n { syntax: '<number>'; inherits: true; initial-value: 0 } p { --n: random(300, 100); --m: random(300, 100) }",
            &[("div", None, &[]), ("p", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "--n"), "300");
        assert_eq!(p.value(ids[1], "--m"), "random(300, 100)");
        let mut block = crate::properties::DeclarationBlock::default();
        assert!(block.set_property("--x", "random(1px, 2px)", ""));
        assert_eq!(block.property_value("--x"), "random(1px, 2px)");
    }

    #[test]
    fn random_is_not_allowed_outside_property_values() {
        let (mut p, ids) = page(
            "p { color: green } @media (width > random(--foo, 10px, 30px)) { p { color: red } } @media (width > random(fixed 0.5, 10px, 30px)) { p { color: red } } \
             @media (width > 10px) { p { outline-color: blue } } \
             @property --a { syntax: '<number>'; inherits: false; initial-value: random(--foo, 1, 2) } \
             @property --b { syntax: '<number>'; inherits: false; initial-value: random(fixed 0.5, 1, 2) } \
             @property --c { syntax: '<number>'; inherits: false; initial-value: 4 }",
            &[("div", None, &[]), ("p", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "outline-color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[1], "--a"), "");
        assert_eq!(p.value(ids[1], "--b"), "");
        assert_eq!(p.value(ids[1], "--c"), "4");
    }

    #[test]
    fn outline_offset_snaps_like_a_line_width() {
        let (mut p, ids) = page(
            ".a { outline-offset: 0.1px } .b { outline-offset: -2.75px } .c { outline-offset: 0 } .d { outline-offset: 1.5px; outline: solid 1.5px }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[("class", "a")]),
                ("p", Some(0), &[("class", "b")]),
                ("p", Some(0), &[("class", "c")]),
                ("p", Some(0), &[("class", "d")]),
            ],
        );
        assert_eq!(p.value(ids[1], "outline-offset"), "1px");
        assert_eq!(p.value(ids[2], "outline-offset"), "-2px");
        assert_eq!(p.value(ids[3], "outline-offset"), "0px");
        assert_eq!(p.value(ids[4], "outline-offset"), p.value(ids[4], "outline-width"));
    }

    #[test]
    fn line_widths_are_whole_device_pixels_once_zoomed() {
        for (zoom, css, name, value) in [
            ("0.5", "border: 1px solid", "border-top-width", "2px"),
            ("0.5", "border: 3px solid", "border-top-width", "2px"),
            ("0.5", "border-style: solid", "border-top-width", "2px"),
            ("0.8", "border: 2px solid", "border-left-width", "1.25px"),
            ("0.8", "border: 2.6px solid", "border-left-width", "2.5px"),
            ("0.8", "outline: 1.9px solid; outline-offset: -0.4px", "outline-offset", "-1.25px"),
            ("1.25", "border: 2.6px solid", "border-right-width", "2.4px"),
            ("1.25", "column-rule: 3px solid", "column-rule-width", "2.4px"),
            ("1.25", "column-rule-style: solid; column-rule-width: repeat(2, 3px, 1px)", "column-rule-width", "repeat(2, 2.4px, 0.8px)"),
            ("1.25", "outline: 2px solid", "outline-width", "1.6px"),
            ("1.5", "border: 1px solid", "border-bottom-width", "0.666667px"),
            ("1.5", "border: 2px solid", "border-bottom-width", "2px"),
            ("2", "border: 2.6px solid", "border-bottom-width", "2.5px"),
            ("2", "border: 0 solid", "border-bottom-width", "0px"),
            ("2", "-webkit-text-stroke: 1.3px", "-webkit-text-stroke-width", "1.3px"),
        ] {
            let (mut p, ids) = page(&format!("div {{ zoom: {zoom}; {css} }}"), &[("div", None, &[])]);
            assert_eq!(p.value(ids[0], name), value, "{css} at {zoom}");
        }
    }

    #[test]
    fn inherited_line_widths_are_whole_device_pixels_at_the_zoom_of_the_heir() {
        for (outer, inner, value) in [("0.8", "1.25", "2px"), ("1.25", "1.25", "1.92px"), ("1.5", "1.5", "1.77778px"), ("0.8", "2", "2.5px")] {
            let css = format!("div {{ zoom: {outer}; border: 2.6px solid }} p {{ zoom: {inner}; border: inherit }}");
            let (mut p, ids) = page(&css, &[("div", None, &[]), ("p", Some(0), &[])]);
            assert_eq!(p.value(ids[1], "border-top-width"), value, "{inner} in {outer}");
        }
    }

    #[test]
    fn match_parent_on_the_root_is_start() {
        let (mut p, ids) = page(
            "html { text-align: match-parent; direction: rtl } p { text-align: match-parent } q { text-align: start }",
            &[("html", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[]), ("p", Some(2), &[])],
        );
        assert_eq!(p.value(ids[0], "text-align"), "start");
        assert_eq!(p.value(ids[1], "text-align"), "right");
        assert_eq!(p.value(ids[3], "text-align"), "right");
    }

    #[test]
    fn math_depth_and_math_font_size() {
        let (mut p, ids) = page(
            ".s11 { math-depth: 11 } .ini { math-depth: initial } .auto { math-depth: auto-add } .compact { math-style: compact }
             .add10 { math-depth: add(10) } .bad { math-depth: 3.14 } .badadd { math-depth: add(3,4) } .calc { math-depth: add(calc(3*4 - 5)) }
             .big { font-size: 200px } .m1 { math-depth: add(1); font-size: math } .m-1 { math-depth: add(-1); font-size: math }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[("class", "s11")]),
                ("p", Some(1), &[("class", "ini")]),
                ("p", Some(1), &[]),
                ("p", Some(1), &[("class", "auto")]),
                ("p", Some(1), &[("class", "compact")]),
                ("p", Some(5), &[("class", "auto")]),
                ("p", Some(1), &[("class", "add10")]),
                ("p", Some(1), &[("class", "bad")]),
                ("p", Some(1), &[("class", "badadd")]),
                ("p", Some(1), &[("class", "calc")]),
                ("p", Some(0), &[("class", "big")]),
                ("p", Some(11), &[("class", "m1")]),
                ("p", Some(11), &[("class", "m-1")]),
            ],
        );
        let depth: Vec<String> = ids[..11].iter().map(|id| p.value(*id, "math-depth")).collect();
        assert_eq!(depth, ["0", "11", "0", "11", "11", "11", "12", "21", "11", "11", "18"]);
        assert_eq!(p.value(ids[12], "font-size"), "142px");
        assert_eq!(p.value(ids[13], "font-size"), "281.69px");
    }

    #[test]
    fn math_font_size_shrinks_as_the_font_of_the_parent_says() {
        let (mut p, ids) = page(
            "html { font-size: 100px } .one { math-depth: 1 } .two { math-depth: 2 } .four { math-depth: 4 }",
            &[("html", None, &[]), ("i", Some(0), &[("class", "one")]), ("i", Some(0), &[("class", "two")]), ("i", Some(0), &[("class", "four")])],
        );
        p.engine.restyle(&p.dom);
        let parents: Vec<_> = ids.iter().map(|id| p.engine.style(*id).expect("styled")).collect();
        let metrics = |_: &crate::FontFace, _: f32| Some(crate::FontMetrics { script_scales: Some([0.7, 0.55]), ..Default::default() });
        let mut size = |parent: &crate::ComputedStyle, depth: i32| {
            let css = format!("math-depth: {depth}; font-size: math");
            let block = std::sync::Arc::new(crate::properties::DeclarationBlock::parse(&css));
            p.engine.detached_style(&block, Some(parent), &metrics).and_then(|s| s.value("font-size")).expect("computed")
        };
        let mut sizes = |parent: &crate::ComputedStyle| [0, 1, 2, 3].map(|depth| size(parent, depth));
        assert_eq!(sizes(&parents[0]), ["100px", "70px", "55px", "39.05px"]);
        assert_eq!(sizes(&parents[1]), ["142.857px", "100px", "78.5714px", "55.7857px"]);
        assert_eq!(sizes(&parents[2]), ["181.818px", "127.273px", "100px", "71px"]);
        assert_eq!(sizes(&parents[3]), ["360.679px", "252.475px", "198.373px", "140.845px"]);
    }

    #[test]
    fn relative_sizes_of_a_keyword_follow_the_own_family() {
        let (mut p, ids) = page(
            ".em { font-family: monospace; font-size: 1.5em } .pc { font-family: monospace; font-size: 100% } .rem { font-family: monospace; font-size: 1rem }
             .back { font-family: serif; font-size: 2em } .larger { font-family: monospace; font-size: larger }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[("class", "em")]),
                ("p", Some(0), &[("class", "pc")]),
                ("p", Some(0), &[("class", "rem")]),
                ("p", Some(1), &[("class", "back")]),
                ("p", Some(0), &[("class", "larger")]),
            ],
        );
        assert_eq!(p.value(ids[1], "font-size"), "19.5px");
        assert_eq!(p.value(ids[2], "font-size"), "13px");
        assert_eq!(p.value(ids[3], "font-size"), "16px");
        assert_eq!(p.value(ids[4], "font-size"), "48px");
        assert_eq!(p.value(ids[5], "font-size"), "15.6px");
    }

    #[test]
    fn logical_properties_follow_writing_mode() {
        let (mut p, ids) = page(
            "p { margin-inline-start: 5px; margin-block-start: 6px } .rtl { direction: rtl } .v { writing-mode: vertical-rl }
             q { margin-left: 1px; margin-inline-start: 2px } s { margin-inline-start: 2px; margin-left: 1px }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[]),
                ("p", Some(0), &[("class", "rtl")]),
                ("p", Some(0), &[("class", "v")]),
                ("q", Some(0), &[]),
                ("s", Some(0), &[]),
            ],
        );
        assert_eq!(p.value(ids[1], "margin-left"), "5px");
        assert_eq!(p.value(ids[1], "margin-top"), "6px");
        assert_eq!(p.value(ids[2], "margin-right"), "5px");
        assert_eq!(p.value(ids[3], "margin-top"), "5px");
        assert_eq!(p.value(ids[3], "margin-right"), "6px");
        assert_eq!(p.value(ids[3], "margin-block-start"), "6px");
        assert_eq!(p.value(ids[4], "margin-left"), "2px");
        assert_eq!(p.value(ids[5], "margin-left"), "1px");
    }

    #[test]
    fn blockification() {
        let (mut p, ids) = page(
            "span { display: inline } .abs { position: absolute; float: left } .fl { float: right } .flex { display: flex } .ib { display: inline-block }",
            &[
                ("span", None, &[]),
                ("span", Some(0), &[("class", "abs")]),
                ("span", Some(0), &[("class", "fl")]),
                ("div", Some(0), &[("class", "flex")]),
                ("span", Some(3), &[("class", "ib")]),
                ("span", Some(0), &[]),
                ("legend", Some(0), &[]),
            ],
        );
        assert_eq!(p.value(ids[6], "display"), "block");
        assert_eq!(p.value(ids[0], "display"), "block");
        assert_eq!(p.value(ids[1], "display"), "block");
        assert_eq!(p.value(ids[1], "float"), "none");
        assert_eq!(p.value(ids[2], "display"), "block");
        assert_eq!(p.value(ids[4], "display"), "block");
        assert_eq!(p.value(ids[5], "display"), "inline");
    }

    #[test]
    fn boxes_in_ruby_are_inline() {
        let (mut p, ids) = page(
            "section { display: ruby } div { display: block } i { display: ruby-text } .flex { display: flex } .list { display: list-item }
             .abs { position: absolute } .fl { float: left } .contents { display: contents }",
            &[
                ("section", None, &[]),
                ("section", Some(0), &[]),
                ("div", Some(1), &[]),
                ("i", Some(1), &[]),
                ("div", Some(3), &[]),
                ("div", Some(4), &[]),
                ("div", Some(1), &[("class", "flex")]),
                ("div", Some(1), &[("class", "list")]),
                ("div", Some(1), &[("class", "abs")]),
                ("div", Some(1), &[("class", "fl")]),
                ("div", Some(1), &[("class", "contents")]),
            ],
        );
        let mut displays = |from: usize| ids[from..].iter().map(|id| p.value(*id, "display")).collect::<Vec<_>>();
        assert_eq!(displays(2), ["inline-block", "ruby-text", "inline-block", "block", "inline-flex", "inline list-item", "block", "inline-block", "contents"]);
        assert_eq!(p.value(ids[9], "float"), "none");
    }

    #[test]
    fn boxes_deep_in_the_inlines_of_ruby_are_inline() {
        let (mut p, ids) = page(
            "section { display: ruby } section.off { display: inline } p { display: block; float: left } div { display: block }
             b { display: contents } u { display: inline-block }",
            &[
                ("main", None, &[]),
                ("section", Some(0), &[]),
                ("span", Some(1), &[]),
                ("span", Some(2), &[]),
                ("div", Some(3), &[]),
                ("b", Some(3), &[]),
                ("p", Some(5), &[]),
                ("u", Some(3), &[]),
                ("div", Some(7), &[]),
                ("div", Some(4), &[]),
            ],
        );
        let shown = |p: &mut Page| [4, 6, 8, 9].map(|at: usize| p.value(ids[at], "display"));
        assert_eq!(shown(&mut p), ["inline-block", "inline-block", "block", "block"]);
        assert_eq!(p.value(ids[6], "float"), "none");
        p.set_attr(ids[1], "class", Some("off"));
        p.engine.restyle(&p.dom);
        assert_eq!(shown(&mut p), ["block", "block", "block", "block"]);
        assert_eq!(p.value(ids[6], "float"), "left");
    }

    #[test]
    fn text_box_takes_its_parts_in_any_order() {
        let (mut p, ids) = page(
            ".a { text-box: ideographic none } .b { text-box: trim-both cap alphabetic } .c { text-box-edge: cap over }",
            &[("p", None, &[("class", "a")]), ("p", Some(0), &[("class", "b")]), ("p", Some(0), &[("class", "c")])],
        );
        let mut both = |id| (p.value(id, "text-box-trim"), p.value(id, "text-box-edge"));
        assert_eq!(both(ids[0]), ("none".into(), "ideographic".into()));
        assert_eq!(both(ids[1]), ("trim-both".into(), "cap alphabetic".into()));
        assert_eq!(both(ids[2]), ("none".into(), "ideographic".into()));
    }

    #[test]
    fn a_box_of_the_top_layer_is_out_of_flow() {
        let (mut p, ids) = page(
            "div { position: relative; display: contents } p { position: fixed } p::backdrop { color: red; position: sticky }",
            &[("section", None, &[]), ("div", Some(0), &[]), ("p", Some(0), &[])],
        );
        assert_eq!((p.value(ids[1], "position"), p.value(ids[1], "display")), ("relative".into(), "contents".into()));
        p.engine.replace_state(ids[1], State::POPOVER_OPEN).unwrap();
        p.engine.replace_state(ids[2], State::MODAL).unwrap();
        assert_eq!((p.value(ids[1], "position"), p.value(ids[1], "display")), ("absolute".into(), "block".into()));
        assert_eq!(p.value(ids[2], "position"), "fixed");
        let backdrop = p.engine.pseudo_style_of(&p.dom, ids[2], crate::Pseudo::Backdrop).unwrap();
        assert_eq!(backdrop.value("position").as_deref(), Some("absolute"));
        p.engine.replace_state(ids[1], State::empty()).unwrap();
        p.engine.replace_state(ids[0], State::FULLSCREEN).unwrap();
        assert_eq!(p.value(ids[1], "position"), "relative");
        assert_eq!(p.value(ids[0], "position"), "static", "the root element stays where it is");
    }

    #[test]
    fn undisplayed_subtrees_compute_on_demand() {
        let (mut p, ids) = page(
            "div { color: red } .none { display: none } span { margin-top: 2em; font-size: 10px }",
            &[("div", None, &[]), ("p", Some(0), &[("class", "none")]), ("span", Some(1), &[])],
        );
        p.engine.restyle(&p.dom);
        assert!(p.engine.style(ids[1]).is_some());
        assert!(p.engine.style(ids[2]).is_none());
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[2], "margin-top"), "20px");
        let on_demand = p.engine.style_of_undisplayed(&p.dom, ids[2]).unwrap();
        p.engine.set_inline_style(ids[1], Some("display: block")).unwrap();
        p.engine.restyle(&p.dom);
        assert_eq!(*p.engine.style(ids[2]).unwrap(), *on_demand);
    }

    #[test]
    fn an_element_is_styled_under_another_parent() {
        let (mut p, ids) = page(
            "#a { color: red; font-size: 20px; margin: 3px } #b { color: blue; font-size: 10px } #c { color: red; font-size: 20px; margin: 9px }
             span { width: 2em; --x: var(--y, none) } #b { --y: 1px } q { margin: inherit }",
            &[
                ("div", None, &[]),
                ("p", Some(0), &[("id", "a")]),
                ("span", Some(1), &[]),
                ("p", Some(0), &[("id", "b")]),
                ("p", Some(0), &[("id", "c")]),
                ("q", Some(1), &[]),
            ],
        );
        p.engine.restyle(&p.dom);
        let style = |p: &Page, id| p.engine.style(id).unwrap();
        let (own, a, b, c) = (style(&p, ids[2]), style(&p, ids[1]), style(&p, ids[3]), style(&p, ids[4]));
        assert!(std::sync::Arc::ptr_eq(&own, &p.engine.style_under(&p.dom, ids[2], &a, ids[2]).unwrap()));
        assert!(std::sync::Arc::ptr_eq(&own, &p.engine.style_under(&p.dom, ids[2], &c, ids[2]).unwrap()), "what it inherits is the same");
        let under = p.engine.style_under(&p.dom, ids[2], &b, ids[2]).unwrap();
        assert_eq!(under.value("color").as_deref(), Some("rgb(0, 0, 255)"));
        assert_eq!(under.value("width").as_deref(), Some("20px"));
        assert_eq!(under.value("--x").as_deref(), Some("1px"));
        assert_eq!(p.engine.style_under(&p.dom, ids[5], &c, ids[5]).unwrap().value("margin-top").as_deref(), Some("9px"));
        assert!(std::sync::Arc::ptr_eq(&own, &p.engine.style(ids[2]).unwrap()), "nothing is stored");
    }

    #[test]
    fn a_copy_in_another_document_has_its_sizes() {
        let (mut file, ids) = page(
            ":root { font-size: 30px } b { width: 1rem; height: 10vw; color: light-dark(red, lime) } @media (width: 800px) { b { margin-top: 1px } }",
            &[("div", None, &[]), ("b", Some(0), &[])],
        );
        file.engine.restyle(&file.dom);
        let (mut other, there) =
            page("div { font-size: 20px; color-scheme: light dark } i { --x: 7px; fill: red }", &[("div", None, &[]), ("i", Some(0), &[])]);
        other.engine.set_device(crate::Device { width: 500.0, dark: true, ..*other.engine.device() });
        other.engine.restyle(&other.dom);
        let device = *other.engine.device();
        let (root, parent) = (other.engine.style(there[0]).unwrap(), other.engine.style(there[1]).unwrap());
        let surroundings = crate::Surroundings { root: Some(&root), device: &device };
        let style = file.engine.style_elsewhere(&file.dom, ids[1], &parent, ids[1], surroundings).unwrap();
        let values = ["width", "height", "color", "fill", "--x", "margin-top"].map(|name| style.value(name).unwrap());
        assert_eq!(values, ["20px", "50px", "rgb(0, 255, 0)", "rgb(255, 0, 0)", "7px", "1px"], "the rules see the file's own device");
        let own = file.engine.style(ids[1]).unwrap();
        assert_eq!(["width", "height", "color"].map(|name| own.value(name).unwrap()), ["30px", "80px", "rgb(255, 0, 0)"]);
        let whole = file.engine.style_elsewhere(&file.dom, ids[0], &parent, ids[0], surroundings).unwrap();
        assert_eq!(whole.value("font-size").unwrap(), "20px", "the file's root is not `:root` where it is shown");
        assert_eq!(file.engine.style(ids[0]).unwrap().value("font-size").unwrap(), "30px");
    }

    #[test]
    fn a_copy_matches_no_selector_above_it() {
        let (mut p, ids) = page(
            "i b { color: red } b { color: green } #x > i > b { width: 1px } i:nth-child(2) b { width: 2px } b:not(#x *) { height: 3px } i:root { height: 4px }",
            &[("div", None, &[("id", "x")]), ("p", Some(0), &[]), ("i", Some(0), &[]), ("b", Some(2), &[])],
        );
        p.engine.restyle(&p.dom);
        let own = p.engine.style(ids[3]).unwrap();
        let value = |style: &std::sync::Arc<crate::ComputedStyle>, name: &str| style.value(name).unwrap();
        assert_eq!([value(&own, "color"), value(&own, "width"), value(&own, "height")], ["rgb(255, 0, 0)", "1px", "auto"]);
        let parent = p.engine.style(ids[1]).unwrap();
        let alone = p.engine.style_under(&p.dom, ids[3], &parent, ids[3]).unwrap();
        assert_eq!([value(&alone, "color"), value(&alone, "width"), value(&alone, "height")], ["rgb(0, 128, 0)", "auto", "3px"]);
        let inside = p.engine.style_under(&p.dom, ids[3], &parent, ids[2]).unwrap();
        assert_eq!([value(&inside, "color"), value(&inside, "width"), value(&inside, "height")], ["rgb(255, 0, 0)", "auto", "3px"]);
        assert_eq!(value(&p.engine.style_under(&p.dom, ids[2], &parent, ids[2]).unwrap(), "height"), "auto");
        p.engine.set_state(ids[3], State::HOVER, true).unwrap();
        p.engine.restyle(&p.dom);
        assert_eq!(*p.engine.style(ids[3]).unwrap(), *own, "the document's own styles stay as they are");
    }

    #[test]
    fn media_and_supports() {
        let (mut p, ids) = page(
            "@media (min-width: 1000px) { p { color: red } } @supports (display: flex) { q { color: blue } } @supports (display: bogus) { q { color: red } }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
        p.engine.set_device(Device { width: 1200.0, ..Device::default() });
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert!(p.engine.media_matches("(min-width: 1100px)"));
        assert!(p.engine.supports("(color: red) and selector(a > b)"));
        assert!(!p.engine.supports("(color: nope)"));
    }

    #[test]
    fn resizing_restyles_only_what_uses_the_viewport() {
        let (mut p, ids) = page(
            "p { width: 50vw } q { width: 10px } q::before { content: ''; width: 10cqw } div { font-size: 2vw } @media (min-width: 1000px) { q { color: red } }",
            &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[]), ("span", Some(0), &[])],
        );
        assert_eq!(p.value(ids[1], "width"), "400px");
        assert_eq!(p.value(ids[3], "font-size"), "16px");
        let before = p.engine.restyle_stats();
        assert!(!p.engine.set_device(Device { width: 900.0, ..Device::default() }), "no rules turned on or off");
        assert_eq!(p.value(ids[1], "width"), "450px");
        assert_eq!(p.value(ids[0], "font-size"), "18px");
        assert_eq!(p.value(ids[3], "font-size"), "18px");
        assert_eq!(p.engine.pseudo_computed_value(&p.dom, ids[2], crate::Pseudo::Before, "width").as_deref(), Some("90px"));
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
        let after = p.engine.restyle_stats();
        assert_eq!(after.full, before.full, "a resize that flips no media query is not a full restyle");
        assert!(after.marked > before.marked);
        assert!(p.engine.set_device(Device { width: 1200.0, ..Device::default() }), "a media query flipped");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "width"), "600px");
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        p.engine.set_device(Device { width: 1200.0, height: 300.0, ..Device::default() });
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        p.engine.set_device(Device { width: 900.0, height: 300.0, ..Device::default() });
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.engine.restyle_stats().full, after.full, "the rules a flipped media query turns on or off restyle what they match");
        assert!(p.engine.set_device(Device { width: 900.0, height: 300.0, dark: true, ..Device::default() }));
        assert_eq!(p.value(ids[1], "width"), "450px");
        assert!(p.engine.restyle_stats().full > after.full, "other device changes restyle the page");
    }

    #[test]
    fn a_flipped_media_query_with_rules_targets_cannot_name_restyles_the_page() {
        let (mut p, ids) = page(
            "@media (min-width: 1000px) { @keyframes k { to { opacity: 0.5 } } @property --x { syntax: '*'; inherits: false } div { color: red } }",
            &[("div", None, &[])],
        );
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        let full = p.engine.restyle_stats().full;
        p.engine.set_device(Device { width: 1200.0, ..Device::default() });
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
        assert!(p.engine.keyframes("k").is_some());
        assert!(p.engine.restyle_stats().full > full);
        let mut p = Page::new();
        let sheet = p.sheet("@media (min-width: 1000px) { @font-face { font-family: wide; src: url(wide.woff2) } }");
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.engine.font_faces(sheet).len(), 0);
        assert!(p.engine.set_device(Device { width: 1200.0, ..Device::default() }), "a flip around @font-face alone still changes the rules in effect");
        assert_eq!(p.engine.font_faces(sheet).len(), 1);
    }

    #[test]
    fn resizing_follows_media_of_sheets_imports_and_nested_rules() {
        let (mut p, ids) = page("div { & { @media (max-width: 500px) { color: red } } }", &[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        p.engine.set_device(Device { width: 400.0, ..Device::default() });
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
        let sheet = p.engine.add_sheet("div { background-color: blue }", Origin::Author, "(min-width: 600px)", None).unwrap();
        assert_eq!(p.value(ids[0], "background-color"), "rgba(0, 0, 0, 0)");
        p.engine.set_device(Device { width: 700.0, ..Device::default() });
        assert_eq!(p.value(ids[0], "background-color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        p.engine.remove_sheet(sheet);
        assert_eq!(p.value(ids[0], "background-color"), "rgba(0, 0, 0, 0)");
    }

    #[test]
    fn supports_functions_are_strict() {
        let (mut p, _) = page("", &[("div", None, &[])]);
        assert!(p.engine.supports("at-rule(@supports) and at-rule(@media)"));
        assert!(!p.engine.supports("at-rule(@bogus)"));
        assert!(p.engine.supports("named-feature( Single-axis-scroll-container ) and named-feature(anchor-position-follows-transforms)"));
        for unknown in ["named-feature()", "named-feature(color)", "named-feature(single-axis-scroll-container x)"] {
            assert!(!p.engine.supports(unknown), "{unknown}");
        }
        assert!(p.engine.supports("selector(:is(.a))"));
        for strict in ["selector(:is(:foo, .a))", "selector(:where(:foo, .a))", "selector(:has(:foo, .a))", "selector(:not(:foo, .a))"] {
            assert!(!p.engine.supports(strict), "{strict}");
        }
        assert!(!p.engine.supports("selector(div, div)"));
        assert!(!p.engine.supports("selector(::-webkit-unknown-pseudo)"));
        assert!(p.engine.supports("selector(input::details-content::before)"));
        assert!(!p.engine.supports("selector(x|y)"));
        let (mut p, ids) = page(
            "@namespace x \"http://www.w3.org/1999/xlink\"; .a { color: red } @supports selector(x|y) { .a { color: green } } .b { color: green } @supports selector(y|x) { .b { color: red } } @media { .c { color: green } }",
            &[("div", None, &[]), ("p", Some(0), &[("class", "a")]), ("p", Some(0), &[("class", "b")]), ("p", Some(0), &[("class", "c")])],
        );
        for id in &ids[1..] {
            assert_eq!(p.value(*id, "color"), "rgb(0, 128, 0)");
        }
        let (mut p, ids) = page("div { color: red } div::-webkit-unknown { color: blue } p { color: green }", &[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
    }

    #[test]
    fn custom_property_names_in_references() {
        for css in [
            "p { color: red; } p { color: orange; --0: green; color: var(--\\30); }",
            "p { color: red; --\\ffffff: green; color: var(--\\fffd); }",
            "p { color: red; --: red; color: var(--, green); }",
            "p { color: green; --a: red; color: var(--a) !important !important; }",
            "body { color: red; } @supports (color: var(--a)) and (not (color: var(--a,!))) { p { color: green; } }",
            "body { color: red; } @supports (color: var(--a)) and (not (color: var(--a,;))) { p { color: green; } }",
            "body { color: red; } @supports (--a: a) and (not (--a: var(--b,!important))) { p { color: green; } }",
            "body { color: green; } @supports (--: a) { p { color: red; } }",
        ] {
            let (mut p, ids) = page(css, &[("body", None, &[]), ("p", Some(0), &[])]);
            assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)", "{css}");
        }
        let mut p = Page::new();
        assert!(p.engine.register_property("--", "*", true, None).is_err());
    }

    #[test]
    fn custom_values_are_shared_not_copied() {
        let big = "x".repeat(100_000);
        let (mut p, ids) = page(&format!("p {{ --big: {big} }}"), &[("div", None, &[]), ("p", Some(0), &[]), ("p", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        let a = p.engine.style(ids[1]).unwrap();
        let b = p.engine.style(ids[2]).unwrap();
        let name = crate::properties::custom::Name::new("--big");
        let (va, vb) = (a.custom.get(&name).cloned().flatten().unwrap(), b.custom.get(&name).cloned().flatten().unwrap());
        assert!(std::sync::Arc::ptr_eq(&va, &vb));
    }

    #[test]
    fn many_expensive_selectors_stay_within_the_element_budget() {
        let mut css = String::new();
        for i in 0..300 {
            css.push_str(&format!(":is(div div div div div div div div div div div div div div div div) p.k{i} {{ color: red }}\n"));
        }
        let mut p = Page::new();
        p.sheet(&css);
        let mut spec: Vec<Spec> = vec![("div", None, &[])];
        for i in 0..60 {
            spec.push(("div", Some(i), &[]));
        }
        let ids = p.tree(&spec);
        let leaf = p.element("p");
        let classes: Vec<String> = (0..300).map(|i| format!("k{i}")).collect();
        p.set_attr(leaf, "class", Some(&classes.join(" ")));
        p.append(ids[60], leaf);
        let started = crate::tests::growth::CpuTimer::start();
        p.engine.restyle(&p.dom);
        assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
        assert_eq!(p.value(leaf, "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn user_agent_sheet_is_lowest() {
        let shared = Shared::new(&["div { display: block; margin-top: 8px !important } p { color: green }"]);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        p.engine.add_sheet("div { display: flex; margin-top: 1px !important }", Origin::Author, "", None);
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        assert_eq!(p.value(ids[0], "display"), "flex");
        assert_eq!(p.value(ids[0], "margin-top"), "8px");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
    }
}

mod animate_custom {
    use super::*;
    use crate::{Composite, Driver, Keyframe, Sample};

    fn sample(p: &mut Page, node: NodeId, property: &str, from: &str, to: &str, driver: Driver, progress: f64) -> String {
        let s = Sample {
            property: property.into(),
            from: Keyframe::Value(from.into()),
            from_composite: Composite::Replace,
            to: Keyframe::Value(to.into()),
            to_composite: Composite::Replace,
            driver,
            progress,
        };
        p.engine.sample_animation(&p.dom, node, &s, property).unwrap()
    }

    fn setup() -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet("div { font-size: 20px; color: rgb(0, 0, 200); --gap: 7px }");
        let ids = p.tree(&[("div", None, &[])]);
        p.engine.register_property("--len", "<length>", false, Some("0px")).unwrap();
        p.engine.register_property("--tint", "<color>", true, Some("currentcolor")).unwrap();
        p.engine.restyle(&p.dom);
        (p, ids[0])
    }

    const TRANSITION: Driver = Driver::CssTransition { all: false, allow_discrete: false };
    const DISCRETE_TRANSITION: Driver = Driver::CssTransition { all: false, allow_discrete: true };

    #[test]
    fn registered_keyframes_are_computed_against_the_element() {
        let (mut p, div) = setup();
        assert_eq!(sample(&mut p, div, "--len", "1em", "var(--gap)", Driver::CssAnimation, 0.5), "13.5px");
        assert_eq!(sample(&mut p, div, "--len", "0px", "2em", Driver::WebAnimation, 0.25), "10px");
        assert_eq!(p.value(div, "--len"), "0px");
    }

    #[test]
    fn registered_currentcolor_initial_resolves_against_the_element() {
        let (mut p, div) = setup();
        let mut s = Sample {
            property: "--tint".into(),
            from: Keyframe::Neutral,
            from_composite: Composite::Replace,
            to: Keyframe::Value("rgb(0, 0, 0)".into()),
            to_composite: Composite::Replace,
            driver: Driver::CssAnimation,
            progress: 0.5,
        };
        assert_eq!(p.engine.sample_animation(&p.dom, div, &s, "--tint").as_deref(), Some("rgb(0, 0, 100)"));
        s.progress = 0.0;
        assert_eq!(p.engine.sample_animation(&p.dom, div, &s, "--tint").as_deref(), Some("rgb(0, 0, 200)"));
    }

    #[test]
    fn unregistered_properties_flip() {
        let (mut p, div) = setup();
        assert_eq!(sample(&mut p, div, "--free", "a", "b", Driver::CssAnimation, 0.4), "a");
        assert_eq!(sample(&mut p, div, "--free", "a", "b", Driver::CssAnimation, 0.5), "b");
        assert_eq!(sample(&mut p, div, "--free", "1px", "3px", TRANSITION, 0.1), "3px");
        assert_eq!(sample(&mut p, div, "--free", "1px", "3px", DISCRETE_TRANSITION, 0.1), "1px");
        assert_eq!(sample(&mut p, div, "--free", "1px", "3px", DISCRETE_TRANSITION, 0.6), "3px");
        assert_eq!(sample(&mut p, div, "--len", "1px", "3px", TRANSITION, 0.5), "2px");
    }
}

mod animate_cascade {
    use super::*;
    use crate::{Composite, Driver, Keyframe, Sample};

    fn page(css: &str) -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("div", None, &[])]);
        (p, ids[0])
    }

    fn sample(p: &mut Page, node: NodeId, property: &str, (from, to): (&str, &str), (driver, progress): (Driver, f64), read: &str) -> String {
        let s = Sample {
            property: property.into(),
            from: Keyframe::Value(from.into()),
            from_composite: Composite::Replace,
            to: Keyframe::Value(to.into()),
            to_composite: Composite::Replace,
            driver,
            progress,
        };
        p.engine.sample_animation(&p.dom, node, &s, read).unwrap()
    }

    #[test]
    fn an_animated_font_size_reaches_em_lengths_on_the_element() {
        let (mut p, div) = page("div { width: 10em; line-height: 2em }");
        assert_eq!(sample(&mut p, div, "font-size", ("10px", "20px"), (Driver::CssAnimation, 0.5), "width"), "150px");
        assert_eq!(sample(&mut p, div, "font-size", ("10px", "20px"), (Driver::CssAnimation, 0.5), "line-height"), "30px");
    }

    #[test]
    fn important_declarations_beat_animations() {
        let (mut p, div) = page("div { opacity: 0.25 !important; color: red !important }");
        assert_eq!(sample(&mut p, div, "opacity", ("0", "1"), (Driver::CssAnimation, 0.5), "opacity"), "0.25");
        assert_eq!(sample(&mut p, div, "opacity", ("0", "1"), (Driver::WebAnimation, 0.5), "opacity"), "0.25");
        assert_eq!(sample(&mut p, div, "color", ("black", "white"), (Driver::CssAnimation, 0.5), "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn blended_outline_offsets_snap_like_line_widths() {
        let (mut p, div) = page("");
        let at = |p: &mut Page, (from, to): (&str, &str), progress: f64| {
            sample(p, div, "outline-offset", (from, to), (Driver::WebAnimation, progress), "outline-offset")
        };
        assert_eq!(at(&mut p, ("0px", "10px"), 0.25), "2px");
        assert_eq!(at(&mut p, ("0px", "-10px"), 0.25), "-2px");
        assert_eq!(at(&mut p, ("10px", "0px"), 0.75), "2px");
        assert_eq!(at(&mut p, ("0px", "1px"), 0.5), "1px", "below one device pixel rounds away from zero");
        assert_eq!(at(&mut p, ("0px", "-1px"), 0.5), "-1px");
        assert_eq!(at(&mut p, ("0px", "10px"), 0.0), "0px");
        assert_eq!(at(&mut p, ("inset", "10px"), 0.25), "inset");
        assert_eq!(at(&mut p, ("inset", "10px"), 0.75), "10px");
    }

    #[test]
    fn line_widths_are_blended_before_they_are_made_whole() {
        let (mut p, div) = page("div { border-style: solid; zoom: 1.5 }");
        for (progress, value) in [(0.0, "0.666667px"), (0.13, "2px"), (0.25, "3.33333px"), (0.5, "6px"), (0.77, "8.66667px")] {
            for driver in [Driver::WebAnimation, Driver::CssAnimation] {
                let at = sample(&mut p, div, "border-top-width", ("1px", "11px"), (driver, progress), "border-top-width");
                assert_eq!(at, value, "at {progress}");
            }
        }
    }

    #[test]
    fn added_keyframes_composite_with_the_underlying_size_first() {
        let (mut p, div) = page(":root { interpolate-size: allow-keywords } div { min-width: max-content }");
        let mut s = Sample {
            property: "min-width".into(),
            from: Keyframe::Value("100px".into()),
            from_composite: Composite::Add,
            to: Keyframe::Value("min-content".into()),
            to_composite: Composite::Add,
            driver: Driver::WebAnimation,
            progress: 0.0,
        };
        let mut at = |progress: f64| {
            s.progress = progress;
            p.engine.sample_animation(&p.dom, div, &s, "min-width").unwrap()
        };
        assert_eq!(at(0.0), "calc-size(max-content, 100px + size)");
        assert_eq!(at(0.5), "min-content");
        assert_eq!(at(1.0), "min-content");
    }
}

mod running_animations {
    use super::*;

    fn page(css: &str) -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("div", None, &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids[0])
    }

    fn at(p: &mut Page, node: NodeId, ms: f64, property: &str) -> String {
        p.engine.set_time(ms);
        p.value(node, property)
    }

    const FADE: &str = "@keyframes fade { from { opacity: 0 } to { opacity: 1 } } ";

    #[test]
    fn a_css_animation_runs_on_the_clock() {
        let (mut p, div) = page(&format!("{FADE} div {{ animation: fade 10s linear }}"));
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 2500.0, "opacity"), "0.25");
        assert!(p.engine.needs_tick());
        assert_eq!(at(&mut p, div, 7500.0, "opacity"), "0.75");
        assert_eq!(at(&mut p, div, 10000.0, "opacity"), "1");
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn delay_fill_and_direction() {
        let (mut p, div) = page(&format!("{FADE} div {{ opacity: 0.5; animation: fade 10s linear 2s 2 alternate both }}"));
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 4500.0, "opacity"), "0.25");
        assert_eq!(at(&mut p, div, 14500.0, "opacity"), "0.75");
        assert_eq!(at(&mut p, div, 50000.0, "opacity"), "0");
        let (mut p, div) = page(&format!("{FADE} div {{ opacity: 0.25; animation: fade 10s linear -5s }}"));
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0.5");
        assert_eq!(at(&mut p, div, 60000.0, "opacity"), "0.25");
    }

    #[test]
    fn keyframe_offsets_easing_and_neutral_ends() {
        let (mut p, div) = page("@keyframes k { 50% { width: 100px; animation-timing-function: steps(2, end) } } div { width: 0px; animation: k 10s linear }");
        assert_eq!(at(&mut p, div, 2500.0, "width"), "50px");
        assert_eq!(at(&mut p, div, 6000.0, "width"), "100px");
        assert_eq!(at(&mut p, div, 8000.0, "width"), "50px");
    }

    #[test]
    fn pausing_freezes_and_resuming_continues() {
        let (mut p, div) = page(&format!("{FADE} div {{ animation: fade 10s linear }} div.paused {{ animation-play-state: paused }}"));
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "0.2");
        p.set_attr(div, "class", Some("paused"));
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "0.2");
        assert_eq!(at(&mut p, div, 6000.0, "opacity"), "0.2");
        assert!(!p.engine.needs_tick());
        p.set_attr(div, "class", Some(""));
        assert_eq!(at(&mut p, div, 6000.0, "opacity"), "0.2");
        assert_eq!(at(&mut p, div, 8000.0, "opacity"), "0.4");
    }

    #[test]
    fn animated_inherited_values_reach_children_and_important_wins() {
        let mut p = Page::new();
        p.sheet("@keyframes grow { from { font-size: 10px } to { font-size: 20px } } div { animation: grow 10s linear } p { width: 2em; opacity: 1 !important; animation: fade 10s linear } @keyframes fade { from { opacity: 0 } to { opacity: 0 } }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.restyle(&p.dom);
        assert_eq!(at(&mut p, ids[1], 5000.0, "width"), "30px");
        assert_eq!(p.value(ids[1], "opacity"), "1");
    }

    #[test]
    fn many_animations_with_many_keyframes_stay_within_the_work_budget() {
        let frames: String =
            (0..2000).map(|k| format!("{}% {{ opacity: {}; width: {k}px; height: {k}px }} ", f64::from(k) / 20.0, f64::from(k % 10) / 10.0)).collect();
        let names = vec!["big"; 256].join(", ");
        let (mut p, div) =
            page(&format!("@keyframes big {{ {frames} }} div {{ animation-name: {names}; animation-duration: 10s; animation-timing-function: linear }}"));
        let started = crate::tests::growth::CpuTimer::start();
        let value = at(&mut p, div, 5000.0, "width");
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
        assert!(value.ends_with("px"));
    }

    #[test]
    fn the_timeline_does_not_go_back() {
        let (mut p, div) = page(&format!("{FADE} div {{ animation: fade 10s linear }}"));
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "0.5");
        assert_eq!(p.engine.time(), 5000.0);
        p.engine.set_time(f64::NAN);
        assert_eq!(p.engine.time(), 5000.0);
        assert_eq!(at(&mut p, div, 7500.0, "opacity"), "0.75");
        assert_eq!(at(&mut p, div, 10000.0, "opacity"), "1");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "1");
    }

    #[test]
    fn clearing_the_animation_name_stops_it() {
        let (mut p, div) = page(&format!("{FADE} div {{ animation: fade 10s linear infinite }} div.off {{ animation: none }}"));
        assert_eq!(at(&mut p, div, 1000.0, "opacity"), "0.1");
        assert!(p.engine.needs_tick());
        p.set_attr(div, "class", Some("off"));
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "1");
        assert!(!p.engine.needs_tick());
    }
}

mod running_transitions {
    use super::*;
    use crate::AnimationKind;

    fn page(css: &str) -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("div", None, &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids[0])
    }

    fn at(p: &mut Page, node: NodeId, ms: f64, property: &str) -> String {
        p.engine.set_time(ms);
        p.value(node, property)
    }

    fn class(p: &mut Page, node: NodeId, value: &str) {
        p.set_attr(node, "class", Some(value));
    }

    #[test]
    fn a_change_after_a_delay_waits_for_it() {
        for timing in ["0s 1s", "0s step-start 1s"] {
            let (mut p, div) =
                page(&format!("div {{ opacity: 1; transition: visibility {timing}, opacity {timing} }} div.out {{ visibility: hidden; opacity: 0 }}"));
            class(&mut p, div, "out");
            assert_eq!((p.value(div, "visibility").as_str(), p.value(div, "opacity").as_str()), ("visible", "1"), "{timing}");
            assert_eq!((at(&mut p, div, 999.0, "visibility").as_str(), p.value(div, "opacity").as_str()), ("visible", "1"), "{timing}");
            assert_eq!((at(&mut p, div, 1000.0, "visibility").as_str(), p.value(div, "opacity").as_str()), ("hidden", "0"), "{timing}");
        }
    }

    #[test]
    fn a_transitioning_element_still_follows_what_its_values_use() {
        let mut p = Page::new();
        p.sheet("p { height: calc(sibling-count() * 2px); transition: height 10s linear }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("span", Some(0), &[]), ("span", Some(0), &[])]);
        p.engine.set_time(0.0);
        assert_eq!(p.value(ids[1], "height"), "6px");
        let extra = p.element("span");
        p.append(ids[0], extra);
        assert_eq!(p.value(ids[1], "height"), "6px");
        p.engine.set_time(5000.0);
        assert_eq!(p.value(ids[1], "height"), "7px");
        p.detach(extra);
        assert_eq!(p.value(ids[1], "height"), "7px");
        p.engine.set_time(7500.0);
        assert_eq!(p.value(ids[1], "height"), "6.5px");
        p.engine.set_time(10000.0);
        assert_eq!(p.value(ids[1], "height"), "6px");
    }

    #[test]
    fn values_that_follow_a_transitioning_font_size_start_no_transition_later() {
        for forced in [false, true] {
            let (mut p, div) =
                page("div { font-size: 16px; transition: font-size 1s linear, width 4s linear } div.on { font-size: 32px; width: calc(1px + 1em) }");
            class(&mut p, div, "on");
            assert_eq!(p.value(div, "width"), "17px", "forced {forced}");
            if forced {
                p.engine.set_shortcuts(true);
                assert_eq!(p.value(div, "width"), "17px", "forced {forced}");
            }
            assert_eq!(at(&mut p, div, 500.0, "width"), "25px", "forced {forced}");
            assert_eq!(at(&mut p, div, 1000.0, "width"), "33px", "forced {forced}");
        }
    }

    #[test]
    fn elements_that_are_not_rendered_do_not_transition() {
        let (mut p, div) = page(
            "div { color: rgb(255, 0, 0); transition: color 10s linear } div.green { color: rgb(0, 128, 0) } div.gone { display: none } div.gone.green { display: none }",
        );
        class(&mut p, div, "gone");
        assert_eq!(at(&mut p, div, 0.0, "color"), "rgb(255, 0, 0)");
        class(&mut p, div, "gone green");
        p.engine.restyle(&p.dom);
        assert!(p.engine.take_events().is_empty(), "no transition on an element that is not rendered");
        class(&mut p, div, "green");
        assert_eq!(at(&mut p, div, 100.0, "color"), "rgb(0, 128, 0)", "no transition for a newly rendered element");
        class(&mut p, div, "");
        assert_eq!(at(&mut p, div, 200.0, "color"), "rgb(0, 128, 0)");
        p.engine.take_events();
        class(&mut p, div, "gone green");
        p.engine.set_time(300.0);
        p.engine.restyle(&p.dom);
        let kinds: Vec<_> = p.engine.take_events().into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![crate::EventKind::TransitionCancel], "a running transition is cancelled when the element stops being rendered");
    }

    #[test]
    fn shorthands_keep_the_easing_as_written() {
        let bezier = "cubic-bezier(0, 1.8333333333333333, 1, 1.8333333333333333)";
        for css in [
            format!(
                "@keyframes z {{ to {{ opacity: 0.5 }} }} div {{ opacity: 0; animation-name: z; animation-duration: 100s; animation-delay: -50s; animation-timing-function: {bezier} }}"
            ),
            format!("@keyframes z {{ to {{ opacity: 0.5 }} }} div {{ opacity: 0; animation: z 100s -50s {bezier} }}"),
            format!("div {{ opacity: 0; transition: opacity 100s -50s {bezier} }} div.on {{ opacity: 0.5 }}"),
        ] {
            let (mut p, div) = page(&css);
            at(&mut p, div, 0.0, "opacity");
            class(&mut p, div, "on");
            assert_eq!(at(&mut p, div, 0.0, "opacity"), "0.75", "{css}");
        }
    }

    #[test]
    fn a_change_starts_a_transition_that_runs_to_the_end() {
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s linear } div.on { opacity: 1 }");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert!(p.engine.needs_tick());
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
        assert_eq!(at(&mut p, div, 10000.0, "opacity"), "1");
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn reversing_halfway_shortens_the_way_back() {
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s linear } div.on { opacity: 1 }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 2500.0, "opacity"), "0.25");
        class(&mut p, div, "");
        assert_eq!(at(&mut p, div, 2500.0, "opacity"), "0.25");
        assert_eq!(at(&mut p, div, 3750.0, "opacity"), "0.125");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0");
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn transitions_between_important_values_win_over_them() {
        let (mut p, div) = page("div { opacity: 0 !important; transition: opacity 10s linear } div.on { opacity: 1 !important }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
    }

    const REGISTERED: &str =
        "@property --n { syntax: '<number>'; inherits: true; initial-value: 0 } @property --m { syntax: '<length>'; inherits: false; initial-value: 0px } ";

    fn registered(css: &str) -> (Page, NodeId, NodeId) {
        let mut p = Page::new();
        p.sheet(&format!("{REGISTERED}{css}"));
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids[0], ids[1])
    }

    #[test]
    fn registered_custom_properties_transition_with_what_follows_them() {
        for important in ["", " !important"] {
            let css = format!(
                "div {{ --m: 0px{important}; --n: 0; width: var(--m); transition: --m 1s linear, --n 2s linear }}
                div.on {{ --m: 100px{important}; --n: 10 }} p {{ height: calc(var(--n) * 1px) }}"
            );
            let (mut p, div, child) = registered(&css);
            class(&mut p, div, "on");
            assert_eq!([at(&mut p, div, 0.0, "--m"), p.value(div, "width"), p.value(child, "height")], ["0px", "0px", "0px"]);
            assert_eq!([at(&mut p, div, 500.0, "--m"), p.value(div, "width"), p.value(child, "height")], ["50px", "50px", "2.5px"], "{important}");
            assert_eq!([at(&mut p, div, 1000.0, "--m"), p.value(div, "width"), p.value(child, "height")], ["100px", "100px", "5px"]);
            assert!(p.engine.needs_tick());
            assert_eq!(at(&mut p, child, 2000.0, "--n"), "10");
            assert!(!p.engine.needs_tick());
            let names: Vec<_> = p.engine.take_events().into_iter().map(|e| (e.kind, e.name.to_string())).collect();
            assert!(names.contains(&(crate::EventKind::TransitionEnd, "--m".into())), "{names:?}");
        }
    }

    #[test]
    fn custom_properties_transition_only_by_name_and_as_what_they_are_registered() {
        let started = |transition: &str, name: &str, from: &str, to: &str| {
            let css = format!("div {{ {name}: {from}; transition: {transition} }} div.on {{ {name}: {to} }}");
            let (mut p, div, _) = registered(&css);
            class(&mut p, div, "on");
            p.engine.restyle(&p.dom);
            let kinds: Vec<_> = p.engine.animations(Some(div)).into_iter().map(|a| a.kind).collect();
            let half = at(&mut p, div, 400.0, name);
            (kinds == [AnimationKind::Transition { property: name.into() }], half)
        };
        assert_eq!(started("--m 1s linear", "--m", "0px", "10px"), (true, "4px".into()));
        assert_eq!(started("--m 1s linear, all 2s", "--m", "0px", "10px"), (true, "4px".into()));
        assert_eq!(started("all 1s linear", "--m", "0px", "10px"), (false, "10px".into()));
        assert_eq!(started("--u 1s linear", "--u", "0px", "10px"), (false, "10px".into()));
        assert_eq!(started("--u 1s linear allow-discrete", "--u", "0px", "10px"), (true, "0px".into()));
    }

    #[test]
    fn a_custom_property_turns_back_and_changes_its_aim() {
        let (mut p, div, _) =
            registered("div { --m: 0px; transition: --m 1s linear } div.on { --m: 100px } div.far { --m: 200px } div.none { transition: none }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "--m"), "0px");
        assert_eq!(at(&mut p, div, 250.0, "--m"), "25px");
        class(&mut p, div, "");
        assert_eq!([at(&mut p, div, 250.0, "--m"), at(&mut p, div, 500.0, "--m")], ["25px", "0px"]);
        class(&mut p, div, "on");
        assert_eq!([at(&mut p, div, 600.0, "--m"), at(&mut p, div, 850.0, "--m")], ["0px", "25px"]);
        class(&mut p, div, "far");
        assert_eq!([at(&mut p, div, 850.0, "--m"), at(&mut p, div, 1350.0, "--m")], ["25px", "112.5px"]);
        class(&mut p, div, "none");
        assert_eq!(at(&mut p, div, 1350.0, "--m"), "0px");
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn a_custom_property_of_a_css_animation_starts_no_transition() {
        let (mut p, div, _) =
            registered("@keyframes k { to { --m: 100px } } div { --m: 0px; transition: --m 1s linear; animation: k 1s linear } div.on { --m: 50px }");
        assert_eq!(at(&mut p, div, 500.0, "--m"), "50px");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 500.0, "--m"), "75px");
        assert_eq!(p.engine.animations(Some(div)).len(), 1);
        assert_eq!(at(&mut p, div, 2000.0, "--m"), "50px");
    }

    #[test]
    fn a_new_sheet_starts_transitions() {
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s linear }");
        p.sheet("div { opacity: 1 }");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
    }

    #[test]
    fn a_running_transition_keeps_the_css_animation_values() {
        let (mut p, div) = page(
            "@keyframes grow { from { width: 0px } to { width: 100px } } div { opacity: 0; animation: grow 10s linear; transition: opacity 10s linear } div.on { opacity: 1 }",
        );
        assert_eq!(at(&mut p, div, 2000.0, "width"), "20px");
        class(&mut p, div, "on");
        assert_eq!(p.value(div, "opacity"), "0");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.3");
        assert_eq!(p.value(div, "width"), "50px");
    }

    #[test]
    fn negative_delay_and_cancelling_by_property() {
        let (mut p, div) = page("div { width: 0px; transition: width 10s linear -5s } div.on { width: 100px } div.off { width: 100px; transition: none }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "width"), "50px");
        class(&mut p, div, "off");
        assert_eq!(at(&mut p, div, 1000.0, "width"), "100px");
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn a_full_restyle_keeps_running_transitions_and_their_start() {
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s linear } div.on { opacity: 1 }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "0.2");
        p.sheet("p { color: red }");
        assert_eq!(at(&mut p, div, 4000.0, "opacity"), "0.4");
        class(&mut p, div, "");
        p.sheet("i { color: red }");
        assert_eq!(at(&mut p, div, 4000.0, "opacity"), "0.4");
    }

    #[test]
    fn a_transition_declared_with_the_change_starts_in_a_full_restyle_too() {
        let (mut p, div) = page("div { opacity: 0 } div.on { opacity: 1; transition: opacity 10s linear }");
        class(&mut p, div, "on");
        p.sheet("p { color: red }");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
    }

    #[test]
    fn display_none_waits_for_the_end_of_an_allow_discrete_transition() {
        let (mut p, div) = page("div { transition: display 10s allow-discrete } div.gone { display: none }");
        class(&mut p, div, "gone");
        assert_eq!(at(&mut p, div, 0.0, "display"), "block");
        assert_eq!(at(&mut p, div, 9000.0, "display"), "block");
        assert_eq!(at(&mut p, div, 10000.0, "display"), "none");
    }

    #[test]
    fn a_display_transition_keeps_the_fade_out_running() {
        let (mut p, div) = page("div { opacity: 1; transition: opacity 10s linear, display 10s allow-discrete } div.gone { opacity: 0; display: none }");
        p.engine.take_events();
        class(&mut p, div, "gone");
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "1");
        assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
        assert_eq!(p.value(div, "display"), "block");
        let kinds: Vec<_> = p.engine.take_events().into_iter().map(|e| e.kind).collect();
        assert!(!kinds.contains(&crate::EventKind::TransitionCancel), "{kinds:?}");
        assert_eq!(at(&mut p, div, 10000.0, "display"), "none");
        let (mut p, div) = page("div { opacity: 1; transition: opacity 10s linear } div.gone { opacity: 0; display: none }");
        p.engine.take_events();
        class(&mut p, div, "gone");
        p.engine.set_time(1000.0);
        p.engine.restyle(&p.dom);
        assert!(p.engine.take_events().is_empty(), "no transition without a display transition keeping the element rendered");
    }

    #[test]
    fn hidden_ancestors_and_display_contents() {
        let mut p = Page::new();
        p.sheet("div.gone { display: none } p { color: rgb(255, 0, 0); transition: color 10s linear } p.green { color: rgb(0, 128, 0) } section { display: contents; color: rgb(255, 0, 0); transition: color 10s linear } section.green { color: rgb(0, 128, 0) }");
        let ids = p.tree(&[("body", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[]), ("section", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.set_attr(ids[2], "class", Some("green"));
        p.set_attr(ids[3], "class", Some("green"));
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[3], "color"), "rgb(255, 0, 0)", "display: contents elements transition like rendered ones");
        p.engine.take_events();
        p.set_attr(ids[1], "class", Some("gone"));
        p.engine.set_time(1000.0);
        p.engine.restyle(&p.dom);
        let kinds: Vec<_> = p.engine.take_events().into_iter().filter(|e| e.node == ids[2]).map(|e| e.kind).collect();
        assert_eq!(kinds, vec![crate::EventKind::TransitionCancel], "a display: none ancestor cancels the transition");
        p.set_attr(ids[2], "class", Some(""));
        p.set_attr(ids[1], "class", Some(""));
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)", "no transition for a newly rendered descendant");
    }

    #[test]
    fn a_long_transition_property_list_stays_cheap() {
        super::growth::assert_linear(5000, |entries| {
            let all = vec!["all"; entries].join(", ");
            let (mut p, div) = page(&format!(
                "div {{ opacity: 0; transition-property: {all}, opacity; transition-duration: 10s; transition-timing-function: linear }} div.on {{ opacity: 1 }}"
            ));
            class(&mut p, div, "on");
            let (took, ()) = super::growth::timed(|| {
                assert_eq!(at(&mut p, div, 0.0, "opacity"), "0");
                assert_eq!(at(&mut p, div, 5000.0, "opacity"), "0.5");
            });
            took
        });
    }

    #[test]
    fn inherited_animated_values_start_no_transitions_whatever_else_changes() {
        for variant in ["ticks", "unrelated class", "full restyle"] {
            let mut p = Page::new();
            p.sheet("@keyframes fade { from { color: rgb(0, 0, 0) } to { color: rgb(0, 0, 200) } } div { animation: fade 10s linear } p { transition: color 1s linear }");
            let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("span", Some(0), &[])]);
            p.engine.set_time(0.0);
            p.engine.restyle(&p.dom);
            for frame in 1..=120 {
                let ms = f64::from(frame) * 16.0;
                p.engine.set_time(ms);
                match variant {
                    "unrelated class" => p.set_attr(ids[2], "class", Some(if frame % 2 == 0 { "a" } else { "b" })),
                    "full restyle" => p.engine.set_shortcuts(true),
                    _ => {}
                }
                let blue = (ms / 10000.0 * 200.0).round();
                assert_eq!(p.value(ids[1], "color"), format!("rgb(0, 0, {blue})"), "{variant}, frame {frame}");
            }
        }
    }

    #[test]
    fn what_inherits_from_a_transition_goes_to_its_end_in_its_own_time() {
        for variant in ["ticks", "own class", "full restyle"] {
            let mut p = Page::new();
            p.sheet(
                "#o { color: rgb(0, 0, 0); transition: color 10s linear } #o.on { color: rgb(0, 0, 200) }
                 #same { transition: color 10s linear } #slow { transition: color 20s linear } #quick { transition: color 4s linear }
                 #late { transition: color 4s 2s linear } #own { color: rgb(200, 0, 0); transition: color 10s linear } .on #own { color: unset }
                 #other { transition: width 1s }",
            );
            let ids = p.tree(&[
                ("div", None, &[("id", "o")]),
                ("section", Some(0), &[]),
                ("p", Some(1), &[("id", "same")]),
                ("p", Some(1), &[("id", "slow")]),
                ("p", Some(1), &[("id", "quick")]),
                ("p", Some(1), &[("id", "late")]),
                ("p", Some(1), &[("id", "own")]),
                ("p", Some(1), &[("id", "other")]),
                ("b", Some(2), &[]),
            ]);
            p.engine.set_time(0.0);
            p.engine.restyle(&p.dom);
            p.set_attr(ids[0], "class", Some("on"));
            let expected = |t: f64| {
                let of = |from: f64, end: f64| 200.0 * ((t - from) / (end - from)).clamp(0.0, 1.0);
                let blue = |v: f64| format!("rgb(0, 0, {})", v.round());
                let around = of(0.0, 10.0);
                let quick = if t < 4.0 { of(0.0, 4.0) } else { around };
                let late = if t < 6.0 { of(2.0, 6.0) } else { around };
                [
                    blue(around),
                    blue(around),
                    blue(of(0.0, 20.0)),
                    blue(quick),
                    blue(late),
                    format!("rgb({}, 0, {})", (200.0 - around).round(), around.round()),
                    blue(around),
                    blue(around),
                ]
            };
            for frame in 0..=22u32 {
                let t = f64::from(frame);
                p.engine.set_time(t * 1000.0);
                match variant {
                    "own class" => {
                        for &id in &ids[2..] {
                            p.set_attr(id, "class", Some(if frame % 2 == 0 { "a" } else { "b" }));
                        }
                    }
                    "full restyle" => p.engine.set_shortcuts(true),
                    _ => {}
                }
                let values: Vec<String> = [0, 2, 3, 4, 5, 6, 7, 8].iter().map(|&i| p.value(ids[i], "color")).collect();
                assert_eq!(values, expected(t), "{variant}, {t} s");
            }
            assert!(!p.engine.needs_tick());
        }
    }

    #[test]
    fn what_comes_to_a_transition_or_is_told_of_one_midway_follows_it() {
        let mut p = Page::new();
        p.sheet("div { color: rgb(0, 0, 0); transition: color 10s linear } div.on { color: rgb(0, 0, 200) } .t { transition: color 20s linear }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.set_attr(ids[0], "class", Some("on"));
        p.engine.restyle(&p.dom);
        p.engine.set_time(2000.0);
        p.engine.restyle(&p.dom);
        p.set_attr(ids[1], "class", Some("t"));
        let new = p.element("p");
        p.set_attr(new, "class", Some("t"));
        p.append(ids[0], new);
        for t in 2..=12u32 {
            p.engine.set_time(f64::from(t) * 1000.0);
            let blue = format!("rgb(0, 0, {})", 20 * t.min(10));
            assert_eq!([p.value(ids[0], "color"), p.value(ids[1], "color"), p.value(new, "color")], [blue.clone(), blue.clone(), blue], "{t} s");
        }
        p.set_attr(ids[0], "class", None);
        p.engine.restyle(&p.dom);
        p.engine.set_time(17000.0);
        assert_eq!([p.value(ids[0], "color"), p.value(ids[1], "color")], ["rgb(0, 0, 100)", "rgb(0, 0, 150)"]);
    }

    #[test]
    fn a_reversal_in_the_same_frame_as_a_tick_starts_from_the_value_now() {
        let mut p = Page::new();
        p.sheet("div { opacity: 0; transition: opacity 10s linear } div.on { opacity: 1 }");
        let ids = p.tree(&[("div", None, &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.set_attr(ids[0], "class", Some("on"));
        p.engine.restyle(&p.dom);
        p.engine.set_time(2500.0);
        assert_eq!(p.value(ids[0], "opacity"), "0.25");
        p.engine.set_time(5000.0);
        p.set_attr(ids[0], "class", Some(""));
        assert_eq!(p.value(ids[0], "opacity"), "0.5");
        p.engine.set_time(7500.0);
        assert_eq!(p.value(ids[0], "opacity"), "0.25");
    }

    #[test]
    fn discrete_properties_need_allow_discrete() {
        let (mut p, div) = page("div { float: left; transition: float 10s linear } div.on { float: right }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 1000.0, "float"), "right");
        let (mut p, div) = page("div { float: left; transition: float 10s linear allow-discrete } div.on { float: right }");
        class(&mut p, div, "on");
        assert_eq!(at(&mut p, div, 0.0, "float"), "left");
        assert_eq!(at(&mut p, div, 4000.0, "float"), "left");
        assert_eq!(at(&mut p, div, 6000.0, "float"), "right");
    }
}

mod animation_events {
    use super::*;
    use crate::EventKind::*;

    fn page(css: &str) -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("div", None, &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids[0])
    }

    fn tick(p: &mut Page, ms: f64) -> Vec<(crate::EventKind, String, f64)> {
        p.engine.set_time(ms);
        p.engine.restyle(&p.dom);
        p.engine.take_events().into_iter().map(|e| (e.kind, e.name.to_string(), e.elapsed)).collect()
    }

    fn run(p: &mut Page, until: f64, step: f64) -> Vec<(crate::EventKind, f64)> {
        let mut seen = Vec::new();
        let mut ms = 0.0;
        while ms < until {
            ms += step;
            seen.extend(tick(p, ms).into_iter().map(|(kind, _, elapsed)| (kind, elapsed)));
        }
        seen
    }

    #[test]
    fn elapsed_times_are_the_written_seconds_in_double_precision() {
        for ms in [1u32, 7, 16, 70, 100, 110, 300, 333, 1000, 1100, 2500, 99_999] {
            let s = f64::from(ms) / 1000.0;
            for written in [format!("{ms}ms"), format!("{s}s")] {
                let (mut p, div) = page(&format!("@keyframes k {{ to {{ opacity: 0 }} }} div {{ animation: k {written} 3 }}"));
                assert_eq!(p.engine.take_events().into_iter().map(|e| (e.kind, e.elapsed)).collect::<Vec<_>>(), vec![(AnimationStart, 0.0)], "{written}");
                let seen = run(&mut p, f64::from(ms) * 3.5, f64::from(ms) / 4.0);
                assert_eq!(seen, vec![(AnimationIteration, s), (AnimationIteration, 2.0 * s), (AnimationEnd, s * 3.0)], "{written}");
                assert_eq!(p.value(div, "animation-duration"), format!("{s}s"), "{written}");
            }
        }
        let (mut p, _) = page("@keyframes k { to { opacity: 0 } } div { animation: k 1.1s -0.3s }");
        assert_eq!(p.engine.take_events().into_iter().map(|e| (e.kind, e.elapsed)).collect::<Vec<_>>(), vec![(AnimationStart, 0.3)]);
        assert_eq!(run(&mut p, 1000.0, 100.0), vec![(AnimationEnd, 1.1)]);
        let (mut p, div) = page("div { opacity: 1; transition: opacity 0.07s 0.03s linear } div.on { opacity: 0 }");
        p.set_attr(div, "class", Some("on"));
        assert_eq!(run(&mut p, 200.0, 10.0), vec![(TransitionRun, 0.0), (TransitionStart, 0.0), (TransitionEnd, 0.07)]);
    }

    #[test]
    fn events_come_out_by_scheduled_time_with_transitions_first() {
        let mut p = Page::new();
        p.sheet(
            "@keyframes k { to { opacity: 0 } } #a.on { animation: k 100ms } #t { transition: left 200ms 50ms linear; left: 0 } #t.on { left: 50px } \
             #p::before { content: ''; animation: k 300ms }",
        );
        let ids = p.tree(&[("body", None, &[]), ("div", Some(0), &[("id", "a")]), ("div", Some(0), &[("id", "t")]), ("div", Some(0), &[("id", "p")])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        let named = |p: &mut Page| -> Vec<(crate::EventKind, NodeId, bool)> {
            p.engine.take_events().into_iter().map(|e| (e.kind, e.node, e.pseudo.is_some())).collect()
        };
        assert_eq!(named(&mut p), vec![(AnimationStart, ids[3], true)]);
        p.set_attr(ids[1], "class", Some("on"));
        p.set_attr(ids[2], "class", Some("on"));
        p.engine.set_time(16.0);
        p.engine.restyle(&p.dom);
        assert_eq!(named(&mut p), vec![(TransitionRun, ids[2], false), (AnimationStart, ids[1], false)], "same time: the transition first");
        p.engine.set_time(150.0);
        p.engine.restyle(&p.dom);
        assert_eq!(named(&mut p), vec![(TransitionStart, ids[2], false), (AnimationEnd, ids[1], false)], "by time: 66 before 116");
        p.engine.set_time(320.0);
        p.engine.restyle(&p.dom);
        p.engine.set_time(400.0);
        p.engine.restyle(&p.dom);
        assert_eq!(named(&mut p), vec![(TransitionEnd, ids[2], false), (AnimationEnd, ids[3], true)], "266 before 300, taken together");
    }

    #[test]
    fn css_animations_report_start_iteration_end_and_cancel() {
        let (mut p, div) = page("@keyframes k { to { opacity: 0 } } div { animation: k 10s 2 }");
        assert_eq!(p.engine.take_events().into_iter().map(|e| (e.kind, e.elapsed)).collect::<Vec<_>>(), vec![(AnimationStart, 0.0)]);
        assert_eq!(tick(&mut p, 5000.0), vec![]);
        assert_eq!(tick(&mut p, 15000.0), vec![(AnimationIteration, "k".into(), 10.0)]);
        assert_eq!(tick(&mut p, 25000.0), vec![(AnimationEnd, "k".into(), 20.0)]);
        assert_eq!(tick(&mut p, 26000.0), vec![]);
        let (mut p, div2) = page("@keyframes k { to { opacity: 0 } } div { animation: k 10s -4s } div.off { animation: none }");
        assert_eq!(p.engine.take_events().into_iter().map(|e| (e.kind, e.elapsed)).collect::<Vec<_>>(), vec![(AnimationStart, 4.0)]);
        tick(&mut p, 1000.0);
        p.set_attr(div2, "class", Some("off"));
        assert_eq!(tick(&mut p, 2000.0), vec![(AnimationCancel, "k".into(), 6.0)], "the active time when it is canceled, not when last sampled");
        let (mut p, div3) = page("@keyframes k { to { opacity: 0 } } div { animation: k 100ms 2 } div.off { animation: none }");
        p.engine.take_events();
        tick(&mut p, 50.0);
        p.set_attr(div3, "class", Some("off"));
        assert_eq!(tick(&mut p, 66.0), vec![(AnimationCancel, "k".into(), 0.066)]);
        let _ = div;
    }

    fn moving_page() -> (Page, Vec<NodeId>) {
        let mut p = Page::new();
        p.sheet(
            "@keyframes k { to { opacity: 0 } } p { animation: k 10s linear; transition: width 10s linear, color 10s linear; width: 0px }
             p.wide { width: 100px } p::before { content: ''; animation: k 10s linear } div { color: rgb(0, 0, 0) } #b { color: rgb(100, 0, 0) }",
        );
        let ids = p.tree(&[("body", None, &[]), ("div", Some(0), &[]), ("div", Some(0), &[("id", "b")]), ("p", Some(1), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.set_attr(ids[3], "class", Some("wide"));
        p.engine.restyle(&p.dom);
        tick(&mut p, 2000.0);
        assert_eq!((p.value(ids[3], "width"), p.value(ids[3], "opacity")), ("20px".into(), "0.8".into()));
        (p, ids)
    }

    #[test]
    fn what_is_put_elsewhere_starts_its_animations_again_and_ends_its_transitions() {
        let (mut p, ids) = moving_page();
        p.detach(ids[3]);
        p.append(ids[2], ids[3]);
        let mut seen = tick(&mut p, 2000.0);
        seen.sort_by_key(|(kind, name, elapsed)| format!("{kind:?}{name}{elapsed}"));
        let events = [
            (AnimationCancel, "k".to_owned(), 2.0),
            (AnimationCancel, "k".to_owned(), 2.0),
            (AnimationStart, "k".to_owned(), 0.0),
            (AnimationStart, "k".to_owned(), 0.0),
            (TransitionCancel, "width".to_owned(), 2.0),
        ];
        assert_eq!(seen, events);
        tick(&mut p, 3000.0);
        assert_eq!((p.value(ids[3], "width"), p.value(ids[3], "opacity")), ("100px".into(), "0.9".into()));
        assert_eq!(p.value(ids[3], "color"), "rgb(100, 0, 0)");
        p.assert_clean();
    }

    #[test]
    fn what_is_lifted_and_put_down_keeps_its_animations_and_transitions() {
        let (mut p, ids) = moving_page();
        p.take_out(ids[3], true);
        p.append(ids[2], ids[3]);
        assert_eq!(tick(&mut p, 2000.0), vec![(TransitionRun, "color".to_owned(), 0.0), (TransitionStart, "color".to_owned(), 0.0)]);
        tick(&mut p, 3000.0);
        assert_eq!((p.value(ids[3], "width"), p.value(ids[3], "opacity")), ("30px".into(), "0.7".into()));
        assert_eq!(p.value(ids[3], "color"), "rgb(10, 0, 0)");
        p.assert_clean();
        let loose = p.element("div");
        p.take_out(ids[3], true);
        p.append(loose, ids[3]);
        assert_eq!(tick(&mut p, 3000.0).len(), 4, "all of it ends outside of the document");
        assert!(!p.engine.needs_tick());
        p.assert_clean();
    }

    #[test]
    fn a_sheet_that_moves_cascades_from_its_new_place() {
        let mut p = Page::new();
        let red = p.sheet("p { color: red } @keyframes k { from { width: 1px } } p { animation: k 1s steps(1) } @layer a, b;");
        let blue = p.sheet("p { color: blue } @keyframes k { from { width: 2px } } @layer b { p { top: 1px } } @layer a { p { top: 2px } }");
        let ids = p.tree(&[("body", None, &[]), ("p", Some(0), &[]), ("i", Some(0), &[])]);
        let look = |p: &mut Page| {
            p.engine.restyle(&p.dom);
            p.assert_clean();
            ["color", "width", "top"].map(|name| p.value(ids[1], name))
        };
        assert_eq!(look(&mut p), ["rgb(0, 0, 255)", "2px", "1px"]);
        assert!(p.engine.move_sheet(red, None));
        assert_eq!(look(&mut p), ["rgb(255, 0, 0)", "1px", "2px"], "last now, and its layers are named later");
        assert!(p.engine.move_sheet(red, Some(blue)));
        assert_eq!(look(&mut p), ["rgb(0, 0, 255)", "2px", "1px"]);
        assert!(p.engine.move_sheet(red, Some(blue)) && p.engine.move_sheet(blue, None), "there already");
        p.engine.remove_sheet(blue);
        assert!(!p.engine.move_sheet(blue, None));
        assert_eq!(look(&mut p), ["rgb(255, 0, 0)", "1px", "auto"]);
    }

    #[test]
    fn an_animation_alone_is_cancelled_when_its_element_stops_being_rendered() {
        let mut p = Page::new();
        p.sheet("@keyframes k { to { opacity: 0 } } div { animation: k 10s linear } div.gone { display: none }");
        let ids = p.tree(&[("body", None, &[]), ("div", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.engine.take_events();
        assert_eq!(tick(&mut p, 2000.0), vec![]);
        p.set_attr(ids[1], "class", Some("gone"));
        assert_eq!(tick(&mut p, 2000.0), vec![(AnimationCancel, "k".into(), 2.0)]);
        assert!(!p.engine.needs_tick());
        p.set_attr(ids[1], "class", None);
        assert_eq!(tick(&mut p, 3000.0), vec![(AnimationStart, "k".into(), 0.0)]);
    }

    #[test]
    fn animation_ticks_start_no_transitions() {
        let mut p = Page::new();
        p.sheet("@keyframes fade { from { opacity: 0; color: rgb(0, 0, 0) } to { opacity: 1; color: rgb(0, 0, 200) } } div { animation: fade 10s linear; transition: all 1s linear } p { transition: color 1s linear }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        p.engine.take_events();
        for frame in 1..=120 {
            let ms = f64::from(frame) * 16.0;
            p.engine.set_time(ms);
            let opacity: f64 = p.value(ids[0], "opacity").parse().unwrap();
            assert!((opacity - ms / 10000.0).abs() < 1e-4, "frame {frame}: opacity {opacity}");
            let blue = (ms / 10000.0 * 200.0).round();
            assert_eq!(p.value(ids[1], "color"), format!("rgb(0, 0, {blue})"), "frame {frame}");
            let events: Vec<_> = p.engine.take_events().into_iter().map(|e| e.kind).collect();
            assert!(events.is_empty(), "frame {frame}: {events:?}");
        }
    }

    #[test]
    fn forcing_a_full_restyle_is_not_a_style_change() {
        for forced in [false, true] {
            let mut p = Page::new();
            p.sheet("@keyframes fade { from { color: rgb(0, 0, 0) } to { color: rgb(0, 0, 200) } } div { animation: fade 10s linear } p { transition: color 1s linear }");
            let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
            p.engine.set_time(0.0);
            p.engine.restyle(&p.dom);
            p.engine.take_events();
            for frame in 1..=20 {
                let ms = f64::from(frame) * 100.0;
                p.engine.set_time(ms);
                if forced {
                    p.engine.set_shortcuts(frame % 2 == 0);
                }
                let blue = (ms / 10000.0 * 200.0).round();
                assert_eq!(p.value(ids[1], "color"), format!("rgb(0, 0, {blue})"), "forced {forced}, frame {frame}");
                if forced {
                    p.engine.set_shortcuts(true);
                    assert_eq!(p.value(ids[1], "color"), format!("rgb(0, 0, {blue})"), "forced again, frame {frame}");
                }
                assert!(p.engine.take_events().is_empty(), "forced {forced}, frame {frame}");
            }
        }
    }

    #[test]
    fn css_transitions_report_run_start_end_and_cancel() {
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s 2s } div.on { opacity: 1 } div.stop { opacity: 1; transition: none }");
        p.set_attr(div, "class", Some("on"));
        assert_eq!(tick(&mut p, 0.0), vec![(TransitionRun, "opacity".into(), 0.0)]);
        assert_eq!(tick(&mut p, 3000.0), vec![(TransitionStart, "opacity".into(), 0.0)]);
        assert_eq!(tick(&mut p, 12000.0), vec![(TransitionEnd, "opacity".into(), 10.0)]);
        let (mut p, div) = page("div { opacity: 0; transition: opacity 10s } div.on { opacity: 1 } div.stop { opacity: 1; transition: none }");
        p.set_attr(div, "class", Some("on"));
        assert_eq!(tick(&mut p, 0.0), vec![(TransitionRun, "opacity".into(), 0.0), (TransitionStart, "opacity".into(), 0.0)]);
        p.set_attr(div, "class", Some("stop"));
        assert_eq!(tick(&mut p, 4000.0), vec![(TransitionCancel, "opacity".into(), 4.0)]);
        assert!(p.engine.take_events().is_empty());
    }
}

mod animation_shorthand_round_trip {
    use super::*;

    #[test]
    fn names_spelled_like_keywords_survive_the_computed_animation_shorthand() {
        for (input, name) in [
            ("ease ease", "ease"),
            ("ease linear", "linear"),
            ("none forwards", "forwards"),
            ("normal normal", "normal"),
            ("running running", "running"),
            ("infinite infinite", "infinite"),
        ] {
            let mut p = Page::new();
            p.sheet("");
            let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
            p.engine.set_inline_style(ids[0], Some(&format!("animation: {input}"))).unwrap();
            assert_eq!(p.value(ids[0], "animation-name"), name, "{input}");
            let text = p.value(ids[0], "animation");
            p.engine.set_inline_style(ids[1], Some(&format!("animation: {text}"))).unwrap();
            assert_eq!(p.value(ids[1], "animation-name"), name, "{input} -> {text}");
        }
    }
}

mod has_invalidation {
    use super::*;

    #[test]
    fn sheet_text_diff_reparses_rules_after_a_changed_namespace() {
        let mut fresh = Page::new();
        fresh.sheet("@namespace x url(http://example.com/other); x|div { color: rgb(255, 0, 0) }");
        let fresh_ids = fresh.tree(&[("div", None, &[])]);
        assert_eq!(fresh.value(fresh_ids[0], "color"), "rgb(0, 0, 0)");
        let mut p = Page::new();
        let sheet = p.sheet("@namespace x url(http://www.w3.org/1999/xhtml); x|div { color: rgb(255, 0, 0) }");
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
        assert!(p.engine.set_sheet_text(sheet, "@namespace x url(http://example.com/other); x|div { color: rgb(255, 0, 0) }"));
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 0)");
        assert!(p.engine.set_sheet_text(sheet, "@namespace x url(http://example.com/other); x|div { color: rgb(255, 0, 0) } div { color: rgb(0, 0, 255) }"));
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 255)");
    }

    #[test]
    fn anchors_confirmed_by_a_new_rule_are_remembered() {
        let mut p = Page::new();
        p.sheet("div { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[("div", None, &[("class", "d")]), ("section", Some(0), &[]), ("span", Some(1), &[])]);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 255)");
        p.sheet(".d:has(.b) { color: rgb(255, 0, 0) } .d:has(.b) > section { color: rgb(0, 128, 0) }");
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 255)");
        p.set_attr(ids[2], "class", Some("b"));
        assert_eq!(p.value(ids[0], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        p.set_attr(ids[2], "class", None);
        assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
    }
}

mod style_sharing {
    use super::*;

    #[test]
    fn siblings_differing_only_in_attribute_values_do_not_share() {
        let mut p = Page::new();
        p.sheet("[data-k=\"1\"] { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }");
        let span = |k: &'static str| -> Spec<'static> {
            match k {
                "1" => ("span", Some(0), &[("class", "a"), ("data-k", "1")]),
                _ => ("span", Some(0), &[("class", "a"), ("data-k", "2")]),
            }
        };
        let ids = p.tree(&[("div", None, &[]), span("2"), span("2"), span("1"), span("2")]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[3], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[4], "color"), "rgb(0, 0, 255)");
    }

    #[test]
    fn cousins_under_parents_with_different_attribute_values_do_not_share() {
        let mut p = Page::new();
        p.sheet("p[data-k=\"1\"] span { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[("data-k", "2")]),
            ("p", Some(0), &[("data-k", "2")]),
            ("p", Some(0), &[("data-k", "1")]),
            ("span", Some(1), &[]),
            ("span", Some(2), &[]),
            ("span", Some(3), &[]),
        ]);
        assert_eq!(p.value(ids[4], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[5], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[6], "color"), "rgb(255, 0, 0)");
    }

    fn after_marker(sheet: &str) {
        let mut p = Page::new();
        p.sheet(sheet);
        let ids = p.tree(&[("div", None, &[]), ("span", Some(0), &[]), ("span", Some(0), &[]), ("i", Some(0), &[("class", "a")]), ("span", Some(0), &[])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)", "{sheet}");
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)", "{sheet}");
        assert_eq!(p.value(ids[4], "color"), "rgb(255, 0, 0)", "{sheet}");
    }

    #[test]
    fn siblings_after_a_marker_do_not_share() {
        after_marker(".a + span { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }");
        after_marker(".a ~ span { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }");
        after_marker(".a { + span { color: rgb(255, 0, 0) } } span { color: rgb(0, 0, 255) }");
        after_marker(".a { ~ span { color: rgb(255, 0, 0) } } span { color: rgb(0, 0, 255) }");
    }

    #[test]
    fn cousins_under_a_parent_after_a_marker_do_not_share() {
        for sheet in [
            ".a + p > span { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }",
            ".a { + p > span { color: rgb(255, 0, 0) } } span { color: rgb(0, 0, 255) }",
            ".a { ~ p span { color: rgb(255, 0, 0) } } span { color: rgb(0, 0, 255) }",
        ] {
            let mut p = Page::new();
            p.sheet(sheet);
            let ids = p.tree(&[
                ("div", None, &[]),
                ("p", Some(0), &[]),
                ("p", Some(0), &[]),
                ("i", Some(0), &[("class", "a")]),
                ("p", Some(0), &[]),
                ("span", Some(1), &[]),
                ("span", Some(2), &[]),
                ("span", Some(4), &[]),
            ]);
            assert_eq!(p.value(ids[5], "color"), "rgb(0, 0, 255)", "{sheet}");
            assert_eq!(p.value(ids[6], "color"), "rgb(0, 0, 255)", "{sheet}");
            assert_eq!(p.value(ids[7], "color"), "rgb(255, 0, 0)", "{sheet}");
        }
    }

    #[test]
    fn cousins_share_only_when_their_ancestors_match() {
        let mut p = Page::new();
        p.sheet(".on span { color: rgb(255, 0, 0) } span { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[]),
            ("p", Some(0), &[]),
            ("p", Some(0), &[("class", "on")]),
            ("span", Some(1), &[]),
            ("span", Some(2), &[]),
            ("span", Some(3), &[]),
        ]);
        assert_eq!(p.value(ids[4], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[5], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[6], "color"), "rgb(255, 0, 0)");
    }
}

mod substitution_cache {
    use super::*;
    use crate::cascade::SubstitutionStats;

    fn restyled(p: &mut Page) -> SubstitutionStats {
        p.engine.restyle(&p.dom);
        p.engine.substitution_stats()
    }

    #[test]
    fn entries_are_checked_against_the_custom_values() {
        let mut p = Page::new();
        p.sheet(".p1 { --a: 1px } .p2 { --a: 2px } .p3 { --a: 1px; color: red } .t { margin-left: var(--a) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[("class", "p1")]),
            ("p", Some(0), &[("class", "p2")]),
            ("p", Some(0), &[("class", "p3")]),
            ("i", Some(1), &[("class", "t")]),
            ("i", Some(2), &[("class", "t")]),
            ("i", Some(3), &[("class", "t")]),
        ]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[4], "margin-left"), "1px");
        assert_eq!(p.value(ids[5], "margin-left"), "2px");
        assert_eq!(p.value(ids[6], "margin-left"), "1px");
        assert!(stats.stored >= 2 && stats.rejected >= 1 && stats.hits >= 1, "{stats:?}");
    }

    #[test]
    fn a_value_from_an_attribute_is_not_served_from_an_untainted_entry() {
        let mut p = Page::new();
        p.sheet(".p1 { --u: attr(data-u) } .p2 { --u: \"x.png\" } .t { background-image: image-set(var(--u) 1x) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[("class", "p2")]),
            ("p", Some(0), &[("class", "p1"), ("data-u", "x.png")]),
            ("i", Some(1), &[("class", "t")]),
            ("i", Some(2), &[("class", "t")]),
        ]);
        let stats = restyled(&mut p);
        assert_ne!(p.value(ids[3], "background-image"), "none");
        assert_eq!(p.value(ids[4], "background-image"), "none");
        assert!(stats.stored >= 1 && stats.rejected >= 1, "{stats:?}");
    }

    #[test]
    fn registered_values_are_compared_after_they_are_computed() {
        let mut p = Page::new();
        p.sheet(
            "@property --len { syntax: \"<length>\"; inherits: true; initial-value: 0px } \
             @property --own { syntax: \"<length>\"; inherits: false; initial-value: 5px } \
             .p1 { font-size: 10px; --len: 2em; --own: 3px } .p2 { font-size: 20px; --len: 2em; --own: 3px } \
             .t { margin-left: var(--len); margin-right: var(--own) } .t.mine { --own: 3px }",
        );
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[("class", "p1")]),
            ("p", Some(0), &[("class", "p2")]),
            ("i", Some(1), &[("class", "t mine")]),
            ("i", Some(2), &[("class", "t")]),
        ]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[3], "margin-left"), "20px");
        assert_eq!(p.value(ids[4], "margin-left"), "40px");
        assert_eq!(p.value(ids[3], "margin-right"), "3px");
        assert_eq!(p.value(ids[4], "margin-right"), "5px");
        assert!(stats.rejected >= 2, "{stats:?}");
    }

    #[test]
    fn element_dependent_functions_are_never_cached() {
        for (rule, attrs, want) in [
            (".t { margin-left: attr(data-m px) }", [("data-m", "3"), ("data-m", "4")], ["3px", "4px"]),
            (".p1 { --a: 1px } .p2 { --a: 2px } .t { margin-left: inherit(--a) }", [("data-m", ""), ("data-m", "")], ["1px", "2px"]),
            (
                ".p1 { font-size: 10px } .p2 { font-size: 20px } .t { container-name: ident(\"n\" calc(1em / 1px)) }",
                [("data-m", ""), ("data-m", "")],
                ["n10", "n20"],
            ),
        ] {
            let mut p = Page::new();
            p.sheet(rule);
            let ids = p.tree(&[
                ("div", None, &[]),
                ("p", Some(0), &[("class", "p1")]),
                ("p", Some(0), &[("class", "p2")]),
                ("i", Some(1), &[("class", "t"), attrs[0]]),
                ("i", Some(2), &[("class", "t"), attrs[1]]),
            ]);
            let stats = restyled(&mut p);
            let property = if rule.contains("container-name") { "container-name" } else { "margin-left" };
            assert_eq!(p.value(ids[3], property), want[0], "{rule}");
            assert_eq!(p.value(ids[4], property), want[1], "{rule}");
            assert!(stats.uncacheable >= 2 && stats.stored == 0, "{rule}: {stats:?}");
        }
    }

    #[test]
    fn sibling_index_in_ident_is_never_cached() {
        let mut p = Page::new();
        p.sheet(".t { container-name: ident(\"s\" sibling-index()) }");
        let ids = p.tree(&[("div", None, &[]), ("i", Some(0), &[("class", "t")]), ("i", Some(0), &[("class", "t")])]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[1], "container-name"), "s1");
        assert_eq!(p.value(ids[2], "container-name"), "s2");
        assert_eq!(stats.stored, 0, "{stats:?}");
    }

    #[test]
    fn a_fallback_taken_on_one_element_is_not_served_to_another() {
        let mut p = Page::new();
        p.sheet(".p1 { --a: 1px } .t { margin-left: var(--a, attr(data-m px)) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("p", Some(0), &[("class", "p1")]),
            ("p", Some(0), &[]),
            ("i", Some(1), &[("class", "t"), ("data-m", "7")]),
            ("i", Some(2), &[("class", "t"), ("data-m", "8")]),
        ]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[3], "margin-left"), "1px");
        assert_eq!(p.value(ids[4], "margin-left"), "8px");
        assert!(stats.stored >= 1 && stats.rejected >= 1, "{stats:?}");
    }

    #[test]
    fn an_entry_needs_the_budget_it_cost() {
        let big = "x".repeat(crate::limits::VAR_VALUE);
        let burn: String = (1..=8).map(|i| format!("--c{i}: var(--big);")).collect();
        let mut p = Page::new();
        p.sheet(&format!(":root {{ --big: {big}; --a: 10px }} .burn {{ {burn} }} .t {{ margin-left: var(--a) }}"));
        let ids = p.tree(&[("div", None, &[]), ("i", Some(0), &[("class", "t")]), ("i", Some(0), &[("class", "t burn")])]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[1], "margin-left"), "10px");
        assert_eq!(p.value(ids[2], "margin-left"), "0px");
        assert!(stats.stored >= 1 && stats.rejected >= 1, "{stats:?}");
    }

    #[test]
    fn inline_styles_with_the_same_text_share_entries() {
        let mut p = Page::new();
        p.sheet(":root { --a: 1px }");
        let ids = p.tree(&[("div", None, &[]), ("i", Some(0), &[]), ("i", Some(0), &[]), ("i", Some(0), &[])]);
        for id in &ids[1..3] {
            p.engine.set_inline_style(*id, Some("margin-left: var(--a)")).unwrap();
        }
        p.engine.set_inline_style(ids[3], Some("margin-left: calc(var(--a) * 2)")).unwrap();
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[1], "margin-left"), "1px");
        assert_eq!(p.value(ids[2], "margin-left"), "1px");
        assert_eq!(p.value(ids[3], "margin-left"), "2px");
        assert!(stats.stored == 2 && stats.hits == 1, "{stats:?}");
    }

    #[test]
    fn values_with_many_references_are_not_cached() {
        let refs: Vec<String> = (0..=crate::limits::SUBSTITUTION_LOOKUPS).map(|i| format!("var(--v{i}, )")).collect();
        let mut p = Page::new();
        p.sheet(&format!(":root {{ --v0: 1px }} .t {{ margin-left: {} }}", refs.join("")));
        let ids = p.tree(&[("div", None, &[]), ("i", Some(0), &[("class", "t")]), ("b", Some(0), &[("class", "t")])]);
        let stats = restyled(&mut p);
        assert_eq!(p.value(ids[1], "margin-left"), "1px");
        assert_eq!(p.value(ids[2], "margin-left"), "1px");
        assert!(stats.stored == 0 && stats.uncacheable >= 1, "{stats:?}");
    }
}

mod pseudo_element_animations {
    use super::*;
    use crate::{EventKind, Pseudo};

    fn page(css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(spec);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids)
    }

    fn one(css: &str) -> (Page, NodeId) {
        let (p, ids) = page(css, &[("body", None, &[]), ("div", Some(0), &[])]);
        (p, ids[1])
    }

    fn pseudo_value(p: &mut Page, node: NodeId, pseudo: Pseudo, property: &str) -> String {
        p.engine.restyle(&p.dom);
        p.engine.pseudo_computed_value(&p.dom, node, pseudo, property).unwrap_or_else(|| panic!("no {property} on {pseudo:?}"))
    }

    fn at(p: &mut Page, node: NodeId, pseudo: Pseudo, ms: f64, property: &str) -> String {
        p.engine.set_time(ms);
        pseudo_value(p, node, pseudo, property)
    }

    fn events(p: &mut Page) -> Vec<(Option<Pseudo>, EventKind, String, f64)> {
        p.engine.take_events().into_iter().map(|e| (e.pseudo, e.kind, e.name.to_string(), e.elapsed)).collect()
    }

    const FADE: &str = "@keyframes fade { from { opacity: 0 } to { opacity: 1 } } ";

    #[test]
    fn a_css_animation_on_before_runs_on_the_clock_and_reports_the_pseudo_element() {
        let (mut p, div) = one(&format!("{FADE} div {{ opacity: 0.5 }} div::before {{ content: ''; animation: fade 10s linear }}"));
        assert_eq!(events(&mut p), vec![(Some(Pseudo::Before), EventKind::AnimationStart, "fade".to_owned(), 0.0)]);
        assert_eq!(at(&mut p, div, Pseudo::Before, 0.0, "opacity"), "0");
        assert_eq!(at(&mut p, div, Pseudo::Before, 2500.0, "opacity"), "0.25");
        assert_eq!(p.engine.pseudo_style(div, Pseudo::Before).and_then(|s| s.value("opacity")).as_deref(), Some("0.25"));
        assert_eq!(p.value(div, "opacity"), "0.5", "the element itself does not animate");
        assert!(p.engine.needs_tick());
        assert_eq!(at(&mut p, div, Pseudo::Before, 7500.0, "opacity"), "0.75");
        assert!(events(&mut p).is_empty());
        assert_eq!(at(&mut p, div, Pseudo::Before, 10000.0, "opacity"), "1");
        assert_eq!(events(&mut p), vec![(Some(Pseudo::Before), EventKind::AnimationEnd, "fade".to_owned(), 10.0)]);
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn before_and_after_animate_apart_from_their_element() {
        let (mut p, div) = one(&format!(
            "{FADE} @keyframes grow {{ from {{ width: 0px }} to {{ width: 100px }} }} div {{ animation: grow 10s linear }} div::before {{ content: ''; animation: fade 10s linear }} div::after {{ content: ''; animation: grow 20s linear }}"
        ));
        p.engine.set_time(5000.0);
        assert_eq!(p.value(div, "width"), "50px");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::Before, "opacity"), "0.5");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::Before, "width"), "auto");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "width"), "25px");
        let started: Vec<_> = events(&mut p).into_iter().map(|e| e.0).collect();
        assert_eq!(started, vec![None, Some(Pseudo::Before), Some(Pseudo::After)]);
    }

    #[test]
    fn keyframes_on_a_pseudo_element_inherit_from_its_element() {
        let css = "body { font-size: 30px } div { font-size: 5px } div::after { content: ''; width: 1em } \
            @keyframes em { from, to { font-size: 1em } } @keyframes pct { from, to { font-size: 100% } } @keyframes inh { from, to { font-size: inherit } } \
            .em::after { animation: em 1s infinite } .pct::after { animation: pct 1s infinite } .inh::after { animation: inh 1s infinite }";
        for class in ["em", "pct", "inh"] {
            let (mut p, ids) = page(css, &[("body", None, &[]), ("div", Some(0), &[("class", class)])]);
            assert_eq!(at(&mut p, ids[1], Pseudo::After, 500.0, "font-size"), "5px", "{class}");
            assert_eq!(pseudo_value(&mut p, ids[1], Pseudo::After, "width"), "5px", "{class}");
        }
    }

    #[test]
    fn a_transition_on_after_starts_on_a_change_and_reports_run_start_end() {
        let (mut p, div) = one("div::after { content: ''; padding-left: 1px; transition: padding-left 10s linear } div.active::after { padding-left: 11px }");
        events(&mut p);
        p.set_attr(div, "class", Some("active"));
        assert_eq!(at(&mut p, div, Pseudo::After, 0.0, "padding-left"), "1px");
        assert_eq!(
            events(&mut p),
            vec![
                (Some(Pseudo::After), EventKind::TransitionRun, "padding-left".to_owned(), 0.0),
                (Some(Pseudo::After), EventKind::TransitionStart, "padding-left".to_owned(), 0.0)
            ]
        );
        assert_eq!(at(&mut p, div, Pseudo::After, 5000.0, "padding-left"), "6px");
        assert_eq!(p.value(div, "padding-left"), "0px");
        assert_eq!(at(&mut p, div, Pseudo::After, 10000.0, "padding-left"), "11px");
        assert_eq!(events(&mut p), vec![(Some(Pseudo::After), EventKind::TransitionEnd, "padding-left".to_owned(), 10.0)]);
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn a_transition_runs_on_a_pseudo_element_whose_ancestor_changes_display() {
        let (mut p, ids) = page(
            "#inner::before { content: 'x'; height: 100px; transition: height steps(2, start) 1s } .flex #inner::before { height: 300px } .flex { display: flex }",
            &[("body", None, &[]), ("div", Some(0), &[]), ("div", Some(1), &[("id", "inner")])],
        );
        assert_eq!(pseudo_value(&mut p, ids[2], Pseudo::Before, "height"), "100px");
        p.set_attr(ids[1], "class", Some("flex"));
        assert_eq!(pseudo_value(&mut p, ids[2], Pseudo::Before, "height"), "200px");
    }

    #[test]
    fn a_pseudo_element_goes_to_what_it_inherits_with_a_transition_of_its_own() {
        let (mut p, div) = one(
            "div { color: rgb(0, 0, 0); transition: color 10s linear } div.on { color: rgb(0, 0, 200) } div::before { content: ''; transition: color 20s linear }",
        );
        events(&mut p);
        p.set_attr(div, "class", Some("on"));
        assert_eq!(at(&mut p, div, Pseudo::Before, 0.0, "color"), "rgb(0, 0, 0)");
        assert_eq!(at(&mut p, div, Pseudo::Before, 5000.0, "color"), "rgb(0, 0, 50)");
        assert_eq!(p.value(div, "color"), "rgb(0, 0, 100)");
        assert_eq!(at(&mut p, div, Pseudo::Before, 15000.0, "color"), "rgb(0, 0, 150)");
        let told: Vec<_> = events(&mut p).into_iter().map(|e| (e.0, e.1, e.3)).collect();
        let before = Some(Pseudo::Before);
        assert_eq!(
            told,
            [
                (None, EventKind::TransitionRun, 0.0),
                (None, EventKind::TransitionStart, 0.0),
                (before, EventKind::TransitionRun, 0.0),
                (before, EventKind::TransitionStart, 0.0),
                (None, EventKind::TransitionEnd, 10.0)
            ]
        );
    }

    #[test]
    fn clearing_content_cancels_transitions_on_before_and_after() {
        for pseudo in [Pseudo::Before, Pseudo::After] {
            let name = pseudo.selector();
            let (mut p, div) = one(&format!(
                ".init{name} {{ content: ''; width: 0px; transition: width 100s }} .change{name} {{ width: 100px }} .cancel{name} {{ content: none }}"
            ));
            p.set_attr(div, "class", Some("init"));
            p.engine.restyle(&p.dom);
            events(&mut p);
            p.set_attr(div, "class", Some("init change"));
            p.engine.set_time(1000.0);
            p.engine.restyle(&p.dom);
            assert_eq!(
                events(&mut p).into_iter().map(|e| (e.0, e.1)).collect::<Vec<_>>(),
                vec![(Some(pseudo), EventKind::TransitionRun), (Some(pseudo), EventKind::TransitionStart)]
            );
            p.set_attr(div, "class", Some("init change cancel"));
            p.engine.set_time(2000.0);
            p.engine.restyle(&p.dom);
            let cancels: Vec<_> = events(&mut p).into_iter().map(|e| (e.0, e.1, e.3)).collect();
            assert_eq!(cancels, vec![(Some(pseudo), EventKind::TransitionCancel, 1.0)], "{name}");
            assert!(!p.engine.needs_tick());
            p.set_attr(div, "class", Some("init change"));
            p.engine.set_time(3000.0);
            p.engine.restyle(&p.dom);
            assert!(events(&mut p).is_empty(), "a pseudo-element that comes back starts no transition ({name})");
        }
    }

    #[test]
    fn removing_or_hiding_the_element_cancels_its_pseudo_element_animations() {
        let css =
            format!("{FADE} div::before {{ content: ''; animation: fade 10s linear }} div.gone {{ display: none }} div.empty::before {{ content: none }}");
        let (mut p, div) = one(&css);
        events(&mut p);
        p.engine.set_time(1000.0);
        p.engine.restyle(&p.dom);
        p.detach(div);
        p.engine.restyle(&p.dom);
        assert_eq!(events(&mut p), vec![(Some(Pseudo::Before), EventKind::AnimationCancel, "fade".to_owned(), 1.0)]);
        assert!(!p.engine.needs_tick());
        for class in ["gone", "empty"] {
            let (mut p, div) = one(&css);
            events(&mut p);
            p.engine.set_time(2000.0);
            p.engine.restyle(&p.dom);
            p.set_attr(div, "class", Some(class));
            p.engine.restyle(&p.dom);
            assert_eq!(events(&mut p), vec![(Some(Pseudo::Before), EventKind::AnimationCancel, "fade".to_owned(), 2.0)], "{class}");
            assert!(!p.engine.needs_tick(), "{class}");
        }
    }

    #[test]
    fn an_animation_to_display_none_on_a_pseudo_element_stays_after_it_ends() {
        let (mut p, div) = one("@keyframes hide { from { margin-left: 100px; display: block } to { margin-left: 200px; display: none } } \
             div::after { content: ''; margin-left: 50px } div.animated::after { animation: hide 1s forwards }");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "margin-left"), "50px");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "display"), "inline");
        p.set_attr(div, "class", Some("animated"));
        events(&mut p);
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "margin-left"), "100px");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "display"), "block");
        assert_eq!(at(&mut p, div, Pseudo::After, 1000.0, "margin-left"), "200px");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "display"), "none");
        assert_eq!(at(&mut p, div, Pseudo::After, 5000.0, "margin-left"), "200px");
        let kinds: Vec<_> = events(&mut p).into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, vec![EventKind::AnimationStart, EventKind::AnimationEnd]);
    }

    #[test]
    fn ticks_reuse_pseudo_styles_that_did_not_change() {
        let (mut p, div) = one(&format!(
            "{FADE} div {{ animation: fade 10s linear }} div::before {{ content: ''; color: green }} div::after {{ content: ''; animation: fade 20s linear }}"
        ));
        p.engine.set_time(1000.0);
        p.engine.restyle(&p.dom);
        let before = p.engine.pseudo_style(div, Pseudo::Before).unwrap();
        p.engine.set_time(2000.0);
        p.engine.restyle(&p.dom);
        assert!(std::sync::Arc::ptr_eq(&before, &p.engine.pseudo_style(div, Pseudo::Before).unwrap()));
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "opacity"), "0.1");
        p.engine.set_shortcuts(false);
        assert_eq!(pseudo_value(&mut p, div, Pseudo::After, "opacity"), "0.1");
        assert_eq!(pseudo_value(&mut p, div, Pseudo::Before, "color"), "rgb(0, 128, 0)");
    }
}

mod dir_pseudo {
    use super::*;

    const SHEET: &str = "i { color: rgb(255, 0, 0) } i:dir(ltr) { color: rgb(0, 128, 0) } i:dir(rtl) { color: rgb(0, 0, 255) }";
    const LTR: &str = "rgb(0, 128, 0)";
    const RTL: &str = "rgb(0, 0, 255)";

    #[test]
    fn dir_follows_the_html_directionality() {
        let mut p = Page::new();
        p.sheet(SHEET);
        let ids = p.tree(&[
            ("html", None, &[]),
            ("i", Some(0), &[]),
            ("div", Some(0), &[("dir", "RTL")]),
            ("i", Some(2), &[]),
            ("i", Some(2), &[("dir", "sideways")]),
            ("i", Some(2), &[("dir", "ltr")]),
            ("input", Some(2), &[("type", "TEL")]),
            ("i", Some(6), &[]),
        ]);
        let svg = p.element_ns("http://www.w3.org/2000/svg", "i");
        p.set_attr(svg, "dir", Some("ltr"));
        p.append(ids[2], svg);
        for (node, color) in [(ids[1], LTR), (ids[3], RTL), (ids[4], RTL), (ids[5], LTR), (ids[7], LTR), (svg, RTL)] {
            assert_eq!(p.value(node, "color"), color);
        }
    }

    #[test]
    fn dir_auto_and_bdi_take_the_first_strong_character_from_the_host() {
        let mut p = Page::new();
        p.sheet(SHEET);
        let ids = p.tree(&[
            ("div", None, &[("dir", "rtl")]),
            ("i", Some(0), &[("dir", "auto")]),
            ("bdi", Some(0), &[]),
            ("i", Some(2), &[]),
            ("i", Some(0), &[("dir", "auto")]),
        ]);
        let text = p.text("123 abc");
        p.append(ids[1], text);
        let hebrew = p.text("\u{5e9}\u{5dc}\u{5d5}\u{5dd}");
        p.append(ids[2], hebrew);
        assert_eq!(p.value(ids[1], "color"), LTR, "the first strong character is Latin");
        assert_eq!(p.value(ids[3], "color"), RTL, "<bdi> is dir=auto, and its text is Hebrew");
        assert_eq!(p.value(ids[4], "color"), LTR, "no strong character: ltr, not the parent's rtl");
    }

    #[test]
    fn a_changed_dir_or_auto_direction_restyles_the_subtree() {
        let mut p = Page::new();
        p.sheet(SHEET);
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[("dir", "auto")]), ("i", Some(1), &[])]);
        let text = p.text("abc");
        p.append(ids[1], text);
        assert_eq!(p.value(ids[2], "color"), LTR);
        p.set_attr(ids[0], "dir", Some("rtl"));
        assert_eq!(p.value(ids[2], "color"), LTR, "dir=auto on the paragraph keeps its own direction");
        p.dom.node_mut(text).text = "\u{627}\u{628}".into();
        p.engine.direction_changed(ids[1]).unwrap();
        assert_eq!(p.value(ids[2], "color"), RTL);
        p.set_attr(ids[1], "dir", None);
        assert_eq!(p.value(ids[2], "color"), RTL, "inherited from the div");
        p.set_attr(ids[0], "dir", None);
        assert_eq!(p.value(ids[2], "color"), LTR);
    }

    #[test]
    fn an_input_becoming_type_tel_turns_ltr() {
        let mut p = Page::new();
        p.sheet("input { color: rgb(255, 0, 0) } input:dir(ltr) { color: rgb(0, 128, 0) } input:dir(rtl) { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[("div", None, &[("dir", "rtl")]), ("input", Some(0), &[("type", "text")])]);
        assert_eq!(p.value(ids[1], "color"), RTL);
        p.set_attr(ids[1], "type", Some("tel"));
        assert_eq!(p.value(ids[1], "color"), LTR);
    }
}

mod lang_memo {
    use super::*;

    #[test]
    fn lang_follows_a_changed_ancestor_between_passes() {
        let mut p = Page::new();
        p.sheet("span:lang(en) { color: rgb(0, 128, 0) } span:lang(fr-CA) { color: rgb(0, 0, 255) } span { color: rgb(255, 0, 0) }");
        let ids = p.tree(&[("div", None, &[("lang", "en-GB")]), ("p", Some(0), &[]), ("span", Some(1), &[]), ("span", Some(0), &[("lang", "fr-ca")])]);
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 0, 255)");
        p.set_attr(ids[0], "lang", Some("fr-CA"));
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
        p.set_attr(ids[1], "lang", Some("de"));
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        p.set_attr(ids[1], "lang", None);
        assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 255)");
    }

    #[test]
    fn what_has_no_language_has_that_of_the_page() {
        let mut p = Page::new();
        p.sheet("p { color: rgb(255, 0, 0) } p:lang(ja) { color: rgb(0, 128, 0) }");
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("p", Some(0), &[("lang", "")])]);
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        p.dom.language = Some("ja-JP".into());
        p.engine.default_language_changed();
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
    }

    #[test]
    fn extended_ranges_skip_subtags_but_not_singletons() {
        let mut p = Page::new();
        p.sheet("i { color: rgb(255, 0, 0) } i:lang(\"de-DE\") { color: rgb(0, 128, 0) } i:lang(\"*-CH\") { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("i", Some(0), &[("lang", "de-Latn-DE")]),
            ("i", Some(0), &[("lang", "de-x-DE")]),
            ("i", Some(0), &[("lang", "fr-CH")]),
            ("i", Some(0), &[("lang", "")]),
        ]);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[3], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[4], "color"), "rgb(255, 0, 0)");
    }
}

mod bucket_keys {
    use super::*;

    #[test]
    fn root_state_namespace_and_branch_keys_select_the_right_elements() {
        let mut p = Page::new();
        p.sheet(
            "@namespace s url(http://www.w3.org/2000/svg); \
             :root { --r: 1px } :root:not(.x) { margin-left: var(--r) } \
             :focus { margin-top: 2px } :hover:focus { margin-bottom: 3px } \
             s|* { margin-right: 4px } \
             :is(.a, b, [data-k]) { padding-left: 5px } :where(:is(.c, :root)) { padding-top: 6px } \
             :is(.a, :hover) { padding-right: 7px }",
        );
        let ids =
            p.tree(&[("html", None, &[]), ("i", Some(0), &[("class", "a")]), ("b", Some(0), &[]), ("i", Some(0), &[("data-k", "")]), ("i", Some(0), &[])]);
        let svg = p.element_ns(SVG, "svg");
        p.append(ids[0], svg);
        assert_eq!(p.value(ids[0], "margin-left"), "1px");
        assert_eq!(p.value(ids[1], "margin-left"), "0px");
        assert_eq!(p.value(ids[0], "padding-top"), "6px");
        for &i in &ids[1..4] {
            assert_eq!(p.value(i, "padding-left"), "5px");
        }
        assert_eq!(p.value(ids[4], "padding-left"), "0px");
        assert_eq!(p.value(svg, "margin-right"), "4px");
        assert_eq!(p.value(ids[4], "margin-right"), "0px");
        assert_eq!(p.value(ids[1], "padding-right"), "7px");
        assert_eq!(p.value(ids[4], "padding-right"), "0px");
        assert_eq!(p.value(ids[4], "margin-top"), "0px");
        p.engine.set_state(ids[4], State::FOCUS, true).unwrap();
        assert_eq!(p.value(ids[4], "margin-top"), "2px");
        assert_eq!(p.value(ids[4], "margin-bottom"), "0px");
        p.engine.set_state(ids[4], State::HOVER, true).unwrap();
        assert_eq!(p.value(ids[4], "margin-bottom"), "3px");
        assert_eq!(p.value(ids[4], "padding-right"), "7px");
        p.engine.set_state(ids[4], State::FOCUS, false).unwrap();
        assert_eq!(p.value(ids[4], "margin-top"), "0px");
        assert_eq!(p.value(ids[4], "margin-bottom"), "0px");
    }

    #[test]
    fn tag_ancestors_filter_without_breaking_case_sensitive_names() {
        let mut p = Page::new();
        p.sheet("details > i { margin-left: 1px } foreignObject i { margin-top: 2px } section i { margin-right: 3px }");
        let ids = p.tree(&[
            ("div", None, &[]),
            ("details", Some(0), &[]),
            ("i", Some(1), &[]),
            ("i", Some(0), &[]),
            ("section", Some(0), &[]),
            ("SECTION", Some(0), &[]),
        ]);
        let fo = p.element_ns(SVG, "foreignObject");
        p.append(ids[0], fo);
        let inside = p.element("i");
        p.append(fo, inside);
        let deep = p.element("i");
        p.append(ids[4], deep);
        let upper = p.element("i");
        p.append(ids[5], upper);
        assert_eq!(p.value(ids[2], "margin-left"), "1px");
        assert_eq!(p.value(ids[3], "margin-left"), "0px");
        assert_eq!(p.value(inside, "margin-top"), "2px");
        assert_eq!(p.value(ids[2], "margin-top"), "0px");
        assert_eq!(p.value(deep, "margin-right"), "3px");
        assert_eq!(p.value(upper, "margin-right"), "0px");
    }
}

mod xml_documents {
    use super::*;

    const GREEN: &str = "rgb(0, 128, 0)";
    const RED: &str = "rgb(255, 0, 0)";

    fn set_xml(p: &mut Page, node: NodeId, xml: bool) {
        if xml {
            p.dom.xml.insert(node.as_u64());
        } else {
            p.dom.xml.remove(&node.as_u64());
        }
        p.engine.set_xml_document(node, xml).unwrap();
    }

    fn page(xml: bool, flag_after_attributes: bool) -> (Page, Vec<NodeId>) {
        let mut p = Page::new();
        p.sheet(
            ".t { color: rgb(255, 0, 0) } [fooBar] .a { color: rgb(0, 128, 0) } [foobar] .b { color: rgb(0, 128, 0) } \
             P.c { color: rgb(0, 128, 0) } DIV.d { color: rgb(0, 128, 0) } [type=TEXT] { color: rgb(0, 128, 0) }",
        );
        let spec: [Spec; 9] = [
            ("html", None, &[]),
            ("body", Some(0), &[]),
            ("div", Some(1), &[("fooBar", "1")]),
            ("span", Some(2), &[("class", "t a")]),
            ("span", Some(2), &[("class", "t b")]),
            ("P", Some(1), &[("class", "t c")]),
            ("div", Some(1), &[("class", "t d")]),
            ("input", Some(1), &[("class", "t"), ("type", "text")]),
            ("h1", Some(1), &[]),
        ];
        let mut ids = Vec::new();
        for (local, parent, attrs) in spec {
            let id = p.element(local);
            if xml && !flag_after_attributes {
                set_xml(&mut p, id, true);
            }
            for (k, v) in attrs {
                p.set_attr(id, k, Some(v));
            }
            if xml && flag_after_attributes {
                set_xml(&mut p, id, true);
            }
            match parent {
                Some(i) => {
                    let parent = ids[i];
                    p.append(parent, id);
                }
                None => p.set_root(Some(id)),
            }
            ids.push(id);
        }
        (p, ids)
    }

    #[test]
    fn names_are_case_sensitive_in_xml_documents() {
        for flag_after_attributes in [false, true] {
            let (mut p, ids) = page(true, flag_after_attributes);
            assert_eq!(p.value(ids[3], "color"), GREEN, "[fooBar] matches fooBar in XHTML");
            assert_eq!(p.value(ids[4], "color"), RED, "[foobar] does not match fooBar in XHTML");
            assert_eq!(p.value(ids[5], "color"), GREEN, "P matches <P> in XHTML");
            assert_eq!(p.value(ids[6], "color"), RED, "DIV does not match <div> in XHTML");
            assert_eq!(p.value(ids[7], "color"), RED, "attribute values are case-sensitive in XHTML");
            assert!(p.engine.matches(&p.dom, ids[2], "[fooBar]").unwrap());
            assert!(!p.engine.matches(&p.dom, ids[2], "[foobar]").unwrap());
            assert!(p.engine.matches(&p.dom, ids[8], ":heading(1)").unwrap(), ":heading is about the HTML namespace");
            p.assert_clean();
        }
    }

    #[test]
    fn html_documents_fold_case() {
        let (mut p, ids) = page(false, false);
        assert_eq!(p.value(ids[3], "color"), RED, "fooBar is an attribute no HTML parser makes");
        assert_eq!(p.value(ids[6], "color"), GREEN, "DIV matches <div> in HTML");
        assert_eq!(p.value(ids[5], "color"), RED, "an HTML element named P is not p");
        assert_eq!(p.value(ids[7], "color"), GREEN, "type values are case-insensitive in HTML");
        p.assert_clean();
    }

    #[test]
    fn moving_between_documents_restyles_and_audits_clean() {
        let (mut p, ids) = page(false, false);
        assert_eq!(p.value(ids[6], "color"), GREEN);
        for id in ids.clone() {
            set_xml(&mut p, id, true);
        }
        assert_eq!(p.value(ids[6], "color"), RED);
        assert_eq!(p.value(ids[7], "color"), RED);
        p.assert_clean();
        p.dom.xml.remove(&ids[6].as_u64());
        assert!(p.engine.audit(&p.dom).mismatches > 0, "a missed flag is a mismatch");
        p.engine.rebuild(&p.dom);
        assert_eq!(p.value(ids[6], "color"), GREEN);
        p.assert_clean();
    }
}

mod any_namespace_attributes {
    use super::*;

    const NS: &str = "http://css.example.net/";

    fn set_ns_attr(p: &mut Page, node: NodeId, namespace: &str, name: &str, value: &str) {
        p.dom.node_mut(node).attributes.push((namespace.into(), name.into(), value.into()));
        p.engine.attribute_changed(node, namespace, name, None, Some(value)).unwrap();
    }

    #[test]
    fn any_namespace_selector_tries_every_namespace() {
        let mut p = Page::new();
        p.sheet(
            "* { color: rgb(255, 0, 0) } [*|attribute=\"pass\"] { color: rgb(0, 128, 0) } \
             .b:not([*|attribute=\"pass\"]) { color: rgb(0, 0, 255) }",
        );
        let root = p.element_ns(NS, "tests");
        p.set_root(Some(root));
        let a = p.element_ns(NS, "testA");
        let b = p.element_ns(NS, "testB");
        p.append(root, a);
        p.append(root, b);
        set_ns_attr(&mut p, a, "", "attribute", "fail");
        set_ns_attr(&mut p, a, NS, "attribute", "pass");
        set_ns_attr(&mut p, b, NS, "attribute", "fail");
        set_ns_attr(&mut p, b, "", "attribute", "pass");
        p.set_attr(b, "class", Some("b"));
        assert_eq!(p.value(a, "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(b, "color"), "rgb(0, 128, 0)");
        assert!(p.engine.matches(&p.dom, a, "[*|attribute=pass]").unwrap());
        assert!(!p.engine.matches(&p.dom, a, "[*|attribute=nope]").unwrap());
        assert!(p.engine.matches(&p.dom, b, "[*|attribute]").unwrap());
        p.assert_clean();
    }
}

mod selector_limits {
    use super::*;

    fn color_with(rule: &str) -> String {
        let mut p = Page::new();
        p.sheet(&format!("span {{ color: rgb(255, 0, 0) }} {rule} {{ color: rgb(0, 128, 0) }}"));
        let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[("class", "span")]), ("span", Some(1), &[("class", "span")])]);
        p.value(ids[2], "color")
    }

    #[test]
    fn the_component_limit_is_per_complex_selector() {
        assert_eq!(color_with(&vec!["span"; 2049].join(", ")), "rgb(0, 128, 0)", "a long list of short selectors");
        assert_eq!(color_with(&vec![".span"; 2049].join(", ")), "rgb(0, 128, 0)");
        assert_eq!(color_with(&vec![":is(.span)"; 600].join(", ")), "rgb(0, 128, 0)");
    }

    #[test]
    fn every_simple_selector_test_is_one_step() {
        let mut p = Page::new();
        let ids = p.tree(&[("div", None, &[("class", "p")]), ("p", Some(0), &[("class", "a")]), ("i", Some(0), &[]), ("i", Some(0), &[("class", "z")])]);
        let mut steps = |node: NodeId, selector: &str| p.engine.match_steps(&p.dom, node, selector).unwrap();
        assert_eq!(steps(ids[1], ".a.a.a"), (true, 3, 0));
        assert_eq!(steps(ids[1], ".a.b.a"), (false, 2, 0), "a compound stops at the first test that fails");
        assert_eq!(steps(ids[1], ":not(.z, .y)"), (true, 3, 0), "the pseudo-class and each test inside it");
        assert_eq!(steps(ids[1], ":is(.z, .a)"), (true, 3, 0));
        assert_eq!(steps(ids[1], ":where(.a, .z)"), (true, 2, 0));
        assert_eq!(steps(ids[1], ".p .a"), (true, 3, 0), "the subject, one step up the tree, the ancestor's test");
        assert_eq!(steps(ids[1], ".q .a"), (false, 3, 0), "the root has no parent to try next");
        assert_eq!(
            steps(ids[0], ".p:has(.z)"),
            (true, 2, 8),
            "inside :has(), each argument, each candidate, each test and each step along a combinator count against the :has() budget"
        );
        assert_eq!(steps(ids[0], ":has(> .z.y)"), (false, 1, 8));
        assert_eq!(steps(ids[2], ":has(> a, > b ~ c, > d)"), (false, 1, 4), "one step per argument and per combinator in it, even with no candidates");
        let long = "x".repeat(130);
        let h2 = p.element("h2");
        p.set_attr(h2, "lang", Some("fr"));
        p.set_attr(h2, "title", Some(&long));
        p.append(ids[0], h2);
        let mut steps = |selector: &str| p.engine.match_steps(&p.dom, h2, selector).unwrap();
        assert_eq!(steps(":lang(en, fr)"), (true, 4, 0), "the test, one step up to find the language, one per range compared");
        assert_eq!(steps(":heading(1, 3, 2)"), (true, 6, 0), "the test, one per level and one per element walked for headingoffset (the h2 and the div)");
        assert_eq!(steps(&format!("[title={long}]")), (true, 3, 0), "one more step per 64 bytes of the value");
    }

    #[test]
    fn the_match_budgets_trip_at_their_limits() {
        let per_match = crate::limits::MATCH_STEPS as usize;
        let per_element = crate::limits::ELEMENT_MATCH_STEPS as usize;
        let siblings = per_match / 2;
        let mut p = Page::new();
        let mut css = String::new();
        for i in 0..=per_element / per_match {
            css.push_str(&format!(".z ~ .a.a {{ --r{i}: 1 }}\n"));
        }
        p.sheet(&css);
        let root = p.element("ul");
        p.set_root(Some(root));
        let mut items = Vec::new();
        for _ in 0..siblings {
            let li = p.element("li");
            p.append(root, li);
            items.push(li);
        }
        p.set_attr(items[0], "class", Some("z"));
        p.set_attr(items[1], "class", Some("z"));
        let subject = p.element("li");
        p.set_attr(subject, "class", Some("a"));
        p.append(root, subject);
        assert_eq!(2 + 2 * (siblings - 1), per_match);
        assert_eq!(p.engine.match_steps(&p.dom, subject, ".z ~ .a.a").unwrap(), (true, per_match as u32, 0), "exactly the per-match budget");
        assert_eq!(p.engine.match_steps(&p.dom, subject, ".z ~ .a").unwrap(), (true, per_match as u32 - 1, 0));
        let last = per_element / per_match;
        assert_eq!(p.value(subject, &format!("--r{}", last - 1)), "1", "rules up to exactly the per-element budget match");
        assert_eq!(p.value(subject, &format!("--r{last}")), "", "the next rule runs out");
        p.set_attr(items[1], "class", None);
        assert!(!p.engine.match_steps(&p.dom, subject, ".z ~ .a").unwrap().0, "one step over the per-match budget");
        assert!(!p.engine.match_steps(&p.dom, subject, ".z ~ .a.a").unwrap().0);
        assert_eq!(p.value(subject, "--r0"), "", "each rule now needs more than the per-match budget");
    }

    #[test]
    fn has_over_a_large_subtree_is_not_cut_by_the_per_match_budget() {
        let mut p = Page::new();
        let ids = p.tree(&[("div", None, &[])]);
        let mut last = ids[0];
        for _ in 0..crate::limits::MATCH_STEPS {
            last = p.element("span");
            p.append(ids[0], last);
        }
        p.set_attr(last, "class", Some("y z"));
        assert!(p.engine.matches(&p.dom, ids[0], ":has(.y.z)").unwrap());
        assert!(!p.engine.matches(&p.dom, ids[0], ":not(:has(.y.z))").unwrap());
    }

    #[test]
    fn a_scoped_rule_after_a_match_that_ran_out_still_matches() {
        let mut p = Page::new();
        p.sheet("x ~ li ~ li ~ li ~ li { color: red } @scope (ul) { li { color: rgb(0, 128, 0) } }");
        let root = p.element("ul");
        p.set_root(Some(root));
        let mut last = root;
        for _ in 0..150 {
            last = p.element("li");
            p.append(root, last);
        }
        assert_eq!(p.value(last, "color"), "rgb(0, 128, 0)");
    }

    fn hostile_sheet(limit: usize) -> String {
        let k = limit / 8;
        let chain = format!("{}:not(.h) ~ {}{}", ".h".repeat(k - 2), format!("{} ~ ", ".h".repeat(k)).repeat(6), ".leaf".repeat(k));
        let has = format!(".anchor:has({}:not(.h))", ".h".repeat(limit - 4));
        let none = format!(".h:not(:has({}))", vec!["> a"; (limit - 4) / 6 - 3].join(", "));
        let empty_has = format!(".h:not(.h) ~ {}.leaf", format!("{none} ~ ").repeat(6));
        let mut css = String::new();
        for i in 0..20 {
            css.push_str(&format!("{empty_has} {{ --empty{i}: 1 }}\n"));
        }
        for i in 0..110 {
            css.push_str(&format!("{chain} {{ --chain{i}: 1 }}\n"));
        }
        for i in 0..40 {
            css.push_str(&format!("{has} {{ --has{i}: 1 }}\n"));
        }
        css
    }

    #[test]
    fn a_hostile_sheet_stays_within_the_budgets() {
        let mut p = Page::new();
        p.sheet(".leaf, .anchor { color: rgb(0, 128, 0) }");
        let hostile = p.sheet(&hostile_sheet(crate::limits::SELECTOR_COMPONENTS));
        p.sheet(".leaf, .anchor { background-color: rgb(0, 128, 0) } .anchor:has(span) { opacity: 0.5 } .other { color: rgb(0, 0, 255) }");
        let ids = p.tree(&[("html", None, &[]), ("body", Some(0), &[])]);
        let parent = ids[1];
        for _ in 0..30 {
            let div = p.element("div");
            p.set_attr(div, "class", Some("h"));
            p.append(parent, div);
        }
        let mut leaves = Vec::new();
        for i in 0..2 {
            let leaf = p.element("p");
            p.set_attr(leaf, "id", Some(&format!("leaf{i}")));
            p.set_attr(leaf, "class", Some("leaf"));
            p.append(parent, leaf);
            leaves.push(leaf);
        }
        let anchor = p.element("div");
        p.set_attr(anchor, "id", Some("anchor"));
        p.set_attr(anchor, "class", Some("anchor"));
        p.append(ids[1], anchor);
        for _ in 0..3000 {
            let span = p.element("span");
            p.set_attr(span, "class", Some("h"));
            p.append(anchor, span);
        }
        let other = p.element("p");
        p.set_attr(other, "class", Some("other"));
        p.append(ids[1], other);
        let started = crate::tests::growth::CpuTimer::start();
        p.engine.restyle(&p.dom);
        let took = started.elapsed();
        eprintln!("hostile restyle at {} components: {took:?}", crate::limits::SELECTOR_COMPONENTS);
        assert!(took.as_secs() < 30, "took {took:?}");
        assert_eq!(p.value(other, "color"), "rgb(0, 0, 255)");
        for &leaf in &leaves {
            assert_eq!(p.value(leaf, "color"), "rgb(0, 128, 0)", "matched before the element ran out of steps");
            assert_eq!(p.value(leaf, "background-color"), "rgba(0, 0, 0, 0)", "candidates after running out count as not matching");
        }
        assert_eq!(p.value(anchor, "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(anchor, "background-color"), "rgb(0, 128, 0)", "the :has() budget only stops :has()");
        assert_eq!(p.value(anchor, "opacity"), "1", "later :has() counts as not matching");
        assert!(p.engine.remove_sheet(hostile));
        for &leaf in &leaves {
            assert_eq!(p.value(leaf, "background-color"), "rgb(0, 128, 0)");
        }
        assert_eq!(p.value(anchor, "opacity"), "0.5");
        p.assert_clean();
    }

    #[test]
    fn long_compounds_and_chains_up_to_the_limit() {
        let limit = crate::limits::SELECTOR_COMPONENTS;
        assert_eq!(color_with(&format!("span{}", ".span".repeat(2048))), "rgb(0, 128, 0)", "css3-modsel-170b.xml");
        assert_eq!(color_with(&format!("span{}", ":not(.x)".repeat(2049))), "rgb(0, 128, 0)", "css3-modsel-170c.xml");
        assert_eq!(color_with(&format!("span{}", ":first-child".repeat(2049))), "rgb(0, 128, 0)", "css3-modsel-170d.xml");
        assert_eq!(color_with(&format!("span{}", ".span".repeat(limit))), "rgb(255, 0, 0)", "one past the limit drops the rule");
        for comb in [" ", " > ", " + ", " ~ "] {
            let chain = format!("*{}span", format!("{comb}*").repeat(limit - 2) + comb);
            assert_eq!(color_with(&chain), "rgb(255, 0, 0)", "a {comb:?} chain at the limit, longer than the tree is deep");
        }
    }
}

#[test]
fn unresolved_calc_is_clamped_at_use_where_negatives_are_invalid() {
    use crate::values::calc::ComputedLp;
    use crate::values::length::{ComputedMargin, Range, SizeOf};
    let mut page = Page::new();
    page.sheet(
        "div { width: calc(100% - 32px); height: min(100% - 20px, 50px); padding-left: calc(10px - 50%); margin-left: calc(10px - 50%); \
         row-gap: calc(2% - 4px); flex-basis: calc(50% - 8px); left: calc(10% - 20px); line-height: calc(4px - 50%); flex-grow: calc(1 - 3) } \
         p { font-size: calc(10px - 100%) }",
    );
    let ids = page.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
    let (div, p) = (ids[0], ids[1]);
    assert_eq!(page.value(p, "font-size"), "0px");
    assert_eq!(page.value(div, "width"), "calc(100% - 32px)");
    assert_eq!(page.value(div, "line-height"), "0px");
    assert_eq!(page.value(div, "flex-grow"), "0");
    assert_eq!(page.value(div, "padding-left"), "calc(-50% + 10px)");
    let style = page.engine.style(div).unwrap();
    let g = &style.groups;
    let lp = |size: &SizeOf<ComputedLp>| match size {
        SizeOf::Lp(lp) => lp.clone(),
        other => panic!("{other:?}"),
    };
    let width = lp(g.width());
    assert_eq!(width.range(), Range::NonNegative);
    assert_eq!((width.resolve(0.0), width.resolve(16.0), width.resolve(100.0)), (0.0, 0.0, 68.0));
    let height = lp(g.height());
    assert!(matches!(height, ComputedLp::Tree(_, Range::NonNegative)), "{height:?}");
    assert_eq!((height.resolve(0.0), height.resolve(40.0), height.resolve(1000.0)), (0.0, 20.0, 50.0));
    assert_eq!((g.padding_left().resolve(0.0), g.padding_left().resolve(100.0), g.padding_left().resolve(10.0)), (10.0, 0.0, 5.0));
    let ComputedMargin::Lp(margin) = g.margin_left() else { panic!("margin") };
    assert_eq!((margin.range(), margin.resolve(100.0)), (Range::All, -40.0));
    let ComputedMargin::Lp(left) = g.left() else { panic!("left") };
    assert_eq!(left.resolve(0.0), -20.0);
    let crate::values::flex::GapOf::Lp(gap) = g.row_gap() else { panic!("gap") };
    assert_eq!((gap.resolve(0.0), gap.resolve(1000.0)), (0.0, 16.0));
    let crate::values::flex::FlexBasisOf::Size(basis) = g.flex_basis() else { panic!("flex-basis") };
    assert_eq!(lp(basis).resolve(0.0), 0.0);
}

#[test]
fn effective_zoom_multiplies_down_the_tree_and_follows_changes() {
    use crate::values::calc::ComputedLp;
    use crate::values::length::{Range, SizeOf};
    let mut page = Page::new();
    page.sheet(
        "html { zoom: 2 } div { zoom: 150% } .flat { zoom: normal } div::before { content: 'x' } \
         span { width: calc(10px + 10%); height: min(100% - 20px, 50px); padding-left: 4px }",
    );
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("span", Some(1), &[])]);
    let (html, div, span) = (ids[0], ids[1], ids[2]);
    assert_eq!(page.value(span, "width"), "calc(10% + 10px)");
    let zoom = |page: &Page, node| page.engine.style(node).unwrap().effective_zoom();
    assert_eq!((zoom(&page, html), zoom(&page, div), zoom(&page, span)), (2.0, 3.0, 3.0));
    let before = |page: &Page| page.engine.pseudo_style(div, crate::Pseudo::Before).unwrap().effective_zoom();
    assert_eq!(before(&page), 3.0);
    let style = page.engine.style(span).unwrap();
    let SizeOf::Lp(width) = style.groups.width() else { panic!("width") };
    assert_eq!(width.zoomed(3.0).resolve(100.0), 40.0);
    let SizeOf::Lp(height) = style.groups.height() else { panic!("height") };
    let zoomed = height.zoomed(3.0);
    assert!(matches!(zoomed, ComputedLp::Tree(_, Range::NonNegative)), "{zoomed:?}");
    assert_eq!((zoomed.resolve(0.0), zoomed.resolve(100.0), zoomed.resolve(1000.0)), (0.0, 40.0, 150.0));
    assert_eq!(style.groups.padding_left().zoomed(3.0), ComputedLp::Px(12.0));
    page.set_attr(div, "class", Some("flat"));
    assert_eq!(page.value(span, "width"), "calc(10% + 10px)");
    assert_eq!((zoom(&page, div), zoom(&page, span), before(&page)), (2.0, 2.0, 2.0));
}

#[test]
fn products_through_squared_units_compute_to_one_length() {
    let mut page = Page::new();
    let cases = [
        ("calc((0px * 0px - 2px * 3px) / 1px)", "-6px"),
        ("calc((1px * 1px - 2px * 3px) / 1px)", "-5px"),
        ("calc((0px * 0px - 2em * 3px) / 1px)", "-60px"),
        ("calc((0px * 0px * 0px * 0px - 1px * 2px * 3px * 4px) / 1px / 1px / 1px)", "-24px"),
        ("calc((0px * 0px * 0px - 1px * 2px * 3px) / 1px / 1px)", "-6px"),
        ("calc(0px - 2px * 3px / 1px)", "-6px"),
        ("calc(10% + (1px * 1px - 2px * 3px) / 1px)", "calc(10% - 5px)"),
        ("calc((10% * 1px - 2px * 3px) / 1px)", "calc(((10% * 1px) - (2px * 3px)) / 1px)"),
    ];
    let css: String = cases.iter().enumerate().map(|(i, (v, _))| format!("#d{i} {{ font-size: 10px; text-indent: {v} }} ")).collect();
    page.sheet(&css);
    let ids: Vec<(String, String)> = (0..cases.len()).map(|i| ("id".to_owned(), format!("d{i}"))).collect();
    let root = page.element("div");
    page.set_root(Some(root));
    for (i, (value, want)) in cases.iter().enumerate() {
        let div = page.element("div");
        page.set_attr(div, &ids[i].0, Some(&ids[i].1));
        page.append(root, div);
        assert_eq!(page.value(div, "text-indent"), *want, "{value}");
    }
}

#[test]
fn registered_font_relative_units_in_font_size_or_line_height_are_cycles() {
    let mut p = Page::new();
    for (name, syntax, initial) in [("--n", "<number>", "7"), ("--l", "<length>", "3px"), ("--lh", "<length>", "4px"), ("--x", "<length>", "3px")] {
        p.engine.register_property(name, syntax, false, Some(initial)).unwrap();
    }
    p.sheet(
        "html { font-size: 20px } #p { font-size: 30px; line-height: 50px } \
         #a { font-size: 10px; --n: calc(1 * tan(atan2(1em, 1px))); font-size: calc(var(--n) * 1px) } \
         #b { --l: 2em; --u: var(--l); --w: var(--u, 9px); font-size: var(--u) } \
         #c { --lh: 2lh; line-height: var(--lh) } \
         #d { --l: 2rem; font-size: var(--l) } \
         #e { --u: 2em; --l: var(--u); font-size: var(--l) } \
         #f { --l: 2em; line-height: var(--l) } \
         #g { --x: 3em; --y: var(--x); font-size: var(--y); --zx: var(--x, 5px); --zy: var(--y, 5px) } \
         #h { --l: calc(10px * (2em / 1em)); font-size: var(--l) } \
         #i { --l: 2em; width: var(--l); font-size: 12px }",
    );
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("div", Some(0), &[("id", "p")]),
        ("div", Some(1), &[("id", "a")]),
        ("div", Some(1), &[("id", "b")]),
        ("div", Some(1), &[("id", "c")]),
        ("div", Some(1), &[("id", "d")]),
        ("div", Some(1), &[("id", "e")]),
        ("div", Some(1), &[("id", "f")]),
        ("div", Some(1), &[("id", "g")]),
        ("div", Some(1), &[("id", "h")]),
        ("div", Some(1), &[("id", "i")]),
    ];
    let ids = p.tree(spec);
    let want: &[(usize, &[(&str, &str)])] = &[
        (2, &[("font-size", "30px"), ("--n", "7")]),
        (3, &[("font-size", "30px"), ("--l", "3px"), ("--w", "9px")]),
        (4, &[("line-height", "50px"), ("--lh", "4px")]),
        (5, &[("font-size", "40px"), ("--l", "40px")]),
        (6, &[("font-size", "30px"), ("--l", "3px")]),
        (7, &[("line-height", "60px"), ("--l", "60px")]),
        (8, &[("font-size", "30px"), ("--x", "3px"), ("--zx", "3px"), ("--zy", "5px")]),
        (9, &[("font-size", "30px"), ("--l", "3px")]),
        (10, &[("font-size", "12px"), ("--l", "24px"), ("width", "24px")]),
    ];
    for (i, props) in want {
        for (name, value) in *props {
            assert_eq!(p.value(ids[*i], name), *value, "#{} {name}", ["", "", "a", "b", "c", "d", "e", "f", "g", "h", "i"][*i]);
        }
    }
    assert_eq!(p.engine.computed_value(&p.dom, ids[3], "--u"), p.engine.computed_value(&p.dom, ids[1], "--unset"), "#b --u is guaranteed-invalid");

    let mut root = Page::new();
    root.engine.register_property("--l", "<length>", false, Some("3px")).unwrap();
    root.sheet("html { font-size: 20px; --l: 2rem; font-size: var(--l) }");
    let ids = root.tree(&[("html", None, &[])]);
    assert_eq!((root.value(ids[0], "font-size"), root.value(ids[0], "--l")), ("16px".to_owned(), "3px".to_owned()));
}

#[test]
fn has_with_a_nesting_selector_invalidates_its_anchors() {
    let mut p = Page::new();
    p.sheet(".a { color: red; :has(&) { color: green; } } dd, dt { background-color: white } dd:hover { dt:has(~ &) { background-color: lime; } }");
    let ids = p.tree(&[
        ("html", None, &[]),
        ("body", Some(0), &[]),
        ("div", Some(1), &[("id", "container")]),
        ("div", Some(2), &[]),
        ("div", Some(3), &[("id", "child")]),
        ("dt", Some(1), &[]),
        ("dd", Some(1), &[]),
        ("dt", Some(1), &[]),
        ("dd", Some(1), &[]),
    ]);
    let (container, middle, child) = (ids[2], ids[3], ids[4]);
    assert_eq!([p.value(container, "color"), p.value(child, "color")], ["rgb(0, 0, 0)", "rgb(0, 0, 0)"]);
    p.set_attr(child, "class", Some("a"));
    assert_eq!([p.value(container, "color"), p.value(middle, "color"), p.value(child, "color")], ["rgb(0, 128, 0)", "rgb(0, 128, 0)", "rgb(255, 0, 0)"]);
    p.set_attr(child, "class", None);
    assert_eq!(p.value(container, "color"), "rgb(0, 0, 0)");

    let (dt1, dd1, dt2, dd2) = (ids[5], ids[6], ids[7], ids[8]);
    let white = "rgb(255, 255, 255)";
    let lime = "rgb(0, 255, 0)";
    let backgrounds = |p: &mut Page| [dt1, dd1, dt2, dd2].map(|n| p.value(n, "background-color"));
    assert_eq!(backgrounds(&mut p), [white; 4]);
    for (hovered, want) in [(dd1, [lime, white, white, white]), (dt1, [white; 4]), (dd2, [lime, white, lime, white])] {
        for n in [dt1, dd1, dt2, dd2] {
            let on = n == hovered;
            p.dom.node_mut(n).state = if on { State::HOVER } else { State::empty() };
            p.engine.set_state(n, State::HOVER, on).unwrap();
        }
        assert_eq!(backgrounds(&mut p), want);
    }
    p.assert_clean();
}

#[test]
fn nesting_selectors_in_has_expand_each_parent_once() {
    let level = ".a:has(& + &, & ~ &, & &, :not(&)), :is(& &) .b";
    let depth = 40;
    let css = format!("{}color: green;{}", format!("{level} {{ ").repeat(depth), " }".repeat(depth));
    let mut p = Page::new();
    p.sheet(&css);
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "a")]), ("div", Some(1), &[("class", "a b")])]);
    let started = crate::tests::growth::CpuTimer::start();
    let _ = p.value(ids[2], "color");
    p.set_attr(ids[2], "class", Some("a"));
    let _ = p.value(ids[2], "color");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
}

#[test]
fn has_arguments_that_reach_outside_the_anchor_follow_changes_there() {
    let css = "div { color: grey } .green:has(#descendant:not(.p + .c_has_scope ~ .d .e)) { color: green } \
               .purple:has(~ #indirect_next:not(.p + .j_has_scope ~ .k .l)) { color: purple } \
               .darkred:has(#descendant:not(.a_indirect_next .b)) ~ #indirect_next { color: darkred }";
    let mut p = Page::new();
    p.sheet(css);
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("div", Some(0), &[]),
        ("div", Some(1), &[("class", "p")]),
        ("div", Some(1), &[("id", "parent_previous")]),
        ("div", Some(1), &[("id", "parent"), ("class", "d k")]),
        ("div", Some(4), &[("class", "p")]),
        ("div", Some(4), &[("id", "previous")]),
        ("div", Some(4), &[("class", "p")]),
        ("div", Some(4), &[("id", "has_scope"), ("class", "d")]),
        ("div", Some(8), &[("class", "p")]),
        ("div", Some(8), &[("id", "child_previous")]),
        ("div", Some(8), &[("id", "child"), ("class", "d")]),
        ("div", Some(11), &[("id", "descendant"), ("class", "b e o")]),
        ("div", Some(4), &[("class", "p")]),
        ("div", Some(4), &[("id", "direct_next")]),
        ("div", Some(4), &[("id", "indirect_next"), ("class", "g i l")]),
        ("div", Some(15), &[("id", "indirect_next_child")]),
    ];
    let ids = p.tree(spec);
    let (parent_previous, parent, previous, has_scope, child_previous, child, indirect_next) = (ids[3], ids[4], ids[6], ids[8], ids[10], ids[11], ids[15]);
    let classes = |p: &mut Page, n: NodeId, add: &str, remove: &str| {
        let old = p.dom.attr(n, "class").unwrap_or("").to_owned();
        let mut list: Vec<&str> = old.split_whitespace().filter(|c| *c != remove).collect();
        if !add.is_empty() {
            list.push(add);
        }
        p.set_attr(n, "class", Some(&list.join(" ")));
    };
    let insert_before = |p: &mut Page, before: NodeId, class: &str| -> NodeId {
        let parent = p.dom.node(before).parent.unwrap();
        let index = p.dom.node(parent).children.iter().position(|c| *c == before).unwrap();
        let d = p.element("div");
        p.set_attr(d, "class", Some(class));
        p.insert(parent, d, index);
        d
    };
    let (grey, green, purple, darkred) = ("rgb(128, 128, 128)", "rgb(0, 128, 0)", "rgb(128, 0, 128)", "rgb(139, 0, 0)");
    let mut wrong = Vec::new();
    let mut check = |p: &mut Page, step: &str, node: NodeId, want: &str| {
        let got = p.value(node, "color");
        if got != want {
            wrong.push(format!("{step}: {got}, want {want}"));
        }
    };
    check(&mut p, "start", has_scope, grey);
    for (class, mark, colour) in [("green", "c_has_scope", green), ("purple", "j_has_scope", purple)] {
        classes(&mut p, has_scope, class, "");
        check(&mut p, &format!("add {class}"), has_scope, colour);
        let targets: &[(NodeId, &str)] = if class == "green" {
            &[(parent_previous, "parent_previous"), (previous, "previous"), (child_previous, "child_previous")]
        } else {
            &[(parent_previous, "parent_previous")]
        };
        for &(target, name) in targets {
            classes(&mut p, target, mark, "");
            check(&mut p, &format!("{class}: {mark} on #{name}"), has_scope, grey);
            let d = insert_before(&mut p, target, "invalid");
            check(&mut p, &format!("{class}: .invalid inserted before #{name}"), has_scope, colour);
            p.drop_subtree(d);
            check(&mut p, &format!("{class}: .invalid removed before #{name}"), has_scope, grey);
            classes(&mut p, target, "", mark);
            check(&mut p, &format!("{class}: {mark} off #{name}"), has_scope, colour);
            let d = insert_before(&mut p, target, mark);
            check(&mut p, &format!("{class}: .{mark} inserted before #{name}"), has_scope, grey);
            p.drop_subtree(d);
            check(&mut p, &format!("{class}: .{mark} removed before #{name}"), has_scope, colour);
        }
        classes(&mut p, has_scope, "", class);
        check(&mut p, &format!("remove {class}"), has_scope, grey);
    }
    classes(&mut p, has_scope, "darkred", "");
    check(&mut p, "add darkred", indirect_next, darkred);
    for (target, name) in [(parent, "parent"), (has_scope, "has_scope"), (child, "child")] {
        classes(&mut p, target, "a_indirect_next", "");
        check(&mut p, &format!("a_indirect_next on #{name}"), indirect_next, grey);
        classes(&mut p, target, "", "a_indirect_next");
        check(&mut p, &format!("a_indirect_next off #{name}"), indirect_next, darkred);
    }
    p.assert_clean();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

mod animated_custom_properties {
    use super::*;

    fn page(css: &str, registered: &[(&str, &str, &str)]) -> (Page, NodeId, NodeId) {
        let mut p = Page::new();
        for (name, syntax, initial) in registered {
            p.engine.register_property(name, syntax, false, Some(initial)).unwrap();
        }
        p.sheet(css);
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        (p, ids[0], ids[1])
    }

    fn at(p: &mut Page, node: NodeId, ms: f64, property: &str) -> String {
        p.engine.set_time(ms);
        p.value(node, property)
    }

    #[test]
    fn keyframe_values_reach_var_references_and_children() {
        let (mut p, div, child) = page(
            "@keyframes test { 0% { --x: green; } 100% { --x: green; } 0% { --unused: yellow; } } \
             div { animation: test 10s linear paused; background-color: var(--x, red) } p { color: var(--x, red) }",
            &[],
        );
        assert_eq!(at(&mut p, div, 0.0, "background-color"), "rgb(0, 128, 0)");
        assert_eq!(at(&mut p, child, 0.0, "color"), "rgb(0, 128, 0)");

        let (mut p, div, child) = page(
            "@keyframes v { from { --value: blue; } to { --value: green; } } div { animation: v 1s linear both; --value: red; color: var(--value) } \
             p { border-color: var(--value) }",
            &[],
        );
        for (ms, value, color) in
            [(0.0, "blue", "rgb(0, 0, 255)"), (250.0, "blue", "rgb(0, 0, 255)"), (750.0, "green", "rgb(0, 128, 0)"), (1500.0, "green", "rgb(0, 128, 0)")]
        {
            assert_eq!(at(&mut p, div, ms, "--value"), value, "{ms}");
            assert_eq!(at(&mut p, div, ms, "color"), color, "{ms}");
            assert_eq!(at(&mut p, child, ms, "border-top-color"), color, "child at {ms}");
        }

        let (mut p, div, _) = page("@keyframes v { to { --value: green; } } div { animation: v 1s linear forwards; --value: blue; color: var(--value) }", &[]);
        assert_eq!(at(&mut p, div, 250.0, "--value"), "blue");
        assert_eq!(at(&mut p, div, 2000.0, "--value"), "green");
    }

    #[test]
    fn many_custom_properties_in_many_keyframes_stay_linear() {
        let sample = |names: usize, frames: usize| {
            let block: String = (0..names).map(|n| format!("--c{n}: {n}px; ")).collect();
            let keyframes: String = (0..frames).map(|f| format!("{}% {{ {block} }} ", f * 100 / (frames - 1))).collect();
            let css = format!("@keyframes many {{ {keyframes} }} div {{ animation: many 10s linear; width: var(--c7) }}");
            let (took, ()) = super::growth::timed(|| {
                let (mut p, div, _) = page(&css, &[]);
                assert_eq!(at(&mut p, div, 5000.0, "--c7"), "7px");
                assert_eq!(at(&mut p, div, 5016.0, "width"), "7px");
            });
            took
        };
        super::growth::assert_linear(500, |names| sample(names, 64));
        super::growth::assert_linear(16, |frames| sample(2000, frames));
    }

    #[test]
    fn registered_values_interpolate_and_revert() {
        let (mut p, div, _) =
            page("@keyframes l { from { --n: 0px; } to { --n: 100px; } } div { animation: l 1s linear; width: var(--n) }", &[("--n", "<length>", "0px")]);
        assert_eq!(at(&mut p, div, 250.0, "--n"), "25px");
        assert_eq!(at(&mut p, div, 250.0, "width"), "25px");

        let (mut p, div, _) = page(
            "div { width: var(--x); --x: 150px; animation: anim linear 2s -1s paused } @keyframes anim { from { --x: 50px; } to { --x: revert-layer; } }",
            &[("--x", "<length>", "0px")],
        );
        assert_eq!(at(&mut p, div, 0.0, "--x"), "100px");
        assert_eq!(at(&mut p, div, 0.0, "width"), "100px");

        let (mut p, div, _) = page(
            "@keyframes anim { from { width: revert-rule; --x: revert-rule; } to { width: 200px; --x: 200px; } } \
             div { width: 100px; --x: 100px; animation: anim 3600s steps(2, start) }",
            &[("--x", "<length>", "0px")],
        );
        assert_eq!(at(&mut p, div, 0.0, "width"), "150px");
        assert_eq!(at(&mut p, div, 0.0, "--x"), "150px");
    }
}

#[test]
fn a_long_font_size_cycle_through_custom_properties_stays_linear() {
    growth::assert_linear(15_000, |n| {
        let chain: String = (0..n).map(|i| format!("--c{i}: var(--c{}); ", i + 1)).collect();
        let css = format!("div {{ font-size: var(--c0); {chain} --c{n}: 1em; }}");
        let (took, ()) = growth::timed(|| {
            let mut p = Page::new();
            p.engine.register_property(&format!("--c{n}"), "<length>", false, Some("3px")).unwrap();
            p.sheet(&css);
            let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
            assert_eq!(p.value(ids[1], "font-size"), "16px");
            assert_eq!(p.value(ids[1], &format!("--c{n}")), "3px");
        });
        took
    });
}

#[test]
fn many_references_back_into_a_deep_cycle_stay_linear() {
    growth::assert_linear(5000, |n| {
        let chain: String = (0..n).map(|i| format!("--c{i}: var(--c{}); ", i + 1)).collect();
        let back = vec!["var(--c0)"; n].join(" ");
        let css = format!("div {{ {chain} --c{n}: {back}; --after: var(--c5, ok) }}");
        let (took, ()) = growth::timed(|| {
            let mut p = Page::new();
            p.sheet(&css);
            let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
            assert_eq!(p.value(ids[1], "--c0"), "");
            assert_eq!(p.value(ids[1], &format!("--c{n}")), "");
            assert_eq!(p.value(ids[1], "--after"), "ok");
        });
        took
    });
}

#[test]
fn has_with_sibling_combinators_inside_the_anchor_stays_incremental() {
    let mut p = Page::new();
    p.sheet("div { color: grey } .x:has(:is(.peer ~ .t)) { color: green }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "x")]), ("div", Some(1), &[]), ("div", Some(1), &[("class", "t")])]);
    let (x, first, t) = (ids[1], ids[2], ids[3]);
    let (grey, green) = ("rgb(128, 128, 128)", "rgb(0, 128, 0)");
    assert_eq!(p.value(x, "color"), grey);
    let full = p.engine.restyle_stats().full;
    p.set_attr(first, "class", Some("peer"));
    assert_eq!(p.value(x, "color"), green);
    p.set_attr(first, "class", None);
    assert_eq!(p.value(x, "color"), grey);
    let peer = p.element("div");
    p.set_attr(peer, "class", Some("peer"));
    p.insert(x, peer, 0);
    assert_eq!(p.value(x, "color"), green);
    p.drop_subtree(peer);
    assert_eq!(p.value(x, "color"), grey);
    assert_eq!(p.engine.restyle_stats().full, full, "a sibling chain inside the anchor keeps the marked path");
    let _ = t;

    let mut p = Page::new();
    p.sheet("div { color: grey } .y:has(~ :is(.a ~ .b)) { color: blue }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "y")]), ("div", Some(0), &[("class", "b")])]);
    assert_eq!(p.value(ids[1], "color"), "rgb(128, 128, 128)");
    p.set_attr(ids[1], "class", Some("y a"));
    assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)", "the anchor itself is the .a of a sibling chain beside it");
}

#[test]
fn an_anchor_moved_to_a_new_parent_still_sees_new_siblings() {
    let mut p = Page::new();
    p.sheet("div { color: grey } .a:has(+ .b) { color: green }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("div", Some(1), &[("class", "a")]), ("div", Some(0), &[]), ("span", Some(3), &[])]);
    let (a, target) = (ids[2], ids[3]);
    let (grey, green) = ("rgb(128, 128, 128)", "rgb(0, 128, 0)");
    assert_eq!(p.value(a, "color"), grey);
    p.detach(a);
    p.insert(target, a, 0);
    assert_eq!(p.value(a, "color"), grey);
    let b = p.element("div");
    p.set_attr(b, "class", Some("b"));
    p.insert(target, b, 1);
    assert_eq!(p.value(a, "color"), green, "the moved anchor's new parent learns it has an anchored child");
    p.drop_subtree(b);
    assert_eq!(p.value(a, "color"), grey);
}

#[test]
fn appending_children_rechecks_only_children_that_use_sibling_positions() {
    let mut p = Page::new();
    p.sheet("div { width: calc(sibling-index() * 10px) } span { width: 5px }");
    let ids = p.tree(&[
        ("html", None, &[]),
        ("section", Some(0), &[]),
        ("div", Some(1), &[]),
        ("div", Some(1), &[]),
        ("section", Some(0), &[]),
        ("span", Some(4), &[]),
    ]);
    let (first, second, other) = (ids[2], ids[3], ids[5]);
    assert_eq!(p.value(second, "width"), "20px");
    let front = p.element("div");
    p.insert(ids[1], front, 0);
    assert_eq!(p.value(first, "width"), "20px");
    assert_eq!(p.value(second, "width"), "30px");
    let restyled = p.engine.restyle_stats().elements;
    for _ in 0..50 {
        let s = p.element("span");
        p.append(ids[4], s);
    }
    assert_eq!(p.value(other, "width"), "5px");
    assert_eq!(p.engine.restyle_stats().elements - restyled, 50, "only the appended spans restyle; their siblings use no positions");
}

#[test]
fn container_queries_follow_the_nearest_eligible_container() {
    let mut page = Page::new();
    page.sheet(
        "html { container: page / size } div { display: block } .card { container: card / inline-size } \
         @container (width > 400px) { span { color: green } } \
         @container card (width > 300px) { i { color: blue } } \
         @container card (height > 10px) { b { color: red } } \
         @container page (height > 500px) { b { margin-left: 3px } } \
         @container (orientation: landscape) { u { color: teal } } \
         @container not (width > 5000px) { em { color: olive } } \
         @container nope (width > 1px) { s { color: purple } } \
         @container card (width > 300px) { @container page (width > 2000px) { i { margin-left: 9px } } } \
         .card::before { content: 'x' } @container card (width > 300px) { .card::before { color: navy } }",
    );
    let ids = page.tree(&[
        ("html", None, &[]),
        ("div", Some(0), &[("class", "card")]),
        ("span", Some(1), &[]),
        ("i", Some(1), &[]),
        ("b", Some(1), &[]),
        ("u", Some(1), &[]),
        ("em", Some(1), &[]),
        ("s", Some(1), &[]),
    ]);
    let (html, card) = (ids[0], ids[1]);
    let [span, i, b, u, em, s] = [ids[2], ids[3], ids[4], ids[5], ids[6], ids[7]];
    assert_eq!(page.value(span, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(em, "color"), "rgb(0, 0, 0)");
    page.dom.sizes.insert(html.as_u64(), (1000.0, 800.0));
    page.dom.sizes.insert(card.as_u64(), (350.0, 40.0));
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(page.value(span, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(i, "color"), "rgb(0, 0, 255)");
    assert_eq!(page.value(i, "margin-left"), "0px");
    assert_eq!(page.value(b, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(b, "margin-left"), "3px");
    assert_eq!(page.value(u, "color"), "rgb(0, 128, 128)");
    assert_eq!(page.value(em, "color"), "rgb(128, 128, 0)");
    assert_eq!(page.value(s, "color"), "rgb(0, 0, 0)");
    let before = page.engine.pseudo_style(card, crate::Pseudo::Before).unwrap();
    assert_eq!(before.value("color").as_deref(), Some("rgb(0, 0, 128)"));
    assert!(!page.engine.containers_changed(&page.dom));
    page.dom.sizes.insert(card.as_u64(), (500.0, 40.0));
    page.dom.sizes.insert(html.as_u64(), (2500.0, 800.0));
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(page.value(span, "color"), "rgb(0, 128, 0)");
    assert_eq!(page.value(i, "margin-left"), "9px");
    page.set_attr(card, "class", None);
    assert_eq!(page.value(span, "color"), "rgb(0, 128, 0)");
    assert_eq!(page.value(i, "color"), "rgb(0, 0, 0)");
}

#[test]
fn tree_counting_in_container_queries_counts_the_container() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .c { container-type: inline-size } \
         @container (width = calc(100px * sibling-index())) { span { background-color: green } } \
         @container (width = calc(100px * sibling-count())) { span { color: lime } }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("div", Some(0), &[]),
        ("div", Some(0), &[]),
        ("div", Some(0), &[("class", "c")]),
        ("span", Some(3), &[]),
        ("div", Some(0), &[("class", "c")]),
        ("span", Some(5), &[]),
    ]);
    page.dom.sizes.insert(ids[3].as_u64(), (100.0, 50.0));
    page.dom.sizes.insert(ids[5].as_u64(), (400.0, 50.0));
    page.engine.containers_changed(&page.dom);
    assert_eq!(page.value(ids[4], "background-color"), "rgba(0, 0, 0, 0)", "the container is the third child, not the first");
    assert_eq!(page.value(ids[4], "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(ids[6], "background-color"), "rgb(0, 128, 0)", "the second container is the fourth child: 400px");
    assert_eq!(page.value(ids[6], "color"), "rgb(0, 255, 0)", "four children: 400px");
}

#[test]
fn a_resize_reevaluates_container_queries_with_viewport_thresholds() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .card { container-type: inline-size } @container (width >= 50vw) { span { color: blue } } @container (width >= 200px) { i { color: green } }",
    );
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "card")]), ("span", Some(1), &[]), ("i", Some(1), &[])]);
    let (card, span, i) = (ids[1], ids[2], ids[3]);
    assert_eq!(page.value(i, "color"), "rgb(0, 0, 0)");
    page.dom.sizes.insert(ids[0].as_u64(), (800.0, 600.0));
    page.dom.sizes.insert(card.as_u64(), (300.0, 40.0));
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(page.value(span, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(i, "color"), "rgb(0, 128, 0)");
    page.engine.set_device(crate::Device { width: 500.0, ..crate::Device::default() });
    assert_eq!(page.value(span, "color"), "rgb(0, 0, 255)", "the container kept its size; 50vw dropped below it");
    page.engine.set_device(crate::Device { width: 800.0, ..crate::Device::default() });
    assert_eq!(page.value(span, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(i, "color"), "rgb(0, 128, 0)");
}

#[test]
fn a_flipped_media_block_before_viewport_rules_keeps_their_order() {
    let mut page = Page::new();
    page.sheet("@media (min-width: 1000px) { p { width: 1px; color: red } } p { width: 10vw } p.late { color: blue } @media (max-width: 600px) { p { margin-left: 2vw } }");
    let ids = page.tree(&[("div", None, &[]), ("p", Some(0), &[("class", "late")]), ("p", Some(0), &[])]);
    let (late, plain) = (ids[1], ids[2]);
    assert_eq!(page.value(late, "width"), "80px");
    assert_eq!(page.value(late, "color"), "rgb(0, 0, 255)");
    for (width, expected, color, margin) in [
        (1200.0, "120px", "rgb(255, 0, 0)", "0px"),
        (500.0, "50px", "rgb(0, 0, 0)", "10px"),
        (1100.0, "110px", "rgb(255, 0, 0)", "0px"),
        (900.0, "90px", "rgb(0, 0, 0)", "0px"),
    ] {
        page.engine.set_device(crate::Device { width, ..crate::Device::default() });
        assert_eq!(page.value(late, "width"), expected, "width at {width}");
        assert_eq!(page.value(plain, "width"), expected, "width at {width}");
        assert_eq!(page.value(late, "color"), "rgb(0, 0, 255)", "a later rule still wins at {width}");
        assert_eq!(page.value(plain, "color"), color, "color at {width}");
        assert_eq!(page.value(plain, "margin-left"), margin, "margin at {width}");
    }
}

#[test]
fn scroll_state_queries_ask_the_container_how_it_scrolls() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .state { container-type: scroll-state; --side: top } .both { container-type: size scroll-state } .rl { writing-mode: vertical-rl; direction: rtl } \
         @container scroll-state(stuck: top) { span { color: green } } \
         @container scroll-state(stuck: block-end) { span { top: 1px } } \
         @container scroll-state((scrollable: inline) and (not (scrollable: x))) { span { left: 1px } } \
         @container scroll-state(snapped: both) { span { right: 1px } } \
         @container scroll-state(scrolled) { span { bottom: 1px } } \
         @container scroll-state(stuck: var(--side)) { span { width: 1px } } \
         @container (width > 10px) and scroll-state(stuck: none) { span { height: 1px } } \
         @container scroll-state(not (stuck)) { span::before { content: ''; order: 1 } }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("div", Some(0), &[("class", "both")]),
        ("div", Some(1), &[("class", "state")]),
        ("div", Some(2), &[]),
        ("span", Some(3), &[]),
        ("div", Some(1), &[("class", "state rl")]),
        ("span", Some(5), &[]),
        ("span", Some(0), &[]),
    ]);
    let styles =
        |page: &mut Page, span: usize| ["color", "top", "left", "right", "bottom", "width", "height"].map(|name| page.value(ids[span], name)).join(" ");
    page.dom.sizes.insert(ids[1].as_u64(), (100.0, 50.0));
    page.engine.containers_changed(&page.dom);
    let still = "rgb(0, 0, 0) auto auto auto auto auto 1px";
    assert_eq!([styles(&mut page, 4), styles(&mut page, 6)], [still, still], "the size and the state are those of one container");
    assert_eq!(styles(&mut page, 7), "rgb(0, 0, 0) auto auto auto auto auto auto", "no container at all");

    let edges = |top, right, bottom, left| crate::Edges { top, right, bottom, left };
    let state = crate::ScrollState { stuck: edges(true, false, false, false), snapped: [true, true], ..Default::default() };
    page.dom.states.insert(ids[2].as_u64(), state);
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(styles(&mut page, 4), "rgb(0, 128, 0) auto auto 1px auto 1px 1px");
    assert_eq!(styles(&mut page, 6), still);
    assert!(!page.engine.containers_changed(&page.dom), "nothing moved");

    let state = crate::ScrollState {
        stuck: edges(false, false, false, true),
        scrollable: edges(true, false, false, false),
        scrolled: edges(false, true, false, false),
        ..Default::default()
    };
    page.dom.states.insert(ids[5].as_u64(), state);
    page.dom.states.insert(ids[2].as_u64(), Default::default());
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(styles(&mut page, 4), still);
    assert_eq!(styles(&mut page, 6), "rgb(0, 0, 0) 1px 1px auto 1px auto 1px", "sides are those of the container's writing mode");
    page.set_attr(ids[5], "class", Some("state"));
    assert_eq!(styles(&mut page, 6), "rgb(0, 0, 0) auto auto auto 1px auto 1px", "and follow it");
}

#[test]
fn container_sizes_count_only_where_size_containment_applies() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block; container-type: inline-size } .inline { display: inline } .table { display: table } \
         .cell { display: table-cell } .contents { display: contents } .zoomed { zoom: 2 } \
         @container (width = 400px) { span { color: green } } \
         @container not (width = 400px) { span { background-color: red } } \
         span { width: 10cqw }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("div", Some(0), &[("class", "inline")]),
        ("span", Some(1), &[]),
        ("div", Some(0), &[("class", "table")]),
        ("span", Some(3), &[]),
        ("div", Some(0), &[("class", "cell")]),
        ("span", Some(5), &[]),
        ("div", Some(0), &[("class", "contents")]),
        ("span", Some(7), &[]),
        ("div", Some(0), &[("class", "zoomed")]),
        ("span", Some(9), &[]),
    ]);
    for container in [ids[1], ids[3], ids[5], ids[7]] {
        page.dom.sizes.insert(container.as_u64(), (400.0, 50.0));
    }
    page.dom.sizes.insert(ids[9].as_u64(), (800.0, 50.0));
    page.engine.containers_changed(&page.dom);
    for span in [ids[2], ids[4], ids[6], ids[8]] {
        assert_eq!(page.value(span, "color"), "rgb(0, 0, 0)");
        assert_eq!(page.value(span, "background-color"), "rgba(0, 0, 0, 0)");
    }
    assert_eq!(page.value(ids[10], "color"), "rgb(0, 128, 0)");
    assert_eq!(page.value(ids[10], "width"), "40px");
}

#[test]
fn a_container_query_with_an_unknown_part_never_applies() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .c { container-type: size } \
         @container ((width) or (unknown)) { span { color: red } } \
         @container (not (unknown)) { span { background-color: red } } \
         @container ((width) and (not (height))) { span { order: 1 } }",
    );
    let ids = page.tree(&[("div", None, &[("class", "c")]), ("span", Some(0), &[])]);
    page.dom.sizes.insert(ids[0].as_u64(), (1.0, 0.0));
    page.engine.containers_changed(&page.dom);
    assert_eq!(page.value(ids[1], "order"), "1");
    assert_eq!(page.value(ids[1], "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(ids[1], "background-color"), "rgba(0, 0, 0, 0)");
}

#[test]
fn container_units_use_the_nearest_container_per_axis() {
    let mut page = Page::new();
    page.engine.set_device(crate::Device { width: 1200.0, height: 900.0, ..crate::Device::default() });
    page.sheet(
        "div { display: block } .outer { container-type: size } .card { container-type: inline-size } \
         span { width: 10cqi; height: 10cqb; margin-left: 10cqw; margin-right: 10cqh; padding-left: 10cqmin; padding-right: 10cqmax } \
         .card::before { content: 'x'; width: 10cqw }",
    );
    let ids = page.tree(&[("div", None, &[("class", "outer")]), ("div", Some(0), &[("class", "card")]), ("span", Some(1), &[]), ("span", Some(0), &[])]);
    let (outer, card, inner, plain) = (ids[0], ids[1], ids[2], ids[3]);
    assert_eq!(page.value(inner, "width"), "120px");
    assert_eq!(page.value(inner, "height"), "90px");
    page.dom.sizes.insert(outer.as_u64(), (1000.0, 800.0));
    page.dom.sizes.insert(card.as_u64(), (500.0, 200.0));
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(page.value(inner, "width"), "50px");
    assert_eq!(page.value(inner, "height"), "80px");
    assert_eq!(page.value(inner, "margin-left"), "50px");
    assert_eq!(page.value(inner, "margin-right"), "80px");
    assert_eq!(page.value(inner, "padding-left"), "50px");
    assert_eq!(page.value(inner, "padding-right"), "80px");
    assert_eq!(page.value(plain, "width"), "100px");
    let before = page.engine.pseudo_style(card, crate::Pseudo::Before).unwrap();
    assert_eq!(before.value("width").as_deref(), Some("50px"));
    page.dom.sizes.insert(card.as_u64(), (300.0, 200.0));
    assert!(page.engine.containers_changed(&page.dom));
    assert_eq!(page.value(inner, "width"), "30px");
}

#[test]
fn restyles_report_what_changed_and_how_far() {
    use crate::properties::Affects;
    let mut page = Page::new();
    page.sheet(
        ".big { width: 10px } .red { color: red } .zoomed { zoom: 2 } .gone { display: none } \
         .passive { pointer-events: none } .meta { --flag: 1 }",
    );
    let ids = page.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("span", Some(1), &[])]);
    let (div, p, span) = (ids[0], ids[1], ids[2]);
    page.value(div, "color");
    let changes = |page: &mut Page| {
        page.engine.restyle(&page.dom);
        let (list, complete) = page.engine.take_changes();
        assert!(complete);
        let mut out: Vec<(NodeId, Option<crate::Pseudo>, Affects)> = list.into_iter().map(|c| (c.node, c.pseudo, c.impact)).collect();
        out.sort_by_key(|(n, p, _)| (n.as_u64(), p.map(|p| p.index())));
        out
    };
    assert!(changes(&mut page).len() >= 3);
    assert!(changes(&mut page).is_empty());
    page.set_attr(span, "class", Some("passive"));
    assert_eq!(changes(&mut page), vec![(span, None, Affects::Nothing)]);
    assert_eq!(page.value(span, "pointer-events"), "none");
    page.set_attr(span, "class", Some("passive meta"));
    assert_eq!(changes(&mut page), vec![(span, None, Affects::Nothing)]);
    assert_eq!(page.value(span, "--flag"), "1");
    page.set_attr(p, "class", Some("red"));
    assert_eq!(changes(&mut page), vec![(p, None, Affects::Repaint), (span, None, Affects::Repaint)]);
    page.set_attr(p, "class", Some("red big"));
    assert_eq!(changes(&mut page), vec![(p, None, Affects::Layout)]);
    page.set_attr(div, "class", Some("zoomed"));
    let zoomed = changes(&mut page);
    assert!(zoomed.contains(&(p, None, Affects::Layout)), "{zoomed:?}");
    assert!(zoomed.contains(&(span, None, Affects::Layout)), "{zoomed:?}");
    page.set_attr(p, "class", Some("gone"));
    assert_eq!(changes(&mut page), vec![(p, None, Affects::Rebuild)]);
}

#[test]
fn a_filter_makes_every_element_but_the_root_the_containing_block_of_fixed_boxes() {
    let mut page = Page::new();
    page.sheet(
        ".filter { filter: blur(1px) } .backdrop { backdrop-filter: blur(1px) } .will { will-change: filter } \
         .turned { rotate: 1deg } .moves { will-change: transform } .goes { offset-path: ray(0deg) } \
         @keyframes blur { to { filter: blur(1px) } } @keyframes grow { to { scale: 2 } } \
         .blurs { animation: blur 9s } .grows { animation: grow 9s }",
    );
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
    page.engine.set_time(0.0);
    let filters = ["filter", "backdrop", "will", "blurs"].map(|class| (class, false));
    let others = ["turned", "moves", "goes", "grows"].map(|class| (class, true));
    for (class, on_the_root) in filters.into_iter().chain(others).chain([("", false)]) {
        for &id in &ids {
            page.set_attr(id, "class", Some(class));
        }
        page.engine.restyle(&page.dom);
        let holds = ids.iter().map(|&id| page.engine.style(id).unwrap().establishes_fixed_containing_block()).collect::<Vec<_>>();
        assert_eq!(holds, [on_the_root, !class.is_empty()], "{class}");
    }
}

#[test]
fn an_offset_path_with_a_url_takes_a_box() {
    let mut page = Page::new();
    let cases = [
        ("url(\"#a\")", "url(\"#a\")"),
        ("url(\"#a\") padding-box", "url(\"#a\") padding-box"),
        ("view-box url(\"#a\")", "url(\"#a\") view-box"),
        ("url(\"#a\") border-box", "url(\"#a\")"),
        ("url(\"#a\") margin-box", "none"),
        ("url(\"#a\") url(\"#b\")", "none"),
        ("content-box url(\"#a\") fill-box", "none"),
    ];
    let sheet = cases.iter().enumerate().map(|(n, (given, _))| format!(".c{n} {{ offset-path: {given} }}"));
    page.sheet(&sheet.collect::<String>());
    let ids = page.tree(&[("div", None, &[])]);
    for (n, (given, expected)) in cases.into_iter().enumerate() {
        page.set_attr(ids[0], "class", Some(&format!("c{n}")));
        page.engine.restyle(&page.dom);
        assert_eq!(page.engine.style(ids[0]).unwrap().value("offset-path").as_deref(), Some(expected), "{given}");
    }
}

#[test]
fn a_gradient_around_the_center_leaves_that_out() {
    for (given, expected) in [
        ("radial-gradient(ellipse farthest-corner at center, blue, green)", "radial-gradient(blue, green)"),
        ("radial-gradient(circle at 50% center, blue, green)", "radial-gradient(circle, blue, green)"),
        ("radial-gradient(at center top, blue, green)", "radial-gradient(at center top, blue, green)"),
        ("radial-gradient(at 50px center, blue, green)", "radial-gradient(at 50px center, blue, green)"),
        ("conic-gradient(from 10deg at 50% 50%, blue, green)", "conic-gradient(from 10deg, blue, green)"),
    ] {
        let block = crate::properties::DeclarationBlock::parse(&format!("background-image: {given}"));
        assert_eq!(block.property_value("background-image"), expected);
    }
}

#[test]
fn skipped_contents_are_contained_and_rebuild_the_boxes() {
    use crate::properties::Affects;
    use crate::values::effects::ContainFlags;
    let mut page = Page::new();
    page.sheet(
        ".auto { content-visibility: auto } .hidden { content-visibility: hidden } .part { contain: inline-size paint } \
         .part.hidden { contain: inline-size } .contents { display: contents } .table-row { display: table-row } \
         .table-row-group { display: table-row-group } .ruby-text { display: ruby-text }",
    );
    let ids = page.tree(&[("div", None, &[]), ("p", Some(0), &[])]);
    let none = ContainFlags { layout: false, style: false, paint: false, size: false, inline_size: false };
    let skipped = ContainFlags { layout: true, style: true, paint: true, ..none };
    for (class, flags, fixed) in [
        ("", none, false),
        ("part", ContainFlags { paint: true, inline_size: true, ..none }, true),
        ("auto", skipped, true),
        ("hidden", ContainFlags { size: true, ..skipped }, true),
        ("part hidden", ContainFlags { size: true, ..skipped }, true),
    ] {
        page.set_attr(ids[0], "class", Some(class));
        page.engine.restyle(&page.dom);
        let style = page.engine.style(ids[0]).unwrap();
        assert_eq!(style.containment(), flags, "{class}");
        assert_eq!(style.establishes_fixed_containing_block(), fixed, "{class}");
    }
    for display in ["contents", "table-row", "table-row-group", "ruby-text"] {
        page.set_attr(ids[1], "class", Some(&format!("part auto {display}")));
        page.engine.restyle(&page.dom);
        let style = page.engine.style(ids[1]).unwrap();
        assert_eq!(style.containment(), ContainFlags { style: display != "contents", ..none }, "{display}");
        assert!(!style.establishes_fixed_containing_block(), "{display}");
    }
    page.engine.take_changes();
    page.set_attr(ids[0], "class", Some("part"));
    page.engine.restyle(&page.dom);
    let (list, _) = page.engine.take_changes();
    assert_eq!(list.iter().map(|c| c.impact).max(), Some(Affects::Rebuild));
}

#[test]
fn a_full_recompute_that_changes_nothing_keeps_every_style() {
    let mut page = Page::new();
    page.sheet(
        ":root { --a: 1; --b: 2 } body { --c: 3px } .w { --d: 4; color: var(--a) } p::before { content: 'x'; color: var(--d) } \
         span { margin-left: var(--c) }",
    );
    let ids = page.tree(&[
        ("html", None, &[]),
        ("body", Some(0), &[]),
        ("div", Some(1), &[("class", "w")]),
        ("p", Some(2), &[]),
        ("span", Some(3), &[]),
        ("span", Some(2), &[]),
    ]);
    page.value(ids[4], "color");
    page.engine.take_changes();
    let styles: Vec<_> = ids.iter().map(|id| page.engine.style(*id).unwrap()).collect();
    let before = page.engine.pseudo_style(ids[3], crate::Pseudo::Before).unwrap();
    let full = page.engine.restyle_stats().full;
    page.engine.set_base_url(Some("https://a.test/"));
    page.engine.restyle(&page.dom);
    assert_eq!(page.engine.restyle_stats().full, full + 1);
    assert!(page.engine.take_changes().0.is_empty());
    for (id, old) in ids.iter().zip(&styles) {
        assert!(std::sync::Arc::ptr_eq(old, &page.engine.style(*id).unwrap()), "{id:?} got a new style");
    }
    assert!(std::sync::Arc::ptr_eq(&before, &page.engine.pseudo_style(ids[3], crate::Pseudo::Before).unwrap()));
    page.set_attr(ids[2], "class", None);
    page.engine.set_base_url(Some("https://b.test/"));
    assert_eq!(page.value(ids[3], "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(ids[4], "margin-left"), "3px");
    assert!(!std::sync::Arc::ptr_eq(&styles[2], &page.engine.style(ids[2]).unwrap()));
}

#[test]
fn a_root_variable_change_compares_each_pair_of_maps_once() {
    let vars: String = (0..3000).map(|i| format!("--v{i}: {i}px; ")).collect();
    growth::assert_within(std::time::Duration::from_millis(if cfg!(debug_assertions) { 800 } else { 80 }), || {
        let mut page = Page::new();
        page.sheet(&format!(".theme {{ {vars} }} .theme.alt {{ --v7: 70px }} span {{ margin-left: var(--v7) }}"));
        let mut spec: Vec<Spec> = vec![("html", None, &[("class", "theme")])];
        for i in 0..600 {
            spec.push(("div", Some(0), &[]));
            spec.push(("span", Some(1 + 2 * i), &[]));
        }
        let ids = page.tree(&spec);
        let last = *ids.last().unwrap();
        assert_eq!(page.value(last, "margin-left"), "7px");
        let (took, ()) = growth::timed(|| {
            page.set_attr(ids[0], "class", Some("theme alt"));
            assert_eq!(page.value(last, "margin-left"), "70px");
        });
        took
    });
}

#[test]
fn an_element_whose_variables_did_not_change_keeps_its_custom_property_map() {
    for full in [false, true] {
        let mut page = Page::new();
        page.sheet(".w { --a: 1px; --b: 2px; margin-left: var(--a) } .w.x { color: red } span { padding-left: var(--b) }");
        let ids = page.tree(&[("html", None, &[]), ("body", Some(0), &[]), ("div", Some(1), &[("class", "w")]), ("p", Some(2), &[]), ("span", Some(3), &[])]);
        let (div, span) = (ids[2], ids[4]);
        page.value(span, "padding-left");
        let custom = |page: &Page, id| page.engine.style(id).unwrap().custom.clone();
        let (div_map, span_map) = (custom(&page, div), custom(&page, span));
        let old_div = page.engine.style(div).unwrap();
        page.set_attr(div, "class", Some("w x"));
        if full {
            page.engine.set_random_seed(7);
        }
        assert_eq!(page.value(div, "color"), "rgb(255, 0, 0)");
        assert!(!std::sync::Arc::ptr_eq(&old_div, &page.engine.style(div).unwrap()));
        assert!(std::sync::Arc::ptr_eq(&div_map, &custom(&page, div)), "full={full}");
        assert!(std::sync::Arc::ptr_eq(&span_map, &custom(&page, span)), "full={full}");
        assert_eq!(page.value(span, "padding-left"), "2px");
        page.set_attr(div, "class", Some("x"));
        assert_eq!(page.value(span, "padding-left"), "0px");
        assert!(!std::sync::Arc::ptr_eq(&span_map, &custom(&page, span)));
    }
}

#[test]
fn a_sheet_added_with_its_setup_and_setters_that_change_nothing_do_not_restyle_the_page() {
    let mut page = Page::new();
    page.sheet("p { color: blue }");
    let ids = page.tree(&[("html", None, &[]), ("body", Some(0), &[]), ("div", Some(1), &[("class", "a")]), ("p", Some(2), &[])]);
    let (div, p) = (ids[2], ids[3]);
    page.value(p, "color");
    let full = |page: &Page| page.engine.restyle_stats().full;
    let before = full(&page);
    let setup = crate::SheetSetup { base_url: Some("https://a.test/dir/s.css"), scope_root: Some(div), tree: None, disabled: false };
    let css = ".a { background-image: url(x.png) } @scope { :scope { color: red } p { color: green } }";
    let id = page.engine.add_sheet_with(css, crate::Origin::Author, "", None, setup).unwrap();
    assert_eq!(page.value(div, "background-image"), "url(\"https://a.test/dir/x.png\")");
    assert_eq!(page.value(div, "color"), "rgb(255, 0, 0)");
    assert_eq!(page.value(p, "color"), "rgb(0, 128, 0)");
    assert_eq!(page.value(ids[1], "color"), "rgb(0, 0, 0)");
    assert_eq!(full(&page), before);
    assert!(page.engine.set_sheet_base_url(id, Some("https://a.test/dir/s.css")));
    assert!(page.engine.set_sheet_scope_root(id, Some(div)));
    assert!(page.engine.set_sheet_disabled(id, false));
    page.value(p, "color");
    assert_eq!(full(&page), before);
    page.engine.set_sheet_base_url(id, Some("https://b.test/"));
    assert_eq!(page.value(div, "background-image"), "url(\"https://b.test/x.png\")");
    page.engine.set_sheet_scope_root(id, Some(p));
    assert_eq!(page.value(div, "color"), "rgb(0, 0, 0)");
    assert_eq!(page.value(p, "color"), "rgb(255, 0, 0)");
    let off = crate::SheetSetup { disabled: true, ..crate::SheetSetup::default() };
    let hidden = page.engine.add_sheet_with("div { color: purple }", crate::Origin::Author, "", None, off).unwrap();
    assert_eq!(page.value(div, "color"), "rgb(0, 0, 0)");
    page.engine.set_sheet_disabled(hidden, false);
    assert_eq!(page.value(div, "color"), "rgb(128, 0, 128)");
    page.assert_clean();
}

#[test]
fn becoming_a_containing_block_is_layout() {
    use crate::properties::Affects;
    let mut page = Page::new();
    page.sheet(".t { transform: rotate(1deg) } .t2 { transform: rotate(2deg) } .f { filter: blur(1px) } .w { will-change: position } .o { opacity: 0.5 }");
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
    let div = ids[1];
    page.value(div, "color");
    let impact = |page: &mut Page, class: &str| {
        page.set_attr(div, "class", Some(class));
        page.engine.restyle(&page.dom);
        let (list, _) = page.engine.take_changes();
        list.iter().find(|c| c.node == div && c.pseudo.is_none()).map(|c| c.impact)
    };
    impact(&mut page, "o");
    assert_eq!(impact(&mut page, "t"), Some(Affects::Layout));
    assert_eq!(impact(&mut page, "t2"), Some(Affects::Stacking));
    assert_eq!(impact(&mut page, "f"), Some(Affects::Stacking));
    assert_eq!(impact(&mut page, "w"), Some(Affects::Layout));
    assert_eq!(impact(&mut page, "o"), Some(Affects::Layout));
}

#[test]
fn an_animation_layers_its_element_from_its_delay_to_its_end() {
    use crate::properties::Affects;
    let mut page = Page::new();
    page.sheet(
        "@keyframes grow { from, to { scale: 1 } } @keyframes tint { to { color: red } } @keyframes fade { from { opacity: 1 } }
         .grow { animation: grow 100ms 100ms } .kept { animation: grow 100ms both } .tint { animation: tint 100ms } .fade { animation: fade 100ms }
         .slow { transition: opacity 100ms 100ms } .slow.on { opacity: 0.5 }",
    );
    let ids = page.tree(&[("div", None, &[])]);
    let div = ids[0];
    page.engine.set_time(0.0);
    page.value(div, "color");
    page.engine.take_changes();
    let mut at = |class: &str, time: f64| {
        page.set_attr(div, "class", Some(class));
        page.engine.set_time(time);
        page.engine.restyle(&page.dom);
        let (list, _) = page.engine.take_changes();
        let impact = list.iter().find(|c| c.node == div && c.pseudo.is_none()).map(|c| c.impact);
        let style = page.engine.style(div).unwrap();
        (style.animates.stacking_context, style.establishes_fixed_containing_block(), impact)
    };
    assert_eq!(at("grow", 0.0), (true, true, Some(Affects::Layout)));
    assert_eq!(at("grow", 150.0), (true, true, Some(Affects::Stacking)));
    assert_eq!(at("grow", 250.0), (false, false, Some(Affects::Layout)));
    assert_eq!(at("kept", 300.0), (true, true, Some(Affects::Layout)));
    assert!(at("kept", 900.0).0);
    assert_eq!((at("tint", 900.0).0, at("fade", 900.0).0), (false, true));
    assert!(!at("slow", 1000.0).0);
    assert!(at("slow on", 1000.0).0);
    assert!(!at("slow on", 1200.0).0);
    page.assert_clean();
}

#[test]
fn a_size_container_is_not_a_containing_block() {
    let mut page = Page::new();
    page.sheet(".s { container-type: size } .i { container-type: inline-size } .l { contain: layout } .p { contain: paint } .t { transform: rotate(1deg) } .d { transform-style: preserve-3d }");
    let ids = page.tree(&[("div", None, &[])]);
    let div = ids[0];
    let mut claims = |class: &str| {
        page.set_attr(div, "class", Some(class));
        page.engine.restyle(&page.dom);
        page.engine.style(div).map(|s| s.establishes_fixed_containing_block())
    };
    assert_eq!(claims("s"), Some(false));
    assert_eq!(claims("i"), Some(false));
    assert_eq!(claims("l"), Some(true));
    assert_eq!(claims("p"), Some(true));
    assert_eq!(claims("t"), Some(true));
    assert_eq!(claims("d"), Some(true));
}

#[test]
fn display_before_blockification_is_kept_and_its_change_rebuilds() {
    use crate::properties::Affects;
    use crate::values::display::Display;
    let mut page = Page::new();
    page.sheet("div { position: absolute; display: inline } div.b { display: block }");
    let ids = page.tree(&[("div", None, &[])]);
    let div = ids[0];
    assert_eq!(page.value(div, "display"), "block");
    assert_eq!(page.engine.style(div).unwrap().original_display, Display::INLINE);
    page.engine.take_changes();
    page.set_attr(div, "class", Some("b"));
    page.engine.restyle(&page.dom);
    let (list, _) = page.engine.take_changes();
    assert_eq!(list.iter().find(|c| c.node == div).map(|c| c.impact), Some(Affects::Rebuild));
    assert_eq!(page.engine.style(div).unwrap().original_display, Display::BLOCK);
}

#[test]
fn important_right_after_a_function_or_block() {
    let mut page = Page::new();
    page.sheet(
        "div { clip:rect(1px, 1px, 1px, 1px)!important; transform:rotate(1deg)!important; width:calc(1px + 2px)!important; \
         color:rgb(1, 2, 3)!important; margin-top:var(--x, 3px)!important; --y:f(1)!important; grid-template-areas:\"a\"!important } \
         div { clip: auto; transform: none; width: 5px; color: red; margin-top: 0; --y: g; grid-template-areas: none }",
    );
    let ids = page.tree(&[("div", None, &[])]);
    let div = ids[0];
    assert_eq!(page.value(div, "clip"), "rect(1px, 1px, 1px, 1px)");
    assert_eq!(page.value(div, "transform"), "rotate(1deg)");
    assert_eq!(page.value(div, "width"), "3px");
    assert_eq!(page.value(div, "color"), "rgb(1, 2, 3)");
    assert_eq!(page.value(div, "margin-top"), "3px");
    assert_eq!(page.value(div, "--y"), "f(1)");
    assert_eq!(page.value(div, "grid-template-areas"), "\"a\"");
}

#[test]
fn container_queries_are_charged_to_the_match_budget() {
    let mut page = Page::new();
    let depth = 3000;
    let rules = 3000;
    let mut css = String::from("html { container: c / size } ");
    for i in 0..rules {
        css.push_str(&format!("@container x (width > 1px), y (height > 1px), c (inline-size > 1px) {{ #deep {{ order: {i} }} }} "));
    }
    page.sheet(&css);
    let mut spec: Vec<Spec> = vec![("html", None, &[])];
    for i in 0..depth {
        spec.push(("div", Some(i), &[]));
    }
    spec.push(("span", Some(depth), &[("id", "deep")]));
    let ids = page.tree(&spec);
    page.dom.sizes.insert(ids[0].as_u64(), (800.0, 600.0));
    page.value(ids[0], "order");
    page.engine.containers_changed(&page.dom);
    let order: i32 = page.value(ids[depth + 1], "order").parse().unwrap();
    assert!(order < rules - 1, "every query walked {depth} ancestors without running out: order {order}");
    assert!(order > 0, "no query was answered: order {order}");
    assert_eq!(page.value(ids[depth], "order"), "0");
}

#[test]
fn overflow_wrapping_and_will_change_need_layout() {
    use crate::properties::{Affects, LonghandId};
    for longhand in
        [LonghandId::OverflowX, LonghandId::OverflowY, LonghandId::OverflowBlock, LonghandId::OverflowInline, LonghandId::OverflowWrap, LonghandId::WillChange]
    {
        assert_eq!(longhand.affects(), Affects::Layout, "{longhand:?}");
    }
    assert_eq!(LonghandId::BoxShadow.affects(), Affects::Overflow);
}

#[test]
fn viewport_inline_and_block_units_follow_the_elements_writing_mode() {
    let mut page = Page::new();
    page.engine.set_device(crate::Device { width: 1200.0, height: 900.0, ..crate::Device::default() });
    page.sheet(
        "div { display: block } .v { writing-mode: vertical-lr } \
         span { width: 1vi; height: 1vb; font-size: 1svi } .late { font-size: 1vb; writing-mode: vertical-rl }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("span", Some(0), &[]),
        ("div", Some(0), &[("class", "v")]),
        ("span", Some(2), &[]),
        ("span", Some(2), &[("class", "late")]),
    ]);
    let (horizontal, vertical, late) = (ids[1], ids[3], ids[4]);
    assert_eq!(page.value(horizontal, "width"), "12px");
    assert_eq!(page.value(horizontal, "height"), "9px");
    assert_eq!(page.value(horizontal, "font-size"), "12px");
    assert_eq!(page.value(vertical, "width"), "9px");
    assert_eq!(page.value(vertical, "height"), "12px");
    assert_eq!(page.value(vertical, "font-size"), "9px");
    assert_eq!(page.value(late, "font-size"), "12px");
}

#[test]
fn inline_boxes_in_another_writing_mode_become_inline_blocks() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } span { display: inline } table { display: table } tr { display: table-row } td { display: table-cell } \
         .v { writing-mode: vertical-rl } .s { writing-mode: sideways-rl } .c { display: contents }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("span", Some(0), &[("class", "v")]),
        ("span", Some(0), &[]),
        ("div", Some(0), &[("class", "v")]),
        ("span", Some(3), &[]),
        ("span", Some(3), &[("class", "s")]),
        ("span", Some(0), &[("class", "v c")]),
        ("span", Some(6), &[]),
        ("table", Some(0), &[]),
        ("tr", Some(8), &[]),
        ("td", Some(9), &[("class", "v")]),
    ]);
    let display = |page: &mut Page, i: usize| page.value(ids[i], "display");
    assert_eq!(display(&mut page, 1), "inline-block");
    assert_eq!(display(&mut page, 2), "inline");
    assert_eq!(display(&mut page, 3), "block");
    assert_eq!(display(&mut page, 4), "inline");
    assert_eq!(display(&mut page, 5), "inline-block");
    assert_eq!(display(&mut page, 6), "contents");
    assert_eq!(display(&mut page, 7), "inline-block");
    assert_eq!(display(&mut page, 10), "table-cell");
}

#[test]
fn used_transforms_resolve_against_the_box_like_chrome() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .a { transform: translateZ(0) } .b { transform: translateX(50%) } .c { transform: rotate(45deg) } \
         .d { transform: perspective(100px) } .e { transform: translate3d(1px, 2px, 3px) }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
    ]);
    page.value(ids[0], "display");
    let used = |i: usize| page.engine.style(ids[i]).unwrap().groups.transform().used_css(100.0, 50.0);
    assert_eq!(used(0), None);
    assert_eq!(used(1).as_deref(), Some("matrix(1, 0, 0, 1, 0, 0)"));
    assert_eq!(used(2).as_deref(), Some("matrix(1, 0, 0, 1, 50, 0)"));
    assert_eq!(used(3).as_deref(), Some("matrix(0.707107, 0.707107, -0.707107, 0.707107, 0, 0)"));
    assert_eq!(used(4).as_deref(), Some("matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -0.01, 0, 0, 0, 1)"));
    assert_eq!(used(5).as_deref(), Some("matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 1, 2, 3, 1)"));
}

#[test]
fn quarter_turns_are_exact_like_chrome() {
    let mut page = Page::new();
    page.sheet(
        "div { display: block } .a { transform: rotate(-90deg) } .b { transform: rotate(180deg) } .c { transform: rotate(450deg) } \
         .d { transform: rotateX(90deg) } .e { transform: rotate(30deg) } .f { transform: rotate3d(1, 1, 0, 90deg) }",
    );
    let ids = page.tree(&[
        ("div", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
        ("div", Some(0), &[("class", "f")]),
    ]);
    page.value(ids[0], "display");
    let used = |i: usize| page.engine.style(ids[i]).unwrap().groups.transform().used_css(10.0, 10.0);
    assert_eq!(used(1).as_deref(), Some("matrix(0, -1, 1, 0, 0, 0)"));
    assert_eq!(used(2).as_deref(), Some("matrix(-1, 0, 0, -1, 0, 0)"));
    assert_eq!(used(3).as_deref(), Some("matrix(0, 1, -1, 0, 0, 0)"));
    assert_eq!(used(4).as_deref(), Some("matrix3d(1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1)"));
    assert_eq!(used(5).as_deref(), Some("matrix(0.866025, 0.5, -0.5, 0.866025, 0, 0)"));
    assert_eq!(used(6).as_deref(), Some("matrix3d(0.5, 0.5, -0.707107, 0, 0.5, 0.5, 0.707107, 0, 0.707107, -0.707107, 0, 0, 0, 0, 0, 1)"));
}

#[test]
fn outline_width_stays_with_outline_style_none() {
    let mut page = Page::new();
    page.sheet("div { display: block } .t { outline: thick none }");
    let ids = page.tree(&[("div", None, &[]), ("div", Some(0), &[("class", "t")])]);
    assert_eq!(page.value(ids[0], "outline-width"), "3px");
    assert_eq!(page.value(ids[1], "outline-width"), "5px");
}

#[test]
fn webkit_box_with_a_vertical_line_clamp_computes_to_a_block_container() {
    let mut page = Page::new();
    page.sheet(
        ".a { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3 } \
         .b { display: -webkit-inline-box; -webkit-box-orient: vertical; line-clamp: 2 } \
         .c { display: -webkit-box; -webkit-line-clamp: 3 } \
         .d { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: none } \
         .e { display: -webkit-flex; -webkit-box-orient: vertical; -webkit-line-clamp: 3 } \
         .f { display: -webkit-inline-flex } \
         .g { display: -webkit-inline-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; float: left }",
    );
    let ids = page.tree(&[
        ("body", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
        ("div", Some(0), &[("class", "f")]),
        ("div", Some(0), &[("class", "g")]),
    ]);
    let ids = &ids[1..];
    let got: Vec<String> = ids.iter().map(|id| page.value(*id, "display")).collect();
    assert_eq!(got, ["flow-root", "inline-block", "-webkit-box", "-webkit-box", "flex", "inline-flex", "block"]);
    assert_eq!(page.value(ids[0], "-webkit-box-orient"), "vertical");
    assert_eq!(page.value(ids[2], "-webkit-box-orient"), "horizontal");
    let mut legacy = Vec::new();
    for id in ids {
        let original = page.engine.style(*id).unwrap().original_display;
        legacy.push(matches!(original, crate::values::display::Display::Pair { inside: crate::values::display::Inside::WebkitBox, .. }));
    }
    assert_eq!(legacy, [true, true, true, true, false, false, true]);
}

#[test]
fn display_math_computes_to_flow_outside_mathml_elements() {
    let mut page = Page::new();
    page.sheet(".m { display: math } .b { display: block math } .c { display: contents } b { float: left } p::before { content: ''; display: inline math }");
    let body = page.element("body");
    page.set_root(Some(body));
    let div = page.element("div");
    let block = page.element("div");
    let svg = page.element_ns(SVG, "svg");
    let math = page.element_ns(crate::engine::MATHML_NAMESPACE, "math");
    let mrow = page.element_ns(crate::engine::MATHML_NAMESPACE, "mrow");
    let bold = page.element("b");
    let gone = page.element_ns(crate::engine::MATHML_NAMESPACE, "mrow");
    let p = page.element("p");
    for (id, class) in [(div, "m"), (block, "b"), (svg, "m"), (math, "b"), (mrow, "m"), (gone, "c")] {
        page.set_attr(id, "class", Some(class));
    }
    for id in [div, block, svg, math, p] {
        page.append(body, id);
    }
    page.append(math, mrow);
    page.append(mrow, bold);
    page.append(math, gone);
    page.engine.restyle(&page.dom);
    let got: Vec<String> = [div, block, svg, math, mrow, bold, gone].iter().map(|id| page.value(*id, "display")).collect();
    assert_eq!(got, ["inline", "block", "inline", "block math", "block math", "block", "none"]);
    assert_eq!(page.value(bold, "float"), "none");
    assert_eq!(page.engine.pseudo_computed_value(&page.dom, p, crate::Pseudo::Before, "display").as_deref(), Some("inline"));
}

#[test]
fn svg1_writing_mode_keywords_are_aliases() {
    let mut page = Page::new();
    page.sheet(".tb { writing-mode: tb } .tbrl { writing-mode: TB-RL } .lr { writing-mode: vertical-lr; writing-mode: lr-tb } .rl { writing-mode: rl }");
    let ids = page.tree(&[
        ("body", None, &[]),
        ("div", Some(0), &[("class", "tb")]),
        ("div", Some(0), &[("class", "tbrl")]),
        ("div", Some(0), &[("class", "lr")]),
        ("div", Some(0), &[("class", "rl")]),
    ]);
    let got: Vec<String> = ids[1..].iter().map(|id| page.value(*id, "writing-mode")).collect();
    assert_eq!(got, ["vertical-rl", "vertical-rl", "horizontal-tb", "horizontal-tb"]);
}

#[test]
fn svg1_baseline_keywords_are_aliases() {
    let mut page = Page::new();
    page.sheet(
        ".a { dominant-baseline: text-before-edge; alignment-baseline: before-edge } \
         .b { dominant-baseline: after-edge; alignment-baseline: Text-After-Edge }",
    );
    let ids = page.tree(&[("body", None, &[]), ("div", Some(0), &[("class", "a")]), ("div", Some(0), &[("class", "b")])]);
    let mut got = |id| ["dominant-baseline", "alignment-baseline"].map(|name| page.value(id, name));
    assert_eq!(got(ids[1]), ["text-top", "text-top"]);
    assert_eq!(got(ids[2]), ["text-bottom", "text-bottom"]);
}

#[test]
fn the_middle_of_a_box_can_be_on_the_baseline() {
    let mut page = Page::new();
    page.sheet(
        ".a { vertical-align: -webkit-baseline-middle } \
         .b { vertical-align: super; vertical-align: -webkit-Baseline-Middle 3px }",
    );
    let ids = page.tree(&[("body", None, &[]), ("i", Some(0), &[("class", "a")]), ("i", Some(0), &[("class", "b")])]);
    let mut got = |id| ["vertical-align", "alignment-baseline"].map(|name| page.value(id, name));
    assert_eq!(got(ids[0]), ["baseline", "baseline"]);
    assert_eq!(got(ids[1]), ["-webkit-baseline-middle", "-webkit-baseline-middle"]);
    assert_eq!(got(ids[2]), ["-webkit-baseline-middle 3px", "-webkit-baseline-middle"]);
}

#[test]
fn min_max_and_clamp_order_negative_zero_below_zero() {
    let mut page = Page::new();
    page.sheet(
        ".a { order: clamp(-1, 1 / sign(min(-0, 0)), 1) } .b { order: clamp(-1, 1 / sign(max(0, -0)), 1) } \
         .c { order: clamp(-1, 1 / sign(clamp(-0, 0, 0)), 1) } .d { order: clamp(-1, 1 / sign(clamp(-0, 1, 0)), 1) } \
         .e { order: clamp(-1, 1 / sign(min(0, -0)), 1) } .f { order: clamp(-1, 1 / sign(max(-0, 0)), 1) }",
    );
    let ids = page.tree(&[
        ("body", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
        ("div", Some(0), &[("class", "f")]),
    ]);
    let got: Vec<String> = ids[1..].iter().map(|id| page.value(*id, "order")).collect();
    assert_eq!(got, ["-1", "1", "1", "1", "-1", "1"]);
}

#[test]
fn grid_repeat_counts_take_calc_and_round_at_computed_time() {
    let mut page = Page::new();
    page.sheet(
        ".a { grid-template-rows: repeat(calc(10.1), 10px) } .b { grid-template-columns: repeat(calc(1 + 3 * sign(100em - 1px)), 150px) } \
         .c { grid-template-rows: repeat(calc(-5), [a] 1px) } .d { grid-template-columns: subgrid repeat(calc(1.6), [x]) } \
         .e { grid-template-rows: repeat(calc(1e9), 1px) }",
    );
    let ids = page.tree(&[
        ("body", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
    ]);
    assert_eq!(page.value(ids[1], "grid-template-rows"), "repeat(10, 10px)");
    assert_eq!(page.value(ids[2], "grid-template-columns"), "repeat(4, 150px)");
    assert_eq!(page.value(ids[3], "grid-template-rows"), "repeat(1, [a] 1px)");
    assert_eq!(page.value(ids[4], "grid-template-columns"), "subgrid repeat(2, [x])");
    assert_eq!(page.value(ids[5], "grid-template-rows"), "repeat(10000, 1px)");
    let block = crate::properties::block::DeclarationBlock::parse("grid-template-rows: repeat(calc(10.1), 10px)");
    assert_eq!(block.property_value("grid-template-rows"), "repeat(calc(10.1), 10px)");
}

#[test]
fn grid_lanes_are_a_way_to_lay_out_what_is_inside() {
    let mut page = Page::new();
    page.sheet(
        ".a { display: grid-lanes; grid-lanes: 'a b' 10% 20% row track-reverse fill-reverse } .b { display: inline-grid-lanes; grid-lanes-pack: dense } \
         .c { grid-lanes: column 'a b' } .d { grid-lanes: none } .e { display: inline grid-lanes }",
    );
    let ids = page.tree(&[
        ("body", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("span", Some(1), &[]),
        ("div", Some(1), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
    ]);
    assert_eq!(page.value(ids[1], "display"), "grid-lanes");
    assert_eq!(page.value(ids[1], "grid-template-rows"), "10% 20%");
    assert_eq!(page.value(ids[1], "grid-template-areas"), "\"a\" \"b\"");
    assert_eq!(page.value(ids[1], "grid-lanes-direction"), "row fill-reverse track-reverse");
    assert_eq!(page.value(ids[1], "grid-lanes"), "\"a b\" 10% 20% row fill-reverse track-reverse");
    assert_eq!(page.value(ids[2], "display"), "block");
    assert_eq!(page.value(ids[3], "display"), "grid-lanes");
    assert_eq!(page.value(ids[3], "grid-lanes-pack"), "dense");
    assert_eq!(page.value(ids[4], "grid-lanes"), "\"a b\" column");
    assert_eq!(page.value(ids[5], "grid-lanes"), "column");
    assert_eq!(page.value(ids[6], "display"), "inline-grid-lanes");
    let lanes = |text: &str| crate::properties::block::DeclarationBlock::parse(&format!("grid-lanes: {text}")).property_value("grid-lanes");
    assert_eq!(lanes("normal repeat(2, 1fr)"), "repeat(2, 1fr) normal");
    assert_eq!(lanes("row track-reverse fill-reverse"), "row track-reverse fill-reverse");
    for refused in ["normal track-reverse", "10px 'a' 'b'", "row 10px column", "", "10px extra", "'a b' row 1px 'c'"] {
        assert_eq!(lanes(refused), "", "{refused}");
    }
    let mixed = crate::properties::block::DeclarationBlock::parse("grid-lanes: 10px; grid-template-areas: 'a' 'b'");
    assert_eq!(mixed.property_value("grid-lanes"), "");
}

#[test]
fn fallbacks_start_after_leading_whitespace_and_comments() {
    let mut page = Page::new();
    page.sheet(
        "div { --env: env(unknown-env-name, /* comment */ 10px); --var: var(--undefined, /**/ /* x */ 10px); \
         --nested: env(unknown-env-name, env(other-unknown-env-name, 10px)) }",
    );
    let ids = page.tree(&[("div", None, &[])]);
    assert_eq!(page.value(ids[0], "--env"), "10px");
    assert_eq!(page.value(ids[0], "--var"), "10px");
    assert_eq!(page.value(ids[0], "--nested"), "10px");
}

#[test]
fn layer_blocks_nest_inside_style_rules() {
    let mut page = Page::new();
    page.sheet(
        ".a { @layer theme, base; } @layer base, theme; \
         .a { @layer theme { & { z-index: 1 } .b { background-color: green } } } \
         @layer base { .a { z-index: 0 } .a .b { background-color: red } }",
    );
    let ids = page.tree(&[("main", None, &[]), ("div", Some(0), &[("class", "a")]), ("div", Some(1), &[("class", "b")])]);
    assert_eq!(page.value(ids[1], "z-index"), "1");
    assert_eq!(page.value(ids[2], "background-color"), "rgb(0, 128, 0)");
}

#[test]
fn keyframes_inside_scope_are_global_but_not_inside_style_rules() {
    let mut page = Page::new();
    page.sheet(
        "@scope (#nomatch) { @keyframes --a { from { color: rgb(0, 128, 0) } to { color: rgb(0, 128, 0) } } } \
         .x { @keyframes --b { from { color: rgb(255, 0, 0) } to { color: rgb(255, 0, 0) } } } \
         #one { animation: --a 1000s linear } #two { animation: --b 1000s linear }",
    );
    let ids = page.tree(&[("main", None, &[]), ("div", Some(0), &[("id", "one")]), ("div", Some(0), &[("id", "two"), ("class", "x")])]);
    page.engine.restyle(&page.dom);
    assert_eq!(page.value(ids[1], "color"), "rgb(0, 128, 0)");
    assert_eq!(page.value(ids[2], "color"), "rgb(0, 0, 0)");
}

#[test]
fn only_references_that_are_taken_make_cycles() {
    let mut page = Page::new();
    page.sheet(
        "#t7 { --varDoesExist: 5px; --varA: var(--varB); --varB: var(--varA) var(--varDoesExist,var(--varC)); --varC: var(--varB,13px) } \
         #t9 { --varA: good; --varB: very var(--varA, var(--varC)); --varC: var(--varB) } \
         #u { --x: var(--a, valid); --a: var(--y, var(--b, cycle)); --b: var(--y, var(--c, cycle)); --c: var(--y, var(--a, cycle)); --y: valid } \
         #c { --a: var(--b, x); --b: var(--a, y); --d: var(--a, z) } \
         #t5 { --varA: var(--varB); --varB: var(--varA) var(--varC); --varC: var(--varB,13px) } \
         #t6 { --varA: var(--varB); --varB: var(--varA) var(--varDoesNotExist,var(--varC)); --varC: var(--varB,13px) } \
         #s1 { --x: var(--a, valid); --a: var(--b, cycle); --b: var(--c, cycle) var(--a, cycle); --c: var(--d, cycle); --d: var(--b, cycle) } \
         #s2 { --x: var(--a, valid); --a: var(--b, cycle); --b: var(--c, cycle); --c: var(--d, cycle) var(--a, cycle); --d: var(--b, cycle) var(--y); --y: valid } \
         #s3 { --x: var(--a, valid); --a: var(--b, cycle) var(--y, valid) var(--c, cycle); --b: var(--a, cycle); --c: var(--d, cycle); --d: var(--a, cycle); --y: valid }",
    );
    let ids = page.tree(&[
        ("main", None, &[]),
        ("div", Some(0), &[("id", "t7")]),
        ("div", Some(0), &[("id", "t9")]),
        ("div", Some(0), &[("id", "u")]),
        ("div", Some(0), &[("id", "c")]),
        ("div", Some(0), &[("id", "t5")]),
        ("div", Some(0), &[("id", "t6")]),
        ("div", Some(0), &[("id", "s1")]),
        ("div", Some(0), &[("id", "s2")]),
        ("div", Some(0), &[("id", "s3")]),
    ]);
    let mut values = |id: NodeId, names: &[&str]| names.iter().map(|n| page.value(id, n)).collect::<Vec<_>>();
    assert_eq!(values(ids[1], &["--varA", "--varB", "--varC"]), ["", "", "13px"]);
    assert_eq!(values(ids[2], &["--varA", "--varB", "--varC"]), ["good", "very good", "very good"]);
    assert_eq!(values(ids[3], &["--x", "--a", "--b", "--c", "--y"]), ["valid", "valid", "valid", "valid", "valid"]);
    assert_eq!(values(ids[4], &["--a", "--b", "--d"]), ["", "", "z"]);
    assert_eq!(values(ids[5], &["--varA", "--varB", "--varC"]), ["", "", ""], "--varB takes --varC, so --varC is in the cycle");
    assert_eq!(values(ids[6], &["--varA", "--varB", "--varC"]), ["", "", "13px"], "--varB is cyclic before its fallback, which is never taken");
    for (id, rest) in [(ids[7], &["--x"][..]), (ids[8], &["--x", "--y"][..]), (ids[9], &["--x", "--y"][..])] {
        assert_eq!(values(id, &["--a", "--b", "--c", "--d"]), ["", "", "", ""], "a secondary cycle found after the first one");
        assert!(values(id, rest).iter().all(|v| v == "valid"));
    }
}

#[test]
fn line_height_numbers_take_percentages_of_the_font_size() {
    let mut page = Page::new();
    page.sheet(
        "div { font-size: 10px } .a { line-height: calc(10% / 1px) } .b { line-height: calc(10% / 10%) } \
         .c { line-height: calc(10% * 10% / 1px * 10deg / 1deg / 10px) } .d { line-height: calc(10% * 10% / 1px * 1deg / 1deg) } \
         .e { line-height: calc(1% * 100% / 10%) } .f { z-index: calc(10% / 20%) } .g { opacity: calc(10% / 20%) } .h { line-height: 1 }",
    );
    let ids = page.tree(&[
        ("main", None, &[]),
        ("div", Some(0), &[("class", "a")]),
        ("div", Some(0), &[("class", "b")]),
        ("div", Some(0), &[("class", "c")]),
        ("div", Some(0), &[("class", "d")]),
        ("div", Some(0), &[("class", "e")]),
        ("div", Some(0), &[("class", "f")]),
        ("div", Some(0), &[("class", "g")]),
        ("div", Some(0), &[("class", "h")]),
    ]);
    let one = page.value(ids[8], "line-height");
    let got: Vec<String> = ids[1..6].iter().map(|id| page.value(*id, "line-height")).collect();
    assert_eq!(got, [one.as_str(), &one, &one, "1px", "1px"]);
    assert_eq!(page.value(ids[6], "z-index"), "auto");
    assert_eq!(page.value(ids[7], "opacity"), "0.5");
    assert_eq!(crate::properties::block::DeclarationBlock::parse("line-height: calc(10% / 1px)").property_value("line-height"), "calc(10% / 1px)");
}

#[test]
fn registered_properties_used_by_font_properties_take_the_parent_font() {
    let mut page = Page::new();
    page.sheet(
        "@property --n { syntax: '<number>'; inherits: false; initial-value: 0 } \
         @property --a { syntax: '<angle>'; inherits: false; initial-value: 0deg } \
         @property --len { syntax: '<length>'; inherits: false; initial-value: 0px } \
         #c { font-size: 30px } #t, #u { font-size: 10px } \
         #t { --n: calc(1 * tan(atan2(1em, 1px))); --a: calc(1deg * tan(atan2(1em, 1px))); --len: 1em; \
              font-weight: var(--n); font-style: oblique var(--a); width: var(--len) } \
         #u { --n: calc(1 * tan(atan2(1em, 1px))); --len: 1em; width: var(--len); order: var(--n) }",
    );
    let ids = page.tree(&[("main", None, &[]), ("div", Some(0), &[("id", "c")]), ("div", Some(1), &[("id", "t")]), ("div", Some(1), &[("id", "u")])]);
    let (t, u) = (ids[2], ids[3]);
    assert_eq!(page.value(t, "--n"), "30");
    assert_eq!(page.value(t, "font-weight"), "30");
    assert_eq!(page.value(t, "--a"), "30deg");
    assert_eq!(page.value(t, "font-style"), "oblique 30deg");
    assert_eq!(page.value(t, "--len"), "10px");
    assert_eq!(page.value(t, "width"), "10px");
    assert_eq!(page.value(u, "--n"), "10");
    assert_eq!(page.value(u, "order"), "10");
}

#[test]
fn attribute_taint_only_blocks_urls_and_follows_each_substitution() {
    let mut page = Page::new();
    page.sheet(
        "@property --registered-url { syntax: '<url>'; inherits: false; initial-value: url(initial.png) } \
         #a { --x: image-set(attr(data-foo)); background-image: image-set(attr(data-foo)) } \
         #b { --image: url(\"https://x.test/404.png\"); background-image: var(attr(data-image-name type(*))); width: var(attr(data-length-name type(*))); \
              --length: 10px; --result: var(attr(data-image-name type(*))); --registered-url: var(attr(data-image-name type(*))) } \
         #c { --image: url(\"https://x.test/404.png\"); --name: attr(data-image-name type(*)); --tainted-none: attr(data-none type(*)); \
              background-image: var(--tainted-none), var(var(--name)) } \
         #d { --image: url(\"https://x.test/404.png\"); --name: --image; background-image: var(var(--name)) } \
         #e { --myname: url(\"https://x.test/404.png\"); background-image: var(ident(\"--\" attr(data-name type(*)))) } \
         #f { --tainted-none: attr(data-none type(*)); background-image: var(--tainted-none), url(\"https://x.test/ok.png\") } \
         #g { --x: attr(data-foo type(<url>)); --y: attr(data-foo type(<url> | <color>), red); --z: attr(data-foo type(<string> | <url>)) }",
    );
    let url = "https://x.test/404.png";
    let ids = page.tree(&[
        ("main", None, &[]),
        ("div", Some(0), &[("id", "a"), ("data-foo", url)]),
        ("div", Some(0), &[("id", "b"), ("data-image-name", "--image"), ("data-length-name", "--length")]),
        ("div", Some(0), &[("id", "c"), ("data-image-name", "--image"), ("data-none", "none")]),
        ("div", Some(0), &[("id", "d")]),
        ("div", Some(0), &[("id", "e"), ("data-name", "myname")]),
        ("div", Some(0), &[("id", "f"), ("data-none", "none")]),
        ("div", Some(0), &[("id", "g"), ("data-foo", "url(\"https://x.test/404.png\")")]),
    ]);
    assert_eq!(page.value(ids[1], "--x"), format!("image-set(\"{url}\")"));
    assert_eq!(page.value(ids[1], "background-image"), "none");
    assert_eq!(page.value(ids[2], "background-image"), "none");
    assert_eq!(page.value(ids[2], "width"), "10px");
    assert_eq!(page.value(ids[2], "--result"), format!("url(\"{url}\")"));
    assert!(page.value(ids[2], "--registered-url").ends_with("initial.png\")"));
    assert_eq!(page.value(ids[3], "background-image"), "none");
    assert_eq!(page.value(ids[4], "background-image"), format!("url(\"{url}\")"));
    assert_eq!(page.value(ids[5], "background-image"), "none");
    assert_eq!(page.value(ids[6], "background-image"), "none, url(\"https://x.test/ok.png\")");
    assert_eq!(page.value(ids[7], "--x"), "", "<url> is not a syntax component of attr() type()");
    assert_eq!(page.value(ids[7], "--y"), "red");
    assert_eq!(page.value(ids[7], "--z"), "");
}

#[test]
fn typed_attribute_values_substitute_what_they_contain() {
    let mut page = Page::new();
    page.sheet(
        "main { --q: 4px } \
         #a { --x: 1px; --y: attr(data-foo type(*)); font-size: attr(data-px type(*)); --len: attr(data-em type(<length>)) } \
         #b { --x: attr(data-foo type(<length>), 11px); --y: attr(data-bar type(*), 1px); --w: attr(data-css type(*)) } \
         #c { --raw: attr(non-existent raw-string); --bare: attr(non-existent); --p: 5px; --q: attr(data-wide type(*)) } \
         #d { --x: attr(data-foo type(<length>), 3px) }",
    );
    let ids = page.tree(&[
        ("main", None, &[]),
        ("div", Some(0), &[("id", "a"), ("data-foo", "var(--x, 3)"), ("data-px", "attr(data-three px)"), ("data-three", "3"), ("data-em", "3EM")]),
        (
            "div",
            Some(0),
            &[
                ("id", "b"),
                ("data-foo", "attr(data-foo type(<length>), 3px)"),
                ("data-bar", "attr(data-baz type(*), 2px)"),
                ("data-baz", "attr(data-bar type(*), 3px)"),
                ("data-css", "attr(data-css"),
            ],
        ),
        ("div", Some(0), &[("id", "c"), ("data-wide", "attr(invalid, inherit)")]),
        ("div", Some(0), &[("id", "d"), ("data-foo", "var(--x)")]),
    ]);
    assert_eq!(page.value(ids[1], "--y"), "1px");
    assert_eq!(page.value(ids[1], "font-size"), "3px");
    assert_eq!(page.value(ids[1], "--len"), "3em");
    assert_eq!(page.value(ids[2], "--x"), "11px");
    assert_eq!(page.value(ids[2], "--y"), "1px");
    assert_eq!(page.value(ids[2], "--w"), "");
    assert_eq!(page.value(ids[3], "--raw"), "");
    assert_eq!(page.value(ids[3], "--bare"), "\"\"");
    assert_eq!(page.value(ids[3], "--q"), "4px");
    assert_eq!(page.value(ids[4], "--x"), "");
}

#[test]
fn has_candidates_walking_to_the_anchor_are_not_cut_by_the_per_match_budget() {
    let mut p = Page::new();
    p.sheet("main:has(div div span) .subject { color: purple }");
    let ids = p.tree(&[("html", None, &[]), ("main", Some(0), &[]), ("div", Some(1), &[]), ("div", Some(1), &[("class", "subject")])]);
    for _ in 0..(crate::limits::MATCH_STEPS as usize) / 2 {
        let s = p.element("span");
        p.append(ids[2], s);
    }
    assert_eq!(p.value(ids[3], "color"), "rgb(0, 0, 0)");
    let div = p.element("div");
    let span = p.element("span");
    p.append(div, span);
    p.append(ids[2], div);
    assert_eq!(p.value(ids[3], "color"), "rgb(128, 0, 128)");
}

#[test]
fn documents_share_the_initial_style_of_a_device() {
    let style = |device: crate::values::Device| {
        let mut p = Page::new();
        p.engine.set_device(device);
        let ids = p.tree(&[("html", None, &[])]);
        let _ = p.value(ids[0], "color");
        p.engine.initial_style_for_tests()
    };
    let wide = crate::values::Device { width: 1234.0, ..crate::values::Device::default() };
    let (a, b) = (style(wide), style(wide));
    assert!(a.as_ref().zip(b.as_ref()).is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b)), "one computation per device");
    let dark = style(crate::values::Device { dark: true, ..wide });
    assert!(a.as_ref().zip(dark.as_ref()).is_some_and(|(a, d)| !std::sync::Arc::ptr_eq(a, d)), "another device computes its own");

    let new_device = crate::values::Device { width: 1456.0, ..wide };
    let gate = std::sync::Barrier::new(8);
    let first_styles = std::thread::scope(|scope| {
        let workers = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    style(new_device).unwrap()
                })
            })
            .collect::<Vec<_>>();
        workers.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
    });
    let cached = style(new_device).unwrap();
    assert!(first_styles.iter().all(|computed| std::sync::Arc::ptr_eq(&cached, computed)), "racing misses share the installed style");
}

mod shared_ua {
    use super::*;
    use crate::{Device, Pseudo, Shared};

    const UA: &str = "p { color: green; margin-top: 1px } \
        @media print { p { color: red } q { margin-top: 2px } } \
        @media (min-width: 500px) { @media print { q { margin-top: 3px } } p::before { content: 'w' } } \
        q:has(> b) { display: block }";

    fn shared_page(texts: &[&str]) -> (Page, Vec<NodeId>) {
        let shared = Shared::new(texts);
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[("class", "x")]), ("q", Some(0), &[]), ("b", Some(2), &[])]);
        (p, ids)
    }

    #[test]
    fn shared_type_is_send_and_sync() {
        fn sync<T: Send + Sync>() {}
        sync::<Shared>();
    }

    #[test]
    fn media_in_shared_rules_follows_the_device() {
        let (mut p, ids) = shared_page(&[UA]);
        assert!(p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "margin-top"), "0px");
        assert_eq!(p.value(ids[2], "display"), "block");
        assert!(p.engine.pseudo_style(ids[1], Pseudo::Before).is_some());
        p.engine.set_device(Device { print: true, ..Device::default() });
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[2], "margin-top"), "3px");
        p.engine.set_device(Device { print: true, width: 400.0, ..Device::default() });
        assert_eq!(p.value(ids[2], "margin-top"), "2px");
        assert!(p.engine.pseudo_style(ids[1], Pseudo::Before).is_none());
        assert!(p.engine.uses_shared_rules());
    }

    #[test]
    fn author_rules_come_after_shared_rules() {
        let (mut p, ids) = shared_page(&[UA, "q { margin-top: 5px }"]);
        p.sheet("p { margin-top: 9px } p.x { color: revert }");
        assert!(p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[1], "margin-top"), "9px");
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[2], "margin-top"), "5px");
        let added = p.sheet("q { margin-top: 6px }");
        assert_eq!(p.value(ids[2], "margin-top"), "6px");
        p.engine.remove_sheet(added);
        assert_eq!(p.value(ids[2], "margin-top"), "5px");
        assert!(p.engine.uses_shared_rules());
    }

    #[test]
    fn changing_a_shared_sheet_falls_back_to_the_document_index() {
        let (mut p, ids) = shared_page(&[UA, "q { margin-top: 5px }"]);
        let [Some(first), Some(second)] = p.engine.shared_sheets() else { panic!("two shared sheets") };
        let (first, second) = (*first, *second);
        p.engine.set_sheet_disabled(second, true);
        assert!(!p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[2], "margin-top"), "0px");
        p.engine.set_sheet_disabled(second, false);
        assert!(p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[2], "margin-top"), "5px");
        assert!(p.engine.set_sheet_text(second, "q { margin-top: 7px }"));
        assert!(!p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[2], "margin-top"), "7px");
        p.engine.remove_sheet(first);
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
        assert_eq!(p.value(ids[2], "display"), "inline");
    }

    #[test]
    fn a_user_agent_sheet_before_the_shared_ones_falls_back() {
        let (mut p, ids) = shared_page(&[UA]);
        let first = p.engine.shared_sheets()[0];
        p.engine.add_sheet("p { color: blue; margin-top: 4px }", crate::Origin::UserAgent, "", first);
        assert!(!p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "1px");
    }

    #[test]
    fn sheets_that_cannot_be_shared_are_parsed_per_document() {
        for text in [
            "@media print { @layer a { p { color: red } } } p { color: green }",
            "@media print { @keyframes k { from { opacity: 0 } } } p { color: green }",
            "@media print { @property --x { syntax: '*'; inherits: false } } p { color: green }",
            "@import 'x.css'; p { color: green }",
        ] {
            let shared = Shared::new(&[text]);
            assert!(!shared.is_prepared(), "{text}");
            let (mut p, ids) = shared_page(&[text]);
            assert!(!p.engine.uses_shared_rules());
            assert_eq!(p.value(ids[1], "color"), "rgb(0, 128, 0)", "{text}");
        }
        let many: String = (0..65).map(|i| format!("@media (min-width: {i}px) {{ p {{ order: {i} }} }}")).collect();
        assert!(!Shared::new(&[&many]).is_prepared());
        let (mut p, ids) = shared_page(&[&many]);
        assert_eq!(p.value(ids[1], "order"), "64");
        let fits: String = (0..64).map(|i| format!("@media (min-width: {i}px) {{ p {{ order: {i} }} }}")).collect();
        let (mut p, ids) = shared_page(&[&fits]);
        assert!(p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[1], "order"), "63");
        p.engine.set_device(Device { width: 10.5, ..Device::default() });
        assert_eq!(p.value(ids[1], "order"), "10");
    }

    #[test]
    fn layers_in_shared_sheets() {
        let ua = "@layer base, top; @layer top { p { color: blue } } @layer base { p { color: red; margin-top: 1px } } p { margin-top: 2px }";
        let (mut p, ids) = shared_page(&[ua]);
        assert!(p.engine.uses_shared_rules());
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(p.value(ids[1], "margin-top"), "2px");
        p.sheet("@layer top { p { color: red } } p.x { margin-top: revert-layer }");
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "margin-top"), "2px");
    }

    #[test]
    fn documents_share_atoms_and_rules_but_not_their_own_atoms() {
        let shared = Shared::new(&[UA]);
        let mut a = Page::new();
        a.engine = Engine::with_shared(&shared);
        let mut b = Page::new();
        b.engine = Engine::with_shared(&shared);
        let ia = a.tree(&[("div", None, &[("class", "only-a")]), ("p", Some(0), &[])]);
        a.sheet(".only-a p { color: blue }");
        let ib = b.tree(&[("div", None, &[("class", "only-b")]), ("p", Some(0), &[])]);
        b.sheet(".only-b p { color: purple }");
        assert_eq!(a.value(ia[1], "color"), "rgb(0, 0, 255)");
        assert_eq!(b.value(ib[1], "color"), "rgb(128, 0, 128)");
        let mut alone = Page::new();
        alone.engine.add_sheet(UA, crate::Origin::UserAgent, "", None);
        let ic = alone.tree(&[("div", None, &[("class", "only-a")]), ("p", Some(0), &[])]);
        alone.sheet(".only-a p { color: blue }");
        assert_eq!(alone.value(ic[1], "color"), "rgb(0, 0, 255)");
        assert!(a.engine.atom_count() + 3 <= alone.engine.atom_count(), "{} vs {}", a.engine.atom_count(), alone.engine.atom_count());
    }
}

#[test]
fn a_size_container_query_decides_whether_after_is_generated() {
    for (css, want) in [
        ("@container c (block-size >= 250px) { .c::after { content: '' } }", true),
        ("@container (block-size >= 250px) { .c::after { content: '' } }", true),
        ("@container c (block-size >= 350px) { .c::after { content: '' } }", false),
    ] {
        let mut p = Page::new();
        p.sheet(&format!("#x {{ display: block; container: c / size }} {css}"));
        let ids = p.tree(&[("div", None, &[("id", "x")]), ("section", Some(0), &[("class", "c")])]);
        p.dom.sizes.insert(ids[0].as_u64(), (400.0, 300.0));
        p.engine.restyle(&p.dom);
        assert_eq!(p.engine.pseudo_style(ids[1], crate::Pseudo::After).is_some(), want, "{css}");
    }
    let mut p = Page::new();
    p.engine.set_device(crate::Device { width: 600.0, ..crate::Device::default() });
    p.sheet("#x { display: block; container: c / size } @container c (block-size >= 250px) { @media (min-width: 800px) { .c::after { content: '' } } }");
    let ids = p.tree(&[("div", None, &[("id", "x")]), ("section", Some(0), &[("class", "c")])]);
    p.dom.sizes.insert(ids[0].as_u64(), (400.0, 300.0));
    p.engine.restyle(&p.dom);
    assert!(p.engine.pseudo_style(ids[1], crate::Pseudo::After).is_none());
    p.engine.set_device(crate::Device { width: 1000.0, ..crate::Device::default() });
    p.engine.restyle(&p.dom);
    assert!(p.engine.pseudo_style(ids[1], crate::Pseudo::After).is_some(), "the media query inside the container rule now holds");
}

mod script_animations {
    use super::*;
    use crate::EventKind::*;
    use crate::{AnimationId, AnimationKind, Composite, KeyframeValues, Playback, TimingChange, parse_easing};

    fn page(css: &str) -> (Page, NodeId) {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("body", None, &[]), ("div", Some(0), &[])]);
        p.engine.set_time(1000.0);
        p.engine.restyle(&p.dom);
        p.engine.take_events();
        (p, ids[1])
    }

    fn frame(offset: f64, values: &[(&str, &str)]) -> KeyframeValues {
        KeyframeValues { offset, values: values.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(), ..Default::default() }
    }

    fn lasting(duration: f64) -> TimingChange {
        TimingChange { duration: Some(duration), ..Default::default() }
    }

    fn filled(duration: f64, fill: &str) -> TimingChange {
        TimingChange { fill: Some(fill.into()), ..lasting(duration) }
    }

    fn animate(p: &mut Page, node: NodeId, frames: &[KeyframeValues], how: Composite, timing: &TimingChange) -> AnimationId {
        let id = p.engine.create_animation();
        let start = Playback::started(p.engine.time());
        assert!(p.engine.set_animation(id, (node, None), (frames, how), timing, start, None));
        id
    }

    fn at(p: &mut Page, node: NodeId, ms: f64, property: &str) -> String {
        p.engine.set_time(1000.0 + ms);
        p.value(node, property)
    }

    fn kinds(p: &mut Page) -> Vec<(crate::EventKind, f64)> {
        p.engine.restyle(&p.dom);
        p.engine.take_events().into_iter().map(|e| (e.kind, e.elapsed)).collect()
    }

    #[test]
    fn lengths_that_wait_for_their_basis_go_over_into_each_other() {
        let (mut p, node) = page("div { transition: height 1s linear; height: min(10px, 20%) } div.big { height: max(30px, 40%) }");
        let frames = [frame(0.0, &[("width", "min(50px, 30%)")]), frame(1.0, &[("width", "max(75%, 100px)")])];
        let id = animate(&mut p, node, &frames, Composite::Replace, &filled(1000.0, "both"));
        assert_eq!(at(&mut p, node, 0.0, "width"), "min(50px, 30%)");
        assert_eq!(at(&mut p, node, 250.0, "width"), "calc((0.75 * min(50px, 30%)) + (0.25 * max(75%, 100px)))");
        assert_eq!(at(&mut p, node, 1000.0, "width"), "max(75%, 100px)");
        p.engine.remove_animation(id, (node, None));
        let added = [frame(0.0, &[("margin-left", "10px")]), frame(1.0, &[("margin-left", "min(10px, 2%)")])];
        animate(&mut p, node, &added, Composite::Replace, &filled(1000.0, "both"));
        assert_eq!(at(&mut p, node, 1500.0, "margin-left"), "calc(5px + (0.5 * min(10px, 2%)))");
        p.set_attr(node, "class", Some("big"));
        assert_eq!(at(&mut p, node, 1500.0, "height"), "min(10px, 20%)");
        assert_eq!(at(&mut p, node, 2000.0, "height"), "calc((0.5 * min(10px, 20%)) + (0.5 * max(30px, 40%)))");
    }

    #[test]
    fn keyframes_at_one_offset_stay_apart_and_colors_add_up() {
        let (mut p, div) = page("div { width: 7px; background-color: rgb(128, 128, 128) }");
        let frames = [(0.0, "0px"), (0.5, "30px"), (0.5, "50px"), (0.5, "70px"), (1.0, "100px")].map(|(offset, width)| frame(offset, &[("width", width)]));
        let id = animate(&mut p, div, &frames, Composite::Replace, &lasting(1000.0));
        assert_eq!([250.0, 500.0, 750.0].map(|ms| at(&mut p, div, ms, "width")), ["15px", "70px", "85px"]);
        p.engine.remove_animation(id, (div, None));
        let colors = [frame(0.0, &[("background-color", "rgba(255, 0, 0, 0.4)")]), frame(1.0, &[("background-color", "rgb(255, 0, 0)")])];
        let now = p.engine.time();
        animate(&mut p, div, &colors, Composite::Add, &lasting(1000.0));
        assert_eq!(p.value(div, "background-color"), "rgb(230, 128, 128)");
        p.engine.set_time(now + 500.0);
        assert_eq!(p.value(div, "background-color"), "rgb(255, 128, 128)");
    }

    #[test]
    fn physical_properties_win_over_logical_ones_in_a_keyframe() {
        let (mut p, div) = page("");
        for (values, left, right) in [
            ([("margin", "2px"), ("margin-inline", "1px")], "2px", "2px"),
            ([("margin-left", "2px"), ("margin-inline", "1px")], "2px", "1px"),
            ([("margin", "2px"), ("margin-inline-start", "1px")], "1px", "2px"),
        ] {
            let id = animate(&mut p, div, &[frame(0.0, &values), frame(1.0, &values)], Composite::Replace, &filled(1000.0, "both"));
            assert_eq!([p.value(div, "margin-left"), p.value(div, "margin-right")], [left, right]);
            p.engine.remove_animation(id, (div, None));
        }
    }

    #[test]
    fn iterations_go_on_from_where_the_last_one_ended() {
        let (mut p, div) = page("@property --m { syntax: '<length>'; inherits: false; initial-value: 3px } div { width: 7px }");
        let moving = |from: &str, to: &str| {
            [("width", from), ("margin-left", from), ("--m", from), ("transform", "translateX(0px)")]
                .map(|(n, v)| (n, if n == "transform" { format!("translateX({to})") } else { v.to_owned() }))
        };
        let frames: Vec<_> = [(0.0, moving("0px", "0px")), (1.0, moving("100px", "10px"))]
            .iter()
            .map(|(offset, values)| frame(*offset, &values.iter().map(|(n, v)| (*n, v.as_str())).collect::<Vec<_>>()))
            .collect();
        let timing = TimingChange { iterations: Some(f64::INFINITY), accumulates: Some(true), ..lasting(1000.0) };
        let id = animate(&mut p, div, &frames, Composite::Replace, &timing);
        for (ms, width, transform) in [(500.0, "50px", 5), (2500.0, "250px", 25), (7000.0, "700px", 70)] {
            let shift = format!("translateX({transform}px)");
            assert_eq!([at(&mut p, div, ms, "width"), p.value(div, "margin-left"), p.value(div, "--m")], [width; 3]);
            assert_eq!(p.value(div, "transform"), shift);
        }
        p.engine.remove_animation(id, (div, None));
        // from what is under it, and added to it
        let now = p.engine.time();
        let to = [frame(1.0, &[("width", "100px"), ("--m", "100px"), ("display", "none")])];
        let id = animate(&mut p, div, &to, Composite::Replace, &timing);
        p.engine.set_time(now + 2500.0);
        assert_eq!([p.value(div, "width"), p.value(div, "--m")], ["253.5px", "251.5px"]);
        p.engine.remove_animation(id, (div, None));
        let now = p.engine.time();
        let id = animate(&mut p, div, &to, Composite::Add, &timing);
        p.engine.set_time(now + 2500.0);
        assert_eq!([p.value(div, "width"), p.value(div, "--m")], ["257px", "253px"]);
        p.engine.remove_animation(id, (div, None));
        let now = p.engine.time();
        animate(&mut p, div, &frames, Composite::Replace, &TimingChange { duration: Some(1e-9), ..timing });
        p.engine.set_time(now + 1e9);
        assert!(p.value(div, "width").ends_with("px"));
    }

    #[test]
    fn steps_of_a_reversed_animation_take_the_other_limit_and_properties_are_physical() {
        let (mut p, div) = page("div { width: 7px; writing-mode: vertical-rl }");
        let mut first = frame(0.0, &[("width", "0px"), ("--x", "1")]);
        first.easing = Some("steps(1, start)".into());
        let last = frame(1.0, &[("width", "100px"), ("margin-inline", "2px"), ("--x", "2")]);
        let timing = TimingChange { direction: Some("reverse".into()), ..filled(1000.0, "both") };
        let id = animate(&mut p, div, &[first, last], Composite::Replace, &timing);
        assert_eq!(at(&mut p, div, 1001.0, "width"), "0px");
        let mut names = p.engine.animated_properties(id, (div, None));
        names.sort();
        assert_eq!(names, ["--x", "margin-bottom", "margin-top", "width"]);
    }

    #[test]
    fn an_animation_counts_as_current_by_its_direction() {
        let (mut p, div) = page("div { opacity: 0.5 }");
        let same = [frame(0.0, &[("transform", "none")]), frame(1.0, &[("transform", "none")])];
        let id = animate(&mut p, div, &same, Composite::Replace, &TimingChange { delay: Some(100.0), ..lasting(100.0) });
        for (hold, rate, current) in [(50.0, 1.0, true), (50.0, -1.0, false), (150.0, 1.0, true), (150.0, -1.0, true), (250.0, 1.0, false), (250.0, -1.0, true)]
        {
            assert!(p.engine.set_playback(id, (div, None), Playback { start: None, hold: Some(hold), rate }, true));
            p.engine.restyle(&p.dom);
            let style = p.engine.style(div).unwrap();
            assert_eq!(style.animates.stacking_context, current, "{hold} {rate}");
        }
    }

    #[test]
    fn pseudo_elements_without_a_box_have_a_style_and_animations() {
        let (mut p, div) = page("div { color: rgb(1, 2, 3); width: 7px } div::before { width: 9px } div::backdrop { width: 4px }");
        let value = |p: &mut Page, pseudo, name: &str| p.engine.style_of_ungenerated(&p.dom, div, pseudo).and_then(|style| style.value(name));
        assert!(p.engine.pseudo_style(div, crate::Pseudo::Before).is_none());
        assert_eq!(value(&mut p, crate::Pseudo::Before, "width").as_deref(), Some("9px"));
        assert_eq!(value(&mut p, crate::Pseudo::After, "width").as_deref(), Some("auto"));
        assert_eq!(value(&mut p, crate::Pseudo::After, "color").as_deref(), Some("rgb(1, 2, 3)"));
        assert_eq!(value(&mut p, crate::Pseudo::Backdrop, "width").as_deref(), Some("4px"));
        let id = p.engine.create_animation();
        let frames = [frame(0.0, &[("width", "0px")]), frame(1.0, &[("width", "100px")])];
        let playback = Playback { start: None, hold: Some(500.0), rate: 1.0 };
        assert!(p.engine.set_animation(id, (div, Some(crate::Pseudo::Before)), (&frames, Composite::Replace), &lasting(1000.0), playback, None));
        assert_eq!(value(&mut p, crate::Pseudo::Before, "width").as_deref(), Some("50px"));
        assert!(p.engine.pseudo_style(div, crate::Pseudo::Before).is_none());
    }

    #[test]
    fn extreme_numbers_are_taken() {
        let numbers = [0.0, f64::from_bits(1), 1e-310, 1e-9, 1.5, 1e12, 1e300, f64::MAX];
        for css in ["div { width: 7px; animation: a 1s 2 }", "div { width: 7px; animation: a 1s 2; animation-timeline: scroll() }"] {
            let (mut p, div) = page(&format!("@keyframes a {{ to {{ width: 9px }} }} {css}"));
            let own = p.engine.animations(None).first().map(|found| found.id);
            let script = animate(&mut p, div, &[frame(0.0, &[("width", "0px")]), frame(1.0, &[("width", "100px")])], Composite::Replace, &lasting(1000.0));
            for (i, duration) in numbers.into_iter().enumerate() {
                for iterations in numbers.into_iter().chain([f64::INFINITY]) {
                    for delay in numbers.into_iter().flat_map(|n| [n, -n]) {
                        let odd = numbers.get((i + 3) % numbers.len()).copied();
                        let timing = TimingChange {
                            duration: Some(duration),
                            iterations: Some(iterations),
                            delay: Some(delay),
                            end_delay: Some(-delay),
                            iteration_start: odd,
                            ..Default::default()
                        };
                        for id in own.into_iter().chain([script]) {
                            p.engine.change_timing(id, (div, None), &timing);
                        }
                        let now = p.engine.time();
                        p.engine.set_time(now + 16.0);
                        p.engine.restyle(&p.dom);
                        p.engine.take_events();
                        assert!(p.value(div, "width").ends_with("px"));
                    }
                }
            }
        }
    }

    #[test]
    fn one_runs_on_an_element_without_any_css_animation() {
        let (mut p, div) = page("div { width: 7px }");
        let id = animate(&mut p, div, &[frame(0.0, &[("width", "0px")]), frame(1.0, &[("width", "100px")])], Composite::Replace, &lasting(1000.0));
        assert!(p.engine.take_events().is_empty());
        assert_eq!(at(&mut p, div, 250.0, "width"), "25px");
        assert!(p.engine.needs_tick());
        assert!(p.engine.set_playback(id, (div, None), Playback { start: None, hold: Some(600.0), rate: 1.0 }, false));
        assert_eq!(at(&mut p, div, 700.0, "width"), "60px");
        assert!(!p.engine.needs_tick(), "it is held");
        let now = p.engine.time();
        assert!(p.engine.set_playback(id, (div, None), Playback { start: Some(now + 300.0), hold: None, rate: -2.0 }, false));
        assert_eq!(p.value(div, "width"), "60px");
        assert_eq!(at(&mut p, div, 900.0, "width"), "20px", "backwards at twice the speed");
        assert!(p.engine.needs_tick());
        assert_eq!(at(&mut p, div, 1100.0, "width"), "7px");
        assert!(!p.engine.needs_tick());
        assert!(p.engine.remove_animation(id, (div, None)));
        assert!(!p.engine.remove_animation(id, (div, None)));
        assert_eq!(p.value(div, "width"), "7px");
        assert!(kinds(&mut p).is_empty(), "scripts hear of theirs otherwise");
    }

    #[test]
    fn it_fills_and_follows_the_whole_timing_model() {
        let ends = [frame(0.0, &[("width", "0px")]), frame(1.0, &[("width", "100px")])];
        let cases: [(TimingChange, f64, &str); 12] = [
            (filled(1000.0, "forwards"), 5000.0, "100px"),
            (filled(1000.0, "backwards"), 5000.0, "7px"),
            (TimingChange { delay: Some(500.0), ..filled(1000.0, "both") }, 100.0, "0px"),
            (TimingChange { delay: Some(500.0), ..lasting(1000.0) }, 100.0, "7px"),
            (TimingChange { iteration_start: Some(0.5), ..filled(1000.0, "both") }, 0.0, "50px"),
            (TimingChange { iteration_start: Some(0.5), ..filled(1000.0, "both") }, 2000.0, "50px"),
            (TimingChange { iterations: Some(1.5), direction: Some("alternate".into()), ..filled(1000.0, "both") }, 1200.0, "80px"),
            (TimingChange { end_delay: Some(-600.0), ..filled(1000.0, "forwards") }, 5000.0, "100px"),
            (TimingChange { easing: Some("steps(2)".into()), ..lasting(1000.0) }, 700.0, "50px"),
            (TimingChange { easing: Some("cubic-bezier(0, 2, 1, 2)".into()), ..lasting(1000.0) }, 500.0, "162.5px"),
            (TimingChange { iterations: Some(f64::INFINITY), ..lasting(1000.0) }, 10_250.0, "25px"),
            (TimingChange { iterations: Some(0.0), ..filled(1000.0, "both") }, 100.0, "0px"),
        ];
        for (timing, ms, want) in cases {
            let (mut p, div) = page("div { width: 7px }");
            animate(&mut p, div, &ends, Composite::Replace, &timing);
            assert_eq!(at(&mut p, div, ms, "width"), want, "{timing:?} at {ms}");
        }
        let (mut p, div) = page("");
        for bad in [
            TimingChange { delay: Some(f64::NAN), ..Default::default() },
            TimingChange { duration: Some(-1.0), ..Default::default() },
            TimingChange { iterations: Some(-1.0), ..Default::default() },
            TimingChange { iteration_start: Some(-0.1), ..Default::default() },
            TimingChange { easing: Some("fast".into()), ..Default::default() },
            TimingChange { easing: Some("ease, linear".into()), ..Default::default() },
            TimingChange { direction: Some("up".into()), ..Default::default() },
        ] {
            let id = p.engine.create_animation();
            assert!(!p.engine.set_animation(id, (div, None), (&ends, Composite::Replace), &bad, Playback::started(0.0), None), "{bad:?}");
        }
    }

    #[test]
    fn effects_are_stacked_in_order_on_what_is_below_them() {
        let (mut p, div) = page("@keyframes k { from, to { margin-left: 100px } } div { margin-left: 5px; animation: k 10s linear; width: 10px }");
        let on = animate(&mut p, div, &[frame(0.0, &[("margin-left", "10px")]), frame(1.0, &[("margin-left", "30px")])], Composite::Add, &lasting(1000.0));
        assert_eq!(at(&mut p, div, 500.0, "margin-left"), "120px");
        let to = animate(&mut p, div, &[frame(1.0, &[("margin-left", "0px")])], Composite::Replace, &lasting(1000.0));
        assert_eq!(p.value(div, "margin-left"), "120px", "a missing keyframe is what is below");
        assert_eq!(at(&mut p, div, 750.0, "margin-left"), "93.75px");
        assert_eq!(p.engine.animated_values(&p.dom, on, (div, None), &["margin-left".into(), "width".into()]), Some(vec!["125px".into(), "10px".into()]));
        assert_eq!(p.value(div, "margin-left"), "93.75px", "asking changes nothing");
        assert!(p.engine.remove_animation(on, (div, None)));
        assert_eq!(p.value(div, "margin-left"), "75px");
        assert!(p.engine.remove_animation(to, (div, None)));
        assert_eq!(p.value(div, "margin-left"), "100px");
        assert!(kinds(&mut p).iter().all(|(kind, _)| *kind == AnimationStart));
    }

    #[test]
    fn custom_properties_shorthands_and_important_declarations() {
        let (mut p, div) = page("div { --x: a; width: var(--w, 3px); height: 9px !important; margin: 1px }");
        let from = frame(0.0, &[("margin-top", "0px"), ("margin", "10px"), ("--w", "40px"), ("height", "0px"), ("nonsense", "1"), ("color", "10px")]);
        let to = frame(1.0, &[("margin", "20px"), ("--w", "80px"), ("height", "50px")]);
        animate(&mut p, div, &[from, to], Composite::Replace, &lasting(1000.0));
        p.engine.set_time(1500.0);
        assert_eq!(["margin-top", "margin-left", "width", "height"].map(|name| p.value(div, name)), ["10px", "15px", "80px", "9px"]);
    }

    #[test]
    fn its_end_starts_no_transition() {
        let (mut p, div) = page("div { opacity: 1; transition: all 1s linear } div.on { opacity: 0.5; width: 10px }");
        let id = animate(&mut p, div, &[frame(0.0, &[("opacity", "0")]), frame(1.0, &[("opacity", "0.4")])], Composite::Replace, &lasting(1000.0));
        assert_eq!(at(&mut p, div, 500.0, "opacity"), "0.2");
        assert_eq!(at(&mut p, div, 1500.0, "opacity"), "1");
        assert!(kinds(&mut p).is_empty());
        assert!(p.engine.set_playback(id, (div, None), Playback { start: None, hold: Some(500.0), rate: 1.0 }, false));
        assert_eq!(p.value(div, "opacity"), "0.2");
        assert!(p.engine.remove_animation(id, (div, None)));
        assert_eq!(p.value(div, "opacity"), "1");
        assert!(kinds(&mut p).is_empty());
        p.set_attr(div, "class", Some("on"));
        assert_eq!(at(&mut p, div, 2000.0, "opacity"), "1", "a change of the style does");
        assert_eq!(kinds(&mut p), [(TransitionRun, 0.0), (TransitionStart, 0.0)]);
        assert_eq!(at(&mut p, div, 2500.0, "opacity"), "0.75");
    }

    #[test]
    fn a_transition_below_an_animation_is_not_seen() {
        let (mut p, div) = page("div { opacity: 1; transition: opacity 2s linear } div.on { opacity: 0 }");
        p.set_attr(div, "class", Some("on"));
        assert_eq!(at(&mut p, div, 0.0, "opacity"), "1");
        animate(&mut p, div, &[frame(0.0, &[("opacity", "0.3")]), frame(1.0, &[("opacity", "0.3")])], Composite::Replace, &lasting(1000.0));
        assert_eq!(at(&mut p, div, 500.0, "opacity"), "0.3");
        assert_eq!(at(&mut p, div, 1500.0, "opacity"), "0.25");
    }

    #[test]
    fn it_outlives_the_boxes_of_its_element_but_not_the_element() {
        let (mut p, div) = page("div { width: 7px } div.off { display: none }");
        animate(&mut p, div, &[frame(0.0, &[("width", "0px")]), frame(1.0, &[("width", "100px")])], Composite::Replace, &lasting(1000.0));
        assert_eq!(at(&mut p, div, 100.0, "width"), "10px");
        let body = p.dom.node(div).parent.unwrap();
        p.detach(div);
        p.engine.set_time(1200.0);
        p.engine.restyle(&p.dom);
        assert!(!p.engine.needs_tick());
        p.append(body, div);
        assert_eq!(at(&mut p, div, 300.0, "width"), "30px");
        p.set_attr(div, "class", Some("off"));
        assert_eq!(at(&mut p, div, 400.0, "width"), "40px");
        p.set_attr(div, "class", None);
        assert_eq!(at(&mut p, div, 500.0, "width"), "50px");
        p.drop_subtree(div);
        p.engine.restyle(&p.dom);
        assert!(!p.engine.needs_tick());
    }

    #[test]
    fn a_css_animation_is_known_and_played_by_scripts() {
        let (mut p, div) = page(
            "@keyframes k { from { width: 0px } to { width: 100px } } div { width: 7px; animation: k 1s linear 100ms both } div.still { animation-play-state: paused } div.none { animation: none }",
        );
        let all = p.engine.animations(Some(div));
        let [info] = &all[..] else { panic!("{all:?}") };
        assert_eq!(p.engine.animations(None), all);
        assert_eq!(info.kind, AnimationKind::Animation { name: "k".into(), composite: Composite::Replace });
        assert_eq!((info.timing.delay, info.timing.duration, info.timing.fill, &*info.timing.easing), (100.0, 1000.0, "both", "linear"));
        assert_eq!(info.playback, Playback::started(1000.0));
        let (id, target) = (info.id, (div, None));
        assert_eq!(at(&mut p, div, 600.0, "width"), "50px");
        assert_eq!(kinds(&mut p), [(AnimationStart, 0.0)]);
        p.set_attr(div, "class", Some("still"));
        assert_eq!(at(&mut p, div, 700.0, "width"), "60px", "it stops where it is when that is known");
        assert_eq!(at(&mut p, div, 900.0, "width"), "60px");
        assert_eq!(p.engine.animation(id, target).unwrap().playback, Playback { start: None, hold: Some(700.0), rate: 1.0 });
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(200.0), rate: 1.0 }, false));
        assert_eq!(p.value(div, "width"), "10px");
        p.set_attr(div, "class", None);
        assert_eq!(at(&mut p, div, 1000.0, "width"), "10px");
        assert_eq!(at(&mut p, div, 1100.0, "width"), "20px", "the style may let it run again");
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(300.0), rate: 1.0 }, true));
        p.set_attr(div, "class", Some("still"));
        p.value(div, "width");
        p.set_attr(div, "class", None);
        assert_eq!(at(&mut p, div, 1200.0, "width"), "20px", "not once a script said play or pause");
        assert!(p.engine.change_timing(id, target, &TimingChange { duration: Some(2000.0), ..Default::default() }));
        assert_eq!(p.value(div, "width"), "10px");
        assert!(p.engine.change_keyframes(id, target, (&[frame(0.0, &[("width", "50px")]), frame(1.0, &[("width", "60px")])], Composite::Replace)));
        assert_eq!(p.value(div, "width"), "51px");
        assert!(kinds(&mut p).is_empty());
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(2100.0), rate: 1.0 }, true));
        assert_eq!(p.value(div, "width"), "60px");
        assert_eq!(kinds(&mut p), [(AnimationEnd, 2.0)]);
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(1100.0), rate: 1.0 }, true));
        assert_eq!(kinds(&mut p), [(AnimationStart, 2.0)]);
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: None, rate: 1.0 }, true));
        assert_eq!(p.value(div, "width"), "7px");
        assert_eq!(kinds(&mut p), [(AnimationCancel, 1.0)]);
        assert!(!p.engine.needs_tick());
        p.set_attr(div, "class", Some("none"));
        assert!(kinds(&mut p).is_empty());
        assert!(p.engine.animations(None).is_empty());
        assert!(!p.engine.set_playback(id, target, Playback::started(0.0), true));
    }

    #[test]
    fn a_transition_is_known_and_played_by_scripts() {
        let (mut p, div) = page("div { width: 0px; transition: width 1s linear -100ms } div.on { width: 100px }");
        p.set_attr(div, "class", Some("on"));
        assert_eq!(p.value(div, "width"), "10px");
        let all = p.engine.animations(Some(div));
        let [info] = &all[..] else { panic!("{all:?}") };
        assert_eq!(info.kind, AnimationKind::Transition { property: "width".into() });
        assert_eq!((info.timing.delay, info.timing.duration, info.timing.fill, &*info.timing.easing), (-100.0, 1000.0, "backwards", "linear"));
        let (id, target) = (info.id, (div, None));
        let frames = p.engine.animation_keyframes(&p.dom, id, target);
        assert_eq!(frames.iter().map(|f| (f.offset, f.values[0].1.as_str())).collect::<Vec<_>>(), [(0.0, "0px"), (1.0, "100px")]);
        assert_eq!(kinds(&mut p), [(TransitionRun, 0.1), (TransitionStart, 0.1)]);
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(400.0), rate: 1.0 }, false));
        assert_eq!(at(&mut p, div, 5000.0, "width"), "50px");
        assert!(!p.engine.needs_tick());
        let now = p.engine.time();
        assert!(p.engine.set_playback(id, target, Playback { start: Some(now - 400.0), hold: None, rate: 1.0 }, false));
        assert_eq!(at(&mut p, div, 5200.0, "width"), "70px");
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: Some(900.0), rate: 1.0 }, false));
        assert_eq!(p.value(div, "width"), "100px");
        assert_eq!(kinds(&mut p), [(TransitionEnd, 1.0)]);
        assert!(!p.engine.set_playback(id, target, Playback::started(0.0), false), "it is gone");
        p.set_attr(div, "class", None);
        p.value(div, "width");
        kinds(&mut p);
        let id = p.engine.animations(Some(div))[0].id;
        assert!(p.engine.set_playback(id, target, Playback { start: None, hold: None, rate: 1.0 }, false));
        assert_eq!(p.value(div, "width"), "0px");
        assert_eq!(kinds(&mut p), [(TransitionCancel, 0.1)]);
    }

    #[test]
    fn keyframes_of_a_css_animation_are_whole() {
        let (mut p, div) = page(
            "@keyframes k { 50% { margin: 1px 2px; animation-timing-function: linear } to { color: red; --x: 1 } } div { width: 7px; color: blue; margin: 3px; animation: k 1s steps(2) }",
        );
        p.value(div, "width");
        let id = p.engine.animations(Some(div))[0].id;
        let frames: Vec<String> = p
            .engine
            .animation_keyframes(&p.dom, id, (div, None))
            .into_iter()
            .map(|f| format!("{} {} {}", f.offset, f.easing.unwrap(), f.values.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join("; ")))
            .collect();
        assert_eq!(
            frames,
            [
                "0 steps(2) margin-top: 3px; margin-right: 3px; margin-bottom: 3px; margin-left: 3px; color: rgb(0, 0, 255)",
                "0.5 linear margin-top: 1px; margin-right: 2px; margin-bottom: 1px; margin-left: 2px",
                "1 steps(2) color: rgb(255, 0, 0); margin-top: 3px; margin-right: 3px; margin-bottom: 3px; margin-left: 3px",
            ]
        );
    }

    #[test]
    fn keyframes_of_a_css_animation_are_computed() {
        let (mut p, div) = page(
            "@keyframes k { from { color: inherit; font-size: 2em; width: 1em; --y: calc(var(--w) * 2) } 0% { animation-timing-function: linear; height: 1em } 40% { width: var(--w); height: var(--none) } to { animation-composition: add; width: 5px !important; left: 1em } } \
             :root { color: red } div { --w: 4em; font-size: 10px; width: 7px; animation: k 1s steps(2) } div.on { --w: 2px } div::before { content: 'x'; font-size: 3em; animation: k 1s }",
        );
        p.value(div, "width");
        let read = |p: &mut Page, pseudo| {
            let id = p.engine.animations(Some(div)).into_iter().find(|a| a.pseudo == pseudo).unwrap().id;
            let told = |f: KeyframeValues| {
                let composite = f.composite.map_or_else(|| "auto".to_owned(), |c| format!("{c:?}").to_lowercase());
                let easing = f.easing.unwrap();
                format!("{} {easing} {composite} {}", f.offset, f.values.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join("; "))
            };
            p.engine.animation_keyframes(&p.dom, id, (div, pseudo)).into_iter().map(told).collect::<Vec<_>>()
        };
        let own = read(&mut p, None);
        assert_eq!(
            own,
            [
                "0 steps(2) auto color: rgb(255, 0, 0); font-size: 32px; width: 32px; left: auto",
                "0 linear auto height: 10px",
                "0.4 steps(2) auto width: 40px; height: auto",
                "1 steps(2) add left: 10px",
                "1 steps(2) replace color: rgb(255, 0, 0); font-size: 10px; width: 7px; height: auto",
            ]
        );
        p.set_attr(div, "class", Some("on"));
        p.value(div, "width");
        assert_eq!(read(&mut p, None)[2], "0.4 steps(2) auto width: 2px; height: auto");
        let pseudo = read(&mut p, Some(crate::Pseudo::Before));
        assert_eq!(pseudo[0], "0 ease auto color: rgb(255, 0, 0); font-size: 64px; width: 64px; left: auto");
    }

    #[test]
    fn keyframes_told_are_bounded() {
        let long = "x".repeat(20_000);
        let offsets: Vec<String> = (0..1000).map(|i| format!("{}%", f64::from(i) / 10.0)).collect();
        let css = |selector: &str| format!("@keyframes k {{ {selector} {{ font-family: {long} }} }} div {{ animation: k 1s }}");
        for (selector, count) in [("from, to".to_owned(), 2), (offsets.join(","), 0)] {
            let (mut p, div) = page(&css(&selector));
            p.value(div, "width");
            let id = p.engine.animations(Some(div))[0].id;
            assert_eq!(p.engine.animation_keyframes(&p.dom, id, (div, None)).len(), count);
        }
        let (mut p, div) = page("@keyframes k { 50% { --x: 1 } to { } } div { animation: k 1s }");
        p.value(div, "width");
        let id = p.engine.animations(Some(div))[0].id;
        let frames = p.engine.animation_keyframes(&p.dom, id, (div, None));
        assert_eq!(frames.iter().map(|f| (f.offset, f.values.len())).collect::<Vec<_>>(), [(0.5, 0), (1.0, 0)]);
    }

    #[test]
    fn easings_are_checked_and_written_out() {
        assert_eq!(parse_easing(" STEPS(3, start)").as_deref(), Some("steps(3, start)"));
        assert_eq!((crate::ease("steps(2)", 0.7, false), crate::ease("fast", 0.7, false)), (Some(0.5), None));
        assert_eq!(parse_easing("cubic-bezier(0,0,1,1)").as_deref(), Some("cubic-bezier(0, 0, 1, 1)"));
        for bad in ["", "ease ease", "ease, linear", "inherit", "var(--x)", "cubic-bezier(2, 0, 0, 0)"] {
            assert_eq!(parse_easing(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_element_takes_a_limited_number() {
        let (mut p, div) = page("");
        let ends = [frame(1.0, &[("width", "100px")])];
        for _ in 0..crate::limits::ANIMATIONS_PER_ELEMENT {
            animate(&mut p, div, &ends, Composite::Replace, &lasting(1000.0));
        }
        let id = p.engine.create_animation();
        assert!(!p.engine.set_animation(id, (div, None), (&ends, Composite::Replace), &lasting(1000.0), Playback::started(0.0), None));
        p.value(div, "width");
    }
}
