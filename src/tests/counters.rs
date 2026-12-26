use super::Page;
use crate::values::list::{ListStyleType, SymbolsKind};
use crate::{CounterText, NodeId, Origin, Pseudo, SheetSetup};

struct List {
    page: Page,
    item: NodeId,
}

impl List {
    fn new(css: &str) -> List {
        let mut page = Page::new();
        page.sheet(css);
        let ids = page.tree(&[("html", None, &[]), ("li", Some(0), &[])]);
        List { page, item: ids[1] }
    }

    fn whole(&mut self, name: &str, value: i32) -> CounterText {
        self.page.engine.counter_text(self.item, &ListStyleType::Name(name.into()), value)
    }

    fn text(&mut self, name: &str, value: i32) -> String {
        self.whole(name, value).text
    }

    fn texts(&mut self, name: &str, values: &[i32]) -> Vec<String> {
        values.iter().map(|v| self.text(name, *v)).collect()
    }
}

#[test]
fn the_predefined_styles_write_numbers_as_the_specification_says() {
    let mut list = List::new("");
    for (name, value, text) in [
        ("decimal", -12, "-12"),
        ("decimal-leading-zero", 5, "05"),
        ("decimal-leading-zero", -5, "-5"),
        ("lower-roman", 1994, "mcmxciv"),
        ("upper-roman", 4000, "4000"),
        ("lower-alpha", 27, "aa"),
        ("upper-latin", 703, "AAA"),
        ("lower-alpha", 0, "0"),
        ("lower-greek", 25, "\u{3b1}\u{3b1}"),
        ("hebrew", 15, "\u{5d8}\u{5d5}"),
        ("arabic-indic", 10, "\u{661}\u{660}"),
        ("khmer", 3, "\u{17e3}"),
        ("cjk-decimal", 10, "一〇"),
        ("cjk-earthly-branch", 12, "亥"),
        ("cjk-earthly-branch", 13, "一三"),
        ("japanese-informal", 0, "〇"),
        ("japanese-formal", 11, "壱拾壱"),
        ("korean-hangul-formal", 10, "일십"),
        ("simp-chinese-informal", 11, "十一"),
        ("simp-chinese-informal", 110, "一百一十"),
        ("simp-chinese-informal", 1001, "一千零一"),
        ("simp-chinese-informal", -20, "负二十"),
        ("simp-chinese-formal", 10, "壹拾"),
        ("trad-chinese-informal", 6000, "六千"),
        ("cjk-ideographic", 10_000, "一萬"),
        ("simp-chinese-informal", 10_010, "一万零十"),
        ("simp-chinese-informal", 11_000, "一万一千"),
        ("simp-chinese-informal", 100_010_000, "一亿零一万"),
        ("simp-chinese-formal", 1_001_001_001, "壹拾亿零壹佰万壹仟零壹"),
        ("trad-chinese-informal", -100_000_001, "負一億零一"),
        ("trad-chinese-formal", 110_000_000, "壹億壹仟萬"),
        ("japanese-informal", 11_000, "一万千"),
        ("japanese-informal", 101_000_000, "一億百万"),
        ("japanese-formal", 12_345, "壱萬弐阡参百四拾伍"),
        ("korean-hangul-formal", 12_345, "일만 이천삼백사십오"),
        ("korean-hanja-informal", 10_001, "萬 一"),
        ("korean-hanja-informal", 100_010_000, "一億 萬"),
        ("korean-hanja-informal", 100_100_000, "一億 十萬"),
        ("korean-hanja-formal", -20_000, "마이너스 貳萬"),
        ("ethiopic-numeric", 1, "\u{1369}"),
        ("ethiopic-numeric", 100, "\u{137b}"),
        ("ethiopic-numeric", 78_010_092, "\u{1378}\u{1370}\u{137b}\u{1369}\u{137c}\u{137a}\u{136a}"),
        ("disc", 7, "•"),
        ("no-such-style", 7, "7"),
    ] {
        assert_eq!(list.text(name, value), text, "{name} {value}");
    }
    assert_eq!(list.whole("decimal", 1).suffix, ". ");
    assert_eq!(list.whole("cjk-decimal", 1).suffix, "、");
    assert_eq!(list.whole("square", 1).suffix, " ");
}

