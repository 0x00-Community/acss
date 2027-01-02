use super::{Page, Spec};

const SPEC: &[Spec] = &[("body", None, &[]), ("input", Some(0), &[("class", "a")]), ("p", Some(0), &[])];

pub(super) fn computed(declarations: &str, name: &str) -> String {
    let mut p = Page::new();
    p.sheet(&format!("p {{ {declarations} }}"));
    let ids = p.tree(SPEC);
    p.engine.restyle(&p.dom);
    p.value(ids[2], name)
}

#[test]
fn old_names_set_the_new_properties() {
    for (declaration, name, value) in [
        ("-webkit-margin-before: 3px", "margin-top", "3px"),
        ("-webkit-padding-start: 3px", "padding-left", "3px"),
        ("-webkit-border-end: 3px solid", "border-right-width", "3px"),
        ("-webkit-logical-width: 3px", "width", "3px"),
        ("-webkit-columns: 2 10px", "column-count", "2"),
        ("-webkit-box-decoration-break: clone", "box-decoration-break", "clone"),
        ("-webkit-text-emphasis: dot", "text-emphasis-style", "dot"),
        ("-webkit-print-color-adjust: exact", "print-color-adjust", "exact"),
        ("-webkit-font-feature-settings: \"liga\" 0", "font-feature-settings", "\"liga\" 0"),
        ("-webkit-column-break-before: always", "break-before", "column"),
        ("-webkit-column-break-inside: avoid", "break-inside", "avoid"),
        ("-webkit-text-combine: horizontal", "text-combine-upright", "all"),
        ("-webkit-ruby-position: after", "ruby-position", "under"),
        ("-webkit-border-radius: 1px 2px", "border-top-left-radius", "1px 2px"),
        ("-webkit-border-radius: 1px 2px 3px", "border-top-left-radius", "1px"),
        ("border-radius: 1px 2px", "border-top-left-radius", "1px"),
        ("-webkit-mask-composite: source-in, xor", "mask-composite", "intersect, exclude"),
        ("-webkit-mask-clip: padding", "mask-clip", "padding-box"),
        ("-webkit-mask-origin: content", "mask-origin", "content-box"),
        ("mask-clip: padding", "mask-clip", "border-box"),
        ("-webkit-line-break: after-white-space", "line-break", "auto"),
        ("-webkit-line-break: strict", "line-break", "strict"),
        ("-webkit-box-flex: 2.5", "-webkit-box-flex", "2.5"),
        ("-webkit-box-ordinal-group: 0", "-webkit-box-ordinal-group", "1"),
        ("-webkit-box-pack: justify", "-webkit-box-pack", "justify"),
    ] {
        assert_eq!(computed(declaration, name), value, "{declaration}");
    }
}

#[test]
fn old_keywords_are_the_new_ones() {
    for (name, old, value) in [
        ("width", "-webkit-min-content", "min-content"),
        ("min-width", "-webkit-max-content", "max-content"),
        ("height", "-webkit-fit-content", "fit-content"),
        ("flex-basis", "-webkit-min-content", "auto"),
        ("cursor", "-webkit-grab", "grab"),
        ("cursor", "-webkit-help", "auto"),
        ("unicode-bidi", "-webkit-isolate", "isolate"),
        ("overflow", "overlay", "auto"),
        ("overflow-y", "overlay", "auto"),
        ("font-size", "-webkit-xxx-large", "48px"),
        ("color", "-webkit-link", "rgb(0, 0, 238)"),
        ("text-align", "-webkit-auto", "start"),
        ("outline", "-webkit-focus-ring-color auto 5px", "5px auto rgb(0, 95, 204)"),
        ("outline", "-webkit-focus-ring-color auto 5px; color-scheme: dark", "5px auto rgb(153, 200, 255)"),
    ] {
        assert_eq!(computed(&format!("{name}: {old}"), name), value, "{name}: {old}");
    }
}

