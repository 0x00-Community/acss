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
        self.page.append_shadow(host, child);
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
    let slot = s.shadow_child(host, "slot");
    let light = s.child(host, "svg", &[]);
    s.page.assign(slot, Some(&[light]));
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
    let slot = s.shadow_child(host, "slot");
    let light = s.child(host, "span", &[("class", "inner")]);
    s.page.assign(slot, Some(&[light]));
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
    let default = s.child(shell, "slot", &[]);
    let a = s.child(shell, "slot", &[("name", "a")]);
    let plain = s.child(host, "span", &[]);
    let named = s.child(host, "span", &[("slot", "a")]);
    let unassigned = s.child(host, "span", &[("slot", "nowhere")]);
    s.page.assign(default, Some(&[plain]));
    s.page.assign(a, Some(&[named]));
    s.shadow_sheet(host, "::slotted(span) { color: green } slot[name=a]::slotted(*) { color: blue } div > slot::slotted(span) { width: 3px }");
    assert_eq!(s.value(plain, "color"), GREEN);
    assert_eq!(s.value(plain, "width"), "3px");
    assert_eq!(s.value(named, "color"), BLUE);
    s.page.engine.restyle(&s.page.dom);
    assert_eq!(s.page.engine.computed_value(&s.page.dom, unassigned, "color"), None, "a child no slot takes has no style");
    s.page.assert_clean();
}

#[test]
fn slotted_styles_follow_changes_to_the_assignment() {
    let mut s = Shadow::new("");
    let host = s.host;
    let shell = s.shadow_child(host, "div");
    let default = s.child(shell, "slot", &[]);
    let named = s.child(shell, "slot", &[("name", "a")]);
    let light = s.child(host, "span", &[]);
    s.page.assign(default, Some(&[light]));
    s.shadow_sheet(host, "::slotted(span) { color: green } slot[name=a]::slotted(span) { color: blue }");
    assert_eq!(s.value(light, "color"), GREEN);
    let full = s.page.engine.restyle_stats().full;
    s.page.assign(default, None);
    s.page.assign(named, Some(&[light]));
    assert_eq!(s.value(light, "color"), BLUE);
    s.page.assign(named, None);
    s.page.engine.restyle(&s.page.dom);
    assert_eq!(s.page.engine.computed_value(&s.page.dom, light, "color"), None);
    s.page.assign(default, Some(&[light]));
    assert_eq!(s.value(light, "color"), GREEN);
    s.page.assert_clean();
    assert_eq!(s.page.engine.restyle_stats().full, full);
}

#[test]
fn a_slotted_child_inherits_from_its_slot_and_the_fallback_shows_without_one() {
    let mut s = Shadow::new("body { color: red }");
    let host = s.host;
    let shell = s.shadow_child(host, "div");
    let slot = s.child(shell, "slot", &[]);
    let fallback = s.child(slot, "b", &[]);
    let light = s.child(host, "span", &[]);
    let deep = s.child(light, "i", &[]);
    s.shadow_sheet(host, "div { color: blue } div.on { color: green } div.off { display: none }");
    assert_eq!(s.value(fallback, "color"), BLUE);
    s.page.assign(slot, Some(&[light]));
    assert_eq!(s.value(light, "color"), BLUE);
    assert_eq!(s.value(deep, "color"), BLUE);
    assert_eq!(s.page.engine.computed_value(&s.page.dom, fallback, "color"), None);
    let full = s.page.engine.restyle_stats().full;
    s.page.set_attr(shell, "class", Some("on"));
    assert_eq!(s.value(deep, "color"), GREEN);
    s.page.set_attr(shell, "class", Some("off"));
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(deep).is_none(), "what a hidden slot takes is hidden");
    s.page.set_attr(shell, "class", None);
    assert_eq!(s.value(deep, "color"), BLUE);
    s.page.set_attr(light, "style", None);
    s.page.assign(slot, Some(&[]));
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(deep).is_none());
    s.page.assign(slot, None);
    assert_eq!(s.value(fallback, "color"), BLUE);
    assert_eq!(s.page.engine.restyle_stats().full, full);
    s.page.engine.rebuild(&s.page.dom);
    assert_eq!(s.value(fallback, "color"), BLUE);
    s.page.assert_clean();
}

#[test]
fn a_slot_in_a_slot_hands_its_nodes_on() {
    let mut s = Shadow::new("");
    let outer = s.host;
    let inner = s.shadow_child(outer, "x-inner");
    let shell = s.shadow_child(inner, "div");
    let inner_slot = s.child(shell, "slot", &[]);
    let outer_slot = s.child(inner, "slot", &[]);
    let light = s.child(outer, "span", &[]);
    s.page.assign(outer_slot, Some(&[light]));
    s.page.assign(inner_slot, Some(&[outer_slot]));
    s.shadow_sheet(inner, "div { color: green } ::slotted(span) { width: 3px }");
    s.shadow_sheet(outer, "::slotted(span) { height: 4px }");
    assert_eq!(s.value(light, "color"), GREEN);
    assert_eq!(s.value(light, "width"), "3px");
    assert_eq!(s.value(light, "height"), "4px");
    s.page.assert_clean();
}

