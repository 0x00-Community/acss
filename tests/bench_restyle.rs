#![cfg(test)]
// Same-machine restyle comparison with stylo (docs/incremental.md 「数字」): the same operations as the blitz-dom
// side in scripts/bench/blitz-restyle-bench.patch, printed as RESULT lines that scripts/bench/agg.py reads.
mod common;

use std::time::Instant;

use acss::{Engine, Host, Origin, Pseudo, Shared, SheetId, SheetSetup, State};
use common::html::{Dom, id, parse_html};

struct Stat {
    change: Vec<f64>,
    change_only: Vec<f64>,
    style: Vec<f64>,
    work: Vec<u64>,
    full: Vec<u64>,
}

impl Stat {
    fn new() -> Stat {
        Stat { change: vec![], change_only: vec![], style: vec![], work: vec![], full: vec![] }
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    v[i]
}

fn report(page: &str, op: &str, mut s: Stat) {
    let n = s.change.len();
    s.work.sort();
    let work = s.work.get(s.work.len() / 2).copied().unwrap_or(0);
    s.full.sort();
    let full = s.full.get(s.full.len() / 2).copied().unwrap_or(0);
    println!(
        "RESULT acss {page} {op} n={n} change+style med={:.4} p10={:.4} p90={:.4} style med={:.4} p10={:.4} p90={:.4} restyled={work} fullpasses={full}",
        pct(&mut s.change, 0.5),
        pct(&mut s.change, 0.1),
        pct(&mut s.change, 0.9),
        pct(&mut s.style, 0.5),
        pct(&mut s.style, 0.1),
        pct(&mut s.style, 0.9),
    );
}

fn report_samples(page: &str, op: &str, mut samples: Vec<f64>) {
    println!(
        "RESULT acss {page} {op} n={} med={:.4} p10={:.4} p90={:.4}",
        samples.len(),
        pct(&mut samples, 0.5),
        pct(&mut samples, 0.1),
        pct(&mut samples, 0.9)
    );
}

fn restyled(engine: &Engine, before: acss::RestyleStats) -> u64 {
    engine.restyle_stats().elements - before.elements
}

fn timed(dom: &mut Dom, stat: &mut Stat, change: impl FnOnce(&mut Dom)) {
    let before = dom.engine.restyle_stats();
    let t0 = Instant::now();
    change(dom);
    let t1 = Instant::now();
    dom.restyle();
    let t2 = Instant::now();
    stat.work.push(restyled(&dom.engine, before));
    stat.full.push(dom.engine.restyle_stats().full - before.full);
    stat.change.push((t2 - t0).as_secs_f64() * 1000.0);
    stat.change_only.push((t1 - t0).as_secs_f64() * 1000.0);
    stat.style.push((t2 - t1).as_secs_f64() * 1000.0);
}

fn settle(dom: &mut Dom) {
    dom.restyle();
}

fn elements(dom: &Dom, root: usize) -> Vec<usize> {
    let mut all = vec![root];
    dom.descendants(root, &mut all);
    all.into_iter().filter(|i| dom.is_element(*i)).collect()
}

fn insert_before(dom: &mut Dom, child: usize, before: usize) {
    let parent = dom.nodes[before].parent.unwrap();
    let at = dom.nodes[parent].children.iter().position(|c| *c == before).unwrap();
    dom.nodes[parent].children.insert(at, child);
    dom.nodes[child].parent = Some(parent);
    dom.engine.insert(id(child), id(parent), Some(id(before))).unwrap();
}

fn detach(dom: &mut Dom, child: usize) {
    let parent = dom.nodes[child].parent.take().unwrap();
    dom.nodes[parent].children.retain(|c| *c != child);
    dom.engine.remove(id(child)).unwrap();
}

type Sheets = Vec<(usize, SheetId, String)>;

fn page_dom(text: &str, ua: &Shared, shortcuts: bool) -> (Dom, Vec<usize>) {
    let mut engine = Engine::with_shared(ua);
    engine.set_shortcuts(shortcuts);
    let mut dom = Dom::load_with(parse_html(text), engine);
    let root = dom.document_element().map(common::html::index).unwrap();
    dom.html_states(root);
    let all = elements(&dom, root);
    (dom, all)
}

fn page_styles(dom: &mut Dom, all: &[usize]) -> Sheets {
    let mut sheets = Vec::new();
    for &i in all {
        if dom.nodes[i].local == "style" {
            let css: String = dom.nodes[i].children.iter().map(|c| dom.nodes[*c].text.clone()).collect();
            let media = dom.attr_value(i, "", "media").unwrap_or("").to_owned();
            if let Some(s) = dom.engine.add_sheet(&css, Origin::Author, &media, None) {
                sheets.push((i, s, css));
            }
        }
        if let Some(style) = dom.attr_value(i, "", "style").map(str::to_owned) {
            dom.engine.set_inline_style(id(i), Some(&style)).unwrap();
        }
    }
    sheets
}

fn load_page(text: &str, ua: &Shared, shortcuts: bool) -> (Dom, Vec<usize>, Sheets) {
    let (mut dom, all) = page_dom(text, ua, shortcuts);
    let sheets = page_styles(&mut dom, &all);
    settle(&mut dom);
    (dom, all, sheets)
}

fn benchmark_inputs() -> (std::sync::Arc<Shared>, String) {
    let ua_path = std::env::var("UA_SHEET").expect("UA_SHEET must point to Blitz's default.css");
    let pages = std::env::var("BENCH_PAGES").expect("BENCH_PAGES must list HTML files");
    assert!(pages.split_whitespace().next().is_some(), "BENCH_PAGES must list at least one HTML file");
    let ua = Shared::new(&[&std::fs::read_to_string(&ua_path).unwrap_or_else(|err| panic!("{ua_path}: {err}"))]);
    (ua, pages)
}

#[test]
#[ignore = "benchmark"]
fn restyle_bench() {
    let runs: usize = std::env::var("BENCH_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(101);
    assert!(runs > 0, "BENCH_RUNS must be positive");
    let (ua, pages) = benchmark_inputs();
    for path in pages.split_whitespace() {
        let page = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(path).unwrap();
        let (mut dom, all, sheets) = load_page(&text, &ua, true);
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for &i in &all {
            *counts.entry(dom.nodes[i].local.clone()).or_default() += 1;
        }
        let (tag, tag_count) = counts
            .iter()
            .filter(|(t, _)| !matches!(t.as_str(), "html" | "head" | "body"))
            .min_by_key(|(t, c)| ((**c as i64 - 600).abs(), (*t).clone()))
            .map(|(t, c)| (t.clone(), *c))
            .unwrap();
        let classed = |dom: &Dom, i: usize| dom.attr_value(i, "", "class").is_some_and(|c| !c.trim().is_empty());
        let styled = |dom: &Dom, i: usize| dom.engine.style(id(i)).is_some();
        let wanted = std::env::var("BENCH_TARGET_CLASS").ok();
        let target = match &wanted {
            Some(c) => all.iter().copied().find(|i| dom.attr_value(*i, "", "class").is_some_and(|v| v.split_whitespace().any(|x| x == c))).unwrap(),
            None => all[all.len() / 2..]
                .iter()
                .chain(&all[..all.len() / 2])
                .copied()
                .find(|i| classed(&dom, *i) && styled(&dom, *i))
                .unwrap_or_else(|| all.iter().copied().rev().find(|i| styled(&dom, *i)).unwrap()),
        };
        let hidden = all[all.len() / 2..].iter().copied().find(|i| classed(&dom, *i) && !styled(&dom, *i));
        let target_pos = all.iter().position(|i| *i == target).unwrap();
        let mut below = Vec::new();
        dom.descendants(target, &mut below);
        let below_styled = below.iter().filter(|i| dom.is_element(**i) && dom.engine.style(id(**i)).is_some()).count();
        println!("META acss {page} target_descendants_styled={below_styled}");
        let class = dom.attr_value(target, "", "class").unwrap_or("").to_owned();
        let (last_style, last_sheet, last_text) = sheets.last().cloned().unwrap();
        let last_pos = all.iter().position(|i| *i == last_style).unwrap();
        let probe = all.iter().copied().find(|i| dom.nodes[*i].local == tag && dom.engine.style(id(*i)).is_some()).unwrap_or(all[0]);
        let probe_pos = all.iter().position(|i| *i == probe).unwrap();
        println!(
            "META acss {page} elements={} sheets={} tag={tag} tag_count={tag_count} target={target_pos}:{}.{} last_style={last_pos} subtree=100",
            all.len(),
            sheets.len(),
            dom.nodes[target].local,
            class.split_whitespace().collect::<Vec<_>>().join(".")
        );

        let warm = 5;
        let ops = std::env::var("BENCH_OPS").unwrap_or_default();
        let wants = |op: &str| ops.is_empty() || ops.split_whitespace().any(|o| o == op);
        if wants("first") {
            let mut first = Stat::new();
            for k in 0..runs + warm {
                let (mut fresh, nodes) = page_dom(&text, &ua, true);
                let stat = if k < warm { &mut Stat::new() } else { &mut first };
                timed(&mut fresh, stat, |d| {
                    std::hint::black_box(page_styles(d, &nodes));
                });
            }
            report_samples(&page, "first-parse", std::mem::take(&mut first.change_only));
            report(&page, "first-cascade", first);
        }
        if wants("selectors") {
            let selector = "body :is(div, span, p, a, button):not([hidden])";
            let mut samples = Vec::new();
            for k in 0..runs + warm {
                let start = Instant::now();
                let matches = all.iter().filter(|&&i| dom.engine.matches(&dom.tree, id(i), selector).unwrap()).count();
                std::hint::black_box(matches);
                if k >= warm {
                    samples.push(start.elapsed().as_secs_f64() * 1000.0);
                }
            }
            report_samples(&page, "selectors", samples);
        }
        if wants("idle") {
            let mut samples = Vec::new();
            for k in 0..runs + warm {
                let start = Instant::now();
                for _ in 0..1000 {
                    dom.restyle();
                }
                if k >= warm {
                    samples.push(start.elapsed().as_secs_f64() * 1000.0);
                }
            }
            report_samples(&page, "idle-restyle-1000", samples);
        }
        if wants("attribute") {
            let sheet =
                dom.engine.add_sheet("[data-acss-bench] { outline-style: solid !important; outline-width: 7px !important }", Origin::Author, "", None).unwrap();
            settle(&mut dom);
            let mut add = Stat::new();
            let mut remove = Stat::new();
            for k in 0..runs + warm {
                let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut add, &mut remove) };
                timed(&mut dom, a, |d| d.set_attr(target, "", "data-acss-bench", ""));
                timed(&mut dom, b, |d| d.remove_attr(target, "", "data-acss-bench"));
            }
            dom.engine.remove_sheet(sheet);
            settle(&mut dom);
            report(&page, "attribute-add", add);
            report(&page, "attribute-remove", remove);
        }
        let mut on = Stat::new();
        let mut off = Stat::new();
        for k in 0..(runs + warm) * usize::from(wants("class")) {
            let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut on, &mut off) };
            timed(&mut dom, a, |d| d.set_attr(target, "", "class", ""));
            let c = class.clone();
            timed(&mut dom, b, |d| d.set_attr(target, "", "class", &c));
        }
        if wants("class") {
            report(&page, "class-remove", on);
            report(&page, "class-restore", off);
        }
        if let Some(h) = hidden.filter(|_| wants("hidden")) {
            let h_class = dom.attr_value(h, "", "class").unwrap_or("").to_owned();
            println!("META acss {page} hidden={}:{}", all.iter().position(|i| *i == h).unwrap(), dom.nodes[h].local);
            let mut on = Stat::new();
            let mut off = Stat::new();
            for k in 0..runs + warm {
                let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut on, &mut off) };
                timed(&mut dom, a, |d| d.set_attr(h, "", "class", ""));
                let c = h_class.clone();
                timed(&mut dom, b, |d| d.set_attr(h, "", "class", &c));
            }
            report(&page, "hidden-class-remove", on);
            report(&page, "hidden-class-restore", off);
        }

        let mut on = Stat::new();
        let mut off = Stat::new();
        for k in 0..(runs + warm) * usize::from(wants("hover")) {
            let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut on, &mut off) };
            let base = dom.nodes[target].state;
            let mut hovered = base;
            hovered.set(State::HOVER, true);
            timed(&mut dom, a, |d| d.set_state(target, hovered));
            timed(&mut dom, b, |d| d.set_state(target, base));
        }
        if wants("hover") {
            report(&page, "hover-on", on);
            report(&page, "hover-off", off);
        }

        for (op, matching) in [("rule-nothing", false), ("rule-600", true)].into_iter().filter(|(op, _)| wants(op)) {
            let rule_of = |k: usize| {
                if matching { format!("{tag} {{ outline-color: rgb({}, 0, 0) }}", k % 200 + 1) } else { format!(".acss-bench-nothing-{k} {{ color: red }}") }
            };
            let mut add = Stat::new();
            let mut probe_value = String::new();
            for k in 0..runs + warm {
                let a = if k < warm { &mut Stat::new() } else { &mut add };
                let rule = rule_of(k);
                let mut sheet = None;
                timed(&mut dom, a, |d| sheet = d.engine.add_sheet(&rule, Origin::Author, "", None));
                if matching && k == warm {
                    probe_value = dom.engine.style(id(probe)).and_then(|s| s.value("outline-color")).unwrap_or_default();
                }
                dom.engine.remove_sheet(sheet.unwrap());
                settle(&mut dom);
            }
            let mut append = Stat::new();
            for k in 0..runs + warm {
                let b = if k < warm { &mut Stat::new() } else { &mut append };
                let appended = format!("{last_text}\n{}", rule_of(k));
                timed(&mut dom, b, |d| {
                    d.engine.set_sheet_text(last_sheet, &appended);
                });
                dom.engine.set_sheet_text(last_sheet, &last_text);
                settle(&mut dom);
            }
            let mut insert = Stat::new();
            for k in 0..runs + warm {
                let c = if k < warm { &mut Stat::new() } else { &mut insert };
                let rule = rule_of(k);
                let at = dom.engine.rule_count(last_sheet, &[]).unwrap();
                timed(&mut dom, c, |d| {
                    d.engine.insert_rule(last_sheet, &[], &rule, at).unwrap();
                });
                dom.engine.delete_rule(last_sheet, &[], at).unwrap();
                settle(&mut dom);
            }
            if matching {
                println!("PROBE acss {page} {tag}@{probe_pos} outline-color after insert = {probe_value}");
            }
            report(&page, &format!("{op}-add_sheet"), add);
            report(&page, &format!("{op}-append_sheet_text"), append);
            report(&page, &format!("{op}-insertRule"), insert);
        }

        let sub = dom.create(acss::HTML_NAMESPACE, "div");
        dom.set_attr(sub, "", "class", "acss-bench");
        for _ in 0..99 {
            let span = dom.create(acss::HTML_NAMESPACE, "span");
            dom.set_attr(span, "", "class", "x");
            dom.append(sub, span);
        }
        let mut ins = Stat::new();
        let mut rem = Stat::new();
        for k in 0..(runs + warm) * usize::from(wants("subtree")) {
            let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut ins, &mut rem) };
            timed(&mut dom, a, |d| insert_before(d, sub, target));
            timed(&mut dom, b, |d| detach(d, sub));
        }
        if wants("subtree") {
            report(&page, "subtree100-insert", ins);
            report(&page, "subtree100-remove", rem);
        }

        let mut full = Stat::new();
        for k in 0..(runs + warm) * usize::from(wants("full")) {
            dom.engine.rebuild(&dom.tree);
            let stat = if k < warm { &mut Stat::new() } else { &mut full };
            timed(&mut dom, stat, |_| {});
        }
        if wants("full") {
            report(&page, "full", full);
        }

        if wants("style-element") {
            let mut then_set = Stat::new();
            let mut with = Stat::new();
            let rule = format!("{tag}.acss-bench-nothing {{ color: red }}");
            let base = "https://acss.bench/style.css";
            for k in 0..runs + warm {
                let (a, b) = if k < warm { (&mut Stat::new(), &mut Stat::new()) } else { (&mut then_set, &mut with) };
                let mut sheet = None;
                timed(&mut dom, a, |d| {
                    let id = d.engine.add_sheet(&rule, Origin::Author, "", None).unwrap();
                    d.engine.set_sheet_base_url(id, Some(base));
                    d.engine.set_sheet_disabled(id, false);
                    d.engine.set_sheet_scope_root(id, None);
                    sheet = Some(id);
                });
                dom.engine.remove_sheet(sheet.unwrap());
                settle(&mut dom);
                let setup = SheetSetup { base_url: Some(base), scope_root: None, tree: None, disabled: false };
                timed(&mut dom, b, |d| sheet = d.engine.add_sheet_with(&rule, Origin::Author, "", None, setup));
                dom.engine.remove_sheet(sheet.unwrap());
                settle(&mut dom);
            }
            report(&page, "style-element-add_sheet-then-setters", then_set);
            report(&page, "style-element-add_sheet_with", with);
        }

        let mut unchanged = Stat::new();
        for k in 0..(runs + warm) * usize::from(wants("full-unchanged")) {
            let stat = if k < warm { &mut Stat::new() } else { &mut unchanged };
            timed(&mut dom, stat, |d| d.engine.set_random_seed(k as u64 + 1));
        }
        if wants("full-unchanged") {
            report(&page, "full-unchanged", unchanged);
        }

        if ["tick", "anim", "pseudo", "transition"].iter().any(|op| wants(op)) {
            animation_ops(&mut dom, &page, &all, runs, warm, &wants, (last_sheet, &last_text));
        }
    }
}

