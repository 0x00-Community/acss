use super::{page_of as page, specified};
use crate::properties::DeclarationBlock;

fn computed(property: &str, value: &str) -> String {
    let (mut p, ids) = page(&format!("div {{ {property}: {value} }}"), &[("div", None, &[])]);
    p.value(ids[0], property)
}

#[test]
fn computed_texts_tell_what_the_resolved_ones_hide() {
    let css = "div { border-top-width: 3px; line-height: 1.5; font-size: 20px; padding: 2em; --x: a }";
    let (mut p, ids) = page(css, &[("div", None, &[])]);
    let names = ["border-top-width", "line-height", "animation-duration", "padding", "--x"];
    assert_eq!(names.map(|name| p.value(ids[0], name)), ["0px", "30px", "0s", "40px", "a"]);
    let style = p.engine.style(ids[0]).expect("styled");
    assert_eq!(names.map(|name| style.computed_text(name).unwrap_or_default()), ["3px", "1.5", "auto", "40px", "a"]);
    assert_eq!(style.computed_text("bogus"), None);
}

#[test]
fn references_to_registered_properties_read_their_computed_values() {
    let css = "@property --len { syntax: '<length>'; inherits: true; initial-value: 0px } @property --list { syntax: '<length>#'; inherits: false; initial-value: 0px }
        @property --any { syntax: '*'; inherits: false } @property --twice { syntax: '<length>'; inherits: true; initial-value: 0px }
        div { font-size: 11px; --len: 10em; --a: var(--len); --b: calc(var(--a) + 1px); --list: 10em, calc(10em + 10px); --c: var(--list); --any: var(--b); --twice: calc(var(--a) * 2); --d: 2em }
        p { font-size: 20px; width: var(--a); height: var(--twice); --e: var(--len) var(--d) }";
    let (mut p, ids) = page(css, &[("div", None, &[]), ("p", Some(0), &[])]);
    assert_eq!(
        ["--a", "--b", "--c", "--any", "--twice", "--d"].map(|name| p.value(ids[0], name)),
        ["110px", "calc(110px + 1px)", "110px, 120px", "calc(110px + 1px)", "220px", "2em"]
    );
    assert_eq!(["width", "height", "--e"].map(|name| p.value(ids[1], name)), ["110px", "220px", "110px 2em"]);
}

#[test]
fn webkit_text_security() {
    for (value, expected) in [("none", "none"), ("circle", "circle"), ("disc", "disc"), ("square", "square"), ("DISC", "disc")] {
        assert_eq!(specified("-webkit-text-security", value), expected, "{value}");
        assert_eq!(computed("-webkit-text-security", value), expected, "{value}");
    }
    for bad in ["auto", "disc circle", "1"] {
        assert_eq!(specified("-webkit-text-security", bad), "", "{bad}");
    }
    let (mut p, ids) =
        page("div { -webkit-text-security: square }", &[("html", None, &[]), ("div", Some(0), &[]), ("span", Some(1), &[]), ("p", Some(0), &[])]);
    assert_eq!(p.value(ids[2], "-webkit-text-security"), "square");
    assert_eq!(p.value(ids[3], "-webkit-text-security"), "none");
}

#[test]
fn position_area_specified_values() {
    let cases = [
        ("none", "none"),
        ("center center", "center"),
        ("span-all span-all", "span-all"),
        ("center span-all", "center span-all"),
        ("span-all center", "span-all center"),
        ("left", "left"),
        ("TOP", "top"),
        ("top left", "left top"),
        ("span-x-start top", "span-x-start top"),
        ("left span-all", "left"),
        ("span-all top", "top"),
        ("top center", "center top"),
        ("center left", "left center"),
        ("inline-end block-start", "block-start inline-end"),
        ("center inline-start", "center inline-start"),
        ("inline-start center", "center inline-start"),
        ("self-inline-end span-all", "self-inline-end"),
        ("start start", "start"),
        ("start end", "start end"),
        ("start span-all", "start span-all"),
        ("span-all self-end", "span-all self-end"),
    ];
    for (value, expected) in cases {
        assert_eq!(specified("position-area", value), expected, "{value}");
        assert_eq!(specified("position-area", expected), expected, "round trip of {expected}");
    }
    for bad in [
        "none none",
        "start none",
        "top left top",
        "left right",
        "left left",
        "left inline-start",
        "top block-end",
        "start self-end",
        "block-start self-inline-end",
        "foo",
        "start foobar",
    ] {
        assert_eq!(specified("position-area", bad), "", "{bad}");
    }
}

