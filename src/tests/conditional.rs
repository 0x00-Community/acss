use super::Page;
use crate::{Device, NodeId};

const GREEN: &str = "rgb(0, 128, 0)";
const RED: &str = "rgb(255, 0, 0)";

const REGISTERED: &str = "@property --length { syntax: '<length>'; inherits: false; initial-value: 3px }
    @property --color { syntax: '<color>'; inherits: true; initial-value: blue }";

fn page(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet("div, p { display: block }");
    p.sheet(REGISTERED);
    p.sheet(css);
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "outer")]), ("p", Some(1), &[("data-foo", "30px"), ("data-loop", "var(--p)")])]);
    (p, ids)
}

fn value(declarations: &str, value: &str) -> String {
    let (mut p, ids) = page(&format!("#outer {{ --o: 1; --i: o }} p {{ font-size: 30px; --i: i; {declarations}; --p: {value} }}"));
    p.value(ids[2], "--p")
}

#[test]
fn the_first_branch_whose_condition_holds_is_taken() {
    assert_eq!(value("--x: 3", "if(style(--x: 3): a; else: b)"), "a");
    assert_eq!(value("--x: 1", "if(style(--x: 3): a; else: b)"), "b");
    assert_eq!(value("--x: 2", "if(style(--x: 1): a; style(--x: 2): b; else: c;)"), "b");
    assert_eq!(value("--x: 2", "if(style(--x: 1): a; else: b; style(--x: 2): c)"), "b");
    assert_eq!(value("--x: 2", "[if(style(--x: 1): a; style(--x: 2): ; else: c;)]"), "[]");
    assert_eq!(value("--x: 1", "if(style(--x):a)if(style(--x):b)"), "a/**/b");
    assert_eq!(value("--x: 1", "if(style(--y): a)"), "", "no branch is taken");
    assert_eq!(value("--x: 1", "f(if(style(--x): if(style(--y): a; else: b)), c)"), "f(b, c)");
}

#[test]
fn conditions_are_joined_and_grouped() {
    let holds = |condition: &str| value("--x: 3; --y: 4", &format!("if({condition}: a; else: b)")) == "a";
    assert!(holds("style(--x: 3) and style(--y: 4)"));
    assert!(!holds("style(--x: 3) and style(--y: 3)"));
    assert!(!holds("style(--x: 0) or (style(--x: 3) and not style(--y: 3))"), "`not` stands alone");
    assert!(holds("style(--x: 0) or (style(--x: 3) and (not style(--y: 3)))"));
    assert!(holds("not style(--none)"));
    assert!(!holds("not style(color: red)"), "what is not known is not false");
    assert!(!holds("style(--x) and invalid"));
    assert!(!holds("invalid or style(--x)"));
    assert!(!holds("style(--x) or style(--y) and style(--x)"));
    assert!(holds("style((--x: 3) and (not (--y: 3)))"));
}

#[test]
fn a_style_query_compares_with_the_elements_own_values() {
    let holds = |declarations: &str, query: &str| value(declarations, &format!("if(style({query}): a; else: b)")) == "a";
    assert!(holds("--length: 30px", "--length: 1em"));
    assert!(holds("--length: 1em", "--length: 30px"));
    assert!(holds("--length: calc(1px + 1px)", "--length: 2px"));
    assert!(holds("--length: 5px", "--length > 4px"));
    assert!(!holds("--length: 30", "--length: 30px"));
    assert!(holds("", "--length: initial"));
    assert!(holds("--color: green", "--color: rgb(0, 128, 0)"));
    assert!(holds("--i: o", "--i: inherit"));
    assert!(!holds("", "--i: inherit"));
    assert!(holds("", "--none: initial"));
    assert!(!holds("", "--none: var(--none)"));
    assert!(holds("", "not (--none: var(--none))"));
    assert!(holds("--x: 3; --y: 3", "--x: var(--y)"));
    assert!(holds("--x: 30px", "--x: attr(data-foo type(<length>))"));
    assert!(holds("--x: 5; --y: 3", "calc(var(--x) + 1) >= var(--y)"));
}

#[test]
fn the_condition_is_substituted_before_it_is_read() {
    assert_eq!(value("--else: else", "if(var(--else): a; else: b)"), "a");
    assert_eq!(value("--c: style(--o: 1)", "if(var(--c): a; else: b)"), "a");
    assert_eq!(value("", "if(var(--none): a; else: b)"), "b");
}

#[test]
fn malformed_functions_make_the_declaration_invalid() {
    for text in ["if()", "if(style(--o))", "if(style(--o) a)", "if(: a)", "if(style(--o): a!)", "if(!style(--o): a)", "if(style(--o): a;; else: b)"] {
        assert_eq!(value("--p: kept", text), "kept", "{text}");
    }
}