const FRAME_MS: f64 = 1000.0 / 60.0;
const KEYFRAMES: &str = "@keyframes acss-bench-spin { from { transform: rotate(0deg); opacity: 1 } to { transform: rotate(360deg); opacity: 0.5 } }";
const ANIMATED: &str = ".acss-bench-anim { animation: acss-bench-spin 1s linear infinite }";
const PSEUDO_ANIMATED: &str = ".acss-bench-panim::before { content: ''; animation: acss-bench-spin 1s linear infinite }";
const TRANSITION: &str = "body * { transition: background-color 10s linear, opacity 10s linear }";
const TRANSITION_TO: &str = "body.acss-bench-t * { background-color: rgb(40, 40, 40); opacity: 0.2 }";
const TRANSITION_CYCLE: usize = 20;

struct Clock {
    now: f64,
}

impl Clock {
    fn advance(&mut self, dom: &mut Dom, ms: f64) {
        self.now += ms;
        dom.engine.set_time(self.now);
    }
}

fn frame(dom: &mut Dom, clock: &mut Clock, stat: &mut Stat) {
    timed(dom, stat, |d| clock.advance(d, FRAME_MS));
}

fn opacity(dom: &Dom, i: usize) -> String {
    pseudo_opacity(dom, (i, None))
}

