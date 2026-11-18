#![cfg(test)]

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use acss::properties::PropertyId;
use acss::{Engine, HTML_NAMESPACE, Host, NodeId, Origin, Shared};
use common::html::{Dom, id, index, parse_html};
use serde::Deserialize;
use serde_json::Value;

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

#[derive(Deserialize)]
struct FileCalls {
    file: String,
    calls: Vec<Call>,
    errors: Vec<String>,
    writes: Vec<Write>,
    #[serde(default)]
    reads: Vec<Read>,
}

#[derive(Deserialize)]
struct Call {
    helper: String,
    args: Vec<Value>,
    custom: Option<bool>,
    epsilon: Option<f64>,
}

#[derive(Deserialize)]
struct Write {
    path: Vec<String>,
    key: String,
    value: Value,
    at: usize,
}

#[derive(Deserialize)]
struct Read {
    id: usize,
    path: Option<Vec<String>>,
    pseudo: Option<String>,
    property: String,
    at: usize,
    writes: usize,
}

const READ_OPEN: char = '\u{E000}';
const READ_CLOSE: char = '\u{E001}';
const READ_NO_ELEMENT: &str = "expected uses a run-time read of an element the replay cannot find (not judged)";
const READ_NO_PROPERTY: &str = "expected uses a run-time read of a property not in our table (not judged)";
const READ_LAYOUT: &str = "expected uses a run-time read of a value that needs layout (not judged)";
const READ_PSEUDO: &str = "expected uses a run-time read of a pseudo-element (not judged)";
const READ_TAINTED: &str = "expected uses a run-time read after a write the replay cannot make (not judged)";
const READ_MANGLED: &str = "expected uses a run-time read the script took apart (not judged)";

type Reads = HashMap<usize, Result<String, &'static str>>;

#[derive(Default)]
struct Tally {
    passed: usize,
    failed: usize,
}

#[derive(Default)]
struct Report {
    by_property: BTreeMap<String, Tally>,
    by_helper: BTreeMap<String, Tally>,
    failures: BTreeMap<String, Vec<String>>,
    buckets: BTreeMap<&'static str, usize>,
    from_reads: Tally,
    from_reads_by_file: BTreeMap<String, Tally>,
    from_reads_failures: Vec<String>,
    at: String,
    calls: Vec<String>,
}

impl Report {
    fn verdict(&mut self, helper: &str, property: &str, file: &str, outcome: Result<(), String>) {
        let p = self.by_property.entry(property.to_owned()).or_default();
        let h = self.by_helper.entry(helper.to_owned()).or_default();
        match outcome {
            Ok(()) => {
                p.passed += 1;
                h.passed += 1;
                self.calls.push(format!("{}\t{helper}\tpass", self.at));
            }
            Err(why) => {
                p.failed += 1;
                h.failed += 1;
                self.calls.push(format!("{}\t{helper}\tfail", self.at));
                self.failures.entry(property.to_owned()).or_default().push(format!("{file}: {helper}: {why}"));
            }
        }
    }

    fn verdict_from_reads(&mut self, helper: &str, property: &str, file: &str, outcome: Result<(), String>) {
        let f = self.from_reads_by_file.entry(file.to_owned()).or_default();
        match outcome {
            Ok(()) => {
                f.passed += 1;
                self.from_reads.passed += 1;
                self.calls.push(format!("{}\t{helper}\tpass (expected from the engine's own read)", self.at));
            }
            Err(why) => {
                f.failed += 1;
                self.from_reads.failed += 1;
                self.calls.push(format!("{}\t{helper}\tfail (expected from the engine's own read)", self.at));
                self.from_reads_failures.push(format!("{property}: {file}: {helper}: {why}"));
            }
        }
    }

    fn bucket(&mut self, name: &'static str) {
        *self.buckets.entry(name).or_default() += 1;
        self.calls.push(format!("{}\t\tnot judged: {name}", self.at));
    }
}

fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        Some(Value::String(s)) => Some(vec![s.clone()]),
        Some(Value::Array(items)) => Some(items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect()),
        _ => None,
    }
}

fn numbers(text: &str) -> Vec<f64> {
    text.split([' ', '(', ',']).filter_map(|p| p.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%' || c == ')').parse().ok()).collect()
}

