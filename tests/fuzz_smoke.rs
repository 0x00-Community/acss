#![cfg(test)]

// Runs the fuzz targets' property checks (tests/fuzz_props) on stable over seeded random token soup,
// so they are exercised on every `cargo test`; the long runs use cargo-fuzz (fuzz/).
mod fuzz_props;

use acss::properties::{LonghandId, ShorthandId};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

fn iterations(default: usize) -> usize {
    let count = std::env::var("FUZZ_ITERATIONS").map_or(default, |v| v.parse().expect("FUZZ_ITERATIONS must be a positive integer"));
    assert!(count > 0, "FUZZ_ITERATIONS must be positive");
    count
}

fn seed(default: u64) -> Rng {
    Rng(std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(default).max(1))
}

const TOKENS: &[&str] = &[
    "& &, & & {",
    "&",
    "> ",
    "counter(a, upper-roman)",
    "counters(a, \".\")",
    "open-quote",
    "reversed(a)",
    "\"x\"",
    "repeat(auto-fill, minmax(1px, 1fr))",
    "repeat(2147483647, [a] 1px [b])",
    "subgrid",
    "[a b]",
    "span",
    "1fr",
    "\"a a\" \"b .\"",
    "/",
    "inset",
    "rect(1px, auto, 3e38px, -3e38px)",
    "strict",
    "paint",
    "thin",
    "both-edges",
    "linear(0, 1e38 50% 1e30%, 1)",
    "steps(4, jump-none)",
    "cubic-bezier(0, 3e38, 1, -3e38)",
    "allow-discrete",
    "infinite",
    "paused",
    "\"none\"",
    "translate(1px, 2%)",
    "rotate3d(1, 0, 0, 1turn)",
    "matrix(1, 0, 0, 1, 3e38, -3e38)",
    "scale(200%)",
    "perspective(1px)",
    "x",
    "left",
    "top",
    "path(\"m 3e38 3e38 l 3e38 3e38 h 3e38 v -3e38 a 1 1 0 0 1 3e38 3e38 z\")",
    "path(\"M 1 2 q 3 4 5 6 t 7 8 s 1 2 3 4 Z\")",
    "context-fill",
    "markers",
    "stroke",
    "fill",
    "url(a)",
    "0",
    "1",
    "-1",
    "2.5",
    "1e3",
    "100%",
    "-50%",
    "10px",
    "2em",
    "3rem",
    "1vw",
    "45deg",
    "1turn",
    "0.5s",
    "2x",
    "auto",
    "none",
    "normal",
    "inherit",
    "initial",
    "unset",
    "revert",
    "revert-layer",
    "red",
    "url(a.png)",
    "linear-gradient(",
    "repeating-radial-gradient(",
    "conic-gradient(from 10deg at",
    "circle",
    "farthest-side",
    "to left top",
    "in oklch longer hue",
    ")",
    "/",
    ",",
    "repeat-x",
    "border-area",
    "x-start",
    "bottom 10%",
    "@namespace svg url(http://www.w3.org/2000/svg);",
    "svg|",
    "*|",
    "symbols(cyclic \"a\"",
    "disclosure-open",
    "inside",
    "@property --p",
    "syntax: \"<length>\";",
    "syntax: \"*\";",
    "syntax: \"<color>+ | foo\";",
    "inherits: false;",
    "initial-value:",
    "var(--p)",
    "#abc",
    "#11223344",
    "currentcolor",
    "transparent",
    "calc(",
    "min(",
    "max(",
    "clamp(",
    "sign(",
    "progress(",
    "no-clamp",
    "random(",
    "random(--x, 1px, 2px)",
    "random(fixed 0.5, 1px, 2px, 1px)",
    "element-scoped",
    "property-index-scoped",
    "round(",
    "var(",
    "env(",
    "attr(",
    "inherit(",
    "--x",
    "--y",
    "rgb(",
    "hsl(",
    "lab(",
    "oklch(",
    "color(",
    "srgb",
    "color-mix(",
    "from",
    "rgb(from currentcolor r g b / alpha)",
    "oklch(from red calc(l * 2) c h)",
    "calc(r / 0)",
    "calc(h * infinity)",
    "alpha",
    "in",
    "light-dark(",
    ")",
    ",",
    "/",
    "*",
    " + ",
    " - ",
    "+",
    "-",
    " ",
    "  ",
    "!important",
    "{",
    "}",
    "[",
    "]",
    "(",
    ";",
    ":",
    "\"str\"",
    "'q'",
    "\\",
    "\\31 ",
    "u+",
    "@media",
    "@supports",
    "@layer",
    "@import",
    "@keyframes",
    "url(",
    "a",
    "div",
    ".a",
    "#x",
    "*",
    ">",
    "~",
    "|",
    "^=",
    "$=",
    "*=",
    "=",
    ":is(",
    ":where(",
    ":not(",
    ":has(",
    ":nth-child(",
    "2n+1",
    "of",
    "::before",
    ":hover",
    "&",
    "infinity",
    "NaN",
    "e",
    "pi",
    "monospace",
    "serif",
    "bold",
    "italic",
    "solid",
    "dashed",
    "thin",
    "thick",
    "flex",
    "grid",
    "inline-block",
    "center",
    "start",
    "safe",
    "baseline",
    "space-between",
];