#[test]
fn position_area_computed_values() {
    let cases = [
        ("none", "none"),
        ("top left", "left top"),
        ("x-start span-all", "x-start"),
        ("block-start inline-end", "start end"),
        ("span-inline-start span-block-start", "span-start"),
        ("self-block-end self-inline-start", "self-end self-start"),
        ("block-start span-all", "block-start"),
        ("block-start center", "start center"),
        ("center inline-end", "center end"),
        ("start span-all", "block-start"),
        ("span-all span-end", "span-inline-end"),
        ("self-start span-all", "self-block-start"),
        ("span-all span-self-end", "span-self-inline-end"),
        ("start center", "start center"),
        ("end", "end"),
        ("center span-all", "center span-all"),
    ];
    for (value, expected) in cases {
        assert_eq!(computed("position-area", value), expected, "{value}");
    }
    let (mut p, ids) = page("div { position-area: top }", &[("html", None, &[]), ("div", Some(0), &[]), ("span", Some(1), &[])]);
    assert_eq!(p.value(ids[2], "position-area"), "none");
}

#[test]
fn position_try_fallbacks_values() {
    let cases = [
        ("none", "none", "none"),
        ("flip-start flip-inline, flip-block", "flip-start flip-inline, flip-block", "flip-start flip-inline, flip-block"),
        ("flip-y flip-start --foo", "--foo flip-y flip-start", "--foo flip-y flip-start"),
        ("--bar flip-x", "--bar flip-x", "--bar flip-x"),
        ("top left", "left top", "left top"),
        ("start start", "start", "start"),
        ("block-start inline-end, --a", "block-start inline-end, --a", "start end, --a"),
        ("span-all start", "span-all start", "inline-start"),
        ("--foo, flip-start, left", "--foo, flip-start, left", "--foo, flip-start, left"),
    ];
    for (value, expected_specified, expected_computed) in cases {
        assert_eq!(specified("position-try-fallbacks", value), expected_specified, "{value}");
        assert_eq!(computed("position-try-fallbacks", value), expected_computed, "{value}");
    }
    for bad in [
        "none, flip-start",
        "flip-block flip-block",
        "--bar flip-block --foo",
        "--foo --bar",
        "flip-inline --bar flip-block",
        "foo",
        "-foo",
        "--",
        "--foo left",
        "left flip-start",
        "--foo, none",
    ] {
        assert_eq!(specified("position-try-fallbacks", bad), "", "{bad}");
    }
    let many = vec!["--a"; crate::limits::POSITION_TRY_FALLBACKS + 1].join(", ");
    assert_eq!(specified("position-try-fallbacks", &many), "", "more items than POSITION_TRY_FALLBACKS");
    let enough = vec!["--a"; crate::limits::POSITION_TRY_FALLBACKS].join(", ");
    assert_eq!(specified("position-try-fallbacks", &enough), enough);
}

#[test]
fn position_try_shorthand() {
    for (value, expected) in [
        ("normal none", "none"),
        ("most-width none", "most-width none"),
        ("normal --foo", "--foo"),
        ("most-block-size flip-inline flip-block, --bar", "most-block-size flip-inline flip-block, --bar"),
    ] {
        assert_eq!(specified("position-try", value), expected, "{value}");
    }
    let block = DeclarationBlock::parse("position-try: most-height --a, flip-x");
    assert_eq!(block.property_value("position-try-order"), "most-height");
    assert_eq!(block.property_value("position-try-fallbacks"), "--a, flip-x");
    assert_eq!(DeclarationBlock::parse("position-try: --a").property_value("position-try-order"), "normal");
    assert_eq!(DeclarationBlock::parse("position-try-fallbacks: --a").property_value("position-try"), "");
    assert_eq!(DeclarationBlock::parse("position-try-fallbacks: --a; position-try-order: normal").css_text(), "position-try: --a;");
    for bad in ["most-width", "none normal", "flip-block most-height", "most-height, flip-start", "normal --foo, most-width --bar"] {
        assert_eq!(specified("position-try", bad), "", "{bad}");
    }
    for (value, expected) in [("normal", "normal"), ("most-inline-size", "most-inline-size")] {
        assert_eq!(computed("position-try-order", value), expected);
    }
    assert_eq!(specified("position-try-order", "normal most-width"), "");
    assert_eq!(computed("position-try", "most-height flip-y, flip-x"), "most-height flip-y, flip-x");
}

