use super::Page;
use crate::{NodeId, Origin, Pseudo, ScrollSide, SheetSetup, State};

type Listed<'a> = (&'a str, Option<usize>, &'a [(&'a str, &'a str)]);

fn page(css: &str, list: &[Listed<'_>]) -> (Page, Vec<NodeId>) {
    let mut page = Page::new();
    page.sheet(css);
    let ids = page.tree(list);
    page.engine.restyle(&page.dom);
    (page, ids)
}

const BUTTONS: [Pseudo; 4] = [
    Pseudo::ScrollButton(ScrollSide::BlockStart),
    Pseudo::ScrollButton(ScrollSide::InlineStart),
    Pseudo::ScrollButton(ScrollSide::InlineEnd),
    Pseudo::ScrollButton(ScrollSide::BlockEnd),
];

fn width(p: &mut Page, node: NodeId, pseudo: Pseudo) -> Option<String> {
    p.engine.pseudo_style(node, pseudo)?;
    p.engine.pseudo_computed_value(&p.dom, node, pseudo, "width")
}

fn widths(p: &mut Page, node: NodeId) -> [Option<String>; 4] {
    BUTTONS.map(|pseudo| width(p, node, pseudo))
}

fn px(values: [i32; 4]) -> [Option<String>; 4] {
    values.map(|value| Some(format!("{value}px")))
}

#[test]
fn a_button_is_named_by_a_side_of_the_text_or_of_the_box() {
    let css = "::scroll-button(*) { content: ''; width: 1px }
        ::scroll-button(up) { width: 2px } ::scroll-button(LEFT) { width: 3px } ::scroll-button(right) { width: 4px } ::scroll-button(down) { width: 5px }";
    let logical = "::scroll-button(*) { content: ''; width: 1px } ::scroll-button(inline-end) { width: 4px } ::scroll-button(block-start) { width: 2px }";
    for (style, physical) in [
        ("", [2, 3, 4, 5]),
        ("direction: rtl", [2, 4, 3, 5]),
        ("writing-mode: vertical-rl", [4, 2, 5, 3]),
        ("writing-mode: vertical-lr", [3, 2, 5, 4]),
        ("writing-mode: sideways-lr", [3, 5, 2, 4]),
    ] {
        let (mut p, ids) = page(&format!("{css} div {{ {style} }}"), &[("div", None, &[])]);
        assert_eq!(widths(&mut p, ids[0]), px(physical), "{style}");
        let (mut p, ids) = page(&format!("{logical} div {{ {style} }}"), &[("div", None, &[])]);
        assert_eq!(widths(&mut p, ids[0]), px([2, 1, 4, 1]), "{style}");
    }
}

#[test]
fn markers_and_buttons_are_there_with_content_and_a_group_where_it_is_asked_for() {
    let css = "div::scroll-marker { width: 1px } .a::scroll-marker { content: 'x' } .b::scroll-marker { content: '' }
        .a { scroll-marker-group: after } ::scroll-marker-group { width: 2px } .a::scroll-button(up) { content: 'u' } ::scroll-button(down) { width: 3px }";
    let (mut p, ids) = page(css, &[("div", None, &[]), ("div", Some(0), &[("class", "a")]), ("div", Some(0), &[("class", "b")])]);
    let markers: Vec<_> = ids.iter().map(|id| width(&mut p, *id, Pseudo::ScrollMarker)).collect();
    assert_eq!(markers, [None, Some("1px".into()), Some("1px".into())]);
    let groups: Vec<_> = ids.iter().map(|id| width(&mut p, *id, Pseudo::ScrollMarkerGroup)).collect();
    assert_eq!(groups, [None, Some("2px".into()), None]);
    assert_eq!(widths(&mut p, ids[1]), [Some("auto".into()), None, None, None]);
}

#[test]
fn a_part_has_states_of_its_own() {
    let css = "div::scroll-marker { content: ''; width: 1px } div::scroll-marker:target-current { width: 2px } div::scroll-marker:not(:target-current):hover { width: 3px }
        div::scroll-button(*) { content: ''; width: 1px } div::scroll-button(down):disabled { width: 4px } div:hover::scroll-button(up) { width: 5px }";
    let (mut p, ids) = page(css, &[("div", None, &[])]);
    let marker = Pseudo::ScrollMarker;
    p.engine.set_state(ids[0], State::HOVER.union(State::DISABLED), true).unwrap();
    p.engine.restyle(&p.dom);
    assert_eq!(width(&mut p, ids[0], marker), Some("1px".into()));
    assert_eq!(widths(&mut p, ids[0]), px([5, 1, 1, 1]));
    p.engine.set_pseudo_state(ids[0], marker, State::HOVER, true).unwrap();
    p.engine.set_pseudo_state(ids[0], BUTTONS[3], State::DISABLED, true).unwrap();
    p.engine.restyle(&p.dom);
    assert_eq!(width(&mut p, ids[0], marker), Some("3px".into()));
    assert_eq!(widths(&mut p, ids[0]), px([5, 1, 1, 4]));
    p.engine.set_pseudo_state(ids[0], marker, State::TARGET_CURRENT, true).unwrap();
    p.engine.set_pseudo_state(ids[0], BUTTONS[3], State::DISABLED, false).unwrap();
    p.engine.restyle(&p.dom);
    assert_eq!(width(&mut p, ids[0], marker), Some("2px".into()));
    assert_eq!(widths(&mut p, ids[0]), px([5, 1, 1, 1]));
    assert!(p.engine.set_pseudo_state(ids[0], Pseudo::Before, State::HOVER, true).is_ok());
}

#[test]
fn columns_have_markers_in_a_multi_column_box() {
    let css = "::column { width: 1px } ::column::scroll-marker { content: ''; width: 2px } .m { columns: 2 }";
    let (mut p, ids) = page(css, &[("div", None, &[("class", "m")]), ("div", Some(0), &[])]);
    let all = [Pseudo::Column, Pseudo::ColumnMarker, Pseudo::ScrollMarker];
    assert_eq!(all.map(|pseudo| width(&mut p, ids[0], pseudo)), [Some("1px".into()), Some("2px".into()), None]);
    assert_eq!(all.map(|pseudo| width(&mut p, ids[1], pseudo)), [None, None, None]);
}

#[test]
fn what_may_be_written_of_the_parts_of_scrolling() {
    let mut p = Page::new();
    let mut states = |of: &str| {
        let all =
            ["hover", "active", "focus", "focus-visible", "focus-within", "disabled", "enabled", "target-current", "target-before", "target-after", "checked"];
        all.into_iter().filter(|state| p.engine.supports(&format!("selector({of}:{state})"))).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(states("::scroll-marker"), "hover active focus focus-visible focus-within target-current target-before target-after");
    assert_eq!(states("::scroll-button(left)"), "hover active focus focus-visible focus-within disabled enabled");
    assert_eq!(states("::scroll-marker-group"), "hover focus-within");
    assert_eq!(states("::column"), "");
    for good in [
        "::scroll-button( up )",
        "::scroll-button(inline-start)",
        "::column::scroll-marker",
        "::details-content::scroll-marker",
        ":host::scroll-marker",
        "::slotted(*)::scroll-marker",
        "::part(x)::scroll-button(up)",
        "::scroll-marker:is(:target-current)",
        "a:target-before::before",
    ] {
        assert!(p.engine.supports(&format!("selector({good})")), "{good}");
    }
    for bad in [
        "::scroll-button(next)",
        "::scroll-button()",
        "::column::before",
        "::before::scroll-marker",
        "::scroll-marker::before",
        "::scroll-marker::scroll-marker",
        "::scroll-marker-group::before",
        "::slotted(*)::column",
        "::file-selector-button::scroll-marker",
        ":scroll-marker",
        "::scroll-marker.a",
        "::scroll-marker:first-child",
    ] {
        assert!(!p.engine.supports(&format!("selector({bad})")), "{bad}");
    }
}

#[test]
fn a_slotted_or_hosting_element_has_the_marker_its_tree_gives_it() {
    let (mut p, ids) = page("", &[("div", None, &[]), ("p", Some(0), &[])]);
    let slot = p.element("slot");
    p.append_shadow(ids[0], slot);
    let css = ":host::scroll-marker { content: ''; width: 1px } ::slotted(p)::scroll-marker { content: ''; width: 2px }";
    let setup = SheetSetup { tree: Some(ids[0]), ..SheetSetup::default() };
    p.engine.add_sheet_with(css, Origin::Author, "", None, setup).unwrap();
    p.assign(slot, Some(&[ids[1]]));
    p.engine.restyle(&p.dom);
    assert_eq!(width(&mut p, ids[0], Pseudo::ScrollMarker), Some("1px".into()));
    assert_eq!(width(&mut p, ids[1], Pseudo::ScrollMarker), Some("2px".into()));
}

#[test]
fn a_part_is_styled_by_the_box_it_is_in() {
    let css = "#row, #items { display: flex } ::scroll-marker, ::scroll-button(*) { content: ''; } #scroller { scroll-marker-group: after }";
    let row: &[Listed<'_>] = &[("div", None, &[("id", "row")]), ("div", Some(0), &[("id", "scroller")]), ("div", Some(1), &[("id", "items")])];
    let (mut p, ids) = page(css, row);
    let mut display = |at: usize, pseudo| p.engine.pseudo_computed_value(&p.dom, ids[at], pseudo, "display");
    assert_eq!(display(1, BUTTONS[0]).as_deref(), Some("block"));
    assert_eq!(display(2, BUTTONS[0]).as_deref(), Some("inline"));
    assert_eq!(display(2, Pseudo::ScrollMarker).as_deref(), Some("inline"));
}

#[test]
fn what_is_beside_a_container_does_not_ask_it_for_its_size() {
    let css = "div { display: block } html, #outer, #inner { container-type: inline-size; --of: x }
        @container (width = 500px) { ::scroll-button(*) { content: ''; width: 1px } ::scroll-marker { content: ''; width: 1px } }
        @container (width = 400px) { ::scroll-button(*) { content: ''; width: 2px } ::scroll-marker { content: ''; width: 2px } }
        @container (width = 200px) { ::scroll-button(*) { content: ''; width: 3px } ::scroll-marker { content: ''; width: 3px } }
        @container style(--of: inner) { ::scroll-button(*) { height: 7px } }
        #inner { --of: inner } ::scroll-button(*) { margin-left: 10cqw }";
    let mut p = Page::new();
    p.sheet(css);
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[("id", "outer")]), ("div", Some(1), &[("id", "inner")])]);
    for (id, width) in ids.iter().zip([500.0, 400.0, 200.0]) {
        p.dom.sizes.insert(id.as_u64(), (width, 100.0));
    }
    p.engine.restyle(&p.dom);
    assert_eq!([ids[0], ids[2]].map(|id| width(&mut p, id, BUTTONS[3])), [Some("1px".into()), Some("2px".into())]);
    assert_eq!(width(&mut p, ids[2], Pseudo::ScrollMarker).as_deref(), Some("3px"));
    let mut of_button = |name| p.engine.pseudo_computed_value(&p.dom, ids[2], BUTTONS[3], name);
    assert_eq!(of_button("height").as_deref(), Some("7px"));
    assert_eq!(of_button("margin-left").as_deref(), Some("40px"));
}

