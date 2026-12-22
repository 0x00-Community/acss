use super::{Page, Spec, page_of};
use crate::{Engine, HTML_NAMESPACE, Host, NodeId, Origin, State};

const RED: &str = "rgb(255, 0, 0)";
const GREEN: &str = "rgb(0, 128, 0)";
const BLUE: &str = "rgb(0, 0, 255)";
const BLACK: &str = "rgb(0, 0, 0)";
const LIST: &[Spec] = &[("html", None, &[]), ("p", Some(0), &[("class", "a")])];

#[test]
fn user_sheets_lose_to_the_author_unless_important() {
    let (mut p, ids) = page_of("p { color: red; margin-left: 1px !important }", LIST);
    p.engine.add_sheet("p { color: blue; margin-left: 2px !important; margin-top: 3px }", Origin::User, "", None).unwrap();
    p.engine.add_sheet("p { margin-left: 4px; margin-top: 5px; margin-right: 6px }", Origin::UserAgent, "", None).unwrap();
    assert_eq!(p.value(ids[1], "color"), RED);
    assert_eq!(p.value(ids[1], "margin-left"), "2px");
    assert_eq!(p.value(ids[1], "margin-top"), "3px");
    assert_eq!(p.value(ids[1], "margin-right"), "6px");
    p.engine.set_inline_style(ids[1], Some("color: revert; margin-top: revert")).unwrap();
    assert_eq!(p.value(ids[1], "color"), BLUE);
    assert_eq!(p.value(ids[1], "margin-top"), "3px");
}

#[test]
fn a_sheet_reports_its_state_and_unknown_sheets_change_nothing() {
    let mut p = Page::new();
    let sheet = p.sheet("p { color: red }");
    let ids = p.tree(LIST);
    assert_eq!(p.engine.sheet_disabled(sheet), Some(false));
    assert_eq!(p.engine.sheet_tree(sheet), Some(None));
    assert!(p.engine.set_sheet_disabled(sheet, true));
    assert_eq!(p.engine.sheet_disabled(sheet), Some(true));
    assert_eq!(p.value(ids[1], "color"), BLACK);
    assert!(p.engine.set_sheet_disabled(sheet, false));
    assert_eq!(p.value(ids[1], "color"), RED);

    assert!(p.engine.remove_sheet(sheet));
    assert_eq!(p.value(ids[1], "color"), BLACK);
    assert_eq!(p.engine.sheet_disabled(sheet), None);
    assert_eq!(p.engine.sheet_tree(sheet), None);
    assert!(!p.engine.remove_sheet(sheet));
    assert!(!p.engine.set_sheet_disabled(sheet, true));
    assert!(!p.engine.set_sheet_tree(sheet, None));
    assert!(!p.engine.set_sheet_text(sheet, "p { color: blue }"));
    assert!(!p.engine.set_sheet_media(sheet, "print"));
    assert_eq!(p.value(ids[1], "color"), BLACK);
}

#[test]
fn replacing_the_text_of_a_shared_ua_sheet_leaves_other_documents_alone() {
    let shared = crate::Shared::new(&["p { color: red } p { margin-left: 1px }"]);
    let page = || {
        let mut p = Page::new();
        p.engine = Engine::with_shared(&shared);
        let ids = p.tree(LIST);
        (p, ids)
    };
    let (mut one, a) = page();
    let (mut two, b) = page();
    assert_eq!(one.value(a[1], "color"), RED);
    assert_eq!(two.value(b[1], "color"), RED);
    let sheet = one.engine.shared_sheets()[0].unwrap();
    assert!(one.engine.set_sheet_text(sheet, "p { color: green }"));
    assert_eq!(one.value(a[1], "color"), GREEN);
    assert_eq!(one.value(a[1], "margin-left"), "0px");
    assert_eq!(two.value(b[1], "color"), RED);
    assert_eq!(two.value(b[1], "margin-left"), "1px");
}

