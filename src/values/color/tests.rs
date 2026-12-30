use super::*;
use crate::values::Device;

fn parse(text: &str) -> Option<Color> {
    let mut p = Parser::new(text);
    p.parse_entirely(Color::parse).ok()
}

fn cx(device: &Device) -> Context<'_> {
    Context {
        device,
        font_size: 16.0,
        parent_font_size: 16.0,
        root_font_size: 16.0,
        em: 16.0,
        parent_em: 16.0,
        rem: 16.0,
        line_height: crate::values::font::ComputedLineHeight::Normal,
        parent_line_height: crate::values::font::ComputedLineHeight::Normal,
        root_line_height: crate::values::font::ComputedLineHeight::Normal,
        for_font_size: false,
        for_line_height: false,
        is_root: false,
        dark: false,
        parent_color: AbsoluteColor::BLACK,
        font: Default::default(),
        uses: Default::default(),
        base: std::cell::Cell::new(None),
        metrics: None,
        siblings: None,
        random: None,
        axes: Default::default(),
        container: None,
        anchors: None,
    }
}

#[test]
fn comma_rgb_alpha_is_a_byte_like_chrome() {
    let device = Device::default();
    let cx = cx(&device);
    let cases: &[(&str, &str)] = &[
        ("color-mix(in srgb, rgba(0,0,0,0.5), rgba(0,0,0,0.5))", "color(srgb 0 0 0 / 0.501961)"),
        ("color-mix(in srgb, rgba(0,0,0,0.3), rgba(0,0,0,0.3))", "color(srgb 0 0 0 / 0.301961)"),
        ("color-mix(in srgb, rgb(0,0,0,0.74409), rgb(0,0,0,0.74409))", "color(srgb 0 0 0 / 0.745098)"),
        ("color-mix(in srgb, rgb(0 0 0 / 0.5), rgb(0 0 0 / 0.5))", "color(srgb 0 0 0 / 0.5)"),
        ("color-mix(in srgb, rgb(0 0 0 / 0.3), rgb(0 0 0 / 0.3))", "color(srgb 0 0 0 / 0.3)"),
        ("color-mix(in srgb, hsla(120, 100%, 25%, 0.3), hsla(120, 100%, 25%, 0.3))", "color(srgb 0 0.5 0 / 0.3)"),
        ("color-mix(in srgb, rgb(79.4, 0, 0), rgb(79.4, 0, 0))", "color(srgb 0.311373 0 0)"),
        ("color-mix(in srgb, #4f4f4fbe, #4f4f4fbe)", "color(srgb 0.309804 0.309804 0.309804 / 0.745098)"),
    ];
    for (text, computed) in cases {
        let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
    }
}

#[test]
fn specified_and_computed() {
    let device = Device::default();
    let cx = cx(&device);
    let cases: &[(&str, &str, &str)] = &[
        ("red", "red", "rgb(255, 0, 0)"),
        ("RED", "red", "rgb(255, 0, 0)"),
        ("transparent", "transparent", "rgba(0, 0, 0, 0)"),
        ("#234", "rgb(34, 51, 68)", "rgb(34, 51, 68)"),
        ("rgba(2, 3, 4, 50%)", "rgba(2, 3, 4, 0.5)", "rgba(2, 3, 4, 0.5)"),
        ("#1d1d1f14", "rgba(29, 29, 31, 0.08)", "rgba(29, 29, 31, 0.08)"),
        ("#00000080", "rgba(0, 0, 0, 0.5)", "rgba(0, 0, 0, 0.5)"),
        ("#0000001f", "rgba(0, 0, 0, 0.12)", "rgba(0, 0, 0, 0.12)"),
        ("#00000001", "rgba(0, 0, 0, 0.004)", "rgba(0, 0, 0, 0.004)"),
        ("rgba(1, 2, 3, 0.123)", "rgba(1, 2, 3, 0.12)", "rgba(1, 2, 3, 0.12)"),
        ("rgba(79, 79, 79, 0.74409)", "rgba(79, 79, 79, 0.745)", "rgba(79, 79, 79, 0.745)"),
        ("hsl(0 0% 31% / 0.74409)", "rgba(79, 79, 79, 0.745)", "rgba(79, 79, 79, 0.745)"),
        ("rgba(0, 0, 0, 0.002)", "rgba(0, 0, 0, 0.004)", "rgba(0, 0, 0, 0.004)"),
        ("rgba(0, 0, 0, 0.998)", "rgba(0, 0, 0, 0.996)", "rgba(0, 0, 0, 0.996)"),
        ("rgba(0, 0, 0, 0.0001)", "rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"),
        ("color(srgb 0.3 0.3 0.3 / 0.74409)", "color(srgb 0.3 0.3 0.3 / 0.74409)", "color(srgb 0.3 0.3 0.3 / 0.74409)"),
        ("hsl(120, 100%, 50%)", "rgb(0, 255, 0)", "rgb(0, 255, 0)"),
        ("rgb(-2, 3, 4)", "rgb(0, 3, 4)", "rgb(0, 3, 4)"),
        ("rgb(20, 10, 0, -10)", "rgba(20, 10, 0, 0)", "rgba(20, 10, 0, 0)"),
        ("rgb(2.5, 3.4, 4.6)", "rgb(3, 3, 5)", "rgb(3, 3, 5)"),
        ("currentcolor", "currentcolor", "currentcolor"),
        ("light-dark(black, white)", "light-dark(black, white)", "rgb(0, 0, 0)"),
        ("lab(10 20 30)", "lab(10 20 30)", "lab(10 20 30)"),
        ("lch(10 20 30deg)", "lch(10 20 30)", "lch(10 20 30)"),
        ("color(srgb 1.00000 0.500000 0.20)", "color(srgb 1 0.5 0.2)", "color(srgb 1 0.5 0.2)"),
        (
            "color(srgb calc(0.5 + 1) calc(0.5 - 1) calc(0.5) / calc(-0.5 + 1))",
            "color(srgb calc(1.5) calc(-0.5) calc(0.5) / calc(0.5))",
            "color(srgb 1.5 -0.5 0.5 / 0.5)",
        ),
        ("color(srgb 0 0 0 / none)", "color(srgb 0 0 0 / none)", "color(srgb 0 0 0 / none)"),
        ("ActiveText", "activetext", "rgb(255, 0, 0)"),
    ];
    for (text, specified, computed) in cases {
        let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert_eq!(c.css(), *specified, "{text}");
        assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
    }
}

