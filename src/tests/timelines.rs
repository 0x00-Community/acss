use super::Page;
use crate::NodeId;

const SLIDE: &str = "* { display: block } @keyframes slide { from { width: 0px } to { width: 100px } }";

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
    for timeline in ["scroll()", "scroll(root inline)", "view()", "--missing"] {
        let (mut p, div) = page(&format!("div {{ width: 7px; animation: slide 10s linear both; animation-timeline: {timeline} }}"));
        assert_eq!(at(&mut p, div, 0.0), "7px", "{timeline}");
        assert_eq!(at(&mut p, div, 5000.0), "7px", "{timeline}");
        assert_eq!(at(&mut p, div, 20000.0), "7px", "{timeline}");
        assert!(!p.engine.needs_tick(), "{timeline}: nothing to tick on the document clock");
        assert_eq!(events(&mut p), Vec::<String>::new(), "{timeline}");
    }
}

#[test]
fn an_animation_that_never_had_a_timeline_stands_at_its_beginning() {
    for (timeline, width) in [("none", "0px"), ("--missing", "7px"), ("scroll()", "7px"), ("view()", "7px")] {
        let (mut p, div) = page(&format!("div {{ width: 7px; animation: slide 10s linear; animation-timeline: {timeline} }}"));
        assert_eq!(sampled(&mut p, div, "width"), width, "{timeline}");
        assert_eq!(at(&mut p, div, 5000.0), width, "{timeline}");
        assert_eq!(events(&mut p), Vec::<String>::new(), "{timeline}");
        assert!(!p.engine.timelines_changed(&p.dom), "{timeline}: nothing more to compute");
    }
    let (mut p, div) = page("div { width: 7px; animation: slide 10s linear } div.off { animation-timeline: none }");
    assert_eq!(at(&mut p, div, 5000.0), "50px");
    p.set_attr(div, "class", Some("off"));
    assert_eq!(sampled(&mut p, div, "width"), "7px", "one that had a timeline has no time without it");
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
        ("view-timeline", "--abcd 1px 2px inline", "--abcd inline 1px 2px"),
        ("view-timeline", "--abcd block 1px 1px", "--abcd 1px"),
        ("view-timeline", "--abcd auto auto block", "--abcd"),
        ("view-timeline", "--a 1px 2em, --b", "--a 1px 20px, --b"),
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
        ("view-timeline", "--abc red red"),
        ("view-timeline", "--abc 1px block 2px"),
        ("view-timeline", "auto"),
        ("scroll-timeline", "--abc 1px"),
        ("scroll-timeline", "inline --abc"),
        ("view-timeline-inset", "1px 2px auto"),
    ] {
        assert!(!crate::cssom::css_supports_declaration(property, value), "{property}: {value} should be invalid");
    }
    let mut p = Page::new();
    p.sheet("div { view-timeline: --a 1px inline, --b auto 3px }");
    let ids = p.tree(&[("div", None, &[])]);
    assert_eq!(p.value(ids[0], "view-timeline-name"), "--a, --b");
    assert_eq!(p.value(ids[0], "view-timeline-axis"), "inline, block");
    assert_eq!(p.value(ids[0], "view-timeline-inset"), "1px, auto 3px", "the shorthand sets the inset too");
}

fn geometry(p: &mut Page, node: NodeId, offset: [f32; 2], max: [f32; 2], port: [f32; 2]) {
    p.dom.scrolls.insert(node.as_u64(), crate::ScrollGeometry { offset, max, port });
}

fn scroll_to(p: &mut Page, node: NodeId, offset: [f32; 2]) {
    if let Some(g) = p.dom.scrolls.get_mut(&node.as_u64()) {
        g.offset = offset;
    }
}

fn sampled(p: &mut Page, node: NodeId, property: &str) -> String {
    p.engine.restyle(&p.dom);
    p.engine.timelines_changed(&p.dom);
    p.value(node, property)
}

fn document(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(&format!("{SLIDE} {css}"));
    let ids = p.tree(&[("html", None, &[]), ("body", Some(0), &[]), ("div", Some(1), &[("id", "scroller")]), ("div", Some(2), &[("id", "target")])]);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    (p, ids)
}