#[test]
fn the_two_trees_of_a_host_count_their_own_children() {
    let css = "b:first-child { width: 1px } b:last-child { height: 1px } b:only-child { left: 1px } b:nth-child(2) { top: 1px }";
    let mut s = Shadow::new(&format!("{css} x-icon:has(i) {{ color: red }} x-icon:empty {{ right: 1px }}"));
    let host = s.host;
    let one = s.shadow_child(host, "b");
    let two = s.shadow_child(host, "b");
    s.shadow_child(host, "i");
    let slot = s.shadow_child(host, "slot");
    assert_eq!(s.value(host, "right"), "1px", "the children of a shadow root do not fill their host");
    assert_eq!(s.value(host, "color"), BLACK);
    let light = s.child(host, "b", &[]);
    s.page.assign(slot, Some(&[light]));
    s.shadow_sheet(host, &format!("{css} :host:has(i) {{ color: green }}"));
    assert_eq!(s.value(light, "width"), "1px");
    assert_eq!(s.value(light, "height"), "1px");
    assert_eq!(s.value(light, "left"), "1px");
    assert_eq!(s.value(one, "width"), "1px");
    assert_eq!(s.value(two, "top"), "1px");
    assert_eq!(s.value(two, "height"), "auto");
    assert_eq!(s.value(host, "right"), "auto");
    assert_eq!(s.value(host, "color"), GREEN, ":host:has() looks into its own tree");
}

#[test]
fn queries_stay_in_their_tree() {
    let mut s = Shadow::new("");
    let (body, host) = (s.body, s.host);
    let shell = s.shadow_child(host, "div");
    let inside = s.child(shell, "b", &[]);
    let light = s.child(host, "b", &[]);
    let dom = &s.page.dom;
    let engine = &mut s.page.engine;
    assert_eq!(engine.query_all(dom, &[body], None, "b").unwrap(), [light]);
    assert_eq!(engine.query_all(dom, &[shell], None, "div b").unwrap(), [inside]);
    assert_eq!(engine.query_all(dom, &[shell], None, "x-icon b").unwrap(), []);
    assert_eq!(engine.closest(dom, inside, "x-icon").unwrap(), None);
    assert_eq!(engine.closest(dom, inside, "div").unwrap(), Some(shell));
    assert!(!engine.matches(dom, inside, "x-icon b").unwrap());
}

#[test]
fn nested_hosts_keep_their_trees_apart() {
    let mut s = Shadow::new("");
    let outer = s.host;
    let inner_host = s.shadow_child(outer, "x-inner");
    let deep = s.shadow_child(inner_host, "b");
    let slot = s.shadow_child(inner_host, "slot");
    let light_of_inner = s.child(inner_host, "b", &[]);
    s.page.assign(slot, Some(&[light_of_inner]));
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
        let slots = [s.child(shell, "slot", &[]), s.child(shell, "slot", &[("name", "a")])];
        let mut lights = Vec::new();
        for i in 0..width {
            let span = s.page.element("span");
            if i % 2 == 1 {
                s.page.set_attr(span, "slot", Some("a"));
            }
            s.page.append(host, span);
            lights.push(span);
        }
        for (at, slot) in slots.into_iter().enumerate() {
            let taken: Vec<_> = lights.iter().copied().skip(at).step_by(2).collect();
            s.page.assign(slot, Some(&taken));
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

#[test]
fn hiding_nested_slotted_hosts_visits_each_element_once() {
    let mut s = Shadow::new("");
    let mut host = s.host;
    let mut inner = None;
    for _ in 0..60 {
        let slot = s.shadow_child(host, "slot");
        let light = s.child(host, "x-icon", &[]);
        s.page.assign(slot, Some(&[light]));
        host = light;
        inner = Some(light);
    }
    let inner = inner.unwrap();
    assert_eq!(s.value(inner, "display"), "inline");
    s.page.engine.set_inline_style(s.host, Some("display: none")).unwrap();
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(inner).is_none());
}

#[test]
fn a_slot_that_leaves_its_tree_gives_up_what_it_took() {
    let mut s = Shadow::new("x-icon { color: green }");
    let host = s.host;
    let holder = s.shadow_child(host, "div");
    let slot = s.child(holder, "slot", &[]);
    let light = s.child(host, "b", &[]);
    s.page.assign(slot, Some(&[light]));
    assert_eq!(s.value(light, "color"), GREEN);
    s.page.engine.remove(holder).unwrap();
    s.page.engine.insert(holder, light, None).unwrap();
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(light).is_none());
    assert!(s.page.engine.style(slot).is_none());
}

#[test]
fn a_slot_takes_only_children_of_its_host() {
    let mut s = Shadow::new("");
    let host = s.host;
    let slot = s.shadow_child(host, "slot");
    let outside = s.child(s.body, "b", &[]);
    let light = s.child(host, "b", &[]);
    s.page.engine.set_assigned(slot, Some(&[s.body, outside, slot, light])).unwrap();
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(outside).is_some());
    assert!(s.page.engine.style(s.body).is_some());
    assert!(s.page.engine.style(light).is_some());
    let plain = s.child(s.body, "slot", &[]);
    s.page.engine.set_assigned(plain, Some(&[light])).unwrap();
    s.page.engine.restyle(&s.page.dom);
    assert!(s.page.engine.style(light).is_some());
}

fn color(n: u8) -> String {
    format!("rgb({n}, 0, 0)")
}

