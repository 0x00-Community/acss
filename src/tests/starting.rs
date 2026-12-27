use super::{Page, Spec};
use crate::NodeId;
use crate::Pseudo;
use crate::tree::State;

const SPEC: &[Spec] = &[("body", None, &[]), ("div", Some(0), &[("id", "t"), ("class", "gone")]), ("p", Some(1), &[]), ("q", Some(2), &[])];

fn page(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(".gone { display: none }");
    p.sheet(css);
    let ids = p.tree(SPEC);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    (p, ids)
}

fn show(p: &mut Page, node: NodeId) {
    p.engine.set_time(100.0);
    p.set_attr(node, "class", None);
}

fn left(css: &str) -> String {
    let (mut p, ids) = page(css);
    show(&mut p, ids[1]);
    p.value(ids[1], "left");
    p.engine.set_time(5100.0);
    p.value(ids[1], "left")
}

const MOVES: &str = "div { transition: left 10s linear; left: 100px }";

#[test]
fn an_element_shown_for_the_first_time_starts_from_its_starting_style() {
    let (mut p, ids) = page(&format!("{MOVES} @starting-style {{ div {{ left: 0px }} }}"));
    assert_eq!(p.value(ids[1], "left"), "100px", "no transition while it is not shown");
    show(&mut p, ids[1]);
    assert_eq!(p.value(ids[1], "left"), "0px");
    p.engine.set_time(2600.0);
    assert_eq!(p.value(ids[1], "left"), "25px");
    p.set_attr(ids[1], "title", Some("x"));
    assert_eq!(p.value(ids[1], "left"), "25px");
    p.engine.set_time(10100.0);
    assert_eq!(p.value(ids[1], "left"), "100px");
    p.set_attr(ids[1], "style-less", Some(""));
    p.engine.set_time(20000.0);
    assert_eq!(p.value(ids[1], "left"), "100px", "only the first style starts from it");
    p.set_attr(ids[1], "class", Some("gone"));
    p.engine.restyle(&p.dom);
    p.set_attr(ids[1], "class", None);
    assert_eq!(p.value(ids[1], "left"), "0px", "shown again, it starts again");
    p.engine.set_time(25000.0);
    assert_eq!(p.value(ids[1], "left"), "50px");
    p.detach(ids[1]);
    p.engine.restyle(&p.dom);
    p.append(ids[0], ids[1]);
    assert_eq!(p.value(ids[1], "left"), "0px", "inserted, it starts again");
}

#[test]
fn starting_rules_have_their_place_in_the_cascade() {
    for (css, want) in [
        ("@starting-style { div { left: 0px } } div { left: 100px }", "100px"),
        ("div { left: 100px } @starting-style { div { left: 0px } }", "50px"),
        ("@starting-style { #t { left: 0px } } div { left: 100px }", "50px"),
        ("div { left: 100px; @starting-style { left: 0px } }", "50px"),
        ("div { left: 100px } @starting-style { div { left: 0px !important } }", "50px"),
        ("div { left: 100px !important } @starting-style { div { left: 0px } }", "100px"),
        ("div { left: 100px } @starting-style { div { left: 0px; display: none } }", "100px"),
        ("div { left: 100px } @media (min-width: 1px) { @starting-style { @supports (left: 0) { div { left: 0px } } } }", "50px"),
        (
            "@layer a, b; @layer a { @starting-style { div { left: 40px } } } @layer b { div { left: 100px } @starting-style { div { left: revert-layer } } }",
            "70px",
        ),
        ("@starting-style { @layer a; } @layer b { div { left: 100px } } @layer a { div { left: 7px } }", "100px"),
    ] {
        assert_eq!(left(&format!("div {{ transition: left 10s linear }} {css}")), want, "{css}");
    }
}

#[test]
fn a_sheet_added_later_brings_its_starting_rules() {
    let (mut p, ids) = page(MOVES);
    p.sheet("@starting-style { div { left: 0px } }");
    p.engine.restyle(&p.dom);
    show(&mut p, ids[1]);
    assert_eq!(p.value(ids[1], "left"), "0px");
    p.engine.set_time(5100.0);
    assert_eq!(p.value(ids[1], "left"), "50px");
}

