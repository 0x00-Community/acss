#![cfg(test)]

mod common;

use std::path::PathBuf;

use acss::properties::registry::Registration;
use common::{Js, Value};

const FILES: &[&str] =
    &["css/css-properties-values-api/register-property-syntax-parsing.html", "css/css-properties-values-api/register-property-sign-mixed-lengths.html"];

fn calls(source: &str, function: &str) -> Vec<Option<Vec<Value>>> {
    let bytes = source.as_bytes();
    let needle = format!("{function}(");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find(&needle) {
        let start = from + at;
        from = start + needle.len();
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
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
        found.push(args);
    }
    found
}

#[test]
#[ignore = "needs WPT: run scripts/wpt/judge.sh (docs/verification.md)"]
fn wpt_register_property_syntax() {
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let (mut right, mut total, mut skipped) = (0, 0, 0);
    let mut wrong = Vec::new();
    for file in FILES {
        let source = std::fs::read_to_string(wpt.join(file)).expect("test file");
        let before = total;
        for (function, valid) in [("assert_valid", true), ("assert_invalid", false)] {
            for args in calls(&source, function) {
                let Some([Value::Str(syntax), Value::Str(initial)]) = args.as_deref() else {
                    skipped += 1;
                    continue;
                };
                total += 1;
                let got = Registration::new(syntax, false, Some(initial)).is_ok();
                if got == valid {
                    right += 1;
                } else {
                    wrong.push(format!("{function}({syntax:?}, {initial:?}): registration {}", if got { "accepted" } else { "refused" }));
                }
            }
        }
        assert!(total > before, "no literal registration calls found in {file} under {}", wpt.display());
    }
    for w in &wrong {
        println!("FAIL {w}");
    }
    println!("register-property syntax: {right} of {total} calls right; {skipped} not literal (not run)");
    common::expectations::check("wpt_registered", right, wrong);
}