#[test]
fn a_root_scroll_timeline_follows_the_scroll_position() {
    let (mut p, ids) = document("#target { width: 7px; animation: slide linear; animation-timeline: scroll(root) }");
    let (html, target) = (ids[0], ids[3]);
    assert_eq!(p.value(target, "width"), "7px", "no geometry yet: the timeline is inactive");
    geometry(&mut p, html, [0.0, 250.0], [0.0, 1000.0], [800.0, 600.0]);
    assert!(p.engine.timelines_changed(&p.dom));
    assert_eq!(p.value(target, "width"), "25px");
    assert!(!p.engine.timelines_changed(&p.dom), "the same position changes nothing");
    scroll_to(&mut p, html, [0.0, 500.0]);
    assert_eq!(sampled(&mut p, target, "width"), "50px");
    assert!(!p.engine.needs_tick(), "a scroll-driven animation needs no frames of the document clock");
    p.engine.set_time(4000.0);
    assert_eq!(p.value(target, "width"), "50px", "the document clock does not move it");
}

#[test]
fn time_based_durations_and_delays_become_proportions_of_the_range() {
    let cases = [
        ("10s linear 10s", 750.0, "50px"),
        ("10s linear 10s", 250.0, "7px"),
        ("10s linear 10s both", 250.0, "0px"),
        ("10s linear -5s", 200.0, "60px"),
        ("10s linear 2", 250.0, "50px"),
        ("auto linear 2", 750.0, "50px"),
        ("10s linear infinite both", 500.0, "100px"),
    ];
    for (animation, offset, want) in cases {
        let (mut p, ids) = document(&format!("#target {{ width: 7px; animation: slide {animation}; animation-timeline: scroll(root) }}"));
        geometry(&mut p, ids[0], [0.0, offset], [0.0, 1000.0], [800.0, 600.0]);
        assert_eq!(sampled(&mut p, ids[3], "width"), want, "{animation} at {offset}");
    }
}