fn soup(rng: &mut Rng, max: usize) -> String {
    let n = rng.below(max) + 1;
    (0..n).map(|_| rng.pick(TOKENS)).collect()
}

fn property(rng: &mut Rng) -> String {
    match rng.below(4) {
        0 => ShorthandId::ALL[rng.below(ShorthandId::ALL.len())].name().to_owned(),
        1 => "--custom".to_owned(),
        _ => LonghandId::ALL[rng.below(LonghandId::COUNT)].name().to_owned(),
    }
}

#[test]
fn declarations() {
    let mut rng = seed(0x9e37_79b9_7f4a_7c15);
    for _ in 0..iterations(4000) {
        let text = format!("{}:{}", property(&mut rng), soup(&mut rng, 8));
        fuzz_props::declaration(text.as_bytes());
    }
}

#[test]
fn stylesheets() {
    let mut rng = seed(0x2545_f491_4f6c_dd1d);
    for _ in 0..iterations(1500) {
        let mut css = String::new();
        for _ in 0..rng.below(6) + 1 {
            if rng.below(4) == 0 {
                css.push_str(&format!("@property --p{} {{ {} }} ", rng.below(3), soup(&mut rng, 6)));
            }
            css.push_str(&soup(&mut rng, 4));
            css.push_str(" { ");
            for _ in 0..rng.below(4) {
                css.push_str(&format!("{}: {}; ", property(&mut rng), soup(&mut rng, 6)));
            }
            css.push_str("} ");
        }
        fuzz_props::stylesheet(css.as_bytes());
    }
}

#[test]
fn selectors() {
    let mut rng = seed(0x1234_5678_9abc_def1);
    for _ in 0..iterations(6000) {
        fuzz_props::selector(soup(&mut rng, 7).as_bytes());
    }
}

#[test]
fn custom_maps_match_a_flat_model() {
    let mut rng = seed(0x3c6e_f372_fe94_f82b);
    for _ in 0..iterations(2000) {
        let len = rng.below(600) + 20;
        let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        fuzz_props::custom_map(&bytes);
    }
}

#[test]
fn cached_substitution_equals_uncached() {
    let mut rng = seed(0x510e_527f_ade6_82d1);
    for _ in 0..iterations(300) {
        let len = rng.below(300) + 40;
        let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if let Err(panic) = std::panic::catch_unwind(|| fuzz_props::substitution(&bytes)) {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/substitution-failure.bin");
            let _ = std::fs::write(path, &bytes);
            eprintln!("failing input written to {path}");
            std::panic::resume_unwind(panic);
        }
    }
}

fn incremental_inputs(rng: &mut Rng, count: usize, kind: impl Fn(u8) -> u8) {
    for _ in 0..count {
        let len = rng.below(1200) + 300;
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if let Some(first) = bytes.first_mut() {
            *first = kind(*first);
        }
        if let Err(panic) = std::panic::catch_unwind(|| fuzz_props::incremental(&bytes)) {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/incremental-failure.bin");
            let _ = std::fs::write(path, &bytes);
            eprintln!("failing input written to {path}; replay with INC_REPLAY={path}");
            std::panic::resume_unwind(panic);
        }
    }
}

#[test]
fn incremental_equals_from_scratch() {
    let mut rng = seed(0x6a09_e667_f3bc_c908);
    incremental_inputs(&mut rng, iterations(60), |first| first & !2);
}

#[test]
fn incremental_with_animations_equals_the_full_restyle_reference() {
    let mut rng = seed(0xbb67_ae85_84ca_a73b);
    incremental_inputs(&mut rng, iterations(60), |first| first | 2);
}

#[test]
fn incremental_with_form_controls_equals_the_references() {
    let mut rng = seed(0x3c6e_f372_fe94_f82b);
    incremental_inputs(&mut rng, iterations(60), |first| (first | 0xfc) & !1);
}

#[test]
fn incremental_with_document_settings_equals_the_references() {
    let mut rng = seed(0xa54f_f53a_5f1d_36f1);
    incremental_inputs(&mut rng, iterations(60), |first| first | 0xfd);
}

fn replays_in_time(input: &str, replay: impl Fn()) {
    let limit = std::time::Duration::from_secs(5);
    let in_time = (0..3).any(|_| {
        let started = std::time::Instant::now();
        replay();
        started.elapsed() <= limit
    });
    assert!(in_time, "the {input} input took over {limit:?} three times");
}