#[test]
fn a_starting_style_inherits_from_where_its_parent_is_going() {
    let css = "div { color: rgb(200, 0, 0); transition: color 10s linear } q { color: rgb(0, 100, 0); transition: color 10s linear }
               @starting-style { div { color: rgb(0, 0, 0) } q { color: inherit } }";
    let (mut p, ids) = page(css);
    show(&mut p, ids[1]);
    assert_eq!(p.value(ids[3], "color"), "rgb(200, 0, 0)");
    p.engine.set_time(5100.0);
    let colors = [ids[1], ids[2], ids[3]].map(|n| p.value(n, "color"));
    assert_eq!(colors, ["rgb(100, 0, 0)", "rgb(100, 0, 0)", "rgb(100, 50, 0)"]);
}

#[test]
fn pseudo_elements_have_starting_styles() {
    let css = "div::before { content: ''; left: 100px; transition: left 10s linear } @starting-style { div::before { left: 0px } div::after { content: 'x' } }";
    let (mut p, ids) = page(css);
    show(&mut p, ids[1]);
    p.engine.restyle(&p.dom);
    p.engine.set_time(5100.0);
    p.engine.restyle(&p.dom);
    assert_eq!(p.engine.pseudo_style(ids[1], Pseudo::Before).and_then(|s| s.value("left")).as_deref(), Some("50px"));
    assert!(p.engine.pseudo_style(ids[1], Pseudo::After).is_none(), "a starting rule generates no box");
}

#[test]
fn what_a_container_decides_after_layout_is_still_the_first_style() {
    let css = "body { container-type: inline-size } p { transition: left 10s linear, top 10s linear; left: 1px; top: 100px }
               @starting-style { p { top: 7px } } @container (width > 300px) { p { left: 100px } @starting-style { p { top: 0px } } }";
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(SPEC);
    let [body, moved] = [ids[0], ids[2]];
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    p.dom.sizes.insert(body.as_u64(), (400.0, 10.0));
    assert!(p.engine.containers_changed(&p.dom));
    p.engine.restyle(&p.dom);
    assert!(!p.engine.containers_changed(&p.dom));
    let started: Vec<_> = p.engine.take_events().into_iter().map(|e| (e.kind, e.name.to_string())).collect();
    assert_eq!(started, [(crate::EventKind::TransitionRun, "top".to_owned()), (crate::EventKind::TransitionStart, "top".to_owned())]);
    p.engine.set_time(5000.0);
    assert_eq!([p.value(moved, "left"), p.value(moved, "top")], ["100px", "50px"]);
    p.dom.sizes.insert(body.as_u64(), (200.0, 10.0));
    p.engine.restyle(&p.dom);
    assert!(p.engine.containers_changed(&p.dom));
    assert_eq!(p.value(moved, "left"), "100px");
    p.engine.set_time(10000.0);
    assert_eq!(p.value(moved, "left"), "50.5px", "a later change of the container is a change");
}

const DIALOG: &str = "p { display: none; opacity: 0; transition: opacity 1s linear, display 1s allow-discrete, overlay 1s allow-discrete }
    p:popover-open { display: block; opacity: 1 } @starting-style { p:popover-open { opacity: 0 } }
    ::backdrop { background-color: rgb(0 0 0 / 0); transition: background-color 1s linear }
    p:popover-open::backdrop { background-color: rgb(0 0 0 / 1) }
    @starting-style { p:popover-open::backdrop { background-color: rgb(0 0 0 / 0) } }";

