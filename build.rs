use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Longhand {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    value: Option<String>,
    keywords: Option<Vec<String>>,
    keyword_type: Option<String>,
    #[serde(default)]
    keyword_aliases: BTreeMap<String, String>,
    #[serde(default)]
    ua_keywords: Vec<String>,
    #[serde(default)]
    ua_aliases: BTreeMap<String, String>,
    initial: String,
    inherited: bool,
    group: Option<String>,
    animation: String,
    affects: String,
    #[serde(default)]
    early: bool,
    #[serde(default)]
    direct: bool,
    #[serde(default)]
    resolved: Option<String>,
    logical: Option<Side>,
    physical: Option<Side>,
    #[serde(default)]
    anchor_functions: Vec<String>,
    spec: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Side {
    group: String,
    side: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shorthand {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    longhands: Vec<String>,
    #[serde(default)]
    resets: Vec<String>,
    #[serde(default)]
    legacy: bool,
    #[serde(default = "folds_by_default")]
    folds: bool,
    form: String,
    spec: String,
}

fn folds_by_default() -> bool {
    true
}

#[derive(Deserialize)]
struct LonghandFile {
    longhand: Vec<Longhand>,
}

#[derive(Deserialize)]
struct ShorthandFile {
    shorthand: Vec<Shorthand>,
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    for part in name.split(['-', '_']) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

fn snake(name: &str) -> String {
    name.replace('-', "_")
}

fn field(name: &str) -> String {
    let s = snake(name);
    match s.as_str() {
        "float" | "type" | "box" | "move" | "continue" => format!("r#{s}"),
        _ => s,
    }
}

const ANIMATIONS: &[(&str, &str)] = &[("none", "None"), ("discrete", "Discrete"), ("interpolate", "Interpolate"), ("special", "Special")];
const AFFECTS: &[(&str, &str)] =
    &[("rebuild", "Rebuild"), ("layout", "Layout"), ("overflow", "Overflow"), ("stacking", "Stacking"), ("repaint", "Repaint"), ("none", "Nothing")];
const LOGICAL_SIDES: &[&str] =
    &["block-start", "block-end", "inline-start", "inline-end", "inline", "block", "start-start", "start-end", "end-start", "end-end"];
const PHYSICAL_SIDES: &[&str] = &["top", "right", "bottom", "left", "horizontal", "vertical", "top-left", "top-right", "bottom-right", "bottom-left"];
const FORMS: &[(&str, &str)] = &[
    ("four-sides", "FourSides"),
    ("pair", "Pair"),
    ("grid-lines", "GridLines"),
    ("same", "Same"),
    ("all", "All"),
    ("font", "Font"),
    ("line", "Line"),
    ("line-repeat", "LineRepeat"),
    ("flex", "Flex"),
    ("flex-flow", "FlexFlow"),
    ("vertical-align", "VerticalAlign"),
    ("transition", "Transition"),
    ("animation", "Animation"),
    ("place", "Place"),
    ("white-space", "WhiteSpace"),
    ("bg-position", "BgPosition"),
    ("background", "Background"),
    ("mask", "Mask"),
    ("mask-position", "MaskPosition"),
    ("list-style", "ListStyle"),
    ("text-decoration", "TextDecoration"),
    ("border-radius", "BorderRadius"),
    ("any-order", "AnyOrder"),
    ("offset", "Offset"),
    ("any-order-short", "AnyOrderShort"),
    ("container", "Container"),
    ("grid-template", "GridTemplate"),
    ("grid", "Grid"),
    ("grid-lanes", "GridLanes"),
    ("border-image", "BorderImage"),
    ("webkit-border-image", "WebkitBorderImage"),
    ("font-variant", "FontVariant"),
    ("columns", "Columns"),
    ("font-synthesis", "FontSynthesis"),
    ("legacy-break", "LegacyBreak"),
    ("animation-range", "AnimationRange"),
    ("timeline", "Timeline"),
    ("gap-rule", "GapRule"),
    ("inset", "Inset"),
    ("pair-repeat", "PairRepeat"),
    ("text-spacing", "TextSpacing"),
    ("text-box", "TextBox"),
    ("line-clamp", "LineClamp"),
    ("webkit-line-clamp", "WebkitLineClamp"),
    ("side-radius", "SideRadius"),
    ("corner", "Corner"),
    ("position-try", "PositionTry"),
];
const NOT_IN_ALL: &[&str] = &["direction", "unicode-bidi"];

fn lookup<'a>(table: &'a [(&str, &str)], key: &str, what: &str, prop: &str) -> Result<&'a str, Box<dyn Error>> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v).ok_or_else(|| format!("{prop}: unknown {what} {key:?}").into())
}

#[derive(PartialEq)]
struct KeywordSet {
    words: Vec<String>,
    aliases: BTreeMap<String, String>,
    ua_words: Vec<String>,
    ua_aliases: BTreeMap<String, String>,
}

struct Prop<'a> {
    l: &'a Longhand,
    variant: String,
    specified: String,
    computed: String,
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=properties/longhands.toml");
    println!("cargo::rerun-if-changed=properties/shorthands.toml");
    let longhands: LonghandFile = toml::from_str(&std::fs::read_to_string("properties/longhands.toml")?)?;
    let shorthands: ShorthandFile = toml::from_str(&std::fs::read_to_string("properties/shorthands.toml")?)?;
    let out = PathBuf::from(std::env::var("OUT_DIR")?);

    let mut keywords = String::new();
    let mut emitted: BTreeMap<String, KeywordSet> = BTreeMap::new();
    let mut props = Vec::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for l in &longhands.longhand {
        let variant = camel(&l.name);
        if names.insert(l.name.clone(), variant.clone()).is_some() {
            return Err(format!("{}: listed twice", l.name).into());
        }
        let (specified, computed) = match (&l.value, &l.keywords) {
            (Some(v), None) => (format!("crate::values::{v}"), format!("<crate::values::{v} as crate::values::ToComputed>::Computed")),
            (None, Some(words)) => {
                let type_name = l.keyword_type.clone().unwrap_or_else(|| variant.clone());
                let wanted =
                    KeywordSet { words: words.clone(), aliases: l.keyword_aliases.clone(), ua_words: l.ua_keywords.clone(), ua_aliases: l.ua_aliases.clone() };
                if let Some((alias, target)) = l.ua_aliases.iter().chain(&l.keyword_aliases).find(|(_, t)| !words.contains(t)) {
                    return Err(format!("{}: alias {alias} names {target}, which is not one of its keywords", l.name).into());
                }
                match emitted.get(&type_name) {
                    Some(previous) if *previous != wanted => {
                        return Err(format!("{}: keyword type {type_name} is used with different keywords", l.name).into());
                    }
                    Some(_) => {}
                    None => {
                        emit_keywords(&mut keywords, &type_name, &wanted)?;
                        emitted.insert(type_name.clone(), wanted);
                    }
                }
                (format!("keywords::{type_name}"), format!("keywords::{type_name}"))
            }
            _ => return Err(format!("{}: give exactly one of value and keywords", l.name).into()),
        };
        if l.keywords.is_none() && (!l.ua_keywords.is_empty() || !l.ua_aliases.is_empty() || !l.keyword_aliases.is_empty()) {
            return Err(format!("{}: keyword aliases and UA-only keywords need a keyword property", l.name).into());
        }
        if l.direct && (l.early || l.logical.is_some() || l.animation != "interpolate") {
            return Err(format!("{}: only physical, interpolated properties that are not computed early can be direct", l.name).into());
        }
        if l.logical.is_some() == l.group.is_some() {
            return Err(format!("{}: a logical property has no group; every other property has one", l.name).into());
        }
        if let Some(side) = &l.logical
            && !LOGICAL_SIDES.contains(&side.side.as_str())
        {
            return Err(format!("{}: unknown logical side {}", l.name, side.side).into());
        }
        if let Some(side) = &l.physical
            && !PHYSICAL_SIDES.contains(&side.side.as_str())
        {
            return Err(format!("{}: unknown physical side {}", l.name, side.side).into());
        }
        if let Some(r) = &l.resolved
            && r != "layout"
        {
            return Err(format!("{}: unknown resolved kind {r}", l.name).into());
        }
        if let Some(f) = l.anchor_functions.iter().find(|f| !matches!(f.as_str(), "anchor" | "anchor-size")) {
            return Err(format!("{}: unknown anchor function {f}", l.name).into());
        }
        if !l.anchor_functions.is_empty() && l.value.is_none() {
            return Err(format!("{}: anchor functions need a value type that implements ParseAnchored", l.name).into());
        }
        lookup(ANIMATIONS, &l.animation, "animation", &l.name)?;
        lookup(AFFECTS, &l.affects, "affects", &l.name)?;
        props.push(Prop { l, variant, specified, computed });
    }

    let mut groups: BTreeMap<String, (bool, Vec<&Prop>)> = BTreeMap::new();
    for p in &props {
        if let Some(g) = &p.l.group {
            let entry = groups.entry(g.clone()).or_insert((p.l.inherited, Vec::new()));
            if entry.0 != p.l.inherited {
                return Err(format!("group {g} mixes inherited and non-inherited properties ({})", p.l.name).into());
            }
            entry.1.push(p);
        }
    }

    for p in &props {
        if let Some(side) = &p.l.logical {
            let physical: Vec<&Prop> = props.iter().filter(|q| q.l.physical.as_ref().is_some_and(|s| s.group == side.group)).collect();
            let wanted = if matches!(side.side.as_str(), "inline" | "block") { 2 } else { 4 };
            if physical.len() != wanted {
                return Err(format!("{}: logical group {} needs {wanted} physical properties", p.l.name, side.group).into());
            }
            if physical.iter().any(|q| q.specified != p.specified) {
                return Err(format!("{}: logical group {} mixes value types", p.l.name, side.group).into());
            }
        }
    }

    let mut s = String::new();
    let n = props.len();
    writeln!(s, "#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]")?;
    writeln!(s, "pub enum LonghandId {{")?;
    for p in &props {
        writeln!(s, "    {},", p.variant)?;
    }
    writeln!(s, "}}\n")?;
    writeln!(s, "impl LonghandId {{")?;
    writeln!(s, "    pub const COUNT: usize = {n};")?;
    writeln!(s, "    pub const ALL: [LonghandId; {n}] = [{}];", props.iter().map(|p| format!("LonghandId::{}", p.variant)).collect::<Vec<_>>().join(", "))?;
    writeln!(s, "    pub fn index(self) -> usize {{ self as usize }}")?;
    let simple = |s: &mut String, name: &str, ty: &str, f: &dyn Fn(&Prop) -> String| -> std::fmt::Result {
        writeln!(s, "    pub fn {name}(self) -> {ty} {{")?;
        writeln!(s, "        match self {{")?;
        for p in &props {
            writeln!(s, "            LonghandId::{} => {},", p.variant, f(p))?;
        }
        writeln!(s, "        }}\n    }}")
    };
    simple(&mut s, "name", "&'static str", &|p| format!("{:?}", p.l.name))?;
    simple(&mut s, "inherited", "bool", &|p| p.l.inherited.to_string())?;
    simple(&mut s, "early", "bool", &|p| p.l.early.to_string())?;
    simple(&mut s, "initial_css", "&'static str", &|p| format!("{:?}", p.l.initial))?;
    simple(&mut s, "spec", "&'static str", &|p| format!("{:?}", p.l.spec))?;
    simple(&mut s, "layout_resolved", "bool", &|p| p.l.resolved.is_some().to_string())?;
    simple(&mut s, "animation", "Animation", &|p| format!("Animation::{}", lookup(ANIMATIONS, &p.l.animation, "", "").unwrap_or("None")))?;
    simple(&mut s, "affects", "Affects", &|p| format!("Affects::{}", lookup(AFFECTS, &p.l.affects, "", "").unwrap_or("Nothing")))?;
    simple(&mut s, "logical", "Option<(LogicalGroup, LogicalSide)>", &|p| match &p.l.logical {
        Some(side) => format!("Some((LogicalGroup::{}, LogicalSide::{}))", camel(&side.group), camel(&side.side)),
        None => "None".into(),
    })?;
    simple(&mut s, "physical", "Option<(LogicalGroup, PhysicalSide)>", &|p| match &p.l.physical {
        Some(side) => format!("Some((LogicalGroup::{}, PhysicalSide::{}))", camel(&side.group), camel(&side.side)),
        None => "None".into(),
    })?;
    writeln!(s, "    pub fn from_name(lower: &str) -> Option<LonghandId> {{")?;
    writeln!(s, "        Some(match lower {{")?;
    for p in &props {
        let mut pats = vec![format!("{:?}", p.l.name)];
        pats.extend(p.l.aliases.iter().map(|a| format!("{a:?}")));
        writeln!(s, "            {} => LonghandId::{},", pats.join(" | "), p.variant)?;
    }
    writeln!(s, "            _ => return None,\n        }})\n    }}")?;
    writeln!(s, "    pub fn by_logical(group: LogicalGroup, side: PhysicalSide) -> Option<LonghandId> {{")?;
    writeln!(s, "        match (group, side) {{")?;
    for p in &props {
        if let Some(side) = &p.l.physical {
            writeln!(s, "            (LogicalGroup::{}, PhysicalSide::{}) => Some(LonghandId::{}),", camel(&side.group), camel(&side.side), p.variant)?;
        }
    }
    writeln!(s, "            #[allow(unreachable_patterns)]\n            _ => None,\n        }}\n    }}")?;
    writeln!(s, "}}\n")?;

    let words = n.div_ceil(64).max(1);
    let set_of = |pred: &dyn Fn(&Prop) -> bool| -> String {
        let mut bits = vec![0u64; words];
        for (i, p) in props.iter().enumerate() {
            if pred(p)
                && let Some(w) = bits.get_mut(i / 64)
            {
                *w |= 1u64 << (i % 64);
            }
        }
        format!("LonghandSet([{}])", bits.iter().map(|b| format!("{b:#x}")).collect::<Vec<_>>().join(", "))
    };
    writeln!(s, "pub const LONGHAND_WORDS: usize = {words};\n")?;
    writeln!(s, "impl LonghandSet {{")?;
    writeln!(s, "    pub const EARLY: LonghandSet = {};", set_of(&|p| p.l.early))?;
    writeln!(s, "    pub const DIRECT: LonghandSet = {};", set_of(&|p| p.l.direct))?;
    writeln!(s, "    pub const INHERITED: LonghandSet = {};", set_of(&|p| p.l.inherited))?;
    writeln!(s, "    pub const LOGICAL: LonghandSet = {};", set_of(&|p| p.l.logical.is_some()))?;
    writeln!(s, "    pub const ALL: LonghandSet = {};", set_of(&|_| true))?;
    writeln!(s, "}}\n")?;

    let mut logical_groups: Vec<String> = Vec::new();
    for g in props.iter().filter_map(|p| p.l.physical.as_ref().map(|s| camel(&s.group))) {
        if !logical_groups.contains(&g) {
            logical_groups.push(g);
        }
    }
    writeln!(s, "#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]\npub enum LogicalGroup {{ {} }}\n", logical_groups.join(", "))?;

    let mut short_variants = Vec::new();
    let mut shorthands = shorthands;
    for sh in &mut shorthands.shorthand {
        if sh.form == "all" {
            sh.longhands = props.iter().map(|p| p.l.name.clone()).filter(|n| !NOT_IN_ALL.contains(&n.as_str())).collect();
        }
    }
    for sh in &shorthands.shorthand {
        let variant = camel(&sh.name);
        if names.insert(sh.name.clone(), variant.clone()).is_some() {
            return Err(format!("{}: name taken", sh.name).into());
        }
        lookup(FORMS, &sh.form, "form", &sh.name)?;
        for lh in sh.longhands.iter().chain(&sh.resets) {
            if !props.iter().any(|p| &p.l.name == lh) {
                return Err(format!("{}: unknown longhand {lh}", sh.name).into());
            }
        }
        short_variants.push((sh, variant));
    }
    writeln!(s, "#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]\npub enum ShorthandId {{")?;
    for (_, v) in &short_variants {
        writeln!(s, "    {v},")?;
    }
    writeln!(s, "}}\n\nimpl ShorthandId {{")?;
    writeln!(
        s,
        "    pub const ALL: [ShorthandId; {}] = [{}];",
        short_variants.len(),
        short_variants.iter().map(|(_, v)| format!("ShorthandId::{v}")).collect::<Vec<_>>().join(", ")
    )?;
    for (fname, ty, f) in [
        ("name", "&'static str", &(|sh: &Shorthand| format!("{:?}", sh.name)) as &dyn Fn(&Shorthand) -> String),
        ("spec", "&'static str", &|sh: &Shorthand| format!("{:?}", sh.spec)),
        ("form", "Form", &|sh: &Shorthand| format!("Form::{}", lookup(FORMS, &sh.form, "", "").unwrap_or("Pair"))),
        ("longhands", "&'static [LonghandId]", &|sh: &Shorthand| {
            format!("&[{}]", sh.longhands.iter().chain(&sh.resets).map(|l| format!("LonghandId::{}", camel(l))).collect::<Vec<_>>().join(", "))
        }),
        ("reset_count", "usize", &|sh: &Shorthand| sh.resets.len().to_string()),
        ("legacy", "bool", &|sh: &Shorthand| sh.legacy.to_string()),
        ("folds", "bool", &|sh: &Shorthand| sh.folds.to_string()),
    ] {
        writeln!(s, "    pub fn {fname}(self) -> {ty} {{\n        match self {{")?;
        for (sh, v) in &short_variants {
            writeln!(s, "            ShorthandId::{v} => {},", f(sh))?;
        }
        writeln!(s, "        }}\n    }}")?;
    }
    writeln!(s, "    pub fn from_name(lower: &str) -> Option<ShorthandId> {{\n        Some(match lower {{")?;
    for (sh, v) in &short_variants {
        let mut pats = vec![format!("{:?}", sh.name)];
        pats.extend(sh.aliases.iter().map(|a| format!("{a:?}")));
        writeln!(s, "            {} => ShorthandId::{v},", pats.join(" | "))?;
    }
    writeln!(s, "            _ => return None,\n        }})\n    }}\n}}\n")?;

    let mut names: Vec<&str> = props.iter().flat_map(|p| std::iter::once(&p.l.name).chain(&p.l.aliases)).map(String::as_str).collect();
    names.extend(short_variants.iter().flat_map(|(sh, _)| std::iter::once(&sh.name).chain(&sh.aliases)).map(String::as_str));
    names.sort_unstable();
    names.dedup();
    writeln!(s, "pub const PROPERTY_NAMES: [&str; {}] = {names:?};\n", names.len())?;

    writeln!(s, "#[derive(Clone, PartialEq, Debug)]\npub enum Declaration {{")?;
    for p in &props {
        writeln!(s, "    {}({}),", p.variant, p.specified)?;
    }
    writeln!(
        s,
        "    Wide(LonghandId, CssWide),\n    Unparsed(LonghandId, std::sync::Arc<Unparsed>),\n    Custom(crate::properties::custom::Name, CustomDeclaration),\n}}\n"
    )?;
    writeln!(s, "impl Declaration {{")?;
    writeln!(s, "    pub fn longhand(&self) -> Option<LonghandId> {{\n        match self {{")?;
    for p in &props {
        writeln!(s, "            Declaration::{}(_) => Some(LonghandId::{}),", p.variant, p.variant)?;
    }
    writeln!(
        s,
        "            Declaration::Wide(id, _) | Declaration::Unparsed(id, _) => Some(*id),\n            Declaration::Custom(..) => None,\n        }}\n    }}"
    )?;
    writeln!(s, "    pub fn retarget(self, to: LonghandId) -> Option<Declaration> {{\n        match self {{")?;
    let mut by_type: BTreeMap<&str, Vec<&Prop>> = BTreeMap::new();
    for p in &props {
        by_type.entry(p.specified.as_str()).or_default().push(p);
    }
    for members in by_type.values() {
        let pats: Vec<String> = members.iter().map(|p| format!("Declaration::{}(v)", p.variant)).collect();
        writeln!(s, "            {} => match to {{", pats.join(" | "))?;
        for p in members {
            writeln!(s, "                LonghandId::{0} => Some(Declaration::{0}(v)),", p.variant)?;
        }
        writeln!(s, "                #[allow(unreachable_patterns)]\n                _ => None,\n            }},")?;
    }
    writeln!(
        s,
        "            Declaration::Wide(_, w) => Some(Declaration::Wide(to, w)),\n            Declaration::Unparsed(_, u) => Some(Declaration::Unparsed(to, u)),\n            Declaration::Custom(..) => None,\n        }}\n    }}"
    )?;
    writeln!(s, "    pub fn value_css(&self, dest: &mut String) {{\n        match self {{")?;
    for p in &props {
        writeln!(s, "            Declaration::{}(v) => crate::values::ToCss::to_css(v, dest),", p.variant)?;
    }
    writeln!(
        s,
        "            Declaration::Wide(_, w) => dest.push_str(w.name()),\n            Declaration::Unparsed(_, u) => dest.push_str(&u.css),\n            Declaration::Custom(_, c) => c.to_css(dest),\n        }}\n    }}\n}}\n"
    )?;

    writeln!(s, "pub fn parse_longhand_value(id: LonghandId, input: &mut cssparser::Parser) -> crate::values::PResult<Declaration> {{")?;
    writeln!(s, "    use crate::values::Parse;\n    match id {{")?;
    for p in &props {
        if p.l.anchor_functions.is_empty() {
            writeln!(s, "        LonghandId::{} => Ok(Declaration::{}({}::parse(input)?)),", p.variant, p.variant, p.specified)?;
        } else {
            let has = |f: &str| p.l.anchor_functions.iter().any(|a| a == f);
            writeln!(
                s,
                "        LonghandId::{} => Ok(Declaration::{}(<{} as crate::values::ParseAnchored>::parse_anchored(input, crate::values::calc::Anchors {{ side: {}, size: {} }})?)),",
                p.variant,
                p.variant,
                p.specified,
                has("anchor"),
                has("anchor-size")
            )?;
        }
    }
    writeln!(s, "    }}\n}}\n")?;

    writeln!(s, "impl Declaration {{\n    pub fn anchor_unresolvable(&self, cx: &crate::values::Context) -> bool {{\n        match self {{")?;
    for p in props.iter().filter(|p| !p.l.anchor_functions.is_empty()) {
        writeln!(s, "            Declaration::{}(v) => crate::values::ParseAnchored::anchor_unresolvable(v, cx),", p.variant)?;
    }
    writeln!(s, "            _ => false,\n        }}\n    }}\n}}\n")?;

    writeln!(s, "pub fn parse_ua_longhand_value(id: LonghandId, input: &mut cssparser::Parser) -> crate::values::PResult<Declaration> {{")?;
    writeln!(s, "    match id {{")?;
    for p in props.iter().filter(|p| !p.l.ua_keywords.is_empty() || !p.l.ua_aliases.is_empty()) {
        writeln!(
            s,
            "        LonghandId::{v} => {{\n            let ident = input.expect_ident()?.to_ascii_lowercase();\n            {t}::from_ua_keyword(&ident).map(Declaration::{v}).ok_or_else(|| cssparser::ParseError::custom(()))\n        }}",
            v = p.variant,
            t = p.specified
        )?;
    }
    writeln!(s, "        _ => parse_longhand_value(id, input),\n    }}\n}}\n")?;

    for (g, (_, members)) in &groups {
        writeln!(s, "#[derive(Clone, PartialEq, Debug)]\npub struct {} {{", camel(g))?;
        for p in members {
            writeln!(s, "    pub {}: {},", field(&p.l.name), p.computed)?;
        }
        writeln!(s, "}}\n")?;
    }
    writeln!(s, "#[derive(Clone, Debug)]\npub struct Groups {{")?;
    for g in groups.keys() {
        writeln!(s, "    pub {}: std::sync::Arc<{}>,", field(g), camel(g))?;
    }
    writeln!(s, "}}\n")?;
    writeln!(
        s,
        "impl PartialEq for Groups {{\n    fn eq(&self, other: &Groups) -> bool {{\n        {}\n    }}\n}}\n",
        groups
            .keys()
            .map(|g| format!("(std::sync::Arc::ptr_eq(&self.{0}, &other.{0}) || self.{0} == other.{0})", field(g)))
            .collect::<Vec<_>>()
            .join("\n            && ")
    )?;
    writeln!(s, "impl Groups {{")?;
    writeln!(
        s,
        "    pub fn same(&self, other: &Groups) -> bool {{\n        {}\n    }}",
        groups.keys().map(|g| format!("std::sync::Arc::ptr_eq(&self.{0}, &other.{0})", field(g))).collect::<Vec<_>>().join(" && ")
    )?;
    writeln!(s, "    pub fn inherit_from(&mut self, parent: &Groups, initial: &Groups) {{")?;
    for (g, (inherited, _)) in &groups {
        let f = field(g);
        if *inherited {
            writeln!(s, "        self.{f} = parent.{f}.clone();")?;
        } else {
            writeln!(s, "        self.{f} = initial.{f}.clone();")?;
        }
    }
    writeln!(s, "    }}")?;
    writeln!(s, "    pub fn same_inherited(&self, other: &Groups) -> bool {{")?;
    let inherited: Vec<String> = groups
        .iter()
        .filter(|(_, (inherited, _))| *inherited)
        .map(|(g, _)| format!("(std::sync::Arc::ptr_eq(&self.{0}, &other.{0}) || self.{0} == other.{0})", field(g)))
        .collect();
    writeln!(s, "        {}", if inherited.is_empty() { "true".to_owned() } else { inherited.join("\n            && ") })?;
    writeln!(s, "    }}")?;
    writeln!(s, "    pub fn max_affects(&self, other: &Groups) -> Affects {{\n        self.change_affects(other).unwrap_or(Affects::Nothing)\n    }}")?;
    writeln!(
        s,
        "    pub(crate) fn change_affects(&self, other: &Groups) -> Option<Affects> {{\n        let mut out = Affects::Nothing;\n        let mut changed = false;"
    )?;
    for (g, (_, members)) in &groups {
        let f = field(g);
        writeln!(s, "        if !std::sync::Arc::ptr_eq(&self.{f}, &other.{f}) && self.{f} != other.{f} {{")?;
        writeln!(s, "            changed = true;")?;
        for p in members.iter() {
            let a = lookup(AFFECTS, &p.l.affects, "", "").unwrap_or("Nothing");
            let m = field(&p.l.name);
            writeln!(s, "            if Affects::{a} > out && self.{f}.{m} != other.{f}.{m} {{ out = Affects::{a}; }}")?;
        }
        writeln!(s, "        }}")?;
    }
    writeln!(s, "        changed.then_some(out)\n    }}")?;
    writeln!(s, "    pub fn changed_groups(&self, other: &Groups) -> Vec<&'static str> {{\n        let mut out = Vec::new();")?;
    for g in groups.keys() {
        writeln!(s, "        if !std::sync::Arc::ptr_eq(&self.{0}, &other.{0}) && self.{0} != other.{0} {{ out.push({1:?}); }}", field(g), g)?;
    }
    writeln!(s, "        out\n    }}")?;
    writeln!(s, "}}\n")?;

    writeln!(
        s,
        "pub fn build_initial(initial_of: &mut dyn FnMut(LonghandId) -> Option<Declaration>, initial_cx: &crate::values::Context) -> Option<Groups> {{"
    )?;
    writeln!(s, "    use crate::values::ToComputed;")?;
    for p in &props {
        if p.l.group.is_some() {
            writeln!(
                s,
                "    let {} = match initial_of(LonghandId::{})? {{ Declaration::{}(v) => v.to_computed(initial_cx), _ => return None }};",
                field(&p.l.name),
                p.variant,
                p.variant
            )?;
        }
    }
    writeln!(s, "    Some(Groups {{")?;
    for (g, (_, members)) in &groups {
        writeln!(
            s,
            "        {}: std::sync::Arc::new({} {{ {} }}),",
            field(g),
            camel(g),
            members.iter().map(|p| field(&p.l.name)).collect::<Vec<_>>().join(", ")
        )?;
    }
    writeln!(s, "    }})\n}}\n")?;

    writeln!(s, "pub fn apply(groups: &mut Groups, target: LonghandId, decl: &Declaration, cx: &crate::values::Context) {{")?;
    writeln!(s, "    use crate::values::ToComputed;\n    match target {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        let mut pats = vec![format!("Declaration::{}(v)", p.variant)];
        if let Some(side) = &p.l.physical {
            for q in &props {
                if q.l.logical.as_ref().is_some_and(|ls| ls.group == side.group) {
                    pats.push(format!("Declaration::{}(v)", q.variant));
                }
            }
        }
        writeln!(
            s,
            "        LonghandId::{} => {{ if let {} = decl {{ std::sync::Arc::make_mut(&mut groups.{}).{} = v.to_computed(cx); }} }}",
            p.variant,
            pats.join(" | "),
            field(g),
            field(&p.l.name)
        )?;
    }
    writeln!(s, "        _ => {{}}\n    }}\n}}\n")?;

    writeln!(s, "pub fn copy(groups: &mut Groups, target: LonghandId, from: &Groups) {{\n    match target {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        let (gf, pf) = (field(g), field(&p.l.name));
        writeln!(
            s,
            "        LonghandId::{} if !std::sync::Arc::ptr_eq(&groups.{gf}, &from.{gf}) && groups.{gf}.{pf} != from.{gf}.{pf} => {{ std::sync::Arc::make_mut(&mut groups.{gf}).{pf} = duplicate(&from.{gf}.{pf}); }}",
            p.variant
        )?;
    }
    writeln!(s, "        _ => {{}}\n    }}\n}}\n")?;

    writeln!(s, "pub(crate) fn place(groups: &mut Groups, target: LonghandId, from: &Groups, source: LonghandId) {{\n    match (target, source) {{")?;
    for p in &props {
        let (Some(g), Some(side)) = (&p.l.group, &p.l.physical) else { continue };
        if !["inset", "margin", "size", "min-size", "max-size"].contains(&side.group.as_str()) {
            continue;
        }
        for q in &props {
            if q.l.physical.as_ref().is_some_and(|other| other.group == side.group) {
                writeln!(
                    s,
                    "        (LonghandId::{}, LonghandId::{}) => {{ std::sync::Arc::make_mut(&mut groups.{gf}).{} = duplicate(&from.{gf}.{}); }}",
                    p.variant,
                    q.variant,
                    field(&p.l.name),
                    field(&q.l.name),
                    gf = field(g)
                )?;
            }
        }
    }
    writeln!(s, "        _ => {{}}\n    }}\n}}\n")?;

    writeln!(
        s,
        "pub fn animate(out: &mut Groups, target: LonghandId, a: &Groups, b: &Groups, procedure: crate::values::animate::Procedure, cx: &crate::values::animate::AnimateContext) -> bool {{"
    )?;
    writeln!(s, "    use crate::values::animate::Animated;\n    match target {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        if p.l.animation != "interpolate" {
            continue;
        }
        let (gf, pf) = (field(g), field(&p.l.name));
        writeln!(
            s,
            "        LonghandId::{} => match <{} as Animated>::animate(&a.{gf}.{pf}, &b.{gf}.{pf}, procedure, cx) {{ Ok(v) => {{ std::sync::Arc::make_mut(&mut out.{gf}).{pf} = v; true }} Err(_) => false }},",
            p.variant, p.specified
        )?;
    }
    writeln!(s, "        _ => false,\n    }}\n}}\n")?;

    writeln!(s, "pub fn same(a: &Groups, b: &Groups, id: LonghandId) -> bool {{\n    match id {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        let (gf, pf) = (field(g), field(&p.l.name));
        writeln!(s, "        LonghandId::{} => std::sync::Arc::ptr_eq(&a.{gf}, &b.{gf}) || a.{gf}.{pf} == b.{gf}.{pf},", p.variant)?;
    }
    writeln!(s, "        _ => true,\n    }}\n}}\n")?;

    writeln!(s, "pub fn write_computed(groups: &Groups, id: LonghandId, cx: &crate::values::ResolveContext, dest: &mut String) {{")?;
    writeln!(s, "    use crate::values::ToResolved;\n    match id {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        writeln!(s, "        LonghandId::{} => groups.{}.{}.to_resolved(cx, dest),", p.variant, field(g), field(&p.l.name))?;
    }
    writeln!(s, "        _ => {{}}\n    }}\n}}\n")?;

    writeln!(s, "impl Groups {{")?;
    for p in &props {
        let Some(g) = &p.l.group else { continue };
        writeln!(s, "    pub fn {}(&self) -> &{} {{ &self.{}.{} }}", field(&p.l.name), p.computed, field(g), field(&p.l.name))?;
    }
    writeln!(s, "}}")?;

    std::fs::write(out.join("properties.rs"), s)?;
    std::fs::write(out.join("keywords.rs"), keywords)?;
    Ok(())
}