#[test]
fn a_reference_that_is_followed_makes_a_cycle() {
    for text in [
        "if(style(--o): var(--p); else: b)",
        "if(style(--p): a; else: b)",
        "if(style(--q: 3): a; else: b)",
        "if(style(--o: var(--p)): a; else: b)",
        "if(style(--o: attr(data-loop type(*))): a; else: b)",
        "if(style(not (--p)): a; else: b)",
    ] {
        assert_eq!(value("--q: var(--p)", text), "", "{text}");
    }
    assert_eq!(value("--q: var(--p)", "if(style(--o: 2): var(--p); else: b)"), "b");
    assert_eq!(value("--q: var(--p)", "if(style(--o: 1): a; style(--q: 3): var(--p))"), "a");
    assert_eq!(value("--q: var(--r); --r: var(--q)", "if(style(--q): a; else: b)"), "b", "a cycle of others only makes them invalid");
    assert_eq!(value("--q: var(--q)", "if(style(--o: var(--q)): a; else: b)"), "b");
}

#[test]
fn media_and_supports_are_conditions_too() {
    let holds = |condition: &str| value("--x: 3", &format!("if({condition}: a; else: b)")) == "a";
    assert!(holds("media(width > 700px)"));
    assert!(!holds("media(max-width: 700px)"));
    assert!(holds("media((width > 700px) and (color))"));
    assert!(holds("media(screen)") && !holds("media(print)"));
    assert!(!holds("media(screen, print)"));
    assert!(holds("supports(display: flex)") && !holds("supports(display: nope)"));
    assert!(holds("supports((display: flex) and (not (color: nope)))"));
    assert!(holds("supports(selector(a > b))") && !holds("supports(selector(a >))"));
    assert!(!holds("supports(width: 30)"));
    assert!(holds("(media(print) and style(--x)) or supports(display: grid)"));
}

#[test]
fn a_property_takes_the_value_of_the_branch() {
    let (mut p, ids) = page(
        "#outer { --x: 1; --length: 16px; font-size: if(style(--length: 1em): 40px; else: 20px); color: red; width: if(style(--length: 0.4em): 2em; else: 1px) }
         p { color: red; color: if(style(--x: 1): green; else: blue); margin: if(style(--x: 2): 1px 2px; else: 3px 4px) }",
    );
    assert_eq!(p.value(ids[1], "font-size"), "40px", "a font property measures with the parent's font");
    assert_eq!(p.value(ids[1], "width"), "80px", "the others with its own");
    assert_eq!(p.value(ids[2], "color"), GREEN);
    assert_eq!(p.value(ids[2], "margin-left"), "4px");
    p.engine.set_inline_style(ids[1], Some("--x: 2")).unwrap();
    assert_eq!(p.value(ids[2], "margin-left"), "2px");
    assert_ne!(p.value(ids[2], "color"), GREEN);
}

#[test]
fn a_custom_property_measures_with_the_elements_own_font() {
    let (mut p, ids) = page(
        "#outer { font-size: 10px } p { --length: 2em; --at: if(style(--length = 40px): own; style(--length = 20px): parents); font-size: 20px;
         --tint: if(style(--color: rgb(255, 0, 0)): red); --color: currentcolor; color: red }",
    );
    assert_eq!(p.value(ids[2], "--at"), "own");
    assert_eq!(p.value(ids[2], "--tint"), "red");
}

#[test]
fn media_conditions_follow_the_device() {
    let (mut p, ids) = page("p { --p: if(media(width > 850px): wide; else: narrow); color: if(media(prefers-color-scheme: dark): red; else: green) }");
    assert_eq!((p.value(ids[2], "--p").as_str(), p.value(ids[2], "color").as_str()), ("narrow", GREEN));
    let before = p.engine.restyle_stats().full;
    p.engine.set_device(Device { width: 900.0, ..Device::default() });
    assert_eq!(p.value(ids[2], "--p"), "wide");
    assert_eq!(p.engine.restyle_stats().full, before, "only what asked is restyled");
    p.engine.set_device(Device { width: 900.0, dark: true, ..Device::default() });
    assert_eq!(p.value(ids[2], "color"), RED);
}

#[test]
fn a_condition_that_reads_an_attribute_taints_the_result() {
    let (mut p, ids) = page(
        "p { --x: 30px; --y: 1; background-image: image-set(if(style(--x: attr(data-foo type(*))): url(a.png)));
         border-image-source: image-set(if(style(--y): url(a.png); style(--x: attr(data-foo type(*))): url(b.png)));
         list-style-image: image-set(if(style(--x: attr(data-loop)): url(b.png); else: url(a.png))) }",
    );
    assert_eq!(p.value(ids[2], "background-image"), "none");
    assert_ne!(p.value(ids[2], "border-image-source"), "none", "the second condition was not read");
    assert_eq!(p.value(ids[2], "list-style-image"), "none");
}

