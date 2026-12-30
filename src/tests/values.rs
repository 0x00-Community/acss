use super::{Spec, page_of, specified};

fn computed(property: &str, value: &str) -> String {
    let (mut p, ids) = page_of(&format!("div {{ {property}: {value} }}"), &[("div", None, &[])]);
    p.value(ids[0], property)
}

fn check(property: &str, valid: &[(&str, &str)], invalid: &[&str]) {
    for (value, expected) in valid {
        assert_eq!(specified(property, value), *expected, "{property}: {value}");
        assert_eq!(computed(property, value), *expected, "{property}: {value}");
    }
    for value in invalid {
        assert_eq!(specified(property, value), "", "{property}: {value}");
    }
}

#[test]
fn touch_action() {
    check(
        "touch-action",
        &[
            ("auto", "auto"),
            ("NONE", "none"),
            ("manipulation", "manipulation"),
            ("pan-x", "pan-x"),
            ("pan-left", "pan-left"),
            ("pan-y pan-x", "pan-x pan-y"),
            ("pan-down pan-right", "pan-right pan-down"),
            ("pinch-zoom", "pinch-zoom"),
            ("pinch-zoom pan-up pan-x", "pan-x pan-up pinch-zoom"),
        ],
        &["pan-x pan-left", "pan-y pan-down", "pan-x none", "none pan-x", "manipulation pan-y", "pinch-zoom pinch-zoom", "pan-x 1", "pan-z"],
    );
}

#[test]
fn text_combine_upright_digits() {
    assert_eq!(specified("text-combine-upright", "digits"), "digits");
    assert_eq!(computed("text-combine-upright", "digits"), "digits 2");
    check("text-combine-upright", &[("none", "none"), ("all", "all"), ("digits 3", "digits 3")], &["digits 1", "digits 5", "digits 2 3", "all 2"]);
}

#[test]
fn registered_values_of_every_type() {
    let cases = [
        ("<number>", "0", "1.50", "1.5"),
        ("<number>+", "0", "1  2   3", "1 2 3"),
        ("<number>#", "0", "1,2 ,3", "1, 2, 3"),
        ("<integer>", "0", "calc(7 / 2)", "4"),
        ("<percentage>", "0%", "50%", "50%"),
        ("<percentage>", "0%", "calc(10% * 3)", "30%"),
        ("<length-percentage>", "0px", "calc(1em + 10%)", "calc(10% + 16px)"),
        ("<angle>", "0deg", "calc(1turn / 4)", "90deg"),
        ("<time>", "0s", "250ms", "0.25s"),
        ("<time>+", "0s", "1s 20ms", "1s 0.02s"),
        ("<resolution>", "1dppx", "96dpi", "1dppx"),
        ("<resolution>", "1dppx", "calc(1x * 3)", "3dppx"),
        ("<color>", "red", "RGB(0 128 0)", "rgb(0, 128, 0)"),
        ("<custom-ident>", "x", "Some-Name", "Some-Name"),
        ("<custom-ident>#", "x", "a,b", "a, b"),
        ("<string>", "\"\"", "'a\"b'", "\"a\\\"b\""),
        ("big | <length>", "0px", "big", "big"),
        ("big | <length>", "0px", "2em", "32px"),
        ("<transform-list>", "scale(1)", "translateX(1em) scale(2)", "translateX(16px) scale(2)"),
        ("<transform-function>", "scale(1)", "rotate(0.5turn)", "rotate(180deg)"),
    ];
    for (syntax, initial, value, expected) in cases {
        let (mut p, ids) = page_of(&format!("div {{ --v: {value} }}"), &[("div", None, &[])]);
        p.engine.register_property("--v", syntax, false, Some(initial)).unwrap();
        assert_eq!(p.value(ids[0], "--v"), expected, "{syntax}: {value}");
    }
}

