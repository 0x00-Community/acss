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
