use super::{Page, page_of, specified};

fn registered(syntax: &str, value: &str) -> String {
    let (mut p, ids) = page_of("", &[("html", None, &[]), ("div", Some(0), &[])]);
    p.engine.register_property("--v", syntax, false, Some(initial(syntax))).unwrap();
    p.sheet(&format!("div {{ --v: {value} }}"));
    p.value(ids[1], "--v")
}

fn initial(syntax: &str) -> &'static str {
    match syntax {
        "<number>" => "123",
        "<angle>" => "123deg",
        _ => "123px",
    }
}

fn number(value: &str) -> String {
    registered("<number>", value)
}

#[test]
fn round_strategies() {
    let cases = [
        ("round(5.5, 2)", "6"),
        ("round(nearest, 5, 2)", "6"),
        ("round(nearest, -5, 2)", "-4"),
        ("round(up, 5, 2)", "6"),
        ("round(up, -5, 2)", "-4"),
        ("round(down, 5, 2)", "4"),
        ("round(down, -5, 2)", "-6"),
        ("round(to-zero, 5, 2)", "4"),
        ("round(to-zero, -5, 2)", "-4"),
        ("round(down, 5, -2)", "4"),
        ("round(to-zero, -5.5)", "-5"),
    ];
    for (value, expected) in cases {
        assert_eq!(number(value), expected, "{value}");
    }
}

#[test]
fn rounding_to_an_infinite_step_keeps_the_sign_of_zero() {
    let sign_of_zero = |rounded: &str| number(&format!("clamp(-9, 1 / {rounded}, 9)"));
    let cases = [
        ("round(1, infinity)", "9"),
        ("round(-1, infinity)", "-9"),
        ("round(to-zero, 1, infinity)", "9"),
        ("round(to-zero, -1, infinity)", "-9"),
        ("round(up, -1, infinity)", "-9"),
        ("round(up, 0, infinity)", "9"),
        ("round(down, 1, infinity)", "9"),
        ("round(down, 0, infinity)", "9"),
    ];
    for (value, expected) in cases {
        assert_eq!(sign_of_zero(value), expected, "{value}");
    }
    assert_eq!(number("clamp(-9, round(up, 1, infinity), 9)"), "9");
    assert_eq!(number("clamp(-9, round(down, -1, infinity), 9)"), "-9");
    assert_eq!(number("clamp(-9, round(infinity, 2), 9)"), "9");
    assert_eq!(number("clamp(-9, round(-infinity, 2), 9)"), "-9");
}

#[test]
fn a_result_that_is_not_a_number_is_zero() {
    for value in [
        "round(1, 0)",
        "round(infinity, infinity)",
        "mod(1, 0)",
        "mod(infinity, 2)",
        "mod(-1, infinity)",
        "rem(1, 0)",
        "rem(infinity, 2)",
        "min(1, NaN)",
        "max(1, NaN)",
        "clamp(1, NaN, 3)",
        "clamp(NaN, 2, 3)",
        "clamp(1, 2, NaN)",
        "sqrt(-1)",
        "acos(2) / 1deg",
        "sign(NaN)",
    ] {
        assert_eq!(number(&format!("calc(5 + {value})")), "0", "{value}");
    }
}

#[test]
fn remainders() {
    let cases = [
        ("mod(18, 5)", "3"),
        ("mod(-18, 5)", "2"),
        ("mod(18, -5)", "-2"),
        ("mod(3, infinity)", "3"),
        ("rem(18, 5)", "3"),
        ("rem(-18, 5)", "-3"),
        ("rem(18, -5)", "3"),
        ("rem(-3, infinity)", "-3"),
        ("clamp(-9, 1 / mod(4, -2), 9)", "-9"),
        ("clamp(-9, 1 / rem(-4, 2), 9)", "-9"),
    ];
    for (value, expected) in cases {
        assert_eq!(number(value), expected, "{value}");
    }
}