#[test]
fn a_scroller_that_cannot_scroll_gives_an_inactive_timeline() {
    let (mut p, ids) = document("#scroller { overflow: auto } #target { width: 7px; animation: slide linear both; animation-timeline: scroll() }");
    geometry(&mut p, ids[2], [0.0, 0.0], [0.0, 0.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px");
    geometry(&mut p, ids[2], [0.0, 30.0], [0.0, 60.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "50px");
}

#[test]
fn scroll_nearest_follows_the_containing_block_chain() {
    let (mut p, ids) =
        document("#scroller { overflow: auto } #target { position: absolute; width: 7px; animation: slide linear both; animation-timeline: scroll(nearest) }");
    geometry(&mut p, ids[2], [0.0, 10.0], [0.0, 100.0], [100.0, 100.0]);
    geometry(&mut p, ids[0], [0.0, 400.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "40px", "the scroller is not positioned, so the root scrolls the absolute box");
    p.sheet("#scroller { position: relative }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "10px");
}

#[test]
fn the_body_is_not_a_scroller_when_its_overflow_goes_to_the_viewport() {
    let (mut p, ids) = document("body { overflow: auto } #target { width: 7px; animation: slide linear both; animation-timeline: scroll() }");
    geometry(&mut p, ids[1], [0.0, 10.0], [0.0, 100.0], [100.0, 100.0]);
    geometry(&mut p, ids[0], [0.0, 300.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "30px");
    p.sheet("html { overflow: hidden }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "10px", "with the root's own overflow set the body keeps its overflow");
}

#[test]
fn a_named_scroll_timeline_is_found_on_an_ancestor() {
    let (mut p, ids) =
        document("#scroller { overflow: auto; scroll-timeline: --list x } #target { width: 7px; animation: slide linear both; animation-timeline: --list }");
    geometry(&mut p, ids[2], [20.0, 70.0], [80.0, 100.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "25px");
}

#[test]
fn a_scroll_timeline_wins_over_a_view_timeline_of_the_same_name() {
    let (mut p, ids) = document(
        "#scroller { overflow: auto; scroll-timeline: --t; view-timeline: --t } #target { width: 7px; animation: slide linear both; animation-timeline: --t }",
    );
    geometry(&mut p, ids[2], [0.0, 70.0], [0.0, 100.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "70px");
}

#[test]
fn timeline_scope_lets_a_sibling_use_a_descendants_timeline() {
    let mut p = Page::new();
    p.sheet(&format!(
        "{SLIDE} #parent {{ timeline-scope: --side }} #scroller, .twin {{ overflow: auto; scroll-timeline: --side }} \
         #target {{ width: 7px; animation: slide linear both; animation-timeline: --side }}"
    ));
    let ids =
        p.tree(&[("html", None, &[]), ("body", Some(0), &[("id", "parent")]), ("div", Some(1), &[("id", "scroller")]), ("div", Some(1), &[("id", "target")])]);
    geometry(&mut p, ids[2], [0.0, 60.0], [0.0, 100.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "60px");
    let twin = p.element("div");
    p.set_attr(twin, "class", Some("twin"));
    p.append(ids[1], twin);
    assert_eq!(p.value(twin, "scroll-timeline-name"), "--side");
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px", "the last of two that declare the name counts, which has nothing to scroll");
    p.drop_subtree(twin);
    p.sheet("#parent { timeline-scope: none }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "60px", "without a scope the name is known to all of the document");
}

#[test]
fn view_timelines_cover_the_subject_crossing_the_scrollport() {
    let cases = [
        ("normal", 475.0, "50px"),
        ("normal", 400.0, "0px"),
        ("entry", 425.0, "50px"),
        ("exit", 525.0, "50px"),
        ("contain", 475.0, "50px"),
        ("exit-crossing", 510.0, "20px"),
        ("entry-crossing", 410.0, "20px"),
        ("cover 20% cover 60%", 460.0, "50px"),
        ("entry 50% exit 50%", 475.0, "50px"),
        ("100px 120px", 510.0, "50px"),
    ];
    for (range, offset, want) in cases {
        let (mut p, ids) = document(&format!(
            "#scroller {{ overflow: auto }} #target {{ width: 7px; animation: slide linear both; animation-timeline: view(); animation-range: {range} }}"
        ));
        geometry(&mut p, ids[2], [0.0, offset], [0.0, 900.0], [100.0, 100.0]);
        p.dom.boxes.insert((ids[3].as_u64(), ids[2].as_u64()), [0.0, 500.0, 100.0, 50.0]);
        assert_eq!(sampled(&mut p, ids[3], "width"), want, "{range} at {offset}");
    }
}

#[test]
fn view_timeline_insets_shrink_the_scrollport() {
    let cases = [("view(10px 20px)", 480.0, "50px"), ("view(block auto)", 480.0, "50px"), ("view(20%)", 475.0, "50px")];
    for (timeline, offset, want) in cases {
        let (mut p, ids) = document(&format!(
            "#scroller {{ overflow: auto; scroll-padding: 5px 0 15px }} #target {{ width: 7px; animation: slide linear both; animation-timeline: {timeline} }}"
        ));
        geometry(&mut p, ids[2], [0.0, offset], [0.0, 900.0], [100.0, 100.0]);
        p.dom.boxes.insert((ids[3].as_u64(), ids[2].as_u64()), [0.0, 500.0, 100.0, 50.0]);
        assert_eq!(sampled(&mut p, ids[3], "width"), want, "{timeline} at {offset}");
    }
}

#[test]
fn the_inline_axis_of_a_right_to_left_scroller_starts_at_the_right() {
    let (mut p, ids) =
        document("#scroller { overflow: auto; direction: rtl } #target { width: 7px; animation: slide linear both; animation-timeline: scroll(inline) }");
    geometry(&mut p, ids[2], [75.0, 0.0], [100.0, 0.0], [100.0, 100.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "25px");
}

#[test]
fn a_paused_scroll_driven_animation_holds_its_progress() {
    let (mut p, ids) =
        document("#target { width: 7px; animation: slide linear both; animation-timeline: scroll(root) } #target.paused { animation-play-state: paused }");
    geometry(&mut p, ids[0], [0.0, 300.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "30px");
    p.set_attr(ids[3], "class", Some("paused"));
    scroll_to(&mut p, ids[0], [0.0, 900.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "30px");
    p.set_attr(ids[3], "class", None);
    assert_eq!(sampled(&mut p, ids[3], "width"), "90px");
}

#[test]
fn scroll_driven_animations_fire_start_and_end_events() {
    let (mut p, ids) = document("#target { width: 7px; animation: slide 10s linear 10s; animation-timeline: scroll(root) }");
    geometry(&mut p, ids[0], [0.0, 100.0], [0.0, 1000.0], [800.0, 600.0]);
    sampled(&mut p, ids[3], "width");
    assert_eq!(events(&mut p), Vec::<String>::new(), "before the delay");
    scroll_to(&mut p, ids[0], [0.0, 600.0]);
    sampled(&mut p, ids[3], "width");
    assert_eq!(events(&mut p), vec!["AnimationStart slide"]);
    scroll_to(&mut p, ids[0], [0.0, 1000.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "100px");
    assert_eq!(events(&mut p), Vec::<String>::new(), "at the end of the timeline the animation is still active");
    p.sheet("#target { animation-range: normal 80% }");
    sampled(&mut p, ids[3], "width");
    assert_eq!(events(&mut p), vec!["AnimationEnd slide"]);
}

#[test]
fn at_the_end_of_the_timeline_an_animation_without_fill_shows_its_last_frame() {
    let (mut p, ids) = document("#target { width: 7px; animation: slide linear; animation-timeline: scroll(root) }");
    geometry(&mut p, ids[0], [0.0, 1000.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "100px");
    p.sheet("#target { animation-range: normal 90% }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px", "a range that ends before the timeline does is over");
}

#[test]
fn an_animation_that_goes_back_to_the_document_timeline_goes_on_from_where_it_is() {
    let (mut p, ids) =
        document("#target { width: 7px; animation: slide 10s linear both; animation-timeline: scroll(root) } #target.doc { animation-timeline: auto }");
    geometry(&mut p, ids[0], [0.0, 800.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "80px");
    p.engine.set_time(1000.0);
    p.set_attr(ids[3], "class", Some("doc"));
    assert_eq!(p.value(ids[3], "width"), "80px");
    assert!(p.engine.needs_tick());
    p.engine.set_time(2000.0);
    assert_eq!(p.value(ids[3], "width"), "90px");
}

#[test]
fn a_paused_animation_keeps_its_progress_when_its_timeline_changes() {
    let css = "#target { width: 7px; animation: slide 10s linear -2s both paused } #target.scroll { animation-timeline: scroll(root) }";
    let (mut p, ids) = document(css);
    geometry(&mut p, ids[0], [0.0, 800.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(p.value(ids[3], "width"), "20px");
    p.set_attr(ids[3], "class", Some("scroll"));
    let width = sampled(&mut p, ids[3], "width");
    assert_eq!(width, "20px");
    p.set_attr(ids[3], "class", None);
    p.engine.set_time(3000.0);
    assert_eq!(p.value(ids[3], "width"), "20px");
}

#[test]
fn a_view_timeline_takes_in_how_its_subject_sticks() {
    let at = |rooms: Vec<crate::StickyRoom>, range: &str| {
        let (mut p, ids) = document("#scroller { overflow: scroll } #target { width: 7px; animation: slide linear both; animation-timeline: view() }");
        p.sheet(&format!("#target {{ animation-range: {range} }}"));
        geometry(&mut p, ids[2], [0.0, 0.0], [0.0, 2000.0], [100.0, 500.0]);
        p.dom.boxes.insert((ids[3].as_u64(), ids[2].as_u64()), [0.0, 700.0, 100.0, 100.0]);
        p.dom.sticky.insert(ids[3].as_u64(), rooms);
        let mut widths = Vec::new();
        for offset in [100.0, 200.0, 300.0, 500.0, 700.0, 900.0] {
            scroll_to(&mut p, ids[2], [0.0, offset]);
            widths.push(sampled(&mut p, ids[3], "width"));
        }
        widths.join(" ")
    };
    let room = |until, back, from, on| vec![crate::StickyRoom { until, back, from, on }];
    assert_eq!(at(Vec::new(), "cover"), "0px 0px 16.6667px 50px 83.3333px 100px");
    let below = room(f64::NEG_INFINITY, 0.0, 700.0, 100.0);
    assert_eq!(at(below.clone(), "cover"), "0px 0px 14.2857px 42.8571px 71.4286px 100px", "it stays at the top for the last 100px");
    assert_eq!(at(below.clone(), "contain"), "0px 0px 0px 40px 80px 100px", "contained until it leaves the top");
    assert_eq!(at(below, "exit-crossing"), "0px 0px 0px 0px 0px 100px");
    let above = room(300.0, 200.0, f64::INFINITY, 0.0);
    assert_eq!(at(above.clone(), "cover"), "12.5px 25px 37.5px 62.5px 87.5px 100px", "it is at the bottom from 100px on");
    assert_eq!(at(above, "entry"), "100px 100px 100px 100px 100px 100px");
}

#[test]
fn an_auto_duration_reads_as_0s_only_on_the_lone_document_timeline() {
    let cases = [
        ("auto", "auto", "0s"),
        ("auto", "auto, auto", "auto"),
        ("auto", "--t", "auto"),
        ("auto", "none", "auto"),
        ("auto", "view()", "auto"),
        ("0s", "scroll()", "0s"),
    ];
    for (duration, timeline, want) in cases {
        let mut p = Page::new();
        p.sheet(&format!("div {{ animation-duration: {duration}; animation-timeline: {timeline} }}"));
        let ids = p.tree(&[("div", None, &[])]);
        assert_eq!(p.value(ids[0], "animation-duration"), want, "{duration} with {timeline}");
    }
}

#[test]
fn a_fractional_iteration_count_reports_whole_iterations_on_the_document_timeline() {
    let (mut p, div) = page("div { animation: slide 1s linear 2.5 }");
    let elapsed = |p: &mut Page| p.engine.take_events().into_iter().map(|e| format!("{:?} {}", e.kind, e.elapsed)).collect::<Vec<_>>();
    at(&mut p, div, 100.0);
    elapsed(&mut p);
    at(&mut p, div, 1200.0);
    assert_eq!(elapsed(&mut p), vec!["AnimationIteration 1"]);
    at(&mut p, div, 2200.0);
    assert_eq!(elapsed(&mut p), vec!["AnimationIteration 2"]);
    at(&mut p, div, 2600.0);
    assert_eq!(elapsed(&mut p), vec!["AnimationEnd 2.5"]);
}

fn drive(node: NodeId, view: bool, range: [&str; 2], aligned: bool) -> crate::ScrollDrive {
    let timeline = crate::ScrollTimeline { node, view, axis: "block".into(), inset: "auto".into() };
    crate::ScrollDrive {
        timeline: Some(timeline),
        name: crate::TimelineName::None,
        range: range.map(str::to_owned),
        auto_duration: true,
        aligned,
        placed: false,
    }
}

fn width_frames(offsets: [(Option<&str>, f64); 2]) -> Vec<crate::KeyframeValues> {
    let frame = |(range, offset): (Option<&str>, f64), width: &str| crate::KeyframeValues {
        offset,
        range: range.map(str::to_owned),
        values: vec![("width".to_owned(), width.to_owned())],
        ..Default::default()
    };
    vec![frame(offsets[0], "0px"), frame(offsets[1], "100px")]
}

const FILL_BOTH: fn() -> crate::TimingChange = || crate::TimingChange { fill: Some("both".into()), ..Default::default() };

#[test]
fn an_animation_of_a_script_goes_by_the_scroll_position() {
    use crate::{Composite, Playback};
    let (mut p, ids) = document("#target { width: 7px }");
    geometry(&mut p, ids[0], [0.0, 300.0], [0.0, 1000.0], [800.0, 600.0]);
    let id = p.engine.create_animation();
    let frames = width_frames([(None, 0.0), (None, 1.0)]);
    let play = |start: Option<f64>, hold: Option<f64>, rate: f64| Playback { start, hold, rate };
    let how = (&frames[..], Composite::Replace);
    let by = drive(ids[0], false, ["normal", "normal"], true);
    assert!(p.engine.set_animation(id, (ids[3], None), how, &FILL_BOTH(), play(None, None, 1.0), Some(&by)));
    assert_eq!(sampled(&mut p, ids[3], "width"), "30px");
    assert!(!p.engine.needs_tick());
    scroll_to(&mut p, ids[0], [0.0, 450.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "45px");
    assert!(p.engine.align_playback(id, (ids[3], None), -1.0, false));
    assert_eq!(sampled(&mut p, ids[3], "width"), "55px", "backwards it starts at the end");
    assert!(p.engine.set_playback(id, (ids[3], None), play(None, Some(20.0), 1.0), false));
    scroll_to(&mut p, ids[0], [0.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "20px", "held");
    assert!(p.engine.set_playback(id, (ids[3], None), play(Some(10.0), None, 1.0), false));
    assert_eq!(sampled(&mut p, ids[3], "width"), "50px");
    let by = drive(ids[0], false, ["40%", "calc(100% - 100px)"], true);
    assert!(p.engine.set_animation(id, (ids[3], None), how, &FILL_BOTH(), play(None, None, 1.0), Some(&by)));
    assert_eq!(sampled(&mut p, ids[3], "width"), "40px");
    let bad = drive(ids[0], false, ["nowhere 40%", "normal"], true);
    assert!(!p.engine.set_animation(id, (ids[3], None), how, &FILL_BOTH(), play(None, None, 1.0), Some(&bad)));
}

#[test]
fn a_script_reads_and_changes_an_animation_that_goes_by_scrolling() {
    use crate::Playback;
    let (mut p, ids) = document("#target { width: 7px; animation: slide auto linear both; animation-timeline: scroll(root y); animation-range: 10% 90% }");
    geometry(&mut p, ids[0], [0.0, 300.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "25px");
    let [found] = &p.engine.animations(Some(ids[3]))[..] else { panic!("one animation") };
    let drive = found.scroll.clone().unwrap();
    let timeline = drive.timeline.clone().unwrap();
    assert_eq!((timeline.node, timeline.view, timeline.axis.as_str()), (ids[0], false, "y"));
    assert_eq!((drive.range.join(" | ").as_str(), drive.aligned, drive.auto_duration), ("10% | 90%", true, true));
    let progress = p.engine.scroll_progress(&p.dom, &timeline, ["10%", "90%"], Some(ids[3])).unwrap();
    assert_eq!((progress.at, progress.start, progress.end, progress.range.map(f64::round)), (300.0, 0.0, 1000.0, [10.0, 90.0]));
    assert!(p.engine.set_playback(found.id, (ids[3], None), Playback { start: None, hold: Some(40.0), rate: 1.0 }, true));
    assert_eq!(sampled(&mut p, ids[3], "width"), "50px");
    assert!(p.engine.align_playback(found.id, (ids[3], None), 1.0, true));
    assert_eq!(sampled(&mut p, ids[3], "width"), "25px");
}

#[test]
fn keyframes_at_named_ranges_are_placed_along_the_subject() {
    let css = "@keyframes named { entry 0% { width: 0px } exit 100% { width: 100px } cover 200% { height: 5px } } #scroller { overflow: scroll }
        #target { width: 7px; animation: named auto linear both; animation-timeline: view(); animation-range: contain }";
    let (mut p, ids) = document(css);
    geometry(&mut p, ids[2], [0.0, 250.0], [0.0, 900.0], [100.0, 100.0]);
    p.dom.boxes.insert((ids[3].as_u64(), ids[2].as_u64()), [0.0, 250.0, 50.0, 50.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "66.6667px", "the subject leaves at the top");
    scroll_to(&mut p, ids[2], [0.0, 200.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "33.3333px", "and has just come in here");
    p.sheet("#target { animation-timeline: auto; animation-duration: 1s }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px", "the clock has no such ranges");
}

#[test]
fn an_animation_is_active_at_its_end_only_where_the_timeline_or_the_scroller_ends_too() {
    let width = |range: &str, offset: f32, max: f32| {
        let css = "#scroller { overflow: auto } #target { width: 7px; animation: slide linear; animation-timeline: view(); animation-range: ";
        let (mut p, ids) = document(&format!("{css}{range} }}"));
        let (scroller, target) = (ids[2], ids[3]);
        p.dom.boxes.insert((target.as_u64(), scroller.as_u64()), [0.0, 400.0, 100.0, 100.0]);
        geometry(&mut p, scroller, [0.0, offset], [0.0, max], [200.0, 200.0]);
        sampled(&mut p, target, "width")
    };
    assert_eq!(width("contain", 400.0, 1000.0), "7px", "in the middle of the timeline and of what there is to scroll");
    assert_eq!(width("contain", 400.0, 400.0), "100px");
    assert_eq!(width("cover", 500.0, 1000.0), "7px");
    assert_eq!(width("cover", 501.0, 1000.0), "7px");
}

#[test]
fn the_physical_axes_begin_where_the_writing_mode_does() {
    for (mode, axis, width) in [
        ("direction: rtl", "x", "75px"),
        ("direction: rtl", "y", "25px"),
        ("writing-mode: vertical-rl", "x", "75px"),
        ("writing-mode: vertical-lr", "x", "25px"),
        ("writing-mode: vertical-lr; direction: rtl", "y", "75px"),
    ] {
        let css = format!("#scroller {{ overflow: auto; {mode} }} #target {{ width: 7px; animation: slide linear; animation-timeline: scroll({axis}) }}");
        let (mut p, ids) = document(&css);
        geometry(&mut p, ids[2], [25.0, 25.0], [100.0, 100.0], [200.0, 200.0]);
        assert_eq!(sampled(&mut p, ids[3], "width"), width, "{mode} {axis}");
    }
}

#[test]
fn a_script_changes_the_range_of_a_css_animation() {
    let css =
        "#target { width: 7px; animation: slide linear; animation-timeline: scroll(root); animation-range: 0% 50% } #target.on { animation-range: 0% 20% }";
    let (mut p, ids) = document(css);
    let (html, target) = (ids[0], ids[3]);
    geometry(&mut p, html, [0.0, 100.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, target, "width"), "20px");
    let id = p.engine.animations(Some(target))[0].id;
    assert!(p.engine.change_range(id, (target, None), [None, Some("contain 100%")]));
    assert_eq!(sampled(&mut p, target, "width"), "10px");
    p.set_attr(target, "class", Some("on"));
    assert_eq!(sampled(&mut p, target, "width"), "10px", "the style no longer has a say in it");
    assert!(p.engine.change_range(id, (target, None), [Some("10%"), None]));
    assert_eq!(sampled(&mut p, target, "width"), "0px");
    assert_eq!(p.engine.animations(Some(target))[0].scroll.as_ref().map(|s| s.range.clone()), Some(["10%".to_owned(), "contain".to_owned()]));
    assert!(!p.engine.change_range(id, (target, None), [Some("nowhere"), None]));
}

#[test]
fn keyframes_of_named_ranges_are_completed_where_they_leave_an_end_open() {
    let frames = |css: &str, port: bool| {
        let (mut p, ids) = document(&format!("{css} #scroller {{ overflow: auto }} #target {{ animation: ranged linear; animation-timeline: view() }}"));
        let (scroller, target) = (ids[2], ids[3]);
        if port {
            p.dom.boxes.insert((target.as_u64(), scroller.as_u64()), [0.0, 400.0, 100.0, 100.0]);
            geometry(&mut p, scroller, [0.0, 300.0], [0.0, 1000.0], [200.0, 200.0]);
        }
        sampled(&mut p, target, "width");
        let id = p.engine.animations(Some(target))[0].id;
        let frames = p.engine.animation_keyframes(&p.dom, id, (target, None));
        frames
            .iter()
            .map(|f| format!("{}{} {}", f.range.as_deref().map_or(String::new(), |r| format!("{r} ")), f.offset, f.values[0].1))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let part = "@keyframes ranged { contain 0% { opacity: 0.25 } contain 100% { opacity: 0.75 } }";
    assert_eq!(frames(part, true), "0 1, 1 1, contain 0 0.25, contain 1 0.75");
    assert_eq!(frames(part, false), "contain 0 0.25, contain 1 0.75", "without a timeline there is no telling");
    let whole = "@keyframes ranged { cover 0% { opacity: 0.25 } cover 100% { opacity: 0.75 } }";
    assert_eq!(frames(whole, true), "cover 0 0.25, cover 1 0.75");
    let turned = "@keyframes ranged { cover 100% { opacity: 0.75 } contain 0% { opacity: 0.5 } cover 0% { opacity: 0.25 } }";
    assert_eq!(frames(turned, true), "cover 0 0.25, contain 0 0.5, cover 1 0.75", "in the order they come in");
    assert_eq!(frames(turned, false), "cover 1 0.75, contain 0 0.5, cover 0 0.25");
    let again = "@keyframes ranged { cover 0% { opacity: 0.1 } exit 100% { opacity: 0.75 } cover 0% { opacity: 0.25 } }";
    assert_eq!(frames(again, false), "exit 1 0.75, cover 0 0.25", "one of two takes the place of the later");
}

#[test]
fn a_timeline_name_is_looked_for_in_all_of_the_document_or_of_its_scope() {
    let width = |css: &str| {
        let mut p = Page::new();
        p.sheet(&format!(
            "{SLIDE} #t {{ width: 7px; animation: slide linear; animation-timeline: --a }} .s {{ overflow: auto; scroll-timeline-name: --a }} {css}"
        ));
        let ids = p.tree(&[
            ("html", None, &[]),
            ("body", Some(0), &[]),
            ("p", Some(1), &[]),
            ("div", Some(2), &[("id", "t")]),
            ("div", Some(1), &[("class", "s one")]),
            ("section", Some(1), &[]),
            ("div", Some(5), &[("class", "s two")]),
        ]);
        p.engine.set_time(0.0);
        p.engine.restyle(&p.dom);
        geometry(&mut p, ids[4], [0.0, 10.0], [0.0, 100.0], [100.0, 100.0]);
        geometry(&mut p, ids[6], [0.0, 60.0], [0.0, 100.0], [100.0, 100.0]);
        let width = sampled(&mut p, ids[3], "width");
        let name = p.engine.animations(Some(ids[3]))[0].scroll.as_ref().map(|s| s.name);
        (width, name.unwrap_or_default())
    };
    use crate::TimelineName::{Known, Unknown};
    assert_eq!(width(""), ("60px".to_owned(), Known), "the last of the document");
    assert_eq!(width("section { timeline-scope: --a }"), ("10px".to_owned(), Known), "a scope keeps its own to itself");
    assert_eq!(width("p { timeline-scope: --a }"), ("7px".to_owned(), Known), "and lets none in");
    assert_eq!(width(".s { scroll-timeline-name: none }"), ("7px".to_owned(), Unknown));
}

#[test]
fn a_timeline_goes_by_the_nearest_scroller_of_its_axis() {
    let width = |css: &str| {
        let (mut p, ids) = document(&format!("body, #scroller {{ position: relative }} #target {{ width: 7px; animation: slide linear; {css} }}"));
        for (id, x, y) in [(ids[1], 20.0, 30.0), (ids[2], 40.0, 50.0)] {
            geometry(&mut p, id, [x, y], [100.0, 100.0], [100.0, 100.0]);
        }
        p.sheet("html { overflow: scroll } body { overflow: scroll } #scroller { overflow: clip scroll }");
        sampled(&mut p, ids[3], "width")
    };
    assert_eq!(width("animation-timeline: scroll(y)"), "50px");
    assert_eq!(width("animation-timeline: scroll(x)"), "20px", "one that clips along the axis is no scroller of it");
    let vertical = "#scroller { writing-mode: vertical-lr }";
    let block = |css: &str| {
        let (mut p, ids) = document("body, #scroller { position: relative } #target { width: 7px; animation: slide linear; animation-timeline: scroll() }");
        for (id, x, y) in [(ids[0], 60.0, 70.0), (ids[1], 20.0, 30.0), (ids[2], 40.0, 50.0)] {
            geometry(&mut p, id, [x, y], [100.0, 100.0], [100.0, 100.0]);
        }
        p.sheet(&format!("html {{ overflow: scroll }} body {{ overflow: scroll }} #scroller {{ overflow: clip scroll }} {css}"));
        sampled(&mut p, ids[3], "width")
    };
    assert_eq!(block(""), "50px");
    assert_eq!(block(vertical), "20px", "the nearest scroller says which axis is meant, the one that scrolls along it is taken");
    assert_eq!(block("body, #scroller { overflow: visible }"), "70px");
    for display in ["inline", "table", "table-row"] {
        assert_eq!(block(&format!("#scroller {{ display: {display} }}")), "30px", "overflow does nothing on it");
    }
    assert_eq!(block("#scroller { display: table-cell }"), "50px");
    assert_eq!(block("body { writing-mode: vertical-lr } body, #scroller { overflow: visible }"), "60px", "the viewport has the writing mode of the body");
    assert_eq!(block("body { writing-mode: vertical-lr; contain: style } body, #scroller { overflow: visible }"), "70px");
}

#[test]
fn delays_that_are_parts_of_the_range_leave_the_rest_to_the_animation() {
    let (mut p, ids) = document("#target { width: 7px; animation: slide auto linear; animation-timeline: scroll(root) }");
    let (html, target) = (ids[0], ids[3]);
    geometry(&mut p, html, [0.0, 500.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, target, "width"), "50px");
    let id = p.engine.animations(Some(target))[0].id;
    let mut with = |start: f64, end: f64, ms: Option<f64>| {
        let change = crate::TimingChange { delay_part: Some(start), end_delay_part: Some(end), duration: ms, ..Default::default() };
        assert!(p.engine.change_timing(id, (target, None), &change));
        sampled(&mut p, target, "width")
    };
    assert_eq!(with(0.2, 0.0, None), "37.5px");
    assert_eq!(with(0.0, 0.2, None), "62.5px");
    assert_eq!(with(-0.25, 0.0, None), "60px");
    assert_eq!(with(1.0, 1.0, None), "7px");
    assert_eq!(with(0.2, 0.0, Some(300.0)), "37.5px");
}

#[test]
fn keyframes_far_outside_a_range_are_listed_without_disorder() {
    let names = ["cover", "contain", "entry", "exit", "entry-crossing", "exit-crossing"];
    let frame = |i: usize| match i % 3 {
        0 => format!("{} {}1e999% {{ width: {i}px }}", names[i / 3 % names.len()], if i.is_multiple_of(2) { "-" } else { "" }),
        _ => format!("cover {}% {{ width: {i}px }}", i * 37 % 101),
    };
    let css = format!("@keyframes far {{ {} }}", (0..90).map(frame).collect::<String>());
    let (mut p, ids) = document(&format!("{css} #scroller {{ overflow: auto }} #target {{ animation: far linear; animation-timeline: view() }}"));
    let (scroller, target) = (ids[2], ids[3]);
    p.dom.boxes.insert((target.as_u64(), scroller.as_u64()), [0.0, 400.0, 100.0, 100.0]);
    geometry(&mut p, scroller, [0.0, 300.0], [0.0, 1000.0], [200.0, 200.0]);
    sampled(&mut p, target, "width");
    let id = p.engine.animations(Some(target))[0].id;
    let frames = p.engine.animation_keyframes(&p.dom, id, (target, None));
    assert!(frames.iter().all(|f| f.offset.is_finite()));
    let near: Vec<f64> = frames.iter().filter(|f| f.range.is_some() && f.offset.abs() <= 1.0).map(|f| f.offset).collect();
    assert_eq!(near.len(), 60);
    assert!(near.is_sorted());
}
