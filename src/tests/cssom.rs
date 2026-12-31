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
    assert_eq!(text(&e, s, &[12]), "@font-face { font-family: foo; src: url(\"a.woff\") format(\"woff\"); }");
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
    assert_eq!(ids.len(), fresh_ids.len());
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

#[test]
fn rule_style_reads_and_writes_like_css_style_declaration() {
    let (mut e, s) = sheet(".a { margin: 1px 2px; color: red !important; --x: 1 }");
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("margin: 1px 2px; color: red !important; --x: 1;"));
    assert_eq!(
        e.rule_style_property_names(s, &[0]),
        Some(["margin-top", "margin-right", "margin-bottom", "margin-left", "color", "--x"].map(String::from).to_vec())
    );
    assert_eq!(e.rule_style_get_property(s, &[0], "margin"), Some(("1px 2px".into(), false)));
    assert_eq!(e.rule_style_get_property(s, &[0], "color"), Some(("red".into(), true)));
    assert_eq!(e.rule_style_get_property(s, &[0], "bogus"), Some((String::new(), false)));
    assert_eq!(e.rule_style_set_property(s, &[0], "opacity", "red", false), Ok(()));
    assert_eq!(e.rule_style_get_property(s, &[0], "opacity"), Some((String::new(), false)));
    assert_eq!(e.rule_style_set_property(s, &[0], "margin-left", "5px", false), Ok(()));
    assert_eq!(e.rule_style_get_property(s, &[0], "margin"), Some(("1px 2px 1px 5px".into(), false)));
    assert_eq!(e.rule_style_remove_property(s, &[0], "margin"), Ok("1px 2px 1px 5px".into()));
    assert_eq!(e.rule_style_set_property(s, &[0], "color", "", false), Ok(()));
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("--x: 1;"));
    assert_eq!(e.rule_style_set_css_text(s, &[0], "color: olivedrab; &.d { color: peru; }"), Ok(()));
    assert_eq!(text(&e, s, &[0]), ".a { color: olivedrab; }");
    assert_eq!(e.rule_style_css_text(s, &[]), None);
}

#[test]
fn setting_style_on_a_nested_rule_keeps_its_children() {
    let (mut e, s) = sheet(NESTED_SAMPLE);
    e.rule_style_set_css_text(s, &[0], "color: olivedrab; &.d { color: peru; }").unwrap();
    assert_eq!(text(&e, s, &[0]), ".a {\n  color: olivedrab;\n  & .b { color: green; }\n  & .c { color: blue; }\n}");
}

#[test]
fn page_and_keyframe_styles_refuse_properties_that_do_not_apply() {
    let (mut e, s) = sheet("@page { margin-top: 10px; transform: scale(2) } @keyframes k { 0% { margin-top: 10px; animation-name: x } }");
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("margin-top: 10px;"));
    e.rule_style_set_property(s, &[0], "transform", "scale(2)", false).unwrap();
    assert_eq!(e.rule_style_get_property(s, &[0], "transform"), Some((String::new(), false)));
    e.rule_style_set_css_text(s, &[0], "margin-bottom: 10px; transform: rotate(45deg)").unwrap();
    assert_eq!(e.rule_style_property_names(s, &[0]).map(|n| n.len()), Some(1));
    assert_eq!(e.rule_style_get_property(s, &[0], "margin-bottom"), Some(("10px".into(), false)));
    assert_eq!(e.rule_style_property_names(s, &[1, 0]).map(|n| n.len()), Some(1));
    e.rule_style_set_property(s, &[1, 0], "animation-name", "x", false).unwrap();
    assert_eq!(e.rule_style_property_names(s, &[1, 0]).map(|n| n.len()), Some(1));
    e.rule_style_set_css_text(s, &[1, 0], "margin-bottom: 10px; animation-name: x; animation-timing-function: ease-in").unwrap();
    assert_eq!(e.rule_style_css_text(s, &[1, 0]).as_deref(), Some("margin-bottom: 10px; animation-timing-function: ease-in;"));
    e.rule_style_set_property(s, &[1, 0], "animation-timing-function", "steps(2)", false).unwrap();
    assert_eq!(e.rule_style_get_property(s, &[1, 0], "animation-timing-function"), Some(("steps(2)".into(), false)));
    e.rule_style_remove_property(s, &[1, 0], "animation-timing-function").unwrap();
    assert_eq!(text(&e, s, &[1, 0]), "0% { margin-bottom: 10px; }");
    assert_eq!(e.rule_style_set_property(s, &[], "color", "red", false), Err(CssomError::NotFound));
    let (mut e, s) = sheet("@media all {}");
    assert_eq!(e.rule_style_set_property(s, &[0], "color", "red", false), Err(CssomError::NotSupported));
}

#[test]
fn key_text_and_keyframes_name_setters() {
    let (mut e, s) = sheet("@keyframes k { from { top: 0 } to { top: 1px } 50% { top: 2px } 25%, 75% { top: 3px } } @keyframes empty {}");
    let key = |e: &Engine, i: usize| info(e, s, &[0, i]).attribute("keyText").map(str::to_owned);
    assert_eq!([0, 1, 2, 3].map(|i| key(&e, i)), [Some("0%"), Some("100%"), Some("50%"), Some("25%, 75%")].map(|k| k.map(String::from)));
    for (set, want) in [
        ("10%", "10%"),
        ("from", "0%"),
        ("to", "100%"),
        ("10%, 90%", "10%, 90%"),
        ("from, to", "0%, 100%"),
        ("ENTRY 10%, exit -5%", "entry 10%, exit -5%"),
        ("cover calc(150%)", "cover 150%"),
        ("scroll 10%", "scroll 10%"),
    ] {
        e.keyframe_set_key_text(s, &[0, 0], set).unwrap();
        assert_eq!(key(&e, 0).as_deref(), Some(want));
    }
    e.keyframe_set_key_text(s, &[0, 0], "50%").unwrap();
    assert_eq!(e.keyframe_set_key_text(s, &[0, 0], "invalid"), Err(CssomError::Syntax));
    for bad in ["", "entry", "entry from", "10% entry", "nowhere 10%", "110%", "entry 10px"] {
        assert_eq!(e.keyframe_set_key_text(s, &[0, 0], bad), Err(CssomError::Syntax), "{bad}");
    }
    assert_eq!(key(&e, 0).as_deref(), Some("50%"));
    e.keyframes_set_name(s, &[1], "bar").unwrap();
    assert_eq!(info(&e, s, &[1]).attribute("name"), Some("bar"));
    assert_eq!(text(&e, s, &[1]).split_whitespace().collect::<String>(), "@keyframesbar{}");
    e.keyframes_set_name(s, &[1], "initial").unwrap();
    assert_eq!(text(&e, s, &[1]).split_whitespace().collect::<String>(), "@keyframes\"initial\"{}");
    e.keyframes_set_name(s, &[1], "none").unwrap();
    assert_eq!(text(&e, s, &[1]).split_whitespace().collect::<String>(), "@keyframes\"none\"{}");
    assert!(e.keyframes("none").is_some());
}

#[test]
fn font_feature_values_keep_valid_definitions_only() {
    let (mut e, s) = sheet("");
    for (rule, read) in [
        ("@font-feature-values bongo { @styleset { abc:, ok: 1 } }", Some("@font-feature-values bongo { @styleset { } }")),
        ("@font-feature-values bongo { @styleset { a: 1 -1; b: 1.5; c: red; d: 3 } }", Some("@font-feature-values bongo { @styleset { d: 3; } }")),
        (
            "@font-feature-values bongo { @stylistic { a: 1 2; b: 2 } @character-variant { c: 1 2; d: 1 2 3 } }",
            Some("@font-feature-values bongo { @stylistic { b: 2; } @character-variant { c: 1 2; } }"),
        ),
        (
            "@font-feature-values bongo { @styleset { blah: 1; de-blah: 1; blah: 2; } @styleset { x: 4 } }",
            Some("@font-feature-values bongo { @styleset { blah: 2; de-blah: 1; x: 4; } }"),
        ),
        (
            r"@font-feature-values bongo { @styleset { H\e5kon: 1; complex\20 blah: 2 } }",
            Some(r"@font-feature-values bongo { @styleset { Håkon: 1; complex\ blah: 2; } }"),
        ),
        ("@font-feature-values bongo,, super { @styleset { a: 1 } }", None),
        ("@font-feature-values bongo, serif { @styleset { a: 1 } }", None),
        ("@font-feature-values --bongo { @styleset { a: 1 } }", None),
    ] {
        match read {
            Some(read) => {
                e.insert_rule(s, &[], rule, 0).unwrap();
                assert_eq!(text(&e, s, &[0]), read, "{rule}");
                e.delete_rule(s, &[], 0).unwrap();
            }
            None => assert_eq!(e.insert_rule(s, &[], rule, 0), Err(CssomError::Syntax), "{rule}"),
        }
    }
}

#[test]
fn any_namespace_is_written_only_when_a_default_namespace_is_declared() {
    for (prelude, cases) in [
        ("@namespace ns url(ns);", [("*|e", "e"), ("*|*", "*"), ("*|*.c", ".c"), ("*|e:hover", "e:hover"), ("|e", "|e"), ("ns|e", "ns|e")]),
        (
            "@namespace url(d); @namespace ns url(ns);",
            [("*|e", "*|e"), ("*|*", "*|*"), ("*|*.c", "*|*.c"), ("*|e:hover", "*|e:hover"), ("|e", "|e"), ("ns|e", "ns|e")],
        ),
    ] {
        let nested = [(":is(.a .b)", ":is(.a .b)"), (":nth-child(1 of .a)", ":nth-child(1 of .a)")];
        for (written, read) in cases.into_iter().chain(nested) {
            let (e, s) = sheet(&format!("{prelude} {written} {{}}"));
            let last = e.rule_count(s, &[]).unwrap_or_default() - 1;
            assert_eq!(info(&e, s, &[last]).attribute("selectorText"), Some(read), "{prelude} {written}");
        }
    }
}

