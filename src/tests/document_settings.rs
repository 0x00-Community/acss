use super::{Page, Spec, page_of};
use crate::{Device, FontSettings, NodeId, State};

const KEYWORDS: [&str; 8] = ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"];

fn fonts(medium: f32, monospace_medium: f32, minimum_logical: f32) -> Device {
    Device { fonts: FontSettings { medium, monospace_medium, minimum_logical }, ..Device::default() }
}

fn page_on(device: Device, css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let (mut p, ids) = page_of(css, spec);
    p.engine.set_device(device);
    p.engine.restyle(&p.dom);
    (p, ids)
}

#[test]
fn keyword_sizes_follow_the_default_font_sizes() {
    let rows: [(f32, [&str; 8]); 14] = [
        (0.0, ["1", "1", "1", "1", "1", "1", "1", "1"]),
        (1.0, ["1", "1", "1", "1", "1.2", "1.5", "2", "3"]),
        (8.0, ["4.8", "6", "7.12", "8", "9.6", "12", "16", "24"]),
        (9.0, ["9", "9", "9", "9", "11", "14", "18", "27"]),
        (10.0, ["9", "9", "9", "10", "12", "15", "20", "30"]),
        (11.0, ["9", "9", "10", "11", "13", "17", "22", "33"]),
        (12.0, ["9", "9", "10", "12", "14", "18", "24", "36"]),
        (13.0, ["9", "10", "12", "13", "16", "20", "26", "39"]),
        (14.0, ["9", "10", "12", "14", "17", "21", "28", "42"]),
        (15.0, ["9", "10", "13", "15", "18", "23", "30", "45"]),
        (16.0, ["9", "10", "13", "16", "18", "24", "32", "48"]),
        (17.0, ["10.2", "12.75", "15.13", "17", "20.4", "25.5", "34", "51"]),
        (20.0, ["12", "15", "17.8", "20", "24", "30", "40", "60"]),
        (40.0, ["24", "30", "35.6", "40", "48", "60", "80", "120"]),
    ];
    let (mut p, ids) = page_of("code { font-family: monospace }", &[("div", None, &[]), ("p", Some(0), &[]), ("code", Some(0), &[])]);
    for (medium, sizes) in rows {
        for (node, device) in [(ids[1], fonts(medium, 33.0, 0.0)), (ids[2], fonts(33.0, medium, 0.0))] {
            p.engine.set_device(device);
            for (keyword, want) in KEYWORDS.iter().zip(sizes) {
                p.engine.set_inline_style(node, Some(&format!("font-size: {keyword}"))).unwrap();
                assert_eq!(p.value(node, "font-size"), format!("{want}px"), "{keyword} at {medium}");
            }
        }
    }
}

const SIZES: &str = "
    @media (min-width: 40em) { .query { width: 1px } }
    @media (min-width: 50em) { .query { width: 2px } }
    .half { font-size: 50% }
    .double { font-size: 200% }
    .px { font-size: 4px; width: 10em; line-height: 150% }
    .zero { font-size: 0% }
    .smaller { font-size: smaller }
    .rem { font-size: 1rem }
    .tenth { font-size: 0.1em; width: 10em; line-height: 150% }
    .calc { font-size: calc(1rem * 0.1) }
    .small { font-size: xx-small }
    .mono { font-family: monospace }
    .serif { font-family: serif }
";

const SIZE_TREE: [Spec; 15] = [
    ("html", None, &[]),
    ("p", Some(0), &[("class", "query")]),
    ("p", Some(0), &[("class", "half")]),
    ("b", Some(2), &[]),
    ("i", Some(3), &[("class", "double")]),
    ("p", Some(0), &[("class", "px")]),
    ("p", Some(0), &[("class", "zero")]),
    ("p", Some(0), &[("class", "smaller")]),
    ("p", Some(0), &[("class", "rem")]),
    ("p", Some(0), &[("class", "tenth")]),
    ("p", Some(0), &[("class", "double")]),
    ("code", Some(10), &[("class", "mono")]),
    ("span", Some(11), &[("class", "serif")]),
    ("p", Some(0), &[("class", "calc")]),
    ("p", Some(0), &[("class", "small")]),
];

