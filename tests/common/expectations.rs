use std::collections::BTreeMap;
use std::path::PathBuf;

const SHOWN: usize = 40;

pub fn check(judge: &str, passed: usize, not_passing: impl IntoIterator<Item = String>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/expectations").join(format!("{judge}.txt"));
    let mut lines: Vec<String> = not_passing.into_iter().map(|line| line.replace('\n', "\\n")).collect();
    lines.sort();
    if std::env::var("WPT_EXPECTATIONS").is_ok_and(|v| v == "update") {
        std::fs::write(&path, render(passed, &lines)).unwrap();
        println!("{judge}: wrote {}", path.display());
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let problems = differences(&expected, passed, &lines);
    assert!(problems.is_empty(), "{judge} differs from {}:\n{}", path.display(), problems.join("\n"));
}

pub fn render(passed: usize, lines: &[String]) -> String {
    let mut text = format!("passed {passed}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

pub fn differences(expected: &str, passed: usize, lines: &[String]) -> Vec<String> {
    let mut rows = expected.split('\n').filter(|line| !line.is_empty());
    let expected_passed = rows.next().and_then(|line| line.strip_prefix("passed ")).and_then(|n| n.parse::<usize>().ok());
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for line in rows {
        *counts.entry(line).or_default() -= 1;
    }
    for line in lines {
        *counts.entry(line).or_default() += 1;
    }
    let mut problems = Vec::new();
    if expected_passed != Some(passed) {
        problems.push(format!("passed: {passed}, expected {}", expected_passed.map_or("a `passed <number>` line".to_owned(), |n| n.to_string())));
    }
    let new: Vec<&str> = counts.iter().filter(|(_, n)| **n > 0).map(|(line, _)| *line).collect();
    let gone: Vec<&str> = counts.iter().filter(|(_, n)| **n < 0).map(|(line, _)| *line).collect();
    for (title, list) in [("not passing any more", new), ("listed as not passing, but gone", gone)] {
        if list.is_empty() {
            continue;
        }
        problems.push(format!("{title}: {}", list.len()));
        problems.extend(list.iter().take(SHOWN).map(|line| format!("  {line}")));
        if list.len() > SHOWN {
            problems.push(format!("  ... {} more", list.len() - SHOWN));
        }
    }
    problems
}
