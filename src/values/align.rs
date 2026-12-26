use cssparser::Parser;

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AlignValue {
    pub overflow: Option<&'static str>,
    pub value: &'static str,
}

#[derive(Clone, Copy)]
struct Grammar {
    auto: bool,
    normal_with_overflow: bool,
    stretch: bool,
    baseline: bool,
    distribution: bool,
    self_positions: bool,
    left_right: bool,
    legacy: bool,
    anchor_center: bool,
}

const CONTENT_POSITIONS: &[&str] = &["center", "start", "end", "flex-start", "flex-end", "flow-start", "flow-end"];
const SELF_ONLY: &[&str] = &["self-start", "self-end"];
const DISTRIBUTION: &[&str] = &["space-between", "space-around", "space-evenly", "stretch"];

fn ident(input: &mut Parser) -> PResult<String> {
    Ok(input.expect_ident()?.to_ascii_lowercase())
}

fn find(list: &[&'static str], word: &str) -> Option<&'static str> {
    list.iter().find(|w| **w == word).copied()
}

fn position(g: Grammar, word: &str) -> Option<&'static str> {
    find(CONTENT_POSITIONS, word)
        .or_else(|| if g.self_positions { find(SELF_ONLY, word) } else { None })
        .or_else(|| if g.left_right { find(&["left", "right"], word) } else { None })
}

fn parse(input: &mut Parser, g: Grammar) -> PResult<AlignValue> {
    let first = ident(input)?;
    let single = |value: &'static str| Ok(AlignValue { overflow: None, value });
    match first.as_str() {
        "auto" if g.auto => return single("auto"),
        "normal" => return single("normal"),
        "stretch" if g.stretch || g.distribution => return single("stretch"),
        "anchor-center" if g.anchor_center => return single("anchor-center"),
        "baseline" if g.baseline => return single("baseline"),
        "first" if g.baseline => {
            input.expect_ident_matching("baseline")?;
            return single("baseline");
        }
        "last" if g.baseline => {
            input.expect_ident_matching("baseline")?;
            return single("last baseline");
        }
        "legacy" if g.legacy => {
            let side = input.try_parse(ident).ok();
            return match side.as_deref() {
                None => single("legacy"),
                Some("left") => single("legacy left"),
                Some("right") => single("legacy right"),
                Some("center") => single("legacy center"),
                Some(_) => invalid(),
            };
        }
        "left" | "right" | "center" if g.legacy && input.try_parse(|i| i.expect_ident_matching("legacy")).is_ok() => {
            return single(match first.as_str() {
                "left" => "legacy left",
                "right" => "legacy right",
                _ => "legacy center",
            });
        }
        "safe" | "unsafe" => {
            let overflow: &'static str = if first == "safe" { "safe" } else { "unsafe" };
            let next = ident(input)?;
            if next == "normal" && g.normal_with_overflow {
                return Ok(AlignValue { overflow: Some(overflow), value: "normal" });
            }
            if next == "anchor-center" && g.anchor_center {
                return Ok(AlignValue { overflow: Some(overflow), value: "anchor-center" });
            }
            return match position(g, &next) {
                Some(value) => Ok(AlignValue { overflow: Some(overflow), value }),
                None => invalid(),
            };
        }
        _ => {}
    }
    if g.distribution
        && let Some(value) = find(DISTRIBUTION, &first)
    {
        return single(value);
    }
    match position(g, &first) {
        Some(value) => single(value),
        None => invalid(),
    }
}

impl ToCss for AlignValue {
    fn to_css(&self, dest: &mut String) {
        if let Some(o) = self.overflow {
            dest.push_str(o);
            dest.push(' ');
        }
        dest.push_str(self.value);
    }
}

impl AlignValue {
    fn computed(self) -> AlignValue {
        let value = match self.value {
            "flex-start" => "flow-start",
            "flex-end" => "flow-end",
            v => v,
        };
        AlignValue { overflow: self.overflow, value }
    }
}

resolved_as_computed!(AlignValue);

macro_rules! align_type {
    ($name:ident, $grammar:expr) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub struct $name(pub AlignValue);

        impl Parse for $name {
            fn parse(input: &mut Parser) -> PResult<Self> {
                Ok($name(parse(input, $grammar)?))
            }
        }

        impl ToCss for $name {
            fn to_css(&self, dest: &mut String) {
                self.0.to_css(dest);
            }
        }

        impl ToComputed for $name {
            type Computed = AlignValue;
            fn to_computed(&self, _cx: &Context) -> AlignValue {
                self.0.computed()
            }
        }
    };
}

const NONE: Grammar = Grammar {
    auto: false,
    normal_with_overflow: false,
    stretch: false,
    baseline: false,
    distribution: false,
    self_positions: false,
    left_right: false,
    legacy: false,
    anchor_center: false,
};

align_type!(AlignContent, Grammar { baseline: true, distribution: true, ..NONE });
align_type!(JustifyContent, Grammar { distribution: true, left_right: true, ..NONE });
align_type!(AlignItems, Grammar { normal_with_overflow: true, stretch: true, baseline: true, self_positions: true, ..NONE });
align_type!(AlignSelf, Grammar { auto: true, normal_with_overflow: true, stretch: true, baseline: true, self_positions: true, anchor_center: true, ..NONE });
align_type!(JustifyItems, Grammar { normal_with_overflow: true, stretch: true, baseline: true, self_positions: true, left_right: true, legacy: true, ..NONE });
align_type!(
    JustifySelf,
    Grammar { auto: true, normal_with_overflow: true, stretch: true, baseline: true, self_positions: true, left_right: true, anchor_center: true, ..NONE }
);