#[test]
fn old_gradients_say_what_they_are() {
    let gradient = |text: &str| computed(&format!("background-image: -webkit-{text}"), "background-image");
    let colors = "rgb(255, 0, 0), rgb(0, 0, 255)";
    let ends = "from(rgb(255, 0, 0)), to(rgb(0, 0, 255))";
    for (text, value) in [
        ("linear-gradient(red, blue)", format!("linear-gradient(top, {colors})")),
        ("linear-gradient(top left, red, blue)", format!("linear-gradient(left top, {colors})")),
        ("linear-gradient(0, red, blue)", format!("linear-gradient(0deg, {colors})")),
        ("linear-gradient(-90deg, red, blue)", format!("linear-gradient(-90deg, {colors})")),
        ("linear-gradient(red)", "linear-gradient(top, rgb(255, 0, 0))".to_owned()),
        ("radial-gradient(red, blue)", format!("radial-gradient(center, {colors})")),
        ("radial-gradient(circle, red, blue)", format!("radial-gradient(center, circle cover, {colors})")),
        ("radial-gradient(top, contain, red, blue)", format!("radial-gradient(50% 0%, ellipse contain, {colors})")),
        ("radial-gradient(10px 20px, 3px 4%, red, blue)", format!("radial-gradient(10px 20px, 3px 4%, {colors})")),
        ("repeating-radial-gradient(center, cover circle, red, blue)", format!("repeating-radial-gradient(50% 50%, circle cover, {colors})")),
        ("gradient(linear, left top, 10 100%, from(red), to(blue))", format!("gradient(linear, 0% 0%, 10 100%, {ends})")),
        ("gradient(radial, center center, 0, 1 2, 4.5, color-stop(0, red), color-stop(100%, blue))", format!("gradient(radial, 50% 50%, 0, 1 2, 4.5, {ends})")),
        ("gradient(linear, 0 0, 1 1, color-stop(50%, red))", "gradient(linear, 0 0, 1 1, color-stop(0.5, rgb(255, 0, 0)))".to_owned()),
        (
            "gradient(linear, 0 0, 1 1, color-stop(calc(0.25 + 0.25 * sign(1em)), red))",
            "gradient(linear, 0 0, 1 1, color-stop(0.5, rgb(255, 0, 0)))".to_owned(),
        ),
        ("gradient(linear, 0 0, 1 1)", "gradient(linear, 0 0, 1 1)".to_owned()),
    ] {
        assert_eq!(gradient(text), format!("-webkit-{value}"), "{text}");
    }
    for text in [
        "linear-gradient(to top, red, blue)",
        "linear-gradient(center, red, blue)",
        "linear-gradient(red, 20%, blue)",
        "radial-gradient(circle at top, red, blue)",
        "radial-gradient(center, 10px, red, blue)",
        "radial-gradient(center, 1px -3%, red, blue)",
        "conic-gradient(red, blue)",
        "gradient(linear, 10px 0, 1 1, from(red))",
        "gradient(linear, left top, right top, red, blue)",
        "gradient(linear, 0 0, 1 1, from(currentcolor))",
        "gradient(radial, 0 0, 1 1, from(red))",
        "gradient(radial, 0 0, -1, 1 1, 2, from(red))",
    ] {
        assert_eq!(gradient(text), "none", "{text}");
    }
}

#[test]
fn the_pixel_ratio_is_a_media_feature() {
    use crate::stylesheets::media::MediaList;
    let p = Page::new();
    let ask = |text: &str| p.engine.media_matches(text);
    assert!(ask("(-webkit-min-device-pixel-ratio: 1)"));
    assert!(ask("only screen and (-webkit-max-device-pixel-ratio: 1.5)"));
    assert!(ask("(-webkit-device-pixel-ratio)") && ask("(-webkit-transform-3d)"));
    assert!(!ask("(-webkit-min-device-pixel-ratio: 1.5), (min--moz-device-pixel-ratio: 1)"));
    assert!(!ask("(-webkit-device-pixel-ratio: 1dppx)"));
    for text in ["(-webkit-min-device-pixel-ratio: 1.5)", "(-webkit-max-device-pixel-ratio: 2)", "(-webkit-device-pixel-ratio > 1)"] {
        assert_eq!(MediaList::parse_text(text).to_css(), text);
    }
}

#[test]
fn old_selectors_find_the_same() {
    let mut p = Page::new();
    p.sheet(
        "input::-webkit-input-placeholder { color: red } input::-webkit-file-upload-button { color: blue }
         :-webkit-any(.a, .b) { left: 1px } :-webkit-any(.a, :nonsense) { left: 2px }",
    );
    let ids = p.tree(SPEC);
    p.engine.restyle(&p.dom);
    let color = |p: &mut Page, pseudo| p.engine.pseudo_computed_value(&p.dom, ids[1], pseudo, "color");
    assert_eq!(color(&mut p, crate::Pseudo::Placeholder).as_deref(), Some("rgb(255, 0, 0)"));
    assert_eq!(color(&mut p, crate::Pseudo::FileSelectorButton).as_deref(), Some("rgb(0, 0, 255)"));
    assert_eq!(p.value(ids[1], "left"), "1px");
}