#[test]
fn dir_is_written_in_lowercase_and_any_other_identifier_is_kept() {
    for (written, read) in [(":dir(rtl)", ":dir(rtl)"), (":dir( LTR )", ":dir(ltr)"), (":dir(auto)", ":dir(auto)")] {
        let (e, s) = sheet(&format!("{written} {{}}"));
        assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some(read), "{written}");
    }
    for invalid in [":dir()", ":dir(ltr, rtl)", ":dir(\"ltr\")"] {
        let (e, s) = sheet(&format!("{invalid} {{}} b {{}}"));
        assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some("b"), "{invalid}");
    }
}

#[test]
fn lang_ranges_keep_whether_they_were_identifiers_or_strings() {
    for (written, read) in [
        (":lang(ja)", ":lang(ja)"),
        (":lang( j\\ a )", ":lang(j\\ a)"),
        (":lang(\"de-DE\", en)", ":lang(\"de-DE\", en)"),
        (":lang(\"*-CH\")", ":lang(\"*-CH\")"),
    ] {
        let (e, s) = sheet(&format!("{written} {{}}"));
        assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some(read), "{written}");
    }
}

#[test]
fn a_prefix_bound_to_the_default_namespace_is_written_as_no_prefix() {
    let prelude = "@namespace url(d); @namespace nsd url(d); @namespace ns url(ns);";
    for (written, read) in [
        ("nsd|e", "e"),
        ("nsd|*", "*"),
        ("nsd|e.c", "e.c"),
        ("nsd|e::before", "e::before"),
        ("nsd|*.c", ".c"),
        ("nsd|*#i", "#i"),
        ("nsd|*:hover", ":hover"),
        ("nsd|*::before", "::before"),
        ("nsd|*[attr]", "[attr]"),
        ("ns|e", "ns|e"),
        ("*|e", "*|e"),
    ] {
        let (e, s) = sheet(&format!("{prelude} {written} {{}}"));
        let last = e.rule_count(s, &[]).unwrap_or_default() - 1;
        assert_eq!(info(&e, s, &[last]).attribute("selectorText"), Some(read), "{written}");
    }
}

#[test]
fn selector_text_setter_rebuilds_nested_rules() {
    let (mut e, s) = sheet(NESTED_SAMPLE);
    e.rule_set_selector_text(s, &[0, 0], "div.b .c &").unwrap();
    e.rule_set_selector_text(s, &[0, 1], ".c div.b &, div &").unwrap();
    e.insert_rule(s, &[0], "div & {}", 0).unwrap();
    assert_eq!(text(&e, s, &[0]), ".a {\n  color: red;\n  div & { }\n  div.b .c & { color: green; }\n  .c div.b &, div & { color: blue; }\n}");
    e.rule_set_selector_text(s, &[0], "!!").unwrap();
    assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some(".a"));
    e.rule_set_selector_text(s, &[0], "a { color: red").unwrap();
    assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some(".a"));
    e.rule_set_selector_text(s, &[0], "  #x  >  p ").unwrap();
    assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some("#x > p"));
    assert_eq!(e.rule_count(s, &[0]), Some(3));
    let (mut e, s) = sheet("@media all {} .a { color: red; & { color: blue } }");
    assert_eq!(e.rule_set_selector_text(s, &[0], "p"), Err(CssomError::NotSupported));
}

#[test]
fn changing_the_outer_selector_moves_the_nested_rules_with_it() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "id")]), ("span", Some(1), &[("class", "x")])]);
    let s = p.sheet(".a { & .x { color: red } z-index: 1 } .q .x { color: blue }");
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 0)");
    p.engine.rule_set_selector_text(s, &[0], "#id").unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(255, 0, 0)");
    assert_eq!(p.value(ids[1], "z-index"), "1");
    p.engine.rule_style_set_property(s, &[0, 0], "color", "green", false).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
    p.engine.rule_style_set_property(s, &[1], "color", "navy", true).unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 128, 0)");
    p.engine.rule_set_selector_text(s, &[1], ".x").unwrap();
    p.engine.rule_style_set_css_text(s, &[1], "color: navy !important").unwrap();
    assert_eq!(p.value(ids[2], "color"), "rgb(0, 0, 128)");
    same_as_reparsed_tree(&mut p, &ids, s, &[("html", None, &[]), ("div", Some(0), &[("id", "id")]), ("span", Some(1), &[("class", "x")])]);
}

fn same_as_reparsed_tree(p: &mut Page, ids: &[crate::NodeId], s: SheetId, tree: &[super::Spec]) {
    let css = p.engine.sheet_css_text(s).unwrap();
    let mut fresh = Page::new();
    let fresh_ids = fresh.tree(tree);
    fresh.sheet(&css);
    assert_eq!(ids.len(), fresh_ids.len());
    for (node, other) in ids.iter().zip(&fresh_ids) {
        for prop in DIFF_PROPS {
            assert_eq!(p.value(*node, prop), fresh.value(*other, prop), "{prop}; sheet now:\n{css}");
        }
    }
}

mod imports {
    use super::*;
    use crate::ImportRequest;

    fn request(path: &[usize], url: &str) -> ImportRequest {
        ImportRequest { path: path.to_vec(), url: url.into() }
    }

    #[test]
    fn in_place_edits_are_charged_to_the_sheet() {
        let mut p = Page::new();
        let s = p.sheet("p { color: red } @keyframes k { from { opacity: 0 } }");
        let held = |p: &Page| p.engine.sheet_bytes(s).unwrap_or_default();
        let start = held(&p);
        let long = "x".repeat(5000);
        p.engine.rule_style_set_property(s, &[0], "--long", &long, false).unwrap();
        assert!(held(&p) >= start + 5000, "{} {}", held(&p), start);
        p.engine.rule_style_remove_property(s, &[0], "--long").unwrap();
        assert!(held(&p) < start + 100, "{} {}", held(&p), start);
        p.engine.rule_style_set_css_text(s, &[0], &format!("color: blue; --a: {long}")).unwrap();
        assert!(held(&p) >= start + 5000);
        p.engine.rule_style_set_css_text(s, &[0], "color: blue").unwrap();
        p.engine.rule_set_selector_text(s, &[0], &format!(".{long}")).unwrap();
        assert!(held(&p) >= start + 5000);
        p.engine.rule_set_selector_text(s, &[0], "p").unwrap();
        p.engine.keyframes_set_name(s, &[1], &format!("k{long}")).unwrap();
        assert!(held(&p) >= start + 5000);
        p.engine.keyframes_set_name(s, &[1], "k").unwrap();
        assert!(held(&p) < start + 100, "{} {}", held(&p), start);
    }

