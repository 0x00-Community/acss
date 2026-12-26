use std::cell::RefCell;
use std::sync::Arc;

use super::{Page, Spec};
use crate::properties::keywords::{Direction, WritingMode};
use crate::properties::{Affects, PhysicalSide, WritingAxes};
use crate::values::Parse;
use crate::values::anchor::{PositionAnchor, PositionTryFallbacks, Region, Tracks, TryFallback};
use crate::{AnchorSource, AnchoredBox, ComputedStyle, NodeId, Pseudo};

const SPEC: &[Spec] = &[("body", None, &[]), ("div", Some(0), &[("id", "t")])];

#[derive(Default)]
struct Anchors {
    default: RefCell<Option<String>>,
    area: RefCell<Option<Region>>,
}

impl AnchorSource for Anchors {
    fn settle(&self, anchor: &PositionAnchor, area: Option<Region>) {
        *self.default.borrow_mut() = match anchor {
            PositionAnchor::Named(name) => Some(name.to_string()),
            _ => None,
        };
        *self.area.borrow_mut() = area;
    }

    fn side(&self, name: Option<&str>, inset: PhysicalSide, from: PhysicalSide, percent: f32) -> Option<f32> {
        let default = self.default.borrow();
        let base = match name.or(default.as_deref())? {
            "--a" => 100.0,
            "--b" => 500.0,
            _ => return None,
        };
        let at = match from {
            PhysicalSide::Top => 10.0 + percent / 5.0,
            PhysicalSide::Bottom => 30.0 - percent / 5.0,
            PhysicalSide::Left => 50.0 + percent / 5.0,
            _ => 70.0 - percent / 5.0,
        };
        Some(if matches!(inset, PhysicalSide::Top | PhysicalSide::Left) { base + at } else { 1000.0 - base - at })
    }

    fn size(&self, name: Option<&str>, horizontal: bool) -> Option<f32> {
        name.or(self.default.borrow().as_deref()).filter(|n| *n == "--a").map(|_| if horizontal { 40.0 } else { 20.0 })
    }
}

fn axes(mode: WritingMode, direction: Direction) -> WritingAxes {
    WritingAxes::new(mode, direction)
}

fn ltr() -> WritingAxes {
    axes(WritingMode::HorizontalTb, Direction::Ltr)
}

fn fallback(css: &str) -> TryFallback {
    let mut parser = cssparser::Parser::new(css);
    PositionTryFallbacks::parse(&mut parser).unwrap().0.remove(0)
}

struct Anchored {
    page: Page,
    node: NodeId,
    source: Anchors,
}

impl Anchored {
    fn new(css: &str) -> Anchored {
        let mut page = Page::new();
        page.sheet(css);
        let ids = page.tree(SPEC);
        page.engine.restyle(&page.dom);
        Anchored { page, node: ids[1], source: Anchors::default() }
    }

    fn style(&mut self, container: WritingAxes, fallback: Option<&TryFallback>) -> Option<Arc<ComputedStyle>> {
        self.page.engine.anchored_style(&self.page.dom, (self.node, None), &AnchoredBox { container, fallback, source: &self.source })
    }

    fn values(&mut self, names: &[&str]) -> String {
        let style = self.style(ltr(), None).unwrap();
        names.iter().map(|n| style.value(n).unwrap()).collect::<Vec<_>>().join(" ")
    }

    fn after(&mut self, css: &str, names: &[&str]) -> String {
        let fallback = fallback(css);
        let style = self.style(ltr(), Some(&fallback)).unwrap();
        names.iter().map(|n| style.value(n).unwrap()).collect::<Vec<_>>().join(" ")
    }
}

const INSETS: [&str; 4] = ["top", "right", "bottom", "left"];

#[test]
fn anchor_functions_take_the_sides_and_sizes_of_the_anchor() {
    let mut a = Anchored::new(
        "div { position: absolute; position-anchor: --a; top: anchor(bottom); left: calc(anchor(center) + 5px); right: anchor(--b outside); \
         bottom: anchor(--none top, 7px); width: anchor-size(width); height: calc(2 * anchor-size(width)); min-height: anchor-size() }",
    );
    assert!(a.page.engine.style(a.node).unwrap().is_anchored());
    assert_eq!(a.page.value(a.node, "top"), "auto", "it has no anchor before it is laid out");
    assert_eq!(a.values(&INSETS), "130px 450px 7px 165px");
    assert_eq!(a.values(&["width", "height", "min-height"]), "40px 80px 20px");
    let mut a = Anchored::new("div { position: absolute; top: anchor(--a left); left: anchor(--none left); width: anchor-size(--none width, 3px) }");
    assert_eq!(a.values(&["top", "left", "width"]), "auto auto 3px");
    let mut a = Anchored::new("div { --p: anchor(--a start); position: absolute; left: var(--p); inset-block-end: anchor(--a 25%) }");
    assert_eq!(a.values(&["left", "bottom"]), "150px 885px");
    let a = Anchored::new("div { position: absolute; top: 1px }");
    assert!(!a.page.engine.style(a.node).unwrap().is_anchored());
}

