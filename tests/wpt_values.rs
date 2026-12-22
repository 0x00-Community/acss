#![cfg(test)]

mod common;

use std::collections::BTreeMap;

use acss::properties::{DeclarationBlock, PropertyId};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct FileCalls {
    file: String,
    calls: Vec<Call>,
    errors: Vec<String>,
}

#[derive(Deserialize)]
struct Call {
    helper: String,
    args: Vec<Value>,
    custom: Option<bool>,
    epsilon: Option<f64>,
}

const FEATURES: &[(&str, &str)] = &[
    ("anchor-size(", "anchor-size() (anchor positioning)"),
    ("anchor(", "anchor() (anchor positioning)"),
    ("from ", "relative color syntax"),
    ("alpha(", "relative color syntax"),
    ("contrast-color(", "contrast-color()"),
    ("color-layers(", "color-layers()"),
    ("sibling-", "sibling-index() / sibling-count()"),
    ("grid-lanes", "display: grid-lanes (tentative)"),
];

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
    calls: Vec<String>,
}

impl Report {
    fn verdict(&mut self, helper: &str, property: &str, value: &str, file: &str, outcome: Result<(), String>) {
        self.calls.push(format!("{file}\t{helper}\t{property}\t{value:?}\t{}", if outcome.is_ok() { "pass" } else { "fail" }));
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
}

fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        Some(Value::String(s)) => Some(vec![s.clone()]),
        Some(Value::Array(items)) => Some(items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect()),
        _ => None,
    }
}

fn numbers(text: &str) -> Vec<f64> {
    text.split([' ', '(', ',']).filter_map(leading_float).collect()
}