#[test]
fn webkit_mask_position_longhands_parse_like_chrome() {
    for (value, expected) in [
        ("10px", "10px"),
        ("left", "left"),
        ("right", "right"),
        ("center", "center"),
        ("right 10px", "right 10px"),
        ("left 10px", "left 10px"),
        ("10px, 20%", "10px, 20%"),
        ("calc(10px + 5%)", "calc(5% + 10px)"),
    ] {
        assert_eq!(specified("-webkit-mask-position-x", value), expected, "{value}");
    }
    for bad in ["x-start", "x-end", "left top", "top", "10"] {
        assert_eq!(specified("-webkit-mask-position-x", bad), "", "{bad}");
    }
    for (value, expected) in [("10px", "10px"), ("top", "top"), ("bottom 5px", "bottom 5px"), ("center", "center")] {
        assert_eq!(specified("-webkit-mask-position-y", value), expected, "{value}");
    }
    for bad in ["y-start", "left"] {
        assert_eq!(specified("-webkit-mask-position-y", bad), "", "{bad}");
    }
    for bad in ["x-start", "x-start y-end", "left 10px top", "1px 2px 3px"] {
        assert_eq!(specified("mask-position", bad), "", "{bad}");
        assert_eq!(specified("mask", bad), "", "{bad}");
    }
}

#[test]
fn mask_position_is_a_shorthand_of_the_webkit_longhands() {
    let cases: &[(&str, &str, &str)] = &[
        ("-webkit-mask-position-x: 10px", "mask-position", ""),
        ("-webkit-mask-position-x: 10px", "-webkit-mask-position-x", "10px"),
        ("-webkit-mask-position-x: 10px; -webkit-mask-position-y: top", "mask-position", "10px top"),
        ("mask-position: 10%", "-webkit-mask-position-x", "10%"),
        ("mask-position: 10%", "-webkit-mask-position-y", "center"),
        ("mask-position: 10%", "mask-position", "10% center"),
        ("mask-position: right 30% top 60px", "-webkit-mask-position-x", "right 30%"),
        ("mask-position: right 30% top 60px", "-webkit-mask-position-y", "top 60px"),
        ("mask-position: bottom left, right 20%", "-webkit-mask-position-x", "left, right"),
        ("mask-position: bottom left, right 20%", "-webkit-mask-position-y", "bottom, 20%"),
        ("mask-position: bottom left, right 20%", "mask-position", "left bottom, right 20%"),
        ("-webkit-mask-position: 1px 2px", "-webkit-mask-position-y", "2px"),
        ("mask-position: 10px 20px; -webkit-mask-position-x: 30px", "mask-position", "30px 20px"),
        ("mask: url(a.png) right 10px bottom 5px", "-webkit-mask-position-x", "right 10px"),
        ("mask: url(a.png) right 10px bottom 5px", "-webkit-mask-position-y", "bottom 5px"),
        ("mask: url(a.png) right 10px bottom 5px", "mask", "url(\"a.png\") right 10px bottom 5px"),
        ("mask: none; -webkit-mask-position-x: right 10px", "mask", "right 10px top 0%"),
        ("mask: none", "mask-position", "0% 0%"),
    ];
    for (style, property, expected) in cases {
        assert_eq!(&DeclarationBlock::parse(style).property_value(property), expected, "{style} -> {property}");
    }
    assert_eq!(DeclarationBlock::parse("-webkit-mask-position-x: 10px").css_text(), "-webkit-mask-position-x: 10px;");
    assert_eq!(DeclarationBlock::parse("-webkit-mask-position-x: 10px; -webkit-mask-position-y: 20px").css_text(), "mask-position: 10px 20px;");
    assert_eq!(DeclarationBlock::parse("mask-position: 10px 20px; -webkit-mask-position-x: 30px").css_text(), "mask-position: 30px 20px;");
}

