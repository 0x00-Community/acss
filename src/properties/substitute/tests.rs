use super::*;

fn map(pairs: &[(&str, &str)]) -> CustomMap {
    pairs.iter().map(|(k, v)| (Name::new(k), Some(Arc::from(*v)))).collect()
}

fn pending_value(css: &str) -> Arc<super::super::custom::CustomValue> {
    Arc::new(super::super::custom::CustomValue::new(Arc::from(css), true))
}

fn run(text: &str, customs: &CustomMap) -> Option<String> {
    let attr = |ns: &str, n: &str| (ns.is_empty() && n == "data-x").then(|| "hi".to_owned());
    let env = |n: &str| (n == "titlebar-area-height").then(|| "33px".to_owned());
    let scope = Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &attr, env: &env, calls: None };
    Substitution::new(customs, None, &scope, limits::VAR_ELEMENT, None).run(text)
}

#[test]
fn substitutes() {
    let m = map(&[("--a", "10px"), ("--b", "1"), ("--c", "red")]);
    assert_eq!(run("var(--a)", &m).as_deref(), Some("10px"));
    assert_eq!(run("calc(var(--a) + 2px)", &m).as_deref(), Some("calc(10px + 2px)"));
    assert_eq!(run("var(--b)px", &m).as_deref(), Some("1/**/px"));
    assert_eq!(run("var(--missing)", &m), None);
    assert_eq!(run("var(--missing, 3px)", &m).as_deref(), Some("3px"));
    assert_eq!(run("var(--missing, var(--c))", &m).as_deref(), Some("red"));
    assert_eq!(run("var(--a, var(--missing))", &m).as_deref(), Some("10px"));
    assert_eq!(run("var(--x, var(--y, var(--a, var(--missing))))", &m).as_deref(), Some("10px"));
    assert_eq!(run("var(--x, var(--missing))", &m), None);
    assert_eq!(run("var({--a})", &m).as_deref(), Some("10px"));
    assert_eq!(run("env(safe-area-inset-top)", &m).as_deref(), Some("0px"));
    assert_eq!(run("env(titlebar-area-height)", &m).as_deref(), Some("33px"));
    assert_eq!(run("env(titlebar-area-width)", &m), None);
    assert_eq!(run("env(titlebar-area-width, 7px)", &m).as_deref(), Some("7px"));
    assert_eq!(run("env(unknown-name, 4px)", &m).as_deref(), Some("4px"));
    assert_eq!(run("attr(data-x)", &m).as_deref(), Some("\"hi\""));
}

#[test]
fn cycles_become_invalid() {
    let mut m = map(&[("--base", "1px")]);
    let pending = vec![
        (Name::new("--x"), Arc::from("var(--y)")),
        (Name::new("--y"), Arc::from("var(--x)")),
        (Name::new("--z"), Arc::from("var(--base) var(--base)")),
        (Name::new("--w"), Arc::from("var(--x, 5px)")),
        (Name::new("--self"), Arc::from("var(--self)")),
    ]
    .into_iter()
    .map(|(n, v): (Name, Arc<str>)| (n, Arc::new(super::super::custom::CustomValue::new(v, true)), None))
    .collect();
    let mut budget = limits::VAR_ELEMENT;
    resolve_customs(
        &mut m,
        &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None, env: &|_| None, calls: None },
        pending,
        &mut budget,
        &mut Taint::new(),
        None,
    );
    assert!(!m.contains_key(&Name::new("--x")));
    assert!(!m.contains_key(&Name::new("--y")));
    assert!(!m.contains_key(&Name::new("--self")));
    assert_eq!(m.get(&Name::new("--z")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("1px 1px"));
    assert_eq!(m.get(&Name::new("--w")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("5px"));
}

#[test]
fn long_chains_do_not_recurse() {
    let mut m = CustomMap::new();
    let pending: Vec<Pending> = (0..50_000).map(|i| (Name::new(&format!("--v{i}")), pending_value(&format!("var(--v{})", i + 1)), None)).collect();
    m.insert(Name::new("--v50000"), Some(Arc::from("7")));
    let mut budget = limits::VAR_ELEMENT;
    resolve_customs(
        &mut m,
        &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None, env: &|_| None, calls: None },
        pending,
        &mut budget,
        &mut Taint::new(),
        None,
    );
    assert_eq!(m.get(&Name::new("--v0")).cloned().flatten().map(|v| v.to_string()).as_deref(), Some("7"));
}