#[test]
fn part_rules_reach_into_the_shadow_tree_of_a_host() {
    let mut s = Shadow::new(
        "x-icon::part(a) { color: rgb(1, 0, 0) } x-icon::part(b) { color: rgb(2, 0, 0) !important } x-icon::part(c) { color: rgb(3, 0, 0) }
         x-icon::part(a b) { width: 9px } x-icon::part(A) { width: 77px } ::part(d) { color: rgb(4, 0, 0) } body ::part(e) { color: rgb(5, 0, 0) }
         x-icon > ::part(f), x-icon ::part(f), i::part(f) { color: red } x-icon::part(a)::before { content: 'x'; color: rgb(6, 0, 0) }
         x-icon::part(a):hover { height: 8px } x-icon::part(g) { color: revert } x-icon::part(a)::nothing { color: red }
         @layer low { x-icon::part(h) { color: rgb(7, 0, 0) !important } } @layer high { x-icon::part(h) { color: red !important } }
         x-icon::part(i) { color: revert-layer } i { color: red }",
    );
    let host = s.host;
    let mut part = |names: &str, style: Option<&str>| {
        let i = s.shadow_child(host, "i");
        s.page.set_attr(i, "part", Some(names));
        if let Some(css) = style {
            s.page.engine.set_inline_style(i, Some(css)).unwrap();
        }
        i
    };
    let (a, ai, b, bi, ab) =
        (part("a", None), part(" a\tc ", Some("color: green")), part("b", None), part("b", Some("color: green !important")), part("b a", None));
    let (d, e, f, g, h, i) = (part("d", None), part("e", None), part("f", None), part("g", None), part("h", None), part("i", Some("color: blue")));
    let own = part("b own", None);
    let plain = s.shadow_child(host, "i");
    s.shadow_sheet(
        host,
        "i { color: green } :host::part(a) { width: 5px; height: 6px } ::part(a) { height: 99px } i::part(a) { height: 98px }
         [part~=own] { color: blue !important }",
    );
    assert_eq!(s.value(a, "color"), color(1));
    assert_eq!(s.value(a, "width"), "5px");
    assert_eq!(s.value(a, "height"), "6px");
    assert_eq!(s.value(ai, "color"), color(3), "a rule of the outer tree goes before the style attribute");
    assert_eq!(s.value(b, "color"), color(2));
    assert_eq!(s.value(bi, "color"), GREEN, "important, the inner tree goes first");
    assert_eq!(s.value(own, "color"), BLUE);
    assert_eq!(s.value(ab, "width"), "9px");
    assert_eq!(s.value(d, "color"), color(4));
    assert_eq!(s.value(e, "color"), color(5));
    assert_eq!(s.value(f, "color"), GREEN);
    assert_eq!(s.value(g, "color"), BLACK);
    assert_eq!(s.value(h, "color"), color(7));
    assert_eq!(s.value(i, "color"), BLUE, "revert-layer goes on to the rules of the inner tree");
    assert_eq!(s.value(plain, "color"), GREEN);
    let before = s.page.engine.pseudo_computed_value(&s.page.dom, a, crate::Pseudo::Before, "color");
    assert_eq!(before, Some(color(6)));
    s.page.engine.set_state(a, crate::State::HOVER, true).unwrap();
    assert_eq!(s.value(a, "height"), "8px");
}

#[test]
fn a_vendor_pseudo_element_reaches_the_part_a_browser_made() {
    let mut s = Shadow::new(
        "::-webkit-color-swatch { color: rgb(1, 0, 0); width: 5px } x-icon::-webkit-color-swatch:hover { width: 6px }
         .no::-webkit-color-swatch { color: red } ::part(-webkit-color-swatch) { color: red } x-icon::-webkit-color-swatch::before { content: 'x' }",
    );
    let host = s.host;
    let (own, authors) = (s.shadow_child(host, "i"), s.shadow_child(host, "i"));
    s.page.set_attr(own, "part", Some("::-webkit-color-swatch"));
    s.page.set_attr(authors, "part", Some("-webkit-color-swatch-wrapper"));
    s.shadow_sheet(host, "i { color: green }");
    assert_eq!(s.value(own, "color"), color(1));
    assert_eq!(s.value(own, "width"), "5px");
    assert_eq!(s.value(authors, "color"), GREEN);
    s.page.engine.set_state(own, crate::State::HOVER, true).unwrap();
    assert_eq!(s.value(own, "width"), "6px");
    let before = s.page.engine.pseudo_computed_value(&s.page.dom, own, crate::Pseudo::Before, "content");
    assert_eq!(before.as_deref(), Some("\"x\""));
}

#[test]
fn cue_reaches_the_captions_of_a_video_and_what_they_mark() {
    let mut page = Page::new();
    page.sheet(
        "::cue { color: red; width: 5px; background: blue; --x: 1 } .big::cue(b) { font-size: 20px; height: 3px } ::cue(#one) { opacity: .5 }
         ::cue(v[voice=Ann], .loud) { color: green } ::cue(b:past) { visibility: hidden } ::cue(c:future) { color: rgb(1, 1, 1) } b { color: rgb(9, 9, 9) }",
    );
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("video", Some(1), &[])]);
    let mut s = Shadow { page, body: ids[1], host: ids[2] };
    let cue = s.shadow_child(ids[2], "span");
    s.page.set_attr(cue, "part", Some("::cue ::cue()"));
    s.page.set_attr(cue, "id", Some("one"));
    let mut inside = |parent: NodeId, name: &str, attrs: &[(&str, &str)]| {
        let node = s.child(parent, name, attrs);
        s.page.set_attr(node, "part", Some("::cue()"));
        node
    };
    let voice = inside(cue, "v", &[("voice", "Ann")]);
    let loud = inside(voice, "c", &[("class", "loud")]);
    let bold = inside(cue, "b", &[]);
    assert_eq!([s.value(cue, "color"), s.value(cue, "background-color"), s.value(cue, "opacity")], ["rgb(255, 0, 0)", "rgb(0, 0, 255)", "0.5"]);
    assert_eq!([s.value(cue, "width"), s.value(cue, "--x")], ["auto", "1"], "the rest of the rule's properties is not for cues");
    assert_eq!([s.value(voice, "color"), s.value(loud, "color"), s.value(bold, "color")], [GREEN, GREEN, "rgb(255, 0, 0)"]);
    assert_eq!([s.value(bold, "font-size"), s.value(bold, "opacity")], ["16px", "1"]);
    s.page.set_attr(ids[2], "class", Some("big"));
    assert_eq!([s.value(bold, "font-size"), s.value(bold, "height")], ["20px", "auto"]);
    s.page.engine.set_state(bold, crate::State::PAST, true).unwrap();
    s.page.engine.set_state(loud, crate::State::FUTURE, true).unwrap();
    assert_eq!([s.value(bold, "visibility"), s.value(loud, "color")], ["hidden", "rgb(1, 1, 1)"]);
    s.page.set_attr(voice, "voice", Some("Bob"));
    assert_eq!(s.value(voice, "color"), "rgb(255, 0, 0)");
}