    #[test]
    fn an_opaque_import_cascades_but_its_rules_stay_unreadable() {
        let mut p = Page::new();
        let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[])]);
        let s = p.sheet("@import 'http://other.test/x.css'; p { order: 1 }");
        assert!(p.engine.set_import_sheet(s, &[0], "http://other.test/x.css", Some("@import 'y.css'; p { z-index: 5 }"), None, false));
        assert_eq!(p.value(ids[1], "z-index"), "5");
        assert_eq!(p.engine.pending_imports(s), [request(&[0, 0], "http://other.test/y.css")]);
        assert!(info(&p.engine, s, &[0]).has_style_sheet);
        assert!(!p.engine.rule_path_readable(s, &[0]));
        assert!(!p.engine.rule_path_readable(s, &[0, 0]));
        assert!(p.engine.rule_path_readable(s, &[]) && p.engine.rule_path_readable(s, &[1]));
        assert_eq!(p.engine.rule_count(s, &[0]), None);
        assert!(p.engine.rule_info(s, &[0, 0]).is_none());
        assert_eq!(p.engine.insert_rule(s, &[0], "p { color: red }", 0), Err(CssomError::NotFound));
        assert_eq!(p.engine.delete_rule(s, &[0], 0), Err(CssomError::NotFound));
        assert!(p.engine.rule_style_set_property(s, &[0, 1], "z-index", "6", false).is_err());
        assert_eq!(p.value(ids[1], "z-index"), "5");
    }

    #[test]
    fn imported_sheets_cascade_at_the_import() {
        let mut p = Page::new();
        let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[("class", "x")])]);
        let s = p.sheet("@import url(a.css) layer(base); @import 'print.css' print; @import 'no.css' supports(display: bogus); p { color: red }");
        p.engine.set_sheet_base_url(s, Some("http://example.test/css/main.css"));
        assert_eq!(p.engine.pending_imports(s), [request(&[0], "http://example.test/css/a.css"), request(&[1], "http://example.test/css/print.css")]);
        assert!(p.engine.set_import_sheet(
            s,
            &[0],
            "http://example.test/css/a.css",
            Some(".x { color: blue; z-index: 3; background-image: url(i.png) }"),
            None,
            true
        ));
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)");
        assert_eq!(p.value(ids[1], "z-index"), "3");
        assert_eq!(p.value(ids[1], "background-image"), "url(\"http://example.test/css/i.png\")");
        assert!(p.engine.set_import_sheet(s, &[1], "http://example.test/css/print.css", Some("p { z-index: 9 }"), None, true));
        assert_eq!(p.value(ids[1], "z-index"), "3");
        assert!(p.engine.pending_imports(s).is_empty());
        assert!(!p.engine.set_import_sheet(s, &[0], "http://example.test/css/a.css", Some("p { z-index: 1 }"), None, true));
        let import = info(&p.engine, s, &[0]);
        assert!(import.has_style_sheet && !import.has_child_rules);
        assert_eq!(p.engine.rule_count(s, &[0]), Some(1));
        assert_eq!(text(&p.engine, s, &[0, 0]), ".x { color: blue; z-index: 3; background-image: url(\"i.png\"); }");
        p.engine.insert_rule(s, &[0], "p { margin-left: 2px }", 1).unwrap();
        assert_eq!(p.value(ids[1], "margin-left"), "2px");
        p.engine.delete_rule(s, &[], 0).unwrap();
        assert_eq!(p.value(ids[1], "z-index"), "auto");
        p.assert_clean();
    }

    #[test]
    fn an_import_carries_its_media_supports_and_layer_to_its_rules() {
        use crate::{RuleCondition, ValueSource};
        let mut p = Page::new();
        let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[("class", "x")]), ("b", Some(1), &[])]);
        let s = p.sheet(
            "@import 'a.css' layer supports(display: grid) screen;
             @import 'b.css' layer(low) supports(color: red);
             @import 'c.css' screen;
             @scope (.x) { b { top: 5px } } @container (width >= 0px) { b { left: 6px } }",
        );
        for (i, url, css) in [(0, "a.css", "p { z-index: 1; order: 1 }"), (1, "b.css", "p { z-index: 2 }"), (2, "c.css", "p { opacity: 0.5 }")] {
            assert!(p.engine.set_import_sheet(s, &[i], url, Some(css), None, true));
        }
        p.engine.set_inline_style(ids[1], Some("display: block; container-type: inline-size")).unwrap();
        p.engine.restyle(&p.dom);
        p.dom.sizes.insert(ids[1].as_u64(), (10.0, 10.0));
        assert!(p.engine.containers_changed(&p.dom));
        p.engine.restyle(&p.dom);
        let conditions = |p: &mut Page, node, name: &str| match p.engine.value_source(&p.dom, node, None, name) {
            Some(ValueSource::Rule(r)) => r.conditions,
            other => panic!("{name}: {other:?}"),
        };
        let media = || RuleCondition::Media("screen".into());
        assert_eq!(p.value(ids[1], "z-index"), "2");
        assert_eq!(conditions(&mut p, ids[1], "order"), [media(), RuleCondition::Supports("display: grid".into()), RuleCondition::Layer(None)]);
        assert_eq!(conditions(&mut p, ids[1], "z-index"), [RuleCondition::Supports("color: red".into()), RuleCondition::Layer(Some("low".into()))]);
        assert_eq!(conditions(&mut p, ids[1], "opacity"), [media()]);
        assert_eq!(conditions(&mut p, ids[2], "top"), [RuleCondition::Scope]);
        assert_eq!(conditions(&mut p, ids[2], "left"), [RuleCondition::Container("(width >= 0px)".into())]);
        p.engine.set_device(crate::Device { print: true, ..Default::default() });
        assert_eq!(p.value(ids[1], "order"), "0");
        assert_eq!(p.value(ids[1], "opacity"), "1");
        assert_eq!(p.value(ids[1], "z-index"), "2");
    }

    #[test]
    fn nested_imports_cycles_failures_and_depth() {
        let (mut e, s) = sheet("@import 'a.css'; @import 'b.css';");
        e.set_sheet_base_url(s, Some("http://h.test/main.css"));
        assert!(e.set_import_sheet(s, &[1], "http://h.test/b.css", None, None, true));
        assert_eq!(e.pending_imports(s), [request(&[0], "http://h.test/a.css")]);
        assert!(e.set_import_sheet(s, &[0], "http://h.test/a.css", Some("@import 'a.css'; @import 'main.css'; @import 'c/d.css';"), None, true));
        assert_eq!(e.pending_imports(s), [request(&[0, 2], "http://h.test/c/d.css")]);
        let mut path = vec![0, 2];
        let mut url = String::from("http://h.test/c/d.css");
        let mut depth = 2;
        while let Some(next) = e.pending_imports(s).first().cloned() {
            assert_eq!((next.path.clone(), next.url.clone()), (path.clone(), url.clone()));
            depth += 1;
            let child = format!("x{depth}.css");
            assert!(e.set_import_sheet(s, &next.path, &next.url, Some(&format!("@import '{child}'; p {{ z-index: {depth} }}")), None, true));
            path.push(0);
            url = format!("http://h.test/c/{child}");
            assert!(depth <= 64, "no depth limit");
        }
        assert_eq!(path.len(), crate::limits::IMPORT_DEPTH + 1);
    }

    #[test]
    fn an_empty_address_or_a_fragment_does_not_name_the_page_itself() {
        let (mut e, s) = sheet("@import url(); @import '#a'; @import '?b'; @font-face { font-family: f; src: url('') }");
        e.set_sheet_base_url(s, Some("http://h.test/page#here"));
        assert_eq!(e.pending_imports(s), [request(&[2], "http://h.test/page?b")]);
        let url = String::new();
        let faces: Vec<_> = e.font_faces(s).iter().map(|f| f.sources.clone()).collect();
        assert_eq!(faces, [[crate::FontFaceSource::Url { url, format: None, tech: vec![] }]]);
    }

    #[test]
    fn imports_without_a_base_url_are_listed_as_written() {
        let (mut e, s) = sheet("@import 'rel.css'; @import 'http://abs.test/x.css';");
        assert_eq!(e.pending_imports(s), [request(&[0], "rel.css"), request(&[1], "http://abs.test/x.css")]);
        assert!(e.set_import_sheet(s, &[0], "rel.css", Some("@import 'deeper.css';"), None, true));
        assert_eq!(e.pending_imports(s).first(), Some(&request(&[0, 0], "deeper.css")));
        assert!(!e.set_import_sheet(s, &[1], "http://other.test/x.css", Some(""), None, true));
    }
}

#[test]
fn deep_import_chains_with_deep_blocks_stay_within_one_nesting_budget() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[])]);
    let deep = |n: usize| format!("{}p {{ z-index: {n} }}{}", "@media all { ".repeat(60), "}".repeat(60));
    let s = p.sheet(&format!("@import 'x0.css'; {}", deep(0)));
    p.engine.set_sheet_base_url(s, Some("http://h.test/main.css"));
    let mut level = 0;
    while let Some(next) = p.engine.pending_imports(s).first().cloned() {
        level += 1;
        let text = format!("@import 'x{level}.css'; {}", deep(level));
        assert!(p.engine.set_import_sheet(s, &next.path, &next.url, Some(&text), None, true));
        assert!(level <= crate::limits::IMPORT_DEPTH);
    }
    assert_eq!(level, crate::limits::IMPORT_DEPTH);
    p.value(ids[1], "z-index");
    let mut deepest = 0;
    let mut stack: Vec<Vec<usize>> = vec![Vec::new()];
    while let Some(path) = stack.pop() {
        deepest = deepest.max(path.len());
        for i in 0..p.engine.rule_count(s, &path).unwrap_or(0) {
            let mut child = path.clone();
            child.push(i);
            stack.push(child);
        }
    }
    assert!(deepest <= usize::from(crate::limits::PARSE_NESTING), "rule tree {deepest} deep");
    assert!(p.engine.sheet_css_text(s).is_some());
}

mod font_faces {
    use super::*;
    use crate::{FontDisplay, FontFaceSource, FontFaceStyle};

    fn descriptor(descriptor: &str, value: &str) -> String {
        let (e, s) = sheet(&format!("@font-face {{ {descriptor}: {value} }}"));
        e.rule_style_get_property(s, &[0], descriptor).map(|v| v.0).unwrap_or_default()
    }

    fn src_valid(src: &str) -> bool {
        let (mut e, s) = sheet("");
        e.insert_rule(s, &[], &format!("@font-face {{ src: {src}}}"), 0).unwrap();
        e.rule_style_get_property(s, &[0], "src").is_some_and(|v| !v.0.is_empty())
    }