#[test]
fn exponential_growth_is_cut_off() {
    let mut m = map(&[("--v0", "xxxxxxxxxxxxxxxx")]);
    let pending: Vec<Pending> = (1..40).map(|i| (Name::new(&format!("--v{i}")), pending_value(&format!("var(--v{p}) var(--v{p})", p = i - 1)), None)).collect();
    let mut budget = limits::VAR_ELEMENT;
    resolve_customs(
        &mut m,
        &Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &|_, _| None, env: &|_| None, calls: None },
        pending,
        &mut budget,
        &mut Taint::new(),
        None,
    );
    assert!(!m.contains_key(&Name::new("--v39")));
    assert!(m.to_map().values().flatten().all(|v| v.len() <= limits::VAR_VALUE));
}

type ReadinessFn = dyn Fn(&Name) -> Readiness;

#[derive(Debug, PartialEq)]
struct Observed {
    result: Option<String>,
    needs: Option<(Name, usize)>,
    cycles: Vec<Name>,
    cyclic: bool,
    budget: usize,
    ranges: Vec<(usize, usize)>,
    tainted: bool,
    taint_events: usize,
    invalid: bool,
    lookups: Option<Vec<Lookup>>,
    element_dependent: bool,
}

fn observe(text: &str, customs: &CustomMap, taint: &Taint, readiness: Option<&dyn Fn(&Name) -> Readiness>, budget: usize, planned: bool) -> Option<Observed> {
    let attr = |_: &str, _: &str| None;
    let env = |_: &str| None;
    let scope = Scope { parent: None, parent_own: None, parent_taint: None, registry: None, attr: &attr, env: &env, calls: None };
    let mut sub = Substitution::new(customs, None, &scope, budget, Some(taint)).recording();
    sub.readiness = readiness;
    let result = if planned { sub.run_plan(&plan(text)?) } else { sub.run(text) };
    Some(Observed {
        result,
        needs: sub.needs,
        cycles: sub.cycles,
        cyclic: sub.cyclic,
        budget: sub.budget,
        ranges: sub.ranges,
        tainted: sub.tainted,
        taint_events: sub.taint_events,
        invalid: sub.invalid,
        lookups: sub.lookups,
        element_dependent: sub.element_dependent,
    })
}

fn plans_agree(texts: &[String], customs: &CustomMap) -> (usize, usize) {
    let names: Vec<Name> = texts.iter().flat_map(|t| references(t)).collect();
    let taint: Taint = names.iter().step_by(2).cloned().collect();
    let mode = |n: &Name| {
        let h = n.as_str().bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        [Readiness::Ready, Readiness::Unresolved, Readiness::InProgress][(h % 3) as usize]
    };
    let ready = |_: &Name| Readiness::Ready;
    let readiness: [Option<&ReadinessFn>; 3] = [None, Some(&ready), Some(&mode)];
    let (mut planned, mut total) = (0, 0);
    for text in texts {
        total += 1;
        for r in readiness {
            for budget in [limits::VAR_ELEMENT, 64, 3] {
                let Some(fast) = observe(text, customs, &taint, r, budget, true) else { continue };
                let slow = observe(text, customs, &taint, r, budget, false);
                assert_eq!(Some(&fast), slow.as_ref(), "plan and walk differ on {text:?}");
            }
        }
        planned += usize::from(plan(text).is_some());
    }
    (planned, total)
}

