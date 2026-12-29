use super::Page;
use crate::{CUSTOM_STATES, NodeId, State, TransitionPseudo, VIEW_TRANSITION_TYPE};

struct Transition {
    page: Page,
    html: NodeId,
    body: NodeId,
    root: NodeId,
    groups: Vec<[NodeId; 4]>,
}

fn boxed(classes: &[&str]) -> Vec<Box<str>> {
    classes.iter().map(|class| Box::from(*class)).collect()
}

fn part(page: &mut Page, of: TransitionPseudo, name: &str, classes: &[&str]) -> NodeId {
    let node = page.element("div");
    page.set_attr(node, "part", Some(&of.part(name, &boxed(classes))));
    node
}

impl Transition {
    fn new(css: &str, names: &[(&str, &[&str])]) -> Self {
        let mut page = Page::new();
        page.sheet(css);
        let ids = page.tree(&[("html", None, &[]), ("body", Some(0), &[])]);
        let root = part(&mut page, TransitionPseudo::Root, "", &[]);
        let mut groups = Vec::new();
        for (name, classes) in names {
            let kinds = [TransitionPseudo::Group, TransitionPseudo::ImagePair, TransitionPseudo::Old, TransitionPseudo::New];
            let [group, pair, old, new] = kinds.map(|of| part(&mut page, of, name, classes));
            for (parent, child) in [(root, group), (group, pair), (pair, old), (pair, new)] {
                page.append(parent, child);
            }
            groups.push([group, pair, old, new]);
        }
        page.engine.attach_overlay(ids[0]).unwrap();
        page.append_shadow(ids[0], root);
        Transition { page, html: ids[0], body: ids[1], root, groups }
    }

    fn widths(&mut self) -> Vec<Vec<String>> {
        let groups = self.groups.clone();
        groups.iter().map(|parts| parts.iter().map(|node| self.page.value(*node, "width")).collect()).collect()
    }
}

#[test]
fn the_parts_of_a_transition_are_chosen_by_name_and_class() {
    let mut t = Transition::new(
        "::view-transition { width: 1px } ::view-transition-group(*) { width: 2px } ::view-transition-group(a) { width: 3px }
         ::view-transition-image-pair(*.big) { width: 4px } html::view-transition-old(b.big.wide) { width: 5px } div::view-transition-new(a) { width: 6px }
         ::view-transition-new(.wide) { width: 7px } ::view-transition-new(b.none) { width: 8px } div { width: 9px } ::part(a) { width: 9px }",
        &[("a", &["big"]), ("b", &["big", "wide"])],
    );
    let root = t.root;
    assert_eq!(t.page.value(root, "width"), "1px");
    assert_eq!(t.widths(), [["3px", "4px", "auto", "auto"], ["2px", "4px", "5px", "7px"]]);
}

#[test]
fn a_star_weighs_nothing_and_a_name_or_class_as_much_as_a_type() {
    let mut t = Transition::new(
        "::view-transition-group(a) { width: 1px } ::view-transition-group(*) { width: 2px } ::view-transition-old(.c) { width: 3px }
         ::view-transition-old(*) { width: 4px } ::view-transition-old(a) { width: 5px } ::view-transition-new(a) { width: 6px } ::view-transition-new(*.c) { width: 7px }",
        &[("a", &["c"])],
    );
    assert_eq!(t.widths(), [["1px", "auto", "5px", "7px"]]);
}

#[test]
fn an_only_child_is_a_part_without_its_other_side() {
    let mut t = Transition::new(
        "::view-transition-new(*):only-child { width: 1px } ::view-transition-old(a):not(:only-child) { width: 2px }",
        &[("a", &[]), ("b", &[])],
    );
    assert_eq!(t.widths(), [["auto", "auto", "2px", "auto"], ["auto", "auto", "auto", "auto"]]);
    let old = t.groups[1][2];
    t.page.detach(old);
    let new = t.groups[1][3];
    assert_eq!(t.page.value(new, "width"), "1px");
}

#[test]
fn names_with_spaces_and_escapes_are_one_word() {
    let mut t = Transition::new(
        "::view-transition-group(a\\ b) { width: 1px } ::view-transition-group(\\*) { width: 2px } ::view-transition-group(a\\\\20) { width: 3px }",
        &[("a b", &[]), ("*", &[]), ("a\\20", &[]), ("a", &["b"])],
    );
    let widths: Vec<String> = t.widths().into_iter().map(|parts| parts[0].clone()).collect();
    assert_eq!(widths, ["1px", "2px", "3px", "auto"]);
}

#[test]
fn a_host_with_an_overlay_keeps_its_children() {
    let mut t = Transition::new(
        "html { color: rgb(1, 2, 3) } html.b { color: rgb(4, 5, 6) } body { width: 50% } ::view-transition-group(a) { height: 3px }",
        &[("a", &[])],
    );
    let (html, body, root, group) = (t.html, t.body, t.root, t.groups[0][0]);
    assert_eq!(
        (t.page.value(body, "color"), t.page.value(body, "width"), t.page.value(group, "color")),
        ("rgb(1, 2, 3)".into(), "50%".into(), "rgb(1, 2, 3)".into())
    );
    t.page.set_attr(html, "class", Some("b"));
    assert_eq!((t.page.value(body, "color"), t.page.value(group, "color")), ("rgb(4, 5, 6)".into(), "rgb(4, 5, 6)".into()));
    t.page.detach(root);
    t.page.engine.detach_overlay(html).unwrap();
    t.page.set_attr(html, "class", None);
    assert_eq!(t.page.value(body, "color"), "rgb(1, 2, 3)");
    t.page.engine.attach_overlay(html).unwrap();
    t.page.append_shadow(html, root);
    assert_eq!((t.page.value(body, "color"), t.page.value(group, "height")), ("rgb(1, 2, 3)".into(), "3px".into()));
}

