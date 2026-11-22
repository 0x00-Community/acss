use super::Page;
use crate::{CssRuleInfo, CssomError, Engine, Origin, SheetId};

fn sheet(css: &str) -> (Engine, SheetId) {
    let mut engine = Engine::new();
    let id = engine.add_sheet(css, Origin::Author, "", None).unwrap();
    (engine, id)
}

fn info(engine: &Engine, sheet: SheetId, path: &[usize]) -> CssRuleInfo {
    engine.rule_info(sheet, path).unwrap_or_else(|| panic!("no rule at {path:?}"))
}

fn text(engine: &Engine, sheet: SheetId, path: &[usize]) -> String {
    info(engine, sheet, path).css_text
}

#[test]
fn group_rules_serialize_like_cssom() {
    let (e, s) = sheet(
        "@media screen { div { color: red; background-color: green; } }
         @media {}
         @supports (color : red) or ( color:blue ) { p { } }
         @layer a.b { i { color: blue } }
         @layer { }
         @layer first, second;
         @scope (.a) to (.b) { div { display: block; } }
         @scope { }
         @scope to (.b) { }
         @container (width = 100px) { @container \\!-name (inline-size > 200px) { #id { color: lime; } } #id { color: green; } }
         @starting-style { p { opacity: 0 } }",
    );
    assert_eq!(e.rule_count(s, &[]), Some(11));
    assert_eq!(text(&e, s, &[0]), "@media screen {\n  div { color: red; background-color: green; }\n}");
    assert_eq!(text(&e, s, &[1]), "@media  {\n}");
    assert_eq!(text(&e, s, &[2]), "@supports (color : red) or ( color:blue ) {\n  p { }\n}");
    assert_eq!(info(&e, s, &[2]).attribute("conditionText"), Some("(color : red) or ( color:blue )"));
    assert_eq!(text(&e, s, &[3]), "@layer a.b {\n  i { color: blue; }\n}");
    assert_eq!(text(&e, s, &[4]), "@layer {\n}");
    assert_eq!(text(&e, s, &[5]), "@layer first, second;");
    assert_eq!(info(&e, s, &[5]).attribute("nameList"), Some("first, second"));
    assert_eq!(text(&e, s, &[6]), "@scope (.a) to (.b) {\n  div { display: block; }\n}");
    assert_eq!(info(&e, s, &[6]).attribute("start"), Some(".a"));
    assert_eq!(info(&e, s, &[6]).attribute("end"), Some(".b"));
    assert_eq!(text(&e, s, &[7]), "@scope {\n}");
    assert_eq!(info(&e, s, &[7]).attribute("start"), None);
    assert_eq!(text(&e, s, &[8]), "@scope to (.b) {\n}");
    assert_eq!(text(&e, s, &[9, 0]), "@container \\!-name (inline-size > 200px) {\n  #id { color: lime; }\n}");
    assert_eq!(
        text(&e, s, &[9]),
        "@container (width = 100px) {\n  @container \\!-name (inline-size > 200px) {\n  #id { color: lime; }\n}\n  #id { color: green; }\n}"
    );
    assert_eq!(info(&e, s, &[9, 0]).attribute("conditionText"), Some("\\!-name (inline-size > 200px)"));
    assert_eq!(text(&e, s, &[10]), "@starting-style {\n  p { opacity: 0; }\n}");
    let types: Vec<(&str, u16)> = (0..11).map(|i| info(&e, s, &[i])).map(|i| (i.interface, i.rule_type)).collect();
    assert_eq!(
        types,
        [
            ("CSSMediaRule", 4),
            ("CSSMediaRule", 4),
            ("CSSSupportsRule", 12),
            ("CSSLayerBlockRule", 0),
            ("CSSLayerBlockRule", 0),
            ("CSSLayerStatementRule", 0),
            ("CSSScopeRule", 0),
            ("CSSScopeRule", 0),
            ("CSSScopeRule", 0),
            ("CSSContainerRule", 0),
            ("CSSStartingStyleRule", 0)
        ]
    );
}

#[test]
fn nested_rules_and_declarations_follow_css_nesting() {
    let (e, s) = sheet(
        ".a { color: red; & .b { color: green; } & .c { color: blue; } }
         div { @media screen { color: red; background-color: green; } }
         .x { & { --x:1; } --y:2; --z:3; }
         .a { @scope (.foo) { --x:1; --y:1; .b { } --z:1; } --w:1; }
         .foo { > .bar { } .baz, .q & { } }
         .a { :is(!& .foo, .b) { color: green; } }",
    );
    assert_eq!(text(&e, s, &[0]), ".a {\n  color: red;\n  & .b { color: green; }\n  & .c { color: blue; }\n}");
    assert_eq!(text(&e, s, &[0, 1]), "& .c { color: blue; }");
    assert_eq!(text(&e, s, &[1]), "div {\n  @media screen {\n  color: red; background-color: green;\n}\n}");
    let nested = info(&e, s, &[2, 1]);
    assert_eq!(
        (nested.interface, nested.css_text.as_str(), nested.has_style, nested.has_child_rules),
        ("CSSNestedDeclarations", "--y: 2; --z: 3;", true, false)
    );
    assert_eq!(e.rule_count(s, &[3, 0]), Some(3));
    assert_eq!(text(&e, s, &[3, 0, 0]), "--x: 1; --y: 1;");
    assert_eq!(text(&e, s, &[3, 0, 1]), ".b { }");
    assert_eq!(text(&e, s, &[3, 0, 2]), "--z: 1;");
    assert_eq!(text(&e, s, &[3, 1]), "--w: 1;");
    assert_eq!(info(&e, s, &[4, 0]).attribute("selectorText"), Some("& > .bar"));
    assert_eq!(info(&e, s, &[4, 1]).attribute("selectorText"), Some("& .baz, .q &"));
    assert_eq!(text(&e, s, &[5]), ".a {\n  :is(!& .foo, .b) { color: green; }\n}");
    assert_eq!(e.rule_count(s, &[0, 0]), Some(0));
    assert!(info(&e, s, &[0, 0]).has_child_rules);
    assert_eq!(e.rule_info(s, &[0, 5]), None);
    assert_eq!(e.rule_count(s, &[9]), None);
}

#[test]
fn other_at_rules_are_visible_with_their_text() {
    let (e, s) = sheet(
        "@import url(\"support/a-green.css\");
         @import url(\"support/a-green.css\") screen;
         @import url(\"support/a-green\") supports((display: flex) or (display: block));
         @import url('quote\"quote');
         @import 'b.css' layer(base.x) all;
         @import 'c.css' layer;
         @namespace svg url(http://servo);
         @namespace url(\"http://servo1\");
         @property --valid { syntax: \"<color> | none\"; inherits: false; initial-value: red; }
         @property --valid-whitespace { syntax: \" <color># \"; inherits: false; initial-value: red, blue; }
         @keyframes foo { from { top: 0px; } to { top: 200px; } 25%, 75% { top: 1px; animation-timing-function: linear } }
         @keyframes \"initial\" { }
         @font-face { font-family: foo; src: url(a.woff) format(\"woff\"); }
         @page { margin-top: 10px; }
         @page named:first { }
         @counter-style thumbs { system: cyclic; symbols: \"👍\"; suffix: \" \"; }
         @view-transition { navigation: auto; }
         @position-try --foo { top: anchor(bottom); left: 1px }
         @position-try --\\{ { }
         @font-palette-values --p { font-family: Bixa; base-palette: 1; }
         @font-feature-values Font One { @styleset { nice-style: 12; } }",
    );
    assert_eq!(text(&e, s, &[0]), "@import url(\"support/a-green.css\");");
    assert_eq!(text(&e, s, &[1]), "@import url(\"support/a-green.css\") screen;");
    assert_eq!(text(&e, s, &[2]), "@import url(\"support/a-green\") supports((display: flex) or (display: block));");
    assert_eq!(info(&e, s, &[2]).attribute("supportsText"), Some("(display: flex) or (display: block)"));
    assert_eq!(text(&e, s, &[3]), "@import url(\"quote\\\"quote\");");
    assert_eq!(text(&e, s, &[4]), "@import url(\"b.css\") layer(base.x) all;");
    assert_eq!(info(&e, s, &[4]).attribute("layerName"), Some("base.x"));
    assert_eq!(info(&e, s, &[5]).attribute("layerName"), Some(""));
    assert_eq!(info(&e, s, &[0]).attribute("layerName"), None);
    assert_eq!(info(&e, s, &[1]).attribute("media"), Some("screen"));
    assert_eq!(text(&e, s, &[6]), "@namespace svg url(\"http://servo\");");
    assert_eq!(info(&e, s, &[6]).attribute("prefix"), Some("svg"));
    assert_eq!(text(&e, s, &[7]), "@namespace url(\"http://servo1\");");
    assert_eq!(info(&e, s, &[7]).attribute("prefix"), Some(""));
    assert_eq!(text(&e, s, &[8]), "@property --valid { syntax: \"<color> | none\"; inherits: false; initial-value: red; }");
    assert_eq!(text(&e, s, &[9]), "@property --valid-whitespace { syntax: \" <color># \"; inherits: false; initial-value: red, blue; }");
    assert_eq!(info(&e, s, &[10]).attribute("name"), Some("foo"));
    assert_eq!(e.rule_count(s, &[10]), Some(3));
    assert_eq!(text(&e, s, &[10, 0]), "0% { top: 0px; }");
    assert_eq!(text(&e, s, &[10, 1]), "100% { top: 200px; }");
    assert_eq!(text(&e, s, &[10, 2]), "25%, 75% { top: 1px; animation-timing-function: linear; }");
    assert_eq!(info(&e, s, &[10, 2]).attribute("keyText"), Some("25%, 75%"));
    assert_eq!((info(&e, s, &[10, 2]).interface, info(&e, s, &[10, 2]).rule_type), ("CSSKeyframeRule", 8));
    assert_eq!(e.keyframes_find_rule(s, &[10], "to"), Some(1));
    assert_eq!(e.keyframes_find_rule(s, &[10], "70%"), None);
    assert_eq!(text(&e, s, &[11]).split_whitespace().collect::<String>(), "@keyframes\"initial\"{}");
    assert_eq!(text(&e, s, &[12]), "@font-face { font-family: foo; src: url(a.woff) format(\"woff\"); }");
    assert_eq!(text(&e, s, &[13]), "@page { margin-top: 10px; }");
    assert_eq!(text(&e, s, &[14]), "@page named:first { }");
    assert_eq!(info(&e, s, &[14]).attribute("selectorText"), Some("named:first"));
    assert_eq!(info(&e, s, &[15]).attribute("suffix"), Some("\" \""));
    assert_eq!(text(&e, s, &[16]), "@view-transition { navigation: auto; }");
    assert_eq!(text(&e, s, &[18]), "@position-try --\\{ { }");
    assert_eq!(info(&e, s, &[19]).attribute("basePalette"), Some("1"));
    assert_eq!(text(&e, s, &[20]), "@font-feature-values Font One { @styleset { nice-style: 12; } }");
    let types: Vec<(&str, u16)> = (0..21).map(|i| info(&e, s, &[i])).map(|i| (i.interface, i.rule_type)).collect();
    assert_eq!(types.get(12), Some(&("CSSFontFaceRule", 5)));
    assert_eq!(types.get(13), Some(&("CSSPageRule", 6)));
    assert_eq!(types.get(15), Some(&("CSSCounterStyleRule", 11)));
    assert_eq!(types.get(17), Some(&("CSSPositionTryRule", 0)));
    assert_eq!(types.get(20), Some(&("CSSFontFeatureValuesRule", 14)));
    assert_eq!(e.sheet_stats(s).map(|st| st.ignored_at_rules), Some(9));
}

#[test]
fn whole_sheet_text_round_trips() {
    let css = "@import url(\"a.css\") screen;\n.a {\n  color: red;\n  & .b { color: green; }\n}\n@media print {\n  p { margin: 1px 2px; }\n}";
    let (e, s) = sheet(css);
    assert_eq!(e.sheet_css_text(s).as_deref(), Some(css));
}

#[test]
fn css_in_other_at_rules_does_not_reach_the_cascade() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[])]);
    p.sheet("@starting-style { p { color: red } } @font-face { font-family: x } @page { color: blue }");
    assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)");
}

const NESTED_SAMPLE: &str = ".a {\n  color: red;\n  & .b { color: green; }\n  & .c { color: blue; }\n}";

#[test]
fn inserting_and_deleting_nested_rules_follows_css_nesting_cssom() {
    let (mut e, s) = sheet("");
    assert_eq!(e.insert_rule(s, &[], ".a { color: red; }", 0), Ok(0));
    assert_eq!(text(&e, s, &[0]), ".a { color: red; }");
    assert_eq!(e.insert_rule(s, &[0], "& .b { color: green; }", 0), Ok(0));
    assert_eq!(e.insert_rule(s, &[0], "& .c { color: blue; }", 1), Ok(1));
    assert_eq!(e.insert_rule(s, &[0], "& .d { color: hotpink; }", 1), Ok(1));
    assert_eq!(text(&e, s, &[0]), ".a {\n  color: red;\n  & .b { color: green; }\n  & .d { color: hotpink; }\n  & .c { color: blue; }\n}");
    assert_eq!(e.delete_rule(s, &[0], 1), Ok(()));
    assert_eq!(text(&e, s, &[0]), NESTED_SAMPLE);
    assert_eq!(e.insert_rule(s, &[0], "& .broken {}", 3), Err(CssomError::IndexSize));
    assert_eq!(e.delete_rule(s, &[0], 5), Err(CssomError::IndexSize));
    assert_eq!(e.insert_rule(s, &[0], "% {}", 0), Err(CssomError::Syntax));
    assert_eq!(text(&e, s, &[0]), NESTED_SAMPLE);
    assert_eq!(e.insert_rule(s, &[0], "@supports selector(&) { & div { font-size: 10px; }}", 1), Ok(1));
    assert_eq!(
        text(&e, s, &[0]),
        ".a {\n  color: red;\n  & .b { color: green; }\n  @supports selector(&) {\n  & div { font-size: 10px; }\n}\n  & .c { color: blue; }\n}"
    );
    assert_eq!(e.delete_rule(s, &[0], 1), Ok(()));
    assert_eq!(e.insert_rule(s, &[0], "div & {}", 0), Ok(0));
    assert_eq!(text(&e, s, &[0, 0]), "div & { }");
    assert_eq!(e.insert_rule(s, &[0, 9], "& {}", 0), Err(CssomError::NotFound));
}

#[test]
fn declarations_insert_as_nested_declarations() {
    let (mut e, s) = sheet(".a {} .b { @media (width > 100px) {} } @media print {}");
    assert_eq!(e.insert_rule(s, &[0], "\n      width: 100px;\n      height: 200px;\n    ", 0), Ok(0));
    let rule = info(&e, s, &[0, 0]);
    assert_eq!((rule.interface, rule.css_text.as_str()), ("CSSNestedDeclarations", "width: 100px; height: 200px;"));
    assert_eq!(e.insert_rule(s, &[1, 0], "width: 100px;", 0), Ok(0));
    assert_eq!(info(&e, s, &[1, 0, 0]).interface, "CSSNestedDeclarations");
    assert_eq!(e.insert_rule(s, &[2], "width: 100px;", 0), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[], "width: 100px;", 0), Err(CssomError::Syntax));
}

#[test]
fn grouping_rule_inserts_check_index_syntax_and_hierarchy() {
    let (mut e, s) = sheet("@media all { p { color: green; } }");
    let first = text(&e, s, &[0, 0]);
    assert_eq!(e.insert_rule(s, &[0], ".foo {}", 0), Ok(0));
    assert_eq!(text(&e, s, &[0, 1]), first);
    assert_eq!(e.delete_rule(s, &[0], 0), Ok(()));
    assert_eq!(e.insert_rule(s, &[0], ".foo {}", 1), Ok(1));
    assert_eq!(e.delete_rule(s, &[0], 1), Ok(()));
    assert_eq!(e.insert_rule(s, &[0], "???", 2), Err(CssomError::IndexSize));
    assert_eq!(e.insert_rule(s, &[0], "???", 0), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[0], "@import url(\"foo.css\");", 0), Err(CssomError::HierarchyRequest));
    assert_eq!(e.insert_rule(s, &[0], "@namespace url(http://www.w3.org/1999/xhtml);", 0), Err(CssomError::HierarchyRequest));
    assert_eq!(e.rule_count(s, &[0]), Some(1));
}

#[test]
fn top_level_inserts_keep_import_and_namespace_order() {
    let (mut e, s) = sheet("@import url(\"support/a-green.css\");");
    assert_eq!(e.insert_rule(s, &[], "p { color: green; }", 0), Err(CssomError::HierarchyRequest));
    assert_eq!(e.rule_count(s, &[]), Some(1));
    assert_eq!(e.insert_rule(s, &[], "@namespace foo url(\"http://example.com/ns\");", 1), Ok(1));
    let ns = info(&e, s, &[1]);
    assert_eq!((ns.rule_type, ns.attribute("prefix"), ns.attribute("namespaceURI")), (10, Some("foo"), Some("http://example.com/ns")));
    assert_eq!(e.insert_rule(s, &[], "@import url(b.css);", 2), Err(CssomError::HierarchyRequest));
    assert_eq!(e.insert_rule(s, &[], "@import url(b.css);", 1), Ok(1));
    assert_eq!(e.insert_rule(s, &[], "foo|p { color: green; }", 3), Ok(3));
    assert_eq!(text(&e, s, &[3]), "foo|p { color: green; }");
    assert_eq!(e.insert_rule(s, &[], "@namespace bar url(x);", 3), Err(CssomError::InvalidState));
    assert_eq!(e.delete_rule(s, &[], 2), Err(CssomError::InvalidState));
    assert_eq!(e.insert_rule(s, &[], "@layer a;", 0), Err(CssomError::HierarchyRequest));
    assert_eq!(e.insert_rule(s, &[], "p { color: red; } garbage", 4), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[], "@charset \"utf-8\";", 4), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[], "p {}", 5), Err(CssomError::IndexSize));
    let (mut e, s) = sheet("@import url(a.css);");
    assert_eq!(e.insert_rule(s, &[], "@layer a;", 0), Ok(0));
    assert_eq!(e.insert_rule(s, &[], "@layer b;", 2), Ok(2));

    let (mut e, s) = sheet("@namespace url(x); b {}");
    assert_eq!(e.delete_rule(s, &[], 0), Err(CssomError::InvalidState));
    assert_eq!(e.delete_rule(s, &[], 1), Ok(()));
    assert_eq!(e.delete_rule(s, &[], 0), Ok(()));
    assert_eq!(e.insert_rule(s, &[], "@media {}", 0), Ok(0));
    assert_eq!(text(&e, s, &[0]), "@media  {\n}");
    for media in ["all", "print", "screen", "speech"] {
        e.insert_rule(s, &[], &format!("@media {media} {{}}"), 0).unwrap();
    }
    assert_eq!(text(&e, s, &[0]), "@media speech {\n}");
    assert_eq!(e.insert_rule(s, &[], "@media all and (color) {}", 0), Ok(0));
    assert_eq!(text(&e, s, &[0]), "@media (color) {\n}");
}

#[test]
fn keyframes_append_find_and_delete() {
    let (mut e, s) = sheet("@keyframes foo { 0% { top: 0px; } 100% { top: 200px; } }");
    assert_eq!(e.insert_rule(s, &[0], "50% { top: 100px; }", 0), Ok(2));
    assert_eq!(e.insert_rule(s, &[0], "0% { top: 50px; }", 0), Ok(3));
    let texts: Vec<String> = (0..4).map(|i| text(&e, s, &[0, i])).collect();
    assert_eq!(texts, ["0% { top: 0px; }", "100% { top: 200px; }", "50% { top: 100px; }", "0% { top: 50px; }"]);
    assert_eq!(e.keyframes_find_rule(s, &[0], "50%"), Some(2));
    assert_eq!(e.keyframes_find_rule(s, &[0], "0%"), Some(3));
    assert_eq!(e.keyframes_find_rule(s, &[0], "70%"), None);
    assert_eq!(e.delete_rule(s, &[0], 1), Ok(()));
    assert_eq!(e.rule_count(s, &[0]), Some(3));
    assert_eq!(e.insert_rule(s, &[0], "bogus { top: 0 }", 0), Err(CssomError::Syntax));
    assert_eq!(e.delete_rule(s, &[0], 3), Err(CssomError::IndexSize));
    let frames: Vec<f64> = e.keyframes("foo").map(|k| k.frames().iter().map(|f| f.offset).collect()).unwrap_or_default();
    assert_eq!(frames, [0.0, 0.5]);
}

#[test]
fn inserted_and_deleted_rules_restyle_the_elements_they_match() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "x")]), ("p", Some(1), &[("class", "y")])]);
    let s = p.sheet(".x { color: red } @layer base { .q { color: blue } }");
    assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
    p.engine.insert_rule(s, &[], ".y { color: green }", 2).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
    p.engine.insert_rule(s, &[0], "& .y { color: navy }", 0).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 128)");
    p.engine.delete_rule(s, &[], 2).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 128)");
    p.engine.insert_rule(s, &[1], ".y { margin-left: 3px }", 1).unwrap();
    assert_eq!(p.value(ids[2], "margin-left"), "3px");
    p.engine.delete_rule(s, &[1], 1).unwrap();
    assert_eq!(p.value(ids[2], "margin-left"), "0px");
    p.engine.delete_rule(s, &[0], 0).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
    p.assert_clean();
}