    #[test]
    fn src_follows_wpt_font_face_src_tests() {
        let format = [
            ("url(\"foo.ttf\")", true),
            ("url(\"foo.ttf\"), url(\"bar.ttf\")", true),
            ("url(\"foo.ttf\") format()", false),
            ("url(\"foo.ttf\") dummy()", false),
            ("url(\"foo.ttf\") format(\"woff\") dummy()", false),
            ("url(\"foo.ttf\") dummy() format(\"woff\")", false),
            ("url(\"foo.ttf\") format(\"collection\")", true),
            ("url(\"foo.ttf\") format(\"woff2\")", true),
            ("url(\"foo.ttf\") format(\"opentype\", \"truetype\")", false),
            ("url(\"foo.ttf\") format(collection)", true),
            ("url(\"foo.ttf\") format(woff2)", true),
            ("url(\"foo.ttf\") format(opentype, truetype)", false),
            ("url(\"foo.ttf\") format(opentype truetype)", false),
            ("url(\"foo.ttf\") format(auto)", false),
            ("url(\"foo.ttf\") format(none)", false),
            ("url(\"foo.ttf\") format(xyzzy)", false),
            ("url(\"foo.ttf\") format(\"embedded-opentype\"), url(\"bar.html\")", true),
            ("url(\"foo.ttf\") format(svg), url(\"bar.html\")", true),
            ("url(\"foo.ttf\") format(xyzz 200px), url(\"bar.html\")", true),
            ("url(\"foo.ttf\") dummy(xyzzy), url(\"bar.html\")", true),
            ("url(\"foo.ttf\") format(), url(\"bar.html\")", true),
        ];
        let list = [
            ("local(inherit), url(foo.ttf)", true),
            ("local(\"myfont\"), local(unset)", true),
            ("local(), url(foo.ttf)", true),
            ("local(12px monospace), url(foo.ttf)", true),
            ("local(\"myfont\") format(opentype), url(foo.ttf)", true),
            ("url(not a valid url/bar.ttf), url(foo.ttf)", true),
            ("url(foo.ttf) tech(unknown), url(foo.ttf)", true),
            ("url(foo.ttf), url(something.ttf) format(broken)", true),
            ("/* an empty component */, url(foo.ttf)", true),
            ("local(\"\"), url(foo.ttf), unparseable-garbage, local(\"another font name\")", true),
            ("local(), local(initial)", false),
            ("local(\"textfont\") format(opentype), local(\"emoji\") tech(color-COLRv0)", false),
            ("local(), /*empty*/, url(should be quoted.ttf), junk", false),
            ("url(foo.ttf) format(unknown), url(bar.ttf) tech(broken)", false),
            ("url(foo.ttf) tech(color-COLRv0) otherfunc(othervalue), junk", false),
        ];
        let local = [
            ("local(A) dummy()", false),
            ("dummy() local(A)", false),
            ("local(  A  )", true),
            ("local(A    B)", true),
            ("local(default)", false),
            ("local(inherit)", false),
            ("local(unset)", false),
            ("local(default A)", true),
            ("local(\"inherit\")", true),
        ];
        let tech = [
            ("url(\"foo.ttf\") tech()", false),
            ("url(\"foo.ttf\") tech(features-opentype)", true),
            ("url(\"foo.ttf\") tech(color-COLRv1)", true),
            ("url(\"foo.ttf\") tech(palettes)", true),
            ("url(\"foo.ttf\") tech(\"variations\")", false),
            ("url(\"foo.ttf\") tech(features-opentype, color-COLRv0, variations, palettes)", true),
            ("url(\"foo.ttf\") tech(features-opentype color-COLRv0 variations palettes)", false),
            ("url(\"foo.ttf\") tech(feature-opentype)", false),
            ("url(\"foo.ttf\") tech(xyzzy, features-opentype)", false),
            ("url(\"foo.ttf\") format(opentype) tech(features-opentype)", true),
            ("url(\"foo.ttf\") tech(features-opentype) format(opentype)", false),
            ("url(\"foo.ttf\") tech(incremental, color-SVG, features-graphite, features-aat), url(\"bar.html\")", true),
            ("url(\"foo.ttf\") dummy(\"opentype\") tech(variations)", false),
            ("url(\"foo.ttf\") format(opentype) tech(features-opentype) dummy(something)", false),
            ("url(\"foo.ttf\") format(dummy), url(\"foo.ttf\") tech(variations)", true),
        ];
        for (src, valid) in format.iter().chain(&list).chain(&local).chain(&tech) {
            assert_eq!(src_valid(src), *valid, "src: {src}");
        }
    }

    #[test]
    fn other_descriptors_follow_wpt() {
        for d in ["ascent-override", "descent-override", "line-gap-override"] {
            for (value, want) in
                [("normal", "normal"), ("0%", "0%"), ("50%", "50%"), ("110%", "110%"), ("100000000000%", "100000000000%"), ("-1%", ""), ("10px", "")]
            {
                assert_eq!(descriptor(d, value), want, "{d}: {value}");
            }
        }
        for (value, valid) in [("100%", true), ("0%", true), ("100000000000%", true), ("-100%", false), ("-1%", false)] {
            assert_eq!(!descriptor("size-adjust", value).is_empty(), valid, "size-adjust: {value}");
        }
        for (name, value) in [("font-weight", "999.8 999.9"), ("font-style", "oblique 10.3deg 20.7deg")] {
            assert_eq!(descriptor(name, value), value);
        }
        for name in ["font-width", "font-stretch"] {
            for value in ["auto", "normal", "condensed", "125%", "75% 125%"] {
                let (e, s) = sheet(&format!("@font-face {{ {name}: {value}; }}"));
                assert_eq!(e.rule_style_get_property(s, &[0], "font-stretch").map(|v| v.0).as_deref(), Some(value));
            }
            for value in ["-1%", "125", "condensed expanded normal", "normal, expanded"] {
                let (e, s) = sheet(&format!("@font-face {{ {name}: {value}; }}"));
                assert_eq!(e.rule_style_get_property(s, &[0], "font-stretch").map(|v| v.0).as_deref(), Some(""));
            }
        }
        let (e, s) = sheet("@font-face { font-stretch: condensed; font-width: expanded; }");
        assert_eq!(e.rule_style_get_property(s, &[0], "font-stretch").map(|v| v.0).as_deref(), Some("expanded"));
        let (e, s) = sheet(
            "@font-face { src: url(http://foo/bar/font.ttf); } @font-face { font-family: STIXGeneral; src: local(STIXGeneral), url(/stixfonts/STIXGeneral.otf); unicode-range: U+000-49F, U+2000-27FF; font-variant: oldstyle-nums }",
        );
        assert_eq!(e.rule_style_get_property(s, &[0], "src").map(|v| v.0).as_deref(), Some("url(\"http://foo/bar/font.ttf\")"));
        assert_eq!(e.rule_style_get_property(s, &[1], "font-family").map(|v| v.0).as_deref(), Some("STIXGeneral"));
        assert_eq!(e.rule_style_get_property(s, &[1], "unicode-range").map(|v| v.0).as_deref(), Some("U+0-49F, U+2000-27FF"));
        assert_eq!(e.rule_style_get_property(s, &[1], "font-variant").map(|v| v.0).as_deref(), Some(""));
        assert!(!text(&e, s, &[1]).contains('\n'));
        assert_eq!(descriptor("font-weight", "bold"), "bold");
        assert_eq!(descriptor("font-weight", "100 900"), "100 900");
        assert_eq!(descriptor("font-weight", "1001"), "");
        assert_eq!(descriptor("font-style", "oblique 10deg 20deg"), "oblique 10deg 20deg");
        assert_eq!(descriptor("font-style", "oblique 100deg"), "");
        assert_eq!(descriptor("font-display", "swap"), "swap");
        assert_eq!(descriptor("font-feature-settings", "\"liga\" 0, \"kern\""), "\"liga\" 0, \"kern\"");
        assert_eq!(descriptor("font-family", "serif inherit"), "serif inherit");
        assert_eq!(descriptor("font-family", "inherit"), "");
    }

    #[test]
    fn font_faces_count_in_every_conditional_rule_of_elements() {
        for around in ["@starting-style", "@container (width > 1px)", "@scope (p)", "@layer a", "@supports (top: 0)"] {
            let (e, s) = sheet(&format!("{around} {{ @font-face {{ font-family: F; src: url(f.ttf) }} }}"));
            assert_eq!(e.font_faces(s).len(), 1, "{around}");
        }
    }

    #[test]
    fn a_sheet_that_does_not_apply_has_no_font_faces() {
        let (mut e, s) = sheet("@font-face { font-family: F; src: url(f.ttf) }");
        assert_eq!(e.font_faces(s).len(), 1);
        assert!(e.set_sheet_disabled(s, true));
        assert_eq!(e.font_faces(s).len(), 0);
        assert!(e.set_sheet_disabled(s, false) && e.set_sheet_media(s, "print"));
        assert_eq!(e.font_faces(s).len(), 0);
        assert!(e.set_sheet_media(s, "screen"));
        assert_eq!(e.font_faces(s).len(), 1);
    }

