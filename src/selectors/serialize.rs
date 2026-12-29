use cssparser::{serialize_identifier, serialize_string};

use super::{AttrOp, CaseFlag, Combinator, Complex, Compound, IMPLIED_STATE, NsMatch, Nth, NthKind, SelectorList, Simple, Structural};
use crate::properties::keywords::Direction;

pub(super) fn list(list: &SelectorList, out: &mut String) {
    for (i, complex) in list.0.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        self::complex(complex, out);
    }
}

fn combinator(c: Combinator, out: &mut String) {
    out.push_str(match c {
        Combinator::Descendant => " ",
        Combinator::Child => " > ",
        Combinator::NextSibling => " + ",
        Combinator::LaterSibling => " ~ ",
    });
}

fn relative(c: Option<Combinator>, out: &mut String) {
    match c {
        Some(Combinator::Child) => out.push_str("> "),
        Some(Combinator::NextSibling) => out.push_str("+ "),
        Some(Combinator::LaterSibling) => out.push_str("~ "),
        Some(Combinator::Descendant) | None => {}
    }
}

pub(crate) fn complex(c: &Complex, out: &mut String) {
    relative(c.relative, out);
    let shown = if c.implicit_scope && c.compounds.len() > 1 {
        relative(c.combinators.last().copied(), out);
        c.compounds.len() - 1
    } else {
        c.compounds.len()
    };
    for (i, compound) in c.compounds.iter().enumerate().take(shown).rev() {
        self::compound(compound, out);
        if i > 0
            && let Some(comb) = c.combinators.get(i - 1)
        {
            combinator(*comb, out);
        }
    }
}

fn ident(text: &str, out: &mut String) {
    let _ = serialize_identifier(text, out);
}

fn ns(ns: &NsMatch, out: &mut String) {
    match ns {
        NsMatch::NoNamespace => out.push('|'),
        NsMatch::Any => out.push_str("*|"),
        NsMatch::Url { prefix: Some(prefix), .. } => {
            ident(prefix, out);
            out.push('|');
        }
        NsMatch::Unspecified | NsMatch::Url { prefix: None, .. } => {}
    }
}

