use super::Page;
use crate::{Device, NodeId};

fn page(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet("div, p { display: block }");
    p.sheet(css);
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "outer")]), ("p", Some(1), &[("data-foo", "30px"), ("data-url", "url(a.png)")])]);
    (p, ids)
}

fn property(css: &str, property: &str, value: &str) -> String {
    let (mut p, ids) = page(&format!("{css} p {{ {property}: {value} }}"));
    p.value(ids[2], property)
}

fn value(css: &str, value: &str) -> String {
    property(css, "--actual", value)
}

#[test]
fn a_call_gives_the_result_of_the_function() {
    assert_eq!(value("@function --f() { result: 1px }", "--f()"), "1px");
    assert_eq!(value("@function --f() { result: 1px; result: 2px }", "--f()"), "2px");
    assert_eq!(value("@function --f() { result: 1px } @function --f() { result: 2px }", "--f()"), "2px");
    assert_eq!(value("@function --F() { result: 1 } @function --f() { result: 2 }", "--F() --f()"), "1 2");
    assert_eq!(value("@function --f() { result: }", "[--f()]"), "[]");
    assert_eq!(value("@function --f() { --x: 1 }", "--f()"), "", "there is no result");
    assert_eq!(value("@function --f() { result: 1px } @function --f() { }", "--f()"), "");
    assert_eq!(value("", "--f()"), "", "there is no such function");
    assert_eq!(property("@function --f() { result: 7px }", "margin-top", "--f()"), "7px");
    assert_eq!(property("@function --f() { result: 1px 2px }", "margin", "--f() 3px"), "1px 2px 3px");
    assert_eq!(property("@function --f() { result: 3px }", "width", "calc(--f() * 2)"), "6px");
}

#[test]
fn arguments_and_defaults() {
    let one = "@function --f(--x: D) { result: var(--x) }";
    assert_eq!(value(one, "--f(1)"), "1");
    assert_eq!(value(one, "--f()"), "D");
    assert_eq!(value(one, "--f(1, 2)"), "", "there are too many");
    assert_eq!(value(one, "--f({1px, 2px})"), "1px, 2px");
    assert_eq!(value(one, "--f({{1px, 2px}})"), "{1px, 2px}");
    assert_eq!(value("@function --f(--x: {1px, 2px}) { result: var(--x) }", "--f()"), "{1px, 2px}");
    assert_eq!(value("@function --f(--x) { result: 1 }", "--f()"), "", "an argument is missing");
    assert_eq!(value("@function --f(--x) { result: var(--x, q) }", "--f(var(--nope))"), "q");
    assert_eq!(value("@function --f(--x, --y: var(--x)) { result: var(--x) var(--y) }", "--f(1)"), "1 1");
    assert_eq!(value("@function --f(--x: var(--y), --y: 5) { result: var(--x) var(--y) }", "--f()"), "5 5");
    assert_eq!(value("@function --f(--a, --a) { result: var(--a) }", "--f(1, 2)"), "1");
    assert_eq!(value("@function --f(--x) { result: var(--x) } p { --x: 4 }", "--f(var(--x))"), "4");
    assert_eq!(value("@function --f(--x) { result: a var(--x) }", "--f(--f(--f(b)))"), "a a a b");
    assert_eq!(value(one, "[--f(initial)]"), "[initial]", "a keyword for the whole property is passed on");
    assert_eq!(value(&format!("{one} div {{ --actual: 4 }}"), "--f(inherit)"), "4");
}