    #[test]
    fn font_faces_resolve_urls_and_follow_conditions() {
        let (mut e, s) = sheet(
            "@import 'more.css';
             @font-face { font-family: \"My Font\"; src: local(Foo Bar), url(f.woff2) format(woff2) tech(variations), url(f.ttf); font-weight: 300 700; font-style: oblique 5deg; font-stretch: condensed 125%; unicode-range: U+0-7F; font-display: swap; ascent-override: 90%; size-adjust: 110%; font-feature-settings: \"liga\" 0; font-variation-settings: \"wght\" 400 }
             @media print { @font-face { font-family: P; src: url(p.ttf) } }
             @media screen { @layer x { @font-face { font-family: S; src: url(s.ttf) } } }
             @supports (bogus: 1) { @font-face { font-family: U; src: url(u.ttf) } }",
        );
        e.set_sheet_base_url(s, Some("http://h.test/css/main.css"));
        assert!(e.set_import_sheet(
            s,
            &[0],
            "http://h.test/css/more.css",
            Some("@font-face { font-family: I; src: url(i.otf) }"),
            Some("http://cdn.test/x/more.css"),
            true
        ));
        let faces = e.font_faces(s);
        let families: Vec<(Vec<usize>, Option<String>)> = faces.iter().map(|f| (f.path.clone(), f.family.clone())).collect();
        assert_eq!(families, [(vec![0, 0], Some("I".into())), (vec![1], Some("My Font".into())), (vec![3, 0, 0], Some("S".into()))]);
        assert_eq!(
            faces.first().map(|f| f.sources.clone()),
            Some(vec![FontFaceSource::Url { url: "http://cdn.test/x/i.otf".into(), format: None, tech: vec![] }])
        );
        let f = faces.get(1).unwrap();
        assert_eq!(
            f.sources,
            [
                FontFaceSource::Local("Foo Bar".into()),
                FontFaceSource::Url { url: "http://h.test/css/f.woff2".into(), format: Some("woff2".into()), tech: vec!["variations".into()] },
                FontFaceSource::Url { url: "http://h.test/css/f.ttf".into(), format: None, tech: vec![] },
            ]
        );
        assert_eq!(f.weight, Some((300.0, 700.0)));
        assert_eq!(f.style, Some(FontFaceStyle::Oblique(5.0, 5.0)));
        assert_eq!(f.stretch, Some((75.0, 125.0)));
        assert_eq!(f.unicode_range, [(0, 0x7f)]);
        assert_eq!(f.display, FontDisplay::Swap);
        assert_eq!(f.ascent_override, Some(0.9));
        assert_eq!(f.descent_override, None);
        assert!((f.size_adjust - 1.1).abs() < 1e-6);
        assert_eq!(f.feature_settings, [("liga".to_owned(), 0)]);
        assert_eq!(f.variation_settings, [("wght".to_owned(), 400.0)]);
        e.rule_style_set_property(s, &[1], "font-weight", "bold", false).unwrap();
        e.rule_style_set_property(s, &[1], "font-weight", "heavy", false).unwrap();
        assert_eq!(e.font_faces(s).get(1).and_then(|f| f.weight), Some((700.0, 700.0)));
        e.rule_style_set_css_text(s, &[1], "font-family: X; src: url(x.ttf); color: red").unwrap();
        assert_eq!(e.rule_style_css_text(s, &[1]).as_deref(), Some("font-family: X; src: url(\"x.ttf\");"));
    }
}

#[test]
fn font_face_descriptors_reach_the_host_typed() {
    use crate::{FontDisplay, FontFaceRule, FontFaceStyle};
    let face = |body: &str| -> FontFaceRule {
        let (e, s) = sheet(&format!("@font-face {{ font-family: F; src: url(f.woff2); {body} }}"));
        e.font_faces(s).pop().unwrap()
    };
    for (value, want) in [
        ("normal", Some(FontFaceStyle::Normal)),
        ("italic", Some(FontFaceStyle::Italic)),
        ("auto", None),
        ("oblique", Some(FontFaceStyle::Oblique(14.0, 14.0))),
        ("oblique 0", None),
        ("oblique 0deg 20deg", Some(FontFaceStyle::Oblique(0.0, 20.0))),
        ("oblique 50grad", Some(FontFaceStyle::Oblique(45.0, 45.0))),
        ("oblique -0.125turn 0.25turn", Some(FontFaceStyle::Oblique(-45.0, 90.0))),
        ("oblique 91deg", None),
        ("oblique 10px", None),
        ("slanted", None),
    ] {
        assert_eq!(face(&format!("font-style: {value}")).style, want, "{value}");
    }
    let Some(FontFaceStyle::Oblique(low, high)) = face("font-style: oblique 0.5rad").style else { panic!("not oblique") };
    assert!((low - 28.6479).abs() < 1e-3 && low == high, "{low} {high}");
    for (value, want) in [
        ("auto", FontDisplay::Auto),
        ("block", FontDisplay::Block),
        ("SWAP", FontDisplay::Swap),
        ("fallback", FontDisplay::Fallback),
        ("optional", FontDisplay::Optional),
        ("later", FontDisplay::Auto),
    ] {
        assert_eq!(face(&format!("font-display: {value}")).display, want, "{value}");
    }
    assert_eq!(face("font-weight: normal").weight, Some((400.0, 400.0)));
    assert_eq!(face("font-weight: normal bold").weight, Some((400.0, 700.0)));
    assert_eq!(face("font-weight: auto").weight, None);
    assert_eq!(face("font-stretch: auto").stretch, None);
    assert_eq!(face("font-stretch: ultra-condensed ultra-expanded").stretch, Some((50.0, 200.0)));
    let tags = |text: &str| face(&format!("font-feature-settings: {text}")).feature_settings;
    assert_eq!(tags("normal"), []);
    assert_eq!(tags("'liga' off, 'swsh' 2, 'kern' on, 'dlig'"), [("liga".into(), 0), ("swsh".into(), 2), ("kern".into(), 1), ("dlig".into(), 1)]);
    assert_eq!(tags("inherit"), []);
    assert_eq!(face("font-variation-settings: normal").variation_settings, []);
}

#[test]
fn margin_rules_live_inside_page_rules() {
    let (mut e, s) = sheet("@page { size: a4; @top-left { content: 'a'; color: red } @middle { color: red } @bottom-center {} }");
    assert_eq!(e.rule_count(s, &[0]), Some(2));
    let first = info(&e, s, &[0, 0]);
    assert_eq!((first.interface, first.attribute("name")), ("CSSMarginRule", Some("top-left")));
    assert_eq!(first.css_text, "@top-left { content: 'a'; color: red; }");
    assert_eq!(text(&e, s, &[0]), "@page { size: a4; @top-left { content: 'a'; color: red; } @bottom-center { } }");

    assert_eq!(e.insert_rule(s, &[0], "@right-middle { color: blue }", 1), Ok(1));
    assert_eq!(e.insert_rule(s, &[0], "p { color: blue }", 1), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[0], "@middle { color: blue }", 1), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[0], "@top-left x { color: blue }", 1), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[0], "@top-left { color: blue }", 9), Err(CssomError::IndexSize));
    assert_eq!(info(&e, s, &[0, 1]).attribute("name"), Some("right-middle"));

    e.rule_style_set_property(s, &[0, 1], "color", "green", true).unwrap();
    assert_eq!(e.rule_style_get_property(s, &[0, 1], "color"), Some(("green".into(), true)));
    assert_eq!(e.rule_style_remove_property(s, &[0, 1], "COLOR").as_deref(), Ok("green"));
    assert_eq!(e.rule_style_css_text(s, &[0, 1]).as_deref(), Some(""));
    e.rule_style_set_css_text(s, &[0, 1], "width: 1px; height: 2px").unwrap();
    assert_eq!(e.rule_style_property_names(s, &[0, 1]), Some(vec!["width".into(), "height".into()]));

    assert_eq!(e.delete_rule(s, &[0], 0), Ok(()));
    assert_eq!(text(&e, s, &[0]), "@page { size: a4; @right-middle { width: 1px; height: 2px; } @bottom-center { } }");
}

#[test]
fn position_try_rules_have_an_editable_style() {
    let (mut e, s) = sheet("@position-try --below { top: anchor(bottom); color: red }");
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("top: anchor(bottom);"));
    for (name, value, important) in [("left", "3px", false), ("left", "4px", true), ("position", "static", false), ("--x", "1", false), ("left", "red", false)]
    {
        e.rule_style_set_property(s, &[0], name, value, important).unwrap();
    }
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("top: anchor(bottom); left: 3px;"));
    assert_eq!(e.rule_style_remove_property(s, &[0], "top").as_deref(), Ok("anchor(bottom)"));
    assert_eq!(text(&e, s, &[0]), "@position-try --below { left: 3px; }");
    e.rule_style_set_css_text(s, &[0], "color: red; top: 10px; top: 20px !important; --x: 1").unwrap();
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("top: 10px;"));
}

#[test]
fn position_try_rules_take_only_the_properties_css_anchor_position_lists() {
    let kept = |name: &str, value: &str| {
        let (e, s) = sheet(&format!("@position-try --pf {{ {name}: {value} }}"));
        e.rule_style_get_property(s, &[0], name).is_some_and(|(v, _)| !v.is_empty())
    };
    let sides = ["top", "right", "bottom", "left", "block", "inline", "block-start", "block-end", "inline-start", "inline-end"];
    let margins = sides.iter().map(|s| format!("margin-{s}"));
    let insets = sides.iter().map(|s| if ["top", "right", "bottom", "left"].contains(s) { (*s).to_owned() } else { format!("inset-{s}") });
    let sizes = ["", "min-", "max-"].iter().flat_map(|p| ["width", "height", "block-size", "inline-size"].map(|s| format!("{p}{s}")));
    let rest = ["margin", "inset", "place-self", "align-self", "justify-self", "position-anchor", "position-area"].map(str::to_owned);
    for name in margins.chain(insets).chain(sizes).chain(rest) {
        for value in ["unset", "revert-layer", "var(--x)"] {
            assert!(kept(&name, value), "{name}: {value}");
        }
        assert!(!kept(&name, "unset !important"), "{name}: unset !important");
    }
    for name in [
        "--custom",
        "color",
        "font-size",
        "border-width",
        "padding",
        "display",
        "position",
        "float",
        "background",
        "writing-mode",
        "direction",
        "justify-content",
        "align-content",
        "justify-items",
        "align-items",
        "place-items",
        "syntax",
    ] {
        assert!(!kept(name, "unset"), "{name}");
    }
}

#[test]
fn font_face_and_keyframe_styles_drop_what_is_removed() {
    let (mut e, s) = sheet("@font-face { font-family: F; font-weight: bold } @keyframes k { from { top: 1px; animation-composition: add } }");
    assert_eq!(e.rule_style_remove_property(s, &[0], "FONT-weight").as_deref(), Ok("bold"));
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("font-family: F;"));
    e.rule_style_set_property(s, &[0], "font-family", "  ", false).unwrap();
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("font-family: F;"));
    e.rule_style_set_property(s, &[0], "font-family", "", false).unwrap();
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some(""));

    assert_eq!(text(&e, s, &[1, 0]), "0% { top: 1px; animation-composition: add; }");
    e.rule_style_set_property(s, &[1, 0], "animation-composition", "accumulate", false).unwrap();
    assert_eq!(e.rule_style_get_property(s, &[1, 0], "animation-composition"), Some(("accumulate".into(), false)));
    e.rule_style_set_property(s, &[1, 0], "top", "9px", true).unwrap();
    assert_eq!(e.rule_style_get_property(s, &[1, 0], "top"), Some(("1px".into(), false)));
    assert_eq!(e.rule_style_remove_property(s, &[1, 0], "animation-composition").as_deref(), Ok("accumulate"));
    assert_eq!(e.rule_style_remove_property(s, &[1, 0], "top").as_deref(), Ok("1px"));
    assert_eq!(text(&e, s, &[1, 0]), "0% { }");
}