fn pseudo_opacity(dom: &Dom, (i, pseudo): (usize, Option<Pseudo>)) -> String {
    let style = match pseudo {
        Some(p) => dom.engine.pseudo_style(id(i), p),
        None => dom.engine.style(id(i)),
    };
    style.and_then(|s| s.value("opacity")).unwrap_or_default()
}

fn frames(dom: &mut Dom, clock: &mut Clock, page: &str, op: &str, runs: usize, warm: usize, probe: Option<(usize, Option<Pseudo>)>) {
    let mut stat = Stat::new();
    let mut seen = Vec::new();
    for k in 0..runs + warm {
        let s = if k < warm { &mut Stat::new() } else { &mut stat };
        frame(dom, clock, s);
        if let Some(p) = probe
            && matches!(k + 1, 1 | 2 | 30)
        {
            let value = pseudo_opacity(dom, p);
            assert!(value.parse::<f64>().is_ok(), "{op}: missing probe opacity on {page} ({p:?})");
            seen.push(format!("f{}={value}", k + 1));
        }
    }
    if let Some(p) = probe {
        println!("PROBE acss {page} {op} opacity {}", seen.join(" "));
        assert!(seen.len() >= 2, "{op}: too few probe samples on {page} ({p:?})");
        assert!(seen.windows(2).all(|w| w[0].split('=').nth(1) != w[1].split('=').nth(1)), "{op}: the probe did not animate on {page} ({p:?})");
    }
    report(page, op, stat);
}