#[test]
fn the_style_of_a_caption_file_is_for_its_own_cues() {
    let mut page = Page::new();
    page.sheet("video::cue { color: red; opacity: .25 } @layer { ::cue { visibility: hidden !important; color: red !important } }");
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("video", Some(1), &[])]);
    let mut s = Shadow { page, body: ids[1], host: ids[2] };
    let mut cue = |track: &str| {
        let cue = s.shadow_child(ids[2], "span");
        s.page.set_attr(cue, "part", Some(&format!("::cue ::cue() {track}")));
        let bold = s.child(cue, "b", &[]);
        s.page.set_attr(bold, "part", Some(&format!("::cue() {track}")));
        [cue, bold]
    };
    let ([one, bold], [other, plain]) = (cue("::track-1"), cue("::track-2"));
    let own = s.page.engine.add_captions_sheet(
        "@import 'x.css'; @namespace html url(http://www.w3.org/1999/xhtml); :not(video)::cue { opacity: .5 } *|*::cue(b) { opacity: .75 }
         ::cue { color: green !important; background: url(http://x/a.png) } ::cue { background-color: blue; background-image: image-set('b.png' 1x); --y: u\\72l(z) }
         @media all { ::cue(b) { background-image: url(data:image/png,x); width: 3px } } :not(|*)::cue, video::cue, html|*::cue, div, *, * > ::cue { outline: 5px solid }
         @font-face { font-family: X; src: url(x) } ::cue(b), video::cue { --x: 1 }",
        "::track-1",
    );
    assert!(own.is_some());
    assert_eq!([s.value(one, "opacity"), s.value(one, "color"), s.value(one, "background-color")], ["0.5", GREEN, BLUE]);
    assert_eq!([s.value(one, "background-image"), s.value(one, "outline-style"), s.value(one, "--y")], ["none", "none", ""]);
    assert_eq!([s.value(bold, "opacity"), s.value(bold, "background-image"), s.value(bold, "--x")], ["0.75", "url(\"data:image/png,x\")", "1"]);
    assert_eq!([s.value(other, "opacity"), s.value(other, "color"), s.value(other, "visibility")], ["0.25", RED, "hidden"]);
    assert_eq!([s.value(ids[1], "outline-style"), s.value(ids[2], "outline-style")], ["none", "none"]);
    assert!(s.page.engine.remove_sheet(own.unwrap()));
    assert_eq!([s.value(one, "opacity"), s.value(one, "color")], ["0.25", RED]);
    let root = "::cue(:root) { opacity: .5 } ::cue(:not(:root)) { opacity: .75 } :root { color: blue }";
    s.page.engine.add_captions_sheet(root, "::track-1").unwrap();
    s.page.sheet(root);
    assert_eq!([one, bold, other, plain].map(|id| s.value(id, "opacity")), ["0.5", "0.75", "0.5", "0.75"]);
    assert_eq!([s.value(ids[0], "color"), s.value(one, "color")], [BLUE, RED]);
}

#[test]
fn what_a_cue_selector_may_be() {
    let mut page = Page::new();
    let good = "::cue|::CUE|::cue(b)|::cue( b , i )|::cue(#a)|::cue(:past)|::cue(v[voice=\"x\"].y)|::cue(:not(:future))|::cue(*)|::cue:hover|::part(a)::cue|:past|:current|:is(:future)";
    let bad = "::cue()|::cue(b i)|::cue(b > i)|::cue(::before)|::cue(::cue)|::cue:past|::cue(b):hover|::cue::before|::cue(b)::after|::cue(b,)|::cue(:has(b))|::slotted(video)::cue|:cue|::cue-region";
    let mut supported =
        |list: &str| list.split('|').filter(|s| page.engine.supports(&format!("selector({s})"))).map(str::to_string).collect::<Vec<_>>().join("|");
    assert_eq!(supported(good), good);
    assert_eq!(supported(bad), "");
    let sheet = page.sheet("::CUE, video::cue( b.x , :past ), ::cue(i:not(:future)), ::cue(v[voice=x]) { color: red }");
    let info = page.engine.rule_info(sheet, &[0]).unwrap();
    assert_eq!(info.attribute("selectorText"), Some("::cue, video::cue(b.x, :past), ::cue(i:not(:future)), ::cue(v[voice=\"x\"])"));
}

#[test]
fn details_content_is_the_part_a_browser_made_for_it() {
    let mut s = Shadow::new(
        "x-icon::details-content { color: rgb(1, 0, 0) } ::part(details-content) { color: red }
         ::part(x)::details-content, ::slotted(*)::details-content, x-icon::details-content { width: 2px }",
    );
    let host = s.host;
    let (own, authors) = (s.shadow_child(host, "slot"), s.shadow_child(host, "slot"));
    s.page.set_attr(own, "part", Some("::details-content"));
    s.page.set_attr(authors, "part", Some("content"));
    s.shadow_sheet(host, "slot { color: green }");
    assert_eq!((s.value(own, "color"), s.value(own, "width")), (color(1), "2px".into()));
    assert_eq!(s.value(authors, "color"), GREEN);
}

#[test]
fn rules_for_a_select_with_base_appearance() {
    let mut page = Page::new();
    let ua = "select { appearance: auto; height: 1px; color: rgb(9, 0, 0) } select:-acss-base-select { height: 2px } select:-acss-base-select::picker(select) { width: 3px }
              option:-acss-base-select { width: 4px } select:-acss-base-select::picker-icon { width: 5px } option:-acss-base-select::checkmark { width: 6px }
              button:-acss-base-select { width: 7px }";
    page.engine.add_sheet(ua, Origin::UserAgent, "", None).unwrap();
    let ids = page.tree(&[("html", None, &[]), ("select", Some(0), &[]), ("select", Some(0), &[]), ("button", Some(0), &[])]);
    let mut s = Shadow { page, body: ids[0], host: ids[1] };
    let (host, plain) = (ids[1], ids[2]);
    let button = s.shadow_child(host, "button");
    let icon = s.shadow_child(host, "i");
    let picker = s.shadow_child(host, "div");
    let slot = s.child(picker, "slot", &[]);
    let option = s.child(host, "option", &[]);
    s.page.assign(slot, Some(&[option]));
    let mark = s.shadow_child(option, "i");
    s.page.set_attr(icon, "part", Some("::picker-icon"));
    s.page.set_attr(picker, "part", Some("::picker(select)"));
    s.page.set_attr(mark, "part", Some("::checkmark"));
    let read = |s: &mut Shadow| {
        [(host, "height"), (button, "width"), (icon, "width"), (picker, "width"), (option, "width"), (mark, "width"), (plain, "height"), (ids[3], "width")]
            .map(|(node, name)| s.value(node, name))
    };
    let auto = "auto".to_owned();
    let px = |n: u8| format!("{n}px");
    let none = [px(1), auto.clone(), auto.clone(), auto.clone(), auto.clone(), auto.clone(), px(1), auto.clone()];
    assert_eq!(read(&mut s), none);
    let of_select = s.page.sheet("select { appearance: base-select }");
    let select = [px(2), px(7), px(5), auto.clone(), auto.clone(), auto.clone(), px(2), auto.clone()];
    assert_eq!(read(&mut s), select);
    let of_picker = s.page.sheet("::picker(select) { appearance: base }");
    assert_eq!(read(&mut s), [px(2), px(7), px(5), px(3), px(4), px(6), px(2), auto.clone()]);
    s.page.engine.set_inline_style(host, Some("--none: none; appearance: var(--none)")).unwrap();
    assert_eq!(read(&mut s), [px(1), auto.clone(), auto.clone(), auto.clone(), auto.clone(), auto.clone(), px(2), auto.clone()]);
    s.page.engine.set_inline_style(host, Some("height: 8px")).unwrap();
    assert_eq!(read(&mut s)[..2], [px(8), px(7)]);
    s.page.engine.remove_sheet(of_picker);
    assert_eq!(read(&mut s)[2..5], [px(5), auto.clone(), auto.clone()]);
    s.page.engine.remove_sheet(of_select);
    assert_eq!(read(&mut s)[1..], none[1..]);
}

#[test]
fn parts_of_a_select_in_a_shadow_tree_or_slotted_in_one() {
    let mut page = Page::new();
    let ua = "select::picker-icon { width: 5px; color: blue } select:-acss-base-select::picker-icon { height: 6px }";
    page.engine.add_sheet(ua, Origin::UserAgent, "", None).unwrap();
    let ids = page.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("select", Some(1), &[("class", "a")]), ("div", Some(0), &[])]);
    let mut s = Shadow { page, body: ids[0], host: ids[1] };
    let around = s.shadow_child(ids[1], "section");
    let slot = s.child(around, "slot", &[]);
    s.page.assign(slot, Some(&[ids[2]]));
    let nested = s.shadow_child(ids[3], "select");
    let icons = [ids[2], nested].map(|select| {
        let icon = s.shadow_child(select, "i");
        s.page.set_attr(icon, "part", Some("::picker-icon"));
        icon
    });
    let read = |s: &mut Shadow| icons.map(|icon| [s.value(icon, "width"), s.value(icon, "height"), s.value(icon, "color")]);
    let blue = "rgb(0, 0, 255)";
    assert_eq!(read(&mut s), [["5px", "auto", blue]; 2]);
    s.shadow_sheet(
        ids[1],
        "::slotted(select) { appearance: base-select } section ::slotted(.a)::picker-icon { color: green } ::slotted(.b)::picker-icon { width: 1px }
         p ::slotted(select)::picker-icon { width: 2px }",
    );
    s.shadow_sheet(ids[3], "select { appearance: base-select } select::picker-icon { width: 7px }");
    assert_eq!(read(&mut s), [["5px", "6px", GREEN], ["7px", "6px", blue]]);
    s.page.set_attr(ids[2], "class", Some("b"));
    assert_eq!(read(&mut s), [["1px", "6px", blue], ["7px", "6px", blue]]);
    s.page.sheet("select::picker-icon { width: 9px }");
    assert_eq!(read(&mut s), [["9px", "6px", blue], ["7px", "6px", blue]]);
}

