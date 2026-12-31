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
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px", "two descendants declare the name: the reference is inactive");
    p.drop_subtree(twin);
    p.sheet("#parent { timeline-scope: none }");
    assert_eq!(sampled(&mut p, ids[3], "width"), "7px", "without the scope the sibling's name is not visible");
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
fn switching_from_a_scroll_timeline_to_the_document_timeline_restarts_the_animation() {
    let (mut p, ids) =
        document("#target { width: 7px; animation: slide 10s linear both; animation-timeline: scroll(root) } #target.doc { animation-timeline: auto }");
    geometry(&mut p, ids[0], [0.0, 800.0], [0.0, 1000.0], [800.0, 600.0]);
    assert_eq!(sampled(&mut p, ids[3], "width"), "80px");
    p.engine.set_time(1000.0);
    p.set_attr(ids[3], "class", Some("doc"));
    assert_eq!(p.value(ids[3], "width"), "0px");
    assert!(p.engine.needs_tick());
    p.engine.set_time(6000.0);
    assert_eq!(p.value(ids[3], "width"), "50px");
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
    crate::ScrollDrive { timeline: Some(timeline), range: range.map(str::to_owned), auto_duration: true, aligned }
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
