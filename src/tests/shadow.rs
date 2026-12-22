use super::Page;
use crate::{NodeId, Origin, SheetSetup};

struct Shadow {
    page: Page,
    body: NodeId,
    host: NodeId,
}

impl Shadow {
    fn new(document_css: &str) -> Self {
        let mut page = Page::new();
        page.sheet(document_css);
        let ids = page.tree(&[("html", None, &[]), ("body", Some(0), &[]), ("x-icon", Some(1), &[])]);
        Shadow { page, body: ids[1], host: ids[2] }
    }

    fn shadow_child(&mut self, host: NodeId, local: &str) -> NodeId {
        let child = self.page.element(local);
        self.page.append(host, child);
        self.page.dom.shadow.insert(child.as_u64());
        self.page.engine.set_shadow_child(child, true).unwrap();
        child
    }

    fn child(&mut self, parent: NodeId, local: &str, attrs: &[(&str, &str)]) -> NodeId {
        let child = self.page.element(local);
        for (k, v) in attrs {
            self.page.set_attr(child, k, Some(v));
        }
        self.page.append(parent, child);
        child
    }

    fn shadow_sheet(&mut self, host: NodeId, css: &str) -> crate::SheetId {
        let setup = SheetSetup { tree: Some(host), ..SheetSetup::default() };
        self.page.engine.add_sheet_with(css, Origin::Author, "", None, setup).unwrap()
    }

    fn value(&mut self, node: NodeId, property: &str) -> String {
        self.page.value(node, property)
    }
}

const GREEN: &str = "rgb(0, 128, 0)";
const RED: &str = "rgb(255, 0, 0)";
const BLUE: &str = "rgb(0, 0, 255)";
const BLACK: &str = "rgb(0, 0, 0)";

#[test]
fn a_shadow_sheet_styles_its_tree_and_host_only() {
    let mut s = Shadow::new("");
    let host = s.host;
    let svg = s.shadow_child(host, "svg");
    let light = s.child(host, "svg", &[]);
    let outside = s.child(s.body, "svg", &[]);
    s.shadow_sheet(host, ":host { display: inline-block; width: 16px } svg { color: green } * { box-sizing: border-box }");
    assert_eq!(s.value(host, "width"), "16px");
    assert_eq!(s.value(host, "display"), "inline-block");
    assert_eq!(s.value(svg, "color"), GREEN);
    assert_eq!(s.value(svg, "box-sizing"), "border-box");
    for node in [light, outside, s.body] {
        assert_eq!(s.value(node, "color"), BLACK);
        assert_eq!(s.value(node, "box-sizing"), "content-box");
    }
    assert_eq!(s.value(host, "box-sizing"), "content-box", "the host is featureless to the shadow tree's *");
    s.page.assert_clean();
}

#[test]
fn document_rules_do_not_reach_into_a_shadow_tree() {
    let mut s = Shadow::new(".inner { color: red } x-icon { color: blue }");
    let host = s.host;
    let inner = s.shadow_child(host, "span");
    s.page.set_attr(inner, "class", Some("inner"));
    assert_eq!(s.value(inner, "color"), BLUE, "inherits from the host, takes no document rule");
    let light = s.child(host, "span", &[("class", "inner")]);
    assert_eq!(s.value(light, "color"), RED);
}

#[test]
fn the_outer_context_wins_normal_declarations_and_the_inner_one_important_ones() {
    let mut s = Shadow::new("x-icon { width: 20px; height: 7px !important } #specific { min-width: 1px }");
    let host = s.host;
    s.page.set_attr(host, "id", Some("specific"));
    s.shadow_sheet(host, ":host(#specific) { width: 16px; min-width: 2px } :host { height: 5px !important } body :host, .x:host { width: 1px }");
    assert_eq!(s.value(host, "width"), "20px");
    assert_eq!(s.value(host, "min-width"), "1px", "context ranks above specificity");
    assert_eq!(s.value(host, "height"), "5px");
}

