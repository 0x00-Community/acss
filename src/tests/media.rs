use super::{Page, Spec, page_of};
use crate::{ColorGamut, Device, Engine};

const LIST: &[Spec] = &[("html", None, &[]), ("p", Some(0), &[])];

fn engine(device: Device) -> Engine {
    let mut engine = Engine::new();
    engine.set_device(device);
    engine
}

fn check(engine: &Engine, cases: &[(&str, bool)]) {
    for (query, want) in cases {
        assert_eq!(engine.media_matches(query), *want, "{query}");
    }
}

#[test]
fn every_feature_answers_for_a_screen() {
    let e = engine(Device { width: 800.0, height: 600.0, dppx: 2.0, ..Device::default() });
    assert_eq!(e.device().width, 800.0);
    check(
        &e,
        &[
            ("screen", true),
            ("print", false),
            ("(width: 800px)", true),
            ("(device-width: 800px)", true),
            ("(height: 600px)", true),
            ("(device-height: 601px)", false),
            ("(aspect-ratio: 4/3)", true),
            ("(device-aspect-ratio: 16/9)", false),
            ("(orientation: landscape)", true),
            ("(orientation: portrait)", false),
            ("(resolution: 2dppx)", true),
            ("(resolution: 2x)", true),
            ("(resolution: 192dpi)", true),
            ("(min-resolution: 75dpcm)", true),
            ("(min-resolution: 76dpcm)", false),
            ("(color)", true),
            ("(color: 8)", true),
            ("(color-index)", false),
            ("(color-index: 0)", true),
            ("(monochrome)", false),
            ("(monochrome: 0)", true),
            ("(grid)", false),
            ("(grid: 0)", true),
            ("(prefers-color-scheme: light)", true),
            ("(prefers-color-scheme: dark)", false),
            ("(prefers-reduced-motion)", false),
            ("(prefers-reduced-motion: no-preference)", true),
            ("(prefers-reduced-transparency)", false),
            ("(prefers-reduced-data)", false),
            ("(prefers-reduced-data: no-preference)", true),
            ("(prefers-contrast)", false),
            ("(prefers-contrast: no-preference)", true),
            ("(forced-colors)", false),
            ("(forced-colors: none)", true),
            ("(inverted-colors: inverted)", false),
            ("(hover)", true),
            ("(any-hover: none)", false),
            ("(pointer: fine)", true),
            ("(any-pointer: coarse)", false),
            ("(scripting: enabled)", true),
            ("(scripting: none)", false),
            ("(update: fast)", true),
            ("(update: none)", false),
            ("(overflow-block: scroll)", true),
            ("(overflow-block: paged)", false),
            ("(overflow-inline: scroll)", true),
            ("(overflow-inline)", true),
            ("(color-gamut: srgb)", true),
            ("(color-gamut: p3)", false),
            ("(dynamic-range: standard)", true),
            ("(dynamic-range: high)", false),
            ("(video-dynamic-range: high)", false),
            ("(display-mode: browser)", true),
            ("(display-mode: fullscreen)", false),
        ],
    );
}

#[test]
fn every_feature_follows_the_device() {
    let e = engine(Device {
        width: 600.0,
        height: 600.0,
        dark: true,
        reduced_motion: true,
        more_contrast: true,
        print: true,
        hover: false,
        fine_pointer: false,
        reduced_transparency: true,
        color_gamut: ColorGamut::P3,
        high_dynamic_range: true,
        ..Device::default()
    });
    check(
        &e,
        &[
            ("print", true),
            ("screen", false),
            ("(orientation: portrait)", true),
            ("(prefers-color-scheme: dark)", true),
            ("(prefers-reduced-motion)", true),
            ("(prefers-reduced-transparency: reduce)", true),
            ("(prefers-contrast)", true),
            ("(prefers-contrast: more)", true),
            ("(prefers-contrast: less)", false),
            ("(hover)", false),
            ("(any-hover: none)", true),
            ("(pointer: coarse)", true),
            ("(pointer: fine)", false),
            ("(pointer)", true),
            ("(update)", false),
            ("(update: none)", true),
            ("(overflow-block: paged)", true),
            ("(color-gamut: srgb)", true),
            ("(color-gamut: p3)", true),
            ("(color-gamut: rec2020)", false),
            ("(dynamic-range: standard)", true),
            ("(dynamic-range: high)", true),
        ],
    );
}

