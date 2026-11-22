use super::Page;
use crate::{CssRuleInfo, Engine, Origin, SheetId};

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