#[test]
fn a_box_leaves_the_top_layer_when_its_overlay_has_ended() {
    let (mut p, ids) = page(DIALOG);
    let look = |p: &mut Page| {
        p.engine.restyle(&p.dom);
        let backdrop = p.engine.pseudo_style(ids[2], Pseudo::Backdrop).and_then(|s| s.value("background-color"));
        let own = ["overlay", "display", "position", "opacity"].map(|name| p.value(ids[2], name));
        (own.join(" "), backdrop)
    };
    p.set_attr(ids[1], "class", None);
    assert_eq!(look(&mut p), ("none none static 0".into(), None));
    p.engine.replace_state(ids[2], State::POPOVER_OPEN).unwrap();
    assert_eq!(look(&mut p), ("auto block absolute 0".into(), Some("rgba(0, 0, 0, 0)".into())));
    p.engine.set_time(500.0);
    assert_eq!(look(&mut p), ("auto block absolute 0.5".into(), Some("rgba(0, 0, 0, 0.5)".into())));
    p.engine.set_time(2000.0);
    assert_eq!(look(&mut p).1.as_deref(), Some("rgb(0, 0, 0)"));
    p.engine.replace_state(ids[2], State::empty()).unwrap();
    assert_eq!(look(&mut p), ("auto block absolute 1".into(), Some("rgb(0, 0, 0)".into())));
    p.engine.set_time(2500.0);
    assert_eq!(look(&mut p), ("auto block absolute 0.5".into(), Some("rgba(0, 0, 0, 0.5)".into())));
    p.engine.set_time(3000.0);
    assert_eq!(look(&mut p), ("none none static 0".into(), None));
}

#[test]
fn a_page_does_not_say_what_is_over_it() {
    let (mut p, ids) = page("body { overlay: auto } p { overlay: none !important } ::backdrop { overlay: auto }");
    p.set_attr(ids[1], "class", None);
    p.engine.replace_state(ids[2], State::MODAL).unwrap();
    assert_eq!((p.value(ids[0], "overlay"), p.value(ids[2], "overlay")), ("none".into(), "auto".into()));
    assert_eq!(p.engine.pseudo_style(ids[2], Pseudo::Backdrop).unwrap().value("overlay").as_deref(), Some("none"));
}

#[test]
fn a_backdrop_comes_with_its_box() {
    let (mut p, ids) = page(
        "p, p::backdrop { opacity: .5; transition: overlay 1s step-end allow-discrete, opacity 1s linear } p::backdrop { opacity: 0 }
         p:popover-open, p:popover-open::backdrop { opacity: 1 }",
    );
    let look = |p: &mut Page, time: f64| {
        p.engine.set_time(time);
        p.engine.restyle(&p.dom);
        p.engine.pseudo_style(ids[2], Pseudo::Backdrop).and_then(|s| s.value("opacity"))
    };
    p.set_attr(ids[1], "class", None);
    p.engine.restyle(&p.dom);
    p.engine.replace_state(ids[2], State::POPOVER_OPEN).unwrap();
    assert_eq!([0.0, 500.0, 1500.0].map(|t| look(&mut p, t)), [None, None, Some("1".into())]);
    p.engine.replace_state(ids[2], State::empty()).unwrap();
    assert_eq!([2000.0, 2500.0, 3500.0].map(|t| look(&mut p, t)), [Some("1".into()), Some("0.5".into()), None]);
}

#[test]
fn a_backdrop_that_is_not_shown_has_only_the_styles_of_the_page() {
    let mut p = Page::new();
    p.engine.add_sheet("::backdrop { display: block; position: fixed; top: 0; background: gray }", crate::Origin::UserAgent, "", None).unwrap();
    p.sheet("p::backdrop { color: red; left: 3px }");
    let ids = p.tree(SPEC);
    p.engine.set_time(0.0);
    let look = |p: &mut Page| {
        p.engine.restyle(&p.dom);
        let style = p.engine.style_of_ungenerated(&p.dom, ids[2], Pseudo::Backdrop).unwrap();
        ["position", "top", "left", "background-color", "color"].map(|name| style.value(name).unwrap()).join(" ")
    };
    assert_eq!(look(&mut p), "absolute auto 3px rgba(0, 0, 0, 0) rgb(255, 0, 0)");
    p.engine.replace_state(ids[2], State::MODAL).unwrap();
    assert_eq!(look(&mut p), "fixed 0px 3px rgb(128, 128, 128) rgb(255, 0, 0)");
}