#[test]
fn a_host_that_implements_only_the_required_methods() {
    struct Bare(NodeId);
    impl Host for Bare {
        fn document_element(&self) -> Option<NodeId> {
            Some(self.0)
        }
        fn elements(&self) -> Vec<NodeId> {
            vec![self.0]
        }
        fn element(&self, _: NodeId) -> Option<crate::ElementFacts<'_>> {
            Some(crate::ElementFacts {
                namespace: HTML_NAMESPACE,
                local: "DIV",
                id: None,
                class: None,
                attributes: Vec::new(),
                state: State::empty(),
                text_children: 0,
            })
        }
        fn children(&self, _: NodeId) -> Vec<NodeId> {
            Vec::new()
        }
        fn attr(&self, _: NodeId, _: Option<&str>, local: &str) -> Option<&str> {
            (local == "dir").then_some("auto")
        }
    }
    let host = Bare(NodeId::from_u64(1));
    let mut engine = Engine::new();
    engine.create(host.0, HTML_NAMESPACE, "div").unwrap();
    engine.attribute_changed(host.0, "", "dir", None, Some("auto")).unwrap();
    engine.set_document_element(Some(host.0)).unwrap();
    engine
        .add_sheet(
            "@keyframes k { to { width: 9px } } div { container-type: size; margin-left: 1ex; animation: k linear both; animation-timeline: scroll() } \
             DIV:dir(ltr) { color: green } div:dir(rtl) { color: red } @container (width > 0px) { div { color: blue } }",
            Origin::Author,
            "",
            None,
        )
        .unwrap();
    engine.restyle(&host);
    let mut value = |name: &str| engine.computed_value(&host, host.0, name).unwrap();
    assert_eq!(value("margin-left"), "8px");
    assert_eq!(value("color"), GREEN, "an unknown direction is ltr, an unknown container size matches nothing, an HTML document ignores case");
    assert_eq!(value("width"), "auto", "no scroll geometry, no progress");
    assert_eq!(host.auto_direction(host.0), None);
}

#[test]
fn collecting_unused_names_keeps_every_name_a_rule_still_uses() {
    let mut p = Page::new();
    let ids = p.tree(&[("html", None, &[]), ("div", Some(0), &[]), ("div", Some(1), &[]), ("p", Some(2), &[])]);
    let sheet = p.sheet(
        "@import 'a.css';
         @scope (.start) to (.end) { .scoped { top: 1px } }
         .start { @scope (.inner) { :scope .nested { right: 2px } } }
         @media all { @layer l { @supports (top: 0) { .grouped { bottom: 3px } } } }
         @container (width >= 0px) { .contained { left: 4px } }
         :is(.is, [data-is]):not(.not) { z-index: 5 }",
    );
    assert!(p.engine.set_import_sheet(sheet, &[0], "a.css", Some("@namespace x url(urn:x); .imported { order: 6 } x|p { order: 7 }"), None, true));
    p.engine.sweep_atoms();
    let filler: String = (0..200).map(|i| format!(".filler{i} {{ top: 0 }}")).collect();
    p.sheet(&filler);

    p.set_attr(ids[1], "class", Some("start"));
    p.set_attr(ids[2], "class", Some("inner"));
    p.engine.set_inline_style(ids[2], Some("display: block; container-type: inline-size")).unwrap();
    p.engine.restyle(&p.dom);
    p.dom.sizes.insert(ids[2].as_u64(), (10.0, 10.0));
    p.engine.containers_changed(&p.dom);
    for (class, name, value) in [
        ("scoped", "top", "1px"),
        ("nested", "right", "2px"),
        ("grouped", "bottom", "3px"),
        ("contained", "left", "4px"),
        ("is", "z-index", "5"),
        ("is not", "z-index", "auto"),
        ("imported", "order", "6"),
        ("filler7", "top", "0px"),
    ] {
        p.set_attr(ids[3], "class", Some(class));
        assert_eq!(p.value(ids[3], name), value, "{class}");
    }
    p.set_attr(ids[3], "data-is", Some(""));
    p.set_attr(ids[3], "class", Some(""));
    assert_eq!(p.value(ids[3], "z-index"), "5");
    p.set_attr(ids[3], "class", Some("scoped"));
    p.set_attr(ids[2], "class", Some("inner end"));
    assert_eq!(p.value(ids[3], "top"), "auto", "the end of the scope still has its name");
    p.assert_clean();
}

#[test]
fn a_resize_flips_the_media_of_an_import() {
    let mut p = Page::new();
    let ids = p.tree(LIST);
    let sheet = p.sheet("@import 'wide.css' (min-width: 1000px); @import 'any.css'; p { margin-left: 1px }");
    assert!(p.engine.set_import_sheet(sheet, &[0], "wide.css", Some("p { color: red }"), None, true));
    assert!(p.engine.set_import_sheet(sheet, &[1], "any.css", Some("@media (max-width: 500px) { p { color: blue } }"), None, true));
    for (width, color) in [(800.0, BLACK), (1200.0, RED), (400.0, BLUE), (1000.0, RED), (999.0, BLACK)] {
        p.engine.set_device(crate::Device { width, ..Default::default() });
        assert_eq!(p.value(ids[1], "color"), color, "{width}px wide");
        p.assert_clean();
    }
}
