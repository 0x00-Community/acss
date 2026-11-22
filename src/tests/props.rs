use super::{Page, Spec};
use crate::NodeId;
use crate::properties::DeclarationBlock;

fn page(css: &str, spec: &[Spec]) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(spec);
    (p, ids)
}

fn specified(property: &str, value: &str) -> String {
    let mut block = DeclarationBlock::default();
    block.set_property(property, value, "");
    block.property_value(property)
}

fn computed(property: &str, value: &str) -> String {
    let (mut p, ids) = page(&format!("div {{ {property}: {value} }}"), &[("div", None, &[])]);
    p.value(ids[0], property)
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