#[test]
fn every_size_starts_from_the_default_font_sizes() {
    let cases = [
        (Device::default(), "2px", ["16", "16", "8", "8", "16", "4", "0", "13.3333", "16", "1.6", "32", "26", "32", "1.6", "9"], ["16px", "2.4px"]),
        (fonts(20.0, 10.0, 0.0), "1px", ["20", "20", "10", "10", "20", "4", "0", "16.6667", "20", "2", "40", "20", "40", "2", "12"], ["20px", "3px"]),
        (fonts(20.0, 10.0, 12.0), "1px", ["20", "20", "12", "12", "20", "4", "0", "16.6667", "20", "12", "40", "20", "40", "2", "12"], ["20px", "18px"]),
        (fonts(0.0, 0.0, 0.0), "2px", ["1", "1", "0.5", "0.5", "1", "4", "0", "0.833333", "1", "0.1", "2", "2", "2", "0.1", "1"], ["1px", "0.15px"]),
        (fonts(0.0, 0.0, 1.0), "2px", ["1", "1", "1", "1", "1", "4", "0", "1", "1", "1", "2", "2", "2", "0.1", "1"], ["1px", "1.5px"]),
    ];
    for (device, query, sizes, [width, line]) in cases {
        let (mut p, ids) = page_on(device, SIZES, &SIZE_TREE);
        assert_eq!(p.value(ids[1], "width"), query, "{device:?}");
        for ((node, want), (_, _, attributes)) in ids.iter().zip(sizes).zip(SIZE_TREE) {
            assert_eq!(p.value(*node, "font-size"), format!("{want}px"), "{attributes:?} on {:?}", device.fonts);
        }
        assert_eq!((p.value(ids[9], "width").as_str(), p.value(ids[9], "line-height").as_str()), (width, line), "{device:?}");
        assert_eq!((p.value(ids[5], "width").as_str(), p.value(ids[5], "line-height").as_str()), ("40px", "6px"), "{device:?}");
    }
}

#[test]
fn relative_units_ignore_the_minimum_and_line_heights_do_not() {
    let css = "
        html { font-size: 25% }
        .rem { font-size: 1rem }
        .times { width: 10em; line-height: 2 }
        .lines { line-height: 200%; width: 1lh }
        .em { line-height: 2em; letter-spacing: 1em }
        .three { font-size: 3em }
        .from-lines { line-height: 3; font-size: 2em }
        .half-line { font-size: 0.5lh }
        .mixed { font-size: calc(50% + 1px) }
    ";
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("p", Some(0), &[("class", "rem")]),
        ("p", Some(0), &[("class", "times")]),
        ("p", Some(0), &[("class", "lines")]),
        ("p", Some(0), &[("class", "em")]),
        ("p", Some(0), &[("class", "three")]),
        ("p", Some(0), &[("class", "from-lines")]),
        ("i", Some(6), &[("class", "half-line")]),
        ("p", Some(0), &[("class", "mixed")]),
    ];
    let (mut p, ids) = page_on(fonts(20.0, 10.0, 12.0), css, spec);
    let cases = [
        (0, "font-size", "12px"),
        (1, "font-size", "5px"),
        (2, "font-size", "12px"),
        (2, "width", "50px"),
        (2, "line-height", "24px"),
        (3, "width", "24px"),
        (4, "line-height", "10px"),
        (4, "letter-spacing", "5px"),
        (5, "font-size", "15px"),
        (6, "font-size", "12px"),
        (6, "line-height", "36px"),
        (7, "font-size", "18px"),
        (8, "font-size", "3.5px"),
    ];
    for (node, name, want) in cases {
        assert_eq!(p.value(ids[node], name), want, "{name} of {node}");
    }
    p.engine.set_inline_style(ids[0], Some("font-size: 30%")).unwrap();
    assert_eq!((p.value(ids[0], "font-size"), p.value(ids[2], "width")), ("12px".to_owned(), "60px".to_owned()));
    assert!(p.engine.set_device(Device::default()));
    assert_eq!((p.value(ids[0], "font-size"), p.value(ids[1], "font-size")), ("4.8px".to_owned(), "4.8px".to_owned()));
}