#[test]
fn an_old_cross_fade_is_a_new_one() {
    let image = |text: &str| computed(&format!("background-image: {text}"), "background-image");
    let faded = |text: &str| image(&format!("-webkit-cross-fade(url(http://a.b/a), image(red), {text})"));
    let new = |from, to| format!("cross-fade(url(\"http://a.b/a\") {from}, image(rgb(255, 0, 0)) {to})");
    assert_eq!(faded("0.25"), new("75%", "25%"));
    assert_eq!(faded("50%"), new("50%", "50%"));
    assert_eq!(faded("2"), new("0%", "100%"));
    assert_eq!(faded("1px"), "none");
    assert_eq!(image("image-set(image(red) 1x)"), "image-set(image(rgb(255, 0, 0)) 1dppx)");
    for text in ["none", "image-set(image(red) 1x)"] {
        assert_eq!(image(&format!("image-set({text} 1x)")), "none", "{text}");
    }
}

#[test]
fn nested_zooms_stay_finite() {
    for (css, zoom) in [("* { zoom: 18446744073709551617 }", 1e6), ("* { zoom: 0.0001 }", 1e-6)] {
        let mut p = Page::new();
        p.sheet(css);
        let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("p", Some(1), &[])]);
        p.engine.restyle(&p.dom);
        let style = p.engine.style(ids[2]).unwrap();
        assert_eq!(style.effective_zoom(), zoom, "{css}");
    }
}

#[test]
fn the_host_hears_which_browser_parts_are_styled() {
    let mut p = Page::new();
    p.sheet("::part(x) { left: 0 } .a { top: 0 }");
    assert!(!p.engine.styles_part("::-webkit-"));
    p.sheet("@media all { .a:hover::-webkit-slider-thumb { color: red } }");
    assert!(p.engine.styles_part("::-webkit-slider"));
    assert!(!p.engine.styles_part("::-webkit-progress"));
}

#[test]
fn the_buttons_in_text_fields_are_parts_a_page_styles() {
    let mut p = Page::new();
    p.sheet("input::-webkit-outer-spin-button, input::-webkit-inner-spin-button { color: red } input::-webkit-search-cancel-button { color: lime }");
    for (name, known) in [
        ("::-webkit-inner-spin-button", true),
        ("::-webkit-search-cancel-button", true),
        ("::-webkit-textfield-decoration-container", true),
        ("::-webkit-outer-spin-button", false),
        ("::-webkit-search-decoration", false),
    ] {
        assert_eq!(p.engine.supports(&format!("selector({name})")), known, "{name}");
    }
    assert!(p.engine.styles_part("::-webkit-inner-spin-button"));
    assert!(p.engine.styles_part("::-webkit-search-cancel-button"));
}

#[test]
fn an_old_border_radius_is_read_back_as_it_is_written() {
    use crate::properties::DeclarationBlock;
    for (set, value, old) in [
        ("border-radius: 1px 2px", "1px 2px", "1px 2px 1px"),
        ("border-radius: calc(1px + 1%) 2px", "calc(1% + 1px) 2px", "calc(1% + 1px) 2px calc(1% + 1px)"),
        ("-webkit-border-radius: 1px 2px", "1px / 2px", "1px / 2px"),
        ("border-radius: 1px", "1px", "1px"),
        ("border-radius: 1px 2px 3px", "1px 2px 3px", "1px 2px 3px"),
        ("border-radius: 1px 2px / 3px", "1px 2px / 3px", "1px 2px / 3px"),
    ] {
        let block = DeclarationBlock::parse(set);
        for (name, value) in [("border-radius", value), ("-webkit-border-radius", old)] {
            assert_eq!(block.property_value(name), value, "{name} of {set}");
            assert_eq!(computed(set, name), value, "computed {name} of {set}");
        }
        let again = DeclarationBlock::parse(&format!("-webkit-border-radius: {old}"));
        assert_eq!(again.property_value("border-radius"), value, "{old}");
    }
}