fn fuzzy_equal(actual: &str, expected: &str, epsilon: f64) -> bool {
    let strip = |s: &str| s.chars().filter(|c| !c.is_ascii_digit() && *c != '.').collect::<String>();
    let (a, e) = (numbers(actual), numbers(expected));
    a.len() == e.len() && a.iter().zip(&e).all(|(x, y)| (x - y).abs() <= epsilon) && strip(actual) == strip(expected)
}

fn matches(read: &str, expected: &[String], epsilon: Option<f64>) -> bool {
    match epsilon {
        Some(eps) => expected.iter().any(|e| fuzzy_equal(read, e, eps)),
        None => expected.iter().any(|e| e == read),
    }
}

fn dashed(name: &str) -> String {
    if name.starts_with("--") || !name.chars().any(|c| c.is_ascii_uppercase()) {
        return name.to_owned();
    }
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn layout_resolved(property: &str) -> bool {
    match PropertyId::parse(property) {
        Some(PropertyId::Longhand(l)) => l.layout_resolved(),
        Some(PropertyId::Shorthand(s)) => s.longhands().iter().any(|l| l.layout_resolved()),
        _ => false,
    }
}

struct Page {
    dom: Dom,
    root: usize,
}

impl Page {
    fn load(wpt: &Path, file: &Path, ua: Option<&Shared>) -> Option<Page> {
        let text = std::fs::read_to_string(file).ok()?;
        let mut dom = Dom::load_with(parse_html(&text), ua.map_or_else(Engine::new, Engine::with_shared));
        let served = file.strip_prefix(wpt).ok().map(|p| format!("http://web-platform.test:8000/{}", p.to_string_lossy()));
        dom.engine.set_base_url(served.as_deref());
        let root = dom.document_element().map(index)?;
        dom.html_states(root);
        let mut all = vec![root];
        dom.descendants(root, &mut all);
        for i in all {
            if !dom.is_element(i) {
                continue;
            }
            let html = dom.nodes[i].ns == HTML_NAMESPACE;
            let local = dom.nodes[i].local.clone();
            if local == "style" && (html || dom.nodes[i].ns == SVG_NAMESPACE) {
                let css: String = dom.nodes[i].children.iter().map(|c| dom.nodes[*c].text.clone()).collect();
                let media = dom.attr_value(i, "", "media").unwrap_or("").to_owned();
                dom.engine.add_sheet(&css, Origin::Author, &media, None);
            } else if html
                && local == "link"
                && dom.attr_value(i, "", "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")))
                && let Some(href) = dom.attr_value(i, "", "href")
            {
                let path = if let Some(rest) = href.strip_prefix('/') { wpt.join(rest) } else { file.parent().map(|d| d.join(href)).unwrap_or_default() };
                if let Ok(css) = std::fs::read_to_string(&path) {
                    dom.engine.add_sheet(&css, Origin::Author, "", None);
                }
            }
            if let Some(style) = dom.attr_value(i, "", "style").map(str::to_owned) {
                dom.engine.set_inline_style(id(i), Some(&style)).unwrap();
            }
        }
        Some(Page { dom, root })
    }

    fn by_id(&self, wanted: &str) -> Option<NodeId> {
        self.dom.by_id(self.root, wanted).map(id)
    }

    fn set(&mut self, node: NodeId, property: &str, value: &str) {
        let property = dashed(property);
        let _ = self.dom.engine.set_inline_property(node, &property, "", "");
        let _ = self.dom.engine.set_inline_property(node, &property, value, "");
    }

    fn computed(&mut self, node: NodeId, property: &str) -> String {
        let mut engine = std::mem::take(&mut self.dom.engine);
        engine.restyle(&self.dom);
        let value = engine.computed_value(&self.dom, node, &dashed(property));
        self.dom.engine = engine;
        value.unwrap_or_default()
    }

    fn supports(&self, property: &str, value: &str) -> bool {
        self.dom.engine.supports_declaration(&dashed(property), value)
    }

    fn element(&self, path: &[String]) -> Option<(NodeId, usize)> {
        match path.first().map(String::as_str) {
            Some(first) if first.starts_with('#') => Some((self.by_id(first.trim_start_matches('#'))?, 1)),
            Some("document") => {
                let node = match path.get(1).map(String::as_str) {
                    Some("documentElement") => self.dom.document_element(),
                    Some(call) if call.starts_with("getElementById(") => self.by_id(call.trim_start_matches("getElementById(").trim_end_matches(')')),
                    Some(call) if call.starts_with("querySelector(#") => self.by_id(call.trim_start_matches("querySelector(#").trim_end_matches(')')),
                    _ => None,
                };
                Some((node?, 2))
            }
            _ => None,
        }
    }

    fn read(&mut self, read: &Read, tainted: bool) -> Result<String, &'static str> {
        if tainted {
            return Err(READ_TAINTED);
        }
        let path = read.path.as_deref().ok_or(READ_NO_ELEMENT)?;
        let (node, used) = self.element(path).ok_or(READ_NO_ELEMENT)?;
        if used != path.len() {
            return Err(READ_NO_ELEMENT);
        }
        if read.pseudo.as_deref().is_some_and(|p| !p.is_empty()) {
            return Err(READ_PSEUDO);
        }
        let property = if read.property == "cssFloat" { "float".to_owned() } else { dashed(&read.property) };
        if PropertyId::parse(&property).is_none() {
            return Err(READ_NO_PROPERTY);
        }
        if layout_resolved(&property) {
            return Err(READ_LAYOUT);
        }
        let mut engine = std::mem::take(&mut self.dom.engine);
        engine.restyle(&self.dom);
        let value = engine.computed_value(&self.dom, node, &property);
        self.dom.engine = engine;
        value.ok_or(READ_NO_PROPERTY)
    }

    fn replay(&mut self, write: &Write) -> bool {
        let Some((node, used)) = self.element(&write.path) else { return false };
        let rest: Vec<&str> = write.path.iter().skip(used).map(String::as_str).collect();
        let text = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        match (rest.as_slice(), write.key.as_str()) {
            (["style"], "removeProperty()") => {
                let name = write.value.as_array().and_then(|a| a.first()).and_then(text).unwrap_or_default();
                let _ = self.dom.engine.remove_inline_property(node, &dashed(&name));
                true
            }
            (["style"], "setProperty()") => {
                let args = write.value.as_array().cloned().unwrap_or_default();
                let name = args.first().and_then(text).unwrap_or_default();
                let value = args.get(1).and_then(text).unwrap_or_default();
                let priority = args.get(2).and_then(text).unwrap_or_default();
                let _ = self.dom.engine.set_inline_property(node, &dashed(&name), &value, &priority);
                true
            }
            (["style"], "cssText") | ([], "style") => {
                let Some(css) = text(&write.value) else { return false };
                self.dom.engine.set_inline_style(node, Some(&css)).unwrap();
                true
            }
            (["style"], key) => {
                let Some(value) = text(&write.value) else { return false };
                self.set(node, key, &value);
                true
            }
            _ => false,
        }
    }
}