#[test]
fn ranges_compare_from_either_side() {
    check(
        &engine(Device { width: 800.0, height: 0.0, ..Device::default() }),
        &[
            ("(width = 800px)", true),
            ("(800px = width)", true),
            ("(801px = width)", false),
            ("(width >= 800px)", true),
            ("(width > 800px)", false),
            ("(800px <= width)", true),
            ("(800px < width)", false),
            ("(800px >= width)", true),
            ("(800px > width)", false),
            ("(801px > width)", true),
            ("(400px < width < 900px)", true),
            ("(400px < width < 800px)", false),
            ("(400px < width <= 800px)", true),
            ("(900px > width > 400px)", true),
            ("(900px >= width >= 801px)", false),
            ("(400px < width > 900px)", false),
            ("(400px = width = 900px)", false),
            ("(width: calc(700px + 100px))", true),
            ("(width: 50em)", true),
            ("(color >= calc(2 * 4))", true),
            ("(resolution < calc(1dppx + 1dppx))", true),
            ("(min-aspect-ratio: 1000/1)", true),
            ("(min-aspect-ratio: 1/0)", true),
        ],
    );
}

#[test]
fn unknown_conditions_are_neither_true_nor_false() {
    check(
        &engine(Device::default()),
        &[
            ("(no-such-feature)", false),
            ("not (no-such-feature)", false),
            ("(no-such-feature) or (color)", true),
            ("(no-such-feature) and (color)", false),
            ("not ((no-such-feature) and (color: 0))", true),
            ("not ((no-such-feature) or (color))", false),
            ("not ((no-such-feature) or (color: 0))", false),
            ("no-such-function(1)", false),
            ("(orientation: 3px)", false),
            ("not (orientation: 3px)", false),
            ("not print", true),
            ("not screen", false),
            ("only screen and (color)", true),
            ("no-such-type", false),
            ("not no-such-type", true),
            ("print, (color)", true),
            ("print, (monochrome)", false),
            ("", true),
            ("&, print", false),
            ("&, screen", true),
            ("(color) and (grid) or (color)", false),
            ("not", false),
            ("not (color) and (color)", false),
        ],
    );
}

#[test]
fn queries_serialize_like_cssom() {
    let e = Engine::new();
    for (query, want) in [
        ("", ""),
        ("  SCREEN  ", "screen"),
        ("(MIN-WIDTH:100px)", "(min-width: 100px)"),
        ("(max-width: 1.50em)", "(max-width: 1.5em)"),
        ("only Screen and (color)", "only screen and (color)"),
        ("not print", "not print"),
        ("all and (color)", "(color)"),
        ("not all and (color)", "not all and (color)"),
        ("screen,print", "screen, print"),
        ("(100px<=width<200px)", "(100px <= width < 200px)"),
        ("(width>=100px)", "(width >= 100px)"),
        ("(aspect-ratio:16/9)", "(aspect-ratio: 16 / 9)"),
        ("(min-resolution:2dppx)", "(min-resolution: 2dppx)"),
        ("(resolution:300DPI)", "(resolution: 300dpi)"),
        ("not (color)", "not (color)"),
        ("((color) or (grid)) and (hover)", "((color) or (grid)) and (hover)"),
        ("&, print", "not all, print"),
    ] {
        assert_eq!(e.media_text(query), want, "{query}");
    }
}

#[test]
fn a_query_sized_by_the_viewport_follows_a_resize() {
    for css in [
        "@media (width > calc(100vh + 1px)) { p { color: red } }",
        "@media (width > 100vh) { p { color: red } }",
        "@media not (width <= max(100vh, 1px)) { p { color: red } }",
        "@media (color) and (100vh < width) { p { color: red } }",
    ] {
        let (mut p, ids): (Page, _) = page_of(css, LIST);
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)", "{css}");
        p.engine.set_device(Device { height: 900.0, ..Device::default() });
        assert_eq!(p.value(ids[1], "color"), "rgb(0, 0, 0)", "{css}");
        p.engine.set_device(Device::default());
        assert_eq!(p.value(ids[1], "color"), "rgb(255, 0, 0)", "{css}");
        p.assert_clean();
    }
}