#[test]
fn an_active_transition_and_its_types_are_matched() {
    let mut t = Transition::new(
        ":active-view-transition { width: 1px } html:active-view-transition-type(slide, fade) { height: 2px } :root:active-view-transition-type(slide) body { width: 3px }
         :has(:active-view-transition-type(back)) { opacity: 0.5 }",
        &[],
    );
    let (html, body) = (t.html, t.body);
    let kind = |name: &str| format!("{VIEW_TRANSITION_TYPE}{name}");
    let read = |t: &mut Transition| [(html, "width"), (html, "height"), (body, "width")].map(|(node, name)| t.page.value(node, name));
    t.page.set_attr_ns(html, CUSTOM_STATES, &kind("slide"), Some(""));
    assert_eq!(read(&mut t), ["auto", "auto", "auto"]);
    t.page.engine.set_state(html, State::VIEW_TRANSITION, true).unwrap();
    assert_eq!(read(&mut t), ["1px", "2px", "3px"]);
    t.page.set_attr_ns(html, CUSTOM_STATES, &kind("slide"), None);
    assert_eq!(read(&mut t), ["1px", "auto", "auto"]);
    t.page.set_attr_ns(html, CUSTOM_STATES, &kind("fade"), Some(""));
    assert_eq!(read(&mut t), ["1px", "2px", "auto"]);
}

#[test]
fn a_name_is_none_match_element_or_an_identifier() {
    let mut t = Transition::new(
        "html { view-transition-name: Match-Element; view-transition-class: a auto } body { view-transition-name: b; view-transition-name: auto }",
        &[],
    );
    let (html, body) = (t.html, t.body);
    assert_eq!((t.page.value(html, "view-transition-name"), t.page.value(html, "view-transition-class")), ("match-element".into(), "a auto".into()));
    assert_eq!(t.page.value(body, "view-transition-name"), "b");
}

#[test]
fn selectors_of_transitions_read_back_as_browsers_write_them() {
    let mut page = Page::new();
    for (text, read) in [
        ("::VIEW-transition", "::view-transition"),
        ("::view-transition-group( .foo.bar )", "::view-transition-group(*.foo.bar)"),
        ("::VIEW-transition-Group( Aa )", "::view-transition-group(Aa)"),
        ("::view-transition-old(\\*)", "::view-transition-old(\\*)"),
        ("::view-transition-new(a\\ b.none):only-child", "::view-transition-new(a\\ b.none):only-child"),
        ("::view-transition-image-pair(auto):is(:only-child)", "::view-transition-image-pair(auto):is(:only-child)"),
        ("::view-transition-group-children(-ua-x)", "::view-transition-group-children(-ua-x)"),
        ("a:active-view-transition-type(a,inherit)", "a:active-view-transition-type(a, inherit)"),
        (":not(:Active-View-Transition)", ":not(:active-view-transition)"),
    ] {
        let sheet = page.sheet(&format!("{text} {{}}"));
        assert_eq!(page.engine.rule_info(sheet, &[0]).and_then(|rule| rule.attribute("selectorText").map(str::to_owned)).as_deref(), Some(read), "{text}");
        assert!(page.engine.supports(&format!("selector({text})")), "{text}");
    }
    for text in [
        "::view-transition(*)",
        "::view-transition:only-child",
        "::view-transition:hover",
        "::view-transition::before",
        "::view-transition-group",
        "::view-transition-group()",
        "::view-transition-group(default)",
        "::view-transition-group(a.inherit)",
        "::view-transition-group(a, b)",
        "::view-transition-group(a b)",
        "::view-transition-group(\"a\")",
        "::view-transition-group(*.*)",
        "::view-transition-group(*. cls)",
        "::view-transition-group(*.cls. c)",
        "::view-transition-group(a):hover",
        "::view-transition-group(a):first-child",
        "::view-transition-group(a)::before",
        "::view-transition-group(a) div",
        "::view-transition-group(a).b",
        ":not(::view-transition-group(a))",
        ":has(::view-transition)",
        ":active-view-transition(a)",
        ":active-view-transition-type",
        ":active-view-transition-type()",
        ":active-view-transition-type(*)",
        ":active-view-transition-type(a b)",
    ] {
        assert!(!page.engine.supports(&format!("selector({text})")), "{text}");
    }
}

#[test]
fn a_part_is_written_and_read_as_a_pseudo_element() {
    use crate::TransitionPseudo::{self, Group, New, Root};
    for (of, name, text) in [(Root, "", "::view-transition"), (Group, "Card", "::view-transition-group(Card)"), (New, "1a", "::view-transition-new(\\31 a)")] {
        assert_eq!(of.text(name), text);
        assert_eq!(TransitionPseudo::read(text), Some((of, name.into())));
    }
    assert_eq!(TransitionPseudo::read("::VIEW-transition-group( a )"), Some((Group, "a".into())));
    for text in [
        "",
        ":view-transition",
        "::view-transition()",
        "::view-transition-group",
        "::view-transition-new(*)",
        "::view-transition-new(.a)",
        "::before",
        "::view-transition a",
    ] {
        assert_eq!(TransitionPseudo::read(text), None, "{text}");
    }
}