fn fill_text(text: &str, reads: &Reads, used: &mut bool) -> Result<String, &'static str> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find([READ_OPEN, READ_CLOSE]) {
        *used = true;
        let (before, after) = rest.split_at(open);
        let after = after.strip_prefix(READ_OPEN).ok_or(READ_MANGLED)?;
        let (id, tail) = after.split_once(READ_CLOSE).ok_or(READ_MANGLED)?;
        let id: usize = id.parse().map_err(|_| READ_MANGLED)?;
        out.push_str(before);
        out.push_str(reads.get(&id).ok_or(READ_MANGLED)?.as_ref().map_err(|why| *why)?);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

fn fill(value: &Value, reads: &Reads, used: &mut bool) -> Result<Value, &'static str> {
    Ok(match value {
        Value::String(s) => Value::String(fill_text(s, reads, used)?),
        Value::Array(items) => Value::Array(items.iter().map(|i| fill(i, reads, used)).collect::<Result<_, _>>()?),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| Ok((k.clone(), fill(v, reads, used)?))).collect::<Result<_, &'static str>>()?),
        other => other.clone(),
    })
}

fn expected_or(v: Option<&Value>, fallback: &str) -> Vec<String> {
    match strings(v) {
        Some(list) if !list.is_empty() => list,
        _ => vec![fallback.to_owned()],
    }
}

fn computed_value(page: &mut Page, target: NodeId, property: &str, specified: &str, expected: Vec<String>, epsilon: Option<f64>) -> Result<(), String> {
    if !page.supports(property, specified) {
        return Err(format!("CSS.supports({property}, {specified:?}) is false"));
    }
    page.set(target, property, specified);
    let read = page.computed(target, property);
    if !matches(&read, &expected, epsilon) {
        return Err(format!("{specified:?} computed to {read:?}, expected {expected:?}"));
    }
    if read != specified {
        page.set(target, property, &read);
        let again = page.computed(target, property);
        if again != read {
            return Err(format!("{specified:?}: computed {read:?} did not round-trip (got {again:?})"));
        }
    }
    Ok(())
}