#[test]
fn a_group_of_markers_is_a_block_of_its_own_size() {
    let of_group = |style: &str| {
        let css = format!("div {{ scroll-marker-group: after }} ::scroll-marker-group {{ display: block; {style} }}");
        let (mut p, ids) = page(&css, &[("div", None, &[])]);
        ["display", "contain"].map(|name| p.engine.pseudo_computed_value(&p.dom, ids[0], Pseudo::ScrollMarkerGroup, name).unwrap()).join(" | ")
    };
    for (style, expected) in [
        ("display: inline", "block | size layout"),
        ("display: inline-flex", "flex | size layout"),
        ("display: contents", "block | size layout"),
        ("display: none", "none | none"),
        ("contain: none", "block | size layout"),
        ("contain: paint", "block | size layout paint"),
        ("contain: inline-size", "block | size layout"),
        ("contain: content", "block | strict"),
        ("position: sticky", "block | size layout"),
        ("position: absolute", "block | layout"),
        ("position: fixed; contain: size", "block | size layout"),
        ("position: fixed; contain: paint", "block | layout paint"),
    ] {
        assert_eq!(of_group(style), expected, "{style}");
    }
}

#[test]
fn a_button_is_enabled_unless_it_is_disabled() {
    let css = "div::scroll-button(*) { content: ''; width: 1px } div::scroll-button(*):enabled { width: 2px } div::scroll-button(*):disabled { width: 3px }";
    let (mut p, ids) = page(css, &[("div", None, &[])]);
    p.engine.set_pseudo_state(ids[0], BUTTONS[1], State::DISABLED, true).unwrap();
    p.engine.restyle(&p.dom);
    assert_eq!(widths(&mut p, ids[0]), px([2, 3, 2, 2]));
}