#[test]
fn incremental_replay() {
    if let Some(path) = std::env::var_os("INC_REPLAY") {
        fuzz_props::incremental(&std::fs::read(path).unwrap());
        return;
    }
    let repeated = include_bytes!("data/fuzz/incremental-repeated-declarations-timeout.bin");
    replays_in_time("repeated declarations", || fuzz_props::incremental(repeated));
}

#[test]
fn cases_found_by_cargo_fuzz() {
    let slow = include_bytes!("data/fuzz/declaration-all-var-timeout.bin");
    replays_in_time("all: var()", || fuzz_props::declaration(slow));
    fuzz_props::declaration("--\u{1c}: :".as_bytes());
    fuzz_props::declaration(b"transition:inf4\0");
    fuzz_props::declaration(b"animation:\"\0\0\0r\0\0@BZ+B ");
    for name in [
        "will-change",
        "container-name",
        "container",
        "view-transition-name",
        "view-transition-class",
        "font-palette",
        "animation",
        "grid-area",
        "counter-reset",
    ] {
        fuzz_props::declaration(format!("{name}:inf4").as_bytes());
        fuzz_props::declaration(format!("{name}:--NaNx").as_bytes());
        fuzz_props::stylesheet(format!("* {{ {name}: infx }}").as_bytes());
    }
    fuzz_props::declaration(b"font-variant-alternates:styleset(inf2, NaN3)");
    fuzz_props::declaration(b"font-variant:swash(infinite)");
    fuzz_props::declaration(b"offset:ray(0deg) 1e39px");
    fuzz_props::declaration(b"clip-path:shape(from 1e39px 0, line to 1e39% 0)");
    fuzz_props::declaration(b"transform:rotate(1e39 1e39 -1e39) translate(1e38-1e38) scale(1e39)");
    fuzz_props::declaration(format!("transform:{}", "scale(2)".repeat(2000)).as_bytes());
    fuzz_props::declaration(format!("d:M 0 0{}", " L 1e39 -1e39".repeat(70_000)).as_bytes());
    fuzz_props::declaration(b"x:1e39");
    fuzz_props::declaration(b"font-style:oblique 1e39");
    fuzz_props::selector(":scoPe".as_bytes());
    fuzz_props::selector(format!(":is(a:{}b", "(".repeat(70)).as_bytes());
    fuzz_props::selector(&[b":is(idte\n:visite:is(ited\n:vis:".as_slice(), "(".repeat(67).as_bytes(), b"vis\xe9tedisi"].concat());
    fuzz_props::selector(b"\xa3\x9c\x3a\x69\x73\x28\x65\xb6\xff\xff\xff\x3a\x76\x69\x73\x69\x74\x65\x76\x69\x73\x69\x74\x2b\x2a\x2c\x0a\x2a\x0a\x2a\x2b\x2a\x2c\x0a\x2a\x0a\x2a\x0a\x2a\x2b\x2a\x2c\x0b\x00\x00\x00\x00\x74\x2b\x2a\x2c\x0a\x2a\x00\x00\x00\x0a\x69\xff\x7b\x5b\x00\x00\x7f\x2a\x00\x00\x79\x69\x69\x5d");
    fuzz_props::declaration(format!("--x:{}", "(".repeat(70)).as_bytes());
    fuzz_props::selector(b":is(a, *[_='b;,,\r\n\n");
    fuzz_props::selector(b":where(f(\"x \n ");
    fuzz_props::selector(b"\xfa.p:lang('");
    fuzz_props::selector(b":lang(\"\", en)");
    fuzz_props::selector(b"\x00\x09\x3a\x69\x73\x28\x59\x00\x00\x00\x00\x7e\x35\x00\x00\x00\x00\x06\x24\x23\x64\x23\xd2\x03\x72\xff\x02\xdc\x2a\xfd\x8d\x2c\x2c\x2c\x2c\x2c\x0c\x2c\x2a\x5b\x5f\x3d\x27\x22\x95\x00\x00\x00\x22\x22\x22\x22\x22\x22\x7b\x7b\x7b\x7b\x7b\x7b\x7b\x7b\x22\x22\x22\x22\x22\x00\x00\x22\x22\x22\x22\x22\x22\x7b\x7b\x7b\x7b\x7b\x7b\x7b\x7b\x22\x22\x22\x22\x22\x22\x22\x22\x7b\x7b\x7b\x7b\xfc\x22\x7b\x7b\x7b\x7b\x7b\x5e\xfc\x5e\x22\x22\x22\x22\xfc\x22\x5e\x5e\x69\x2f\x2a\x23\x00\x00\x00\x2c\x7b\x2c\x2c\x3c\x2c\x2c\x2c\x2c\x2c\x2a\x2f\x8b\x2a\x2f\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x83\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x83\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x8b\x5e\x8b\x8b\x8b\x8b\x3b\x2c\x2c\x0d\x0a\x0a");
}