#[test]
fn trigonometry_powers_and_logarithms() {
    let numbers = [
        ("sin(90deg)", "1"),
        ("sin(0.5turn / 2)", "1"),
        ("cos(60deg)", "0.5"),
        ("cos(0)", "1"),
        ("tan(45deg)", "1"),
        ("pow(2, 10)", "1024"),
        ("sqrt(81)", "9"),
        ("hypot(3, 4)", "5"),
        ("log(e)", "1"),
        ("log(8, 2)", "3"),
        ("exp(0)", "1"),
        ("abs(-3)", "3"),
        ("sign(-7)", "-1"),
        ("calc(pi - pi)", "0"),
    ];
    for (value, expected) in numbers {
        assert_eq!(number(value), expected, "{value}");
    }
    for (value, expected) in
        [("asin(1)", "90deg"), ("acos(0.5)", "60deg"), ("atan(1)", "45deg"), ("atan2(-1px, 1px)", "-45deg"), ("0.25turn", "90deg"), ("100grad", "90deg")]
    {
        assert_eq!(registered("<angle>", value), expected, "{value}");
    }
    for (value, expected) in [("hypot(3px, 4px)", "5px"), ("abs(-1in)", "96px"), ("calc(-1 * min(1px, 2px))", "-1px")] {
        assert_eq!(registered("<length>", value), expected, "{value}");
    }
}

#[test]
fn functions_that_need_an_element_stay_in_the_specified_value() {
    let unresolved = "sign(1em - 10px)";
    for function in ["sin", "cos", "tan", "sqrt", "log", "exp"] {
        let value = format!("{function}({unresolved})");
        assert_eq!(specified("opacity", &value), format!("calc({value})"));
        assert_eq!(specified("opacity", &format!("max(2, {value})")), format!("max(2, {value})"));
    }
    for function in ["asin", "acos", "atan"] {
        let value = format!("{function}({unresolved})");
        assert_eq!(specified("rotate", &value), format!("calc({value})"));
    }
    for value in ["pow(sign(1em - 10px), 2)", "log(sign(1em - 10px), 2)"] {
        assert_eq!(specified("opacity", value), format!("calc({value})"));
    }
    for value in ["abs(sign(1em - 10px))", "hypot(sign(1em - 10px), 2)"] {
        assert_eq!(specified("opacity", value), value);
    }
    for (value, expected) in [
        ("clamp(none, 2px, 3em)", "min(2px, 3em)"),
        ("clamp(1px, 2px, clamp(3em, 4px, none))", "clamp(1px, 2px, max(3em, 4px))"),
        ("clamp(none, 2em, none)", "calc(2em)"),
    ] {
        assert_eq!(specified("margin-top", value), expected);
    }
    for value in ["pow(1, infinity)", "pow(-1, -infinity)", "pow(NaN, 0)", "pow(1, NaN)", "log(2, 1)", "log(1, 1)"] {
        assert_eq!(specified("scale", value), "calc(NaN)", "{value}");
    }
    assert_eq!(specified("rotate", "atan2(1em, 2px)"), "calc(atan2(1em, 2px))");
    for value in
        ["round(1em, 2px)", "round(up, 1em, 2px)", "round(down, 1em, 2px)", "round(to-zero, 1em, 2px)", "mod(1em, 2px)", "rem(1em, 2px)", "hypot(1em, 2px)"]
    {
        assert_eq!(specified("width", value), value);
    }
    assert_eq!(specified("width", "round(nearest, 1em, 2px)"), "round(1em, 2px)");
}

#[test]
fn units_of_the_root_and_the_viewport() {
    let (mut p, ids) = page_of("html { font-size: 20px } div { font-size: 10px }", &[("html", None, &[]), ("div", Some(0), &[])]);
    for (value, expected) in [
        ("1rex", "10px"),
        ("1rcap", "14px"),
        ("1ric", "20px"),
        ("1rch", "10px"),
        ("1vmax", "8px"),
        ("1svmax", "8px"),
        ("1lvmin", "6px"),
        ("1cqmax", "8px"),
        ("1cqmin", "6px"),
    ] {
        p.engine.set_inline_style(ids[1], Some(&format!("margin-left: {value}"))).unwrap();
        assert_eq!(p.value(ids[1], "margin-left"), expected, "{value}");
    }
}