#[test]
fn nested_functions_end_at_the_limits() {
    let deep = format!("{}a{}", "if(style(--o): ".repeat(400), ")".repeat(400));
    assert_eq!(value("", &deep), "");
    let conditions = format!("{}--o{}", "(".repeat(400), ")".repeat(400));
    assert_eq!(value("", &format!("if(style({conditions}): a; else: b)")), "");
    let name = format!("--{}", "n".repeat(100_000));
    let randoms = "random(property-scoped, 0, 1) ".repeat(1000);
    let (mut p, ids) = page(&format!("p {{ {name}: if(style(--o: {randoms}): a; else: b); --p: after }}"));
    assert_eq!((p.value(ids[2], &name).as_str(), p.value(ids[2], "--p").as_str()), ("", "after"));
    let (mut p, ids) = page(&format!("@property {name} {{ syntax: '<number>+'; inherits: true; initial-value: 7 }} p {{ {name}: {randoms}; --p: after }}"));
    assert_eq!((p.value(ids[2], &name).as_str(), p.value(ids[2], "--p").as_str()), ("7", "after"));
    let many: String = (0..5000).map(|i| format!("style(--o: {i}{i}): x;")).collect();
    assert_eq!(value("", &format!("if({many} else: b)")), "b");
}

#[test]
fn random_values_in_conditions_have_keys_of_their_own() {
    let (mut p, ids) = page(
        "div, p {
            --less: if(style(random(1, 10) < random(11, 30)): a; else: b);
            --r1: random(1, 10); --r2: random(11, 30);
            --names: if(style(var(--r1) < var(--r2)): a; else: b);
            --same: if(style(random(0, 1) = random(0, 1)): a; else: b);
            --scoped: if(style(random(property-scoped, 0, 1) = random(property-scoped, 0, 1)): a; else: b);
            --one: if(style(random(--k, 0, 1) = random(--k, 0, 1)): a; else: b);
            --in-order: if(style(random(--k property-index-scoped, 0, 1) = random(--k ua---in-order-1025, 0, 1)): a; else: b);
            --left: if(else: random(1, 10));
            width: if(style(random(0px, 100px) < 0px): 1px; else: random(0px, 100px)); height: random(0px, 100px) }",
    );
    for id in [ids[1], ids[2]] {
        for (name, want) in
            [("--less", "a"), ("--names", "a"), ("--same", "b"), ("--scoped", "a"), ("--one", "a"), ("--in-order", "a"), ("--left", "random(1, 10)")]
        {
            assert_eq!(p.value(id, name), want, "{name}");
        }
    }
    assert_ne!(p.value(ids[1], "width"), p.value(ids[2], "width"));
    assert_ne!(p.value(ids[1], "width"), p.value(ids[1], "height"));
}

#[test]
fn a_style_query_of_a_container_takes_no_random_values() {
    let (mut p, ids) = page("@container style(random(--k, 1, 10) > 0) { p { width: 1px } } @container style(10 > 0) { p { height: 1px } }");
    assert_eq!((p.value(ids[2], "width").as_str(), p.value(ids[2], "height").as_str()), ("auto", "1px"));
}

#[test]
fn animated_custom_properties_stay_tainted_by_attributes() {
    let css = "@property --n { syntax: '<length>'; inherits: false; initial-value: 0px }
        @property --s { syntax: '<string>'; inherits: true; initial-value: 'x' }
        @keyframes neutral-start { to { --n: 0px } }
        @keyframes neutral-end { from { --n: 0px } }
        @keyframes own { from { --n: attr(data-foo type(<length>)) } to { --n: 40px } }
        @keyframes plain { from { --n: 40px } to { --n: 50px } }
        @keyframes add { from, to { --n: 0px } }
        @keyframes text { from { --s: 'y' } to { --s: attr(id) } }
        p { animation: 100s linear }";
    let moving = "background-image: if(style(--n >= 10px): url(a.png); else: none)";
    let cases = [
        ("--n: attr(data-foo type(<length>)); animation-name: neutral-start", "none"),
        ("--n: attr(data-foo type(<length>)); animation-name: neutral-end", "none"),
        ("animation-name: own", "none"),
        ("--n: attr(data-foo type(<length>)); animation-name: add; animation-composition: add", "none"),
        ("--n: attr(data-foo type(<length>)); animation-name: plain", "url"),
        ("--n: 20px; animation-name: neutral-start", "url"),
        ("--n: attr(data-foo type(<length>)); animation-name: add, plain; animation-composition: add, replace", "url"),
        ("--n: 1px; animation-name: own, add; animation-composition: replace, add", "none"),
    ];
    for (declarations, want) in cases {
        let (mut p, ids) = page(css);
        p.engine.set_inline_style(ids[2], Some(&format!("{declarations}; {moving}"))).unwrap();
        p.value(ids[2], "background-image");
        for time in [0.0, 40_000.0] {
            p.engine.set_time(time);
            let got = p.value(ids[2], "background-image");
            assert!(got.starts_with(want), "{declarations} at {time}: {got}, --n {}", p.value(ids[2], "--n"));
        }
    }
    let (mut p, ids) = page(css);
    p.engine.set_inline_style(ids[1], Some("animation: text 100s linear")).unwrap();
    p.engine.set_inline_style(ids[2], Some("background-image: image-set(var(--s) 1x)")).unwrap();
    assert_ne!(p.value(ids[2], "background-image"), "none");
    p.engine.set_time(60_000.0);
    assert_eq!((p.value(ids[2], "--s").as_str(), p.value(ids[2], "background-image").as_str()), ("\"outer\"", "none"), "children inherit the taint");
}

