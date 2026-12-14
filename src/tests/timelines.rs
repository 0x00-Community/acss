use super::Page;
use crate::NodeId;

const SLIDE: &str = "@keyframes slide { from { width: 0px } to { width: 100px } }";

fn page(css: &str) -> (Page, NodeId) {
    let mut p = Page::new();
    p.sheet(&format!("{SLIDE} {css}"));
    let ids = p.tree(&[("div", None, &[])]);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    (p, ids[0])
}

fn at(p: &mut Page, node: NodeId, ms: f64) -> String {
    p.engine.set_time(ms);
    p.value(node, "width")
}

fn events(p: &mut Page) -> Vec<String> {
    p.engine.take_events().into_iter().map(|e| format!("{:?} {}", e.kind, e.name)).collect()
}

#[test]
fn an_animation_without_a_resolvable_timeline_has_no_effect() {
    for timeline in ["none", "scroll()", "scroll(root inline)", "view()", "--missing"] {
        let (mut p, div) = page(&format!("div {{ width: 7px; animation: slide 10s linear both; animation-timeline: {timeline} }}"));
        assert_eq!(at(&mut p, div, 0.0), "7px", "{timeline}");
        assert_eq!(at(&mut p, div, 5000.0), "7px", "{timeline}");
        assert_eq!(at(&mut p, div, 20000.0), "7px", "{timeline}");
        assert!(!p.engine.needs_tick(), "{timeline}: nothing to tick on the document clock");
        assert_eq!(events(&mut p), Vec::<String>::new(), "{timeline}");
    }
}

#[test]
fn an_auto_duration_scroll_animation_does_not_jump_to_its_end() {
    let (mut p, div) = page("div { width: 7px; animation: slide auto linear both; animation-timeline: scroll() }");
    assert_eq!(at(&mut p, div, 1000.0), "7px");
}

#[test]
fn only_the_animations_on_the_document_timeline_run() {
    let (mut p, div) = page(
        "@keyframes tall { from { height: 0px } to { height: 100px } } \
         div { width: 7px; height: 7px; animation: slide 10s linear, tall 10s linear; animation-timeline: scroll(), auto }",
    );
    assert_eq!(at(&mut p, div, 5000.0), "7px");
    assert_eq!(p.value(div, "height"), "50px");
    assert!(p.engine.needs_tick());
}

#[test]
fn moving_a_running_animation_off_the_document_timeline_stops_it() {
    let (mut p, div) = page("div { width: 7px; animation: slide 10s linear both } div.off { animation-timeline: none }");
    assert_eq!(at(&mut p, div, 5000.0), "50px");
    events(&mut p);
    p.set_attr(div, "class", Some("off"));
    assert_eq!(at(&mut p, div, 6000.0), "7px");
    assert!(!p.engine.needs_tick());
    p.set_attr(div, "class", None);
    assert_eq!(at(&mut p, div, 7000.0), "0px", "back on the document timeline it starts again");
}

#[test]
fn timeline_shorthands_and_view_timeline_inset_parse_and_serialize_like_chrome() {
    let cases: &[(&str, &str, &str)] = &[
        ("view-timeline", "--a inline, --b block, --c y", "--a inline, --b, --c y"),
        ("view-timeline", "none block", "none"),
        ("view-timeline", "--table-header block", "--table-header"),
        ("scroll-timeline", "--abc x", "--abc x"),
        ("scroll-timeline", "--inline block", "--inline"),
        ("view-timeline-inset", "1px 1px, 2px 3px", "1px, 2px 3px"),
        ("view-timeline-inset", "auto auto, auto auto", "auto, auto"),
        ("view-timeline-inset", "1px 2em", "1px 20px"),
    ];
    for (property, value, want) in cases {
        let mut p = Page::new();
        p.sheet(&format!("div {{ font-size: 10px; {property}: {value} }}"));
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], property), *want, "{property}: {value}");
    }
    for (property, value) in [
        ("view-timeline", "block none"),
        ("view-timeline", "--abc --abc"),
        ("view-timeline", "--abcd 1px 2px"),
        ("scroll-timeline", "inline --abc"),
        ("view-timeline-inset", "1px 2px auto"),
    ] {
        assert!(!crate::cssom::css_supports_declaration(property, value), "{property}: {value} should be invalid");
    }
}