fn pseudo_value(page: &mut Page, target: NodeId, pseudo: acss::Pseudo, property: &str, specified: &str, expected: Vec<String>) -> Result<(), String> {
    if !page.supports(property, specified) {
        return Err(format!("CSS.supports({property}, {specified:?}) is false"));
    }
    let read_with = |page: &mut Page, value: &str| {
        let mut engine = std::mem::take(&mut page.dom.engine);
        let sheet = engine.add_sheet(&format!("#target{} {{ {property}: {value} }}", pseudo.selector()), Origin::Author, "", None);
        engine.restyle(&page.dom);
        let read = engine.pseudo_computed_value(&page.dom, target, pseudo, property);
        if let Some(sheet) = sheet {
            engine.remove_sheet(sheet);
        }
        page.dom.engine = engine;
        read
    };
    let Some(read) = read_with(page, specified) else { return Err(format!("no {} style", pseudo.selector())) };
    if !expected.contains(&read) {
        return Err(format!("{specified:?} computed to {read:?} in {}, expected {expected:?}", pseudo.selector()));
    }
    if read != specified {
        let again = read_with(page, &read);
        if again.as_deref() != Some(read.as_str()) {
            return Err(format!("{specified:?}: computed {read:?} did not round-trip in {} (got {again:?})", pseudo.selector()));
        }
    }
    Ok(())
}

fn initial(page: &mut Page, target: NodeId, property: &str, initial: &[String]) -> Result<(), String> {
    page.set(target, property, "initial");
    let read = page.computed(target, property);
    page.set(target, property, "");
    if initial.contains(&read) { Ok(()) } else { Err(format!("initial computed to {read:?}, expected {initial:?}")) }
}

fn inherits(page: &mut Page, container: NodeId, target: NodeId, property: &str, other: &str, inherited: bool) -> Result<(), String> {
    page.set(container, property, "initial");
    page.set(target, property, "unset");
    let check = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_owned()) };
    let c = page.computed(container, property);
    check(c != other, "container with initial already equals other")?;
    let t = page.computed(target, property);
    check(t != other, "target with unset already equals other")?;
    page.set(container, property, other);
    let c = page.computed(container, property);
    check(c == other, &format!("container set to {other:?} computed to {c:?}"))?;
    let t = page.computed(target, property);
    if inherited {
        check(t == other, &format!("target did not inherit {other:?} (got {t:?})"))?;
    } else {
        check(t != other, &format!("target inherited {other:?} but the property does not inherit"))?;
    }
    page.set(target, property, "initial");
    let t = page.computed(target, property);
    if inherited {
        check(t != other, "target with initial still equals other")?;
    }
    page.set(target, property, "inherit");
    let t = page.computed(target, property);
    check(t == other, &format!("target with inherit computed to {t:?}, expected {other:?}"))?;
    page.set(container, property, "");
    page.set(target, property, "");
    Ok(())
}

#[test]
fn run_time_reads_fill_or_refuse() {
    let reads: Reads = [(0, Ok("rgb(255, 0, 0)".to_owned())), (1, Err(READ_LAYOUT))].into_iter().collect();
    let fill_one = |text: &str| {
        let mut used = false;
        fill_text(text, &reads, &mut used).map(|filled| (filled, used))
    };
    assert_eq!(fill_one("plain"), Ok(("plain".to_owned(), false)));
    assert_eq!(fill_one("a(\u{E000}0\u{E001}, \u{E000}0\u{E001})"), Ok(("a(rgb(255, 0, 0), rgb(255, 0, 0))".to_owned(), true)));
    assert_eq!(fill_one("\u{E000}1\u{E001}"), Err(READ_LAYOUT));
    assert_eq!(fill_one("\u{E000}7\u{E001}"), Err(READ_MANGLED));
    assert_eq!(fill_one("\u{E000}0"), Err(READ_MANGLED));
    assert_eq!(fill_one("0\u{E001}"), Err(READ_MANGLED));
    assert_eq!(fill_one("\u{E000}\u{E000}0\u{E001}"), Err(READ_MANGLED));
    let mut used = false;
    let filled = fill(&serde_json::json!(["x", ["\u{E000}0\u{E001}"], 3]), &reads, &mut used);
    assert_eq!(filled, Ok(serde_json::json!(["x", ["rgb(255, 0, 0)"], 3])));
    assert!(used);
}