fn emit_keywords(s: &mut String, name: &str, set: &KeywordSet) -> Result<(), Box<dyn Error>> {
    let KeywordSet { words, aliases, ua_words, ua_aliases } = set;
    let all: Vec<&String> = words.iter().chain(ua_words).collect();
    writeln!(s, "#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]\npub enum {name} {{")?;
    for w in &all {
        writeln!(s, "    {},", camel(w))?;
    }
    writeln!(s, "}}\n")?;
    writeln!(
        s,
        "impl {name} {{\n    pub const ALL: [{name}; {}] = [{}];",
        words.len(),
        words.iter().map(|w| format!("{name}::{}", camel(w))).collect::<Vec<_>>().join(", ")
    )?;
    writeln!(s, "    pub fn keyword(self) -> &'static str {{\n        match self {{")?;
    for w in &all {
        writeln!(s, "            {name}::{} => {w:?},", camel(w))?;
    }
    writeln!(s, "        }}\n    }}\n    pub fn from_keyword(lower: &str) -> Option<{name}> {{\n        Some(match lower {{")?;
    for w in words {
        writeln!(s, "            {w:?} => {name}::{},", camel(w))?;
    }
    for (alias, target) in aliases {
        writeln!(s, "            {alias:?} => {name}::{},", camel(target))?;
    }
    writeln!(s, "            _ => return None,\n        }})\n    }}")?;
    if ua_words.is_empty() && ua_aliases.is_empty() {
        writeln!(s, "    pub fn from_ua_keyword(lower: &str) -> Option<{name}> {{\n        {name}::from_keyword(lower)\n    }}\n}}\n")?;
    } else {
        writeln!(s, "    pub fn from_ua_keyword(lower: &str) -> Option<{name}> {{\n        Some(match lower {{")?;
        for w in ua_words {
            writeln!(s, "            {w:?} => {name}::{},", camel(w))?;
        }
        for (alias, target) in ua_aliases {
            writeln!(s, "            {alias:?} => {name}::{},", camel(target))?;
        }
        writeln!(s, "            _ => return {name}::from_keyword(lower),\n        }})\n    }}\n}}\n")?;
    }
    writeln!(
        s,
        "impl crate::values::Parse for {name} {{\n    fn parse(input: &mut cssparser::Parser) -> crate::values::PResult<Self> {{\n        let ident = input.expect_ident()?.to_ascii_lowercase();\n        {name}::from_keyword(&ident).ok_or_else(|| cssparser::ParseError::custom(()))\n    }}\n}}\n"
    )?;
    writeln!(s, "impl crate::values::ToCss for {name} {{\n    fn to_css(&self, dest: &mut String) {{\n        dest.push_str(self.keyword());\n    }}\n}}\n")?;
    writeln!(
        s,
        "impl crate::values::ToComputed for {name} {{\n    type Computed = {name};\n    fn to_computed(&self, _cx: &crate::values::Context) -> {name} {{\n        *self\n    }}\n}}\n"
    )?;
    writeln!(s, "crate::values::resolved_as_computed!({name});\n")?;
    Ok(())
}