#[test]
fn only_the_browsers_sheets_ask_for_base_appearance() {
    let mut p = Page::new();
    let author = p.sheet("select:-acss-base-select { height: 2px } select::picker(select), option::checkmark, select::picker-icon { height: 3px }");
    assert_eq!(p.engine.sheet_stats(author).map(|s| s.style_rules), Some(1));
    for (selector, known) in [
        ("::picker(select)", true),
        ("::checkmark", true),
        ("::picker-icon", true),
        ("::picker(foo)", false),
        ("::picker", false),
        ("::picker(select):hover", true),
        ("::picker(select):popover-open", false),
        ("::picker(select):is(:popover-open)", false),
    ] {
        assert_eq!(p.engine.supports(&format!("selector({selector})")), known, "{selector}");
    }
}

#[test]
fn exportparts_forwards_parts_to_the_trees_around() {
    let mut s = Shadow::new(
        "x-icon::part(in) { color: rgb(1, 0, 0) } x-icon::part(fw) { width: 11px } x-icon::part(self) { height: 12px } x-icon::part(x) { color: red }",
    );
    let outer = s.host;
    let middle = s.shadow_child(outer, "div");
    s.page.set_attr(middle, "exportparts", Some("in, x: fw, self , y : fw, a b, : z, q:"));
    s.page.set_attr(middle, "part", Some("self"));
    let mut part = |name: &str| {
        let i = s.shadow_child(middle, "i");
        s.page.set_attr(i, "part", Some(name));
        i
    };
    let (inner, x, y) = (part("in"), part("x"), part("y"));
    s.shadow_sheet(outer, "div::part(in) { color: rgb(2, 0, 0); height: 3px } div::part(x) { color: rgb(3, 0, 0) } :host::part(fw) { height: 4px }");
    assert_eq!((s.value(inner, "color"), s.value(inner, "height")), (color(1), "3px".into()));
    assert_eq!((s.value(x, "color"), s.value(x, "width"), s.value(x, "height")), (color(3), "11px".into(), "4px".into()));
    assert_eq!((s.value(y, "color"), s.value(y, "width")), (BLACK.into(), "11px".into()));
    assert_eq!(s.value(middle, "height"), "12px");
    s.page.set_attr(middle, "exportparts", Some("y:in"));
    assert_eq!(s.value(y, "color"), color(1));
    assert_eq!(s.value(inner, "color"), color(2));
    s.page.set_attr(middle, "exportparts", None);
    assert_eq!(s.value(y, "color"), BLACK);
}