#[test]
fn host_arguments_follow_attribute_changes() {
    let mut s = Shadow::new("");
    let host = s.host;
    let svg = s.shadow_child(host, "svg");
    s.shadow_sheet(host, ":host { width: 16px } :host([size=sm]) { width: 8px } :host(.on) svg { color: blue }");
    assert_eq!(s.value(host, "width"), "16px");
    s.page.set_attr(host, "size", Some("sm"));
    assert_eq!(s.value(host, "width"), "8px");
    s.page.set_attr(host, "size", None);
    assert_eq!(s.value(host, "width"), "16px");
    assert_eq!(s.value(svg, "color"), BLACK);
    s.page.set_attr(host, "class", Some("on"));
    assert_eq!(s.value(svg, "color"), BLUE);
}

#[test]
fn combinators_stop_at_the_host() {
    let mut s = Shadow::new("");
    let host = s.host;
    let wrap = s.shadow_child(host, "div");
    let leaf = s.child(wrap, "i", &[]);
    let light = s.page.element("b");
    s.page.insert(host, light, 0);
    s.shadow_sheet(host, "body i { color: red } x-icon i { color: red } :host > div > i { color: green } b + div { color: red } b ~ div { color: red }");
    assert_eq!(s.value(leaf, "color"), GREEN);
    assert_eq!(s.value(wrap, "color"), BLACK, "a light child is no sibling inside the tree");
}

#[test]
fn host_context_looks_at_the_hosts_ancestors() {
    let mut s = Shadow::new("");
    let host = s.host;
    s.shadow_sheet(host, ":host { color: red } :host-context(.dark) { color: green }");
    assert_eq!(s.value(host, "color"), RED);
    s.page.set_attr(s.body, "class", Some("dark"));
    assert_eq!(s.value(host, "color"), GREEN);
}

#[test]
fn slotted_rules_match_the_light_children_a_slot_takes() {
    let mut s = Shadow::new("");
    let host = s.host;
    let shell = s.shadow_child(host, "div");
    s.child(shell, "slot", &[]);
    s.child(shell, "slot", &[("name", "a")]);
    let plain = s.child(host, "span", &[]);
    let named = s.child(host, "span", &[("slot", "a")]);
    let unassigned = s.child(host, "span", &[("slot", "nowhere")]);
    s.shadow_sheet(host, "::slotted(span) { color: green } slot[name=a]::slotted(*) { color: blue } div > slot::slotted(span) { width: 3px }");
    assert_eq!(s.value(plain, "color"), GREEN);
    assert_eq!(s.value(plain, "width"), "3px");
    assert_eq!(s.value(named, "color"), BLUE);
    assert_eq!(s.value(unassigned, "color"), BLACK);
}

#[test]
fn slotted_styles_follow_changes_to_the_slot_and_its_assignee() {
    let mut s = Shadow::new("");
    let host = s.host;
    let shell = s.shadow_child(host, "div");
    s.child(shell, "slot", &[]);
    let named = s.child(shell, "slot", &[("name", "a")]);
    let light = s.child(host, "span", &[]);
    s.shadow_sheet(host, "::slotted(span) { color: green } slot[name=a]::slotted(span) { color: blue }");
    assert_eq!(s.value(light, "color"), GREEN);
    let full = s.page.engine.restyle_stats().full;
    s.page.set_attr(light, "slot", Some("a"));
    assert_eq!(s.value(light, "color"), BLUE);
    s.page.set_attr(named, "name", Some("b"));
    assert_eq!(s.value(light, "color"), BLACK);
    s.page.set_attr(light, "slot", Some("b"));
    assert_eq!(s.value(light, "color"), GREEN);
    s.page.set_attr(named, "name", Some("a"));
    assert_eq!(s.value(light, "color"), BLACK);
    s.page.set_attr(light, "slot", None);
    assert_eq!(s.value(light, "color"), GREEN);
    assert_eq!(s.page.engine.restyle_stats().full, full);
}