#[test]
fn scrollbars_are_styled_by_the_state_of_their_parts() {
    use crate::{Pseudo, ScrollbarState as S};
    let mut p = Page::new();
    p.sheet(
        "::-webkit-scrollbar { width: 8px; height: 6px }
         .dark ::-webkit-scrollbar-thumb { background: rgb(1, 1, 1) }
         ::-webkit-scrollbar-thumb:hover { background: rgb(2, 2, 2) }
         #a::-webkit-scrollbar-thumb:vertical:active { background: rgb(3, 3, 3) }
         ::-webkit-scrollbar-button:not(:increment):start { height: 4px }
         ::-webkit-scrollbar-track:nth-child(1) { width: 1px }
         .none::-webkit-scrollbar { display: none }
         ::-webkit-scrollbar-thumb::before { width: 1px }",
    );
    let ids = p.tree(&[("div", None, &[("class", "dark")]), ("div", Some(0), &[("id", "a")]), ("p", Some(0), &[("class", "none")])]);
    p.engine.restyle(&p.dom);
    let mut value = |node: usize, part: Pseudo, state: S, name: &str| p.engine.scrollbar_style(&p.dom, ids[node], part, state).and_then(|s| s.value(name));
    let thumb = |state: S| (Pseudo::ScrollbarThumb, state);
    assert_eq!(value(1, Pseudo::Scrollbar, S::VERTICAL, "width").as_deref(), Some("8px"));
    assert_eq!(value(2, Pseudo::Scrollbar, S::VERTICAL, "display").as_deref(), Some("none"));
    for (node, (part, state), background) in [
        (0, thumb(S::VERTICAL), None),
        (0, thumb(S::VERTICAL.with(S::HOVER)), Some("rgb(2, 2, 2)")),
        (1, thumb(S::VERTICAL), Some("rgb(1, 1, 1)")),
        (1, thumb(S::VERTICAL.with(S::HOVER).with(S::ACTIVE)), Some("rgb(3, 3, 3)")),
        (1, thumb(S::HORIZONTAL.with(S::HOVER).with(S::ACTIVE)), Some("rgb(2, 2, 2)")),
        (1, (Pseudo::ScrollbarTrack, S::VERTICAL), None),
    ] {
        assert_eq!(value(node, part, state, "background-color").as_deref(), background, "{node} {state:?}");
    }
    let button = Pseudo::ScrollbarButton;
    assert_eq!(value(0, button, S::START.with(S::DECREMENT), "height").as_deref(), Some("4px"));
    assert_eq!(value(0, button, S::START.with(S::INCREMENT), "height"), None);
    assert_eq!(value(0, button, S::END.with(S::DECREMENT), "height"), None);
    for (selector, supported) in [
        ("::-webkit-scrollbar", true),
        ("::-webkit-scrollbar-thumb:vertical:hover", true),
        ("::-webkit-scrollbar-thumb:focus", false),
        ("div:vertical", false),
        ("::before:vertical", false),
        ("::-webkit-scrollbar-elevator", false),
    ] {
        assert_eq!(p.engine.supports(&format!("selector({selector})")), supported, "{selector}");
    }
}

#[test]
fn elements_whose_scrollbars_may_have_other_styles_are_told() {
    use crate::Restyled;
    let mut p = Page::new();
    p.sheet("#a.on::-webkit-scrollbar { width: 8px } .dark #b::-webkit-scrollbar { width: 9px }");
    let ids = p.tree(&[("div", None, &[]), ("div", Some(0), &[("id", "a")]), ("div", Some(0), &[("id", "b")]), ("div", Some(0), &[])]);
    p.engine.restyle(&p.dom);
    assert_eq!(p.engine.take_restyled(), Restyled::All);
    p.engine.restyle(&p.dom);
    assert_eq!(p.engine.take_restyled(), Restyled::These(Vec::new()));
    p.set_attr(ids[1], "class", Some("on"));
    p.engine.restyle(&p.dom);
    assert_eq!(p.engine.take_restyled(), Restyled::These(vec![ids[1]]));
    p.set_attr(ids[0], "class", Some("dark"));
    p.engine.restyle(&p.dom);
    let Restyled::These(nodes) = p.engine.take_restyled() else { panic!("not all of them") };
    assert!(nodes.contains(&ids[2]), "{nodes:?}");
    p.sheet("p { color: red }");
    p.engine.restyle(&p.dom);
    p.engine.take_restyled();
    // more of them than are listed
    for i in 0..5000 {
        p.set_attr(ids[1], "class", (i % 2 == 0).then_some("on"));
        p.engine.restyle(&p.dom);
    }
    assert_eq!(p.engine.take_restyled(), Restyled::All);
}

