// The stage-4 judge (docs/verification.md, docs/incremental.md): a random sequence of DOM, sheet, inline-style and
// device changes is fed to one engine that restyles at random points; after every restyle each element's style must
// equal what a fresh engine computes from scratch for the same document. Driven by fuzz bytes (cargo-fuzz target
// `incremental`) or by a seeded generator (tests/fuzz_smoke.rs).
//
// With bit 1 of the first byte set the input is "animated": the vocabulary adds @keyframes, animation-* and
// transition-* declarations and clock steps (Engine::set_time, sometimes backwards). A fresh engine has no history
// (start times, before-change styles), so the reference is then a second engine that gets exactly the same calls and
// the same times but recomputes the whole document without shortcuts at every restyle (set_shortcuts(false) forces a
// full recompute that does not count as a style change); every element must match it after each restyle.
// A first byte of 0xfc or more makes the input one about form controls: input and button elements, the type attribute,
// appearance, box, color-scheme and accent-color declarations, and the page's color schemes on the device. With bit 0 set
// too it is also about document settings: the default font sizes, the standard font family, relative font sizes, display
// values, select and textarea elements, and two of three documents are in quirks mode, where classes, ids and selectors
// that differ in case match and values need no unit or hash.
// Animated inputs also declare scroll and view timelines and change the host's scroll geometry; both engines are asked
// Engine::timelines_changed at the same points and must answer the same.

use acss::properties::LonghandId;
use acss::{Device, ElementFacts, Engine, FontSettings, HTML_NAMESPACE, Host, NodeId, Origin, PageColorSchemes, Pseudo, SheetId, State, ValueSource};

const TAGS: &[&str] = &["div", "span", "p", "li", "section", "a"];
const CONTROL_TAGS: &[&str] = &["input", "input", "button", "div"];
const SETTINGS_TAGS: &[&str] = &["input", "button", "select", "textarea", "div", "div"];
const CONTROL_ATTRS: &[(&str, &[&str])] = &[("type", &["checkbox", "radio", "CheckBox", "text", ""]), ("class", &["a", "b", "c d"])];
const SETTINGS_ATTRS: &[(&str, &[&str])] =
    &[("type", &["checkbox", "radio", "file", "text", ""]), ("class", &["a", "B", "c D", "A b"]), ("id", &["x", "X", "Y"])];
const CONTROL_DECLARATIONS: &[&str] = &[
    "appearance: auto",
    "appearance: auto",
    "appearance: none",
    "appearance: button",
    "padding: 3px",
    "border: 2px solid red",
    "border-radius: 4px",
    "border-image: linear-gradient(red, blue) 1",
    "border-top-color: inherit",
    "border: revert",
    "background: green",
    "background: revert",
    "background-image: revert-layer",
    "background-size: 5px",
    "all: revert",
    "color-scheme: normal",
    "color-scheme: dark",
    "color-scheme: light dark",
    "color-scheme: only light",
    "color: initial",
    "color: light-dark(red, blue)",
    "background-color: canvas",
    "accent-color: currentcolor",
    "accent-color: light-dark(red, blue)",
];
const SETTINGS_DECLARATIONS: &[&str] = &[
    "display: inline",
    "display: inline-table",
    "display: table-cell",
    "display: list-item",
    "display: table",
    "position: static",
    "font-size: small",
    "font-size: medium",
    "font-size: larger",
    "font-size: 50%",
    "font-size: 10%",
    "font-size: 200%",
    "font-size: 0.6rem",
    "font-size: calc(1em + 1px)",
    "line-height: 150%",
    "width: 10em",
    "height: 1lh",
    "font-family: serif",
    "font-family: monospace",
    "font-family: initial",
    "font: initial",
    "width: 20",
    "margin: 3 auto",
    "font-size: 7",
    "color: abc",
    "border-color: 123 red",
    "--a: 20",
    "width: var(--a)",
    "color: var(--c)",
    "--c: fed",
];
const SETTINGS_SELECTORS: &[&str] = &[
    ".A",
    ".B",
    ".C",
    ".d",
    "#X",
    "#y",
    ":hover",
    ":hover",
    ":hover",
    "*:active",
    ":hover:active",
    ":not(.B)",
    ":is(.A, #X)",
    ":has(:hover)",
    ":has(.B)",
    "[class=a]",
    "select",
];
const SETTINGS_STATES: &[State] = &[State::HOVER, State::ACTIVE, State::LINK, State::LINK];
const FONT_SIZES: &[f32] = &[16.0, 13.0, 0.0, 1.0, 9.0, 20.0];
const MINIMUMS: &[f32] = &[0.0, 0.0, 1.0, 12.0];
const STANDARD_FAMILIES: &[Option<&str>] = &[None, Some(""), Some("Times"), Some("monospace")];
const PAGE_SCHEMES: &[&str] = &["normal", "dark", "light dark", "only light"];
const CLASSES: &[&str] = &["a", "b", "c", "d"];
const IDS: &[&str] = &["x", "y"];
const ATTRS: &[(&str, &[&str])] = &[("data-k", &["1", "2", ""]), ("lang", &["en", "fr", "en-GB"]), ("dir", &["rtl", "ltr"])];
const STATES: &[State] = &[State::HOVER, State::FOCUS, State::CHECKED, State::DISABLED];
const CUSTOMS: &[&str] = &["--a", "--b", "--c"];