fn leading_float(piece: &str) -> Option<f64> {
    let trimmed = piece.trim_start();
    let mut end = 0;
    let bytes = trimmed.as_bytes();
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_exp = false;
    while let Some(&b) = bytes.get(end) {
        let ok = match b {
            b'0'..=b'9' => {
                seen_digit = true;
                true
            }
            b'+' | b'-' => end == 0 || matches!(bytes.get(end - 1), Some(b'e' | b'E')),
            b'.' if !seen_dot && !seen_exp => {
                seen_dot = true;
                true
            }
            b'e' | b'E' if seen_digit && !seen_exp => {
                seen_exp = true;
                matches!(bytes.get(end + 1), Some(b'0'..=b'9' | b'+' | b'-'))
            }
            _ => false,
        };
        if !ok {
            break;
        }
        end += 1;
    }
    if !seen_digit {
        return match trimmed {
            t if t.starts_with("Infinity") => Some(f64::INFINITY),
            t if t.starts_with("-Infinity") => Some(f64::NEG_INFINITY),
            _ => None,
        };
    }
    trimmed[..end].parse().ok()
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

fn set(block: &mut DeclarationBlock, property: &str, value: &str) {
    block.set_property(property, "", "");
    block.set_property(property, value, "");
}

fn valid_value(property: &str, value: &str, expected: Vec<String>, epsilon: Option<f64>) -> Result<(), String> {
    let mut block = DeclarationBlock::default();
    set(&mut block, property, value);
    let read = block.property_value(property);
    if read.is_empty() {
        return Err(format!("{value:?} rejected"));
    }
    if !matches(&read, &expected, epsilon) {
        return Err(format!("{value:?} serialized as {read:?}, expected {expected:?}"));
    }
    set(&mut block, property, &read);
    let again = block.property_value(property);
    if again != read {
        return Err(format!("{value:?}: {read:?} did not round-trip (got {again:?})"));
    }
    Ok(())
}

fn invalid_value(property: &str, value: &str) -> Result<(), String> {
    let mut block = DeclarationBlock::default();
    set(&mut block, property, value);
    let read = block.property_value(property);
    if read.is_empty() { Ok(()) } else { Err(format!("{value:?} accepted as {read:?}")) }
}

fn shorthand_value(property: &str, value: &str, longhands: &serde_json::Map<String, Value>, report: &mut Report, file: &str) {
    let mut names: Vec<&String> = longhands.keys().collect();
    names.sort();
    for longhand in &names {
        let expected = longhands.get(*longhand).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut block = DeclarationBlock::default();
        set(&mut block, property, value);
        let read = block.property_value(longhand);
        let outcome = if read != expected {
            Err(format!("{value:?} set {longhand} to {read:?}, expected {expected:?}"))
        } else {
            set(&mut block, longhand, &read);
            let again = block.property_value(longhand);
            if again == read { Ok(()) } else { Err(format!("{longhand} {read:?} did not round-trip (got {again:?})")) }
        };
        report.verdict("test_shorthand_value", property, &format!("{value} -> {longhand}"), file, outcome);
    }
    let mut block = DeclarationBlock::default();
    block.set_property(property, value, "");
    let accepted = !block.is_empty();
    for longhand in &names {
        block.set_property(longhand, "", "");
    }
    let outcome = if !accepted {
        Err(format!("{value:?} rejected"))
    } else if block.is_empty() {
        Ok(())
    } else {
        Err(format!("{value:?} set longhands other than {names:?}"))
    };
    report.verdict("test_shorthand_value", property, value, file, outcome);
}

fn known(property: &str) -> bool {
    PropertyId::parse(property).is_some()
}

#[test]
#[ignore = "needs WPT: run scripts/wpt/judge.sh (docs/verification.md)"]
fn wpt_values() {
    let path = std::env::var("WPT_VALUES").expect("WPT_VALUES");
    let files: Vec<FileCalls> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut report = Report::default();
    let mut total = 0;
    for f in &files {
        if !f.errors.is_empty() {
            *report.buckets.entry("files with a script error (calls before it still count)").or_default() += 1;
        }
        for call in &f.calls {
            total += 1;
            let arg = |i: usize| call.args.get(i);
            let text = |i: usize| arg(i).and_then(Value::as_str).map(str::to_owned);
            let (property, value_at) = match call.helper.as_str() {
                "fuzzy_test_valid_color" | "fuzzy_test_computed_color" => ("color".to_owned(), 0),
                "test_pseudo_computed_value" => (text(1).unwrap_or_default(), 2),
                "testTransformValuesCloseTo" => ("transform".to_owned(), 0),
                _ => (text(0).unwrap_or_default(), 1),
            };
            let computed = matches!(
                call.helper.as_str(),
                "test_computed_value"
                    | "fuzzy_test_computed_color"
                    | "fuzzy_test_computed_color_property"
                    | "assert_inherited"
                    | "assert_not_inherited"
                    | "test_pseudo_computed_value"
                    | "testComputedValueGreaterOrLowerThan"
                    | "testTransformValuesCloseTo"
            );
            if computed {
                *report.buckets.entry("computed-value calls (judged after the cascade lands)").or_default() += 1;
                continue;
            }
            if !known(&property) {
                *report.buckets.entry("property not in our table").or_default() += 1;
                continue;
            }
            if call.custom == Some(true) {
                *report.buckets.entry("custom comparison function (not judged)").or_default() += 1;
                continue;
            }
            let Some(value) = text(value_at) else {
                *report.buckets.entry("value is not a string").or_default() += 1;
                continue;
            };
            match call.helper.as_str() {
                "test_valid_value" | "fuzzy_test_valid_color" | "fuzzy_test_valid_color_property" => {
                    let expected = strings(arg(value_at + 1)).unwrap_or_else(|| vec![value.clone()]);
                    let outcome = valid_value(&property, &value, expected, call.epsilon);
                    report.verdict(&call.helper, &property, &value, &f.file, outcome);
                }
                "test_invalid_value" => {
                    let outcome = invalid_value(&property, &value);
                    report.verdict(&call.helper, &property, &value, &f.file, outcome);
                }
                "test_shorthand_value" => match arg(2) {
                    Some(Value::Object(map)) => shorthand_value(&property, &value, map, &mut report, &f.file),
                    _ => *report.buckets.entry("value is not a string").or_default() += 1,
                },
                _ => *report.buckets.entry("other helper").or_default() += 1,
            }
        }
    }
    let (passed, failed) = report.by_helper.values().fold((0, 0), |(p, f), t| (p + t.passed, f + t.failed));
    assert!(passed + failed > 0, "no value calls judged from {path}");
    println!("WPT value calls recorded: {total}");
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
    if let Ok(path) = std::env::var("WPT_VALUES_SUMMARY") {
        let mut features: BTreeMap<&str, usize> = BTreeMap::new();
        for list in report.failures.values() {
            for line in list {
                let feature = FEATURES.iter().find(|(needle, _)| line.contains(needle)).map_or("other", |(_, name)| *name);
                *features.entry(feature).or_default() += 1;
            }
        }
        let summary = serde_json::json!({
            "recorded": total,
            "judged": passed + failed,
            "passed": passed,
            "not_judged": report.buckets,
            "by_helper": report.by_helper.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
            "by_property": report.by_property.iter().map(|(k, t)| (k.clone(), serde_json::json!([t.passed, t.passed + t.failed]))).collect::<serde_json::Map<_, _>>(),
            "failures_by_feature": features,
        });
        std::fs::write(path, serde_json::to_string_pretty(&summary).unwrap() + "\n").unwrap();
    }
    if let Ok(path) = std::env::var("WPT_VALUES_CALLS") {
        std::fs::write(path, report.calls.join("\n") + "\n").unwrap();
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
    common::expectations::check("wpt_values", passed, report.calls.into_iter().filter(|line| !line.ends_with("\tpass")));
}

#[test]
fn expectation_files_report_every_change() {
    use common::expectations::{differences, render};

    let list = |lines: &[&str]| -> Vec<String> { lines.iter().map(|l| (*l).to_owned()).collect() };
    let expected = render(3, &list(&["a\tfail", "b\tfail", "b\tfail"]));
    assert!(differences(&expected, 3, &list(&["a\tfail", "b\tfail", "b\tfail"])).is_empty());
    assert_eq!(
        differences(&expected, 2, &list(&["a\tfail", "b\tfail", "b\tfail", "c\tfail"])),
        ["passed: 2, expected 3", "not passing any more: 1", "  c\tfail"]
    );
    assert_eq!(differences(&expected, 4, &list(&["a\tfail", "b\tfail"])), ["passed: 4, expected 3", "listed as not passing, but gone: 1", "  b\tfail"]);
    assert_eq!(differences(&expected, 2, &list(&["a\tfail", "b\tfail", "b\tfail"])), ["passed: 2, expected 3"]);
    assert_eq!(differences("", 0, &[]), ["passed: 0, expected a `passed <number>` line"]);
}