fn shown(dom: &Dom, i: usize) -> bool {
    dom.engine.style(id(i)).is_some_and(|s| s.value("display").is_some_and(|d| d != "none"))
}

fn animation_ops(dom: &mut Dom, page: &str, all: &[usize], runs: usize, warm: usize, wants: &dyn Fn(&str) -> bool, (sheet, text): (SheetId, &str)) {
    let mut clock = Clock { now: 1000.0 };
    dom.engine.set_time(clock.now);
    settle(dom);
    if wants("tick") {
        frames(dom, &mut clock, page, "tick-idle", runs, warm, None);
    }
    let body = all.iter().copied().find(|i| dom.nodes[*i].local == "body").unwrap();
    let in_body: Vec<usize> = {
        let mut below = Vec::new();
        dom.descendants(body, &mut below);
        below.into_iter().filter(|i| dom.is_element(*i) && shown(dom, *i)).collect()
    };
    dom.engine.set_sheet_text(sheet, &format!("{text}\n{KEYFRAMES}\n{ANIMATED}"));
    clock.advance(dom, FRAME_MS);
    settle(dom);
    for n in [50usize, 500].into_iter().filter(|_| wants("anim")) {
        let boxed = dom.create(acss::HTML_NAMESPACE, "div");
        dom.set_attr(boxed, "", "class", "acss-bench-box");
        let mut leaves = Vec::new();
        for _ in 0..n {
            let leaf = dom.create(acss::HTML_NAMESPACE, "div");
            dom.set_attr(leaf, "", "class", "acss-bench-anim");
            dom.append(boxed, leaf);
            leaves.push(leaf);
        }
        dom.append(body, boxed);
        clock.advance(dom, FRAME_MS);
        settle(dom);
        frames(dom, &mut clock, page, &format!("anim-leaf-{n}"), runs, warm, leaves.first().map(|l| (*l, None)));
        detach(dom, boxed);
        clock.advance(dom, FRAME_MS);
        settle(dom);

        let chosen: Vec<usize> = (0..n.min(in_body.len())).map(|k| in_body[k * in_body.len() / n.min(in_body.len())]).collect();
        let positions: Vec<usize> = chosen.iter().map(|i| all.iter().position(|a| a == i).unwrap()).collect();
        let below: usize = chosen
            .iter()
            .map(|i| {
                let mut d = Vec::new();
                dom.descendants(*i, &mut d);
                d.iter().filter(|j| dom.is_element(**j) && dom.engine.style(id(**j)).is_some()).count()
            })
            .sum();
        println!(
            "META acss {page} anim-page-{n} chosen={} first={:?} sum={} styled_below={below}",
            chosen.len(),
            positions.iter().take(5).collect::<Vec<_>>(),
            positions.iter().sum::<usize>()
        );
        let classes: Vec<String> = chosen.iter().map(|i| dom.attr_value(*i, "", "class").unwrap_or("").to_owned()).collect();
        for (i, c) in chosen.iter().zip(&classes) {
            dom.set_attr(*i, "", "class", format!("{c} acss-bench-anim").trim());
        }
        clock.advance(dom, FRAME_MS);
        settle(dom);
        frames(dom, &mut clock, page, &format!("anim-page-{n}"), runs, warm, chosen.first().map(|c| (*c, None)));
        for (i, c) in chosen.iter().zip(&classes) {
            dom.set_attr(*i, "", "class", c);
        }
        clock.advance(dom, FRAME_MS);
        settle(dom);
    }
    for n in [50usize, 500].into_iter().filter(|_| wants("pseudo")) {
        dom.engine.set_sheet_text(sheet, &format!("{text}\n{KEYFRAMES}\n{ANIMATED}\n{PSEUDO_ANIMATED}"));
        let chosen: Vec<usize> = (0..n.min(in_body.len())).map(|k| in_body[k * in_body.len() / n.min(in_body.len())]).collect();
        let classes: Vec<String> = chosen.iter().map(|i| dom.attr_value(*i, "", "class").unwrap_or("").to_owned()).collect();
        for (i, c) in chosen.iter().zip(&classes) {
            dom.set_attr(*i, "", "class", format!("{c} acss-bench-panim").trim());
        }
        clock.advance(dom, FRAME_MS);
        settle(dom);
        let probe = chosen.iter().copied().find(|i| dom.engine.pseudo_style(id(*i), Pseudo::Before).is_some());
        let probe = probe.unwrap_or_else(|| panic!("{page}: no animated ::before probe"));
        frames(dom, &mut clock, page, &format!("anim-pseudo-{n}"), runs, warm, Some((probe, Some(Pseudo::Before))));
        for (i, c) in chosen.iter().zip(&classes) {
            dom.set_attr(*i, "", "class", c);
        }
        dom.engine.set_sheet_text(sheet, &format!("{text}\n{KEYFRAMES}\n{ANIMATED}"));
        clock.advance(dom, FRAME_MS);
        settle(dom);
    }
    if wants("transition") {
        dom.engine.set_sheet_text(sheet, &format!("{text}\n{KEYFRAMES}\n{ANIMATED}\n{TRANSITION}\n{TRANSITION_TO}"));
        clock.advance(dom, FRAME_MS);
        settle(dom);
        let probe = in_body.iter().copied().find(|i| dom.attr_value(*i, "", "style").is_none()).unwrap_or(in_body[0]);
        let body_class = dom.attr_value(body, "", "class").unwrap_or("").to_owned();
        let mut start = Stat::new();
        let mut each = Stat::new();
        let mut seen = Vec::new();
        let cycles = 1 + runs.div_ceil(TRANSITION_CYCLE);
        for cycle in 0..cycles {
            let (s, f) = if cycle == 0 { (&mut Stat::new(), &mut Stat::new()) } else { (&mut start, &mut each) };
            let on = format!("{body_class} acss-bench-t");
            timed(dom, s, |d| {
                clock.advance(d, FRAME_MS);
                d.set_attr(body, "", "class", on.trim());
            });
            for k in 0..TRANSITION_CYCLE {
                frame(dom, &mut clock, f);
                if cycle == 1 && matches!(k + 1, 1 | 2) {
                    seen.push(opacity(dom, probe));
                }
            }
            assert!(dom.engine.needs_tick(), "the transition ended inside the timed frames on {page}");
            dom.set_attr(body, "", "class", &body_class);
            clock.advance(dom, FRAME_MS);
            settle(dom);
            clock.advance(dom, 11_000.0);
            settle(dom);
        }
        println!("PROBE acss {page} transition-frame opacity f1={} f2={}", seen[0], seen[1]);
        assert_ne!(seen[0], seen[1], "the transition did not run on {page}");
        report(page, "transition-start", start);
        report(page, "transition-frame", each);
    }
}