const SELECTORS: &[&str] = &[
    "div",
    "span",
    "p",
    "li",
    "section",
    "a",
    "*",
    ".a",
    ".b",
    ".c",
    ".d",
    "#x",
    "#y",
    "[data-k]",
    "[data-k=\"1\"]",
    "[lang|=en]",
    "[dir=rtl]",
    ":hover",
    ":focus",
    ":checked",
    ":disabled",
    ":first-child",
    ":last-child",
    ":only-child",
    ":empty",
    ":nth-child(2n)",
    ":nth-child(odd of .a)",
    ":nth-last-child(1)",
    ":first-of-type",
    ":not(.a)",
    ":is(.b, .c)",
    ":where(#x, .d)",
    ":has(> .a)",
    ":has(.b)",
    ":has(+ .c)",
    ":has(~ .d)",
    ":has(.a + .b)",
    ":is(.c:has(.b) *)",
    ":not(:has(> .a))",
    ":is(.a + .b *)",
    ":is(.c ~ .d > *)",
    ":is(.b, .c):hover",
    ":is(:is(.b, .c):hover *)",
    ":is(:nth-child(2n) *)",
    ":is(:first-child *)",
    ":where(.a, #y):checked",
    ":root",
    ":lang(en)",
    ":dir(rtl)",
];
const NTH_OF: &str = ":nth-child(odd of .a)";
const NTH_OF_VARIANTS: &[&str] = &[
    ":nth-child(odd of .a)",
    ":nth-last-child(1 of :not([data-k]))",
    ":nth-child(2 of .b + .c)",
    ":nth-last-child(1 of .c ~ .a)",
    ":nth-child(1 of .d .a)",
    ":nth-child(1 of .d > *)",
    ":nth-child(1 of :hover)",
    ":nth-last-child(1 of :has(.b))",
    ":nth-child(1 of :empty)",
    ":nth-child(1 of :lang(en))",
    ":nth-last-child(1 of :dir(rtl))",
    ":is(:nth-child(1 of .a) *)",
    ":is(:nth-last-child(2 of .b) + *)",
    ":is(:nth-child(1 of .c) ~ .d)",
    ":has(> :nth-child(2 of .c))",
    ":has(:nth-last-child(1 of .a))",
    ":has(~ :nth-child(1 of .a))",
    ":nth-child(1 of :nth-last-child(odd of .b))",
    ":nth-last-child(1 of &)",
    ":not(:nth-child(1 of .b, #x))",
];
const RANDOM_SEED: u64 = 0x5eed;
const COMBINATORS: &[&str] = &[" ", " > ", " + ", " ~ "];
const DECLARATIONS: &[&str] = &[
    "color: red",
    "color: green",
    "color: inherit",
    "background-color: currentcolor",
    "display: none",
    "display: contents",
    "display: flex",
    "display: inline",
    "display: block",
    "font-size: 1.5em",
    "font-size: 20px",
    "font-size: larger",
    "font-size: 2rem",
    "line-height: 2",
    "line-height: normal",
    "margin-top: 1lh",
    "margin-top: 1em",
    "margin-bottom: 2rem",
    "width: calc(1px + 1em)",
    "zoom: 2",
    "zoom: 50%",
    "container-type: inline-size",
    "container-type: size",
    "container: c / size",
    "container-name: d",
    "container: d / inline-size",
    "transform: rotate(10deg)",
    "filter: blur(1px)",
    "will-change: transform",
    "will-change: position",
    "width: calc(sibling-index() * 1px)",
    "height: calc(sibling-count() * 2px)",
    "margin-left: random(1px, 100px)",
    "margin-right: random(--r, 1px, 100px, 3px)",
    "padding-left: random(element-scoped, 1px, 100px)",
    "--a: 7px",
    "--b: var(--a)",
    "--c: inherit",
    "margin-left: var(--a, 3px)",
    "margin-left: calc(var(--a, 3px) + 1px)",
    "padding-top: var(--b, 1px)",
    "text-align: match-parent",
    "text-align: center",
    "z-index: 2",
    "position: absolute",
    "float: left",
    "direction: rtl",
    "margin-inline-start: 5px",
    "writing-mode: vertical-rl",
    "border-top: solid",
    "border-top-width: medium",
    "outline: auto",
    "opacity: 0.5",
    "visibility: hidden",
    "content: 'x'",
    "all: initial",
    "color: revert-layer",
    "font-family: monospace",
    "letter-spacing: 1ex",
    "opacity: inherit",
    "width: inherit",
    "justify-items: legacy right",
    "justify-items: center",
    "width: attr(data-k px, 3px)",
    "--b: attr(data-k)",
    "content: attr(data-k)",
];
const ANIMATION_DECLARATIONS: &[&str] = &[
    "animation: k0 1s linear",
    "animation: k1 2s ease-in-out infinite alternate",
    "animation: k2 500ms steps(3) 3 reverse both",
    "animation: k0 0s 200ms forwards",
    "animation-name: k0",
    "animation-name: k1, k0",
    "animation-name: k2, missing",
    "animation-name: none",
    "animation-duration: 0s",
    "animation-duration: 1500ms",
    "animation-delay: -700ms",
    "animation-delay: 300ms",
    "animation-iteration-count: infinite",
    "animation-iteration-count: 0",
    "animation-iteration-count: 2.5",
    "animation-direction: alternate-reverse",
    "animation-fill-mode: both",
    "animation-fill-mode: forwards",
    "animation-fill-mode: backwards",
    "animation-play-state: paused",
    "animation-play-state: running",
    "animation-composition: add",
    "animation-timing-function: steps(2, start)",
    "transition: all 1s linear",
    "transition: opacity 500ms",
    "transition: color 1s ease -400ms",
    "transition: width 2s, margin-left 1s 200ms",
    "transition: display 1s allow-discrete",
    "transition: visibility 1s, font-size 300ms",
    "transition-property: all",
    "transition-property: color, width, opacity",
    "transition-property: none",
    "transition-duration: 0s",
    "transition-duration: 800ms",
    "transition-delay: -1s",
    "transition-behavior: allow-discrete",
    "transition-timing-function: steps(4)",
    "transition: zoom 2s linear",
    "animation: k1 3s linear infinite; transition: all 2s linear",
    "animation: k0 2s infinite alternate both; transition: opacity 3s, color 3s, width 3s",
    "opacity: 0.3 !important",
    "width: 12px !important",
    "margin-inline-start: 2px !important",
    "background-color: red !important",
    "opacity: inherit; width: inherit",
    "overflow: auto",
    "overflow-y: hidden",
    "position: relative",
    "scroll-padding: 4px 10%",
    "scroll-timeline: --t0",
    "scroll-timeline: --t1 x",
    "view-timeline: --t0 inline",
    "view-timeline-inset: 5px 10%",
    "timeline-scope: --t0",
    "timeline-scope: all",
    "animation-timeline: scroll()",
    "animation-timeline: scroll(root x)",
    "animation-timeline: --t0",
    "animation-timeline: --t1, view()",
    "animation-timeline: view(20px)",
    "animation-range: entry 10% exit 90%",
    "animation-range: 20% 300px",
    "animation: k0 auto linear; animation-timeline: scroll(self)",
    "animation: k1 2s linear both; animation-timeline: --t0",
    "animation: k2 1s 500ms 2 alternate; animation-timeline: view(); animation-range: contain",
    "animation: k0 1s linear both; animation-timeline: scroll()",
    "animation: k1 auto ease-in; animation-timeline: scroll(root)",
    "animation: k0 auto linear forwards; animation-timeline: view(block 10px)",
];
const SCROLL_GEOMETRIES: &[Option<([f32; 2], [f32; 2])>] =
    &[None, Some(([0.0, 0.0], [0.0, 0.0])), Some(([0.0, 40.0], [0.0, 200.0])), Some(([30.0, 200.0], [60.0, 200.0])), Some(([0.0, 900.0], [300.0, 900.0]))];
