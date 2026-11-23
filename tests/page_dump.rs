#![cfg(test)]

mod common;

use std::path::PathBuf;

use acss::Shared;
use common::html::{id, load_wpt_page};

#[test]
#[ignore = "triage tool: PAGES=<files under WPT_DIR> PROPS=<properties> cargo test --test page_dump -- --ignored --nocapture"]
fn page_dump() {
    let wpt = PathBuf::from(std::env::var("WPT_DIR").expect("WPT_DIR"));
    let ua_text = std::env::var("UA_SHEET").ok().and_then(|p| std::fs::read_to_string(p).ok());
    let ua = ua_text.as_deref().map(|text| Shared::new(&[text]));
    let props: Vec<String> = std::env::var("PROPS").unwrap_or_else(|_| "color,background-color".into()).split(',').map(str::to_owned).collect();
    for page in std::env::var("PAGES").expect("PAGES").split_whitespace() {
        println!("== {page}");
        let Some((mut dom, root)) = load_wpt_page(&wpt, &wpt.join(page.trim_start_matches('/')), ua.as_deref()) else {
            println!("   could not load");
            continue;
        };
        let mut all = vec![root];
        dom.descendants(root, &mut all);
        dom.restyle();
        let engine = &mut dom.engine;
        for i in all.into_iter().filter(|i| dom.tree.is_element(*i)) {
            let local = &dom.tree.nodes[i].local;
            if matches!(local.as_str(), "head" | "meta" | "title" | "script" | "style" | "link") {
                continue;
            }
            let label =
                format!("<{local} id={:?} class={:?}>", dom.tree.attr_value(i, "", "id").unwrap_or(""), dom.tree.attr_value(i, "", "class").unwrap_or(""));
            let values: Vec<String> = props.iter().map(|p| format!("{p}={}", engine.computed_value(&dom.tree, id(i), p).unwrap_or_default())).collect();
            println!("   {label} {}", values.join(" "));
        }
    }
}
