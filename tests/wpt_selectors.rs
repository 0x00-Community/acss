#![cfg(test)]

mod common;

use common::html::{Dom, id, index, parse_html};
use common::{Value, array, field, string, strings};

use std::path::PathBuf;

use acss::{HTML_NAMESPACE, Host, State};

#[test]
#[ignore = "needs a WPT checkout: WPT_DIR=<wpt> cargo test --test wpt_selectors -- --ignored --nocapture"]
fn wpt_parentnode_query_selector_all() {
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let dir = wpt.join("dom/nodes");
    let content = std::fs::read_to_string(dir.join("ParentNode-querySelector-All-content.html")).unwrap();
    let selectors = std::fs::read_to_string(dir.join("selectors.js")).unwrap();

    let mut dom = Dom::load(parse_html(&content));
    let html = dom.document_element().map(index).unwrap();
    dom.html_states(html);
    let target = dom.by_id(html, "target").unwrap();
    let s = dom.nodes[target].state.union(State::TARGET);
    dom.set_state(target, s);

    let element = dom.by_id(html, "root").unwrap();
    for name in ["null", "undefined"] {
        let n = dom.create(HTML_NAMESPACE, name);
        dom.append(element, n);
    }
    for prefix in ["any-namespace", "no-namespace"] {
        let holder = dom.create(HTML_NAMESPACE, "div");
        dom.set_attr(holder, "", "id", prefix);
        for (k, ns) in [HTML_NAMESPACE, HTML_NAMESPACE, "", "http://www.example.org/ns"].iter().enumerate() {
            let d = dom.create(ns, "div");
            dom.set_attr(d, "", "id", &format!("{prefix}-div{}", k + 1));
            dom.append(holder, d);
        }
        dom.append(element, holder);
    }
    let span = dom.by_id(html, "attr-presence-i1").unwrap();
    dom.set_attr(span, "http://www.example.org/ns", "title", "");

    let out_of_scope = dom.clone_tree(element);
    let mut all = vec![out_of_scope];
    dom.descendants(out_of_scope, &mut all);
    for i in all {
        if dom.is_element(i) {
            dom.set_attr(i, "", "data-clone", "");
        }
    }
    let detached = dom.clone_tree(element);
    let fragment = dom.fragment();
    let fragment_root = dom.clone_tree(element);
    dom.append(fragment, fragment_root);

    let invalid = array(&selectors, "invalidSelectors");
    let valid = array(&selectors, "validSelectors");
    assert!(!invalid.is_empty(), "selectors.js did not supply invalid selectors");
    let (mut invalid_ok, mut valid_ok, mut valid_run) = (0, 0, 0);
    let mut failed = Vec::new();

    for s in &invalid {
        let q = string(s, "selector");
        if dom.engine.selector_text(&q).is_err() {
            invalid_ok += 1;
        } else {
            failed.push(format!("invalid accepted: {q:?}"));
        }
    }

    let body = dom.by_id(html, "body").unwrap();
    for (context, kind) in [("Document", "document"), ("Detached Element", "detached"), ("Fragment", "fragment"), ("In-document Element", "element")] {
        if kind == "element" {
            dom.append(body, out_of_scope);
        }
        let (roots, scope) = match kind {
            "document" => (vec![id(html)], None),
            "detached" => (dom.element_children(detached), Some(id(detached))),
            "fragment" => (vec![id(fragment_root)], None),
            _ => (dom.element_children(element), Some(id(element))),
        };
        let mut context_run = 0;
        for s in &valid {
            let exclude = strings(s, "exclude");
            let test_type = match field(s, "testType") {
                Some(Value::Num(n)) => *n,
                _ => 0,
            };
            if exclude.iter().any(|e| e == kind || e == "html") || test_type & 0x01 == 0 {
                continue;
            }
            let q = string(s, "selector");
            let expect = strings(s, "expect");
            context_run += 1;
            let result = dom.engine.query_all(&dom.tree, &roots, scope, &q);
            let got = match result {
                Ok(found) => found,
                Err(_) => {
                    failed.push(format!("{context}: {q:?} rejected as invalid"));
                    continue;
                }
            };
            let ids: Vec<String> = got.iter().map(|n| dom.attr_value(index(*n), "", "id").unwrap_or("<no id>").to_owned()).collect();
            let clean = got.iter().all(|n| dom.attr_value(index(*n), "", "data-clone").is_none());
            if ids == expect && clean {
                valid_ok += 1;
            } else {
                failed.push(format!("{context}: {q:?}\n    expected {expect:?}\n    got      {ids:?}{}", if clean { "" } else { " (clones)" }));
            }
        }
        assert!(context_run > 0, "selectors.js did not supply valid query cases for {context}");
        valid_run += context_run;
    }
    println!("invalid selectors rejected: {invalid_ok} of {}; valid selector cases (4 contexts) right: {valid_ok} of {valid_run}", invalid.len());
    for f in &failed {
        println!("FAIL {f}");
    }
    assert!(failed.is_empty(), "{} failures", failed.len());
}
