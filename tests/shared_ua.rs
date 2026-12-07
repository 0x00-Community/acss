#![cfg(test)]

mod common;

use std::path::{Path, PathBuf};

use acss::{Device, Engine, Origin, Pseudo, Shared, State, ValueSource};
use common::html::{Dom, id, load_wpt_page_into};

const PROPERTIES: &[&str] = &["display", "color", "margin-top", "font-size", "text-align", "list-style-type", "content", "cursor", "outline-style"];

fn devices() -> Vec<(&'static str, Device)> {
    vec![
        ("default", Device::default()),
        ("print", Device { print: true, ..Device::default() }),
        ("dark narrow", Device { dark: true, width: 320.0, height: 640.0, dppx: 2.0, ..Device::default() }),
    ]
}

fn unshared(texts: &[&str]) -> Engine {
    let mut engine = Engine::new();
    for text in texts {
        engine.add_sheet(text, Origin::UserAgent, "", None);
    }
    engine
}

fn elements(dom: &Dom, root: usize) -> Vec<usize> {
    let mut all = vec![root];
    dom.descendants(root, &mut all);
    all.into_iter().filter(|i| dom.is_element(*i)).collect()
}

fn source(dom: &mut Dom, node: usize, pseudo: Option<Pseudo>, name: &str) -> Option<ValueSource> {
    let Dom { tree, engine } = dom;
    engine.value_source(&*tree, id(node), pseudo, name)
}

fn compare(page: &str, what: &str, shared: &mut Dom, oracle: &mut Dom, root: usize) -> usize {
    shared.restyle();
    oracle.restyle();
    let mut differences = 0;
    for node in elements(shared, root) {
        let label = format!("{page} [{what}] <{}> #{node}", shared.tree.nodes[node].local);
        let (a, b) = (shared.engine.style(id(node)), oracle.engine.style(id(node)));
        if a.as_deref() != b.as_deref() {
            differences += 1;
            eprintln!("{label}: computed styles differ");
        }
        for pseudo in [Pseudo::Before, Pseudo::After, Pseudo::Marker] {
            if shared.engine.pseudo_style(id(node), pseudo).as_deref() != oracle.engine.pseudo_style(id(node), pseudo).as_deref() {
                differences += 1;
                eprintln!("{label}: ::{pseudo:?} styles differ");
            }
        }
        for name in PROPERTIES {
            let (a, b) = (source(shared, node, None, name), source(oracle, node, None, name));
            if a != b {
                differences += 1;
                eprintln!("{label}: source of {name} differs: {a:?} vs {b:?}");
            }
        }
    }
    differences
}

const ATTRIBUTES: &[(&str, &str)] = &[
    ("class", "x"),
    ("hidden", ""),
    ("open", ""),
    ("disabled", ""),
    ("type", "checkbox"),
    ("type", "hidden"),
    ("lang", "zh"),
    ("dir", "rtl"),
    ("popover", ""),
    ("align", "center"),
];

const STATES: &[State] = &[State::HOVER, State::FOCUS, State::CHECKED, State::DISABLED, State::OPEN, State::POPOVER_OPEN, State::LINK, State::ACTIVE];

fn mutate(shared: &mut Dom, oracle: &mut Dom, root: usize, page: &str) -> usize {
    let nodes = elements(shared, root);
    let mut differences = 0;
    let mut seed = 0x9e37_79b9_u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    for round in 0..12 {
        for _ in 0..6 {
            let node = nodes[next(nodes.len())];
            if next(2) == 0 {
                let (name, value) = ATTRIBUTES[next(ATTRIBUTES.len())];
                let value = if name == "class" { format!("{} {value}", shared.attr_value(node, "", "class").unwrap_or("")) } else { value.to_owned() };
                shared.set_attr(node, "", name, &value);
                oracle.set_attr(node, "", name, &value);
            } else {
                let mut state = shared.tree.nodes[node].state;
                let flip = STATES[next(STATES.len())];
                state.set(flip, !state.contains(flip));
                shared.set_state(node, state);
                oracle.set_state(node, state);
            }
        }
        differences += compare(page, &format!("mutation round {round}"), shared, oracle, root);
    }
    differences
}

fn check_page(wpt: &Path, file: &Path, texts: &[&str], ua: &Shared) -> usize {
    let page = file.to_string_lossy().to_string();
    let mut differences = 0;
    for (what, device) in devices() {
        let (Some((mut shared, root)), Some((mut oracle, _))) =
            (load_wpt_page_into(wpt, file, Engine::with_shared(ua)), load_wpt_page_into(wpt, file, unshared(texts)))
        else {
            eprintln!("{page}: could not load");
            return 1;
        };
        shared.engine.set_device(device);
        oracle.engine.set_device(device);
        differences += compare(&page, what, &mut shared, &mut oracle, root);
        if what == "default" {
            differences += mutate(&mut shared, &mut oracle, root, &page);
        }
        let flipped = Device { print: !device.print, ..device };
        shared.engine.set_device(flipped);
        oracle.engine.set_device(flipped);
        differences += compare(&page, &format!("{what}, then print flipped"), &mut shared, &mut oracle, root);
        if what == "default" {
            let first = shared.engine.shared_sheets().first().copied().flatten();
            if let Some(first) = first {
                shared.engine.remove_sheet(first);
                oracle.engine.remove_sheet(first);
                differences += compare(&page, "first UA sheet removed", &mut shared, &mut oracle, root);
            }
        }
    }
    differences
}

#[test]
#[ignore = "UA_SHEETS=<css files> PAGES=<html files> [WPT_DIR=<dir>] cargo test --test shared_ua -- --ignored --nocapture"]
fn shared_ua_sheets_match_unshared() {
    let texts: Vec<String> = std::env::var("UA_SHEETS").expect("UA_SHEETS").split_whitespace().map(|p| std::fs::read_to_string(p).expect("UA sheet")).collect();
    assert!(!texts.is_empty(), "UA_SHEETS must list at least one stylesheet");
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let ua = Shared::new(&texts);
    assert!(ua.is_prepared(), "the UA sheets were not prepared for sharing");
    let pages: Vec<PathBuf> = std::env::var("PAGES").expect("PAGES").split_whitespace().map(PathBuf::from).collect();
    assert!(!pages.is_empty(), "PAGES must list at least one HTML file");
    let mut differences = 0;
    for file in &pages {
        let wpt = std::env::var("WPT_DIR").map(PathBuf::from).unwrap_or_else(|_| file.parent().map(Path::to_path_buf).unwrap_or_default());
        differences += check_page(&wpt, file, &texts, &ua);
    }
    eprintln!("{} pages x {} devices compared, {differences} differences", pages.len(), devices().len());
    assert_eq!(differences, 0);
}
