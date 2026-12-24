use super::{Page, Spec};
use crate::properties::Affects;
use crate::{NodeId, Origin};

const UA: &str = "button { appearance: auto; background-color: #efefef; border: 2px outset #767676 }";

fn controls(author: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.engine.add_sheet(UA, Origin::UserAgent, "", None).unwrap();
    p.sheet(author);
    let ids = p.tree(spec);
    p.engine.restyle(&p.dom);
    (p, ids)
}

fn author_box(p: &mut Page, node: NodeId) -> (bool, bool) {
    p.engine.restyle(&p.dom);
    let style = p.engine.style(node).unwrap();
    (style.has_author_background(), style.has_author_border())
}

const NEITHER: (bool, bool) = (false, false);
const BACKGROUND: (bool, bool) = (true, false);
const BORDER: (bool, bool) = (false, true);

#[test]
fn a_winning_author_declaration_marks_the_box_as_the_authors() {
    let cases = [
        ("", NEITHER),
        ("color: red; padding: 1px; outline: 1px solid red; box-shadow: 0 0 1px red", NEITHER),
        ("background: #efefef", BACKGROUND),
        ("background-image: linear-gradient(red, blue)", BACKGROUND),
        ("background-image: none", BACKGROUND),
        ("background: inherit", BACKGROUND),
        ("background: initial", BACKGROUND),
        ("background-color: unset", BACKGROUND),
        ("background-position: 0 0", BACKGROUND),
        ("background-size: auto", BACKGROUND),
        ("background-clip: border-box", BACKGROUND),
        ("background-origin: padding-box", BACKGROUND),
        ("background-attachment: scroll", BACKGROUND),
        ("background-repeat: repeat", NEITHER),
        ("background-blend-mode: normal", NEITHER),
        ("border-color: red", BORDER),
        ("border-top-color: red", BORDER),
        ("border-inline-start-color: red", BORDER),
        ("border-width: 2px", BORDER),
        ("border-block-width: 2px", BORDER),
        ("border-style: outset", BORDER),
        ("border-radius: 0", BORDER),
        ("border-start-start-radius: 0", BORDER),
        ("border-image-source: none", BORDER),
        ("border-image-slice: 1", BORDER),
        ("corner-shape: round", NEITHER),
        ("border: 2px outset; background: red", (true, true)),
        ("all: unset", (true, true)),
        ("all: revert", NEITHER),
        ("background: revert", NEITHER),
        ("background: revert !important", NEITHER),
        ("background: revert-layer", NEITHER),
        ("border: revert", NEITHER),
        ("border-color: revert-rule", NEITHER),
        ("background: revert; background-image: none", BACKGROUND),
        ("background-color: #efefef !important", BACKGROUND),
        ("--x: #efefef; background: var(--x)", BACKGROUND),
        ("background: var(--missing)", BACKGROUND),
        ("background: var(--missing, revert)", NEITHER),
    ];
    for (css, want) in cases {
        let (mut p, ids) = controls(&format!("button.a {{ {css} }}"), &[("button", None, &[("class", "a")]), ("button", Some(0), &[])]);
        assert_eq!(author_box(&mut p, ids[0]), want, "rule {css:?}");
        p.engine.set_inline_style(ids[1], Some(css)).unwrap();
        assert_eq!(author_box(&mut p, ids[1]), want, "inline {css:?}");
    }
}

#[test]
fn only_the_origin_that_wins_counts_for_the_author_box() {
    let (mut p, ids) = controls("button { background: red } @layer a { i { border-width: 1px } }", &[("button", None, &[]), ("i", Some(0), &[])]);
    assert_eq!(author_box(&mut p, ids[0]), BACKGROUND);
    assert_eq!(author_box(&mut p, ids[1]), BORDER);
    p.engine.add_sheet("i { border-width: 1px !important }", Origin::User, "", None).unwrap();
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    p.engine.set_hints(ids[1], Some("background-color: red; border-width: 3px")).unwrap();
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    p.engine.add_sheet("button { background: blue !important }", Origin::UserAgent, "", None).unwrap();
    assert_eq!(author_box(&mut p, ids[0]), NEITHER);
}

#[test]
fn animations_and_transitions_leave_the_author_box_as_it_is_without_them() {
    let css = "
        @keyframes box { from, to { background-color: red; border-top-color: red } }
        .anim { animation: box 1000s }
        .set { background-color: revert; background-color: #efefef }
        .var { border-top-color: var(--missing, revert) }
        .moves { transition: background-color 1000s }
    ";
    let spec: &[Spec] = &[
        ("div", None, &[]),
        ("button", Some(0), &[("class", "anim")]),
        ("button", Some(0), &[("class", "anim set")]),
        ("button", Some(0), &[("class", "anim var")]),
        ("button", Some(0), &[("class", "moves")]),
    ];
    let (mut p, ids) = controls(css, spec);
    p.engine.set_time(1000.0);
    assert_eq!(p.value(ids[1], "background-color"), "rgb(255, 0, 0)");
    assert_eq!(p.value(ids[3], "border-top-color"), "rgb(255, 0, 0)");
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    assert_eq!(author_box(&mut p, ids[2]), BACKGROUND);
    assert_eq!(author_box(&mut p, ids[3]), NEITHER);
    p.engine.set_inline_style(ids[4], Some("background-color: blue")).unwrap();
    p.engine.restyle(&p.dom);
    p.engine.set_time(500_000.0);
    assert_ne!(p.value(ids[4], "background-color"), "rgb(0, 0, 255)");
    assert_eq!(author_box(&mut p, ids[4]), BACKGROUND);
    p.engine.set_inline_style(ids[4], None).unwrap();
    assert_eq!(author_box(&mut p, ids[4]), NEITHER);
}

#[test]
fn restating_a_ua_value_repaints_the_control() {
    let (mut p, ids) = controls("", &[("button", None, &[]), ("i", Some(0), &[])]);
    p.engine.take_changes();
    let before = p.engine.style(ids[0]).unwrap();
    p.engine.set_inline_style(ids[0], Some("background-color: #efefef")).unwrap();
    assert_eq!(author_box(&mut p, ids[0]), BACKGROUND);
    let after = p.engine.style(ids[0]).unwrap();
    assert!(before.groups == after.groups);
    assert!(*before != *after);
    let changes: Vec<_> = p.engine.take_changes().0.iter().map(|c| (c.node, c.impact)).collect();
    assert_eq!(changes, [(ids[0], Affects::Repaint)]);
}