#[test]
fn edits_that_do_not_fit_the_rule_name_the_dom_exception() {
    let (mut e, s) = sheet("@media all { p { color: red } } @keyframes k { from { top: 0 } } p { & b { top: 0 } top: 1px }");
    let gone = {
        let extra = e.add_sheet("p {}", Origin::Author, "", None).unwrap();
        e.remove_sheet(extra);
        extra
    };
    assert_eq!(e.rule_set_selector_text(s, &[0], "q"), Err(CssomError::NotSupported));
    assert_eq!(e.rule_set_selector_text(s, &[9], "q"), Err(CssomError::NotFound));
    assert_eq!(e.rule_set_selector_text(s, &[2, 1], "q"), Err(CssomError::NotSupported));
    assert_eq!(e.rule_style_set_property(s, &[0], "color", "red", false), Err(CssomError::NotSupported));
    assert_eq!(e.rule_style_set_property(gone, &[0], "color", "red", false), Err(CssomError::NotFound));
    assert_eq!(e.keyframe_set_key_text(s, &[0, 0], "to"), Err(CssomError::NotFound));
    assert_eq!(e.keyframe_set_key_text(s, &[1, 9], "to"), Err(CssomError::NotFound));
    assert_eq!(e.keyframe_set_key_text(s, &[1, 0], "often"), Err(CssomError::Syntax));
    assert_eq!(e.keyframes_set_name(s, &[0], "k"), Err(CssomError::NotSupported));
    assert_eq!(e.insert_rule(s, &[1], "nonsense", 0), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(gone, &[], "p {}", 0), Err(CssomError::NotFound));
    assert_eq!(e.delete_rule(gone, &[], 0), Err(CssomError::NotFound));
    assert_eq!(e.insert_rule(s, &[0], "@layer a; @layer b;", 0), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[], "@namespace svg url(x);", 0), Err(CssomError::InvalidState));
    let names = [
        (CssomError::NotFound, "NotFoundError"),
        (CssomError::Syntax, "SyntaxError"),
        (CssomError::IndexSize, "IndexSizeError"),
        (CssomError::HierarchyRequest, "HierarchyRequestError"),
        (CssomError::InvalidState, "InvalidStateError"),
        (CssomError::NotSupported, "NotSupportedError"),
        (CssomError::Limit, "QuotaExceededError"),
    ];
    for (error, name) in names {
        assert_eq!(error.dom_exception_name(), name);
    }
}

#[test]
fn inserted_and_deleted_namespaces_change_what_later_rules_select() {
    const SVG: &str = "http://www.w3.org/2000/svg";
    let (mut e, s) = sheet("");
    assert_eq!(e.insert_rule(s, &[], &format!("@namespace s url({SVG});"), 0), Ok(0));
    assert_eq!(e.insert_rule(s, &[], "@namespace url(urn:d);", 1), Ok(1));
    assert_eq!(e.insert_rule(s, &[], "s|p { top: 0 }", 2), Ok(2));
    assert_eq!(info(&e, s, &[2]).attribute("selectorText"), Some("s|p"));
    assert_eq!(e.insert_rule(s, &[], "t|p { top: 0 }", 3), Err(CssomError::Syntax));
    assert_eq!(e.delete_rule(s, &[], 0), Err(CssomError::InvalidState));
    assert_eq!(e.delete_rule(s, &[], 2), Ok(()));
    assert_eq!(e.delete_rule(s, &[], 0), Ok(()));
    assert_eq!(e.insert_rule(s, &[], "s|p { top: 0 }", 1), Err(CssomError::Syntax));
    assert_eq!(e.insert_rule(s, &[], "p { top: 0 }", 1), Ok(1));
}

#[test]
fn style_attribute_helpers_match_css_style_declaration() {
    use crate::cssom::*;
    assert_eq!(style_attr_serialize(""), "");
    assert_eq!(style_attr_serialize("left: 10px"), "left: 10px;");
    assert_eq!(style_attr_serialize("left: 10px; right: 20px"), "left: 10px; right: 20px;");
    assert_eq!(style_attr_serialize("color: red; margin: 1px; color: bogus"), "color: red; margin: 1px;");
    assert_eq!(style_attr_get_property("padding: 10px !important; padding-left: 20px;", "padding-left"), "10px");
    assert!(style_attr_property_priority("padding: 10px !important", "padding"));
    assert_eq!(style_attr_property_names("margin: 1px; --x: 2"), ["margin-top", "margin-right", "margin-bottom", "margin-left", "--x"]);
    assert_eq!(style_attr_get_property("margin: 1px 2px", "margin"), "1px 2px");
    assert_eq!(style_attr_get_property("margin: 1px", "bogus"), "");
    assert_eq!(style_attr_set_property("width: 10px", "height", "20px", false).as_deref(), Some("width: 10px; height: 20px;"));
    assert_eq!(style_attr_set_property("width: 10px", "width", "10px", false).as_deref(), Some("width: 10px;"));
    assert_eq!(style_attr_set_property("width: 10px", "width", "bogus", false), None);
    assert_eq!(style_attr_set_property("width: 10px", "bogus", "1px", false), None);
    assert_eq!(style_attr_set_property("width: 10px", "width", "20px !important", false), None);
    assert_eq!(style_attr_set_property("width: 10px", "width", "  ", false), None);
    assert_eq!(style_attr_set_property("width: 10px", "width", "", false).as_deref(), Some(""));
    assert_eq!(style_attr_set_property("", "color", "red", true).as_deref(), Some("color: red !important;"));
    assert_eq!(style_attr_set_property("", "--x", " a  b ", false).as_deref(), Some("--x: a  b;"));
    assert_eq!(style_attr_remove_property("margin: 1px; color: red", "margin"), Some(("color: red;".into(), "1px".into())));
    assert_eq!(style_attr_remove_property("color: red", "bogus"), None);
    assert!(declaration_is_valid("color", "red"));
    assert!(!declaration_is_valid("color", "bogus"));
    assert!(!declaration_is_valid("bogus", "red"));
    assert!(css_supports_declaration("color", "red"));
    assert!(css_supports_declaration("--foo", "blah"));
    assert!(!css_supports_declaration("color", "red !important"));
    assert!(!css_supports_declaration(" color", "red"));
    assert!(!css_supports_declaration("unicode-range", "U+0-7F"));
    assert!(!css_supports_declaration("width", "blah"));
}

#[test]
fn colours_parse_to_srgb_for_canvas() {
    use crate::cssom::parse_color;
    let close = |text: &str, want: [f64; 4]| {
        let got = parse_color(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{text}: {got:?} vs {want:?}");
    };
    close("red", [1.0, 0.0, 0.0, 1.0]);
    close("#0000ff80", [0.0, 0.0, 1.0, 128.0 / 255.0]);
    close("rgb(0 128 0 / 50%)", [0.0, 128.0 / 255.0, 0.0, 0.5]);
    close("transparent", [0.0, 0.0, 0.0, 0.0]);
    close("currentcolor", [0.0, 0.0, 0.0, 1.0]);
    close("light-dark(white, black)", [1.0, 1.0, 1.0, 1.0]);
    close("color(display-p3 1 0 0)", [1.0, 0.0, 0.0, 1.0]);
    close("hsl(120deg 100% 25%)", [0.0, 0.5, 0.0, 1.0]);
    close("color-mix(in srgb, red, blue)", [0.5, 0.0, 0.5, 1.0]);
    assert_eq!(parse_color("Canvas"), Some([1.0, 1.0, 1.0, 1.0]));
    assert_eq!(parse_color("bogus"), None);
    assert_eq!(parse_color("red blue"), None);
    assert_eq!(parse_color(""), None);
}

#[test]
fn namespaces_follow_set_sheet_text() {
    let (mut e, s) = sheet("a {}");
    assert!(e.set_sheet_text(s, "@namespace svg url(http://www.w3.org/2000/svg); a {}"));
    assert_eq!(e.insert_rule(s, &[], "svg|a { color: red }", 2), Ok(2));
    assert_eq!(text(&e, s, &[2]), "svg|a { color: red; }");
}

#[test]
fn rules_inserted_after_an_atom_sweep_still_match() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[])]);
    let s = p.sheet("@namespace svg url(http://www.w3.org/2000/svg); @scope (.zz) {}");
    p.value(ids[2], "color");
    for round in 0..(crate::limits::ATOM_SWEEP_FLOOR * 3) {
        p.set_attr(ids[2], "class", Some(&format!("churn{round}")));
        if round % 512 == 0 {
            p.engine.restyle(&p.dom);
        }
    }
    p.set_attr(ids[2], "class", None);
    p.engine.restyle(&p.dom);
    let svg = p.element_ns(super::SVG, "rect");
    p.append(ids[1], svg);
    p.set_attr(ids[1], "class", Some("zz"));
    p.engine.insert_rule(s, &[], "svg|rect { z-index: 5 }", 2).unwrap();
    p.engine.insert_rule(s, &[1], "p { z-index: 7 }", 0).unwrap();
    assert_eq!(p.value(svg, "z-index"), "5");
    assert_eq!(p.value(ids[2], "z-index"), "7");
}

#[test]
fn selector_text_keeps_the_nested_rule_list_as_it_is() {
    let (mut e, s) = sheet(".a {}");
    e.insert_rule(s, &[0], "width: 1px", 0).unwrap();
    e.rule_set_selector_text(s, &[0], ".b").unwrap();
    assert_eq!(e.rule_count(s, &[0]), Some(1));
    assert_eq!(info(&e, s, &[0, 0]).interface, "CSSNestedDeclarations");
    assert_eq!(text(&e, s, &[0]), ".b {\n  width: 1px;\n}");
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("class", "b")]), ("span", Some(1), &[("class", "c")])]);
    let s = p.sheet(".a { @scope (.c) { :scope { z-index: 2 } } @media all { & .c { margin-left: 3px } } }");
    let before = text(&p.engine, s, &[0]);
    p.engine.rule_set_selector_text(s, &[0], ".b").unwrap();
    assert_eq!(text(&p.engine, s, &[0]).strip_prefix(".b"), before.strip_prefix(".a"));
    assert_eq!(p.value(ids[2], "z-index"), "2");
    assert_eq!(p.value(ids[2], "margin-left"), "3px");
}

