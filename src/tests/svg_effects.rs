use super::Page;
use crate::{Keyframe, NodeId, SvgEffect};

fn value(text: &str) -> Keyframe {
    match text {
        "" => Keyframe::Neutral,
        text => Keyframe::Value(text.into()),
    }
}

fn effect(property: &str, (from, to): (&str, &str), progress: f64) -> SvgEffect {
    SvgEffect { property: property.into(), from: value(from), to: value(to), progress, additive: false, repeats: None }
}

fn page(css: &str) -> (Page, NodeId, NodeId) {
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(&[("g", None, &[]), ("rect", Some(0), &[])]);
    (p, ids[0], ids[1])
}

#[test]
fn they_go_over_the_style_of_the_page_and_under_what_is_important_or_animated() {
    let (mut p, g, rect) = page(
        "g { fill: lime; opacity: 0.5 !important; stroke-width: 3 } g { animation: a 1s infinite }
         @keyframes a { from, to { stroke-width: 9 } }",
    );
    p.engine.set_inline_style(g, Some("fill: white")).unwrap();
    assert!(
        p.engine.set_svg_effects(g, vec![effect("fill", ("red", "blue"), 0.5), effect("opacity", ("0", "1"), 0.1), effect("stroke-width", ("1", "2"), 0.5)],)
    );
    assert_eq!(p.value(g, "fill"), "rgb(128, 0, 128)");
    assert_eq!(p.value(rect, "fill"), "rgb(128, 0, 128)", "it is inherited");
    assert_eq!(p.value(g, "opacity"), "0.5");
    assert_eq!(p.value(g, "stroke-width"), "9px");
    let same = vec![effect("fill", ("red", "blue"), 0.5), effect("opacity", ("0", "1"), 0.1), effect("stroke-width", ("1", "2"), 0.5)];
    assert!(!p.engine.set_svg_effects(g, same), "nothing is new");
    assert!(p.engine.set_svg_effects(g, Vec::new()));
    assert_eq!(p.value(g, "fill"), "rgb(255, 255, 255)");
    assert_eq!(p.value(g, "stroke-width"), "9px");
}

#[test]
fn they_add_to_what_is_below_and_gather_with_each_repeat() {
    let (mut p, g, _) = page("g { stroke-width: 10; stroke: rgb(10, 20, 30) }");
    let by = |property: &str, by: &str, progress: f64| SvgEffect { additive: true, ..effect(property, ("", by), progress) };
    let mut width = |effects: Vec<SvgEffect>| {
        p.engine.set_svg_effects(g, effects);
        p.value(g, "stroke-width")
    };
    assert_eq!(width(vec![by("stroke-width", "4", 0.5)]), "12px");
    assert_eq!(width(vec![by("stroke-width", "4", 0.5), by("stroke-width", "2px", 1.0)]), "14px", "one over the other");
    assert_eq!(width(vec![effect("stroke-width", ("", "20"), 0.5)]), "15px", "from what is there");
    let repeated = |additive| SvgEffect { additive, repeats: Some(("4".into(), 2)), ..effect("stroke-width", ("0", "4"), 0.25) };
    assert_eq!(width(vec![repeated(false)]), "9px");
    assert_eq!(width(vec![repeated(true)]), "19px");
    let often = SvgEffect { repeats: Some(("4".into(), 1000)), ..effect("stroke-width", ("0", "4"), 0.25) };
    assert_eq!(width(vec![often]), "4001px");
    p.engine.set_svg_effects(g, vec![by("stroke", "rgb(100, 100, 100)", 0.5)]);
    assert_eq!(p.value(g, "stroke"), "rgb(60, 70, 80)");
    p.engine.set_svg_effects(g, vec![effect("stroke", ("transparent", "red"), 0.5)]);
    assert_eq!(p.value(g, "stroke"), "rgba(128, 0, 0, 0.5)", "a color goes there without its opacity");
}

#[test]
fn they_follow_the_style_they_are_on() {
    let (mut p, g, _) = page("g { color: red; font-size: 10px; stroke-width: 1 }");
    p.engine.set_svg_effects(g, vec![effect("fill", ("currentcolor", "currentcolor"), 0.0), effect("stroke-width", ("1em", "3em"), 0.5)]);
    assert_eq!(p.value(g, "fill"), "rgb(255, 0, 0)");
    assert_eq!(p.value(g, "stroke-width"), "20px");
    p.engine.set_inline_style(g, Some("color: blue; font-size: 20px")).unwrap();
    assert_eq!(p.value(g, "fill"), "rgb(0, 0, 255)");
    assert_eq!(p.value(g, "stroke-width"), "40px");
    p.engine.set_svg_effects(g, vec![effect("fill", ("no color", "red"), 0.5), effect("display", ("none", "none"), 0.0)]);
    assert_eq!(p.value(g, "fill"), "rgb(0, 0, 0)", "a value that is none does nothing");
    assert_eq!(p.value(g, "display"), "none");
    p.engine.set_svg_effects(g, Vec::new());
    assert_eq!(p.value(g, "display"), "block", "it is the root");
}

#[test]
fn many_of_them_on_one_property_stay_small() {
    let (mut p, g, _) = page("g { color: red; fill: currentcolor; opacity: 0.5 }");
    let half = |property: &str, to: &str| SvgEffect { additive: true, ..effect(property, ("", to), 0.5) };
    let start = std::time::Instant::now();
    let mut effects: Vec<SvgEffect> = (0..250).map(|i| effect("fill", ("", ["currentcolor", "blue"][i % 2]), 0.5)).collect();
    effects.push(half("opacity", "0.1"));
    p.engine.set_svg_effects(g, effects);
    assert!(p.value(g, "fill").starts_with("rgb("));
    let repeated = |i: u32| SvgEffect { repeats: Some(("1px".into(), u32::MAX - i)), ..effect("stroke-width", ("0", "1"), 0.5) };
    p.engine.set_svg_effects(g, (0..100_000).map(repeated).collect());
    p.value(g, "stroke-width");
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn they_are_on_what_is_not_displayed_and_on_copies_of_it() {
    let (mut p, g, rect) = page("g { display: none; stroke: lime } rect { stroke-width: 1em }");
    p.engine.set_svg_effects(
        rect,
        vec![effect("fill", ("red", "blue"), 1.0), effect("stroke", ("inherit", "red"), 0.0), effect("stroke-width", ("2em", "0"), 0.0)],
    );
    assert_eq!(p.value(rect, "fill"), "rgb(0, 0, 255)");
    assert_eq!(p.value(rect, "stroke"), "rgb(0, 255, 0)");
    let parent = p.engine.style_of_undisplayed(&p.dom, g).unwrap();
    let copy = p.engine.style_under(&p.dom, rect, &parent, g).unwrap();
    assert_eq!(copy.value("fill").as_deref(), Some("rgb(0, 0, 255)"));
    assert_eq!(copy.value("stroke-width").as_deref(), Some("32px"));
}