#[test]
fn a_child_marked_after_insertion_and_a_tree_given_later_restyle() {
    let mut s = Shadow::new("");
    let host = s.host;
    let svg = s.child(host, "svg", &[]);
    let sheet = s.page.sheet("svg { color: red }");
    assert_eq!(s.value(svg, "color"), RED);
    s.page.dom.shadow.insert(svg.as_u64());
    s.page.engine.set_shadow_child(svg, true).unwrap();
    assert_eq!(s.value(svg, "color"), BLACK);
    assert!(s.page.engine.set_sheet_tree(sheet, Some(host)));
    assert_eq!(s.value(svg, "color"), RED);
    s.page.detach(svg);
    s.page.append(s.body, svg);
    assert_eq!(s.value(svg, "color"), BLACK);
    s.page.assert_clean();
}

#[test]
fn nested_hosts_keep_their_trees_apart() {
    let mut s = Shadow::new("");
    let outer = s.host;
    let inner_host = s.shadow_child(outer, "x-inner");
    let deep = s.shadow_child(inner_host, "b");
    let light_of_inner = s.child(inner_host, "b", &[]);
    s.shadow_sheet(outer, "b { color: red } x-inner { width: 4px }");
    s.shadow_sheet(inner_host, "b { color: green } :host { width: 9px }");
    assert_eq!(s.value(deep, "color"), GREEN);
    assert_eq!(s.value(light_of_inner, "color"), RED);
    assert_eq!(s.value(inner_host, "width"), "4px");
}

#[test]
fn siblings_in_two_trees_do_not_share_styles() {
    let mut s = Shadow::new("");
    let first = s.host;
    let second = s.child(s.body, "x-icon", &[]);
    let a = s.shadow_child(first, "svg");
    let b = s.shadow_child(second, "svg");
    s.shadow_sheet(first, "svg { color: green }");
    s.shadow_sheet(second, "svg { color: blue }");
    assert_eq!(s.value(a, "color"), GREEN);
    assert_eq!(s.value(b, "color"), BLUE);
}

#[test]
fn shadow_selectors_parse_and_serialize() {
    let mut p = Page::new();
    let sheet = p.sheet(":host, :host(.a), :host-context(.b) .c, ::slotted(span), ::slotted(*)::before { color: red }");
    let info = p.engine.rule_info(sheet, &[0]).unwrap();
    assert_eq!(info.attribute("selectorText"), Some(":host, :host(.a), :host-context(.b) .c, ::slotted(span), ::slotted(*)::before"));
}

#[test]
fn a_host_with_many_light_children_stays_linear() {
    super::growth::assert_linear(7500, |width| {
        let mut s = Shadow::new("");
        let host = s.host;
        let shell = s.shadow_child(host, "div");
        s.child(shell, "slot", &[]);
        s.child(shell, "slot", &[("name", "a")]);
        let mut lights = Vec::new();
        for i in 0..width {
            let span = s.page.element("span");
            if i % 2 == 1 {
                s.page.set_attr(span, "slot", Some("a"));
            }
            s.page.append(host, span);
            lights.push(span);
        }
        let tail = s.shadow_child(host, "i");
        s.shadow_sheet(host, "::slotted(span) { color: green } slot[name=a]::slotted(span) { color: blue } div + i { color: red } div ~ i { width: 3px }");
        let (took, ()) = super::growth::timed(|| s.page.engine.restyle(&s.page.dom));
        assert_eq!(s.value(lights[0], "color"), GREEN);
        assert_eq!(s.value(lights[width - 1], "color"), BLUE);
        assert_eq!(s.value(tail, "color"), RED, "the light children between are skipped, not counted as siblings");
        assert_eq!(s.value(tail, "width"), "3px");
        took
    });
}