#[test]
fn values_with_a_type() {
    let length = "@function --f(--x <length>) { result: var(--x, q) }";
    assert_eq!(value(length, "--f(1em)"), "16px");
    assert_eq!(value(length, "--f(red)"), "q");
    assert_eq!(value("@function --f(--x <length>: 2px) { result: var(--x, q) }", "--f(red)"), "2px");
    assert_eq!(value("@function --f(--x <length>) { --x: red; result: var(--x, q) }", "--f(1px)"), "q");
    assert_eq!(value("@function --f(--x <length>) { --x: 1in; result: var(--x, q) }", "--f(1px)"), "96px");
    assert_eq!(value(&format!("{length} p {{ font-size: 30px }}"), "--f(1em)"), "30px");
    assert_eq!(value("@function --f() returns <length> { result: 1in }", "--f()"), "96px");
    assert_eq!(value("@function --f() returns <length> { result: red }", "--f()"), "");
    assert_eq!(value("@function --f(--x type(<length> | auto)) { result: var(--x, q) }", "--f(auto)"), "auto");
    assert_eq!(value("@function --f(--c <color>) { result: var(--c) }", "--f(currentcolor) --f(#abc)"), "currentcolor rgb(170, 187, 204)");
    assert_eq!(property(&format!("{length} p {{ font-size: 10px }}"), "font-size", "--f(1em)"), "16px");
    assert_eq!(property("@function --f(--x) returns <length> { result: var(--x) } div { font-size: 20px }", "font-size", "--f(2em)"), "40px");
}

#[test]
fn variables_of_the_body_and_of_the_callers() {
    assert_eq!(value("@function --f() { result: var(--x); --x: 1; --x: 2 }", "--f()"), "2");
    assert_eq!(value("@function --f() { result: var(--a, x) } p { --a: 1 }", "--f()"), "1");
    assert_eq!(value("@function --f(--x) { result: --g() } @function --g() { result: var(--x) } p { --x: 9 }", "--f(1)"), "1");
    assert_eq!(value("@function --f() { --x: 2; result: --g() } @function --g() { result: var(--x) } p { --x: 9 }", "--f()"), "2");
    assert_eq!(value("@function --f() { --x: inherit; result: var(--x) } p { --x: 9 }", "--f()"), "9");
    assert_eq!(value("@function --f() { --x: 3; result: --g() } @function --g() { --x: inherit; result: var(--x) } p { --x: 9 }", "--f()"), "3");
    assert_eq!(value("@function --f(--x) { --x: initial; result: var(--x, q) }", "--f(1)"), "1");
    assert_eq!(value("@function --f() { --x: initial; result: var(--x, q) } p { --x: 9 }", "--f()"), "q");
    assert_eq!(value("@function --f() { --x: unset; result: var(--x, q) } p { --x: 9 }", "--f()"), "q");
    assert_eq!(value("@function --f() { --x: 1 !important; result: var(--x, q) }", "--f()"), "q");
}

#[test]
fn keywords_for_the_whole_property_act_where_the_call_stands() {
    let f = "@function --f(--x) { result: var(--x) } @function --i() { result: inherit } @function --t() returns <length> { result: inherit }";
    assert_eq!(value(&format!("{f} div {{ --actual: 5 }}"), "--i()"), "5");
    assert_eq!(value(&format!("{f} div {{ --actual: 5 }}"), "--t()"), "");
    assert_eq!(property(&format!("{f} div {{ width: 50px }}"), "width", "--i()"), "50px");
}

#[test]
fn cycles_make_a_call_invalid() {
    assert_eq!(value("@function --f(--x) { --x: 3 var(--x); result: var(--x, q) }", "--f(1)"), "q");
    assert_eq!(value("@function --f() { result: --f() }", "--f()"), "");
    assert_eq!(value("@function --f() { result: --f() } @function --g() { --x: --f(); result: var(--x, ok) }", "--g()"), "ok");
    assert_eq!(value("@function --f() { result: --g() } @function --g() { result: --f() }", "--f()"), "");
    assert_eq!(value("@function --f() { result: var(--p, 1) }", "var(--p, x)"), "x");
    assert_eq!(value("@function --f() { result: var(--p, 1) } p { --p: --f() }", "var(--p, x)"), "x");
    assert_eq!(value("@function --f() { --u: var(--u); result: 1 }", "--f()"), "1");
    assert_eq!(value("@function --f(--x) { result: var(--x) }", "--f(--f(1))"), "1", "an argument belongs to the caller");
}