const BOXES: &[Option<[f32; 4]>] = &[None, Some([0.0, 150.0, 80.0, 40.0]), Some([10.0, 600.0, 50.0, 300.0])];
const KEYFRAME_SELECTORS: &[&str] = &["from", "to", "0%", "50%", "100%", "25%, 75%", "from, to", "40%"];
const KEYFRAME_DECLARATIONS: &[&str] = &[
    "opacity: 0.2",
    "opacity: 1",
    "width: 40px",
    "width: calc(2em + 10%)",
    "color: blue",
    "color: currentcolor",
    "margin-left: var(--a, 4px)",
    "font-size: 30px",
    "line-height: 3",
    "zoom: 3",
    "visibility: hidden",
    "display: none",
    "--b: 9px",
    "--a: 20px",
    "background-color: rgb(0 0 255 / 50%)",
    "letter-spacing: 2px",
    "z-index: 5",
    "opacity: 0.5 !important",
    "opacity: inherit",
    "justify-items: legacy right",
];
const KEYFRAME_EXTRAS: &[&str] = &[
    "animation-timing-function: linear",
    "animation-timing-function: steps(2, end)",
    "animation-timing-function: ease-in",
    "animation-composition: add",
    "animation-composition: accumulate",
    "animation-composition: replace",
];
const CLOCK_STEPS: &[f64] = &[0.0, 16.0, 100.0, 250.0, 700.0, 1000.0, 4000.0, -300.0];
const PSEUDOS: &[&str] = &["", "", "", "", "::before", "::after", "::selection", "::marker"];
const PSEUDO_GENERATION: &[&str] =
    &["content: 'x'", "content: 'x'", "content: 'x'", "content: none", "content: normal", "display: none", "display: block", "content: attr(data-k)"];

pub struct Node {
    local: &'static str,
    parent: Option<usize>,
    children: Vec<usize>,
    attrs: Vec<(String, String)>,
    state: State,
    text: u32,
    inline: Option<String>,
    hints: Option<String>,
    size: Option<(f32, f32)>,
    scroll: Option<acss::ScrollGeometry>,
    rect: Option<[f32; 4]>,
}

pub struct Doc {
    nodes: Vec<Node>,
    root: Option<usize>,
    sheets: Vec<(SheetId, String, String, bool)>,
    device: Device,
    standard_family: Option<&'static str>,
    quirks: bool,
    now: f64,
}

pub struct Engines {
    main: Engine,
    reference: Option<Engine>,
    pseudo_events: usize,
}

impl Engines {
    fn all<T: PartialEq + std::fmt::Debug>(&mut self, mut call: impl FnMut(&mut Engine) -> T) -> T {
        let ours = call(&mut self.main);
        if let Some(reference) = &mut self.reference {
            let theirs = call(reference);
            assert_eq!(ours, theirs, "the reference engine answered a call differently");
        }
        ours
    }

    fn each(&mut self, mut call: impl FnMut(&mut Engine)) {
        call(&mut self.main);
        if let Some(reference) = &mut self.reference {
            call(reference);
        }
    }

    fn restyle(&mut self, doc: &Doc) {
        self.main.restyle(doc);
        if let Some(reference) = &mut self.reference {
            reference.set_shortcuts(false);
            reference.restyle(doc);
        }
    }
}

fn id(i: usize) -> NodeId {
    NodeId::from_u64(1 << 32 | i as u64)
}

fn index(n: NodeId) -> usize {
    (n.as_u64() & 0xffff_ffff) as usize
}

impl Host for Doc {
    fn document_element(&self) -> Option<NodeId> {
        self.root.map(id)
    }
    fn elements(&self) -> Vec<NodeId> {
        (0..self.nodes.len()).map(id).collect()
    }
    fn element(&self, node: NodeId) -> Option<ElementFacts<'_>> {
        let n = self.nodes.get(index(node))?;
        let get = |k: &str| n.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        Some(ElementFacts {
            namespace: HTML_NAMESPACE,
            local: n.local,
            id: get("id"),
            class: get("class"),
            attributes: n.attrs.iter().map(|(k, _)| ("", k.as_str())).collect(),
            state: n.state,
            text_children: n.text,
        })
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes.get(index(node)).map(|n| n.children.iter().copied().map(id).collect()).unwrap_or_default()
    }
    fn attr(&self, node: NodeId, _namespace: Option<&str>, local: &str) -> Option<&str> {
        self.nodes.get(index(node))?.attrs.iter().find(|(k, _)| k == local).map(|(_, v)| v.as_str())
    }
    fn container_size(&self, node: NodeId) -> Option<(f32, f32)> {
        self.nodes.get(index(node))?.size
    }
    fn scroll_geometry(&self, scroller: NodeId) -> Option<acss::ScrollGeometry> {
        self.nodes.get(index(scroller))?.scroll
    }
    fn box_in_scroller(&self, subject: NodeId, _scroller: NodeId) -> Option<[f32; 4]> {
        self.nodes.get(index(subject))?.rect
    }
}

struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
    has_on_subjects: bool,
    animated: bool,
    plain_rules: bool,
    controls: bool,
    settings: bool,
}

impl Bytes<'_> {
    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
    fn below(&mut self, n: usize) -> usize {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b as usize % n.max(1)
    }
    fn pick<'s>(&mut self, items: &[&'s str]) -> &'s str {
        items[self.below(items.len())]
    }
}

impl Doc {
    fn in_document(&self, mut i: usize) -> bool {
        loop {
            if Some(i) == self.root {
                return true;
            }
            match self.nodes[i].parent {
                Some(p) => i = p,
                None => return false,
            }
        }
    }

    fn inside(&self, b: &mut Bytes) -> usize {
        let connected = self.connected();
        if b.below(8) == 0 || connected.is_empty() { b.below(self.nodes.len()) } else { connected[b.below(connected.len())] }
    }