#[test]
fn unusable_default_font_sizes_are_harmless() {
    for bad in [f32::NAN, f32::INFINITY, -5.0] {
        let (mut p, ids) = page_on(fonts(bad, bad, bad), "p { font: 2em monospace }", &[("html", None, &[]), ("p", Some(0), &[])]);
        for node in ids {
            let size: f32 = p.value(node, "font-size").trim_end_matches("px").parse().unwrap();
            assert!(size.is_finite() && size > 0.0, "{size} for {bad}");
        }
    }
}

#[test]
fn the_initial_font_family_is_the_standard_family() {
    let css = "
        .serif { font-family: serif }
        .initial { font-family: initial }
        .gone { font-family: var(--missing) }
        .font { font: initial }
        .mono { font-family: monospace }
    ";
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("p", Some(0), &[]),
        ("div", Some(0), &[("class", "serif")]),
        ("p", Some(2), &[]),
        ("p", Some(2), &[("class", "initial")]),
        ("p", Some(2), &[("class", "font")]),
        ("p", Some(2), &[("class", "gone")]),
        ("p", Some(0), &[("class", "mono")]),
    ];
    let (mut p, ids) = page_of(css, spec);
    let families = |p: &mut Page| ids.iter().map(|id| p.value(*id, "font-family")).collect::<Vec<_>>();
    let expected = |standard: &str| [standard, standard, "serif", "serif", standard, standard, "serif", "monospace"].map(str::to_owned);
    assert_eq!(families(&mut p), expected("serif"));
    assert!(!p.engine.set_standard_family(None));
    for (name, want) in [("Times", "Times"), ("PT Serif", "PT Serif"), ("serif", "\"serif\""), ("", "")] {
        assert!(p.engine.set_standard_family(Some(name)));
        assert!(!p.engine.set_standard_family(Some(name)));
        assert_eq!(families(&mut p), expected(want), "{name:?}");
    }
    assert!(p.engine.style(ids[1]).unwrap().groups.font_family().0.is_empty());
    assert_eq!((p.value(ids[1], "font"), p.value(ids[3], "font")), (String::new(), "16px serif".to_owned()));
    assert_eq!((p.value(ids[1], "font-size"), p.value(ids[7], "font-size")), ("16px".to_owned(), "13px".to_owned()));
    let mut other = Page::new();
    let root = other.tree(&[("html", None, &[])])[0];
    assert_eq!(other.value(root, "font-family"), "serif");
    assert!(p.engine.set_standard_family(None));
    assert_eq!(families(&mut p), expected("serif"));
}

fn quirks_page() -> Page {
    let mut p = Page::new();
    assert!(p.engine.set_quirks_mode(true));
    p
}

#[test]
fn quirks_mode_is_chosen_before_the_document() {
    let mut p = Page::new();
    p.engine.add_sheet("p { display: block }", crate::Origin::UserAgent, "", None).unwrap();
    assert!(!p.engine.quirks_mode());
    assert!(p.engine.set_quirks_mode(true) && p.engine.quirks_mode());
    assert!(p.engine.set_quirks_mode(false) && !p.engine.quirks_mode());
    let root = p.tree(&[("html", None, &[])])[0];
    assert!(p.engine.set_quirks_mode(false));
    assert!(!p.engine.set_quirks_mode(true) && !p.engine.quirks_mode());
    p.set_root(None);
    p.drop_subtree(root);
    let sheet = p.sheet(".a { color: red }");
    assert!(!p.engine.set_quirks_mode(true));
    assert!(p.engine.remove_sheet(sheet));
    assert!(p.engine.set_quirks_mode(true) && p.engine.quirks_mode());
}

