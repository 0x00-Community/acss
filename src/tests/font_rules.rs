use std::sync::Arc;

use super::Page;
use crate::values::ToCss;
use crate::{CssRuleInfo, FontPaletteColors, FontRules};

fn attribute(info: &CssRuleInfo, name: &str) -> String {
    info.attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()).unwrap_or_default()
}

fn palette(body: &str) -> [String; 3] {
    let mut page = Page::new();
    let sheet = page.sheet(&format!("@font-palette-values --a {{ {body} }}"));
    let info = page.engine.rule_info(sheet, &[0]).unwrap();
    ["fontFamily", "basePalette", "overrideColors"].map(|name| attribute(&info, name))
}

#[test]
fn a_palette_keeps_valid_descriptors_only() {
    for (body, want) in [
        ("font-family: foo; font-family: bar; base-palette: 1; base-palette: \"baz\"; base-palette: 2", ["bar", "2", ""]),
        ("override-colors: 3 #123, 3 rgb(68 85 102)", ["", "", "3 rgb(17, 34, 51), 3 rgb(68, 85, 102)"]),
        ("override-colors: 0 green; font-weight: 400", ["", "", "0 green"]),
        ("override-colors: 0 color-mix(in lch, red, blue)", ["", "", "0 color-mix(in lch, red, blue)"]),
        ("font-family: a, serif; base-palette: ident; override-colors: 0 canvas", ["", "", ""]),
        ("base-palette: -1; override-colors: -1 red", ["", "", ""]),
        ("base-palette: inherit; override-colors: 0 currentcolor", ["", "", ""]),
        ("base-palette: random(1, 2); override-colors: random(1, 2) red", ["", "", ""]),
        ("base-palette: 1 2; override-colors: 0 light-dark(white, black)", ["", "", ""]),
        ("base-palette: sibling-index(); override-colors: 0 color-mix(in lch, red, color-mix(in lch, currentcolor, black))", ["", "", ""]),
        ("base-palette: dark; override-colors: 0 #123, 1", ["", "dark", ""]),
    ] {
        assert_eq!(palette(body), want.map(str::to_owned), "{body}");
    }
}

#[test]
fn a_palette_is_named_by_any_dashed_identifier() {
    let mut page = Page::new();
    let sheet = page.sheet("@font-palette-values -- {} @font-palette-values --\\{ {} @font-palette-values A {} @font-palette-values --B {}");
    let names: Vec<String> = (0..3).map(|at| attribute(&page.engine.rule_info(sheet, &[at]).unwrap(), "name")).collect();
    assert_eq!(names, ["--", "--{", "--B"]);
}

fn rules(css: &str) -> Arc<FontRules> {
    let mut page = Page::new();
    page.sheet(css);
    page.engine.font_rules()
}

fn features(css: &str, alternates: &str) -> String {
    let mut page = Page::new();
    page.sheet(&format!("{css} div {{ font-variant-alternates: {alternates} }}"));
    let ids = page.tree(&[("div", None, &[])]);
    page.engine.restyle(&page.dom);
    let style = page.engine.style(ids[0]).unwrap();
    let fonts = page.engine.font_rules();
    let list = fonts.alternates(style.groups.font_variant_alternates(), "Fancy");
    list.iter().map(|(tag, value)| format!("{}={value}", String::from_utf8_lossy(tag))).collect::<Vec<_>>().join(" ")
}

#[test]
fn names_of_alternates_are_the_features_of_the_family() {
    let css = "@font-feature-values fancy, other {
        @styleset { a: 1 4; b: 2; c: 21 }
        @character-variant { a: 3; b: 12 5 }
        @stylistic { a: 7 }
        @swash { a: 2 }
        @ornaments { a: 6 }
        @annotation { a: 8 }
    }";
    for (value, want) in [
        ("normal", ""),
        ("historical-forms", "hist=1"),
        ("styleset(a, b, c)", "ss01=1 ss04=1 ss02=1"),
        ("character-variant(a, b)", "cv03=1 cv12=5"),
        ("stylistic(a) swash(a)", "salt=7 swsh=2 cswh=2"),
        ("ornaments(a) annotation(a)", "ornm=6 nalt=8"),
        ("styleset(A)", ""),
    ] {
        assert_eq!(features(css, value), want, "{value}");
    }
    assert_eq!(features("@font-feature-values another { @styleset { a: 1 } }", "styleset(a)"), "");
}

#[test]
fn feature_values_of_several_rules_are_joined_in_the_order_of_layers() {
    let css = "@layer one, two;
        @layer two { @font-feature-values Fancy { @styleset { a: 1; b: 1 } } }
        @layer one { @font-feature-values Fancy { @styleset { a: 2; c: 3 } } }";
    assert_eq!(features(css, "styleset(a, b, c)"), "ss01=1 ss01=1 ss03=1");
}

