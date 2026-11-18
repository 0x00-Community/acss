#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use acss::properties::PropertyId;
use acss::{Engine, HTML_NAMESPACE, Host, NodeId, Origin, Shared};
use common::html::{Dom, id, index, parse_html};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct FileCalls {
    file: String,
    calls: Vec<Call>,
    errors: Vec<String>,
    writes: Vec<Write>,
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
}

impl Report {
    fn verdict(&mut self, helper: &str, property: &str, file: &str, outcome: Result<(), String>) {
        let p = self.by_property.entry(property.to_owned()).or_default();
        let h = self.by_helper.entry(helper.to_owned()).or_default();
        match outcome {
            Ok(()) => {
                p.passed += 1;
                h.passed += 1;
            }
            Err(why) => {
                p.failed += 1;
                h.failed += 1;
                self.failures.entry(property.to_owned()).or_default().push(format!("{file}: {helper}: {why}"));
            }
        }
    }

    fn bucket(&mut self, name: &'static str) {
        *self.buckets.entry(name).or_default() += 1;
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
        let mut all = vec![root];
        dom.descendants(root, &mut all);
        for i in all {
            if !dom.is_element(i) || dom.nodes[i].ns != HTML_NAMESPACE {
                continue;
            }
            let local = dom.nodes[i].local.clone();
            if local == "style" {
                let css: String = dom.nodes[i].children.iter().map(|c| dom.nodes[*c].text.clone()).collect();
                let media = dom.attr_value(i, "", "media").unwrap_or("").to_owned();
                dom.engine.add_sheet(&css, Origin::Author, &media, None);
            } else if local == "link"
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

    fn replay(&mut self, write: &Write) -> bool {
        let target = match write.path.first().map(String::as_str) {
            Some(first) if first.starts_with('#') => self.by_id(first.trim_start_matches('#')),
            Some("document") => match write.path.get(1).map(String::as_str) {
                Some("documentElement") => self.dom.document_element(),
                Some(call) if call.starts_with("getElementById(") => self.by_id(call.trim_start_matches("getElementById(").trim_end_matches(')')),
                Some(call) if call.starts_with("querySelector(#") => self.by_id(call.trim_start_matches("querySelector(#").trim_end_matches(')')),
                _ => None,
            },
            _ => None,
        };
        let Some(node) = target else { return false };
        let rest: Vec<&str> = write.path.iter().skip(if write.path.first().is_some_and(|f| f.starts_with('#')) { 1 } else { 2 }).map(String::as_str).collect();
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
            for _ in &computed_calls {
                report.bucket("file could not be loaded");
            }
            continue;
        };
        let mut tainted = false;
        let mut next_write = 0;
        for (i, call) in f.calls.iter().enumerate() {
            while let Some(w) = f.writes.get(next_write).filter(|w| w.at <= i) {
                if !page.replay(w) {
                    tainted = true;
                }
                next_write += 1;
            }
            if !is_computed(&call.helper) {
                continue;
            }
            judge(&mut page, call, &f.file, tainted, &mut report);
        }
        if !f.errors.is_empty() {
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

fn judge(page: &mut Page, call: &Call, file: &str, tainted: bool, report: &mut Report) {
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
    let outcome = match call.helper.as_str() {
        "test_computed_value" | "fuzzy_test_computed_color_property" | "fuzzy_test_computed_color" => {
            let (spec_at, exp_at) = if call.helper == "fuzzy_test_computed_color" { (0, 1) } else { (1, 2) };
            let Some(specified) = text(spec_at) else { return report.bucket("value is not a string") };
            if matches!(call.args.get(exp_at), Some(Value::Object(_))) {
                return report.bucket("expected value read from the page at run time (not judged)");
            }
            let expected = expected_or(call.args.get(exp_at), &specified);
            computed_value(page, target, &property, &specified, expected, call.epsilon)
        }
        "assert_inherited" | "assert_not_inherited" => {
            let Some(container) = page.by_id("container") else { return report.bucket("no #container element") };
            let other = text(2).unwrap_or_default();
            let init = strings(call.args.get(1));
            if let Some(init) = init.filter(|v| !v.is_empty()) {
                let outcome = initial(page, target, &property, &init);
                report.verdict("assert_initial", &property, file, outcome);
            }
            inherits(page, container, target, &property, &other, call.helper == "assert_inherited")
        }
        "test_pseudo_computed_value" => return report.bucket("pseudo-element styles (not built yet)"),
        _ => return report.bucket("other helper"),
    };
    report.verdict(&call.helper, &property, file, outcome);
}

fn print_report(report: &Report, total: usize) {
    let (passed, failed) = report.by_helper.values().fold((0, 0), |(p, f), t| (p + t.passed, f + t.failed));
    println!("WPT computed-value calls recorded: {total}");
    println!("judged: {} ({passed} passed, {failed} failed)", passed + failed);
    for (bucket, n) in &report.buckets {
        println!("  {bucket}: {n}");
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
    if let Ok(path) = std::env::var("WPT_COMPUTED_SUMMARY") {
        let summary = serde_json::json!({
            "recorded": total,
            "judged": passed + failed,
            "passed": passed,
            "not_judged": report.buckets,
            "by_helper": report.by_helper.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
            "by_property": report.by_property.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
        });
        std::fs::write(path, serde_json::to_string_pretty(&summary).unwrap() + "\n").unwrap();
    }
}
