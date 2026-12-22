#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use acss::Engine;
use common::{Js, Value, field};

const CALLS: &[&str] = &["test_valid_selector", "test_valid_forgiving_selector", "test_invalid_selector"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "html" || e == "htm" || e == "xht" || e == "xhtml") {
            out.push(path);
        }
    }
}

struct Call {
    function: &'static str,
    args: Option<Vec<Value>>,
}

fn calls(source: &str) -> Vec<Call> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    for function in CALLS {
        let needle = format!("{function}(");
        let mut from = 0;
        while let Some(at) = source[from..].find(&needle) {
            let start = from + at;
            from = start + needle.len();
            let before = source[..start].trim_end();
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') || before.ends_with("function") {
                continue;
            }
            let mut js = Js { s: bytes, i: from };
            let mut args = Some(Vec::new());
            loop {
                js.skip();
                if bytes.get(js.i) == Some(&b')') {
                    break;
                }
                match js.literal() {
                    Some(v) => {
                        if let Some(a) = args.as_mut() {
                            a.push(v);
                        }
                    }
                    None => {
                        args = None;
                        break;
                    }
                }
                js.skip();
                match bytes.get(js.i) {
                    Some(b',') => js.i += 1,
                    Some(b')') => break,
                    _ => {
                        args = None;
                        break;
                    }
                }
            }
            found.push(Call { function, args });
        }
    }
    found
}

fn allowed(v: &Value) -> Vec<String> {
    match v {
        Value::Str(s) => vec![s.clone()],
        Value::Arr(items) => items.iter().filter_map(|i| if let Value::Str(s) = i { Some(s.clone()) } else { None }).collect(),
        _ => vec![],
    }
}

#[test]
#[ignore = "needs WPT: run scripts/wpt/judge.sh (docs/verification.md)"]
fn wpt_selector_parsing() {
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let mut all = Vec::new();
    files(&wpt.join("css"), &mut all);
    let mut engine = Engine::new();
    let mut by_dir: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut unextracted = 0;
    let mut failures = Vec::new();
    for path in all {
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        if !CALLS.iter().any(|c| source.contains(c)) {
            continue;
        }
        let rel = path.strip_prefix(&wpt).unwrap().to_string_lossy().into_owned();
        let dir = rel.rsplit_once('/').map(|(d, _)| d.to_owned()).unwrap_or_default();
        for call in calls(&source) {
            let Some(args) = call.args else {
                unextracted += 1;
                continue;
            };
            let Some(Value::Str(selector)) = args.first() else {
                unextracted += 1;
                continue;
            };
            let entry = by_dir.entry(dir.clone()).or_default();
            entry.1 += 1;
            let verdict: Result<(), String> = match call.function {
                "test_invalid_selector" => match engine.selector_text(selector) {
                    Err(_) => Ok(()),
                    Ok(s) => Err(format!("accepted, serialized as {s:?}")),
                },
                _ => {
                    let expected = match args.get(1) {
                        Some(v @ (Value::Str(_) | Value::Arr(_))) if !allowed(v).is_empty() => allowed(v),
                        _ => vec![selector.clone()],
                    };
                    let _ = args.get(2).and_then(|o| field(o, "onlyWhenForgiving"));
                    match engine.selector_text(selector) {
                        Err(_) => Err("rejected".into()),
                        Ok(s) if !expected.contains(&s) => Err(format!("serialized as {s:?}, expected {expected:?}")),
                        Ok(s) => match engine.selector_text(&s) {
                            Ok(again) if again == s => Ok(()),
                            other => Err(format!("round trip of {s:?} gave {other:?}")),
                        },
                    }
                }
            };
            match verdict {
                Ok(()) => entry.0 += 1,
                Err(why) => failures.push(format!("{rel}: {}({selector:?}): {why}", call.function)),
            }
        }
    }
    let (passed, total) = by_dir.values().fold((0, 0), |(p, t), (a, b)| (p + a, t + b));
    assert!(total > 0, "no literal selector parsing calls found under {}", wpt.display());
    println!("selector parsing: {passed} of {total} calls right; {unextracted} calls not literal (not run); CSS.supports(selector()) not checked");
    for (dir, (p, t)) in &by_dir {
        println!("  {dir}: {p}/{t}");
    }
    for f in &failures {
        println!("FAIL {f}");
    }
    common::expectations::check("wpt_selector_parsing", passed, failures);
}