#[test]
fn webkit_mask_position_computed_values() {
    let read = |css: &str, property: &str| {
        let (mut p, ids) = page(&format!("div {{ {css} }}"), &[("div", None, &[])]);
        p.value(ids[0], property)
    };
    assert_eq!(read("", "-webkit-mask-position-x"), "0%");
    assert_eq!(read("", "-webkit-mask-position-y"), "0%");
    assert_eq!(read("", "mask-position"), "0% 0%");
    let css = "mask-position: right 10px bottom 5px, center";
    assert_eq!(read(css, "-webkit-mask-position-x"), "calc(100% - 10px), 50%");
    assert_eq!(read(css, "-webkit-mask-position-y"), "calc(100% - 5px), 50%");
    assert_eq!(read(css, "mask-position"), "calc(100% - 10px) calc(100% - 5px), 50% 50%");
    assert_eq!(read("font-size: 10px; -webkit-mask-position-x: 2em", "-webkit-mask-position-x"), "20px");
    let (mut p, ids) = page("#t { mask-position: 10px 20px } #t.b { -webkit-mask-position-x: 30px }", &[("div", None, &[("id", "t"), ("class", "b")])]);
    assert_eq!(p.value(ids[0], "mask-position"), "30px 20px");
    assert_eq!(p.value(ids[0], "-webkit-mask-position-x"), "30px");
    assert_eq!(p.value(ids[0], "-webkit-mask-position-y"), "20px");
}

#[test]
fn webkit_border_image_forces_fill_on_a_given_slice() {
    for (value, expected) in [
        ("none", "none"),
        ("url(a.png)", "url(\"a.png\")"),
        ("url(a.png) 10", "url(\"a.png\") 10 fill"),
        ("10", "10 fill"),
        ("stretch", "none"),
        ("url(a.png) 10 fill", "url(\"a.png\") 10 fill"),
        ("fill 10 url(a.png)", "url(\"a.png\") 10 fill"),
        ("url(a.png) 10 / 5px / 2px", "url(\"a.png\") 10 fill / 5px / 2px"),
        ("url(a.png) 10 round space", "url(\"a.png\") 10 fill round space"),
        ("repeat url(a.png) 30% 10", "url(\"a.png\") 30% 10 fill repeat"),
        ("url(a.png) 10 20 30 40 / 1px 2px 3px 4px / 1 2 3 4 stretch round", "url(\"a.png\") 10 20 30 40 fill / 1px 2px 3px 4px / 1 2 3 4 stretch round"),
    ] {
        assert_eq!(specified("-webkit-border-image", value), expected, "{value}");
    }
    assert_eq!(specified("-webkit-border-image", "1 2 3 4 5"), "");
    let block = DeclarationBlock::parse("-webkit-border-image: url(a.png) 10 20 stretch");
    assert_eq!(block.property_value("border-image-slice"), "10 20 fill");
    assert_eq!(block.property_value("border-image-source"), "url(\"a.png\")");
    assert_eq!(block.css_text(), "border-image: url(\"a.png\") 10 20 fill;");
    assert_eq!(DeclarationBlock::parse("-webkit-border-image: url(a.png)").property_value("border-image-slice"), "100%");
    assert_eq!(DeclarationBlock::parse("border-image: url(a.png) 10").property_value("border-image-slice"), "10");
}

