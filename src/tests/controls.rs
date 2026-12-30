use super::{Page, Spec};
use crate::properties::Affects;
use crate::{NodeId, Origin, Pseudo};

const UA: &str = "
    button { appearance: auto; background-color: #efefef; border: 2px outset #767676 }
    input { appearance: auto; padding: 1px 2px; border: 2px inset #767676 }
";

fn controls(author: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.engine.add_sheet(UA, Origin::UserAgent, "", None).unwrap();
    p.sheet(author);
    let ids = p.tree(spec);
    p.engine.restyle(&p.dom);
    (p, ids)
}

fn author_box(p: &mut Page, node: NodeId) -> (bool, bool) {
    p.engine.restyle(&p.dom);
    let style = p.engine.style(node).unwrap();
    (style.has_author_background(), style.has_author_border())
}

const NEITHER: (bool, bool) = (false, false);
const BACKGROUND: (bool, bool) = (true, false);
const BORDER: (bool, bool) = (false, true);

#[test]
fn a_winning_author_declaration_marks_the_box_as_the_authors() {
    let cases = [
        ("", NEITHER),
        ("color: red; padding: 1px; outline: 1px solid red; box-shadow: 0 0 1px red", NEITHER),
        ("background: #efefef", BACKGROUND),
        ("background-image: linear-gradient(red, blue)", BACKGROUND),
        ("background-image: none", BACKGROUND),
        ("background: inherit", BACKGROUND),
        ("background: initial", BACKGROUND),
        ("background-color: unset", BACKGROUND),
        ("background-position: 0 0", BACKGROUND),
        ("background-size: auto", BACKGROUND),
        ("background-clip: border-box", BACKGROUND),
        ("background-origin: padding-box", BACKGROUND),
        ("background-attachment: scroll", BACKGROUND),
        ("background-repeat: repeat", NEITHER),
        ("background-blend-mode: normal", NEITHER),
        ("border-color: red", BORDER),
        ("border-top-color: red", BORDER),
        ("border-inline-start-color: red", BORDER),
        ("border-width: 2px", BORDER),
        ("border-block-width: 2px", BORDER),
        ("border-style: outset", BORDER),
        ("border-radius: 0", BORDER),
        ("border-start-start-radius: 0", BORDER),
        ("border-image-source: none", BORDER),
        ("border-image-slice: 1", BORDER),
        ("corner-shape: round", NEITHER),
        ("border: 2px outset; background: red", (true, true)),
        ("all: unset", (true, true)),
        ("all: revert", NEITHER),
        ("background: revert", NEITHER),
        ("background: revert !important", NEITHER),
        ("background: revert-layer", NEITHER),
        ("border: revert", NEITHER),
        ("border-color: revert-rule", NEITHER),
        ("background: revert; background-image: none", BACKGROUND),
        ("background-color: #efefef !important", BACKGROUND),
        ("--x: #efefef; background: var(--x)", BACKGROUND),
        ("background: var(--missing)", BACKGROUND),
        ("background: var(--missing, revert)", NEITHER),
    ];
    for (css, want) in cases {
        let (mut p, ids) = controls(&format!("button.a {{ {css} }}"), &[("button", None, &[("class", "a")]), ("button", Some(0), &[])]);
        assert_eq!(author_box(&mut p, ids[0]), want, "rule {css:?}");
        p.engine.set_inline_style(ids[1], Some(css)).unwrap();
        assert_eq!(author_box(&mut p, ids[1]), want, "inline {css:?}");
    }
}

#[test]
fn margins_know_whether_the_author_set_them() {
    let ua = "p { margin-block: 1em } h1 { margin: 21px 0 }";
    let mut p = Page::new();
    p.engine.add_sheet(ua, Origin::UserAgent, "", None).unwrap();
    p.sheet(".a { margin-top: 1em } .b { margin: 0 } .c { margin-block-end: 3px } .d { margin: revert }");
    let spec: &[Spec] = &[
        ("div", None, &[]),
        ("p", Some(0), &[("class", "a")]),
        ("p", Some(0), &[("class", "b")]),
        ("p", Some(0), &[("class", "c")]),
        ("p", Some(0), &[("class", "d")]),
        ("p", Some(0), &[]),
    ];
    let ids = p.tree(spec);
    p.engine.restyle(&p.dom);
    let of = |p: &Page, id| p.engine.style(id).unwrap().author_margins();
    let none = [false; 4];
    let want = [[true, false, false, false], [true; 4], [false, false, true, false], none, none];
    assert_eq!(ids[1..].iter().map(|id| of(&p, *id)).collect::<Vec<_>>(), want);

    p.engine.take_changes();
    p.engine.set_inline_style(ids[5], Some("margin-top: 1em")).unwrap();
    p.engine.restyle(&p.dom);
    let changes: Vec<_> = p.engine.take_changes().0.iter().map(|c| (c.node, c.impact)).collect();
    assert_eq!(changes, [(ids[5], Affects::Layout)]);
}

#[test]
fn only_the_origin_that_wins_counts_for_the_author_box() {
    let (mut p, ids) = controls("button { background: red } @layer a { i { border-width: 1px } }", &[("button", None, &[]), ("i", Some(0), &[])]);
    assert_eq!(author_box(&mut p, ids[0]), BACKGROUND);
    assert_eq!(author_box(&mut p, ids[1]), BORDER);
    p.engine.add_sheet("i { border-width: 1px !important }", Origin::User, "", None).unwrap();
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    p.engine.set_hints(ids[1], Some("background-color: red; border-width: 3px")).unwrap();
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    p.engine.add_sheet("button { background: blue !important }", Origin::UserAgent, "", None).unwrap();
    assert_eq!(author_box(&mut p, ids[0]), NEITHER);
}

#[test]
fn animations_and_transitions_leave_the_author_box_as_it_is_without_them() {
    let css = "
        @keyframes box { from, to { background-color: red; border-top-color: red } }
        .anim { animation: box 1000s }
        .set { background-color: revert; background-color: #efefef }
        .var { border-top-color: var(--missing, revert) }
        .moves { transition: background-color 1000s }
    ";
    let spec: &[Spec] = &[
        ("div", None, &[]),
        ("button", Some(0), &[("class", "anim")]),
        ("button", Some(0), &[("class", "anim set")]),
        ("button", Some(0), &[("class", "anim var")]),
        ("button", Some(0), &[("class", "moves")]),
    ];
    let (mut p, ids) = controls(css, spec);
    p.engine.set_time(1000.0);
    assert_eq!(p.value(ids[1], "background-color"), "rgb(255, 0, 0)");
    assert_eq!(p.value(ids[3], "border-top-color"), "rgb(255, 0, 0)");
    assert_eq!(author_box(&mut p, ids[1]), NEITHER);
    assert_eq!(author_box(&mut p, ids[2]), BACKGROUND);
    assert_eq!(author_box(&mut p, ids[3]), NEITHER);
    p.engine.set_inline_style(ids[4], Some("background-color: blue")).unwrap();
    p.engine.restyle(&p.dom);
    p.engine.set_time(500_000.0);
    assert_ne!(p.value(ids[4], "background-color"), "rgb(0, 0, 255)");
    assert_eq!(author_box(&mut p, ids[4]), BACKGROUND);
    p.engine.set_inline_style(ids[4], None).unwrap();
    assert_eq!(author_box(&mut p, ids[4]), NEITHER);
}

#[test]
fn restating_a_ua_value_repaints_the_control() {
    let (mut p, ids) = controls("", &[("button", None, &[]), ("i", Some(0), &[])]);
    p.engine.take_changes();
    let before = p.engine.style(ids[0]).unwrap();
    p.engine.set_inline_style(ids[0], Some("background-color: #efefef")).unwrap();
    assert_eq!(author_box(&mut p, ids[0]), BACKGROUND);
    let after = p.engine.style(ids[0]).unwrap();
    assert!(before.groups == after.groups);
    assert!(*before != *after);
    let changes: Vec<_> = p.engine.take_changes().0.iter().map(|c| (c.node, c.impact)).collect();
    assert_eq!(changes, [(ids[0], Affects::Repaint)]);
}

const PAGE_BOX: &str =
    "padding: 6px; border: 4px solid green; border-radius: 3px; border-image: linear-gradient(red, blue) 3; corner-shape: bevel; margin: 7px";
const BOX: [&str; 10] = [
    "padding-top",
    "padding-left",
    "border-top-width",
    "border-left-style",
    "border-bottom-color",
    "border-image-source",
    "border-image-slice",
    "border-top-left-radius",
    "border-bottom-right-radius",
    "margin-top",
];
const KEPT: &str = "6px 6px 4px solid rgb(0, 128, 0) linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 3 3px 3px 7px";
const CHECKBOX: &str = "0px 0px 0px none rgb(0, 0, 0) none 100% 0px 0px 7px";
const RADIO: &str = "0px 0px 0px none rgb(0, 0, 0) none 100% 50% 50% 7px";

fn page_box(p: &mut Page, node: NodeId) -> String {
    BOX.map(|name| p.value(node, name)).join(" ")
}

#[test]
fn a_native_checkbox_or_radio_has_no_padding_or_border() {
    let cases: [(&str, Option<&str>, &str, &str); 17] = [
        ("input", Some("checkbox"), "", CHECKBOX),
        ("input", Some("radio"), "", RADIO),
        ("input", Some("CheckBox"), "", CHECKBOX),
        ("input", Some("RADIO"), "", RADIO),
        ("input", Some("checkbox"), "appearance: button", CHECKBOX),
        ("input", Some("radio"), "appearance: textfield", RADIO),
        ("input", Some("checkbox"), "padding: 6px !important; border-width: 4px !important", CHECKBOX),
        ("input", Some("checkbox"), "display: block", CHECKBOX),
        ("input", Some("checkbox"), "appearance: none", KEPT),
        ("input", Some("radio"), "-webkit-appearance: none", KEPT),
        ("input", Some(" checkbox"), "", KEPT),
        ("input", Some("range"), "", KEPT),
        ("input", Some("color"), "", KEPT),
        ("input", None, "", KEPT),
        ("input", Some("text"), "appearance: checkbox", KEPT),
        ("button", Some("checkbox"), "appearance: checkbox", KEPT),
        ("div", Some("radio"), "appearance: auto", KEPT),
    ];
    for (local, kind, css, want) in cases {
        let attributes: Vec<(&str, &str)> = kind.iter().map(|k| ("type", *k)).collect();
        let spec: &[Spec] = &[("div", None, &[]), (local, Some(0), &attributes), (local, Some(0), &attributes)];
        let (mut p, ids) = controls(&format!("{local} {{ {PAGE_BOX}; {css} }}"), spec);
        assert_eq!(page_box(&mut p, ids[1]), want, "<{local} type={kind:?}> {css}");
        p.engine.set_inline_style(ids[2], Some(&format!("{PAGE_BOX}; {css}"))).unwrap();
        assert_eq!(page_box(&mut p, ids[2]), want, "<{local} type={kind:?} style> {css}");
    }
    let mut p = Page::new();
    p.sheet(&format!("* {{ {PAGE_BOX}; appearance: auto }}"));
    let root = p.element("div");
    p.set_root(Some(root));
    let svg = p.element_ns(super::SVG, "input");
    p.set_attr(svg, "type", Some("checkbox"));
    p.append(root, svg);
    assert_eq!(page_box(&mut p, svg), KEPT);
}

#[test]
fn the_reset_follows_the_type_and_the_appearance() {
    let css = format!("input {{ {PAGE_BOX} }} .plain {{ appearance: none }}");
    let (mut p, ids) = controls(&css, &[("div", None, &[]), ("input", Some(0), &[("type", "checkbox")])]);
    assert_eq!(page_box(&mut p, ids[1]), CHECKBOX);
    p.set_attr(ids[1], "class", Some("plain"));
    assert_eq!(page_box(&mut p, ids[1]), KEPT);
    p.set_attr(ids[1], "class", None);
    assert_eq!(page_box(&mut p, ids[1]), CHECKBOX);
    p.engine.take_changes();
    for (kind, want) in [(Some("text"), KEPT), (Some("radio"), RADIO), (Some("checkbox"), CHECKBOX), (None, KEPT)] {
        p.set_attr(ids[1], "type", kind);
        assert_eq!(page_box(&mut p, ids[1]), want, "{kind:?}");
        let changes: Vec<_> = p.engine.take_changes().0.iter().map(|c| c.node).collect();
        assert_eq!(changes, [ids[1]], "{kind:?}");
    }
}

#[test]
fn what_reads_the_style_of_a_native_checkbox_sees_the_reset() {
    let css = format!(
        "@keyframes grow {{ from, to {{ padding: 20px; border-width: 9px }} }}
         input {{ {PAGE_BOX}; transition: padding 1000s }}
         input::before {{ content: 'x'; padding: inherit; border: inherit }}
         .grow {{ animation: grow 1000s }}"
    );
    let spec: &[Spec] = &[("div", None, &[]), ("input", Some(0), &[("type", "checkbox")]), ("input", Some(0), &[("type", "checkbox"), ("class", "grow")])];
    let (mut p, ids) = controls(&css, spec);
    let before = |p: &mut Page, name: &str| p.engine.pseudo_computed_value(&p.dom, ids[1], Pseudo::Before, name).unwrap();
    assert_eq!((before(&mut p, "padding-top"), before(&mut p, "border-top-style")), ("0px".to_owned(), "none".to_owned()));
    p.engine.set_inline_style(ids[1], Some("padding: 90px")).unwrap();
    assert_eq!(p.value(ids[1], "padding-top"), "0px");
    p.engine.set_time(500_000.0);
    assert_eq!(p.value(ids[1], "padding-top"), "0px");
    assert_eq!((p.value(ids[2], "padding-top"), p.value(ids[2], "border-top-width")), ("0px".to_owned(), "0px".to_owned()));
    p.engine.set_inline_style(ids[2], Some("appearance: none")).unwrap();
    assert_eq!((p.value(ids[2], "padding-top"), p.value(ids[2], "border-top-width")), ("20px".to_owned(), "9px".to_owned()));
}

#[test]
fn an_animated_box_of_a_native_control_stays_reset_on_every_frame() {
    let css = "
        @keyframes pad { from { padding-top: 10px } to { padding-top: 20px } }
        input { appearance: none; padding: 6px; border-radius: 20px; transition: border-radius 1000ms linear }
        .native { appearance: auto }
        .pad { appearance: auto; animation: pad 1000ms linear }
        .plain { appearance: none }
    ";
    let spec: &[Spec] = &[("div", None, &[]), ("input", Some(0), &[("type", "radio")]), ("input", Some(0), &[("type", "checkbox"), ("class", "pad")])];
    let (mut p, ids) = controls(css, spec);
    p.set_attr(ids[1], "class", Some("native"));
    for now in [0.0, 100.0, 200.0, 300.0] {
        p.engine.set_time(now);
        assert_eq!(p.value(ids[1], "border-top-left-radius"), "50%", "{now}");
        assert_eq!(p.value(ids[2], "padding-top"), "0px", "{now}");
    }
    p.set_attr(ids[2], "class", Some("pad plain"));
    for (now, want) in [(400.0, "14px"), (500.0, "15px"), (600.0, "16px")] {
        p.engine.set_time(now);
        assert_eq!(p.value(ids[2], "padding-top"), want, "{now}");
    }
}

#[test]
fn accent_color_is_inherited_and_read_resolved() {
    let css = "
        .red { accent-color: red }
        .auto { accent-color: auto }
        .current { color: green; accent-color: currentcolor }
        .blue { color: blue }
        .scheme { color-scheme: dark; accent-color: light-dark(red, blue) }
        .alpha { accent-color: rgb(1 2 3 / 0.5) }
        .system { accent-color: AccentColor }
        .invalid { accent-color: red; accent-color: none; accent-color: red blue }
    ";
    let cases: [(&str, Option<&str>, &str); 11] = [
        ("", None, "auto"),
        ("red", None, "rgb(255, 0, 0)"),
        ("red", Some(""), "rgb(255, 0, 0)"),
        ("red", Some("auto"), "auto"),
        ("current", None, "rgb(0, 128, 0)"),
        ("current", Some(""), "rgb(0, 128, 0)"),
        ("current", Some("blue"), "rgb(0, 0, 255)"),
        ("scheme", Some(""), "rgb(0, 0, 255)"),
        ("alpha", None, "rgba(1, 2, 3, 0.5)"),
        ("system", None, "rgb(255, 214, 10)"),
        ("invalid", None, "rgb(255, 0, 0)"),
    ];
    for (outer, inner, want) in cases {
        let spec: &[Spec] = &[("div", None, &[("class", outer)]), ("p", Some(0), &[("class", inner.unwrap_or(""))])];
        let (mut p, ids) = controls(css, spec);
        p.engine.set_device(crate::Device { accent: Some([255, 214, 10]), ..Default::default() });
        let node = if inner.is_some() { ids[1] } else { ids[0] };
        assert_eq!(p.value(node, "accent-color"), want, "{outer:?} > {inner:?}");
        let used = p.engine.style(node).unwrap().accent_color().map_or("auto".to_owned(), |c| crate::values::ToCss::css(&c));
        assert_eq!(used, want, "{outer:?} > {inner:?}");
    }
    let supports = |value| crate::css_supports_declaration("accent-color", value);
    assert!(supports("auto") && supports("currentcolor") && supports("#ff0"));
    assert!(!supports("none") && !supports("auto red"));
}

#[test]
fn a_native_control_is_a_block_container_or_what_the_page_lays_out() {
    let native = [
        ("inline", "inline-block", "inline"),
        ("inline-block", "inline-block", "inline-block"),
        ("block", "block", "block"),
        ("flow-root", "flow-root", "flow-root"),
        ("table", "block", "table"),
        ("inline-table", "inline-block", "inline-table"),
        ("table-row", "inline-block", "table-row"),
        ("table-row-group", "inline-block", "table-row-group"),
        ("table-cell", "inline-block", "table-cell"),
        ("table-column", "inline-block", "table-column"),
        ("table-caption", "inline-block", "table-caption"),
        ("list-item", "block", "list-item"),
        ("inline list-item", "inline list-item", "inline list-item"),
        ("inline flow-root list-item", "inline flow-root list-item", "inline flow-root list-item"),
        ("flex", "flex", "flex"),
        ("inline-flex", "inline-flex", "inline-flex"),
        ("grid", "grid", "grid"),
        ("inline-grid", "inline-grid", "inline-grid"),
        ("ruby", "ruby", "ruby"),
        ("ruby-text", "ruby-text", "ruby-text"),
        ("-webkit-inline-box", "-webkit-inline-box", "-webkit-inline-box"),
        ("inline math", "inline-block", "inline"),
        ("none", "none", "none"),
    ];
    let spec: &[Spec] = &[
        ("div", None, &[]),
        ("button", Some(0), &[]),
        ("select", Some(0), &[]),
        ("textarea", Some(0), &[]),
        ("meter", Some(0), &[]),
        ("progress", Some(0), &[]),
        ("input", Some(0), &[]),
        ("input", Some(0), &[("type", "CheckBox")]),
        ("input", Some(0), &[("type", "radio")]),
        ("input", Some(0), &[("type", "range")]),
        ("input", Some(0), &[("type", "other")]),
        ("input", Some(0), &[("type", "FILE")]),
        ("input", Some(0), &[("type", "image")]),
        ("fieldset", Some(0), &[]),
        ("output", Some(0), &[]),
        ("span", Some(0), &[]),
    ];
    const CONTROLS: usize = 10;
    let (mut p, ids) = controls("div > * { appearance: auto }", spec);
    for (display, on_control, elsewhere) in native {
        for (i, id) in ids.iter().enumerate().skip(1) {
            p.engine.set_inline_style(*id, Some(&format!("display: {display}"))).unwrap();
            assert_eq!(p.value(*id, "display"), if i <= CONTROLS { on_control } else { elsewhere }, "{display} on {:?}", spec[i]);
            p.engine.set_inline_style(*id, Some(&format!("display: {display}; appearance: none"))).unwrap();
            assert_eq!(p.value(*id, "display"), elsewhere, "{display} without an appearance on {:?}", spec[i]);
        }
    }
}

#[test]
fn the_display_of_a_native_control_goes_through_the_other_adjustments() {
    let css = "
        div { display: flex }
        select, input { display: inline; appearance: auto }
        .table { display: inline-table }
        .away { position: absolute }
        .bare { appearance: none }
    ";
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("div", Some(0), &[]),
        ("select", Some(1), &[]),
        ("select", Some(1), &[("class", "table")]),
        ("select", Some(0), &[("class", "away")]),
        ("select", Some(0), &[]),
        ("select", Some(0), &[("class", "bare")]),
        ("input", Some(0), &[]),
    ];
    let (mut p, ids) = controls(css, spec);
    let displays = ids[2..].iter().map(|id| p.value(*id, "display")).collect::<Vec<_>>();
    assert_eq!(displays, ["block", "block", "block", "inline-block", "inline", "inline-block"]);
    p.set_attr(ids[7], "type", Some("file"));
    assert_eq!(p.value(ids[7], "display"), "inline");
    p.set_attr(ids[7], "type", Some("text"));
    assert_eq!(p.value(ids[7], "display"), "inline-block");
    p.set_attr(ids[6], "class", None);
    assert_eq!(p.value(ids[6], "display"), "inline-block");
    let svg = p.element_ns(super::SVG, "select");
    p.append(ids[0], svg);
    assert_eq!(p.value(svg, "display"), "inline");
}

#[test]
fn system_colors_are_chromes_in_both_schemes() {
    let cases = [
        ("ButtonBorder", "rgb(0, 0, 0)", "rgb(255, 255, 255)"),
        ("ThreeDShadow", "rgb(0, 0, 0)", "rgb(255, 255, 255)"),
        ("ButtonFace", "rgb(239, 239, 239)", "rgb(107, 107, 107)"),
        ("Mark", "rgb(255, 255, 0)", "rgb(255, 255, 0)"),
        ("MarkText", "rgb(0, 0, 0)", "rgb(0, 0, 0)"),
        ("AccentColor", "rgb(0, 117, 255)", "rgb(0, 117, 255)"),
        ("AccentColorText", "rgb(255, 255, 255)", "rgb(255, 255, 255)"),
        ("ActiveText", "rgb(255, 0, 0)", "rgb(255, 0, 0)"),
        ("CanvasText", "rgb(0, 0, 0)", "rgb(255, 255, 255)"),
    ];
    for (name, light, dark) in cases {
        for (scheme, expected) in [("light", light), ("dark", dark)] {
            let mut page = Page::new();
            page.sheet(&format!("div {{ color-scheme: {scheme}; color: {name} }}"));
            let ids = page.tree(&[("div", None, &[])]);
            assert_eq!(page.value(ids[0], "color"), expected, "{name} {scheme}");
        }
    }
}

#[test]
fn the_second_caret_color_is_that_of_the_text_on_it() {
    let of = |value: &str| super::webkit::computed(&format!("color: red; caret-color: {value}"), "caret-color");
    assert_eq!(of("blue lime"), "rgb(0, 0, 255) rgb(0, 255, 0)");
    assert_eq!(of("blue auto"), "rgb(0, 0, 255)");
    assert_eq!(of("blue"), "rgb(0, 0, 255)");
}

#[test]
fn a_highlight_does_not_take_the_outlines_of_text() {
    let css = "p::selection { color: red; -webkit-text-fill-color: blue; -webkit-text-stroke: 2px blue }";
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(&[("p", None, &[])]);
    p.engine.restyle(&p.dom);
    let mut of = |name: &str| p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::Selection, name);
    assert_eq!(of("-webkit-text-stroke-width").as_deref(), Some("0px"));
    assert_eq!(of("-webkit-text-fill-color").as_deref(), Some("rgb(255, 0, 0)"));
}

#[test]
fn a_pseudo_element_has_one_or_two_colons_before_it() {
    use crate::Pseudo;
    for text in ["::selection", ":selection", "selection", "::SELECTION"] {
        assert_eq!(Pseudo::parse(text), Some(Pseudo::Selection), "{text}");
    }
    for text in [":::selection", "::::before", "::", ""] {
        assert_eq!(Pseudo::parse(text), None, "{text}");
    }
}

#[test]
fn drop_down_boxes_and_input_buttons_have_the_line_of_their_font() {
    let spec: &[Spec] = &[
        ("html", None, &[]),
        ("select", Some(0), &[]),
        ("select", Some(0), &[("size", "1")]),
        ("select", Some(0), &[("size", "2")]),
        ("select", Some(0), &[("multiple", "")]),
        ("input", Some(0), &[("type", "button")]),
        ("input", Some(0), &[("type", "Submit")]),
        ("input", Some(0), &[]),
        ("button", Some(0), &[]),
    ];
    let lines = |own: &str| {
        let (mut p, ids) = controls(&format!("select, input, button {{ appearance: auto; line-height: 40px !important; {own} }}"), spec);
        ids[1..].iter().map(|id| p.value(*id, "line-height").replace("px", "")).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(lines(""), "normal normal 40 40 normal normal 40 40");
    assert_eq!(lines("border: 1px solid"), "normal normal 40 40 40 40 40 40");
    assert_eq!(lines("background: red"), "normal normal 40 40 40 40 40 40");
    assert_eq!(lines("appearance: none"), "40 40 40 40 40 40 40 40");
    assert_eq!(lines("appearance: button"), "normal normal 40 40 40 40 40 40");
    assert_eq!(lines("appearance: base-select"), "40 40 40 40 normal normal 40 40");
    assert_eq!(lines("appearance: textfield"), "normal normal 40 40 normal normal 40 40");

    let (mut p, ids) = controls("* { appearance: auto; line-height: 40px }", spec);
    p.engine.restyle(&p.dom);
    for (id, name, value) in [(1, "size", "4"), (2, "multiple", ""), (5, "type", "text")] {
        assert_eq!(p.value(ids[id], "line-height"), "normal");
        p.set_attr(ids[id], name, Some(value));
        assert_eq!(p.value(ids[id], "line-height"), "40px", "{name}");
    }
}