#[test]
fn a_value_that_does_not_match_the_registered_type_is_the_initial_value() {
    let cases = [
        ("<number>", "7", "1px"),
        ("<integer>", "7", "1.5"),
        ("<percentage>", "7%", "7px"),
        ("<angle>", "7deg", "7s"),
        ("<angle>", "7deg", "0"),
        ("<time>", "7s", "7deg"),
        ("<resolution>", "7dppx", "-1dppx"),
        ("<url>", "url(\"http://a/\")", "none"),
        ("<image>", "url(\"http://a/\")", "none"),
        ("<custom-ident>", "seven", "default"),
        ("<string>", "\"7\"", "seven"),
        ("seven", "seven", "SEVEN"),
        ("<number>#", "7", "1, 2,"),
    ];
    for (syntax, initial, value) in cases {
        let (mut p, ids) = page_of(&format!("div {{ --v: {value} }}"), &[("div", None, &[])]);
        p.engine.register_property("--v", syntax, false, Some(initial)).unwrap();
        assert_eq!(p.value(ids[0], "--v"), initial, "{syntax}: {value}");
    }
}

#[test]
fn rare_values_serialize_and_compute() {
    for (property, value, written) in [
        ("text-align", "center", "center"),
        ("text-size-adjust", "calc(50% + 10%)", "calc(60%)"),
        ("text-size-adjust", "80%", "80%"),
        ("text-size-adjust", "-1%", ""),
        ("ruby-position", "alternate under", "alternate under"),
        ("ruby-position", "alternate over", "alternate"),
        ("ruby-position", "over under", ""),
        ("math-depth", "auto-add", "auto-add"),
        ("math-depth", "add(2)", "add(2)"),
        ("math-depth", "calc(1 + 1)", "calc(2)"),
        ("font-size", "math", "math"),
        ("line-height", "normal", "normal"),
        ("line-height", "-1", ""),
    ] {
        assert_eq!(specified(property, value), written, "{property}: {value}");
    }
}

#[test]
fn color_scheme_keywords_ignore_case() {
    check(
        "color-scheme",
        &[("DARK", "dark"), ("Light dark", "light dark"), ("ONLY Dark", "dark only"), ("Foo dark", "Foo dark"), ("Foo", "Foo"), ("NORMAL", "normal")],
        &["only", "dark only light", "normal dark", "dark, light"],
    );
    let (mut p, ids) = page_of("div { color-scheme: DARK; color: light-dark(red, blue) }", &[("div", None, &[])]);
    assert_eq!(p.value(ids[0], "color"), "rgb(0, 0, 255)");
}

#[test]
fn the_initial_color_is_the_canvastext_of_the_elements_color_scheme() {
    const WHITE: &str = "rgb(255, 255, 255)";
    const BLACK: &str = "rgb(0, 0, 0)";
    let css = "
        .dark { color-scheme: dark }
        .light { color-scheme: light }
        .initial { color: initial }
        .invalid { color: var(--missing, initial) }
    ";
    let spec: &[Spec] = &[
        ("div", None, &[("class", "dark")]),
        ("p", Some(0), &[]),
        ("p", Some(0), &[("class", "light")]),
        ("p", Some(0), &[("class", "light initial")]),
        ("p", Some(3), &[("class", "dark")]),
        ("p", Some(3), &[("class", "dark initial")]),
        ("p", Some(3), &[("class", "dark invalid")]),
    ];
    let (mut p, ids) = page_of(css, spec);
    for (node, want) in ids.iter().zip([WHITE, WHITE, WHITE, BLACK, BLACK, WHITE, WHITE]) {
        assert_eq!(p.value(*node, "color"), want, "{node:?}");
    }
    p.set_attr(ids[0], "class", None);
    assert_eq!(p.value(ids[0], "color"), BLACK);
    for keyword in ["inherit", "unset", "revert"] {
        p.engine.set_inline_style(ids[0], Some(&format!("color-scheme: dark; color: {keyword}"))).unwrap();
        assert_eq!(p.value(ids[0], "color"), WHITE, "{keyword}");
    }
}

#[test]
fn what_is_skipped_far_off_remembers_its_size() {
    let css = "div { contain-intrinsic-size: 10px 20px; content-visibility: auto }
        .none { contain-intrinsic-size: none } .hidden { content-visibility: hidden }";
    let spec: &[Spec] = &[("div", None, &[]), ("div", Some(0), &[("class", "none")]), ("div", Some(0), &[("class", "hidden")])];
    let (mut p, ids) = page_of(css, spec);
    let mut sizes = |id| ["contain-intrinsic-width", "contain-intrinsic-height"].map(|name| p.value(id, name));
    assert_eq!(sizes(ids[0]), ["auto 10px", "auto 20px"]);
    assert_eq!(sizes(ids[1]), ["auto none", "auto none"]);
    assert_eq!(sizes(ids[2]), ["10px", "20px"]);
}
