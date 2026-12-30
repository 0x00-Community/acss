use super::Page;
use crate::NodeId;

const GREEN: &str = "rgb(0, 128, 0)";
const BLACK: &str = "rgb(0, 0, 0)";

fn page(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet("div { display: block }");
    p.sheet(css);
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "outer")]), ("div", Some(1), &[("id", "c")]), ("p", Some(2), &[])]);
    (p, ids)
}

fn answer(css: &str, query: &str) -> bool {
    let (mut p, ids) = page(&format!("{css} @container {query} {{ p {{ color: green }} }}"));
    p.value(ids[3], "color") == GREEN
}

#[test]
fn a_custom_property_of_the_nearest_element_is_asked() {
    let css = "#outer { --a: 1; --b: x y } #c { --a: 2 }";
    assert!(answer(css, "style(--a: 2)"));
    assert!(!answer(css, "style(--a: 1)"));
    assert!(answer(css, "style(--b: x y)"), "it is inherited");
    assert!(!answer(css, "style(--b: x  y)"), "the text is compared as it is written");
    assert!(answer(css, "style(--a)"));
    assert!(!answer(css, "style(--none)"));
    assert!(answer(css, "not style(--none)"));
    assert!(answer(css, "style(--none: initial)"));
    assert!(!answer(css, "style(--a: initial)"));
    assert!(answer(css, "style((--a: 2) and (--b: x y))"));
    assert!(answer(css, "style((--a: 1) or (--b: x y))"));
    assert!(answer(css, "style(not (--a: 1))"));
    assert!(answer(css, "style(--a: 2) and style(--b)"));
}

#[test]
fn a_named_container_is_asked_without_a_size() {
    let css = "#outer { container-name: far; --a: 1 } #c { --a: 2 }";
    assert!(answer(css, "far style(--a: 1)"));
    assert!(!answer(css, "far style(--a: 2)"));
    assert!(!answer(css, "nope style(--a: 1)"));
    assert!(!answer(css, "nope not style(--a: 1)"), "no container: unknown");
}

#[test]
fn registered_properties_are_compared_by_their_values() {
    let css = "@property --len { syntax: '<length>'; inherits: true; initial-value: 0px } \
               @property --color { syntax: '<color>'; inherits: true; initial-value: black } \
               html { font-size: 10px } #c { font-size: 20px; --len: 2em; --color: rgb(255 0 0) }";
    assert!(answer(css, "style(--len: 40px)"));
    assert!(answer(css, "style(--len: 4rem)"));
    assert!(answer(css, "style(--color: red)"));
    assert!(answer(css, "style(--color: #f00)"));
    assert!(!answer(css, "style(--color: blue)"));
}

#[test]
fn ranges_compare_numbers_of_one_type() {
    let css = "#c { --n: 5; --len: 30px; --t: 2s }";
    assert!(answer(css, "style(--n > 4)"));
    assert!(!answer(css, "style(--n > 5)"));
    assert!(answer(css, "style(1 < --n <= 5)"));
    assert!(answer(css, "style(--len >= calc(10px * 3))"));
    assert!(answer(css, "style(--t = 2000ms)"));
    assert!(answer(css, "style(var(--n) < 6)"));
    assert!(!answer(css, "style(--n < 10px)"));
    assert!(answer(css, "not style(--n < 10px)"));
}

#[test]
fn a_size_can_be_unknown_beside_a_style() {
    let css = "#c { container-type: inline-size; --a: 1 }";
    assert!(answer(css, "(width > 100000px) or style(--a: 1)"));
    assert!(!answer(css, "(width > 0px) and style(--a: 1)"));
}

#[test]
fn a_changed_custom_property_restyles_what_asked_for_it() {
    let (mut p, ids) = page("#c.on { --a: 1 } #c.other { --z: 1 } @container style(--a: 1) { p { color: green } }");
    assert_eq!(p.value(ids[3], "color"), BLACK);
    p.set_attr(ids[2], "class", Some("on"));
    assert_eq!(p.value(ids[3], "color"), GREEN);
    p.set_attr(ids[2], "class", Some("other"));
    assert_eq!(p.value(ids[3], "color"), BLACK);
}

#[test]
fn an_attribute_in_a_query_is_followed() {
    let (mut p, ids) = page("#c { --a: 3 } @container style(--a: attr(data-n type(<number>))) { p { color: green } }");
    assert_eq!(p.value(ids[3], "color"), BLACK);
    p.set_attr(ids[2], "data-n", Some("3"));
    assert_eq!(p.value(ids[3], "color"), GREEN);
    p.set_attr(ids[2], "data-n", Some("4"));
    assert_eq!(p.value(ids[3], "color"), BLACK);
}