#[test]
fn root_units_follow_the_host_font_metrics() {
    let mut p = Page::new();
    p.dom.font_metrics = true;
    p.sheet("html { font-size: 20px } div { font-size: 10px }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
    for (value, expected) in [("1rex", "8px"), ("1ex", "4px"), ("1rcap", "14px"), ("1ric", "20px"), ("1rch", "12px")] {
        p.engine.set_inline_style(ids[1], Some(&format!("margin-left: {value}"))).unwrap();
        assert_eq!(p.value(ids[1], "margin-left"), expected, "{value}");
    }
}

#[test]
fn units_of_characters_are_as_long_as_these_take_of_the_line() {
    let mut p = Page::new();
    p.dom.font_metrics = true;
    p.sheet("html { font-size: 20px } div { font-size: 10px; margin-left: 1ch; margin-right: 1ic; line-height: 2ch }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[])]);
    for (style, ch, ic, line) in [
        ("writing-mode: vertical-rl", "6px", "20px", "12px"),
        ("writing-mode: vertical-lr; text-orientation: upright", "15px", "20px", "30px"),
        ("writing-mode: vertical-rl; text-orientation: sideways", "6px", "10px", "12px"),
        ("writing-mode: sideways-rl; text-orientation: upright", "6px", "10px", "12px"),
        ("text-orientation: upright", "6px", "10px", "12px"),
    ] {
        for (own, of_root) in [(style, ""), ("", style)] {
            p.engine.set_inline_style(ids[0], Some(of_root)).unwrap();
            p.engine.set_inline_style(ids[1], Some(own)).unwrap();
            p.engine.restyle(&p.dom);
            let found = ["margin-left", "margin-right", "line-height"].map(|name| p.value(ids[1], name));
            assert_eq!(found, [ch, ic, line], "{own} {of_root}");
        }
    }
    p.dom.font_metrics = false;
    p.engine.set_inline_style(ids[1], Some("writing-mode: vertical-rl; text-orientation: upright")).unwrap();
    p.engine.font_metrics_changed();
    p.engine.restyle(&p.dom);
    assert_eq!(p.value(ids[1], "margin-left"), "10px");
}

#[test]
fn calc_size_bases() {
    for (value, expected) in [
        ("calc-size(fit-content(1em), size + 1px)", "calc-size(fit-content(1em), 1px + size)"),
        ("calc-size(auto, size * 2)", "calc-size(auto, 2 * size)"),
        ("calc-size(any, 10px)", "calc-size(any, 10px)"),
    ] {
        assert_eq!(specified("width", value), expected, "{value}");
    }
    let (mut p, ids) = page_of("div { font-size: 10px; width: calc-size(fit-content(2em), size + 1em) }", &[("div", None, &[])]);
    assert_eq!(p.value(ids[0], "width"), "calc-size(fit-content(20px), 10px + size)");
}

#[test]
fn expressions_without_a_unit_to_resolve_keep_their_structure() {
    for (value, expected) in [
        ("calc(1em * 2 + 3px - 1px)", "calc(2em + 2px)"),
        ("calc(-1 * max(1em, 3px))", "calc(-1 * max(1em, 3px))"),
        ("calc(5px - max(1em, 3px))", "calc(5px - max(1em, 3px))"),
        ("calc(max(1em, 3px) / 2)", "calc(0.5 * max(1em, 3px))"),
        ("calc(2 * (1em + min(1vw, 3px)))", "calc(2 * (1em + min(1vw, 3px)))"),
        ("calc(10px / sign(1em - 1px))", "calc(10px / sign(1em - 1px))"),
        ("calc(1px * (1em / 1px))", "calc(1em)"),
        ("calc(--not-a-number)", ""),
        ("calc(1px + 1)", ""),
        ("calc(1px * 1px)", ""),
        ("calc(1 / 1px)", ""),
        ("calc(1px + 1deg)", ""),
        ("calc(1px+1px)", ""),
    ] {
        assert_eq!(specified("text-indent", value), expected, "{value}");
    }
}

#[test]
fn percentages_and_lengths_share_a_type_only_where_percentages_are_lengths() {
    for (property, value, valid) in [
        ("width", "calc(1px + 10%)", true),
        ("width", "calc(10% * 2 + 1em)", true),
        ("width", "max(10%, 1px)", true),
        ("width", "calc(1px * sign(10% - 1px))", true),
        ("border-top-width", "calc(1px + 10%)", false),
        ("letter-spacing", "calc(1deg + 10%)", false),
        ("opacity", "calc(10% + 0.1)", false),
        ("opacity", "calc(10% / 10%)", true),
        ("transition-duration", "calc(1s + 10%)", false),
        ("transition-duration", "calc(1s + 100ms)", true),
        ("rotate", "calc(1turn + 1rad)", true),
        ("rotate", "calc(1turn + 1px)", false),
        ("line-height", "calc(1 + 0.5)", true),
        ("line-height", "calc(1 + 1px)", false),
        ("width", "calc(1khz + 1hz)", false),
    ] {
        assert_eq!(!specified(property, value).is_empty(), valid, "{property}: {value}");
    }
}

#[test]
fn tree_counts_and_random_values_resolve_wherever_they_are_nested() {
    let (mut p, ids) = page_of("", &[("html", None, &[]), ("i", Some(0), &[]), ("b", Some(0), &[]), ("u", Some(0), &[])]);
    for (value, expected) in [
        ("calc(1px * sibling-index())", "2px"),
        ("calc(12px / sibling-count())", "4px"),
        ("calc(-1px * sibling-index())", "-2px"),
        ("max(1px * sibling-index(), 1px * sibling-count())", "3px"),
        ("calc(10px - 1px * (sibling-count() - sibling-index()))", "9px"),
        ("random(fixed 0.5, 1px * sibling-index(), 1px * (sibling-count() + 3))", "4px"),
        ("calc(-1 * random(fixed 0, 5px, 9px))", "-5px"),
        ("calc(1px / random(fixed 0, 2, 9))", "0.5px"),
        ("random(fixed 0.99, 0px, 10px, 4px)", "8px"),
    ] {
        p.engine.set_inline_style(ids[2], Some(&format!("margin-left: {value}"))).unwrap();
        assert_eq!(p.value(ids[2], "margin-left"), expected, "{value}");
    }
    for value in ["calc(1px * random(2, 5))", "calc(-1px * random(element-scoped, -5, -2))", "calc(10px / random(--name, 2, 5))", "max(1px, random(2px, 5px))"]
    {
        p.engine.set_inline_style(ids[2], Some(&format!("margin-left: {value}"))).unwrap();
        let px: f32 = p.value(ids[2], "margin-left").trim_end_matches("px").parse().unwrap();
        assert!((2.0..=5.0).contains(&px), "{value}: {px}");
    }
}

#[test]
fn an_anchor_function_without_an_anchor_uses_its_fallback() {
    let (mut p, ids) = page_of("div { position: absolute; font-size: 10px }", &[("div", None, &[])]);
    for (value, expected) in [
        ("anchor(--a top, 5px)", "5px"),
        ("calc(2 * anchor(--a top, 5px))", "10px"),
        ("calc(1px - anchor(--a top, 1em))", "-9px"),
        ("max(anchor(--a top, 3px), anchor(--a bottom, 4px))", "4px"),
        ("anchor(--a top, anchor(--b top, 7px))", "7px"),
        ("calc(1px + anchor(--a top))", "auto"),
        ("anchor(--a top)", "auto"),
    ] {
        p.engine.set_inline_style(ids[0], Some(&format!("top: {value}"))).unwrap();
        assert_eq!(p.value(ids[0], "top"), expected, "{value}");
    }
}

#[test]
fn easing_through_a_flat_start_still_finds_its_input() {
    use crate::values::animation::ComputedEasing;
    let ease = |x1, y1, x2, y2| ComputedEasing::CubicBezier(x1, y1, x2, y2);
    for (curve, input, expected) in [(ease(0.0, 0.0, 0.0, 0.0), 0.001, 0.001), (ease(1.0, 0.0, 0.0, 1.0), 0.5, 0.5), (ease(1.0, 1.0, 0.0, 0.0), 0.5, 0.5)] {
        let got = curve.apply(input, false);
        assert!((got - expected).abs() < 1e-3, "{curve:?} at {input}: {got}");
    }
}

#[test]
fn relative_font_keywords_follow_the_parent() {
    let (mut p, ids) = page_of("", &[("div", None, &[]), ("p", Some(0), &[])]);
    for (parent, child, expected) in [
        ("50", "bolder", "400"),
        ("349", "bolder", "400"),
        ("350", "bolder", "700"),
        ("549", "bolder", "700"),
        ("550", "bolder", "900"),
        ("900", "bolder", "900"),
        ("950", "bolder", "950"),
        ("50", "lighter", "50"),
        ("100", "lighter", "100"),
        ("549", "lighter", "100"),
        ("550", "lighter", "400"),
        ("749", "lighter", "400"),
        ("750", "lighter", "700"),
        ("1000", "lighter", "700"),
        ("300", "normal", "400"),
        ("300", "bold", "700"),
    ] {
        p.engine.set_inline_style(ids[0], Some(&format!("font-weight: {parent}"))).unwrap();
        p.engine.set_inline_style(ids[1], Some(&format!("font-weight: {child}"))).unwrap();
        assert_eq!(p.value(ids[1], "font-weight"), expected, "{child} inside {parent}");
    }
    p.engine.set_inline_style(ids[0], Some("font-size: 24px")).unwrap();
    p.engine.set_inline_style(ids[1], Some("font-size: smaller")).unwrap();
    assert_eq!(p.value(ids[1], "font-size"), "20px");
    p.engine.set_inline_style(ids[1], Some("font-size: larger")).unwrap();
    assert_eq!(p.value(ids[1], "font-size"), "28.8px");
}