fn mutations(text: &str) -> Vec<String> {
    let mut out = vec![text.to_owned(), text.to_uppercase(), text.replace("var(", "var( "), text.replace("var(", "VAR(/**/")];
    out.push(text.replace(')', ""));
    out.push(text.replace(", ", ","));
    out.push(text.replace("--", "-\\2d"));
    out.push(format!("{text}px"));
    out.push(format!("1{text}"));
    out.push(format!("{text}{text}"));
    let chars: Vec<char> = text.chars().collect();
    for cut in [chars.len() / 3, chars.len() / 2, chars.len().saturating_sub(1)] {
        out.push(chars.iter().take(cut).collect());
    }
    out
}

#[test]
fn plans_substitute_exactly_like_the_walk() {
    let customs = map(&[("--a", "10px"), ("--b", "1"), ("--c", "red"), ("--sp", " a "), ("--ident", "foo"), ("--blk", "{x}"), ("--neg", "-1")]);
    let texts: Vec<String> = [
        "var(--a)",
        "calc(var(--a) + 2px)",
        "var(--b)px",
        "var(--b)var(--b)",
        "-var(--ident)",
        "var(--neg)var(--neg)",
        "var(--missing)",
        "var(--missing, 3px)",
        "var(--missing,)",
        "var(--missing, {a b})",
        "var(--missing,  calc(1px + (2px)) )",
        "var(--missing, var(--c))",
        "var(--a, var(--missing))",
        "var({--a})",
        "var( --a )",
        "var(--a /**/)",
        "var(--)",
        "var(--a --b)",
        "var(a)",
        "var(--a\\62)",
        "rgb(var(--b) var(--b) var(--b) / 50%)",
        "[var(--ident)] {var(--blk)}",
        "url(x) var(--sp) \"s\" #id 1e3 50% U+0-7F",
        "var(--a)/**/var(--b)",
        "a(b(c(d(var(--a)",
        "env(safe-area-inset-top) var(--a)",
        "var(--a) attr(data-x)",
        "inherit(--a)",
    ]
    .iter()
    .flat_map(|t| mutations(t))
    .collect();
    let (planned, total) = plans_agree(&texts, &customs);
    assert!(planned * 2 > total, "only {planned} of {total} texts got a plan");
}

#[test]
#[ignore = "needs ACSS_PLAN_CORPUS: files whose var() uses are compared"]
fn plans_agree_on_a_corpus() {
    let files = std::env::var("ACSS_PLAN_CORPUS").expect("ACSS_PLAN_CORPUS must list CSS files");
    let mut texts = Vec::new();
    let mut customs = CustomMap::new();
    for file in files.split_whitespace() {
        let css = std::fs::read_to_string(file).unwrap_or_else(|err| panic!("{file}: {err}"));
        for chunk in css.split([';', '{', '}']) {
            let Some((property, value)) = chunk.split_once(':') else { continue };
            let property = property.trim();
            if property.starts_with("--") && !property.contains(char::is_whitespace) {
                customs.insert(Name::new(property), Some(Arc::from(value.trim())));
            }
            if value.contains("var(") {
                texts.extend(mutations(value.trim()));
            }
        }
    }
    let (planned, total) = plans_agree(&texts, &customs);
    assert!(planned > 0, "ACSS_PLAN_CORPUS produced {total} inputs and no comparable substitution plans");
    println!("PLANS {planned} of {total} texts planned, all agree with the walk");
}

#[test]
fn the_host_environment_takes_plain_names_and_values() {
    let mut env = Environment::default();
    for (name, value) in [("--x", "1px"), ("two words", "1px"), ("a", "var(--x)"), ("a", "env(b)"), ("a", " "), ("a", "random(1, 2)"), ("a", "1px;")] {
        assert!(!env.set(name, Some(value)), "{name}: {value}");
    }
    assert!(!env.set("unset", None), "taking back what was never set changes nothing");
    assert!(env.set("titlebar-area-height", Some("33px")));
    assert!(!env.set("titlebar-area-height", Some("33px")), "the same value is no change");
    assert_eq!(env.get("titlebar-area-height").as_deref(), Some("33px"));
    assert!(env.set("titlebar-area-height", None));
    assert_eq!(env.get("titlebar-area-height"), None);
}