fn both(a: &mut Dom, b: &mut Dom, change: impl Fn(&mut Dom)) {
    change(a);
    change(b);
    settle(a);
    settle(b);
}

fn same_styles(fast: &Dom, full: &Dom, nodes: &[usize], what: &str) {
    for &i in nodes {
        for pseudo in [None, Some(Pseudo::Before), Some(Pseudo::After), Some(Pseudo::Selection)] {
            let style = |d: &Dom| match pseudo {
                None => d.engine.style(id(i)),
                Some(p) => d.engine.pseudo_style(id(i), p),
            };
            let (x, y) = (style(fast), style(full));
            let same = match (&x, &y) {
                (Some(x), Some(y)) => x.groups == y.groups && x.custom == y.custom && x.custom_own == y.custom_own,
                (None, None) => true,
                _ => false,
            };
            let groups = match (&x, &y) {
                (Some(x), Some(y)) => x.groups.changed_groups(&y.groups),
                _ => vec!["(style present on one side only)"],
            };
            assert!(same, "{what}: element {i} <{}> {pseudo:?} differs from the full restyle in {groups:?}", fast.nodes[i].local);
        }
    }
}

#[test]
#[ignore = "benchmark"]
fn animation_frames_match_full_restyles() {
    let (ua, pages) = benchmark_inputs();
    for path in pages.split_whitespace() {
        let text = std::fs::read_to_string(path).unwrap();
        let (mut a, all, sheets) = load_page(&text, &ua, true);
        let (mut b, _, _) = load_page(&text, &ua, false);
        let (_, sheet, css) = sheets.last().cloned().unwrap();
        let mut now = 1000.0;
        both(&mut a, &mut b, |d| d.engine.set_time(now));
        let body = all.iter().copied().find(|i| a.nodes[*i].local == "body").unwrap();
        let mut below = Vec::new();
        a.descendants(body, &mut below);
        let in_body: Vec<usize> = below.into_iter().filter(|i| a.is_element(*i) && shown(&a, *i)).collect();
        let chosen: Vec<usize> = (0..500.min(in_body.len())).map(|k| in_body[k * in_body.len() / 500.min(in_body.len())]).collect();
        let mut nodes = all.clone();
        let mut checked = 0usize;
        let mut tick = |a: &mut Dom, b: &mut Dom, nodes: &[usize], what: &str, now: &mut f64| {
            *now += FRAME_MS;
            let t = *now;
            both(a, b, |d| d.engine.set_time(t));
            same_styles(a, b, nodes, what);
            checked += nodes.len();
        };
        let animated = format!("{css}\n{KEYFRAMES}\n{ANIMATED}\n{PSEUDO_ANIMATED}");
        both(&mut a, &mut b, |d| {
            d.engine.set_sheet_text(sheet, &animated);
        });
        for (k, &i) in chosen.iter().enumerate() {
            let extra = if k % 3 == 0 { "acss-bench-anim acss-bench-panim" } else { "acss-bench-anim" };
            let class = format!("{} {extra}", a.attr_value(i, "", "class").unwrap_or(""));
            both(&mut a, &mut b, |d| d.set_attr(i, "", "class", class.trim()));
        }
        for _ in 0..50 {
            let leaf = a.create(acss::HTML_NAMESPACE, "div");
            let other = b.create(acss::HTML_NAMESPACE, "div");
            assert_eq!(leaf, other);
            both(&mut a, &mut b, |d| {
                d.set_attr(leaf, "", "class", "acss-bench-anim");
                d.append(body, leaf);
            });
            nodes.push(leaf);
        }
        for f in 0..20 {
            tick(&mut a, &mut b, &nodes, &format!("animation frame {f}"), &mut now);
        }
        if let Some(&first) = chosen.first()
            && let Some(parent) = a.nodes[first].parent
        {
            both(&mut a, &mut b, |d| d.engine.set_inline_style(id(parent), Some("color: rgb(1, 2, 3); opacity: 0.5")).unwrap());
            tick(&mut a, &mut b, &nodes, "after an inline style on an animated element's parent", &mut now);
            both(&mut a, &mut b, |d| d.engine.set_inline_style(id(parent), None).unwrap());
            tick(&mut a, &mut b, &nodes, "after removing it", &mut now);
        }
        for &i in chosen.iter().step_by(2) {
            let class = a.attr_value(i, "", "class").unwrap_or("").replace("acss-bench-anim", "");
            both(&mut a, &mut b, |d| d.set_attr(i, "", "class", class.trim()));
        }
        for f in 0..5 {
            tick(&mut a, &mut b, &nodes, &format!("frame {f} after stopping half"), &mut now);
        }
        let transition = format!("{animated}\n{TRANSITION}\n{TRANSITION_TO}");
        both(&mut a, &mut b, |d| {
            d.engine.set_sheet_text(sheet, &transition);
        });
        let body_class = a.attr_value(body, "", "class").unwrap_or("").to_owned();
        let on = format!("{body_class} acss-bench-t");
        both(&mut a, &mut b, |d| d.set_attr(body, "", "class", on.trim()));
        same_styles(&a, &b, &nodes, "transition start");
        for f in 0..10 {
            tick(&mut a, &mut b, &nodes, &format!("transition frame {f}"), &mut now);
        }
        both(&mut a, &mut b, |d| d.set_attr(body, "", "class", &body_class));
        same_styles(&a, &b, &nodes, "transition reversed");
        for f in 0..5 {
            tick(&mut a, &mut b, &nodes, &format!("reversed frame {f}"), &mut now);
        }
        now += 11_000.0;
        tick(&mut a, &mut b, &nodes, "after the transitions ended", &mut now);
        println!("VERIFY {path}: {checked} element styles (and their pseudo-elements) equal to the full restyle");
    }
}