#[test]
fn quirks_mode_ignores_the_case_of_classes_and_ids() {
    let css = "
        .A { width: 1px }
        #TOP { width: 2px }
        div:not(.OUT) .IN { width: 3px }
        .É { width: 4px }
        [class='UP'] { width: 5px }
        [id='Dot'] { width: 6px }
        :is(.CASE) + p { width: 7px }
    ";
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("p", Some(0), &[("class", "a")]),
        ("p", Some(0), &[("id", "Top")]),
        ("div", Some(0), &[("class", "in")]),
        ("p", Some(3), &[("class", "x In X")]),
        ("p", Some(0), &[("class", "é")]),
        ("p", Some(0), &[("class", "up")]),
        ("p", Some(0), &[("id", "dot")]),
        ("p", Some(0), &[("class", "Case")]),
        ("p", Some(0), &[]),
    ];
    let widths = |p: &mut Page, ids: &[NodeId]| ids[1..].iter().map(|id| p.value(*id, "width")).collect::<Vec<_>>();
    let (mut standard, ids) = page_of(css, spec);
    assert_eq!(widths(&mut standard, &ids), ["auto"; 9]);
    let mut p = quirks_page();
    let sheet = p.sheet(css);
    let ids = p.tree(spec);
    assert_eq!(widths(&mut p, &ids), ["1px", "2px", "auto", "3px", "auto", "auto", "auto", "auto", "7px"]);
    p.assert_clean();
    assert_eq!(p.engine.rule_info(sheet, &[0]).unwrap().attribute("selectorText"), Some(".A"));
    assert_eq!(p.engine.query_all(&p.dom, &[ids[0]], None, ".IN, #dOT").unwrap(), [ids[3], ids[4], ids[7]]);
    assert!(p.engine.matches(&p.dom, ids[1], ".a.A").unwrap());
    assert_eq!(p.engine.closest(&p.dom, ids[4], "div.iN").unwrap(), Some(ids[3]));

    p.set_attr(ids[3], "class", Some("in Out"));
    assert_eq!(p.value(ids[4], "width"), "auto");
    p.set_attr(ids[8], "class", None);
    assert_eq!(p.value(ids[9], "width"), "auto");
    p.set_attr(ids[9], "id", Some("tOP"));
    assert_eq!(p.value(ids[9], "width"), "2px");
    p.set_attr(ids[1], "class", Some("UP"));
    assert_eq!(p.value(ids[1], "width"), "5px");
    p.assert_clean();
    p.engine.rebuild(&p.dom);
    p.assert_clean();
    assert_eq!(p.value(ids[9], "width"), "2px");
    p.set_attr(ids[1], "class", Some("b"));
    p.engine.sweep_atoms();
    p.set_attr(ids[1], "class", Some("a"));
    assert_eq!(p.value(ids[1], "width"), "1px");
}