#[test]
fn the_body_may_have_conditions() {
    let media = "@function --f() { result: 1; @media (width >= 500px) { result: 2 } @supports (not-a-property: 1) { result: 3 } }";
    assert_eq!(value(media, "--f()"), "2");
    let (mut p, ids) = page(&format!("{media} p {{ --actual: --f() }}"));
    assert_eq!(p.value(ids[2], "--actual"), "2");
    p.engine.set_device(Device { width: 300.0, ..Device::default() });
    assert_eq!(p.value(ids[2], "--actual"), "1");
    let container = "@function --f() { result: 1; @container style(--k: 1) { result: 2 } }";
    assert_eq!(value(&format!("{container} div {{ --k: 1 }}"), "--f()"), "2");
    assert_eq!(value(&format!("{container} div {{ --k: 2 }}"), "--f()"), "1");
    assert_eq!(value("@function --f(--x) { result: if(style(--x: 1): a; else: b) }", "--f(1) --f(2)"), "a b");
    let initial = "@function --f(--c: green) { result: if(style(--c: initial): a; else: b) } @function --g() { --c: red; result: --f() }";
    assert_eq!(value(initial, "--g()"), "a");
    assert_eq!(value("@function --f(--x) { result: if(style(--x): a; else: b) } p { --x: var(--x) }", "--f(3px)"), "a");
}

#[test]
fn a_change_around_a_container_condition_reaches_the_call() {
    let (mut p, ids) = page("@function --f() { result: 1; @container style(--k: 1) { result: 2 } } p { --actual: --f() }");
    assert_eq!(p.value(ids[2], "--actual"), "1");
    let _ = p.engine.set_inline_style(ids[1], Some("--k: 1"));
    assert_eq!(p.value(ids[2], "--actual"), "2");
    p.assert_clean();
}

#[test]
fn layers_order_functions() {
    assert_eq!(value("@function --f() { result: 1 } @layer a { @function --f() { result: 2 } }", "--f()"), "1");
    assert_eq!(value("@layer a, b; @layer b { @function --f() { result: 1 } } @layer a { @function --f() { result: 2 } }", "--f()"), "1");
}

#[test]
fn an_attribute_does_not_bring_an_address() {
    let tainted = "@function --f(--x) { result: var(--x) } @function --g() { --l: attr(data-url type(*)); result: var(--l) }";
    assert_eq!(property(tainted, "background-image", "--f(attr(data-url type(*)))"), "none");
    assert_eq!(property(tainted, "background-image", "--g()"), "none");
    assert_eq!(property("@function --f(--x) { result: var(--x) }", "width", "--f(attr(data-foo type(<length>)))"), "30px");
    let inner = "@function --i() { --k: 2; result: if(style(--k: inherit): url(b.png); else: url(c.png)) }";
    assert_eq!(property(&format!("{inner} @function --o() {{ --k: attr(data-url type(*)); result: --i() }}"), "background-image", "--o()"), "none");
}

fn with_room(run: fn()) {
    assert!(std::thread::Builder::new().stack_size(4 << 20).spawn(run).is_ok_and(|thread| thread.join().is_ok()));
}

#[test]
fn many_calls_inside_each_other() {
    with_room(|| {
        let mut css = String::new();
        for i in 0..200 {
            css.push_str(&format!("@function --f{i}(--n) {{ result: --f{}(var(--n)) }}", i + 1));
        }
        css.push_str("@function --f200(--n) { result: 7 }");
        assert_eq!(value(&css, "--f0(1)"), "7");
        let locals: String = (0..200).map(|i| format!("--l{i}: var(--l{});", i + 1)).collect();
        assert_eq!(value(&format!("@function --f() {{ {locals} --l200: 8; result: var(--l0) }}"), "--f()"), "8");
    });
}

