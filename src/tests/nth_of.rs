use super::{Page, Spec};
use crate::{NodeId, Pseudo, State};

const GREEN: &str = "rgb(0, 128, 0)";

fn page(css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(spec);
    p.engine.restyle(&p.dom);
    (p, ids)
}

fn greens(p: &mut Page, nodes: &[NodeId]) -> Vec<usize> {
    (0..nodes.len()).filter(|i| p.value(nodes[*i], "color") == GREEN).collect()
}

fn full(p: &Page) -> u64 {
    p.engine.restyle_stats().full
}

fn list(items: &[&'static [(&'static str, &'static str)]]) -> Vec<Spec<'static>> {
    let mut spec: Vec<Spec<'static>> = vec![("html", None, &[]), ("ul", Some(0), &[])];
    spec.extend(items.iter().map(|attrs| ("li", Some(1), *attrs)));
    spec
}

#[test]
fn hidden_attribute_moves_nth_last_child_of_not_hidden() {
    let css = "li { color: grey } ul > :nth-last-child(1 of :not([hidden])) { color: green }";
    let spec = list(&[&[], &[], &[], &[]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [3]);
    p.set_attr(items[3], "hidden", Some(""));
    assert_eq!(greens(&mut p, &items), [2]);
    p.set_attr(items[2], "hidden", Some(""));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[3], "hidden", None);
    assert_eq!(greens(&mut p, &items), [3]);
    p.set_attr(items[2], "hidden", None);
    assert_eq!(greens(&mut p, &items), [3]);
    assert_eq!(full(&p), before, "a sibling's key in the `of` selector marks the siblings, not the whole page");
}

#[test]
fn nth_of_changes_restyle_the_siblings_and_not_the_rest_of_the_page() {
    let css = "li, p { color: grey } :nth-last-child(1 of :not([hidden])) { color: green } .on { color: green }";
    let mut spec = list(&[&[], &[], &[]]);
    spec.push(("section", Some(0), &[]));
    spec.extend((0..200).map(|_| ("p", Some(5), &[] as &[(&str, &str)])));
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..5].to_vec();
    let far = ids[6];
    assert_eq!(greens(&mut p, &items), [2]);
    let before = p.engine.restyle_stats();
    p.set_attr(items[2], "hidden", Some(""));
    assert_eq!(greens(&mut p, &items), [1]);
    let after = p.engine.restyle_stats();
    assert_eq!(after.full, before.full);
    assert!(after.elements - before.elements <= 3, "only the three list items restyle, got {}", after.elements - before.elements);
    p.set_attr(far, "class", Some("on"));
    assert_eq!(p.value(far, "color"), GREEN);
    let last = p.engine.restyle_stats();
    assert_eq!(last.full, before.full);
    assert!(last.elements - after.elements <= 1, "a class change elsewhere restyles one element, got {}", last.elements - after.elements);
}

#[test]
fn a_sibling_before_or_after_the_subject_moves_nth_child_of() {
    let css = "li { color: grey } li:nth-child(2 of .x) { color: green }";
    let spec = list(&[&[("class", "x")], &[], &[("class", "x")], &[], &[("class", "x")]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [2]);
    p.set_attr(items[1], "class", Some("x"));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[0], "class", None);
    assert_eq!(greens(&mut p, &items), [2]);
    p.set_attr(items[3], "class", Some("x"));
    assert_eq!(greens(&mut p, &items), [2]);
    p.set_attr(items[2], "class", None);
    assert_eq!(greens(&mut p, &items), [3]);
    assert_eq!(full(&p), before);
}

#[test]
fn the_sibling_that_changes_need_not_match_the_subject_compound() {
    let css = "li { color: grey } .foo:nth-child(1 of .a) { color: green }";
    let spec = list(&[&[("class", "a")], &[("class", "foo a")]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    p.set_attr(items[0], "class", None);
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[0], "class", Some("a"));
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    assert_eq!(full(&p), before);
}

#[test]
fn sibling_combinators_inside_of_reach_every_sibling() {
    let css = "li { color: grey } li:nth-last-child(1 of .a + .b) { color: green } li:nth-child(1 of .c ~ .d) { color: green }";
    let spec = list(&[&[("class", "a")], &[("class", "b")], &[], &[("class", "b")]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[2], "class", Some("a"));
    assert_eq!(greens(&mut p, &items), [3], "the earlier match stops being the last one");
    p.set_attr(items[2], "class", None);
    assert_eq!(greens(&mut p, &items), [1]);
    assert_eq!(full(&p), before);

    let spec = list(&[&[], &[("class", "d")], &[], &[("class", "c")], &[("class", "d")]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before_d = full(&p);
    assert_eq!(greens(&mut p, &items), [4]);
    p.set_attr(items[0], "class", Some("c"));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[0], "class", None);
    assert_eq!(greens(&mut p, &items), [4]);
    assert_eq!(full(&p), before_d);
}

#[test]
fn ancestors_inside_of_restyle_their_subtree() {
    let css = "li { color: grey } li:nth-child(2 of .p li) { color: green }";
    let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[]), ("ul", Some(1), &[]), ("li", Some(2), &[]), ("li", Some(2), &[])];
    let (mut p, ids) = page(css, spec);
    let items = ids[3..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    p.set_attr(ids[1], "class", Some("p"));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(ids[1], "class", None);
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    assert_eq!(full(&p), before);
}

#[test]
fn has_inside_of_marks_the_siblings_of_its_anchor() {
    let css = "li { color: grey } li:nth-child(1 of :has(.q)) { color: green } li:nth-last-child(1 of :has(.r)) { color: blue }";
    let spec: &[Spec] =
        &[("html", None, &[]), ("ul", Some(0), &[]), ("li", Some(1), &[]), ("span", Some(2), &[]), ("li", Some(1), &[]), ("span", Some(4), &[])];
    let (mut p, ids) = page(css, spec);
    let items = [ids[2], ids[4]];
    let (first, second) = (ids[3], ids[5]);
    let before = full(&p);
    p.set_attr(second, "class", Some("q"));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(first, "class", Some("q"));
    assert_eq!(greens(&mut p, &items), [0], "the later item stops being the first one with a .q");
    p.set_attr(first, "class", Some("r"));
    assert_eq!(greens(&mut p, &items), [1]);
    assert_eq!(p.value(items[0], "color"), "rgb(0, 0, 255)");
    p.set_attr(second, "class", Some("r"));
    assert_eq!(p.value(items[0], "color"), "rgb(128, 128, 128)", "the earlier item stops being the last one with a .r");
    assert_eq!(p.value(items[1], "color"), "rgb(0, 0, 255)");
    assert_eq!(full(&p), before);
}

#[test]
fn empty_inside_of_follows_text_changes() {
    let css = "li { color: grey } li:nth-child(1 of :empty) { color: green }";
    let spec = list(&[&[], &[]]);
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(&spec);
    let items = ids[2..].to_vec();
    let text = p.text("x");
    p.append(items[0], text);
    assert_eq!(greens(&mut p, &items), [1]);
    let before = full(&p);
    p.detach(text);
    assert_eq!(greens(&mut p, &items), [0]);
    p.append(items[0], text);
    assert_eq!(greens(&mut p, &items), [1]);
    let child = p.element("b");
    p.append(items[1], child);
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    assert_eq!(full(&p), before);
}

#[test]
fn lang_inside_of_marks_the_siblings() {
    let css = "li { color: grey } li:nth-last-child(1 of :lang(fr)) { color: green }";
    let spec = list(&[&[("lang", "fr")], &[("lang", "en")]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [0]);
    p.set_attr(items[1], "lang", Some("fr"));
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[1], "lang", Some("en"));
    assert_eq!(greens(&mut p, &items), [0]);
    assert_eq!(full(&p), before);
}

#[test]
fn a_default_namespace_leaves_the_subject_of_a_nested_selector_free() {
    let spec: &[Spec] = &[("html", None, &[]), ("div", Some(0), &[("class", "c")]), ("p", Some(1), &[("class", "a")])];
    for (selector, matched) in [
        (".a", false),
        ("*|*:is(.a)", true),
        ("*|*:is(.c .a)", false),
        ("*|*:is(*|*.c .a)", true),
        ("*|*:is(:is(.c) .a)", false),
        ("*|*:is(:is(*|*.c .a))", true),
        ("*|*:not(.c .a, *|*:not(.a))", true),
        ("*|*.a:not(*|*:has(.a))", true),
        ("*|*.c:not(*|*:has(.a)) *|*", false),
        ("*|*.c:has(.c .a) *|*", false),
        ("*|*:nth-child(1 of .a)", false),
        ("*|*:nth-child(1 of *|*.a)", true),
        ("*|*:nth-child(1 of :is(.a))", false),
        (".c *|*", false),
    ] {
        let (mut p, ids) = page(&format!("@namespace url(http://example.org/ns); {selector} {{ color: green }}"), spec);
        assert_eq!(!greens(&mut p, &ids[2..]).is_empty(), matched, "{selector}");
    }
}

#[test]
fn a_pseudo_element_alone_is_of_the_default_namespace() {
    for (rule, content) in [("::before", None), ("*|*::before", Some("\"x\"")), ("@namespace url(http://www.w3.org/1999/xhtml); ::before", Some("\"x\""))] {
        let sheet = match rule.starts_with('@') {
            true => format!("{rule} {{ content: 'x' }}"),
            false => format!("@namespace url(http://example.org/ns); {rule} {{ content: 'x' }}"),
        };
        let (mut p, ids) = page(&sheet, &[("html", None, &[])]);
        let found = p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::Before, "content");
        assert_eq!(found.as_deref(), content, "{rule}");
    }
}

#[test]
fn a_malformed_language_tag_is_in_no_language() {
    let html = ("html", None, &[][..]);
    let tags = ["fr", "fr-FR", "fr-x-private", "fr-1", "fr-ninechars", "fr-ninechars-FR", "fr_FR", "fr-", " fr", "f1"];
    let attrs: Vec<[(&str, &str); 1]> = tags.iter().map(|tag| [("lang", *tag)]).collect();
    let spec: Vec<Spec> = std::iter::once(html).chain(attrs.iter().map(|attrs| ("p", Some(0), &attrs[..]))).collect();
    let (mut p, ids) = page("", &spec);
    let found = p.engine.query_all(&p.dom, &[ids[0]], None, ":lang(fr), :lang(f1), :lang(fr-ninechars)").unwrap();
    assert_eq!(found, ids[1..5]);
}

#[test]
fn state_inside_of_marks_the_siblings() {
    let css = "li { color: grey } li:nth-child(1 of :hover) { color: green }";
    let spec = list(&[&[], &[], &[]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    p.engine.set_state(items[2], State::HOVER, true).unwrap();
    assert_eq!(greens(&mut p, &items), [2]);
    p.engine.set_state(items[0], State::HOVER, true).unwrap();
    assert_eq!(greens(&mut p, &items), [0]);
    p.engine.set_state(items[0], State::HOVER, false).unwrap();
    assert_eq!(greens(&mut p, &items), [2]);
    assert_eq!(full(&p), before);
}

#[test]
fn nesting_selector_inside_of_marks_the_siblings() {
    let css = "li { color: grey } .a { li:nth-last-child(1 of &) { color: green } }";
    let spec = list(&[&[("class", "a")], &[("class", "a")], &[]]);
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [1]);
    p.set_attr(items[2], "class", Some("a"));
    assert_eq!(greens(&mut p, &items), [2], "the earlier item stops being the last .a");
    p.set_attr(items[2], "class", None);
    assert_eq!(greens(&mut p, &items), [1]);
    assert_eq!(full(&p), before);
}

#[test]
fn nth_of_left_of_a_combinator_restyles_the_siblings_subtrees() {
    let css = "span { color: grey } li:nth-child(1 of .a) > span { color: green } li:nth-child(2 of .a) + li > span { color: green }";
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("ul", Some(0), &[]),
        ("li", Some(1), &[]),
        ("span", Some(2), &[]),
        ("li", Some(1), &[("class", "a")]),
        ("span", Some(4), &[]),
        ("li", Some(1), &[("class", "a")]),
        ("span", Some(6), &[]),
        ("li", Some(1), &[]),
        ("span", Some(8), &[]),
    ];
    let (mut p, ids) = page(css, spec);
    let spans = [ids[3], ids[5], ids[7], ids[9]];
    let before = full(&p);
    assert_eq!(greens(&mut p, &spans), [1, 3]);
    p.set_attr(ids[2], "class", Some("a"));
    assert_eq!(greens(&mut p, &spans), [0, 2]);
    p.set_attr(ids[2], "class", None);
    assert_eq!(greens(&mut p, &spans), [1, 3]);
    assert_eq!(full(&p), before);
}

#[test]
fn nth_of_inside_has_stays_incremental_within_the_anchor() {
    let css = "ul { color: grey } ul:has(> :nth-child(2 of .a)) { color: green }";
    let spec = list(&[&[("class", "a")], &[], &[]]);
    let (mut p, ids) = page(css, &spec);
    let (ul, items) = (ids[1], ids[2..].to_vec());
    let before = full(&p);
    assert_ne!(p.value(ul, "color"), GREEN);
    p.set_attr(items[2], "class", Some("a"));
    assert_eq!(p.value(ul, "color"), GREEN);
    p.set_attr(items[0], "class", None);
    assert_ne!(p.value(ul, "color"), GREEN);
    assert_eq!(full(&p), before);

    let css = "li { color: grey } li:has(~ :nth-child(2 of .a)) { color: green }";
    let (mut p, ids) = page(css, &spec);
    let items = ids[2..].to_vec();
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
    p.set_attr(items[2], "class", Some("a"));
    assert_eq!(greens(&mut p, &items), [0, 1], "an nth-of beside the anchor counts siblings before the anchor too");
    p.set_attr(items[0], "class", None);
    assert_eq!(greens(&mut p, &items), Vec::<usize>::new());
}

#[test]
fn inserting_and_removing_siblings_moves_nth_of() {
    let css = "li { color: grey } li:nth-last-child(1 of :not([hidden])) { color: green }";
    let spec = list(&[&[], &[("hidden", "")]]);
    let (mut p, ids) = page(css, &spec);
    let (ul, items) = (ids[1], ids[2..].to_vec());
    let before = full(&p);
    assert_eq!(greens(&mut p, &items), [0]);
    let added = p.element("li");
    p.append(ul, added);
    assert_eq!(greens(&mut p, &[items[0], items[1], added]), [2]);
    p.set_attr(added, "hidden", Some(""));
    assert_eq!(greens(&mut p, &[items[0], items[1], added]), [0]);
    p.drop_subtree(added);
    p.detach(items[0]);
    assert_eq!(greens(&mut p, &items[1..]), Vec::<usize>::new());
    p.insert(ul, items[0], 1);
    assert_eq!(greens(&mut p, &items), [0]);
    assert_eq!(full(&p), before);
}