#[test]
fn a_counter_style_rule_defines_its_systems_and_descriptors() {
    let mut list = List::new(
        "@counter-style c { system: cyclic; symbols: a b; suffix: '|'; prefix: '<' }
         @counter-style f { system: fixed 3; symbols: x y; fallback: lower-alpha }
         @counter-style s { symbols: '*' '+' }
         @counter-style n { system: numeric; symbols: o i; negative: '(' ')'; pad: 5 '0' }
         @counter-style r { system: extends decimal; range: 2 4, 9 infinite; fallback: upper-roman }
         @counter-style d { system: additive; additive-symbols: 6 F, 1 A }
         @counter-style loop-a { system: extends loop-b; prefix: a }
         @counter-style loop-b { system: extends loop-a; suffix: b }
         @counter-style on-loop { system: extends loop-b; prefix: o }
         @counter-style bad { system: alphabetic; symbols: a }
         @counter-style far { system: symbolic; symbols: longword }
         @counter-style UPPER-ROMAN { system: cyclic; symbols: u }",
    );
    assert_eq!(list.texts("c", &[1, 2, 3, 0, -1]), ["a", "b", "a", "b", "a"]);
    let whole = list.whole("c", 1);
    assert_eq!((whole.prefix.as_str(), whole.suffix.as_str()), ("<", "|"));
    assert_eq!(list.texts("f", &[2, 3, 4, 5]), ["b", "x", "y", "e"]);
    assert_eq!(list.texts("s", &[1, 2, 3, 6]), ["*", "+", "**", "+++"]);
    assert_eq!(list.texts("n", &[2, -2, 63]), ["000io", "(0io)", "iiiiii"]);
    assert_eq!(list.texts("r", &[1, 2, 5, 9]), ["u", "2", "u", "9"]);
    assert_eq!(list.texts("d", &[8, 0]), ["FAA", "0"]);
    for (name, prefix, suffix) in [("loop-a", "a", ". "), ("loop-b", "", "b"), ("on-loop", "o", "b")] {
        let whole = list.whole(name, 3);
        assert_eq!((whole.prefix.as_str(), whole.text.as_str(), whole.suffix.as_str()), (prefix, "3", suffix), "{name}");
    }
    assert_eq!(list.text("bad", 1), "1");
    assert_eq!(list.text("far", 10_000), "10000");
}

#[test]
fn a_changed_counter_style_rule_changes_the_version() {
    let mut list = List::new("p { color: red }");
    assert_eq!(list.text("x", 1), "1");
    let before = list.page.engine.counter_styles_version();
    let sheet = list.page.sheet("@counter-style x { system: cyclic; symbols: X }");
    assert_eq!(list.text("x", 1), "X");
    let between = list.page.engine.counter_styles_version();
    assert_ne!(before, between);
    list.page.sheet("p { color: blue }");
    assert_eq!(list.page.engine.counter_styles_version(), between);
    list.page.engine.remove_sheet(sheet);
    assert_eq!(list.text("x", 1), "1");
    assert_ne!(list.page.engine.counter_styles_version(), between);
}

#[test]
fn a_shadow_tree_sees_its_own_counter_styles_then_those_around_it() {
    let mut page = Page::new();
    page.sheet("@counter-style x { system: cyclic; symbols: X } @counter-style y { system: cyclic; symbols: Y }");
    let ids = page.tree(&[("html", None, &[]), ("x-list", Some(0), &[])]);
    let inner = page.element("li");
    page.append_shadow(ids[1], inner);
    let setup = SheetSetup { tree: Some(ids[1]), ..SheetSetup::default() };
    page.engine.add_sheet_with("@counter-style x { system: cyclic; symbols: S }", Origin::Author, "", None, setup).unwrap();
    let mut text = |node, name: &str| page.engine.counter_text(node, &ListStyleType::Name(name.into()), 1).text;
    assert_eq!(text(inner, "x"), "S");
    assert_eq!(text(inner, "y"), "Y");
    assert_eq!(text(ids[1], "x"), "X");
}

#[test]
fn symbols_and_strings_are_written_without_a_rule() {
    let mut list = List::new("");
    let item = list.item;
    let mut text = |style: &ListStyleType, value| list.page.engine.counter_text(item, style, value);
    let symbols = ListStyleType::Symbols(SymbolsKind::Symbolic, vec!["*".into(), "+".into()]);
    assert_eq!(text(&symbols, 3), CounterText { prefix: String::new(), text: "**".into(), suffix: " ".into() });
    assert_eq!(text(&ListStyleType::Symbols(SymbolsKind::Fixed, vec!["*".into()]), 2).text, "2");
    assert_eq!(text(&ListStyleType::String("- ".into()), 2), CounterText { text: "- ".into(), ..CounterText::default() });
}

#[test]
fn list_items_keep_the_style_of_their_marker_once_the_page_has_rules_for_it() {
    let mut list = List::new("li { display: list-item } li.on::marker { color: rgb(1, 2, 3); content: 'x' }");
    let item = list.item;
    list.page.value(item, "color");
    assert!(list.page.engine.pseudo_style(item, Pseudo::Marker).is_none());
    list.page.engine.take_changes();
    list.page.set_attr(item, "class", Some("on"));
    list.page.value(item, "color");
    let style = list.page.engine.pseudo_style(item, Pseudo::Marker).unwrap();
    assert_eq!(style.value("color"), Some("rgb(1, 2, 3)".into()));
    let (changes, _) = list.page.engine.take_changes();
    assert!(changes.iter().any(|c| c.node == item && c.pseudo == Some(Pseudo::Marker)));
}