#[test]
fn a_font_size_in_a_query_is_followed() {
    let css = "@property --len { syntax: '<length>'; inherits: true; initial-value: 40px } \
               #c.big { font-size: 20px } @container style(--len: 2em) { p { color: green } }";
    let (mut p, ids) = page(css);
    assert_eq!(p.value(ids[3], "color"), BLACK);
    p.set_attr(ids[2], "class", Some("big"));
    assert_eq!(p.value(ids[3], "color"), GREEN);
    p.set_attr(ids[2], "class", None);
    assert_eq!(p.value(ids[3], "color"), BLACK);
}

#[test]
fn a_query_that_grows_ends_at_its_budget() {
    let mut css = String::from("#c { --n: 1; --v0: xxxxxxxxxxxxxxxx; ");
    for i in 1..12 {
        css.push_str(&format!("--v{i}: var(--v{0})var(--v{0})var(--v{0})var(--v{0}); ", i - 1));
    }
    css.push('}');
    let started = std::time::Instant::now();
    let asked = (0..200).map(|_| "(--n: var(--v11))").collect::<Vec<_>>().join(" or ");
    assert!(!answer(&css, &format!("style({asked})")));
    assert!(started.elapsed().as_secs() < 5);
    assert!(answer("#c { --a: 1 }", "style(--a: 1)"));
}

#[test]
fn an_attribute_name_of_an_html_element_is_read_in_lower_case() {
    let css = "#c { --a: \"x\" } p { --own: attr(data-Own) } @container style(--a: attr(data-Name)) { p { color: green } }";
    let (mut p, ids) = page(css);
    p.set_attr(ids[2], "data-name", Some("x"));
    p.set_attr(ids[3], "data-own", Some("y"));
    assert_eq!(p.value(ids[3], "color"), GREEN);
    assert_eq!(p.value(ids[3], "--own"), "\"y\"");
}

#[test]
fn values_too_long_to_read_again_and_again_are_not() {
    let long = "x".repeat(1_500_000);
    let list = |item: &str, times: usize| vec![item; times].join(" or ");
    let started = std::time::Instant::now();
    assert!(!answer(&format!("#c {{ --n: 1; --big: {long} }}"), &format!("style({})", list("(--n: var(--big))", 20_000))));
    assert!(!answer(&format!("#outer {{ --big: {long} }} #c {{ --big: {long}y }}"), &format!("style({})", list("(--big: inherit)", 20_000))));
    let (mut p, ids) = page(&format!("#c {{ --n: 1 }} @container style({}) {{ p {{ color: green }} }}", list("(--n: attr(data-big type(<number>)))", 20_000)));
    p.set_attr(ids[2], "data-big", Some(&long));
    assert_eq!(p.value(ids[3], "color"), BLACK);
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}

#[test]
fn queries_nest_with_sizes_and_selectors() {
    let (mut p, ids) = page(
        "#c { container-type: inline-size; --a: 1 } \
         @container (width > 100px) { @container style(--a: 1) { p { color: green } } } \
         @container style(--a: 1) { p { &:hover { color: red } margin-left: 3px } }",
    );
    assert_eq!(p.value(ids[3], "margin-left"), "3px");
    assert_eq!(p.value(ids[3], "color"), BLACK);
    p.dom.sizes.insert(ids[2].as_u64(), (200.0, 10.0));
    assert!(p.engine.containers_changed(&p.dom));
    assert_eq!(p.value(ids[3], "color"), GREEN);
}

#[test]
fn queries_that_count_the_containers_siblings_follow_them() {
    let (mut p, ids) = page(
        "@property --a { syntax: '<number>'; inherits: false; initial-value: 0 } #c { container-type: inline-size; --a: 2 } \
         @container (width = calc(100px * sibling-count())) { p { color: green } } \
         @container style(--a: calc(sibling-index())) { p { margin-left: 3px } }",
    );
    p.dom.sizes.insert(ids[2].as_u64(), (200.0, 10.0));
    assert_eq!((p.value(ids[3], "color").as_str(), p.value(ids[3], "margin-left").as_str()), (BLACK, "0px"));
    let extra = p.element("div");
    p.insert(ids[1], extra, 0);
    assert_eq!((p.value(ids[3], "color").as_str(), p.value(ids[3], "margin-left").as_str()), (GREEN, "3px"));
    p.detach(extra);
    assert_eq!((p.value(ids[3], "color").as_str(), p.value(ids[3], "margin-left").as_str()), (BLACK, "0px"));
}
