use super::{Page, Spec};
use crate::NodeId;
use crate::{Pseudo, RestyleStats};

const SPEC: &[Spec] = &[("body", None, &[]), ("div", Some(0), &[("class", "spin")]), ("p", Some(0), &[]), ("p", Some(0), &[]), ("p", Some(0), &[])];

fn page(css: &str) -> (Page, Vec<NodeId>) {
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(SPEC);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);
    (p, ids)
}

fn at(p: &mut Page, node: NodeId, ms: f64, property: &str) -> String {
    p.engine.set_time(ms);
    p.value(node, property)
}

fn since(p: &mut Page, before: RestyleStats) -> (u64, u64) {
    p.engine.restyle(&p.dom);
    let now = p.engine.restyle_stats();
    (now.full - before.full, now.elements - before.elements)
}

const SPIN: &str = "@keyframes spin { from { width: 0px } to { width: 100px } }";
const USES_SPIN: &str = ".spin { animation: spin 10s linear } p { width: 7px }";

#[test]
fn a_sheet_whose_keyframes_nobody_uses_restyles_nothing() {
    let (mut p, ids) = page(USES_SPIN);
    let before = p.engine.restyle_stats();
    p.sheet("@keyframes unused { from { opacity: 0 } to { opacity: 1 } } .absent { color: red }");
    assert_eq!(since(&mut p, before), (0, 0));
    assert_eq!(p.value(ids[2], "width"), "7px");
}

#[test]
fn keyframes_that_arrive_late_start_only_the_animation_that_names_them() {
    let (mut p, ids) = page(USES_SPIN);
    assert_eq!(at(&mut p, ids[1], 1000.0, "width"), "auto");
    let before = p.engine.restyle_stats();
    let sheet = p.sheet(SPIN);
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(at(&mut p, ids[1], 6000.0, "width"), "50px");
    assert!(p.engine.needs_tick());
    assert_eq!(p.value(ids[2], "width"), "7px");

    let before = p.engine.restyle_stats();
    p.engine.remove_sheet(sheet);
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "auto");
    assert!(!p.engine.needs_tick());
}

#[test]
fn overriding_keyframes_keeps_the_running_animation_and_its_start_time() {
    let (mut p, ids) = page(&format!("{SPIN} {USES_SPIN}"));
    assert_eq!(at(&mut p, ids[1], 5000.0, "width"), "50px");
    let before = p.engine.restyle_stats();
    let sheet = p.sheet("@keyframes spin { from { width: 100px } to { width: 200px } }");
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "150px");
    assert_eq!(at(&mut p, ids[1], 7500.0, "width"), "175px");

    let before = p.engine.restyle_stats();
    assert!(p.engine.set_sheet_text(sheet, "@keyframes spin { from { width: 0px } to { width: 1000px } }"));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "750px");

    let before = p.engine.restyle_stats();
    p.engine.remove_sheet(sheet);
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "75px");
}

#[test]
fn keyframes_reach_pseudo_elements_that_name_them() {
    let (mut p, ids) = page("div::before { content: 'x'; animation: spin 10s linear } p { width: 7px }");
    let before = p.engine.restyle_stats();
    p.sheet(SPIN);
    assert_eq!(since(&mut p, before), (0, 1));
    p.engine.set_time(2000.0);
    p.engine.restyle(&p.dom);
    let width = p.engine.pseudo_computed_value(&p.dom, ids[1], Pseudo::Before, "width");
    assert_eq!(width.as_deref(), Some("20px"));
}

#[test]
fn keyframes_inside_conditional_rules_are_found_by_name() {
    let (mut p, ids) = page(USES_SPIN);
    let before = p.engine.restyle_stats();
    p.sheet(&format!("@media all {{ @supports (color: red) {{ {SPIN} }} }} @media print {{ @keyframes other {{ to {{ width: 1px }} }} }}"));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(at(&mut p, ids[1], 3000.0, "width"), "30px");
}

#[test]
fn cssom_edits_of_keyframes_restyle_only_their_users() {
    let mut p = Page::new();
    let sheet = p.sheet(USES_SPIN);
    let ids = p.tree(SPEC);
    p.engine.set_time(0.0);
    p.engine.restyle(&p.dom);

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.insert_rule(sheet, &[], SPIN, 2), Ok(2));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(at(&mut p, ids[1], 4000.0, "width"), "40px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.insert_rule(sheet, &[2], "50% { width: 500px }", 0), Ok(2));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "400px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.rule_style_set_property(sheet, &[2, 2], "width", "600px", false), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "480px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.keyframe_set_key_text(sheet, &[2, 2], "40%"), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "600px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.delete_rule(sheet, &[2], 2), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "40px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.keyframes_set_name(sheet, &[2], "renamed"), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "auto");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.keyframes_set_name(sheet, &[2], "spin"), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "0px", "the renamed-away animation was cancelled, so this one starts now");
    assert_eq!(at(&mut p, ids[1], 5000.0, "width"), "10px");

    let before = p.engine.restyle_stats();
    assert_eq!(p.engine.delete_rule(sheet, &[], 2), Ok(()));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(p.value(ids[1], "width"), "auto");
    assert_eq!(p.value(ids[2], "width"), "7px");
}

#[test]
fn a_flipped_media_query_around_keyframes_restyles_only_their_users() {
    let (mut p, ids) = page(&format!("@media (min-width: 1000px) {{ {SPIN} }} {USES_SPIN}"));
    p.engine.set_device(crate::values::Device { width: 800.0, height: 600.0, ..crate::values::Device::default() });
    p.engine.restyle(&p.dom);
    assert_eq!(p.value(ids[1], "width"), "auto");
    let before = p.engine.restyle_stats();
    assert!(p.engine.set_device(crate::values::Device { width: 1200.0, height: 600.0, ..crate::values::Device::default() }));
    assert_eq!(since(&mut p, before), (0, 1));
    assert_eq!(at(&mut p, ids[1], 5000.0, "width"), "50px");
}

#[test]
fn a_line_width_between_two_whole_pixels_loses_none_to_rounding() {
    let y = |progress: f64| (8.0 * progress - 1.0) / 6.0;
    for (progress, offset, width) in [(-0.3, "7px", "7px"), (0.3, "13px", "13px"), (0.6, "16px", "16px"), (0.65, "16px", "16px"), (1.5, "25px", "25px")] {
        let y = y(progress);
        let (mut p, ids) = page(&format!(
            "@keyframes grow {{ from {{ outline-offset: 10px; outline-width: 10px }} to {{ outline-offset: 20px; outline-width: 20px }} }} \
             .spin {{ outline-style: solid; animation: grow 100s cubic-bezier(0, {y:.6}, 1, {y:.6}) }}"
        ));
        assert_eq!(at(&mut p, ids[1], 50_000.0, "outline-offset"), offset, "{progress}");
        assert_eq!(at(&mut p, ids[1], 50_000.0, "outline-width"), width, "{progress}");
    }
}