const NTH_OF_PROBES: &str = ":nth-last-child(1 of :not([hidden])) { outline-color: rgb(1, 2, 3) } \
    :nth-child(2 of .monaco-list-row, .action-item) { text-indent: 3px } \
    :nth-child(odd of :not([hidden])) > * { word-spacing: 2px } \
    :nth-last-child(2 of .codicon + *, :hover) { letter-spacing: 1px }";

#[test]
#[ignore = "benchmark"]
fn mutations_match_full_restyles() {
    let (ua, pages) = benchmark_inputs();
    for path in pages.split_whitespace() {
        let text = std::fs::read_to_string(path).unwrap();
        let (mut a, all, a_sheets) = load_page(&text, &ua, true);
        let (mut b, _, b_sheets) = load_page(&text, &ua, false);
        let full = |d: &mut Dom| d.engine.set_shortcuts(false);
        both(&mut a, &mut b, |d| {
            d.engine.add_sheet(NTH_OF_PROBES, Origin::Author, "", None).unwrap();
        });
        let body = all.iter().copied().find(|i| a.nodes[*i].local == "body").unwrap();
        let mut below = Vec::new();
        a.descendants(body, &mut below);
        let in_body: Vec<usize> = below.into_iter().filter(|i| a.is_element(*i) && shown(&a, *i)).collect();
        let chosen: Vec<usize> = (0..40.min(in_body.len())).map(|k| in_body[k * in_body.len() / 40.min(in_body.len())]).collect();
        assert!(!chosen.is_empty(), "{path}: no visible mutation targets");
        let before = a.engine.restyle_stats().full;
        let mut steps = 0usize;
        let mut step = |a: &mut Dom, b: &mut Dom, what: &str, added: &[usize], change: &dyn Fn(&mut Dom)| {
            change(a);
            change(b);
            full(b);
            settle(a);
            settle(b);
            same_styles(a, b, &all, what);
            same_styles(a, b, added, what);
            steps += 1;
        };
        let (_, sheet, css) = a_sheets.last().unwrap();
        assert_eq!(sheet, &b_sheets.last().unwrap().1);
        let at = a.engine.rule_count(*sheet, &[]).unwrap();
        let rule = "[data-acss-bench] { outline-style: solid !important; outline-width: 7px !important }";
        step(&mut a, &mut b, "insertRule", &[], &|d| {
            d.engine.insert_rule(*sheet, &[], rule, at).unwrap();
        });
        if let Some(&probe) = chosen.first() {
            step(&mut a, &mut b, "selector attribute added", &[], &|d| d.set_attr(probe, "", "data-acss-bench", ""));
            assert_eq!(a.engine.style(id(probe)).unwrap().value("outline-width").as_deref(), Some("7px"));
            let replacement = format!("{css}\n[data-acss-bench] {{ outline-style: solid !important; outline-width: 9px !important }}");
            step(&mut a, &mut b, "stylesheet text replaced", &[], &|d| {
                d.engine.set_sheet_text(*sheet, &replacement);
            });
            assert_eq!(a.engine.style(id(probe)).unwrap().value("outline-width").as_deref(), Some("9px"));
            step(&mut a, &mut b, "selector attribute removed", &[], &|d| d.remove_attr(probe, "", "data-acss-bench"));
        }
        step(&mut a, &mut b, "deleteRule", &[], &|d| {
            d.engine.delete_rule(*sheet, &[], at).unwrap();
        });
        for &e in &chosen {
            let class = a.attr_value(e, "", "class").map(str::to_owned);
            step(&mut a, &mut b, "class removed", &[], &|d| d.remove_attr(e, "", "class"));
            if let Some(c) = &class {
                step(&mut a, &mut b, "class restored", &[], &|d| d.set_attr(e, "", "class", c));
            }
            let base = a.nodes[e].state;
            let mut hovered = base;
            hovered.set(State::HOVER, true);
            step(&mut a, &mut b, "hover on", &[], &|d| d.set_state(e, hovered));
            step(&mut a, &mut b, "hover off", &[], &|d| d.set_state(e, base));
            if a.attr_value(e, "", "hidden").is_none() {
                step(&mut a, &mut b, "hidden on", &[], &|d| d.set_attr(e, "", "hidden", ""));
                step(&mut a, &mut b, "hidden off", &[], &|d| d.remove_attr(e, "", "hidden"));
            }
            if a.nodes[e].parent.is_some_and(|p| p != body) {
                let sub = (a.create(acss::HTML_NAMESPACE, "div"), b.create(acss::HTML_NAMESPACE, "div"));
                assert_eq!(sub.0, sub.1);
                let sub = sub.0;
                let span = a.create(acss::HTML_NAMESPACE, "span");
                assert_eq!(span, b.create(acss::HTML_NAMESPACE, "span"));
                for d in [&mut a, &mut b] {
                    d.set_attr(sub, "", "class", "monaco-list-row");
                    d.set_attr(span, "", "class", "codicon");
                    d.append(sub, span);
                }
                step(&mut a, &mut b, "subtree inserted", &[sub, span], &|d| insert_before(d, sub, e));
                step(&mut a, &mut b, "subtree removed", &[], &|d| detach(d, sub));
            }
        }
        let fulls = a.engine.restyle_stats().full - before;
        println!(
            "CHECKED {path}: {steps} mutations on {} elements, all {} elements equal to a full restyle each time; full restyles on the incremental side: {fulls}",
            chosen.len(),
            all.len()
        );
    }
}
