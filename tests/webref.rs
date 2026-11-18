use std::collections::BTreeMap;

use acss::properties::{LonghandId, ShorthandId};
use serde::Deserialize;

#[derive(Deserialize)]
struct Webref {
    properties: Vec<Property>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Property {
    name: String,
    inherited: Option<String>,
    longhands: Option<Vec<String>>,
    logical_property_group: Option<String>,
    legacy_alias_of: Option<String>,
}

#[derive(Deserialize)]
struct Exceptions {
    exception: Vec<Exception>,
}

#[derive(Deserialize)]
struct Exception {
    property: String,
    field: String,
    reason: String,
}

fn group_name(g: impl std::fmt::Debug) -> String {
    let camel = format!("{g:?}");
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

#[test]
fn table_agrees_with_webref() {
    let root = env!("CARGO_MANIFEST_DIR");
    let webref: Webref = serde_json::from_str(&std::fs::read_to_string(format!("{root}/tests/data/webref/css.json")).unwrap()).unwrap();
    let exceptions: Exceptions = toml::from_str(&std::fs::read_to_string(format!("{root}/properties/webref-exceptions.toml")).unwrap()).unwrap();
    let by_name: BTreeMap<&str, &Property> = webref.properties.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut differences: Vec<(String, String, String)> = Vec::new();

    for id in LonghandId::ALL {
        let name = id.name();
        let Some(w) = by_name.get(name) else {
            differences.push((name.into(), "exists".into(), "not in webref".into()));
            continue;
        };
        let theirs = w.inherited.as_deref() == Some("yes");
        if theirs != id.inherited() {
            differences.push((name.into(), "inherited".into(), format!("ours {}, webref {:?}", id.inherited(), w.inherited)));
        }
        let ours = id.logical().map(|(g, _)| group_name(g)).or_else(|| id.physical().map(|(g, _)| group_name(g)));
        if ours != w.logical_property_group {
            differences.push((name.into(), "logical-group".into(), format!("ours {ours:?}, webref {:?}", w.logical_property_group)));
        }
    }
    let expand = |names: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        let mut stack: Vec<String> = names.iter().rev().cloned().collect();
        while let Some(n) = stack.pop() {
            match by_name.get(n.as_str()).and_then(|w| w.longhands.clone()) {
                Some(sub) => stack.extend(sub.into_iter().rev()),
                None => out.push(n),
            }
        }
        out.sort();
        out
    };
    for id in ShorthandId::ALL {
        let name = id.name();
        let mut ours: Vec<String> = id.longhands().iter().map(|l| l.name().to_owned()).collect();
        ours.sort();
        match by_name.get(name).and_then(|w| w.longhands.clone()).map(|l| expand(&l)) {
            Some(theirs) if theirs == ours => {}
            other => differences.push((name.into(), "longhands".into(), format!("ours {ours:?}, webref (sub-shorthands expanded) {other:?}"))),
        }
    }

    let mut unexplained = Vec::new();
    for (p, f, why) in &differences {
        if !exceptions.exception.iter().any(|e| &e.property == p && &e.field == f) {
            unexplained.push(format!("{p} {f}: {why}"));
        }
    }
    let stale: Vec<String> = exceptions
        .exception
        .iter()
        .filter(|e| !differences.iter().any(|(p, f, _)| *p == e.property && *f == e.field))
        .map(|e| format!("{} {} ({})", e.property, e.field, e.reason))
        .collect();

    let real: Vec<&Property> = webref.properties.iter().filter(|p| p.legacy_alias_of.is_none()).collect();
    let ours_total = real.iter().filter(|p| LonghandId::from_name(&p.name).is_some() || ShorthandId::from_name(&p.name).is_some()).count();
    println!(
        "webref: {} properties (not counting {} aliases); in our table {ours_total}, missing {}",
        real.len(),
        webref.properties.len() - real.len(),
        real.len() - ours_total
    );
    println!("listed exceptions: {}", exceptions.exception.len());
    assert!(unexplained.is_empty(), "differences from webref not in properties/webref-exceptions.toml:\n{}", unexplained.join("\n"));
    assert!(stale.is_empty(), "exceptions that no longer differ:\n{}", stale.join("\n"));
}