#[test]
#[ignore = "needs the recorded WPT calls and a WPT checkout: see docs/verification.md"]
fn wpt_computed() {
    let calls_path = std::env::var("WPT_VALUES").expect("WPT_VALUES");
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let ua_text = std::env::var("UA_SHEET").ok().and_then(|p| std::fs::read_to_string(p).ok());
    let ua = ua_text.as_deref().map(Shared::new);
    let files: Vec<FileCalls> = serde_json::from_str(&std::fs::read_to_string(&calls_path).unwrap()).unwrap();
    let mut report = Report::default();
    let mut total = 0;
    for f in &files {
        let computed_calls: Vec<usize> = f.calls.iter().enumerate().filter(|(_, c)| is_computed(&c.helper)).map(|(i, _)| i).collect();
        if computed_calls.is_empty() {
            continue;
        }
        total += computed_calls.len();
        let Some(mut page) = Page::load(&wpt, &wpt.join(&f.file), ua.as_deref()) else {
            for i in &computed_calls {
                report.at = format!("{}\t{i}", f.file);
                report.bucket("file could not be loaded");
            }
            continue;
        };
        let mut tainted = false;
        let mut next_write = 0;
        let mut next_read = 0;
        let mut reads = Reads::new();
        for (i, call) in f.calls.iter().enumerate() {
            loop {
                if let Some(r) = f.reads.get(next_read).filter(|r| r.at <= i && r.writes <= next_write) {
                    reads.insert(r.id, page.read(r, tainted));
                    next_read += 1;
                } else if let Some(w) = f.writes.get(next_write).filter(|w| w.at <= i) {
                    if !page.replay(w) {
                        tainted = true;
                    }
                    next_write += 1;
                } else {
                    break;
                }
            }
            if !is_computed(&call.helper) {
                continue;
            }
            report.at = format!("{}\t{i}", f.file);
            judge(&mut page, call, &f.file, tainted, &reads, &mut report);
        }
        if !f.errors.is_empty() {
            report.at = format!("{}\t-", f.file);
            report.bucket("files with a script error (calls before it still count)");
        }
    }
    print_report(&report, total);
}

fn is_computed(helper: &str) -> bool {
    matches!(
        helper,
        "test_computed_value"
            | "fuzzy_test_computed_color"
            | "fuzzy_test_computed_color_property"
            | "assert_inherited"
            | "assert_not_inherited"
            | "test_pseudo_computed_value"
            | "testComputedValueGreaterOrLowerThan"
            | "testTransformValuesCloseTo"
    )
}