#[test]
fn part_styles_follow_changes_to_the_part_and_its_host() {
    let mut s = Shadow::new(
        "x-icon.on::part(a) { color: rgb(1, 0, 0) } .in x-icon::part(a) { width: 2px } b + x-icon::part(a) { height: 3px } x-icon:hover::part(a) { opacity: .5 }
         x-icon:has(u)::part(a) { z-index: 4 }",
    );
    let (host, body) = (s.host, s.body);
    let a = s.shadow_child(host, "i");
    let deep = s.child(a, "i", &[]);
    s.shadow_child(host, "slot");
    let read = |s: &mut Shadow| ["color", "width", "height", "opacity", "z-index"].map(|p| s.value(a, p));
    assert_eq!(read(&mut s), [BLACK, "auto", "auto", "1", "auto"].map(String::from));
    s.page.set_attr(a, "part", Some("a"));
    s.page.set_attr(host, "class", Some("on"));
    assert_eq!(s.value(a, "color"), color(1));
    assert_eq!(s.value(deep, "color"), color(1));
    s.page.set_attr(body, "class", Some("in"));
    assert_eq!(s.value(a, "width"), "2px");
    s.page.engine.set_state(host, crate::State::HOVER, true).unwrap();
    assert_eq!(s.value(a, "opacity"), "0.5");
    let u = s.child(host, "u", &[]);
    assert_eq!(s.value(a, "z-index"), "4");
    s.page.detach(u);
    assert_eq!(s.value(a, "z-index"), "auto");
    let b = s.page.element("b");
    s.page.insert(body, b, 0);
    assert_eq!(s.value(a, "height"), "3px");
    s.page.set_attr(host, "class", None);
    assert_eq!(s.value(a, "color"), BLACK);
    let sheet = s.page.sheet("x-icon::part(a) { color: rgb(9, 0, 0) }");
    assert_eq!(s.value(a, "color"), color(9));
    assert!(s.page.engine.remove_sheet(sheet));
    assert_eq!(s.value(a, "color"), BLACK);
    s.page.set_attr(a, "part", Some("b"));
    assert_eq!(read(&mut s), [BLACK, "auto", "auto", "1", "auto"].map(String::from));
}

#[test]
fn an_important_host_rule_goes_before_the_style_attribute() {
    let mut s = Shadow::new("x-icon { width: 1px !important }");
    let host = s.host;
    s.page.engine.set_inline_style(host, Some("color: red !important; height: 2px")).unwrap();
    s.shadow_sheet(host, ":host { color: green !important; width: 3px !important; height: 4px }");
    assert_eq!(s.value(host, "color"), GREEN);
    assert_eq!(s.value(host, "width"), "3px");
    assert_eq!(s.value(host, "height"), "2px");
}

#[test]
fn a_scoped_part_rule_matches_from_the_host() {
    let mut s = Shadow::new(
        "@scope (body) { x-icon::part(a) { color: rgb(1, 0, 0) } } @scope (x-icon) { :scope::part(a) { width: 2px } } @scope (b) { ::part(a) { color: red } }",
    );
    let host = s.host;
    let a = s.shadow_child(host, "i");
    s.page.set_attr(a, "part", Some("a"));
    assert_eq!(s.value(a, "color"), color(1));
    assert_eq!(s.value(a, "width"), "2px");
}

fn part_under(depth: usize, names: usize, css: &str) -> (Shadow, NodeId) {
    let mut s = Shadow::new(css);
    let names: Vec<String> = (0..names).map(|i| format!("p{i}")).collect();
    let mut host = s.host;
    for _ in 0..depth {
        let next = s.shadow_child(host, "div");
        s.page.set_attr(next, "exportparts", Some(&names.join(",")));
        host = next;
    }
    let part = s.shadow_child(host, "i");
    s.page.set_attr(part, "part", Some(&names.join(" ")));
    (s, part)
}