fn colors(css: &str, value: &str) -> String {
    let mut page = Page::new();
    page.sheet(&format!("{css} div {{ font-palette: {value} }}"));
    let ids = page.tree(&[("div", None, &[])]);
    page.engine.restyle(&page.dom);
    let style = page.engine.style(ids[0]).unwrap();
    let of = |light, dark, colors: [u32; 2]| FontPaletteColors { light, dark, colors: colors.map(crate::values::color::AbsoluteColor::rgb_u32).to_vec() };
    let font = [of(false, false, [0xff0000, 0x00ff00]), of(true, false, [0xffffff, 0xeeeeee]), of(false, true, [0x000000, 0x111111])];
    let found = page.engine.font_rules().palette(style.groups.font_palette(), "FANCY", &font).unwrap();
    found.iter().map(ToCss::css).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_palette_is_found_by_name_and_family() {
    let css = "@font-palette-values --a { font-family: other, fancy; base-palette: 2; override-colors: 1 blue, 9 red }
        @font-palette-values --b { font-family: other; base-palette: 2 }
        @font-palette-values --c { font-family: Fancy; base-palette: light }
        @font-palette-values --c { font-family: Fancy; base-palette: 7; override-colors: 0 lime, 0 navy }
        @font-palette-values --d { base-palette: 2 }";
    for (value, want) in [
        ("normal", "rgb(255, 0, 0) rgb(0, 255, 0)"),
        ("light", "rgb(255, 255, 255) rgb(238, 238, 238)"),
        ("dark", "rgb(0, 0, 0) rgb(17, 17, 17)"),
        ("--a", "rgb(0, 0, 0) rgb(0, 0, 255)"),
        ("--b", "rgb(255, 0, 0) rgb(0, 255, 0)"),
        ("--c", "rgb(0, 0, 128) rgb(0, 255, 0)"),
        ("--d", "rgb(255, 0, 0) rgb(0, 255, 0)"),
        ("--none", "rgb(255, 0, 0) rgb(0, 255, 0)"),
        ("palette-mix(in srgb, --a, light)", "color(srgb 0.5 0.5 0.5) color(srgb 0.466667 0.466667 0.966667)"),
    ] {
        assert_eq!(colors(css, value), want, "{value}");
    }
}

#[test]
fn a_new_rule_makes_new_font_rules_and_nothing_else_does() {
    let mut page = Page::new();
    let sheet = page.sheet("div { color: red }");
    let before = page.engine.font_rules();
    page.engine.insert_rule(sheet, &[], "p { color: red }", 1).unwrap();
    assert!(Arc::ptr_eq(&before, &page.engine.font_rules()));
    page.engine.insert_rule(sheet, &[], "@font-palette-values --a { font-family: a }", 2).unwrap();
    let added = page.engine.font_rules();
    assert_ne!(before, added);
    page.engine.delete_rule(sheet, &[], 2).unwrap();
    assert_eq!(before, page.engine.font_rules());
    assert_eq!(rules(""), before);
}

#[test]
fn palettes_are_mixed_while_they_move() {
    let mut page = Page::new();
    page.sheet("div { font-palette: light; transition: font-palette 100ms linear } .b { font-palette: dark }");
    let ids = page.tree(&[("div", None, &[])]);
    page.engine.set_time(0.0);
    page.engine.restyle(&page.dom);
    page.set_attr(ids[0], "class", Some("b"));
    page.engine.restyle(&page.dom);
    let mut at = |ms: f64| {
        page.engine.set_time(ms);
        page.engine.restyle(&page.dom);
        page.value(ids[0], "font-palette")
    };
    assert_eq!(at(30.0), "palette-mix(light 70%, dark 30%)");
    assert_eq!(at(100.0), "dark");
}

#[test]
fn a_width_in_percent_is_a_keyword_in_the_shorthand_only() {
    let mut block = crate::properties::DeclarationBlock::parse("font: medium serif; font-stretch: ultra-condensed");
    for (value, own, all) in [
        ("50%", "50%", "ultra-condensed medium serif"),
        ("101%", "101%", ""),
        ("calc(50%)", "calc(50%)", "ultra-condensed medium serif"),
        ("calc(50% + 25% * sign(100em - 1px))", "calc(50% + (25% * sign(100em - 1px)))", ""),
        ("normal", "normal", "medium serif"),
    ] {
        assert!(block.set_property("font-stretch", value, ""), "{value}");
        assert_eq!([block.property_value("font-stretch"), block.property_value("font")], [own, all], "{value}");
    }
}