fn judge(page: &mut Page, call: &Call, file: &str, tainted: bool, reads: &Reads, report: &mut Report) {
    let text = |i: usize| call.args.get(i).and_then(Value::as_str).map(str::to_owned);
    let property = match call.helper.as_str() {
        "fuzzy_test_computed_color" => "color".to_owned(),
        "test_pseudo_computed_value" => text(1).unwrap_or_default(),
        "testTransformValuesCloseTo" => "transform".to_owned(),
        _ => text(0).unwrap_or_default(),
    };
    let property = dashed(&property);
    if PropertyId::parse(&property).is_none() {
        return report.bucket("property not in our table");
    }
    if tainted {
        return report.bucket("script changed the DOM outside a test (not replayable)");
    }
    if call.custom == Some(true) {
        return report.bucket("custom comparison function (not judged)");
    }
    if layout_resolved(&property) {
        return report.bucket("resolved value needs layout (not judged)");
    }
    let Some(target) = page.by_id("target") else { return report.bucket("no #target element") };
    match call.helper.as_str() {
        "test_computed_value" | "fuzzy_test_computed_color_property" | "fuzzy_test_computed_color" | "assert_inherited" | "assert_not_inherited" => {}
        "test_pseudo_computed_value" => {
            let pseudo = call.args.first().and_then(Value::as_str).and_then(acss::Pseudo::parse);
            let Some(pseudo) = pseudo else { return report.bucket("pseudo-element other than ::before and ::after (not built yet)") };
            let Some(specified) = text(2) else { return report.bucket("value is not a string") };
            let expected = expected_or(call.args.get(3), &specified);
            let outcome = pseudo_value(page, target, pseudo, &property, &specified, expected);
            return report.verdict(&call.helper, &property, file, outcome);
        }
        _ => return report.bucket("other helper"),
    }
    let mut from_reads = false;
    let args = match call.args.iter().map(|a| fill(a, reads, &mut from_reads)).collect::<Result<Vec<Value>, _>>() {
        Ok(args) => args,
        Err(why) => return report.bucket(why),
    };
    let text = |i: usize| args.get(i).and_then(Value::as_str).map(str::to_owned);
    let verdict = |report: &mut Report, helper: &str, outcome: Result<(), String>| {
        if from_reads { report.verdict_from_reads(helper, &property, file, outcome) } else { report.verdict(helper, &property, file, outcome) }
    };
    let outcome = if call.helper.starts_with("assert_") {
        let Some(container) = page.by_id("container") else { return report.bucket("no #container element") };
        let other = text(2).unwrap_or_default();
        let init = strings(args.get(1));
        if let Some(init) = init.filter(|v| !v.is_empty()) {
            let outcome = initial(page, target, &property, &init);
            verdict(report, "assert_initial", outcome);
        }
        inherits(page, container, target, &property, &other, call.helper == "assert_inherited")
    } else {
        let (spec_at, exp_at) = if call.helper == "fuzzy_test_computed_color" { (0, 1) } else { (1, 2) };
        let Some(specified) = text(spec_at) else { return report.bucket("value is not a string") };
        if matches!(args.get(exp_at), Some(Value::Object(_))) {
            return report.bucket("expected value read from the page at run time (not judged)");
        }
        let expected = expected_or(args.get(exp_at), &specified);
        computed_value(page, target, &property, &specified, expected, call.epsilon)
    };
    verdict(report, &call.helper, outcome);
}

fn print_report(report: &Report, total: usize) {
    let (passed, failed) = report.by_helper.values().fold((0, 0), |(p, f), t| (p + t.passed, f + t.failed));
    println!("WPT computed-value calls recorded: {total}");
    println!("judged: {} ({passed} passed, {failed} failed)", passed + failed);
    for (bucket, n) in &report.buckets {
        println!("  {bucket}: {n}");
    }
    let r = &report.from_reads;
    println!("counted apart, expected built from the engine's own computed value: {} ({} passed, {} failed)", r.passed + r.failed, r.passed, r.failed);
    for (file, t) in &report.from_reads_by_file {
        println!("  {file}: {}/{}", t.passed, t.passed + t.failed);
    }
    println!("by helper:");
    for (h, t) in &report.by_helper {
        println!("  {h}: {}/{}", t.passed, t.passed + t.failed);
    }
    println!("by property:");
    for (p, t) in &report.by_property {
        println!("  {p}: {}/{}", t.passed, t.passed + t.failed);
    }
    let limit: usize = std::env::var("WPT_VALUES_FAILURES").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    for (p, list) in &report.failures {
        for line in list.iter().take(limit) {
            println!("FAIL {p}: {line}");
        }
        if list.len() > limit {
            println!("FAIL {p}: ... {} more", list.len() - limit);
        }
    }
    for line in report.from_reads_failures.iter().take(limit) {
        println!("FAIL (expected from the engine's own read) {line}");
    }
    if report.from_reads_failures.len() > limit {
        println!("FAIL (expected from the engine's own read): ... {} more", report.from_reads_failures.len() - limit);
    }
    if let Ok(path) = std::env::var("WPT_COMPUTED_CALLS") {
        std::fs::write(path, report.calls.join("\n") + "\n").unwrap();
    }
    if let Ok(path) = std::env::var("WPT_COMPUTED_SUMMARY") {
        let summary = serde_json::json!({
            "recorded": total,
            "judged": passed + failed,
            "passed": passed,
            "not_judged": report.buckets,
            "expected_from_engine_reads": {
                "judged": r.passed + r.failed,
                "passed": r.passed,
                "by_file": report.from_reads_by_file.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
            },
            "by_helper": report.by_helper.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
            "by_property": report.by_property.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
        });
        std::fs::write(path, serde_json::to_string_pretty(&summary).unwrap() + "\n").unwrap();
    }
}