#[test]
fn many_parts_through_many_trees_are_bounded() {
    let names: Vec<String> = (0..2000).map(|i| format!("p{i}")).collect();
    let rules = format!("::part({}) {{ color: red }}", names.join(" ")).repeat(4) + &"::part(p7) { width: 1px }".repeat(20_000) + "::part(p7) { color: green }";
    let start = std::time::Instant::now();
    let (mut s, part) = part_under(60, 10, &rules);
    assert_eq!(s.value(part, "color"), GREEN);
    let (mut s, part) = part_under(1, 500, &rules);
    assert_eq!(s.value(part, "color"), GREEN);
    let (mut s, part) = part_under(60, 2000, &rules);
    assert_eq!(s.value(part, "color"), BLACK, "the parts and the mappings around them are counted together");
    let (mut s, part) = part_under(0, 2000, &rules);
    assert_eq!(s.value(part, "color"), GREEN);
    s.page.set_attr(part, "part", Some(&format!("p7 {}", " ".repeat(crate::limits::PART_TEXT))));
    assert_eq!(s.value(part, "color"), BLACK, "a longer attribute names no part");
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn a_part_selector_has_as_many_names_as_other_selectors_have_components() {
    let mut p = Page::new();
    let names = |n: usize| format!("::part({}) {{ color: red }}", "a ".repeat(n));
    let sheet = p.sheet(&names(crate::limits::SELECTOR_COMPONENTS / 2));
    assert!(p.engine.rule_info(sheet, &[0]).is_some());
    let sheet = p.sheet(&names(crate::limits::SELECTOR_COMPONENTS + 1));
    assert!(p.engine.rule_info(sheet, &[0]).is_none());
}

#[test]
fn custom_states_match_by_their_exact_names() {
    let mut s = Shadow::new(
        "x-icon:state(On) { color: green } x-icon:not(:state(On)) i { width: 5px } [*|On] { color: red } [*|On=''] { color: red } body:has(:state(on)) { height: 7px }",
    );
    let (host, body) = (s.host, s.body);
    let light = s.child(host, "i", &[]);
    s.shadow_sheet(host, ":host(:state(inner)) { height: 3px }");
    assert_eq!((s.value(host, "color").as_str(), s.value(light, "width").as_str()), (BLACK, "5px"));
    s.page.set_attr_ns(host, crate::CUSTOM_STATES, "On", Some(""));
    assert_eq!((s.value(host, "color").as_str(), s.value(light, "width").as_str(), s.value(body, "height").as_str()), (GREEN, "auto", "auto"));
    s.page.set_attr_ns(host, crate::CUSTOM_STATES, "on", Some(""));
    s.page.set_attr_ns(host, crate::CUSTOM_STATES, "inner", Some(""));
    assert_eq!((s.value(body, "height").as_str(), s.value(host, "height").as_str()), ("7px", "3px"));
    s.page.set_attr_ns(host, crate::CUSTOM_STATES, "On", None);
    assert_eq!(s.value(host, "color"), BLACK);
    let sheet = s.page.sheet("a:state(x y) { color: red } a:state(\\31 a) { color: red }");
    assert_eq!(s.page.engine.rule_info(sheet, &[0]).unwrap().attribute("selectorText"), Some("a:state(\\31 a)"));
}

#[test]
fn a_host_is_matched_inside_is_and_not_where_only_it_is_named() {
    let of = |css: &str| {
        let mut s = Shadow::new("");
        let host = s.host;
        s.page.set_attr(host, "class", Some("own"));
        let child = s.shadow_child(host, "p");
        s.page.set_attr(child, "class", Some("t"));
        s.shadow_sheet(host, css);
        (s.value(host, "color") == GREEN, s.value(child, "background-color") == GREEN)
    };
    for (selector, matched) in [
        (":is(:host, aside)", true),
        (":where(:host)", true),
        (":not(:not(:host))", true),
        (":not(aside)", false),
        (":not(.own:host)", false),
        (":is(:not(body) > :host)", false),
        (":is(:host:not(body))", false),
        (":is(:host.own)", false),
        (":host:not(body)", false),
        (":is(:host(.own))", true),
    ] {
        let found = of(&format!("{selector} {{ color: green; .t {{ background-color: green }} }}"));
        assert_eq!(found, (matched, matched), "{selector} with rules in it");
        assert_eq!(of(&format!("{selector} .t {{ background-color: green }}")), (false, matched), "{selector} .t");
    }
    assert_eq!(of(":is(:host, .t) { color: green; background-color: green }"), (true, true));
    assert_eq!(of(":not(:host) { color: green; background-color: green }"), (false, true));
}

#[test]
fn a_default_namespace_leaves_a_host_out_but_where_it_is_alone() {
    let foreign = "@namespace url(http://example.org/ns);";
    let own = "@namespace url(http://www.w3.org/1999/xhtml);";
    let prefixed = "@namespace ns url(http://example.org/ns);";
    let of = |prelude: &str, selector: &str| {
        let mut s = Shadow::new("");
        let host = s.host;
        s.page.set_attr(host, "class", Some("own"));
        s.shadow_sheet(host, &format!("{prelude} {selector} {{ color: green }}"));
        s.value(host, "color") == GREEN
    };
    for (selector, matched) in [
        (":host", [true; 4]),
        (":host:host", [true; 4]),
        (":is(:host)", [true, false, false, true]),
        (":not(:not(:host))", [true, false, false, true]),
        (":host(.own)", [true, false, true, true]),
    ] {
        assert_eq!(["", foreign, own, prefixed].map(|prelude| of(prelude, selector)), matched, "{selector}");
    }
}

#[test]
fn a_host_has_its_own_tree_and_no_siblings() {
    let mut s = Shadow::new("");
    let host = s.host;
    s.child(host, "p", &[("class", "x")]);
    s.child(s.body, "p", &[("class", "x")]);
    s.shadow_sheet(host, ":host:has(~ .x) { color: red } :host:has(.x) { color: green }");
    assert_eq!(s.value(host, "color"), BLACK);
    let inside = s.shadow_child(host, "p");
    s.page.set_attr(inside, "class", Some("x"));
    assert_eq!(s.value(host, "color"), GREEN);
}

#[test]
fn keyframes_belong_to_the_tree_of_the_declaration_that_names_them() {
    let keyframes = |px: u32| format!("@keyframes k {{ from, to {{ width: {px}px }} }}");
    let mut s = Shadow::new(&format!(
        "{} @keyframes outer {{ from, to {{ width: 2px }} }} .named {{ animation: k 9s }} x-icon::part(p) {{ animation: k 9s }}
         .inner {{ animation: inner 9s }} p, div {{ width: 7px }}",
        keyframes(1)
    ));
    let first = s.host;
    let second = s.child(s.body, "x-icon", &[]);
    let rules = "div { width: 7px; animation: k 9s } i { width: 7px; animation: outer 9s } b { width: 7px; animation-name: inherit; animation-duration: 9s }";
    s.shadow_sheet(first, &format!("{} {rules}", keyframes(11)));
    s.shadow_sheet(second, &format!("{} {rules} :host {{ animation: k 9s }} @keyframes inner {{ from, to {{ width: 5px }} }}", keyframes(12)));
    let (in_first, in_second) = (s.shadow_child(first, "div"), s.shadow_child(second, "div"));
    assert_eq!(s.value(in_first, "width"), "11px");
    assert_eq!(s.value(in_second, "width"), "12px");
    assert_eq!(s.value(second, "width"), "12px", "the rule for the host is in the shadow tree");
    let outer = s.shadow_child(first, "i");
    assert_eq!(s.value(outer, "width"), "2px", "a name the shadow tree does not have is looked up around it");
    s.page.set_attr(first, "class", Some("named"));
    assert_eq!(s.value(first, "width"), "1px", "the rule for the element is in the document");
    let inherits = s.shadow_child(first, "b");
    assert_eq!(s.value(inherits, "width"), "1px", "the name is inherited with its tree");
    let part = s.shadow_child(first, "em");
    s.page.set_attr(part, "part", Some("p"));
    assert_eq!(s.value(part, "width"), "1px");
    let plain = s.child(s.body, "div", &[("class", "inner")]);
    assert_eq!(s.value(plain, "width"), "7px", "keyframes of a shadow tree are not seen from the document");
    let inline = s.shadow_child(second, "u");
    let _ = s.page.engine.set_inline_style(inline, Some("animation: k 9s"));
    assert_eq!(s.value(inline, "width"), "12px");
    let same = s.child(s.body, "u", &[]);
    let _ = s.page.engine.set_inline_style(same, Some("animation: k 9s"));
    assert_eq!(s.value(same, "width"), "1px");
}

#[test]
fn keyframes_of_the_trees_around_are_the_last_choice() {
    let mut s = Shadow::new("@keyframes k { from, to { width: 1px } }");
    let host = s.host;
    let inner = s.shadow_child(host, "x-icon");
    s.shadow_sheet(host, "");
    let leaf = s.shadow_child(inner, "div");
    s.shadow_sheet(inner, "div { width: 7px; animation: k 9s }");
    assert_eq!(s.value(leaf, "width"), "1px");
    s.shadow_sheet(host, "@keyframes k { from, to { width: 2px } }");
    assert_eq!(s.value(leaf, "width"), "2px");
    s.shadow_sheet(inner, "@keyframes k { from, to { width: 3px } }");
    assert_eq!(s.value(leaf, "width"), "3px");
    s.page.assert_clean();
}

#[test]
fn a_property_of_a_shadow_sheet_is_registered_for_the_whole_page() {
    let mut s = Shadow::new("x-icon { --y: calc(1px + 1px) } #one { --y: calc(2px + 1px); width: var(--z) }");
    let outside = s.child(s.body, "div", &[("id", "one")]);
    assert_eq!(s.value(outside, "--y"), "calc(2px + 1px)");
    let host = s.host;
    let rules = "@property --y { syntax: '<length>'; inherits: false; initial-value: 0px }
        @property --z { syntax: '<length>'; inherits: false; initial-value: 7px }";
    let sheet = s.shadow_sheet(host, rules);
    assert_eq!([s.value(outside, "--y"), s.value(host, "--y"), s.value(outside, "width")], ["3px", "2px", "7px"]);
    let whole = s.page.engine.restyle_stats().full;
    let again = s.shadow_sheet(host, rules);
    assert_eq!(s.value(outside, "--y"), "3px");
    s.page.engine.remove_sheet(sheet);
    assert_eq!(s.value(outside, "--y"), "3px");
    assert_eq!(s.page.engine.restyle_stats().full, whole, "the same registrations change nothing");
    s.page.engine.remove_sheet(again);
    assert_eq!([s.value(outside, "--y"), s.value(outside, "width")], ["calc(2px + 1px)", "auto"]);
}

#[test]
fn a_sheet_with_nothing_but_registrations_restyles_once() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "a")])]);
    p.sheet("#a { --n: calc(1px + 1px) }");
    assert_eq!(p.value(ids[1], "--n"), "calc(1px + 1px)");
    let rules = "@property --n { syntax: '<length>'; inherits: false; initial-value: 0px }";
    p.sheet(rules);
    assert_eq!(p.value(ids[1], "--n"), "2px");
    let whole = p.engine.restyle_stats().full;
    p.sheet(rules);
    assert_eq!(p.value(ids[1], "--n"), "2px");
    assert_eq!(p.engine.restyle_stats().full, whole);
}