fn compound(c: &Compound, out: &mut String) {
    let only = c.0.len() == 1;
    for simple in &c.0 {
        match simple {
            Simple::Universal(n) => {
                if only || matches!(n, NsMatch::NoNamespace | NsMatch::Any | NsMatch::Url { prefix: Some(_), .. }) {
                    ns(n, out);
                    out.push('*');
                }
            }
            Simple::Type(n, name) => {
                ns(n, out);
                ident(&name.text, out);
            }
            Simple::Id(_, text) => {
                out.push('#');
                ident(text, out);
            }
            Simple::Class(_, text) => {
                out.push('.');
                ident(text, out);
            }
            Simple::Attr(attr) if attr.op == AttrOp::HtmlNonzero => out.push_str(":-moz-table-border-nonzero"),
            Simple::Attr(attr) if attr.op == AttrOp::CustomState => {
                out.push_str(":state(");
                ident(&attr.name.text, out);
                out.push(')');
            }
            Simple::Attr(attr) => {
                out.push('[');
                match &attr.ns {
                    NsMatch::Any => out.push_str("*|"),
                    NsMatch::Url { prefix: Some(prefix), .. } => {
                        ident(prefix, out);
                        out.push('|');
                    }
                    _ => {}
                }
                ident(&attr.name.text, out);
                let op = match attr.op {
                    AttrOp::Exists => None,
                    AttrOp::Equals => Some("="),
                    AttrOp::Includes => Some("~="),
                    AttrOp::DashMatch => Some("|="),
                    AttrOp::Prefix => Some("^="),
                    AttrOp::Suffix => Some("$="),
                    AttrOp::Substring => Some("*="),
                    AttrOp::HtmlNonzero | AttrOp::CustomState => None,
                };
                if let Some(op) = op {
                    out.push_str(op);
                    let _ = serialize_string(&attr.value, out);
                    match attr.case {
                        CaseFlag::Default => {}
                        CaseFlag::Insensitive => out.push_str(" i"),
                        CaseFlag::Sensitive => out.push_str(" s"),
                    }
                }
                out.push(']');
            }
            Simple::State(IMPLIED_STATE, _) => {}
            Simple::State(name, _) | Simple::Scrollbar(name, _) | Simple::PseudoState(name, _) => {
                out.push(':');
                out.push_str(name);
            }
            Simple::Structural(s) => out.push_str(match s {
                Structural::Root => ":root",
                Structural::Empty => ":empty",
                Structural::Scope => ":scope",
                Structural::Nesting => "&",
                Structural::FirstChild => ":first-child",
                Structural::LastChild => ":last-child",
                Structural::OnlyChild => ":only-child",
                Structural::FirstOfType => ":first-of-type",
                Structural::LastOfType => ":last-of-type",
                Structural::OnlyOfType => ":only-of-type",
            }),
            Simple::Nth(n) => nth(n, out),
            Simple::Is(l) => function(":is(", l, out),
            Simple::Where(l) => function(":where(", l, out),
            Simple::Not(l) => function(":not(", l, out),
            Simple::Has(l) => function(":has(", l, out),
            Simple::Lang(ranges) => {
                out.push_str(":lang(");
                for (i, r) in ranges.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    if r.quoted || r.text.is_empty() {
                        let _ = serialize_string(&r.text, out);
                    } else {
                        let _ = serialize_identifier(&r.text, out);
                    }
                }
                out.push(')');
            }
            Simple::Dir(Direction::Ltr) => out.push_str(":dir(ltr)"),
            Simple::Dir(Direction::Rtl) => out.push_str(":dir(rtl)"),
            Simple::BaseSelect => out.push_str(":-acss-base-select"),
            Simple::Heading(levels) => {
                out.push_str(":heading");
                if !levels.is_empty() {
                    let list: Vec<String> = levels.iter().map(|l| l.to_string()).collect();
                    out.push('(');
                    out.push_str(&list.join(", "));
                    out.push(')');
                }
            }
            Simple::Never(text) | Simple::PseudoElement(text) | Simple::Unparsed(text) => out.push_str(text),
            Simple::ScrollButton(side) => {
                out.push_str("::scroll-button(");
                out.push_str(side);
                out.push(')');
            }
            Simple::Highlight(name) => {
                out.push_str("::highlight(");
                match name {
                    Some(name) => {
                        let _ = serialize_identifier(name, out);
                    }
                    None => out.push('*'),
                }
                out.push(')');
            }
            Simple::Host(None) => out.push_str(":host"),
            Simple::Host(Some(inner)) => {
                out.push_str(":host(");
                compound(inner, out);
                out.push(')');
            }
            Simple::HostContext(inner) => {
                out.push_str(":host-context(");
                compound(inner, out);
                out.push(')');
            }
            Simple::Slotted(inner) => {
                out.push_str("::slotted(");
                compound(inner, out);
                out.push(')');
            }
            Simple::Cue(list) => {
                function("::cue(", list, out);
            }
            Simple::Transition(of) => out.push_str(&of.text),
            Simple::TransitionType(names) => {
                out.push_str(":active-view-transition-type(");
                for (i, attr) in names.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    ident(attr.name.text.strip_prefix(crate::VIEW_TRANSITION_TYPE).unwrap_or_default(), out);
                }
                out.push(')');
            }
            Simple::Part(names) if names.iter().all(|name| name.starts_with("::")) => names.iter().for_each(|name| out.push_str(name)),
            Simple::Part(names) => {
                out.push_str("::part(");
                for (i, name) in names.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    let _ = serialize_identifier(name, out);
                }
                out.push(')');
            }
            Simple::Unmatchable => {}
        }
    }
}

fn function(name: &str, l: &SelectorList, out: &mut String) {
    out.push_str(name);
    list(l, out);
    out.push(')');
}

fn nth(n: &Nth, out: &mut String) {
    out.push_str(match n.kind {
        NthKind::Child => ":nth-child(",
        NthKind::LastChild => ":nth-last-child(",
        NthKind::OfType => ":nth-of-type(",
        NthKind::LastOfType => ":nth-last-of-type(",
    });
    match (n.a, n.b) {
        (0, b) => out.push_str(&b.to_string()),
        (a, b) => {
            match a {
                1 => out.push('n'),
                -1 => out.push_str("-n"),
                a => out.push_str(&format!("{a}n")),
            }
            if b > 0 {
                out.push_str(&format!("+{b}"));
            } else if b < 0 {
                out.push_str(&b.to_string());
            }
        }
    }
    if let Some(of) = &n.of {
        out.push_str(" of ");
        list(of, out);
    }
    out.push(')');
}