#[test]
fn calls_without_end_stop() {
    with_room(|| {
        let long: String = (0..5000).map(|i| format!("@function --f{i}() {{ result: --f{}() }}", i + 1)).collect();
        assert_eq!(value(&format!("{long} @function --f5000() {{ result: 7 }}"), "--f0()"), "");
        let (open, close) = ("(".repeat(100), ")".repeat(100));
        let deep: String = (0..400).map(|i| format!("@function --f{i}() {{ result: {open}--f{}(){close} }}", i + 1)).collect();
        assert_eq!(value(&format!("{deep} @function --f400() {{ result: 7 }}"), "--f0()"), "");
        let mut queries = String::new();
        for i in 0..300 {
            queries.push_str(&format!(
                "--l{i}: {}if(style({}--l{}: 1{}): 1; else: 2){};",
                "(".repeat(20),
                "(".repeat(25),
                i + 1,
                ")".repeat(25),
                ")".repeat(20)
            ));
        }
        assert!(value(&format!("@function --f() {{ {queries} --l300: 1; result: var(--l0) }}"), "--f()").contains('2'), "the innermost condition is not known");
        let double: String = (0..60).map(|i| format!("@function --f{i}() {{ result: --f{}() --f{}() }}", i + 1, i + 1)).collect();
        assert_eq!(value(&format!("{double} @function --f60() {{ result: 7 }}"), "--f0()"), "");
    });
}

#[test]
fn a_font_size_that_needs_itself_through_a_call_is_a_cycle() {
    let length = "@property --l { syntax: '<length>'; inherits: true; initial-value: 3px }";
    let f = "@function --f() { result: var(--l) } @function --g() { result: --f() }";
    assert_eq!(property(&format!("{length} {f} p {{ --l: 2em }}"), "font-size", "--f()"), "16px");
    assert_eq!(property(&format!("{length} {f} p {{ --l: 2em }}"), "font-size", "--g()"), "16px");
    assert_eq!(property(&format!("{length} {f} p {{ --l: 20px }}"), "font-size", "--g()"), "20px");
    let own = "@function --f(--l) { result: var(--l) }";
    assert_eq!(property(&format!("{length} {own} p {{ --l: 2em }}"), "font-size", "--f(20px)"), "20px", "the parameter hides the property");
}

#[test]
fn trees_have_functions_of_their_own() {
    let mut p = Page::new();
    p.sheet("@function --f() { result: 1 } @function --g() { result: --f() } @function --h() { result: outer }");
    let ids = p.tree(&[("html", None, &[]), ("x-icon", Some(0), &[])]);
    let inside = p.element("p");
    p.append_shadow(ids[1], inside);
    let setup = crate::SheetSetup { tree: Some(ids[1]), ..crate::SheetSetup::default() };
    let css = "@function --f() { result: 2 } @function --h() { result: inner } p { --a: --f(); --b: --g() } :host { --c: --h() }";
    p.engine.add_sheet_with(css, crate::Origin::Author, "", None, setup).unwrap();
    p.sheet("html { --a: --h() }");
    assert_eq!(p.value(inside, "--a"), "2");
    assert_eq!(p.value(inside, "--b"), "1", "a function looks up others from where it is defined");
    assert_eq!(p.value(ids[1], "--c"), "inner");
    assert_eq!(p.value(ids[0], "--a"), "outer");
}

#[test]
fn what_looks_like_a_call() {
    let calls = crate::properties::substitute::may_call;
    assert!(calls("--f()") && calls("1px --f(2)") && calls("calc(1px+--f(2))") && calls("a(b(--c(1)))") && calls("\\2d-f()"));
    assert!(!calls("var(--f)") && !calls("calc(1px)") && !calls("a --b (c)"));
}