    fn connected(&self) -> Vec<usize> {
        (0..self.nodes.len()).filter(|i| self.in_document(*i)).collect()
    }

    fn is_inside(&self, node: usize, ancestor: usize) -> bool {
        let mut cursor = Some(node);
        while let Some(c) = cursor {
            if c == ancestor {
                return true;
            }
            cursor = self.nodes[c].parent;
        }
        false
    }

    fn feed(&self, e: &mut Engine) {
        assert!(e.set_quirks_mode(self.quirks));
        for (i, n) in self.nodes.iter().enumerate() {
            assert!(e.create(id(i), HTML_NAMESPACE, n.local).is_ok());
            for (k, v) in &n.attrs {
                assert!(e.attribute_changed(id(i), "", k, None, Some(v)).is_ok());
                match k.as_str() {
                    "id" => assert!(e.set_id(id(i), Some(v)).is_ok()),
                    "class" => assert!(e.set_classes(id(i), Some(v)).is_ok()),
                    _ => {}
                }
            }
            assert!(e.replace_state(id(i), n.state).is_ok());
            assert!(e.set_text_children(id(i), n.text).is_ok());
            assert!(e.set_inline_style(id(i), n.inline.as_deref()).is_ok());
            assert!(e.set_hints(id(i), n.hints.as_deref()).is_ok());
        }
        let mut stack: Vec<usize> = (0..self.nodes.len()).filter(|i| self.nodes[*i].parent.is_none()).collect();
        while let Some(p) = stack.pop() {
            for &c in &self.nodes[p].children {
                assert!(e.insert(id(c), id(p), None).is_ok());
                stack.push(c);
            }
        }
        assert!(e.set_document_element(self.root.map(id)).is_ok());
        e.set_device(self.device);
        e.set_standard_family(self.standard_family);
        for (_, text, media, disabled) in &self.sheets {
            if let Some(s) = e.add_sheet(text, Origin::Author, media, None) {
                e.set_sheet_disabled(s, *disabled);
            }
        }
    }

    fn selector(b: &mut Bytes) -> String {
        let mut s = String::new();
        let parts = b.below(3) + 1;
        for part in 0..parts {
            if part > 0 {
                s.push_str(b.pick(COMBINATORS));
            }
            for _ in 0..b.below(2) + 1 {
                let mut simple = if b.settings && b.below(2) == 0 { b.pick(SETTINGS_SELECTORS) } else { b.pick(SELECTORS) };
                if simple == NTH_OF {
                    simple = b.pick(NTH_OF_VARIANTS);
                }
                let outside_subject = simple.contains(":has") && (part + 1 < parts || simple.starts_with(":is("));
                if b.has_on_subjects && outside_subject {
                    simple = ".d";
                }
                s.push_str(simple);
            }
        }
        s.push_str(b.pick(PSEUDOS));
        s
    }