#[test]
fn insert_and_delete_give_their_bytes_back() {
    let (mut e, s) = sheet(".a {} @keyframes k {} @import 'x.css';");
    let start = e.sheet_bytes(s);
    e.insert_rule(s, &[], "p { color: red; margin: 1px }", 2).unwrap();
    e.insert_rule(s, &[0], "& .b { z-index: 1 }", 0).unwrap();
    e.insert_rule(s, &[1], "50% { opacity: 0 }", 0).unwrap();
    assert!(e.sheet_bytes(s) > start);
    e.delete_rule(s, &[1], 0).unwrap();
    e.delete_rule(s, &[0], 0).unwrap();
    e.delete_rule(s, &[], 2).unwrap();
    assert_eq!(e.sheet_bytes(s), start);
}

#[test]
fn import_supports_can_test_selectors() {
    let (e, s) = sheet("@import 'a.css' supports(selector(a > b)); @import 'b.css' supports(selector(a !! b));");
    assert_eq!(e.pending_imports(s).iter().map(|r| r.url.as_str()).collect::<Vec<_>>(), ["a.css"]);
}

mod counter_styles {
    use super::*;

    fn text(css: &str) -> Option<String> {
        let (e, s) = sheet(css);
        e.rule_css_text(s, &[0])
    }

    fn written(descriptor: &str, value: &str) -> Option<String> {
        let rule = text(&format!("@counter-style foo {{ {descriptor}: {value}; }}"))?;
        let at = rule.find(&format!("{descriptor}: "))?;
        let tail = rule.get(at + descriptor.len() + 2..)?;
        Some(tail.split(';').next().unwrap_or_default().to_string())
    }

    #[test]
    fn descriptors_follow_the_wpt_syntax_tests() {
        let valid: &[(&str, &str, &str)] = &[
            ("system", "cyclic", "cyclic"),
            ("system", "fixed", "fixed"),
            ("system", "fixed 100", "fixed 100"),
            ("system", "fixed -1", "fixed -1"),
            ("system", "ADDITIVE", "additive"),
            ("system", "extends bar", "extends bar"),
            ("system", "extends foo\\{\\}bar", "extends foo\\{\\}bar"),
            ("negative", "\"X\"", "\"X\""),
            ("negative", "'X' \"X\"", "\"X\" \"X\""),
            ("prefix", "\"initial\"", "\"initial\""),
            ("prefix", "custom-ident", "custom-ident"),
            ("suffix", "url(https://example.com/foo.png)", "url(\"https://example.com/foo.png\")"),
            ("suffix", "linear-gradient(yellow, blue)", "linear-gradient(yellow, blue)"),
            ("range", "auto", "auto"),
            ("range", "infinite infinite", "infinite infinite"),
            ("range", "infinite 0, 5 10, 100 infinite", "infinite 0, 5 10, 100 infinite"),
            ("range", "infinite 10, 5 20, 15 infinite", "infinite 10, 5 20, 15 infinite"),
            ("pad", "0 \"X\"", "0 \"X\""),
            ("pad", "\"X\" 10", "10 \"X\""),
            ("symbols", "ident \"X\" url(\"foo.jpg\")", "ident \"X\" url(\"foo.jpg\")"),
            ("additive-symbols", "\"X\" 1", "1 \"X\""),
            ("additive-symbols", "5 \"V\", 1 \"I\"", "5 \"V\", 1 \"I\""),
            ("speak-as", "spell-out", "spell-out"),
            ("speak-as", "spellout", "spellout"),
            ("fallback", "foo\\{\\}bar", "foo\\{\\}bar"),
        ];
        for (descriptor, value, expected) in valid {
            assert_eq!(written(descriptor, value).as_deref(), Some(*expected), "{descriptor}: {value}");
        }
        let invalid: &[(&str, &str)] = &[
            ("system", "float"),
            ("system", "cyclic cyclic"),
            ("system", "extends none"),
            ("system", "extends inherit"),
            ("negative", "\"X\" \"X\" \"X\""),
            ("prefix", "initial"),
            ("prefix", "foo bar"),
            ("prefix", "\"X\" !important"),
            ("range", "0 -1"),
            ("pad", "10"),
            ("pad", "-1 \"X\""),
            ("pad", "10 \"X\" \"Y\""),
            ("pad", "10 10 \"X\""),
            ("symbols", "default \"X\""),
            ("symbols", "revert-layer \"X\""),
            ("additive-symbols", "-1 \"X\""),
            ("additive-symbols", "1 \"I\", 5 \"V\""),
            ("additive-symbols", "1 \"X\", 1 \"Y\""),
            ("speak-as", "bullets numbers"),
            ("speak-as", "none"),
            ("fallback", "\"bar\""),
            ("fallback", "none"),
            ("fallback", "unset"),
        ];
        for (descriptor, value) in invalid {
            assert_eq!(written(descriptor, value), None, "{descriptor}: {value}");
        }
    }

    #[test]
    fn reserved_names_drop_the_rule() {
        for name in ["foo", "decimal-leading-zero", "lower-alpha", "ethiopic-numeric"] {
            assert!(text(&format!("@counter-style {name} {{ system: cyclic; symbols: X; }}")).is_some(), "{name}");
        }
        for name in ["none", "initial", "unset", "decimal", "DISC", "square", "circle", "disclosure-open", "disclosure-closed"] {
            assert_eq!(text(&format!("@counter-style {name} {{ system: cyclic; symbols: X; }}")), None, "{name}");
        }
    }
}

#[test]
fn escaped_identifiers_survive_a_serialization_round_trip() {
    let css = r#"@import 'abc' layer(\{\});
      @counter-style abc\{\}oops {}
      @font-feature-values abc\{\}oops {}
      @font-palette-values --abc\{\}oops {}
      @keyframes abc\{\}oops {}
      @layer abc\;oops\!;
      @media \( {}
      @position-try abc\{\}oops {}
      @counter-style abc\{\}oops {}
      @namespace abc\{\}oops "test";
      @page abc\{\}def {}"#;
    let texts = |css: &str| {
        let (e, s) = sheet(css);
        (0..e.rule_count(s, &[]).unwrap_or(0)).filter_map(|i| e.rule_css_text(s, &[i])).collect::<Vec<_>>().join("\n")
    };
    let first = texts(css);
    assert!(first.contains("@media \\( {"), "{first}");
    assert!(first.contains("@page abc\\{\\}def"), "{first}");
    assert_eq!(texts(&first), first);
}

#[test]
fn tree_counting_functions_need_an_element() {
    let (e, s) = sheet("@page { margin: 100px; margin: calc(0px * sibling-index()); }");
    assert_eq!(e.rule_style_get_property(s, &[0], "margin").map(|v| v.0).as_deref(), Some("100px"));
    let (e, s) = sheet("@font-face { font-weight: 300; font-weight: calc(max(0 * sibling-count(), 400)); }");
    assert_eq!(e.rule_style_get_property(s, &[0], "font-weight").map(|v| v.0).as_deref(), Some("300"));
    let (e, s) = sheet(
        "@counter-style --foo { system: fixed 1; system: fixed calc(max(sibling-index(), 2)); pad: 1 --pass; pad: 1 linear-gradient(red calc(20px * sibling-index()), pink); }",
    );
    let text = e.rule_css_text(s, &[0]).unwrap_or_default();
    assert!(text.contains("system: fixed 1;") && text.contains("pad: 1 --pass;"), "{text}");
    let unknown = crate::stylesheets::media::MediaList::parse_text("(width > calc(0px * SIBLING-index()))");
    assert!(matches!(unknown.0.first().and_then(|q| q.condition.as_ref()), Some(crate::stylesheets::media::Condition::Unknown(_))), "{unknown:?}");
    let (e, s) = sheet("@container (width = calc(100px * sibling-index())) { p { color: red } }");
    assert!(e.rule_css_text(s, &[0]).is_some_and(|t| t.contains("sibling-index()")));
}

#[test]
fn a_summary_is_the_information_without_the_text() {
    let (e, s) = sheet("@media print { a { b: c } } @keyframes k { from { top: 1px } }");
    for path in [&[0][..], &[1], &[1, 0]] {
        let whole = info(&e, s, path);
        assert!(!whole.css_text.is_empty());
        assert_eq!(e.rule_summary(s, path), Some(CssRuleInfo { css_text: String::new(), ..whole }));
    }
    assert_eq!(e.rule_summary(s, &[2]), None);
}

#[test]
fn page_selectors_are_checked_and_set() {
    let (mut e, s) = sheet("@page a, { size: a4 } @page a b { size: a4 } @page A:First , :LEFT { size: a4 }");
    assert_eq!(e.rule_count(s, &[]), Some(1));
    assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some("A:first, :left"));
    e.rule_set_selector_text(s, &[0], "b :left").unwrap();
    assert_eq!(info(&e, s, &[0]).attribute("selectorText"), Some("A:first, :left"));
    e.rule_set_selector_text(s, &[0], " b:blank ").unwrap();
    assert_eq!(text(&e, s, &[0]), "@page b:blank { size: a4; }");
    e.rule_set_selector_text(s, &[0], "").unwrap();
    assert_eq!(text(&e, s, &[0]), "@page { size: a4; }");
}

#[test]
fn the_media_of_a_rule_can_be_set() {
    let mut p = super::Page::new();
    let s = p.sheet("@import 'a.css' print; @media print { p { width: 1px } } p { height: 1px }");
    let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[])]);
    assert_eq!(p.value(ids[1], "width"), "auto");
    p.engine.rule_set_media_text(s, &[1], "screen , (width > 1px").unwrap();
    assert_eq!(p.value(ids[1], "width"), "1px");
    assert_eq!(info(&p.engine, s, &[1]).attribute("conditionText"), Some("screen, (width > 1px)"));
    p.engine.rule_set_media_text(s, &[1], "&").unwrap();
    assert_eq!((p.value(ids[1], "width").as_str(), info(&p.engine, s, &[1]).attribute("conditionText")), ("auto", Some("not all")));
    p.engine.rule_set_media_text(s, &[1], "").unwrap();
    assert_eq!((p.value(ids[1], "width").as_str(), info(&p.engine, s, &[1]).attribute("conditionText")), ("1px", Some("")));
    p.engine.rule_set_media_text(s, &[0], "tv").unwrap();
    assert_eq!(text(&p.engine, s, &[0]), "@import url(\"a.css\") tv;");
    assert_eq!(p.engine.rule_set_media_text(s, &[2], "tv"), Err(CssomError::NotSupported));
    assert_eq!(p.engine.rule_set_media_text(s, &[9], "tv"), Err(CssomError::NotFound));
    assert_eq!(crate::media_queries(" PRINT, (width:1px), &, not  all"), ["print", "(width: 1px)", "not all", "not all"]);
    assert_eq!(crate::media_queries(" "), [""; 0]);
}