#[test]
fn webkit_border_image_computed_values() {
    let read = |css: &str, property: &str| {
        let (mut p, ids) = page(&format!("div {{ {css} }}"), &[("div", None, &[])]);
        p.value(ids[0], property)
    };
    assert_eq!(read("", "-webkit-border-image"), "none");
    assert_eq!(read("border-image: url(a.png) 10", "-webkit-border-image"), "url(\"a.png\") 10 / 1 / 0 stretch");
    assert_eq!(read("-webkit-border-image: url(a.png) 10", "-webkit-border-image"), "url(\"a.png\") 10 fill / 1 / 0 stretch");
    assert_eq!(read("-webkit-border-image: url(a.png) 10", "border-image-slice"), "10 fill");
    assert_eq!(
        read("-webkit-border-image: url(a.png) 10 / 5px 2 / 3px round space", "-webkit-border-image"),
        "url(\"a.png\") 10 fill / 5px 2 / 3px round space"
    );
    assert_eq!(read("border: 1px solid; -webkit-border-image: url(a.png) 10 / 5px", "border-top-width"), "1px");
    assert_eq!(read("border: 1px solid; -webkit-border-image: none 10 / 5px", "-webkit-border-image"), "none");
    assert_eq!(read("border: 1px solid; -webkit-border-image: none 10 / 5px", "border-image-slice"), "10 fill");
    assert_eq!(read("-webkit-border-image: url(a.png) 10; border-image-slice: 5", "-webkit-border-image"), "url(\"a.png\") 5 / 1 / 0 stretch");
    assert_eq!(read("border-image-slice: 5; -webkit-border-image: url(a.png) 10", "-webkit-border-image"), "url(\"a.png\") 10 fill / 1 / 0 stretch");
    assert_eq!(read("-webkit-border-image: url(a.png) 10 / 5px; border: 1px solid", "-webkit-border-image"), "none");
    assert_eq!(read("-webkit-border-image: url(a.png) 10 / 5px; border-top: 1px solid", "border-image-slice"), "10 fill");
    assert_eq!(
        read("-webkit-border-image: linear-gradient(red, blue) 10%", "-webkit-border-image"),
        "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 10% fill / 1 / 0 stretch"
    );
}

#[test]
fn new_properties_animate_as_their_tables_say() {
    use crate::{Composite, Driver, Keyframe, Sample};
    let (mut p, ids) = page("", &[("div", None, &[])]);
    let mut sample = |property: &str, from: &str, to: &str, progress: f64, read: &str| {
        let s = Sample {
            property: property.into(),
            from: Keyframe::Value(from.into()),
            from_composite: Composite::Replace,
            to: Keyframe::Value(to.into()),
            to_composite: Composite::Replace,
            driver: Driver::CssAnimation,
            progress,
        };
        p.engine.sample_animation(&p.dom, ids[0], &s, read).unwrap()
    };
    assert_eq!(sample("-webkit-mask-position-x", "10px", "30px", 0.5, "-webkit-mask-position-x"), "20px");
    assert_eq!(sample("-webkit-mask-position-x", "10px, 0%", "30px", 0.25, "-webkit-mask-position-x"), "15px, calc(0% + 7.5px)");
    assert_eq!(sample("mask-position", "0px 0px", "20px 40px", 0.5, "mask-position"), "10px 20px");
    assert_eq!(sample("-webkit-text-security", "disc", "square", 0.4, "-webkit-text-security"), "disc");
    assert_eq!(sample("-webkit-text-security", "disc", "square", 0.6, "-webkit-text-security"), "square");
    assert_eq!(sample("position-area", "top", "left", 0.6, "position-area"), "left");
    assert_eq!(sample("position-try", "--a", "most-width flip-x", 0.4, "position-try"), "--a");
    assert_eq!(sample("-webkit-border-image", "url(a.png) 10", "url(b.png) 30", 0.5, "border-image-slice"), "20 fill");
}