#[test]
fn an_edited_rule_does_not_survive_setting_the_original_text() {
    let css = ".a { color: red } .b { color: blue }";
    let (mut e, s) = sheet(css);
    e.insert_rule(s, &[0], "& .c { color: green }", 0).unwrap();
    assert!(e.set_sheet_text(s, css));
    assert_eq!(e.rule_count(s, &[0]), Some(0));
    assert_eq!(text(&e, s, &[1]), ".b { color: blue; }");
}

#[test]
fn inserts_are_capped_at_the_nesting_limit() {
    let (mut e, s) = sheet("");
    let mut path = Vec::new();
    loop {
        match e.insert_rule(s, &path, "@media all {}", 0) {
            Ok(_) => path.push(0),
            Err(err) => {
                assert_eq!(err, CssomError::Limit);
                break;
            }
        }
        assert!(path.len() <= 64, "no limit");
    }
    assert!(path.len() >= 32);
}

const DIFF_TREE: &[super::Spec] = &[
    ("html", None, &[]),
    ("div", Some(0), &[("class", "x"), ("id", "d")]),
    ("p", Some(1), &[("class", "y")]),
    ("span", Some(2), &[("class", "y z")]),
    ("em", Some(1), &[]),
];

const DIFF_PROPS: &[&str] = &["color", "margin-left", "padding-top", "opacity", "z-index", "display", "border-top-width"];

