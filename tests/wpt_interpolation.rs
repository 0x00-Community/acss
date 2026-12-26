#![cfg(test)]

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use std::sync::Arc;

use acss::ComputedStyle;
use acss::properties::{LonghandId, PropertyId};
use acss::values::calc::Node;
use acss::values::calc_size::{Basis, CalcSize};
use acss::values::length::SizeOf;
use acss::values::transform::{ComputedFunction, ComputedTransform};
use acss::{HTML_NAMESPACE, NodeId, Origin, Shared};
use common::html::{Dom, id, load_wpt_page};
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Deserialize)]
struct FileCalls {
    file: String,
    calls: Vec<Call>,
    errors: Vec<String>,
    writes: Vec<WriteAt>,
}

#[derive(Deserialize)]
struct WriteAt {
    at: usize,
}

#[derive(Deserialize, Clone)]
struct Call {
    helper: String,
    args: Vec<Value>,
    custom: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Method {
    TransitionsAllowDiscrete,
    TransitionsAllAllowDiscrete,
    Transitions,
    TransitionsAll,
    Animations,
    WebAnimations,
}

const INTERPOLATION_METHODS: [Method; 4] = [Method::Transitions, Method::TransitionsAll, Method::Animations, Method::WebAnimations];
const DISCRETE_METHODS: [Method; 6] = [
    Method::TransitionsAllowDiscrete,
    Method::TransitionsAllAllowDiscrete,
    Method::Transitions,
    Method::TransitionsAll,
    Method::Animations,
    Method::WebAnimations,
];
const COMPOSITION_METHODS: [Method; 2] = [Method::Animations, Method::WebAnimations];
const FLIP_POINTS: [f64; 7] = [-0.3, 0.0, 0.3, 0.5, 0.6, 1.0, 1.5];

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::TransitionsAllowDiscrete => "CSS Transitions with transition-behavior:allow-discrete",
            Method::TransitionsAllAllowDiscrete => "CSS Transitions with transition-property:all and transition-behavor:allow-discrete",
            Method::Transitions => "CSS Transitions",
            Method::TransitionsAll => "CSS Transitions with transition: all",
            Method::Animations => "CSS Animations",
            Method::WebAnimations => "Web Animations",
        }
    }

    fn is_transition(self) -> bool {
        !matches!(self, Method::Animations | Method::WebAnimations)
    }

    fn driver(self, behavior: Option<&str>) -> Driver {
        let asked = behavior == Some("allow-discrete");
        match self {
            Method::Animations => Driver::CssAnimation,
            Method::WebAnimations => Driver::WebAnimation,
            Method::Transitions => Driver::CssTransition { all: false, allow_discrete: asked },
            Method::TransitionsAll => Driver::CssTransition { all: true, allow_discrete: asked },
            Method::TransitionsAllowDiscrete => Driver::CssTransition { all: false, allow_discrete: true },
            Method::TransitionsAllAllowDiscrete => Driver::CssTransition { all: true, allow_discrete: true },
        }
    }

    fn no_interpolation_flip(self) -> f64 {
        match self {
            Method::Transitions | Method::TransitionsAll => f64::NEG_INFINITY,
            _ => 0.5,
        }
    }

    fn supports_property(self, property: &str) -> bool {
        !(matches!(self, Method::TransitionsAll | Method::TransitionsAllAllowDiscrete) && property.starts_with("--"))
    }

    fn supports_value(self, value: Option<&Keyframe>) -> bool {
        self != Method::WebAnimations || !matches!(value, Some(Keyframe::Value(v)) if v.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Keyframe {
    Neutral,
    Value(String),
}

impl Keyframe {
    fn parse(v: Option<&Value>) -> Option<Keyframe> {
        match v? {
            Value::String(s) => Some(Keyframe::Value(s.clone())),
            Value::Number(n) => Some(Keyframe::Value(n.to_string())),
            Value::Object(o) if o.get("neutral") == Some(&Value::Bool(true)) => Some(Keyframe::Neutral),
            _ => None,
        }
    }

    fn truthy(v: Option<&Value>) -> bool {
        match v {
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Object(_)) => true,
            _ => false,
        }
    }

    fn value(&self) -> Option<&str> {
        match self {
            Keyframe::Neutral => None,
            Keyframe::Value(v) => Some(v),
        }
    }

    fn text(&self) -> String {
        match self {
            Keyframe::Neutral => "neutral".to_owned(),
            Keyframe::Value(v) => format!("[{v}]"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Composite {
    Replace,
    Add,
    Accumulate,
}

impl Composite {
    fn name(self) -> &'static str {
        match self {
            Composite::Replace => "replace",
            Composite::Add => "add",
            Composite::Accumulate => "accumulate",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driver {
    CssAnimation,
    WebAnimation,
    CssTransition { all: bool, allow_discrete: bool },
}

impl Driver {
    fn text(self) -> String {
        match self {
            Driver::CssAnimation => "CSS animation".to_owned(),
            Driver::WebAnimation => "Web Animations effect".to_owned(),
            Driver::CssTransition { all, allow_discrete } => {
                format!("CSS transition (transition-property: {}, allow-discrete: {allow_discrete})", if all { "all" } else { "the property" })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Sample {
    property: String,
    from: Keyframe,
    from_composite: Composite,
    to: Keyframe,
    to_composite: Composite,
    driver: Driver,
    progress: f64,
}

impl Sample {
    fn text(&self) -> String {
        format!(
            "{} of <{}> from {} {} to {} {} at {}",
            self.driver.text(),
            self.property,
            self.from_composite.name(),
            self.from.text(),
            self.to_composite.name(),
            self.to.text(),
            self.progress
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Unit {
    method: Method,
    read: String,
    expect: Keyframe,
    base: Option<String>,
    underlying: Option<String>,
    sample: Sample,
}

impl Unit {
    fn name(&self, helper: &str) -> String {
        let s = &self.sample;
        let mut name = if helper == "test_composition" {
            format!(
                "Compositing {}: property <{}> underlying [{}] from {} {} to {} {} at ({})",
                self.method.name(),
                s.property,
                self.underlying.as_deref().unwrap_or("undefined"),
                s.from_composite.name(),
                s.from.text(),
                s.to_composite.name(),
                s.to.text(),
                s.progress
            )
        } else {
            format!("{}: property <{}> from {} to {} at ({})", self.method.name(), s.property, s.from.text(), s.to.text(), s.progress)
        };
        name.push_str(&format!(" should be {}", self.expect.text()));
        if self.read != s.property {
            name.push_str(&format!(" for <{}>", self.read));
        }
        name
    }
}

const NO_FROM_TO: &str = "call without from / to keyframes (a setup error in WPT too)";
const BAD_EXPECTATIONS: &str = "expectations the recorder could not keep (not judged)";

fn expect_flip(from: &Keyframe, to: &Keyframe, flip_at: f64) -> Vec<(f64, Value)> {
    FLIP_POINTS.iter().map(|&at| (at, keyframe_json(if at < flip_at { from } else { to }))).collect()
}

fn keyframe_json(k: &Keyframe) -> Value {
    match k {
        Keyframe::Neutral => serde_json::json!({ "neutral": true }),
        Keyframe::Value(v) => Value::String(v.clone()),
    }
}

fn explicit(list: Option<&Value>) -> Result<Vec<(f64, Value)>, &'static str> {
    let Some(Value::Array(items)) = list else { return Err(BAD_EXPECTATIONS) };
    items
        .iter()
        .map(|e| {
            let at = e.get("at").and_then(Value::as_f64).ok_or(BAD_EXPECTATIONS)?;
            let option = e.get("option").filter(|o| Keyframe::truthy(Some(o)));
            let expect = option.or_else(|| e.get("expect")).cloned().ok_or(BAD_EXPECTATIONS)?;
            Ok((at, expect))
        })
        .collect()
}

fn reads_of(property: &str, expect: &Value) -> Result<Vec<(String, Keyframe)>, &'static str> {
    match expect {
        Value::Object(o) if o.get("neutral") != Some(&Value::Bool(true)) => {
            o.iter().map(|(k, v)| Ok((k.clone(), Keyframe::parse(Some(v)).ok_or(BAD_EXPECTATIONS)?))).collect()
        }
        other => Ok(vec![(property.to_owned(), Keyframe::parse(Some(other)).ok_or(BAD_EXPECTATIONS)?)]),
    }
}

fn composition_keyframe(options: &Map<String, Value>, side: &str) -> (Option<Keyframe>, Composite) {
    let names = [("accumulate", Composite::Accumulate), ("add", Composite::Add), ("replace", Composite::Replace)];
    let value = names.iter().map(|(n, _)| options.get(&format!("{n}{side}"))).find(|v| Keyframe::truthy(*v)).flatten();
    let composite = names.iter().find(|(n, _)| options.contains_key(&format!("{n}{side}"))).map_or(Composite::Replace, |(_, c)| *c);
    (Keyframe::parse(value), composite)
}

fn expand(call: &Call) -> Result<Vec<Unit>, &'static str> {
    let Some(Value::Object(options)) = call.args.first() else { return Err(NO_FROM_TO) };
    let property = options.get("property").and_then(Value::as_str).unwrap_or_default().to_owned();
    let underlying = options.get("underlying").and_then(Value::as_str).map(str::to_owned);
    let mut units = vec![];
    if call.helper == "test_composition" {
        let (from, from_composite) = composition_keyframe(options, "From");
        let (to, to_composite) = composition_keyframe(options, "To");
        let (Some(from), Some(to)) = (from, to) else { return Err(NO_FROM_TO) };
        let expectations = explicit(call.args.get(1))?;
        for method in COMPOSITION_METHODS {
            for (at, expect) in &expectations {
                let expect = Keyframe::parse(Some(expect)).ok_or(BAD_EXPECTATIONS)?;
                let sample = Sample {
                    property: property.clone(),
                    from: from.clone(),
                    from_composite,
                    to: to.clone(),
                    to_composite,
                    driver: method.driver(None),
                    progress: *at,
                };
                units.push(Unit { method, read: property.clone(), expect, base: underlying.clone(), underlying: underlying.clone(), sample });
            }
        }
        return Ok(units);
    }
    let from = Keyframe::parse(options.get("from"));
    let to = Keyframe::parse(options.get("to"));
    let (Some(from), Some(to)) = (from, to) else { return Err(NO_FROM_TO) };
    let behavior = options.get("behavior").and_then(Value::as_str);
    let only = options.get("method").and_then(Value::as_str);
    let names: Option<Vec<&str>> = options.get("target_names").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect());
    let methods: &[Method] = if call.helper == "test_interpolation" { &INTERPOLATION_METHODS } else { &DISCRETE_METHODS };
    for &method in methods {
        if names.as_ref().is_some_and(|n| !n.contains(&method.name()))
            || only.is_some_and(|m| m != method.name())
            || !method.supports_property(&property)
            || !method.supports_value(Some(&from))
            || !method.supports_value(Some(&to))
        {
            continue;
        }
        let apply_underlying = call.helper == "test_not_animatable";
        let expectations = match call.helper.as_str() {
            "test_no_interpolation" => expect_flip(&from, &to, method.no_interpolation_flip()),
            "test_not_animatable" if method.is_transition() => expect_flip(&from, &to, f64::NEG_INFINITY),
            "test_not_animatable" => {
                let u = underlying.clone().map_or(Keyframe::Value("undefined".to_owned()), Keyframe::Value);
                expect_flip(&u, &u, f64::NEG_INFINITY)
            }
            _ => explicit(options.get(method.name()).or(call.args.get(1)))?,
        };
        let base = if method.is_transition() && to != Keyframe::Neutral {
            from.value().map(str::to_owned)
        } else if method.is_transition() {
            None
        } else if apply_underlying {
            underlying.clone()
        } else {
            None
        };
        for (at, expect) in &expectations {
            for (read, expect) in reads_of(&property, expect)? {
                let sample = Sample {
                    property: property.clone(),
                    from: from.clone(),
                    from_composite: Composite::Replace,
                    to: to.clone(),
                    to_composite: Composite::Replace,
                    driver: method.driver(behavior),
                    progress: *at,
                };
                units.push(Unit { method, read, expect, base: base.clone(), underlying: underlying.clone(), sample });
            }
        }
    }
    Ok(units)
}

fn round_number(text: &str) -> String {
    let Ok(n) = text.parse::<f64>() else { return text.to_owned() };
    let exact = format!("{:.1100}", n.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let frac: Vec<u8> = frac.bytes().chain(std::iter::repeat(b'0')).take(3).collect();
    let mut digits: Vec<u8> = int.bytes().chain(frac[..2].iter().copied()).collect();
    if frac[2] >= b'5' {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let split = digits.len() - 2;
    let whole = String::from_utf8_lossy(&digits[..split]).into_owned();
    let fraction = String::from_utf8_lossy(&digits[split..]).trim_end_matches('0').to_owned();
    let sign = if n.is_sign_negative() { "-" } else { "" };
    let out = if fraction.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{fraction}") };
    if out == "-0" { "0".to_owned() } else { out }
}

fn number_at(chars: &[char], start: usize) -> Option<usize> {
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut i = start;
    if chars.get(i) == Some(&'-') {
        i += 1;
    }
    i += digits(i);
    if chars.get(i) != Some(&'.') {
        return None;
    }
    let after = digits(i + 1);
    if after == 0 {
        return None;
    }
    i += 1 + after;
    if chars.get(i) == Some(&'e') {
        let mut j = i + 1;
        if chars.get(j) == Some(&'-') {
            j += 1;
        }
        let exp = digits(j);
        if exp > 0 {
            i = j + exp;
        }
    }
    Some(i)
}

fn round_numbers(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = number_at(&chars, i) {
            let text: String = chars[i..end].iter().collect();
            out.push_str(&round_number(&text));
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn sanitize_urls(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("url(\"") {
        let (before, after) = rest.split_at(start);
        let inner = &after[5..];
        let end = inner.find(['"', ')']).filter(|&e| inner[e..].starts_with("\")") && !inner.starts_with('#'));
        out.push_str(before);
        let Some(end) = end else {
            out.push_str("url(\"");
            rest = inner;
            continue;
        };
        let url = &inner[..end];
        let (origin, path) = match url.split_once("://") {
            Some((scheme, tail)) => {
                let slash = tail.find('/').unwrap_or(tail.len());
                (format!("{scheme}://{}", &tail[..slash]), &tail[slash..])
            }
            None => (String::new(), url),
        };
        let cut = path.find(['?', '#']).unwrap_or(path.len());
        let (path, extra) = path.split_at(cut);
        let last = path.rfind('/').map_or(path, |s| &path[s..]);
        out.push_str(&format!("url({origin}/...{last}{extra})"));
        rest = &inner[end + 2..];
    }
    out.push_str(rest);
    out
}

fn normalize(value: &str) -> String {
    let rounded = round_numbers(&sanitize_urls(value));
    let mut spaced = String::new();
    let mut in_word = false;
    for c in rounded.chars() {
        let word = c.is_ascii_alphanumeric() || c == '_' || c == '.';
        if in_word && !word {
            spaced.push(' ');
        }
        in_word = word;
        spaced.push(c);
        if !word && !c.is_whitespace() {
            spaced.push(' ');
        }
    }
    if in_word {
        spaced.push(' ');
    }
    let mut out = String::new();
    let mut space = false;
    for c in spaced.chars() {
        if c.is_whitespace() {
            space = true;
        } else {
            if space {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    if space {
        out.push(' ');
    }
    out
}

fn dashed(name: &str) -> String {
    if name.starts_with("--") || !name.chars().any(|c| c.is_ascii_uppercase()) {
        return name.to_owned();
    }
    name.chars().fold(String::new(), |mut out, c| {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
        out
    })
}

const RESOLVED_AS_MATRIX: &[&str] = &["transform"];
const RESOLVED_AS_COMPUTED: &[&str] =
    &["min-width", "min-height", "max-width", "max-height", "min-inline-size", "min-block-size", "max-inline-size", "max-block-size"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Resolved {
    Computed,
    Used,
    Matrix,
}

fn resolved(property: &str) -> Resolved {
    let of = |l: &LonghandId| match l.name() {
        name if !l.layout_resolved() || RESOLVED_AS_COMPUTED.contains(&name) => Resolved::Computed,
        name if RESOLVED_AS_MATRIX.contains(&name) => Resolved::Matrix,
        _ => Resolved::Used,
    };
    let longhands = match PropertyId::parse(property) {
        Some(PropertyId::Longhand(l)) => vec![of(&l)],
        Some(PropertyId::Shorthand(s)) => s.longhands().iter().map(of).collect(),
        _ => vec![],
    };
    [Resolved::Matrix, Resolved::Used].into_iter().find(|r| longhands.contains(r)).unwrap_or(Resolved::Computed)
}

fn has_mix(t: &ComputedTransform) -> bool {
    t.0.iter().any(|f| matches!(f, ComputedFunction::Mix(_)))
}

fn resolved_matrix(t: &ComputedTransform) -> Option<String> {
    if t.0.is_empty() {
        return Some("none".to_owned());
    }
    let m = t.to_matrix(0.0, 0.0)?;
    if [(100.0, 0.0), (0.0, 100.0)].iter().any(|&(w, h)| t.to_matrix(w, h) != Some(m)) {
        return None;
    }
    let flat = [2, 3, 6, 7, 8, 9, 11, 14].iter().all(|&i| m[i] == 0.0) && m[10] == 1.0 && m[15] == 1.0;
    let list = |at: &[usize]| at.iter().map(|&i| (m[i] as f32).to_string()).collect::<Vec<_>>().join(", ");
    Some(if flat { format!("matrix({})", list(&[0, 1, 4, 5, 12, 13])) } else { format!("matrix3d({})", list(&(0..16).collect::<Vec<_>>())) })
}

fn transform_verdict(s: &Sample, actual: (&ComputedStyle, &str), expected: (&ComputedStyle, &str)) -> Result<(), (&'static str, String)> {
    let (a, e) = (actual.0.groups.transform(), expected.0.groups.transform());
    if a == e {
        return Ok(());
    }
    match (resolved_matrix(a), resolved_matrix(e)) {
        (Some(x), Some(y)) if normalize(&x) == normalize(&y) => Ok(()),
        (Some(x), Some(y)) => Err((MISMATCH, format!("{} gave {:?} = {x}, expected {:?} = {y}", s.text(), actual.1, expected.1))),
        _ if !has_mix(a) && !has_mix(e) && normalize(actual.1) == normalize(expected.1) => Ok(()),
        _ => Err((NEEDS_BOX, String::new())),
    }
}

fn used_text(style: Option<&ComputedStyle>, read: &str, text: &str) -> Option<String> {
    if layout_free(text) {
        return Some(text.to_owned());
    }
    let style = style?;
    let Some(PropertyId::Longhand(id)) = PropertyId::parse(read) else { return None };
    let groups = &style.groups;
    let size = match style.axes.to_physical(id) {
        LonghandId::Width => groups.width(),
        LonghandId::Height => groups.height(),
        LonghandId::MinWidth => groups.min_width(),
        LonghandId::MinHeight => groups.min_height(),
        LonghandId::MaxWidth => groups.max_width(),
        LonghandId::MaxHeight => groups.max_height(),
        _ => return None,
    };
    let SizeOf::CalcSize(calc) = size else { return None };
    if has_function(calc) {
        return None;
    }
    let at = |basis: f32, percent: f32| calc.resolve(&|_| Some(basis), Some(percent)).map(f64::from);
    let constant = at(0.0, 0.0)?;
    let per_size = at(1.0, 0.0)? - constant;
    let per_percent = at(0.0, 1.0)? - constant;
    let affine = constant + 1000.0 * per_size + 1000.0 * per_percent;
    if (at(1000.0, 1000.0)? - affine).abs() > 1e-3 {
        return None;
    }
    let flat = |v: f64| v.abs() <= 1e-6;
    let used = match (flat(per_size), flat(per_percent)) {
        (true, true) => constant.max(0.0),
        _ if per_size <= 0.0 && per_percent <= 0.0 && constant <= 0.0 => 0.0,
        _ => return None,
    };
    Some(format!("{used}px"))
}

fn has_function(calc: &CalcSize) -> bool {
    fn node(n: &Node) -> bool {
        match n {
            Node::Func(..) | Node::Random(_) | Node::Anchor(_) => true,
            Node::Sum(items) | Node::Product(items) => items.iter().any(node),
            Node::Negate(inner) | Node::Invert(inner) => node(inner),
            Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => false,
        }
    }
    node(&calc.calculation)
        || match &calc.basis {
            Basis::Sum(sum) | Basis::FitContentFn(sum) => node(sum),
            Basis::Nested(inner) => has_function(inner),
            Basis::Keyword(_) | Basis::Any => false,
        }
}

fn layout_free(value: &str) -> bool {
    value.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).all(|t| t.strip_suffix("px").unwrap_or(t).parse::<f64>().is_ok())
}

struct Targets {
    actual: NodeId,
    actual_style: Option<String>,
    expected: NodeId,
    expected_style: Option<String>,
}

struct Page {
    dom: Dom,
    targets: Targets,
    expected_cache: HashMap<(String, Keyframe), String>,
}

impl Page {
    fn load(wpt: &Path, file: &Path, ua: Option<&Shared>) -> Option<Page> {
        let (mut dom, root) = load_wpt_page(wpt, file, ua)?;
        let body = dom.nodes[root].children.iter().copied().find(|&c| dom.is_element(c) && dom.nodes[c].local == "body")?;
        let mut all = vec![root];
        dom.descendants(root, &mut all);
        let template = all.into_iter().find(|&n| dom.is_element(n) && dom.attr_value(n, "", "id") == Some("target-template"));
        let template = template.and_then(|t| dom.template_contents(t));
        let mut chain = body;
        for _ in 0..3 {
            let div = dom.create(HTML_NAMESPACE, "div");
            dom.append(chain, div);
            chain = div;
        }
        let spacer = dom.create(HTML_NAMESPACE, "div");
        dom.append(chain, spacer);
        let (actual, actual_style) = target_container(&mut dom, chain, template, "actual");
        let (expected, expected_style) = target_container(&mut dom, chain, template, "expected");
        Some(Page { dom, targets: Targets { actual, actual_style, expected, expected_style }, expected_cache: HashMap::new() })
    }

    fn set(&mut self, node: NodeId, property: &str, value: &str) {
        let property = dashed(property);
        let _ = self.dom.engine.set_inline_property(node, &property, "", "");
        let _ = self.dom.engine.set_inline_property(node, &property, value, "");
    }

    fn restore(&mut self) {
        let t = &self.targets;
        let (actual, actual_style, expected, expected_style) = (t.actual, t.actual_style.clone(), t.expected, t.expected_style.clone());
        self.dom.engine.set_inline_style(actual, actual_style.as_deref()).unwrap();
        self.dom.engine.set_inline_style(expected, expected_style.as_deref()).unwrap();
    }

    fn computed(&mut self, node: NodeId, property: &str) -> String {
        self.dom.engine.restyle(&self.dom.tree);
        let value = self.dom.engine.computed_value(&self.dom.tree, node, &dashed(property));
        value.unwrap_or_default()
    }

    fn supports(&self, property: &str, value: &str) -> bool {
        self.dom.engine.supports_declaration(&dashed(property), value)
    }

    fn expected(&mut self, read: &str, expect: &Keyframe) -> String {
        let key = (read.to_owned(), expect.clone());
        if let Some(v) = self.expected_cache.get(&key) {
            return v.clone();
        }
        let node = self.targets.expected;
        if let Keyframe::Value(v) = expect {
            self.set(node, read, v);
        }
        let value = self.computed(node, read);
        self.restore();
        self.expected_cache.insert(key, value.clone());
        value
    }

    fn expected_style(&mut self, read: &str, expect: &Keyframe) -> Option<Arc<ComputedStyle>> {
        let node = self.targets.expected;
        if let Keyframe::Value(v) = expect {
            self.set(node, read, v);
        }
        self.dom.engine.restyle(&self.dom.tree);
        let style = self.dom.engine.style(node).or_else(|| self.dom.engine.style_of_undisplayed(&self.dom.tree, node));
        self.restore();
        style
    }
}

fn target_container(dom: &mut Dom, parent: usize, template: Option<usize>, class: &str) -> (NodeId, Option<String>) {
    let container = dom.create(HTML_NAMESPACE, "div");
    dom.set_attr(container, "", "class", "container");
    dom.append(parent, container);
    let mut target = None;
    if let Some(t) = template {
        for child in dom.nodes[t].children.clone() {
            let copy = dom.clone_tree(child);
            dom.append(container, copy);
            let mut all = vec![copy];
            dom.descendants(copy, &mut all);
            for n in all {
                if !dom.is_element(n) {
                    continue;
                }
                if let Some(style) = dom.attr_value(n, "", "style").map(str::to_owned) {
                    dom.engine.set_inline_style(id(n), Some(&style)).unwrap();
                }
                if target.is_none() && dom.attr_value(n, "", "class").is_some_and(|c| c.split_ascii_whitespace().any(|w| w == "target")) {
                    target = Some(n);
                }
            }
        }
    }
    let target = target.unwrap_or(container);
    add_classes(dom, target, &["target", class]);
    if let Some(p) = dom.nodes[target].parent.filter(|&p| dom.is_element(p)) {
        add_classes(dom, p, &["parent"]);
    }
    (id(target), dom.attr_value(target, "", "style").map(str::to_owned))
}

fn add_classes(dom: &mut Dom, node: usize, add: &[&str]) {
    let mut classes: Vec<String> = dom.attr_value(node, "", "class").unwrap_or("").split_ascii_whitespace().map(str::to_owned).collect();
    for c in add {
        if !classes.iter().any(|x| x == c) {
            classes.push((*c).to_owned());
        }
    }
    dom.set_attr(node, "", "class", &classes.join(" "));
}

fn create_easing(y: f64) -> String {
    if y == 0.0 {
        "steps(1, end)".to_owned()
    } else if y == 1.0 {
        "steps(1, start)".to_owned()
    } else if y == 0.5 {
        "linear".to_owned()
    } else {
        let b = (8.0 * y - 1.0) / 6.0;
        format!("cubic-bezier(0, {b}, 1, {b})")
    }
}

static NEXT_ANIMATION: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn css_animation(page: &mut Page, target: NodeId, sample: &Sample) -> Option<Arc<ComputedStyle>> {
    let property = dashed(&sample.property);
    let frame = |selector: &str, keyframe: &Keyframe, composite: Composite, composed: bool| match keyframe {
        Keyframe::Neutral => String::new(),
        Keyframe::Value(v) if composed => format!("{selector} {{{property}:{v};animation-composition:{}}}", composite.name()),
        Keyframe::Value(v) => format!("{selector} {{{property}:{v};}}"),
    };
    let composed = sample.from_composite != Composite::Replace || sample.to_composite != Composite::Replace;
    let id = NEXT_ANIMATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let css = format!(
        "@keyframes animation{id} {{{}{}}}",
        frame("from", &sample.from, sample.from_composite, composed),
        frame("to", &sample.to, sample.to_composite, composed)
    );
    let sheet = page.dom.engine.add_sheet(&css, Origin::Author, "", None)?;
    page.set(target, "animation-name", &format!("animation{id}"));
    page.set(target, "animation-duration", "100s");
    page.set(target, "animation-delay", "-50s");
    page.set(target, "animation-timing-function", &create_easing(sample.progress));
    page.dom.engine.restyle(&page.dom.tree);
    let style = page.dom.engine.style(target);
    page.dom.engine.remove_sheet(sheet);
    style
}

fn css_transition(page: &mut Page, target: NodeId, sample: &Sample, all: bool, allow_discrete: bool) -> Option<Arc<ComputedStyle>> {
    let property = dashed(&sample.property);
    let value = |k: &Keyframe| match k {
        Keyframe::Neutral => String::new(),
        Keyframe::Value(v) => v.clone(),
    };
    page.set(target, &property, &value(&sample.from));
    page.computed(target, &property);
    page.set(target, "transition-duration", "100s");
    page.set(target, "transition-delay", "-50s");
    page.set(target, "transition-timing-function", &create_easing(sample.progress));
    page.set(target, "transition-property", if all { "all" } else { &property });
    if allow_discrete {
        page.set(target, "transition-behavior", "allow-discrete");
    }
    page.set(target, &property, &value(&sample.to));
    page.dom.engine.restyle(&page.dom.tree);
    let style = page.dom.engine.style(target);
    page.set(target, "transition-property", "none");
    page.dom.engine.restyle(&page.dom.tree);
    style
}

fn sample(page: &mut Page, target: NodeId, sample: &Sample) -> Option<Arc<ComputedStyle>> {
    if sample.driver == Driver::CssAnimation && !sample.property.starts_with("--") {
        return css_animation(page, target, sample);
    }
    if let Driver::CssTransition { all, allow_discrete } = sample.driver
        && !sample.property.starts_with("--")
    {
        return css_transition(page, target, sample, all, allow_discrete);
    }
    let keyframe = |k: &Keyframe| match k {
        Keyframe::Neutral => acss::Keyframe::Neutral,
        Keyframe::Value(v) => acss::Keyframe::Value(v.clone()),
    };
    let composite = |c: Composite| match c {
        Composite::Replace => acss::Composite::Replace,
        Composite::Add => acss::Composite::Add,
        Composite::Accumulate => acss::Composite::Accumulate,
    };
    let driver = match sample.driver {
        Driver::CssAnimation => acss::Driver::CssAnimation,
        Driver::WebAnimation => acss::Driver::WebAnimation,
        Driver::CssTransition { all, allow_discrete } => acss::Driver::CssTransition { all, allow_discrete },
    };
    let request = acss::Sample {
        property: dashed(&sample.property),
        from: keyframe(&sample.from),
        from_composite: composite(sample.from_composite),
        to: keyframe(&sample.to),
        to_composite: composite(sample.to_composite),
        driver,
        progress: sample.progress,
    };
    page.dom.engine.sample_animation_style(&page.dom.tree, target, &request)
}

fn endpoints(page: &mut Page, target: NodeId, sample: &Sample, read: &str) -> Option<String> {
    let at = if sample.progress == 0.0 {
        &sample.from
    } else if sample.progress == 1.0 {
        &sample.to
    } else {
        return None;
    };
    let Keyframe::Value(v) = at else { return None };
    page.set(target, &sample.property, v);
    let value = page.computed(target, read);
    page.restore();
    Some(value)
}

#[derive(Default)]
struct Tally {
    passed: usize,
    failed: usize,
}

#[derive(Default)]
struct Report {
    calls: usize,
    units: usize,
    by_helper: BTreeMap<String, Tally>,
    by_method: BTreeMap<&'static str, Tally>,
    by_directory: BTreeMap<String, Tally>,
    by_property: BTreeMap<String, Tally>,
    fail_reasons: BTreeMap<&'static str, usize>,
    failures: Vec<String>,
    buckets: BTreeMap<&'static str, usize>,
    file_buckets: BTreeMap<&'static str, usize>,
    self_check: Tally,
    self_check_failures: Vec<String>,
    lines: Vec<String>,
}

const NOT_IMPLEMENTED: &str = "acss gave no value";
const UNSUPPORTED: &str = "CSS.supports is false for from / to / underlying";
const MISMATCH: &str = "sampled value differs from the expected one";
const NEEDS_BOX: &str = "transforms differ and their matrices depend on the box size (not judged)";
const LAYOUT_DECIDES: &str = "computed values differ where only the laid-out used values could be compared (not judged)";

impl Report {
    fn verdict(&mut self, file: &str, at: &str, helper: &str, unit: &Unit, outcome: Result<(), (&'static str, String)>) {
        let dir = file.split('/').take(2).collect::<Vec<_>>().join("/");
        let ok = outcome.is_ok();
        let count = |t: &mut Tally| if ok { t.passed += 1 } else { t.failed += 1 };
        count(self.by_helper.entry(helper.to_owned()).or_default());
        count(self.by_method.entry(unit.method.name()).or_default());
        count(self.by_directory.entry(dir).or_default());
        count(self.by_property.entry(unit.sample.property.clone()).or_default());
        match outcome {
            Ok(()) => self.lines.push(format!("{at}\t{}\tpass", unit.name(helper))),
            Err((reason, why)) => {
                *self.fail_reasons.entry(reason).or_default() += 1;
                self.lines.push(format!("{at}\t{}\tfail", unit.name(helper)));
                if reason != NOT_IMPLEMENTED {
                    self.failures.push(format!("{file}: {}: {why}", unit.name(helper)));
                }
            }
        }
    }

    fn bucket(&mut self, at: &str, name: &'static str, units: usize) {
        *self.buckets.entry(name).or_default() += units;
        self.lines.push(format!("{at}\t\tnot judged ({units} subtests): {name}"));
    }
}

fn judge_unit(page: &mut Page, call: &Call, unit: &Unit, self_check: bool, report: &mut Report) -> Result<(), (&'static str, String)> {
    let s = &unit.sample;
    let options = call.args.first().and_then(Value::as_object);
    let mut checks: Vec<String> = [&s.from, &s.to].iter().filter_map(|k| k.value().filter(|v| !v.is_empty()).map(str::to_owned)).collect();
    if let Some(u) = options.and_then(|o| o.get("underlying")).and_then(Value::as_str) {
        checks.push(u.to_owned());
    }
    for v in &checks {
        if !page.supports(&s.property, v) {
            return Err((UNSUPPORTED, format!("CSS.supports({}, {v:?}) is false", s.property)));
        }
    }
    let expected = page.expected(&unit.read, &unit.expect);
    let target = page.targets.actual;
    if let Some(base) = &unit.base {
        page.set(target, &s.property, base);
    }
    let actual_style = sample(page, target, s);
    let actual = actual_style.as_ref().and_then(|style| style.value(&dashed(&unit.read)));
    let checked = if self_check && call.helper == "test_interpolation" { endpoints(page, target, s, &unit.read) } else { None };
    if let Some(value) = checked {
        let ok = normalize(&value) == normalize(&expected);
        if ok {
            report.self_check.passed += 1;
        } else {
            report.self_check.failed += 1;
            report.self_check_failures.push(format!("{}: endpoint {value:?}, expected {expected:?}", unit.name(&call.helper)));
        }
    }
    page.restore();
    let Some(actual) = actual else { return Err((NOT_IMPLEMENTED, s.text())) };
    if resolved(&unit.read) == Resolved::Matrix {
        let Some(expected_style) = page.expected_style(&unit.read, &unit.expect) else { return Err((NOT_IMPLEMENTED, s.text())) };
        let Some(actual_style) = actual_style else { return Err((NOT_IMPLEMENTED, s.text())) };
        return transform_verdict(s, (&actual_style, &actual), (&expected_style, &expected));
    }
    if normalize(&actual) == normalize(&expected) {
        return Ok(());
    }
    if resolved(&unit.read) == Resolved::Used {
        let expected_style = page.expected_style(&unit.read, &unit.expect);
        let (Some(a), Some(e)) = (used_text(actual_style.as_deref(), &unit.read, &actual), used_text(expected_style.as_deref(), &unit.read, &expected)) else {
            return Err((LAYOUT_DECIDES, String::new()));
        };
        if normalize(&a) == normalize(&e) {
            return Ok(());
        }
        return Err((MISMATCH, format!("{} gave {actual:?} = {a}, expected {expected:?} = {e}", s.text())));
    }
    Err((MISMATCH, format!("{} gave {actual:?}, expected {expected:?}", s.text())))
}

fn not_judged(call: &Call, after_write: bool) -> Option<&'static str> {
    let options = call.args.first().and_then(Value::as_object);
    let property = options.and_then(|o| o.get("property")).and_then(Value::as_str).unwrap_or_default();
    if PropertyId::parse(property).is_none() {
        return Some("property not in our table");
    }
    if call.custom == Some(true) {
        return Some("custom comparison function (not judged)");
    }
    if call.args.iter().any(|a| a.to_string().contains(['\u{E000}', '\u{E001}'])) {
        return Some("expected uses a run-time read (not judged)");
    }
    if after_write {
        return Some("script changed the page before the call (not replayed)");
    }
    None
}

#[test]
#[ignore = "needs WPT: run scripts/wpt/judge.sh (docs/verification.md)"]
fn wpt_interpolation() {
    let calls_path = std::env::var("WPT_INTERPOLATION").expect("WPT_INTERPOLATION");
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let ua_text = std::env::var_os("UA_SHEET").map(|p| {
        let path = Path::new(&p);
        std::fs::read_to_string(path).unwrap_or_else(|err| panic!("UA_SHEET {}: {err}", path.display()))
    });
    let ua = ua_text.as_deref().map(|text| Shared::new(&[text]));
    let self_check = std::env::var("WPT_INTERPOLATION_SELF_CHECK").is_ok_and(|v| v == "1");
    let files: Vec<FileCalls> = serde_json::from_str(&std::fs::read_to_string(&calls_path).unwrap()).unwrap();
    let mut report = Report::default();
    for f in &files {
        let calls: Vec<(usize, &Call)> = f.calls.iter().enumerate().filter(|(_, c)| is_interpolation(&c.helper)).collect();
        if calls.is_empty() {
            continue;
        }
        if !f.errors.is_empty() {
            *report.file_buckets.entry("files with a script error (calls before it still count)").or_default() += 1;
        }
        let mut page = Page::load(&wpt, &wpt.join(&f.file), ua.as_deref());
        for (i, call) in calls {
            report.calls += 1;
            let at = format!("{}\t{i}", f.file);
            let units = match expand(call) {
                Ok(units) => units,
                Err(why) => {
                    report.bucket(&at, why, 0);
                    continue;
                }
            };
            report.units += units.len();
            let after_write = f.writes.iter().any(|w| w.at <= i);
            if let Some(why) = not_judged(call, after_write) {
                report.bucket(&at, why, units.len());
                continue;
            }
            let Some(page) = page.as_mut() else {
                report.bucket(&at, "file could not be loaded", units.len());
                continue;
            };
            for unit in &units {
                if PropertyId::parse(&unit.read).is_none() {
                    report.bucket(&at, "expected property not in our table", 1);
                    continue;
                }
                let outcome = judge_unit(page, call, unit, self_check, &mut report);
                if let Err((bucket @ (LAYOUT_DECIDES | NEEDS_BOX), _)) = outcome {
                    report.bucket(&at, bucket, 1);
                    continue;
                }
                report.verdict(&f.file, &at, &call.helper, unit, outcome);
            }
        }
    }
    assert!(!report.by_helper.is_empty(), "no interpolation subtests judged from {calls_path} under {}", wpt.display());
    print_report(&report, self_check);
    let count = report.lines.iter().filter(|line| line.ends_with("\tpass")).count();
    common::expectations::check("wpt_interpolation", count, report.lines.into_iter().filter(|line| !line.ends_with("\tpass")));
}

fn is_interpolation(helper: &str) -> bool {
    matches!(helper, "test_interpolation" | "test_no_interpolation" | "test_not_animatable" | "test_composition")
}

fn pairs<K: ToString>(map: &BTreeMap<K, Tally>) -> Map<String, Value> {
    map.iter().map(|(k, t)| (k.to_string(), serde_json::json!([t.passed, t.passed + t.failed]))).collect()
}

fn print_report(report: &Report, self_check: bool) {
    let (passed, failed) = report.by_helper.values().fold((0, 0), |(p, f), t| (p + t.passed, f + t.failed));
    let skipped: usize = report.buckets.values().sum();
    println!("WPT interpolation calls recorded: {} ({} subtests)", report.calls, report.units);
    println!("judged subtests: {} ({passed} passed, {failed} failed)", passed + failed);
    for (reason, n) in &report.fail_reasons {
        println!("  failed, {reason}: {n}");
    }
    println!("not judged subtests: {skipped}");
    for (bucket, n) in &report.buckets {
        println!("  {bucket}: {n}");
    }
    for (bucket, n) in &report.file_buckets {
        println!("  {bucket}: {n}");
    }
    if self_check {
        let t = &report.self_check;
        println!("self-check, endpoints read back from the engine (not a verdict): {}/{}", t.passed, t.passed + t.failed);
        let shown: usize = std::env::var("WPT_INTERPOLATION_SELF_CHECK_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        for line in report.self_check_failures.iter().take(shown) {
            println!("SELF-CHECK MISMATCH {line}");
        }
    }
    println!("by helper:");
    for (h, t) in &report.by_helper {
        println!("  {h}: {}/{}", t.passed, t.passed + t.failed);
    }
    println!("by method:");
    for (m, t) in &report.by_method {
        println!("  {m}: {}/{}", t.passed, t.passed + t.failed);
    }
    println!("by directory:");
    for (d, t) in &report.by_directory {
        println!("  {d}: {}/{}", t.passed, t.passed + t.failed);
    }
    let limit: usize = std::env::var("WPT_INTERPOLATION_FAILURES").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    for line in report.failures.iter().take(limit) {
        println!("FAIL {line}");
    }
    if report.failures.len() > limit {
        println!("FAIL ... {} more", report.failures.len() - limit);
    }
    if let Ok(path) = std::env::var("WPT_INTERPOLATION_CALLS") {
        std::fs::write(path, report.lines.join("\n") + "\n").unwrap();
    }
    if let Ok(path) = std::env::var("WPT_INTERPOLATION_SUMMARY") {
        let summary = serde_json::json!({
            "recorded_calls": report.calls,
            "recorded_subtests": report.units,
            "judged": passed + failed,
            "passed": passed,
            "failed_by_reason": report.fail_reasons,
            "not_judged": report.buckets,
            "files": report.file_buckets,
            "by_helper": pairs(&report.by_helper),
            "by_method": pairs(&report.by_method),
            "by_directory": pairs(&report.by_directory),
            "by_property": pairs(&report.by_property),
        });
        std::fs::write(path, serde_json::to_string_pretty(&summary).unwrap() + "\n").unwrap();
    }
}

#[test]
fn normalize_matches_wpt() {
    assert_eq!(round_numbers("1.005 0.125 -0.001 2.50px 3.0 .5 1.5e-7 -1.999 12"), "1 0.13 0 2.5px 3 0.5 0 -2 12");
    assert_eq!(round_numbers("0.145 0.375 9.995"), "0.14 0.38 9.99");
    assert_eq!(round_numbers("rgba(1, 2, 3, 0.333333)"), "rgba(1, 2, 3, 0.33)");
    assert_eq!(normalize("rgb(1,2,3)"), "rgb ( 1 , 2 , 3 ) ");
    assert_eq!(normalize("translate(-10.5px,  2e-3px)"), "translate ( - 10.5px , 2e - 3px ) ");
    assert_eq!(normalize("calc(10px + 0.001%)"), "calc ( 10px + 0 % ) ");
    assert_eq!(normalize("a_b-c"), "a_b - c ");
    assert_eq!(normalize("é"), "é ");
    assert_eq!(normalize("url(\"http://web-platform.test:8000/css/a/b.png\")"), "url ( http : / / web - platform.test : 8000 / ... / b.png ) ");
    assert_eq!(normalize(" 1px   2px "), " 1px 2px ");
}

fn call(json: Value) -> Call {
    serde_json::from_value(json).unwrap()
}

#[test]
fn expansion_follows_interpolation_testcommon() {
    let plain =
        call(serde_json::json!({"helper": "test_interpolation", "args": [{"property": "opacity", "from": "0", "to": "1"}, [{"at": 0.5, "expect": "0.5"}]]}));
    let units = expand(&plain).unwrap();
    assert_eq!(units.iter().map(|u| u.method).collect::<Vec<_>>(), INTERPOLATION_METHODS);
    assert_eq!(units[0].base.as_deref(), Some("0"));
    assert_eq!(units[2].base, None);

    let discrete = call(serde_json::json!({"helper": "test_no_interpolation", "args": [{"property": "--x", "from": "a", "to": "b"}]}));
    let units = expand(&discrete).unwrap();
    let methods: Vec<Method> = units.iter().map(|u| u.method).collect();
    assert!(!methods.contains(&Method::TransitionsAll) && !methods.contains(&Method::TransitionsAllAllowDiscrete));
    assert_eq!(units.len(), 4 * 7);
    let at = |m: Method, p: f64| units.iter().find(|u| u.method == m && u.sample.progress == p).map(|u| u.expect.clone());
    assert_eq!(at(Method::Transitions, -0.3), Some(Keyframe::Value("b".into())));
    assert_eq!(at(Method::Animations, 0.3), Some(Keyframe::Value("a".into())));
    assert_eq!(at(Method::Animations, 0.5), Some(Keyframe::Value("b".into())));
    assert_eq!(at(Method::TransitionsAllowDiscrete, 0.3), Some(Keyframe::Value("a".into())));

    let not_animatable = call(serde_json::json!({"helper": "test_not_animatable", "args": [{"property": "x", "from": "a", "to": "b", "underlying": "u"}]}));
    let units = expand(&not_animatable).unwrap();
    assert_eq!(units.len(), 6 * 7);
    assert!(units.iter().filter(|u| u.method == Method::WebAnimations).all(|u| u.expect == Keyframe::Value("u".into()) && u.base.as_deref() == Some("u")));
    assert!(units.iter().filter(|u| u.method == Method::Transitions).all(|u| u.expect == Keyframe::Value("b".into()) && u.base.as_deref() == Some("a")));

    let options = call(serde_json::json!({"helper": "test_interpolation", "args": [
        {"property": "display", "from": "", "to": "none", "method": "CSS Transitions", "behavior": "allow-discrete",
         "CSS Transitions": [{"at": 0.1, "expect": "block", "option": "inline"}]},
        [{"at": 0.1, "expect": "none"}]]}));
    let units = expand(&options).unwrap();
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].expect, Keyframe::Value("inline".into()));
    assert_eq!(units[0].sample.driver, Driver::CssTransition { all: false, allow_discrete: true });
    let web =
        call(serde_json::json!({"helper": "test_interpolation", "args": [{"property": "display", "from": "", "to": "none"}, [{"at": 0.1, "expect": "none"}]]}));
    assert!(!expand(&web).unwrap().iter().any(|u| u.method == Method::WebAnimations));

    let neutral = call(serde_json::json!({"helper": "test_interpolation", "args": [{"property": "font", "from": {"neutral": true}, "to": "10px a"},
        [{"at": 0.5, "expect": {"font-size": "5px", "font-family": {"neutral": true}}}]]}));
    let units = expand(&neutral).unwrap();
    assert_eq!(units.len(), 8);
    assert!(units.iter().any(|u| u.read == "font-family" && u.expect == Keyframe::Neutral));
    assert!(units.iter().filter(|u| u.method == Method::Transitions).all(|u| u.base.is_none()));

    let composition = call(serde_json::json!({"helper": "test_composition", "args": [
        {"property": "opacity", "underlying": "0.1", "addFrom": "0.2", "replaceTo": "0.3"}, [{"at": 0.5, "expect": "0.35"}]]}));
    let units = expand(&composition).unwrap();
    assert_eq!(units.iter().map(|u| u.method).collect::<Vec<_>>(), COMPOSITION_METHODS);
    assert_eq!((units[0].sample.from_composite, units[0].sample.to_composite), (Composite::Add, Composite::Replace));
    assert_eq!(units[0].base.as_deref(), Some("0.1"));
}

#[test]
fn layout_resolved_reads_are_judged_where_sound() {
    assert_eq!(resolved("transform"), Resolved::Matrix);
    assert_eq!(resolved("width"), Resolved::Used);
    assert_eq!(resolved("margin"), Resolved::Used);
    assert_eq!(resolved("grid-template-columns"), Resolved::Used);
    assert_eq!(resolved("min-width"), Resolved::Computed);
    assert_eq!(resolved("max-block-size"), Resolved::Computed);
    assert_eq!(resolved("opacity"), Resolved::Computed);
    assert!(layout_free("10px 0 -2.5px"));
    assert!(layout_free("1px, 2px"));
    assert!(!layout_free("50%"));
    assert!(!layout_free("calc(50% + 2px)"));
    assert!(!layout_free("auto"));
    assert!(!layout_free("1fr"));
}