#[test]
fn position_try_rules_come_between_the_author_and_important_declarations() {
    let mut a = Anchored::new(
        "#t { position: absolute; position-anchor: --a; top: 1px; left: 2px; width: 3px !important } \
         @position-try --p { top: anchor(top); width: 9px; margin-left: 4px; position-anchor: --b }",
    );
    assert_eq!(a.after("--p", &["top", "left", "width", "margin-left", "position-anchor"]), "510px 2px 3px 4px --b");
    assert!(a.style(ltr(), Some(&fallback("--other"))).is_none());
    assert_eq!(a.after("top left", &["position-area"]), "left top");
    assert_eq!(*a.source.area.borrow(), Some(Region { x: Tracks { from: 0, to: 1 }, y: Tracks { from: 0, to: 1 } }));
    let version = a.page.engine.position_tries_version();
    a.page.sheet("p { color: red }");
    assert_eq!(a.page.engine.position_tries_version(), version);
    a.page.sheet("@position-try --other { top: 8px }");
    assert_ne!(a.page.engine.position_tries_version(), version);
    assert_eq!(a.after("--other", &["top"]), "8px");
}

#[test]
fn tactics_flip_the_box_across_its_anchor() {
    let mut a = Anchored::new(
        "div { position: absolute; position-anchor: --a; top: anchor(bottom); left: anchor(left); margin: 1px 2px 3px 4px; width: 5px; height: 6px; \
         align-self: start; justify-self: safe end }",
    );
    let all = ["top", "right", "bottom", "left", "margin", "width", "height", "align-self", "justify-self"];
    assert_eq!(a.after("flip-block", &all), "auto auto 890px 150px 3px 2px 1px 4px 5px 6px end safe end");
    assert_eq!(a.after("flip-y", &all), a.after("flip-block", &all));
    assert_eq!(a.after("flip-inline", &all), "130px 830px auto auto 1px 4px 3px 2px 5px 6px start safe start");
    assert_eq!(a.after("flip-start", &all), "110px auto auto 170px 4px 3px 2px 1px 6px 5px safe end start");
    assert_eq!(a.after("flip-block flip-inline", &INSETS), "auto 830px 890px auto");
}

#[test]
fn a_position_area_is_a_part_of_the_grid_around_the_anchor() {
    let region = |css: &str, container: WritingAxes| {
        let mut a = Anchored::new(&format!("div {{ position: absolute; position-area: {css}; top: 0 }}"));
        a.style(container, None).unwrap();
        let region = a.source.area.borrow().unwrap();
        format!("{}-{} {}-{}", region.x.from, region.x.to, region.y.from, region.y.to)
    };
    let rtl = axes(WritingMode::HorizontalTb, Direction::Rtl);
    let vertical = axes(WritingMode::VerticalRl, Direction::Ltr);
    assert_eq!(region("bottom", ltr()), "0-3 2-3");
    assert_eq!(region("bottom span-right", ltr()), "1-3 2-3");
    assert_eq!(region("center", ltr()), "1-2 1-2");
    assert_eq!(region("start end", ltr()), "2-3 0-1");
    assert_eq!(region("start end", rtl), "0-1 0-1");
    assert_eq!(region("start end", vertical), "2-3 2-3");
    assert_eq!(region("span-x-start top", rtl), "1-3 0-1");
    assert_eq!(region("self-start self-end", rtl), "2-3 0-1");
}

#[test]
fn animated_values_and_generated_boxes_are_kept() {
    let mut a = Anchored::new("div { position: absolute; top: anchor(--a top); left: 0; transition: left 10s linear }");
    a.page.engine.set_time(0.0);
    a.page.sheet("div { left: 100px }");
    a.page.engine.restyle(&a.page.dom);
    a.page.engine.set_time(5000.0);
    a.page.engine.restyle(&a.page.dom);
    assert_eq!(a.values(&["top", "left"]), "110px 50px");
    let mut a = Anchored::new("div::before { content: ''; position: absolute; top: anchor(--a top) }");
    let boxed = AnchoredBox { container: ltr(), fallback: None, source: &a.source };
    let style = a.page.engine.anchored_style(&a.page.dom, (a.node, Some(Pseudo::Before)), &boxed).unwrap();
    assert_eq!(style.value("top").unwrap(), "110px");
}

#[test]
fn what_an_anchor_places_is_laid_out_again_whatever_its_values_are() {
    let mut a =
        Anchored::new("div { position: absolute; width: 50px } .on { width: anchor-size(--a width, 50px) } .off { width: anchor-size(--b width, 50px) }");
    assert!(!a.page.engine.style(a.node).unwrap().is_anchored());
    for class in ["on", "off", ""] {
        a.page.engine.take_changes();
        a.page.set_attr(a.node, "class", Some(class));
        a.page.engine.restyle(&a.page.dom);
        let (changes, _) = a.page.engine.take_changes();
        assert_eq!(changes.iter().map(|c| (c.node, c.impact)).collect::<Vec<_>>(), [(a.node, Affects::Layout)], "{class}");
        assert_eq!(a.page.value(a.node, "width"), "50px");
    }
}

#[test]
fn what_makes_a_box_anchored_besides_its_functions() {
    for (css, anchored) in [
        ("position-visibility: no-overflow", true),
        ("position-visibility: anchor-valid", false),
        ("position-anchor: --a", true),
        ("position-anchor: auto", true),
        ("position-anchor: none", false),
        ("justify-self: safe anchor-center", true),
        ("align-self: unsafe anchor-center", true),
        ("align-self: safe center", false),
        ("align-items: anchor-center", false),
    ] {
        let a = Anchored::new(&format!("#t {{ position: absolute; {css} }}"));
        assert_eq!(a.page.engine.style(a.node).unwrap().is_anchored(), anchored, "{css}");
    }
}