#[test]
fn computed_shorthands_name_every_part_like_chrome_s() {
    let none = "rgba(0, 0, 0, 0) none repeat scroll 0% 0% / auto padding-box border-box";
    for (declarations, name, value) in [
        ("", "border", "0px none rgb(0, 0, 0)"),
        ("", "border-inline-end", "0px none rgb(0, 0, 0)"),
        ("border: 1px solid red; border-top-width: 2px", "border", ""),
        ("border-top: 3px dashed red", "border-top", "3px dashed rgb(255, 0, 0)"),
        ("flex-flow: row-reverse", "flex-flow", "row-reverse nowrap"),
        ("", "background", none),
        ("background: none", "background", none),
        (
            "background: linear-gradient(red, blue) 5px 10% / cover no-repeat fixed content-box, red",
            "background",
            "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) no-repeat fixed 5px 10% / cover content-box content-box, \
             rgb(255, 0, 0) none repeat scroll 0% 0% / auto padding-box border-box",
        ),
    ] {
        assert_eq!(computed(declarations, name), value, "{declarations} {name}");
    }
    let block = crate::properties::DeclarationBlock::parse("border: 0 solid; background: none; flex-flow: row");
    let written = ["border", "background", "flex-flow"].map(|name| block.property_value(name));
    assert_eq!(written, ["0px solid", "none", "row"]);
}

#[test]
fn lists_of_different_lengths_repeat_in_a_computed_shorthand() {
    for (declarations, name, value) in [
        ("transition-property: width, height; transition-duration: .2s", "transition", "width 0.2s, height 0.2s"),
        ("transition-property: width; transition-duration: .2s, 1s", "transition", "width 0.2s"),
        ("transition-property: none; transition-duration: .2s, 1s", "transition", "none 0.2s"),
        (
            "transition-property: width, height, top; transition-duration: 1s, 2s; transition-timing-function: linear, ease, ease-in, ease-out",
            "transition",
            "width 1s linear, height 2s, top 1s ease-in",
        ),
        ("animation-name: a, b, c; animation-duration: 1s, 2s", "animation", "1s a, 2s b, 1s c"),
        ("animation-name: none, a; animation-delay: 1s", "animation", "0s 1s, 0s 1s a"),
        ("mask-image: none, none; mask-size: 1px, 2px, 3px", "mask", "0% 0% / 1px auto, 0% 0% / 2px auto"),
        (
            "background-image: none; background-position: 1px 2px, 3px 4px",
            "background",
            "none repeat scroll 1px 2px / auto padding-box border-box, \
             rgba(0, 0, 0, 0) none repeat scroll 3px 4px / auto padding-box border-box",
        ),
    ] {
        assert_eq!(computed(declarations, name), value, "{declarations} {name}");
    }
    let block = crate::properties::DeclarationBlock::parse("transition-property: width, height; transition-duration: 1s");
    assert_eq!(block.property_value("transition"), "");
}

#[test]
fn only_the_user_agent_asks_for_list_boxes() {
    let mut p = Page::new();
    let ua = "select { width: 1px } select:-acss-list-box { width: 2px }";
    p.engine.add_sheet(ua, crate::Origin::UserAgent, "", None).expect("a sheet");
    p.sheet("select:-acss-list-box { width: 3px }");
    let ids = p.tree(&[("select", None, &[]), ("select", Some(0), &[])]);
    p.engine.set_state(ids[1], crate::State::LIST_BOX, true).expect("a state");
    p.engine.restyle(&p.dom);
    assert_eq!([p.value(ids[0], "width"), p.value(ids[1], "width")], ["1px", "2px"]);
}

#[test]
fn what_a_media_element_does_is_told_by_the_host() {
    let mut p = Page::new();
    p.sheet(
        "video:playing { opacity: .1 } video:paused { opacity: .2 } video:seeking { width: 3px } \
         video:buffering { height: 4px } video:muted { order: 5 } video:is(:stalled, :volume-locked) { opacity: .6 }",
    );
    let ids = p.tree(&[("video", None, &[])]);
    let mut seen = |state: crate::State| {
        p.engine.replace_state(ids[0], state).expect("a state");
        p.engine.restyle(&p.dom);
        ["opacity", "width", "height", "order"].map(|name| p.value(ids[0], name)).join(" ")
    };
    assert_eq!(seen(crate::State::empty()), "1 auto auto 0");
    assert_eq!(seen(crate::State::PAUSED.union(crate::State::MUTED)), "0.2 auto auto 5");
    let all = [crate::State::PLAYING, crate::State::SEEKING, crate::State::BUFFERING];
    assert_eq!(seen(all.into_iter().fold(crate::State::empty(), crate::State::union)), "0.1 3px 4px 0");
    for name in [":stalled", ":volume-locked", ":picture-in-picture", ":window-inactive"] {
        assert!(p.engine.supports(&format!("selector({name})")), "{name}");
    }
}