fn same_as_reparsed(p: &mut Page, ids: &[crate::NodeId], s: SheetId) {
    let css = p.engine.sheet_css_text(s).unwrap();
    let mut fresh = Page::new();
    let fresh_ids = fresh.tree(DIFF_TREE);
    fresh.sheet(&css);
    for (node, other) in ids.iter().zip(&fresh_ids) {
        for prop in DIFF_PROPS {
            assert_eq!(p.value(*node, prop), fresh.value(*other, prop), "{prop} on {node:?} after edits; sheet now:\n{css}");
        }
    }
    p.assert_clean();
}

#[test]
fn edited_sheets_style_like_their_own_serialization() {
    let mut p = Page::new();
    let ids = p.tree(DIFF_TREE);
    let s = p.sheet(
        "@layer base, top; .x { color: red; & .y { margin-left: 1px } } @media all { .z { opacity: .5 } } @layer top { p { z-index: 2 } } \
         @supports (display: grid) { em { display: block } } #d .y { padding-top: 4px }",
    );
    same_as_reparsed(&mut p, &ids, s);
    let edits: &[(&[usize], &str, usize)] = &[
        (&[], "@layer base { .y { color: blue } }", 1),
        (&[2], "& > .y { color: green; margin-left: 2px }", 0),
        (&[2], "border-top-width: 3px; border-top-style: solid", 2),
        (&[3], ".y { opacity: .25 }", 1),
        (&[4], "span { z-index: 7 }", 0),
        (&[], "* { padding-top: 9px }", 0),
        (&[6], "@media print { em { display: inline } }", 1),
    ];
    for (path, text, index) in edits {
        p.engine.insert_rule(s, path, text, *index).unwrap_or_else(|e| panic!("{text}: {e:?}"));
        same_as_reparsed(&mut p, &ids, s);
    }
    for (path, index) in [(&[3][..], 0), (&[4][..], 1), (&[][..], 0), (&[1][..], 0), (&[4][..], 0)] {
        p.engine.delete_rule(s, path, index).unwrap();
        same_as_reparsed(&mut p, &ids, s);
    }
}

#[test]
fn a_running_animation_sees_keyframes_appended_and_deleted() {
    let mut p = Page::new();
    let s = p.sheet("@keyframes k { from { opacity: 0 } } div { animation: k 10s linear }");
    let ids = p.tree(&[("div", None, &[])]);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    p.engine.set_time(5000.0);
    assert_eq!(p.value(ids[0], "opacity"), "0.5");
    p.engine.insert_rule(s, &[0], "to { opacity: 0.2 }", 0).unwrap();
    assert_eq!(p.value(ids[0], "opacity"), "0.1");
    p.engine.delete_rule(s, &[0], 0).unwrap();
    assert_eq!(p.value(ids[0], "opacity"), "0.6");
}