#[test]
fn page_descriptors_are_checked_and_margins_have_longhands() {
    let (mut e, s) = sheet("@page { size: Landscape A4; page-orientation: upright; margin: 1em 24px 2in 3mm; size: a9; margin: var(--x) }");
    let get = |e: &Engine, name: &str| e.rule_style_get_property(s, &[0], name).map(|v| v.0).unwrap_or_default();
    assert_eq!(get(&e, "size"), "a4 landscape");
    assert_eq!(get(&e, "margin"), "var(--x)");
    e.rule_style_set_property(s, &[0], "margin", "1em 24px 2in 3mm", false).unwrap();
    assert_eq!((get(&e, "margin-left"), get(&e, "margin")), ("3mm".into(), "1em 24px 2in 3mm".into()));
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("size: a4 landscape; page-orientation: upright; margin: 1em 24px 2in 3mm;"));
    for (name, value) in [("size", "notarealsize"), ("size", "50%"), ("size", "a4 10px"), ("page-orientation", "left"), ("margin", "red"), ("size", " ")] {
        let before = e.rule_style_css_text(s, &[0]);
        e.rule_style_set_property(s, &[0], name, value, false).unwrap();
        assert_eq!(e.rule_style_css_text(s, &[0]), before, "{name}: {value}");
    }
    for (value, wanted) in [("10px 10px", "10px"), ("portrait", "portrait"), ("legal portrait", "legal"), ("auto", "auto"), ("216mm 3in", "216mm 3in")] {
        e.rule_style_set_property(s, &[0], "size", value, false).unwrap();
        assert_eq!(get(&e, "size"), wanted);
    }
    e.rule_style_set_property(s, &[0], "margin", "", false).unwrap();
    assert_eq!(e.rule_style_css_text(s, &[0]).as_deref(), Some("size: 216mm 3in; page-orientation: upright;"));
}

#[test]
fn feature_values_tell_their_blocks_with_unescaped_names() {
    let (e, s) = sheet("@font-feature-values F { @styleset { Yo: 7; di: 10 9; a\\:1: 3 } @character-variant { b: 1 2 } }");
    let info = info(&e, s, &[0]);
    let of = |name: &str| info.attributes.iter().filter(|(n, _)| *n == name).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    assert_eq!(of("styleset"), ["7: Yo", "10 9: di", "3: a:1"]);
    assert_eq!(of("characterVariant"), ["1 2: b"]);
}

#[test]
fn property_names_hold_shorthands_and_aliases_once() {
    let names = crate::property_names();
    for name in ["color", "margin", "-webkit-box-shadow", "word-wrap"] {
        assert_eq!(names.iter().filter(|n| **n == name).count(), 1, "{name}");
    }
    assert!(names.iter().all(|n| crate::properties::PropertyId::parse(n).is_some()) && names.is_sorted());
}

#[test]
fn a_style_names_the_custom_properties_it_has_values_for() {
    let mut p = Page::new();
    p.engine.register_property("--own", "<length>", false, Some("1px")).unwrap();
    p.engine.register_property("--none", "*", true, None).unwrap();
    let ids = p.tree(&[("div", None, &[]), ("div", Some(0), &[])]);
    p.sheet("div { --all: 1 } div div { --in: 2; --all: initial }");
    p.engine.restyle(&p.dom);
    let names = |p: &Page, n| p.engine.style(n).unwrap().custom_names();
    assert_eq!(names(&p, ids[0]), ["--all", "--own"]);
    assert_eq!(names(&p, ids[1]), ["--in", "--own"]);
}

#[test]
fn shorthands_are_not_written_across_the_other_mapping_of_their_group() {
    let text = |css: &str| crate::cssom::style_attr_serialize(css);
    assert_eq!(
        text("margin: 10px; margin-inline: 10px; margin-block: 10px; margin-inline-end: 10px; margin-bottom: 10px;"),
        "margin-top: 10px; margin-right: 10px; margin-left: 10px; margin-inline-start: 10px; margin-block: 10px; margin-inline-end: 10px; margin-bottom: 10px;"
    );
    assert_eq!(text("margin: 1px; margin-inline: 2px"), "margin: 1px; margin-inline: 2px;");
    assert_eq!(text("margin-top: 1px; padding-block: 2px; margin-right: 1px; margin-bottom: 1px; margin-left: 1px"), "margin: 1px; padding-block: 2px;");
}

#[test]
fn an_import_with_a_bad_layer_is_kept_for_no_medium() {
    for (rest, wanted) in
        [("layer() screen", "not all"), ("layer() screen, print", "not all, print"), ("layer(a b) supports((display: grid)) screen", "not all")]
    {
        let (e, s) = sheet(&format!("@import \"a.css\" {rest};"));
        let info = info(&e, s, &[0]);
        assert_eq!(info.css_text, format!("@import url(\"a.css\") {wanted};"));
    }
}

#[test]
fn function_rules_are_written_like_chrome_writes_them() {
    let written = |css: &str| {
        let (e, s) = sheet(css);
        (e.rule_count(s, &[]) == Some(1)).then(|| text(&e, s, &[0]))
    };
    for (css, expected) in [
        ("@function --f(--x: {1px, 2px}) {}", "@function --f(--x: {1px, 2px}) { }"),
        ("@function --f(--x:) {}", "@function --f(--x: ) { }"),
        ("@function --f(--x, --x) {}", "@function --f(--x, --x) { }"),
        ("@function --f(--x <length>  : 1PX  ) {}", "@function --f(--x <length>: 1PX) { }"),
        ("@function --f(--x type( <length>|auto )) {}", "@function --f(--x type(<length> | auto)) { }"),
        ("@function --f() { result:; }", "@function --f() { result: ; }"),
        ("@function --f() { RESULT: 1px }", "@function --f() { result: 1px; }"),
        ("@function --f() RETURNS <length> { }", "@function --f() returns <length> { }"),
        ("@function --f() { --x: 1; margin: 0; --x: 2; result: 1 !important }", "@function --f() { --x: 2; }"),
    ] {
        assert_eq!(written(css).as_deref(), Some(expected), "{css}");
    }
    for css in [
        "@function --f(--x <length>: initial) {}",
        "@function --f(--x <length> +) {}",
        "@function --f(--) {}",
        "@function --f(--x \"a\") { }",
        "@function --f (--x) { }",
        "@function f() { }",
        "@function --f() returns { }",
        "p { @function --f() { } }",
    ] {
        assert!(written(css).is_none_or(|text| text.starts_with("p ") && !text.contains("function")), "{css}");
    }
}

#[test]
fn the_parts_of_a_function_rule_can_be_read_and_changed() {
    let (mut e, s) = sheet("@function --f(--x <length>: 1px, --y) returns <color> { --z: 1; result: red; @media print { result: blue } .a { } }");
    let rule = info(&e, s, &[0]);
    assert_eq!(rule.interface, "CSSFunctionRule");
    let attributes: Vec<(&str, &str)> = rule.attributes.iter().map(|(name, value)| (*name, value.as_str())).collect();
    let expected = [
        ("name", "--f"),
        ("returnType", "<color>"),
        ("parameterName", "--x"),
        ("parameterType", "<length>"),
        ("parameterDefault", "1px"),
        ("parameterName", "--y"),
        ("parameterType", "*"),
    ];
    assert_eq!(attributes, expected);
    assert_eq!(e.rule_count(s, &[0]), Some(2));
    assert_eq!(info(&e, s, &[0, 0]).interface, "CSSFunctionDeclarations");
    assert_eq!(info(&e, s, &[0, 1]).interface, "CSSMediaRule");
    assert_eq!(e.rule_style_property_names(s, &[0, 0]), Some(vec!["--z".to_owned(), "result".to_owned()]));
    assert_eq!(e.rule_style_get_property(s, &[0, 0], "result"), Some(("red".to_owned(), false)));
    assert_eq!(e.rule_style_set_property(s, &[0, 0], "result", "green", false), Ok(()));
    assert_eq!(e.rule_style_set_property(s, &[0, 0], "margin", "0", false), Ok(()));
    assert_eq!(e.rule_style_remove_property(s, &[0, 0], "--z"), Ok("1".to_owned()));
    assert_eq!(text(&e, s, &[0, 0]), "result: green;");
    assert_eq!(e.rule_style_set_css_text(s, &[0, 0], "--q: 2; color: red; result: 3"), Ok(()));
    assert_eq!(text(&e, s, &[0, 0]), "--q: 2; result: 3;");
    assert_eq!(e.insert_rule(s, &[0], "@supports (margin: 0) { result: 1 }", 2), Ok(2));
    assert_eq!(e.insert_rule(s, &[0], "result: 9", 3), Ok(3));
    assert!(e.insert_rule(s, &[0], ".a { color: red }", 0).is_err());
    assert!(e.insert_rule(s, &[0], "@layer a { }", 0).is_err());
    assert_eq!(e.delete_rule(s, &[0], 0), Ok(()));
    assert_eq!(info(&e, s, &[0, 0]).interface, "CSSMediaRule");
}