#[test]
fn computed_components_stay_finite() {
    let device = Device::default();
    let cx = cx(&device);
    for text in [
        "color-mix(in srgb-linear, color(srgb 1e38 0 0), red)",
        "color-mix(in oklch, color(srgb 1e38 -1e38 1e38), blue 10%)",
        "color-mix(in lab, color(xyz 3e38 3e38 3e38), lab(50 1e30 -1e30))",
        "color(display-p3 calc(infinity) calc(-infinity) calc(NaN))",
        "lch(50 calc(infinity) calc(infinity))",
    ] {
        let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
        let ComputedColor::Absolute(a) = c.to_computed(&cx) else { panic!("{text}: not absolute") };
        for v in [a.c0, a.c1, a.c2, a.alpha] {
            assert!(v.is_finite(), "{text}: {a:?}");
        }
        for v in a.to_srgb() {
            assert!(v.is_finite(), "{text}: {:?}", a.to_srgb());
        }
    }
}

#[test]
#[rustfmt::skip]
fn relative_colours() {
    let device = Device::default();
    let cx = cx(&device);
    let cases: &[(&str, &str, &str)] = &[
        ("rgba(from rebeccapurple r g b)", "rgb(from rebeccapurple r g b)", "color(srgb 0.4 0.2 0.6)"),
        (
            "rgb(from rebeccapurple 20% calc(g * .5 + g * .5) b / 50%)",
            "rgb(from rebeccapurple 20% calc((0.5 * g) + (0.5 * g)) b / 50%)",
            "color(srgb 0.2 0.2 0.6 / 0.5)",
        ),
        ("hsl(from rebeccapurple h s l)", "hsl(from rebeccapurple h s l)", "color(srgb 0.4 0.2 0.6)"),
        ("hsl(from rebeccapurple none s l)", "hsl(from rebeccapurple none s l)", "hsl(none 50% 40%)"),
        ("hsl(from rebeccapurple h s l / none)", "hsl(from rebeccapurple h s l / none)", "hsl(270 50% 40% / none)"),
        (
            "rgb(from rgb(none none none / none) r g b)",
            "rgb(from color(srgb none none none / none) r g b)",
            "color(srgb none none none / none)",
        ),
        (
            "lch(from lch(0.7 45 30 / 40%) l c 25deg / alpha)",
            "lch(from lch(0.7 45 30 / 0.4) l c 25deg / alpha)",
            "lch(0.7 45 25 / 0.4)",
        ),
        (
            "oklch(from oklch(0.7 0.45 30 / 40%) -2 -3 -400 / -500)",
            "oklch(from oklch(0.7 0.45 30 / 0.4) -2 -3 -400 / -500)",
            "oklch(0 0 320 / 0)",
        ),
        (
            "color(from color(rec2020 0.25 0.5 0.75) srgb r g b)",
            "color(from color(rec2020 0.25 0.5 0.75) srgb r g b)",
            "color(srgb -0.328686 0.491201 0.761852)",
        ),
        (
            "hwb(from lab(100 104.3 -50.9) h w b)",
            "hwb(from lab(100 104.3 -50.9) h w b)",
            "color(srgb 1.5935 0.587759 1.40555)",
        ),
    ];
    for (text, specified, computed) in cases {
        let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert_eq!(c.css(), *specified, "{text}");
        assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
    }
    for text in [
        "rgb(from red calc(r / 0) calc(g * infinity) b)",
        "oklch(from red l calc(c * infinity) calc(h / 0) / calc(alpha * infinity))",
    ] {
        let c = parse(text).unwrap_or_else(|| panic!("{text}"));
        let ComputedColor::Absolute(a) = c.to_computed(&cx) else { panic!("{text}: not absolute") };
        assert!([a.c0, a.c1, a.c2, a.alpha].iter().chain(a.to_srgb().iter()).all(|v| v.is_finite()), "{text}: {a:?}");
    }
    for (text, specified, computed) in [
        ("alpha(from red / 50%)", "alpha(from red / 50%)", "color(srgb 1 0 0 / 0.5)"),
        (
            "alpha(from rgba(255, 0, 0, 0.8) / calc(alpha + 0.1))",
            "alpha(from rgba(255, 0, 0, 0.8) / calc(0.1 + alpha))",
            "color(srgb 1 0 0 / 0.9)",
        ),
        (
            "alpha(from color(display-p3 1 0 0) / 0.5)",
            "alpha(from color(display-p3 1 0 0) / 0.5)",
            "color(display-p3 1 0 0 / 0.5)",
        ),
        ("alpha(from red / none)", "alpha(from red / none)", "color(srgb 1 0 0 / none)"),
        ("contrast-color(white)", "contrast-color(white)", "rgb(0, 0, 0)"),
        ("contrast-color(navy)", "contrast-color(navy)", "rgb(255, 255, 255)"),
        ("contrast-color(color(srgb -10 -10 -10))", "contrast-color(color(srgb -10 -10 -10))", "rgb(255, 255, 255)"),
    ] {
        let c = parse(text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(c.css(), specified, "{text}");
        assert_eq!(c.to_computed(&cx).css(), computed, "{text}");
    }
    for bad in [
        "alpha(red / 0.5)",
        "alpha(from red)",
        "alpha(from red / r)",
        "rgb(from red r g)",
        "rgb(from red r g b alpha)",
        "rgb(from red h s l)",
        "rgb(from red calc(x) g b)",
        "rgb(from r g b)",
        "hsl(from red h 10px l)",
    ] {
        assert!(parse(bad).is_none(), "{bad}");
    }
    let current = parse("hsl(from currentcolor calc((h / 360) * 360deg) s l)").unwrap_or_else(|| panic!("parse"));
    let computed = current.to_computed(&cx);
    assert!(matches!(computed, ComputedColor::Relative(_)), "{computed:?}");
    let purple = AbsoluteColor::rgb_u32(0x663399);
    let mut out = String::new();
    computed.resolve(&purple).write(&mut out);
    assert_eq!(out, "color(srgb 0.4 0.2 0.6)");
}

#[test]
fn mixes() {
    let device = Device::default();
    let cx = cx(&device);
    let cases: &[(&str, &str)] = &[
        ("color-mix(in lch, lch(10 20 30deg) 25%, lch(50 60 70deg) 75%)", "lch(40 50 60)"),
        ("color-mix(in lab, lab(10 20 30 / .4), lab(50 60 70 / .8) 25%)", "lab(26 36 46 / 0.5)"),
        ("color-mix(in hsl, hsl(50deg 50% 50%), hsl(330deg 50% 50%))", "color(srgb 0.75 0.333333 0.25)"),
        ("color-mix(in lch decreasing hue, red, transparent)", "lch(54.2905 106.837 40.8577 / 0.5)"),
        ("color-mix(in oklch, oklch(0.1 0.2 30deg), oklch(0.5 0.6 none))", "oklch(0.3 0.4 30)"),
    ];
    for (text, computed) in cases {
        let c = parse(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert_eq!(c.to_computed(&cx).css(), *computed, "{text}");
    }
}

#[test]
fn the_device_accent_drives_accentcolor_and_its_text() {
    let computed = |device: &Device, text: &str| parse(text).unwrap().to_computed(&cx(device)).css();
    let unset = Device::default();
    assert_eq!(computed(&unset, "AccentColor"), "rgb(0, 117, 255)");
    assert_eq!(computed(&unset, "AccentColorText"), "rgb(255, 255, 255)");
    let light = Device { accent: Some([255, 214, 10]), ..Device::default() };
    assert_eq!(computed(&light, "AccentColor"), "rgb(255, 214, 10)");
    assert_eq!(computed(&light, "AccentColorText"), "rgb(0, 0, 0)");
    let dark = Device { accent: Some([0, 64, 128]), ..Device::default() };
    assert_eq!(computed(&dark, "accentcolor"), "rgb(0, 64, 128)");
    assert_eq!(computed(&dark, "AccentColorText"), "rgb(255, 255, 255)");
    assert_eq!(computed(&unset, "Canvas"), "rgb(255, 255, 255)");
    assert_eq!(computed(&dark, "Canvas"), "rgb(255, 255, 255)");
}