#[test]
fn anchor_functions_parse_where_the_spec_allows_them() {
    let cases = [
        ("left", "anchor(--foo top, 10px)", "anchor(--foo top, 10px)"),
        ("left", "anchor(top --foo)", "anchor(--foo top)"),
        ("left", "anchor(50%)", "anchor(50%)"),
        ("left", "anchor(min(50%, 100%))", "anchor(calc(50%))"),
        ("left", "anchor(inside, anchor(--bar left, calc(50% + 1px)))", "anchor(inside, anchor(--bar left, calc(50% + 1px)))"),
        ("top", "calc(anchor(--foo left, 1px) + 10%)", "calc(10% + anchor(--foo left, 1px))"),
        ("top", "calc((anchor(--foo top) + anchor(--bar bottom)) / 2)", "calc(0.5 * (anchor(--foo top) + anchor(--bar bottom)))"),
        ("top", "calc(anchor(--foo left, 0))", "anchor(--foo left, 0px)"),
        ("width", "anchor-size()", "anchor-size()"),
        ("width", "anchor-size(10px)", "anchor-size(10px)"),
        ("width", "anchor-size(width --foo, 50%)", "anchor-size(--foo width, 50%)"),
        ("max-height", "anchor-size(self-block)", "anchor-size(self-block)"),
        ("margin-left", "anchor-size(--foo inline)", "anchor-size(--foo inline)"),
        ("inset-block-start", "anchor-size(height)", "anchor-size(height)"),
    ];
    for (property, value, expected) in cases {
        assert_eq!(specified(property, value), expected, "{property}: {value}");
    }
    for (property, value) in [
        ("width", "anchor(--foo top)"),
        ("margin-left", "anchor(top)"),
        ("padding-left", "anchor-size(width)"),
        ("text-underline-offset", "anchor-size(width)"),
        ("left", "anchor(--foo)"),
        ("left", "anchor(foo top)"),
        ("width", "anchor-size(width, calc(0))"),
        ("left", "anchor(left, 1)"),
        ("width", "anchor-size(top)"),
        ("left", "anchor(width)"),
    ] {
        assert_eq!(specified(property, value), "", "{property}: {value}");
    }
    assert_eq!(specified("inset", "anchor(--a top, 1px)"), "anchor(--a top, 1px)");
    assert_eq!(specified("margin", "anchor-size(width) 2px"), "anchor-size(width) 2px");
}

#[test]
fn anchor_functions_without_an_anchor_use_their_fallback_or_unset() {
    assert_eq!(computed("left", "anchor(--a top, 10px)"), "10px");
    assert_eq!(computed("left", "anchor(--a top, anchor(--b bottom, 3px))"), "3px");
    assert_eq!(computed("width", "calc(anchor-size(width, 20px) + 5px)"), "25px");
    assert_eq!(computed("width", "anchor-size(width)"), "auto");
    assert_eq!(computed("margin-left", "anchor-size(--a width)"), "0px");
    assert_eq!(computed("left", "anchor(--a top, anchor(--b bottom))"), "auto");
    let (mut p, ids) = page("div { width: 7px } div.x { width: anchor-size(height) }", &[("div", None, &[("class", "x")])]);
    assert_eq!(p.value(ids[0], "width"), "auto");
}

#[test]
fn a_host_environment_variable_restyles_only_what_reads_env() {
    let (mut p, ids) = page(
        "p { padding-top: env(titlebar-area-height, 5px) } q { width: 10px } span { --h: env(titlebar-area-height) } span { height: var(--h) }",
        &[("div", None, &[]), ("p", Some(0), &[]), ("q", Some(0), &[]), ("span", Some(0), &[])],
    );
    assert_eq!(p.value(ids[1], "padding-top"), "5px", "the fallback until the host gives a value");
    let before = p.engine.restyle_stats();
    assert!(p.engine.set_environment("titlebar-area-height", Some("33px")));
    assert_eq!(p.value(ids[1], "padding-top"), "33px");
    assert_eq!(p.value(ids[3], "height"), "33px");
    let after = p.engine.restyle_stats();
    assert_eq!(after.full, before.full, "not a full restyle");
    assert_eq!(after.elements - before.elements, 2, "only the elements that read env()");
    assert!(p.engine.set_environment("titlebar-area-height", None));
    assert_eq!(p.value(ids[1], "padding-top"), "5px", "the fallback again once the host withdraws it");
    assert_eq!(p.value(ids[3], "height"), "auto");
    assert_eq!(p.value(ids[2], "width"), "10px");
    let withdrawn = p.engine.restyle_stats();
    assert_eq!(withdrawn.full, after.full);
    assert_eq!(withdrawn.elements - after.elements, 2);
}