    fn block(b: &mut Bytes, max: usize) -> String {
        (0..b.below(max) + 1)
            .map(|_| match () {
                _ if b.settings && b.below(2) == 0 => b.pick(SETTINGS_DECLARATIONS),
                _ if b.controls && b.below(3) > 0 => b.pick(CONTROL_DECLARATIONS),
                _ if b.animated && b.below(2) == 0 => b.pick(ANIMATION_DECLARATIONS),
                _ => b.pick(DECLARATIONS),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn keyframes(b: &mut Bytes) -> String {
        let mut css = format!("@keyframes {} {{ ", b.pick(&["k0", "k1", "k2"]));
        for _ in 0..b.below(3) + 1 {
            let mut block: Vec<&str> = (0..b.below(3) + 1).map(|_| b.pick(KEYFRAME_DECLARATIONS)).collect();
            if b.below(3) == 0 {
                block.push(b.pick(KEYFRAME_EXTRAS));
            }
            css.push_str(&format!("{} {{ {} }} ", b.pick(KEYFRAME_SELECTORS), block.join("; ")));
        }
        css.push('}');
        css
    }

    fn sheet_text(b: &mut Bytes) -> String {
        let mut css = String::new();
        for _ in 0..b.below(4) + 1 {
            let rule = format!("{} {{ {} }}", Doc::selector(b), Doc::block(b, 3));
            let kind = b.below(8);
            match if b.plain_rules && (kind >= 6 || kind == 1) { 5 } else { kind } {
                6 => {
                    let inner = format!("{}{} {{ {} }}", b.pick(&["& ", "& > ", "& + ", "&", "&:hover", ".b &", ""]), Doc::selector(b), Doc::block(b, 2));
                    css.push_str(&format!("{} {{ {}; {inner} }} ", Doc::selector(b), Doc::block(b, 2)));
                }
                7 => css.push_str(&format!("@scope ({}) {{ {rule} }} ", b.pick(SELECTORS))),
                3 => {
                    let query = |b: &mut Bytes| {
                        let feature = b.pick(&["width", "height", "inline-size", "block-size"]);
                        let cmp = b.pick(&[">", "<", ">="]);
                        format!("{}({feature} {cmp} {}px)", b.pick(&["", "", "c ", "d ", "not "]), b.below(4) * 250)
                    };
                    let outer = query(b);
                    if b.below(3) == 0 {
                        let inner = query(b);
                        css.push_str(&format!("@container {outer} {{ @container {inner} {{ {rule} }} }} "));
                    } else {
                        css.push_str(&format!("@container {outer}, {} {{ {rule} }} ", query(b)));
                    }
                }
                0 => css.push_str(&format!("@media (min-width: {}px) {{ {rule} }} ", b.below(3) * 400)),
                1 => css.push_str(&format!("@layer l{} {{ {rule} }} ", b.below(2))),
                2 => css.push_str(&format!("@supports (display: {}) {{ {rule} }} ", b.pick(&["grid", "bogus"]))),
                _ => css.push_str(&format!("{rule} ")),
            }
        }
        if b.animated {
            for _ in 0..b.below(2) + 1 {
                let target = b.pick(&["*", "div", "span", ".a", ".b", ":hover", "#x"]);
                let block: Vec<&str> = (0..b.below(3) + 1).map(|_| b.pick(ANIMATION_DECLARATIONS)).collect();
                css.push_str(&format!("{target} {{ {} }} ", block.join("; ")));
            }
            for _ in 0..b.below(2) + 1 {
                let target = b.pick(&["*", "div", "span", ".a", ".b", ":hover", "#x"]);
                let pseudo = b.pick(&["::before", "::after"]);
                let mut block: Vec<&str> = vec![b.pick(PSEUDO_GENERATION)];
                block.extend((0..b.below(3)).map(|_| b.pick(ANIMATION_DECLARATIONS)));
                css.push_str(&format!("{target}{pseudo} {{ {} }} ", block.join("; ")));
            }
            for _ in 0..b.below(3) + 1 {
                let keyframes = Doc::keyframes(b);
                match b.below(4) {
                    0 => css.push_str(&format!("@media (min-width: {}px) {{ {keyframes} }} ", b.below(3) * 400)),
                    1 => css.push_str(&format!("@layer l{} {{ {keyframes} }} ", b.below(2))),
                    _ => css.push_str(&format!("{keyframes} ")),
                }
            }
        }
        css
    }

    fn new_element(&mut self, e: &mut Engines, b: &mut Bytes) -> usize {
        let local = b.pick(if b.settings {
            SETTINGS_TAGS
        } else if b.controls {
            CONTROL_TAGS
        } else {
            TAGS
        });
        let i = self.nodes.len();
        self.nodes.push(Node {
            local,
            parent: None,
            children: vec![],
            attrs: vec![],
            state: State::empty(),
            text: 0,
            inline: None,
            hints: None,
            size: None,
            scroll: None,
            rect: Some([0.0, 60.0 * i as f32, 80.0, 40.0]),
        });
        assert!(e.all(|e| e.create(id(i), HTML_NAMESPACE, local).is_ok()));
        i
    }

    fn attach(&mut self, e: &mut Engines, child: usize, parent: usize, b: &mut Bytes) {
        if self.nodes[child].parent.is_some() || self.is_inside(parent, child) {
            return;
        }
        let siblings = self.nodes[parent].children.len();
        let at = b.below(siblings + 1);
        let before = self.nodes[parent].children.get(at).copied();
        self.nodes[parent].children.insert(at, child);
        self.nodes[child].parent = Some(parent);
        assert!(e.all(|e| e.insert(id(child), id(parent), before.map(id)).is_ok()));
    }

    fn detach(&mut self, e: &mut Engines, child: usize) {
        if let Some(p) = self.nodes[child].parent.take() {
            self.nodes[p].children.retain(|c| *c != child);
            assert!(e.all(|e| e.remove(id(child)).is_ok()));
        }
    }

    fn set_attr(&mut self, e: &mut Engines, i: usize, name: &str, value: Option<String>) {
        let old = self.nodes[i].attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        self.nodes[i].attrs.retain(|(k, _)| k != name);
        if let Some(v) = &value {
            self.nodes[i].attrs.push((name.to_owned(), v.clone()));
        }
        assert!(e.all(|e| e.attribute_changed(id(i), "", name, old.as_deref(), value.as_deref()).is_ok()));
        match name {
            "id" => assert!(e.all(|e| e.set_id(id(i), value.as_deref()).is_ok())),
            "class" => assert!(e.all(|e| e.set_classes(id(i), value.as_deref()).is_ok())),
            _ => {}
        }
    }

    fn step(&mut self, e: &mut Engines, b: &mut Bytes) -> String {
        let any = |doc: &Doc, b: &mut Bytes| b.below(doc.nodes.len());
        match b.below(if b.animated { 21 } else { 16 }) {
            0 | 1 => {
                let child = self.new_element(e, b);
                let parent = self.inside(b);
                if parent != child {
                    self.attach(e, child, parent, b);
                }
                format!("create {child} <{}> under {parent}", self.nodes[child].local)
            }
            2 => {
                let node = any(self, b);
                if Some(node) != self.root {
                    self.detach(e, node);
                }
                format!("remove {node}")
            }
            3 => {
                let node = any(self, b);
                let parent = self.inside(b);
                if Some(node) != self.root && !self.is_inside(parent, node) {
                    self.detach(e, node);
                    self.attach(e, node, parent, b);
                }
                format!("move {node} under {parent}")
            }
            4 => {
                let node = any(self, b);
                let classes: Vec<&str> = CLASSES.iter().copied().filter(|_| b.below(3) == 0).collect();
                let value = if classes.is_empty() && b.below(2) == 0 { None } else { Some(classes.join(" ")) };
                self.set_attr(e, node, "class", value.clone());
                format!("class of {node} = {value:?}")
            }
            5 => {
                let node = any(self, b);
                let value = if b.below(3) == 0 { None } else { Some(b.pick(IDS).to_owned()) };
                self.set_attr(e, node, "id", value.clone());
                format!("id of {node} = {value:?}")
            }
            6 => {
                let node = any(self, b);
                let attrs = if b.settings {
                    SETTINGS_ATTRS
                } else if b.controls {
                    CONTROL_ATTRS
                } else {
                    ATTRS
                };
                let (name, values) = attrs[b.below(attrs.len())];
                let value = if b.below(3) == 0 { None } else { Some(b.pick(values).to_owned()) };
                self.set_attr(e, node, name, value.clone());
                format!("{name} of {node} = {value:?}")
            }
            7 => {
                let node = any(self, b);
                let states = if b.settings { SETTINGS_STATES } else { STATES };
                let state = states[b.below(states.len())];
                let on = !self.nodes[node].state.contains(state);
                self.nodes[node].state.set(state, on);
                assert!(e.all(|e| e.set_state(id(node), state, on).is_ok()));
                format!("state {state:?} of {node} = {on}")
            }
            8 => {
                let node = any(self, b);
                self.nodes[node].text = b.below(3) as u32;
                assert!(e.all(|e| e.set_text_children(id(node), self.nodes[node].text).is_ok()));
                format!("text children of {node} = {}", self.nodes[node].text)
            }
            9 => {
                let node = any(self, b);
                let text = if b.below(3) == 0 { None } else { Some(Doc::block(b, 3)) };
                self.nodes[node].inline = text.clone();
                assert!(e.all(|e| e.set_inline_style(id(node), text.as_deref()).is_ok()));
                format!("style of {node} = {text:?}")
            }
            10 => {
                let node = any(self, b);
                let text = if b.below(2) == 0 { None } else { Some(b.pick(&["width: 10px", "text-align: center", "color: blue", "display: none"]).to_owned()) };
                self.nodes[node].hints = text.clone();
                assert!(e.all(|e| e.set_hints(id(node), text.as_deref()).is_ok()));
                format!("hints of {node} = {text:?}")
            }
            11 => {
                let text = Doc::sheet_text(b);
                let before = if self.sheets.is_empty() || b.below(2) == 0 { None } else { Some(b.below(self.sheets.len())) };
                let anchor = before.and_then(|i| self.sheets.get(i)).map(|s| s.0);
                if let Some(s) = e.all(|e| e.add_sheet(&text, Origin::Author, "", anchor)) {
                    let at = before.unwrap_or(self.sheets.len());
                    self.sheets.insert(at, (s, text.clone(), String::new(), false));
                }
                format!("add sheet before {before:?}: {text}")
            }
            12 if !self.sheets.is_empty() => {
                let at = b.below(self.sheets.len());
                let (s, ..) = self.sheets.remove(at);
                assert!(e.all(|e| e.remove_sheet(s)));
                format!("remove sheet {at}")
            }
            13 if !self.sheets.is_empty() => {
                let at = b.below(self.sheets.len());
                match b.below(5) {
                    0 => {
                        let text = Doc::sheet_text(b);
                        assert!(e.all(|e| e.set_sheet_text(self.sheets[at].0, &text)));
                        self.sheets[at].1 = text.clone();
                        format!("sheet {at} text = {text}")
                    }
                    3 | 4 => {
                        let old = self.sheets[at].1.clone();
                        let rules = Doc::sheet_text(b);
                        let cut = old.match_indices("} ").map(|(i, _)| i + 2).nth(b.below(4)).unwrap_or(old.len());
                        let text = if b.below(2) == 0 { format!("{}{rules}{}", &old[..cut], &old[cut..]) } else { format!("{}{}", &old[..cut], rules) };
                        assert!(e.all(|e| e.set_sheet_text(self.sheets[at].0, &text)));
                        self.sheets[at].1 = text.clone();
                        format!("sheet {at} text edited = {text}")
                    }
                    1 => {
                        let media = b.pick(&["", "print", "(min-width: 500px)", "(prefers-color-scheme: dark)"]).to_owned();
                        assert!(e.all(|e| e.set_sheet_media(self.sheets[at].0, &media)));
                        self.sheets[at].2 = media.clone();
                        format!("sheet {at} media = {media}")
                    }
                    _ => {
                        self.sheets[at].3 = !self.sheets[at].3;
                        assert!(e.all(|e| e.set_sheet_disabled(self.sheets[at].0, self.sheets[at].3)));
                        format!("sheet {at} disabled = {}", self.sheets[at].3)
                    }
                }
            }
            14 => {
                self.device.width = (b.below(3) * 400 + 200) as f32;
                self.device.dark = b.below(2) == 0;
                if b.controls {
                    self.device.page_color_schemes = PageColorSchemes::from_meta(b.pick(PAGE_SCHEMES)).unwrap_or_default();
                }
                if b.settings {
                    self.device.fonts = FontSettings {
                        medium: FONT_SIZES[b.below(FONT_SIZES.len())],
                        monospace_medium: FONT_SIZES[b.below(FONT_SIZES.len())],
                        minimum_logical: MINIMUMS[b.below(MINIMUMS.len())],
                    };
                    self.standard_family = STANDARD_FAMILIES[b.below(STANDARD_FAMILIES.len())];
                }
                e.each(|e| {
                    e.set_device(self.device);
                    e.set_standard_family(self.standard_family);
                });
                format!(
                    "device width {} dark {} page {:?} {:?} standard family {:?}",
                    self.device.width, self.device.dark, self.device.page_color_schemes, self.device.fonts, self.standard_family
                )
            }
            16..=18 => {
                let step = CLOCK_STEPS[b.below(CLOCK_STEPS.len())];
                let asked = self.now + step;
                e.each(|e| e.set_time(asked));
                self.now = self.now.max(asked);
                let now = self.now;
                assert!(e.all(|e| e.time() == now), "set_time({asked}) did not leave the timeline at {now}");
                format!("clock {step:+} -> {asked}")
            }
            15 => {
                let node = b.below(self.nodes.len());
                self.nodes[node].size = [None, Some((100.0, 50.0)), Some((400.0, 300.0)), Some((900.0, 700.0)), Some((300.0, 900.0))][b.below(5)];
                let doc = &*self;
                e.each(|e| {
                    e.containers_changed(doc);
                });
                format!("container size of {node} = {:?}", self.nodes[node].size)
            }
            19 => {
                let node = if b.below(2) == 0 { self.root.unwrap_or(0) } else { b.below(self.nodes.len()) };
                let geometry = SCROLL_GEOMETRIES[b.below(SCROLL_GEOMETRIES.len())];
                self.nodes[node].scroll = geometry.map(|(offset, max)| acss::ScrollGeometry { offset, max, port: [100.0, 100.0] });
                self.nodes[node].rect = BOXES[b.below(BOXES.len())];
                let doc = &*self;
                let changed = e.all(|e| e.timelines_changed(doc));
                format!("scroll geometry of {node} = {geometry:?}, box {:?}: timelines changed {changed}", self.nodes[node].rect)
            }
            20 => {
                let doc = &*self;
                let changed = e.all(|e| e.timelines_changed(doc));
                format!("frame: timelines changed {changed}")
            }
            _ => "nothing".to_owned(),
        }
    }
}

fn style_text(engine: &Engine, node: NodeId, pseudo: Option<Pseudo>) -> Option<String> {
    let style = match pseudo {
        Some(p) => engine.pseudo_style(node, p),
        None => engine.style(node),
    }?;
    let mut out = String::new();
    for long in LonghandId::ALL {
        out.push_str(long.name());
        out.push(':');
        out.push_str(&style.longhand_css(long));
        out.push(';');
    }
    for name in CUSTOMS {
        out.push_str(name);
        out.push(':');
        out.push_str(&style.value(name).unwrap_or_default());
        out.push(';');
    }
    out.push_str(&format!("effective-zoom:{};", style.effective_zoom()));
    out.push_str(&format!("host-reads:{:?};", host_reads(&style)));
    Some(out)
}

fn host_reads(style: &acss::ComputedStyle) -> (bool, bool, [bool; 4], bool) {
    (style.has_author_background(), style.has_author_border(), style.author_margins(), style.uses_dark_scheme())
}

fn first_difference(a: &str, b: &str, label: &str) -> String {
    let all: Vec<String> = a.split(';').zip(b.split(';')).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} vs {label} {y}")).collect();
    let more = if all.len() > 6 { format!(" (and {} more)", all.len() - 6) } else { String::new() };
    format!("{}{more}", all.iter().take(6).cloned().collect::<Vec<_>>().join(", "))
}

fn check_changes(doc: &Doc, engine: &mut Engine, before: &[Option<std::sync::Arc<acss::ComputedStyle>>], log: &[String]) {
    use acss::properties::Affects;
    let (changes, complete) = engine.take_changes();
    assert!(complete, "the change list overflowed\nsteps:\n{}", log.join("\n"));
    let reported: std::collections::BTreeMap<usize, Affects> = changes.iter().filter(|c| c.pseudo.is_none()).map(|c| (index(c.node), c.impact)).collect();
    assert_eq!(reported.len(), changes.iter().filter(|c| c.pseudo.is_none()).count(), "an element was reported twice\nsteps:\n{}", log.join("\n"));
    for i in 0..doc.nodes.len() {
        let Some(new) = engine.style(id(i)) else { continue };
        let old = before.get(i).cloned().flatten();
        let expected = match &old {
            None => Some(Affects::Rebuild),
            Some(o) if **o == *new => None,
            Some(o) => {
                let mut floor = Affects::Nothing;
                for long in LonghandId::ALL {
                    if o.longhand_css(long) != new.longhand_css(long) {
                        floor = floor.max(long.affects());
                    }
                }
                if host_reads(o) != host_reads(&new) {
                    floor = floor.max(Affects::Repaint);
                }
                if o.effective_zoom() != new.effective_zoom()
                    || o.establishes_fixed_containing_block() != new.establishes_fixed_containing_block()
                    || o.establishes_absolute_containing_block() != new.establishes_absolute_containing_block()
                {
                    floor = floor.max(Affects::Layout);
                }
                if o.original_display != new.original_display {
                    floor = Affects::Rebuild;
                }
                Some(floor)
            }
        };
        match (expected, reported.get(&i)) {
            (None, None) => {}
            (Some(floor), Some(impact)) => assert!(*impact >= floor, "element {i}: impact {impact:?} below {floor:?}\nsteps:\n{}", log.join("\n")),
            (want, got) => panic!("element {i}: change list says {got:?}, the styles say {want:?}\nsteps:\n{}", log.join("\n")),
        }
    }
    for i in reported.keys() {
        assert!(engine.style(id(*i)).is_some(), "element {i} reported without a style\nsteps:\n{}", log.join("\n"));
    }
}

fn check(doc: &Doc, engines: &mut Engines, b: &mut Bytes, log: &[String]) {
    match engines.reference.as_mut() {
        Some(reference) => {
            compare(doc, &mut engines.main, reference, "reference", b, log);
            assert_eq!(engines.main.needs_tick(), reference.needs_tick(), "needs_tick differs from the reference\nsteps:\n{}", log.join("\n"));
            let events = |e: &mut Engine| {
                let mut out: Vec<String> = e.take_events().iter().map(|e| format!("{e:?}")).collect();
                out.sort();
                out
            };
            let (ours, theirs) = (events(&mut engines.main), events(reference));
            assert_eq!(ours, theirs, "events differ from the reference\nsteps:\n{}", log.join("\n"));
            engines.pseudo_events += ours.iter().filter(|e| !e.contains("pseudo: None")).count();
        }
        None => {
            let mut fresh = Engine::new();
            fresh.set_random_seed(RANDOM_SEED);
            fresh.set_shortcuts(false);
            doc.feed(&mut fresh);
            fresh.restyle(doc);
            compare(doc, &mut engines.main, &mut fresh, "from scratch", b, log);
        }
    }
}

fn compare(doc: &Doc, incremental: &mut Engine, other: &mut Engine, label: &str, b: &mut Bytes, log: &[String]) {
    for i in doc.connected() {
        for pseudo in [None, Some(Pseudo::Before), Some(Pseudo::After), Some(Pseudo::Selection)] {
            let ours = style_text(incremental, id(i), pseudo);
            let theirs = style_text(other, id(i), pseudo);
            if ours != theirs {
                let what = match (&ours, &theirs) {
                    (Some(a), Some(b)) => first_difference(a, b, label),
                    _ => format!("style present {} vs {label} {}", ours.is_some(), theirs.is_some()),
                };
                let mut chain = Vec::new();
                let mut cursor = Some(i);
                while let Some(c) = cursor {
                    let display = |e: &Engine| e.style(id(c)).map(|s| s.longhand_css(LonghandId::Display)).unwrap_or_else(|| "-".to_owned());
                    chain.push(format!("{c}:{} ours={} {label}={}", doc.nodes[c].local, display(incremental), display(other)));
                    cursor = doc.nodes[c].parent;
                }
                let name = what.split(':').next().unwrap_or("").to_owned();
                let source = |e: &mut Engine| e.value_source(doc, id(i), pseudo, &name);
                let (ours_from, theirs_from) = (source(incremental), source(other));
                let sheets: Vec<String> = doc.sheets.iter().map(|(_, t, m, d)| format!("[media {m:?} disabled {d}] {t}")).collect();
                let tree: Vec<String> =
                    (0..doc.nodes.len()).map(|n| format!("{n}<{}> parent {:?} {:?}", doc.nodes[n].local, doc.nodes[n].parent, doc.nodes[n].attrs)).collect();
                panic!(
                    "element {i} ({}) {pseudo:?}: {what}\nours from {ours_from:?}\n{label} from {theirs_from:?}\nancestors: {}\nsheets:\n{}\ntree:\n{}\nsteps:\n{}",
                    doc.nodes[i].local,
                    chain.join(" < "),
                    sheets.join("\n"),
                    tree.join("\n"),
                    log.join("\n")
                );
            }
        }
    }
    if doc.nodes.is_empty() {
        return;
    }
    let node = id(b.below(doc.nodes.len()));
    let undisplayed = |e: &mut Engine| e.style_of_undisplayed(doc, node).map(|s| LonghandId::ALL.map(|l| s.longhand_css(l)).join(";"));
    assert_eq!(undisplayed(incremental), undisplayed(other), "style_of_undisplayed of {node:?} vs {label}\nsteps:\n{}", log.join("\n"));
    let marker = |e: &mut Engine| e.pseudo_style_of(doc, node, Pseudo::Marker).map(|s| s.longhand_css(LonghandId::Color));
    assert_eq!(marker(incremental), marker(other), "::marker of {node:?} vs {label}\nsteps:\n{}", log.join("\n"));
    let long = LonghandId::ALL[b.below(LonghandId::ALL.len())].name();
    let source = |e: &mut Engine| -> Option<ValueSource> { e.value_source(doc, node, None, long) };
    let (a, f) = (source(incremental), source(other));
    let comparable = |s: &Option<ValueSource>| match s {
        Some(ValueSource::Rule(r)) => Some(format!("rule {} {} {:?} {}", r.selector, r.value, r.conditions, r.important)),
        other => other.as_ref().map(|o| format!("{o:?}")),
    };
    assert_eq!(comparable(&a), comparable(&f), "value_source of {long} on {node:?} vs {label}\nsteps:\n{}", log.join("\n"));
}

pub fn incremental(data: &[u8]) {
    let animated = data.first().is_some_and(|x| x & 2 != 0);
    let controls = data.first().is_some_and(|x| *x >= 0xfc);
    let settings = controls && data.first().is_some_and(|x| x & 1 != 0);
    let profile = data.get(usize::from(settings)).map_or(0, |x| x % 3);
    let mut b = Bytes { data, at: 0, has_on_subjects: profile == 0, plain_rules: profile != 1, animated, controls, settings };
    let quirks = settings && data.get(2).is_some_and(|x| x % 3 != 0);
    let mut doc = Doc { nodes: vec![], root: None, sheets: vec![], device: Device::default(), standard_family: None, quirks, now: 0.0 };
    let mut engines = Engines { main: Engine::new(), reference: animated.then(Engine::new), pseudo_events: 0 };
    engines.each(|e| e.set_random_seed(RANDOM_SEED));
    assert!(engines.all(|e| e.set_quirks_mode(quirks)));
    let html = doc.new_element(
        &mut engines,
        &mut Bytes { data: &[0], at: 0, has_on_subjects: false, plain_rules: false, animated: false, controls: false, settings: false },
    );
    doc.nodes[html].local = "div";
    doc.nodes[html].scroll = animated.then_some(acss::ScrollGeometry { offset: [0.0, 40.0], max: [0.0, 200.0], port: [100.0, 100.0] });
    doc.root = Some(html);
    assert!(engines.all(|e| e.set_document_element(Some(id(html))).is_ok()));
    engines.each(|e| {
        e.set_device(doc.device);
    });
    for _ in 0..b.below(10) + 8 {
        let child = doc.new_element(&mut engines, &mut b);
        let parent = doc.inside(&mut b);
        doc.attach(&mut engines, child, parent, &mut b);
        let classes: Vec<&str> = CLASSES.iter().copied().filter(|_| b.below(3) == 0).collect();
        doc.set_attr(&mut engines, child, "class", Some(classes.join(" ")));
        if b.controls && b.below(4) > 0 {
            let value = b.pick(&["checkbox", "radio", "text"]).to_owned();
            doc.set_attr(&mut engines, child, "type", Some(value));
        }
        if b.settings && b.below(2) == 0 {
            doc.nodes[child].state = State::HOVER;
            assert!(engines.all(|e| e.set_state(id(child), State::HOVER, true).is_ok()));
        }
        if b.below(3) == 0 {
            let value = b.pick(&["1", "2"]).to_owned();
            doc.set_attr(&mut engines, child, "data-k", Some(value));
        }
    }
    for _ in 0..2 {
        let text = Doc::sheet_text(&mut b);
        if let Some(s) = engines.all(|e| e.add_sheet(&text, Origin::Author, "", None)) {
            doc.sheets.push((s, text, String::new(), false));
        }
    }
    let mut log = Vec::new();
    let mut steps = 0;
    let mut ticking = 0;
    while !b.done() && steps < 200 {
        steps += 1;
        let before = b.at;
        if b.below(4) == 0 {
            let before: Vec<Option<std::sync::Arc<acss::ComputedStyle>>> = (0..doc.nodes.len()).map(|i| engines.main.style(id(i))).collect();
            engines.restyle(&doc);
            check_changes(&doc, &mut engines.main, &before, &log);
            ticking += usize::from(engines.main.needs_tick());
            log.push("restyle".to_owned());
            check(&doc, &mut engines, &mut b, &log);
            continue;
        }
        let what = doc.step(&mut engines, &mut b);
        log.push(format!("byte {before}: {what}"));
    }
    engines.restyle(&doc);
    check(&doc, &mut engines, &mut b, &log);
    if std::env::var_os("INC_STATS").is_some() {
        let engine = &engines.main;
        let styled = doc.connected().len();
        let named = doc.connected().iter().filter(|i| engine.style(id(**i)).is_some_and(|s| s.longhand_css(LonghandId::AnimationName) != "none")).count();
        let transitioning =
            doc.connected().iter().filter(|i| engine.style(id(**i)).is_some_and(|s| s.longhand_css(LonghandId::TransitionDuration) != "0s")).count();
        eprintln!("ANIM named {named} transitioning {transitioning} of {styled}");
        let pseudo_animated = doc
            .connected()
            .iter()
            .flat_map(|i| [Pseudo::Before, Pseudo::After].map(|p| engine.pseudo_style(id(*i), p)))
            .flatten()
            .filter(|s| s.longhand_css(LonghandId::AnimationName) != "none" || s.longhand_css(LonghandId::TransitionDuration) != "0s")
            .count();
        eprintln!("PSEUDO animated or transitioning {pseudo_animated} events {}", engines.pseudo_events);
        eprintln!(
            "TIMELINES changed {} of {} samples",
            log.iter().filter(|l| l.ends_with("timelines changed true")).count(),
            log.iter().filter(|l| l.contains("timelines changed")).count()
        );
        eprintln!(
            "STATS animated {animated} nodes {} connected {} sheets {} steps {} restyles {} full {} marked {} elements {} reused matches {} now {} ticking restyles {}",
            doc.nodes.len(),
            styled,
            doc.sheets.len(),
            steps,
            log.iter().filter(|l| *l == "restyle").count(),
            engine.restyle_stats().full,
            engine.restyle_stats().marked,
            engine.restyle_stats().elements,
            engine.restyle_stats().reused_matches,
            doc.now,
            ticking
        );
    }
}