#[test]
fn quirks_mode_keeps_bare_hover_and_active_to_links() {
    let links = [":hover", "*:hover", "*|*:hover", ":active:hover", ":hover:hover", "html > :hover", "b, :hover", "x-y ~ :hover, :hover"];
    let all = [
        "p:hover, a:hover",
        ".c:hover",
        ":hover:not(b)",
        ":is(:hover)",
        ":where(:hover)",
        ":nth-child(n of :hover)",
        ":hover:focus-within",
        ":hover:first-child, :hover:not(:first-child)",
        "[class]:hover",
        "&:hover, .c:hover",
    ];
    for (selectors, plain) in links.map(|s| (s, false)).into_iter().chain(all.map(|s| (s, true))) {
        let text = Page::new().engine.selector_text(selectors).unwrap();
        for quirks in [false, true] {
            let mut p = Page::new();
            assert!(p.engine.set_quirks_mode(quirks));
            let sheet = p.sheet(&format!("{selectors} {{ width: 1px }}"));
            assert_eq!(p.engine.rule_info(sheet, &[0]).unwrap().attribute("selectorText"), Some(text.as_str()));
            let ids = p.tree(&[("html", None, &[]), ("p", Some(0), &[("class", "c")]), ("a", Some(0), &[("class", "c")])]);
            assert_eq!(p.value(ids[1], "width"), "auto");
            let on = State::HOVER.union(State::ACTIVE).union(State::FOCUS_WITHIN);
            p.engine.set_state(ids[1], on, true).unwrap();
            p.engine.set_state(ids[2], on.union(State::LINK), true).unwrap();
            p.dom.node_mut(ids[1]).state = on;
            p.dom.node_mut(ids[2]).state = on.union(State::LINK);
            let want = if plain || !quirks { "1px" } else { "auto" };
            assert_eq!((p.value(ids[1], "width").as_str(), p.value(ids[2], "width").as_str()), (want, "1px"), "{selectors} quirks {quirks}");
            p.engine.set_state(ids[2], State::LINK, false).unwrap();
            p.dom.node_mut(ids[2]).state = on;
            assert_eq!(p.value(ids[2], "width"), want, "{selectors} quirks {quirks}, no longer a link");
        }
    }
    let mut p = quirks_page();
    p.sheet(":hover p { height: 1px } div:has(:hover) { height: 2px } :hover { width: 1px } * { width: 2px } :hover { --x: 1 } a { width: 3px }");
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[]), ("a", Some(0), &[])]);
    p.engine.set_state(ids[1], State::HOVER, true).unwrap();
    p.engine.set_state(ids[2], State::HOVER, true).unwrap();
    p.engine.set_state(ids[3], State::HOVER.union(State::LINK), true).unwrap();
    assert_eq!((p.value(ids[2], "height"), p.value(ids[1], "height")), ("auto".to_owned(), "auto".to_owned()));
    assert_eq!(p.value(ids[3], "width"), "1px");
    p.engine.set_state(ids[2], State::HOVER.union(State::LINK), true).unwrap();
    assert_eq!(p.value(ids[1], "height"), "2px");
    p.engine.set_state(ids[1], State::HOVER.union(State::LINK), true).unwrap();
    assert_eq!(p.value(ids[2], "height"), "1px");
}

#[test]
fn quirks_mode_has_its_own_keyword_sizes() {
    let rows: [(f32, [&str; 8]); 11] = [
        (0.0, ["1", "1", "1", "1", "1", "1", "1", "1"]),
        (9.0, ["9", "9", "9", "9", "11", "14", "18", "28"]),
        (10.0, ["9", "9", "9", "10", "12", "15", "20", "31"]),
        (11.0, ["9", "9", "9", "11", "13", "17", "22", "34"]),
        (12.0, ["9", "9", "10", "12", "14", "18", "24", "37"]),
        (13.0, ["9", "9", "10", "13", "16", "20", "26", "40"]),
        (14.0, ["9", "9", "11", "14", "17", "21", "28", "42"]),
        (15.0, ["9", "10", "12", "15", "17", "23", "30", "45"]),
        (16.0, ["9", "10", "13", "16", "18", "24", "32", "48"]),
        (17.0, ["10.2", "12.75", "15.13", "17", "20.4", "25.5", "34", "51"]),
        (20.0, ["12", "15", "17.8", "20", "24", "30", "40", "60"]),
    ];
    let mut p = quirks_page();
    p.sheet("code { font-family: monospace }");
    let ids = p.tree(&[("div", None, &[]), ("p", Some(0), &[]), ("code", Some(0), &[])]);
    for (medium, sizes) in rows {
        for (node, device) in [(ids[1], fonts(medium, 33.0, 0.0)), (ids[2], fonts(33.0, medium, 0.0))] {
            p.engine.set_device(device);
            for (keyword, want) in KEYWORDS.iter().zip(sizes) {
                p.engine.set_inline_style(node, Some(&format!("font-size: {keyword}"))).unwrap();
                assert_eq!(p.value(node, "font-size"), format!("{want}px"), "{keyword} at {medium}");
            }
        }
    }
    p.engine.set_device(Device::default());
    p.engine.set_inline_style(ids[0], Some("font-size: small")).unwrap();
    p.engine.set_inline_style(ids[1], None).unwrap();
    p.engine.set_inline_style(ids[2], None).unwrap();
    assert_eq!((p.value(ids[1], "font-size"), p.value(ids[2], "font-size")), ("13px".to_owned(), "10px".to_owned()));
}
