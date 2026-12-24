use super::{Page, Spec, page_of};
use crate::properties::Affects;
use crate::{Device, NodeId, PageColorSchemes, Surroundings};

const WHITE: &str = "rgb(255, 255, 255)";
const BLACK: &str = "rgb(0, 0, 0)";
const RED: &str = "rgb(255, 0, 0)";
const BLUE: &str = "rgb(0, 0, 255)";

fn device(content: &str, dark: bool) -> Device {
    Device { page_color_schemes: PageColorSchemes::from_meta(content).unwrap(), dark, ..Device::default() }
}

fn is_dark(p: &mut Page, node: NodeId) -> bool {
    p.engine.restyle(&p.dom);
    p.engine.style(node).unwrap().uses_dark_scheme()
}

#[test]
fn a_meta_content_is_a_color_scheme_value() {
    let schemes = |light, dark, only| Some(PageColorSchemes { light, dark, only });
    let cases = [
        ("dark", schemes(false, true, false)),
        (" DARK ", schemes(false, true, false)),
        ("light", schemes(true, false, false)),
        ("light dark", schemes(true, true, false)),
        ("dark light", schemes(true, true, false)),
        ("only dark", schemes(false, true, true)),
        ("light only", schemes(true, false, true)),
        ("sepia dark", schemes(false, true, false)),
        ("sepia", schemes(false, false, false)),
        ("normal", schemes(false, false, false)),
        ("inherit", schemes(false, false, false)),
        ("Initial", schemes(false, false, false)),
        ("", None),
        ("only", None),
        ("dark, light", None),
        ("dark inherit", None),
        ("normal dark", None),
        ("dark;", None),
        ("1", None),
    ];
    for (content, want) in cases {
        assert_eq!(PageColorSchemes::from_meta(content), want, "{content:?}");
    }
}

#[test]
fn normal_means_the_schemes_of_the_page() {
    let css = "
        .branch { color: light-dark(red, blue) }
        .normal { color-scheme: normal; color: CanvasText }
        .light { color-scheme: light }
        .dark { color-scheme: dark }
        .initial { color: initial }
        .image { background-image: light-dark(url(light.png), url(dark.png)) }
    ";
    let spec: &[Spec] = &[
        ("html", None, &[("class", "image")]),
        ("p", Some(0), &[("class", "branch")]),
        ("p", Some(0), &[("class", "light")]),
        ("p", Some(2), &[("class", "normal")]),
        ("p", Some(2), &[("class", "initial")]),
        ("p", Some(2), &[("class", "branch")]),
        ("p", Some(0), &[("class", "dark initial")]),
    ];
    let cases = [
        ("normal", false, false),
        ("normal", true, false),
        ("sepia", true, false),
        ("light", true, false),
        ("only light", true, false),
        ("dark", false, true),
        ("only dark", false, true),
        ("light dark", false, false),
        ("light dark", true, true),
    ];
    let (mut p, ids) = page_of(css, spec);
    for (content, prefers, dark) in cases {
        p.engine.set_device(device(content, prefers));
        let what = format!("{content} prefers dark {prefers}");
        assert_eq!(p.value(ids[0], "color-scheme"), "normal", "{what}");
        assert_eq!(p.value(ids[0], "color"), if dark { WHITE } else { BLACK }, "{what}");
        assert_eq!(p.value(ids[0], "background-image"), if dark { "url(\"dark.png\")" } else { "url(\"light.png\")" }, "{what}");
        assert_eq!(p.value(ids[1], "color"), if dark { BLUE } else { RED }, "{what}");
        assert_eq!(p.value(ids[3], "color"), if dark { WHITE } else { BLACK }, "{what}");
        assert_eq!(p.value(ids[4], "color"), BLACK, "{what}");
        assert_eq!(p.value(ids[5], "color"), RED, "{what}");
        assert_eq!(p.value(ids[6], "color"), WHITE, "{what}");
        let used: Vec<bool> = ids.iter().map(|n| is_dark(&mut p, *n)).collect();
        assert_eq!(used, [dark, dark, false, dark, false, false, true], "{what}");
        assert_eq!(p.engine.media_matches("(prefers-color-scheme: dark)"), prefers, "{what}");
    }
}

#[test]
fn changing_the_schemes_of_the_page_restyles_it() {
    let (mut p, ids) = page_of("p { color: red } b { color: red; color-scheme: light }", &[("html", None, &[]), ("p", Some(0), &[]), ("b", Some(0), &[])]);
    assert!(!is_dark(&mut p, ids[1]));
    p.engine.take_changes();
    assert!(p.engine.set_device(device("dark", false)));
    assert!(is_dark(&mut p, ids[1]));
    let changes: Vec<_> = p.engine.take_changes().0.iter().map(|c| (c.node, c.impact)).collect();
    assert_eq!(changes, [(ids[0], Affects::Repaint), (ids[1], Affects::Repaint)]);
    assert!(!p.engine.set_device(device("dark", false)));
}

#[test]
fn an_element_shown_in_another_document_takes_the_schemes_of_that_page() {
    let (mut p, ids) = page_of("p { color: light-dark(red, blue) }", &[("html", None, &[]), ("p", Some(0), &[])]);
    p.engine.restyle(&p.dom);
    let parent = p.engine.style(ids[0]).unwrap();
    let there = device("dark", false);
    let style = p.engine.style_elsewhere(&p.dom, ids[1], &parent, ids[1], Surroundings { root: None, device: &there }).unwrap();
    assert_eq!(style.value("color").unwrap(), BLUE);
    assert!(style.uses_dark_scheme());
}

#[test]
fn a_device_answers_for_any_color_scheme() {
    let normal = crate::values::ColorScheme::Normal;
    let dark = crate::values::ColorScheme::List { names: vec!["dark".into()], only: false };
    assert!(!Device { dark: true, ..Device::default() }.is_dark(&normal));
    assert!(device("dark", false).is_dark(&normal));
    assert!(device("light", false).is_dark(&dark));
}