#[test]
fn changing_a_function_changes_what_calls_it() {
    let mut p = Page::new();
    let sheet = p.engine.add_sheet("@function --f() { result: 1 } p { --a: --f() }", crate::Origin::Author, "", None).unwrap();
    let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[])]);
    assert_eq!(p.value(ids[1], "--a"), "1");
    p.engine.rule_style_set_property(sheet, &[0, 0], "result", "2", false).unwrap();
    assert_eq!(p.value(ids[1], "--a"), "2");
    p.engine.insert_rule(sheet, &[], "@function --f() { result: 3 }", 1).unwrap();
    assert_eq!(p.value(ids[1], "--a"), "3");
    p.engine.delete_rule(sheet, &[], 1).unwrap();
    assert_eq!(p.value(ids[1], "--a"), "2");
    p.sheet("@function --f() { result: 4 }");
    assert_eq!(p.value(ids[1], "--a"), "4");
    p.assert_clean();
}

#[test]
fn many_conditions_in_functions_take_a_bounded_time() {
    let mut css = String::from("div { container-type: inline-size }");
    for i in 0..400 {
        css.push_str(&format!("@function --f{i}() {{ result: 1;"));
        for k in 0..20 {
            css.push_str(&format!("@container style(--k{k}: var(--v)) {{ result: 2 }}"));
        }
        css.push('}');
    }
    let calls: String = (0..4000).map(|i| format!("--f{}() ", i % 400)).collect();
    let (mut p, ids) = page(&format!("{css} p {{ --actual: {calls} }}"));
    let start = std::time::Instant::now();
    p.value(ids[2], "--actual");
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn keyframes_call_functions() {
    let keyframes = "@keyframes --a { from { width: --from(); --l: --from() } to { width: --to(); --l: --to() } } @function --from() { result: 0px }
        @function --to() { result: 100px } p { animation: --a 1000s linear paused forwards; animation-delay: -400s }";
    let registered = "@property --l { syntax: '<length>'; inherits: false; initial-value: 0px }";
    let (mut p, ids) = page(&format!("{registered} {keyframes}"));
    assert_eq!(p.value(ids[2], "width"), "40px");
    assert_eq!(p.value(ids[2], "--l"), "40px");
    let mut p = Page::new();
    p.sheet(&format!("{registered} @function --from() {{ result: 1000px }} @function --to() {{ result: 2000px }}"));
    let ids = p.tree(&[("html", None, &[]), ("x-icon", Some(0), &[])]);
    let inside = p.element("p");
    p.append_shadow(ids[1], inside);
    let setup = crate::SheetSetup { tree: Some(ids[1]), ..crate::SheetSetup::default() };
    p.engine.add_sheet_with(keyframes, crate::Origin::Author, "", None, setup).unwrap();
    assert_eq!(p.value(inside, "width"), "40px");
    assert_eq!(p.value(inside, "--l"), "40px");
}

#[test]
fn work_behind_calls_is_bounded() {
    with_room(|| {
        let empty_blocks = "@container (width > 1px) { }".repeat(2000);
        let chain: String = (0..300)
            .map(|i| {
                format!(
                    "@function --c{i}(--n) {{ --l{i}: var(--o{i}); result: --c{}(var(--n)) var(--p{i}); {empty} }}",
                    i + 1,
                    empty = if i < 3 { &empty_blocks } else { "" }
                )
            })
            .collect();
        let customs: String = (0..3000).map(|i| format!("--v{i}: --c0(1) calc(1px + var(--w{i}));")).collect();
        let typed: String = (0..3000).map(|i| format!("--w{i}: {i};")).collect();
        let long = format!("--long: {} {};", "x ".repeat(200_000), (0..2000).map(|i| format!("--one(var(--w{i}))")).collect::<String>());
        let css = format!(
            "@property --t {{ syntax: '<length>'; inherits: true; initial-value: 1px }} {chain} @function --c300(--n) {{ result: var(--v2999, 1) }}
         @function --one(--n) {{ result: var(--n) }} p {{ --t: 1em; {customs} {typed} {long} font-size: --c0(var(--t)); }}"
        );
        let (mut p, ids) = page(&css);
        let start = std::time::Instant::now();
        p.value(ids[2], "font-size");
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    });
}