#[test]
fn a_transition_turned_around_midway_stays_tainted_by_attributes() {
    let css = "p { --u: url(b.png); transition: --u 100s linear allow-discrete; background-image: image-set(var(--u) 1x) }
        p.named { --u: attr(id) }
        p.back { --u: 'z.png' }";
    let (mut p, ids) = page(css);
    p.set_attr(ids[2], "id", Some("secret.png"));
    assert!(p.value(ids[2], "background-image").contains("b.png"));
    p.set_attr(ids[2], "class", Some("named"));
    p.value(ids[2], "background-image");
    p.engine.set_time(60_000.0);
    p.set_attr(ids[2], "class", Some("back"));
    assert_eq!((p.value(ids[2], "--u").as_str(), p.value(ids[2], "background-image").as_str()), ("\"secret.png\"", "none"));
    p.engine.set_time(200_000.0);
    assert!(p.value(ids[2], "background-image").contains("z.png"), "the taint goes with the value");
}

#[test]
fn values_read_again_with_computed_lengths_stay_tainted_by_attributes() {
    let (mut p, ids) = page(
        "@property --len { syntax: '<length>'; inherits: true; initial-value: 0px }
         div { font-size: 11px; --len: 10em; --any: var(--len); --into: if(style(--any: 110px): attr(data-a type(*)); else: url(a.png));
               --out: if(style(--any: 110px): url(a.png); else: attr(data-a type(*))); --over: var(--into);
               background-image: image-set(var(--into)); border-image-source: image-set(var(--out)); list-style-image: image-set(var(--over)) }
         p { background-image: image-set(var(--into)); border-image-source: image-set(var(--out)) }",
    );
    p.set_attr(ids[1], "data-a", Some("url(b.png)"));
    let got = [ids[1], ids[2]].map(|id| ["background-image", "border-image-source", "list-style-image"].map(|name| p.value(id, name) == "none"));
    assert_eq!(got, [[true, false, true], [true, false, true]]);
}

#[test]
fn an_invalid_value_that_falls_back_to_the_inherited_one_stays_tainted_by_attributes() {
    let property = "@property --s { syntax: '<string>'; inherits: true; initial-value: 'none.png' } @property --n { syntax: '<number>'; inherits: true; initial-value: 1 }";
    for invalid in ["var(--none)", "var(--n)", "1px", "var(--s)", "inherit", "unset", "var(--none, inherit)", "var(--none, unset)"] {
        let (mut p, ids) = page(&format!("{property} div {{ --s: attr(data-s) }} p {{ --s: {invalid}; background-image: image-set(var(--s) 1x) }}"));
        p.set_attr(ids[1], "data-s", Some("b.png"));
        assert_eq!((p.value(ids[2], "--s").as_str(), p.value(ids[2], "background-image").as_str()), ("\"b.png\"", "none"), "{invalid}");
    }
}

#[test]
fn a_value_inherited_by_a_property_that_does_not_inherit_stays_tainted_by_attributes() {
    let property = "@property --s { syntax: '*'; inherits: false }";
    for (value, tainted) in [("inherit", true), ("var(--none, inherit)", true), ("'a.png'", false), ("unset", false)] {
        let (mut p, ids) = page(&format!("{property} div {{ --s: attr(data-s) }} p {{ --s: {value}; background-image: image-set(var(--s, 'c.png') 1x) }}"));
        p.set_attr(ids[1], "data-s", Some("b.png"));
        assert_eq!(p.value(ids[2], "background-image") == "none", tainted, "{value}");
    }
}
