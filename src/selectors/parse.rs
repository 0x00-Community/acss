use cssparser::{ParseError, Parser, Token, parse_nth, serialize_identifier};

use super::serialize::compound_to_string;

use super::{
    Attr, AttrOp, CaseFlag, Combinator, Complex, Compound, LEGACY_PSEUDO_ELEMENTS, NEVER_PSEUDO_CLASSES, Name, NsMatch, Nth, NthKind, PSEUDO_ELEMENTS,
    STATE_PSEUDO_CLASSES, SelectorList, Simple, Specificity, Structural,
};
use crate::atom::{Atom, Atoms};
use crate::limits;

pub(crate) struct ParseContext<'a> {
    pub atoms: &'a mut Atoms,
    components: usize,
}

impl<'a> ParseContext<'a> {
    pub fn new(atoms: &'a mut Atoms) -> Self {
        ParseContext { atoms, components: 0 }
    }

    fn name(&mut self, text: &str) -> Name {
        Name { lower: self.atoms.intern(&text.to_ascii_lowercase()), original: self.atoms.intern(text), text: text.into() }
    }
}

type Error = ParseError<()>;

#[derive(Clone, Copy)]
struct Flags {
    depth: u8,
    relative: bool,
    in_has: bool,
    forgiving: bool,
    pseudo_elements: bool,
}

impl Flags {
    fn top() -> Self {
        Flags { depth: 0, relative: false, in_has: false, forgiving: false, pseudo_elements: true }
    }

    fn nested(self, relative: bool, forgiving: bool) -> Self {
        Flags { depth: self.depth.saturating_add(1), relative, in_has: self.in_has || relative, forgiving, pseudo_elements: false }
    }
}

pub(crate) fn parse_list(ctx: &mut ParseContext<'_>, text: &str) -> Option<SelectorList> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let list = selector_list(ctx, &mut parser, Flags::top()).ok()?;
    parser.expect_exhausted().ok()?;
    if list.0.is_empty() { None } else { Some(list) }
}

fn invalid(_: &Parser<'_>) -> Error {
    ParseError::custom(())
}

fn selector_list<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<SelectorList, Error> {
    if flags.forgiving {
        let list = p.parse_comma_separated_ignoring_errors(|p| complex(ctx, p, flags));
        Ok(SelectorList(list))
    } else {
        Ok(SelectorList(p.parse_comma_separated(|p| complex(ctx, p, flags))?))
    }
}

fn leading_combinator(p: &mut Parser<'_>) -> Combinator {
    let state = p.state();
    match p.next() {
        Ok(Token::Delim('>')) => Combinator::Child,
        Ok(Token::Delim('+')) => Combinator::NextSibling,
        Ok(Token::Delim('~')) => Combinator::LaterSibling,
        _ => {
            p.reset(&state);
            Combinator::Descendant
        }
    }
}

fn complex<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<Complex, Error> {
    p.skip_whitespace();
    let relative = if flags.relative { Some(leading_combinator(p)) } else { None };
    p.skip_whitespace();
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    loop {
        let (compound, pseudo) = compound(ctx, p, flags)?;
        let ended_with_pseudo_element = pseudo;
        compounds.push(compound);
        let mut whitespace = false;
        let next = loop {
            let state = p.state();
            match p.next_including_whitespace() {
                Ok(Token::WhiteSpace(_)) => whitespace = true,
                Ok(Token::Delim('>')) => break Some(Combinator::Child),
                Ok(Token::Delim('+')) => break Some(Combinator::NextSibling),
                Ok(Token::Delim('~')) => break Some(Combinator::LaterSibling),
                Ok(_) => {
                    p.reset(&state);
                    break if whitespace { Some(Combinator::Descendant) } else { return Err(invalid(p)) };
                }
                Err(_) => {
                    p.reset(&state);
                    break None;
                }
            }
        };
        let Some(combinator) = next else { break };
        if ended_with_pseudo_element {
            return Err(invalid(p));
        }
        combinators.push(combinator);
        p.skip_whitespace();
    }
    compounds.reverse();
    combinators.reverse();
    let specificity = compounds.iter().flat_map(|c| c.0.iter()).fold(Specificity::default(), |acc, s| acc.add(specificity(s)));
    let has_pseudo_element = compounds.first().is_some_and(|c| c.0.iter().any(|s| matches!(s, Simple::PseudoElement(_))));
    Ok(Complex { compounds, combinators, relative, specificity, has_pseudo_element })
}

fn count<'i>(ctx: &mut ParseContext<'_>, p: &Parser<'i>) -> Result<(), Error> {
    ctx.components = ctx.components.saturating_add(1);
    if ctx.components > limits::SELECTOR_COMPONENTS { Err(invalid(p)) } else { Ok(()) }
}

fn compound<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<(Compound, bool), Error> {
    let mut simples = Vec::new();
    if let Some(simple) = type_selector(ctx, p)? {
        count(ctx, p)?;
        simples.push(simple);
    }
    let mut after_pseudo_element = false;
    loop {
        let state = p.state();
        let token = match p.next_including_whitespace() {
            Ok(t) => t.clone(),
            Err(_) => break,
        };
        let simple = match token {
            Token::Delim('&') if !after_pseudo_element => Simple::Structural(Structural::Nesting),
            Token::IDHash(id) if !after_pseudo_element => Simple::Id(ctx.atoms.intern(&id), id.as_ref().into()),
            Token::Delim('.') if !after_pseudo_element => match p.next_including_whitespace()?.clone() {
                Token::Ident(class) => Simple::Class(ctx.atoms.intern(&class), class.as_ref().into()),
                _ => return Err(invalid(p)),
            },
            Token::SquareBracketBlock if !after_pseudo_element => p.parse_nested_block(|p| attribute(ctx, p))?,
            Token::Colon => {
                let simple = pseudo(ctx, p, flags, after_pseudo_element)?;
                if matches!(simple, Simple::PseudoElement(_)) {
                    if after_pseudo_element || !flags.pseudo_elements {
                        return Err(invalid(p));
                    }
                    after_pseudo_element = true;
                }
                simple
            }
            _ => {
                p.reset(&state);
                break;
            }
        };
        count(ctx, p)?;
        simples.push(simple);
    }
    if simples.is_empty() {
        return Err(invalid(p));
    }
    if simples.iter().any(|s| match s {
        Simple::Id(atom, _) | Simple::Class(atom, _) => *atom == Atom::OVERFLOW,
        Simple::Type(_, name) => name.lower == Atom::OVERFLOW || name.original == Atom::OVERFLOW,
        _ => false,
    }) {
        simples.push(Simple::Unmatchable);
    }
    Ok((Compound(simples), after_pseudo_element))
}

fn type_selector<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>) -> Result<Option<Simple>, Error> {
    let state = p.state();
    let first = match p.next_including_whitespace() {
        Ok(t) => t.clone(),
        Err(_) => return Ok(None),
    };
    let ns = match &first {
        Token::Delim('|') => Some(NsMatch::NoNamespace),
        Token::Ident(_) | Token::Delim('*') => {
            let after = p.state();
            match p.next_including_whitespace() {
                Ok(Token::Delim('|')) => match first {
                    Token::Delim('*') => Some(NsMatch::Any),
                    _ => return Err(invalid(p)),
                },
                _ => {
                    p.reset(&after);
                    None
                }
            }
        }
        _ => {
            p.reset(&state);
            return Ok(None);
        }
    };
    let name_token = match ns {
        Some(_) => p.next_including_whitespace()?.clone(),
        None => first,
    };
    let ns = ns.unwrap_or(NsMatch::Unspecified);
    match name_token {
        Token::Ident(name) => Ok(Some(Simple::Type(ns, ctx.name(&name)))),
        Token::Delim('*') => Ok(Some(Simple::Universal(ns))),
        _ => Err(invalid(p)),
    }
}

fn attribute<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>) -> Result<Simple, Error> {
    p.skip_whitespace();
    let first = p.next_including_whitespace()?.clone();
    let (ns, name) = match first {
        Token::Delim('|') => (NsMatch::NoNamespace, ident_now(p)?),
        Token::Delim('*') => match p.next_including_whitespace()? {
            Token::Delim('|') => (NsMatch::Any, ident_now(p)?),
            _ => return Err(invalid(p)),
        },
        Token::Ident(name) => {
            let state = p.state();
            match p.next_including_whitespace() {
                Ok(Token::Delim('|')) => return Err(invalid(p)),
                _ => p.reset(&state),
            }
            (NsMatch::Unspecified, name)
        }
        _ => return Err(invalid(p)),
    };
    let name = ctx.name(&name);
    p.skip_whitespace();
    if p.is_exhausted() {
        return Ok(Simple::Attr(Box::new(Attr { ns, name, op: AttrOp::Exists, value: "".into(), case: CaseFlag::Default })));
    }
    let op = match p.next()? {
        Token::Delim('=') => AttrOp::Equals,
        Token::IncludeMatch => AttrOp::Includes,
        Token::DashMatch => AttrOp::DashMatch,
        Token::PrefixMatch => AttrOp::Prefix,
        Token::SuffixMatch => AttrOp::Suffix,
        Token::SubstringMatch => AttrOp::Substring,
        _ => return Err(invalid(p)),
    };
    let value: Box<str> = match p.next()? {
        Token::Ident(v) | Token::QuotedString(v) => v.as_ref().into(),
        _ => return Err(invalid(p)),
    };
    let case = match p.next() {
        Ok(Token::Ident(flag)) if flag.eq_ignore_ascii_case("i") => CaseFlag::Insensitive,
        Ok(Token::Ident(flag)) if flag.eq_ignore_ascii_case("s") => CaseFlag::Sensitive,
        Ok(_) => return Err(invalid(p)),
        Err(_) => CaseFlag::Default,
    };
    p.expect_exhausted()?;
    Ok(Simple::Attr(Box::new(Attr { ns, name, op, value, case })))
}

fn ident_now<'i>(p: &mut Parser<'i>) -> Result<cssparser::CowRcStr<'i>, Error> {
    match p.next_including_whitespace()?.clone() {
        Token::Ident(name) => Ok(name),
        _ => Err(invalid(p)),
    }
}

fn pseudo<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags, after_pseudo_element: bool) -> Result<Simple, Error> {
    let token = p.next_including_whitespace()?.clone();
    match token {
        Token::Colon => pseudo_element(ctx, p, flags),
        Token::Ident(name) => {
            let lower = name.to_ascii_lowercase();
            if let Some((name, bits)) = STATE_PSEUDO_CLASSES.iter().find(|(n, _)| *n == lower) {
                return Ok(Simple::State(name, *bits));
            }
            if after_pseudo_element {
                return Err(invalid(p));
            }
            let structural = match lower.as_str() {
                "root" => Some(Structural::Root),
                "empty" => Some(Structural::Empty),
                "scope" => Some(Structural::Scope),
                "first-child" => Some(Structural::FirstChild),
                "last-child" => Some(Structural::LastChild),
                "only-child" => Some(Structural::OnlyChild),
                "first-of-type" => Some(Structural::FirstOfType),
                "last-of-type" => Some(Structural::LastOfType),
                "only-of-type" => Some(Structural::OnlyOfType),
                _ => None,
            };
            if let Some(s) = structural {
                return Ok(Simple::Structural(s));
            }
            if NEVER_PSEUDO_CLASSES.contains(&lower.as_str()) {
                return Ok(Simple::Never(format!(":{lower}").into()));
            }
            if LEGACY_PSEUDO_ELEMENTS.contains(&lower.as_str()) {
                return Ok(Simple::PseudoElement(format!("::{lower}").into()));
            }
            Err(invalid(p))
        }
        Token::Function(name) if !after_pseudo_element => {
            let lower = name.to_ascii_lowercase();
            if flags.depth >= limits::SELECTOR_NESTING {
                return Err(invalid(p));
            }
            p.parse_nested_block(|p| functional(ctx, p, flags, &lower))
        }
        _ => Err(invalid(p)),
    }
}

fn functional<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags, name: &str) -> Result<Simple, Error> {
    let simple = match name {
        "is" => Simple::Is(selector_list(ctx, p, flags.nested(false, true))?),
        "where" => Simple::Where(selector_list(ctx, p, flags.nested(false, true))?),
        "not" => Simple::Not(selector_list(ctx, p, flags.nested(false, false))?),
        "has" if !flags.in_has => Simple::Has(selector_list(ctx, p, flags.nested(true, false))?),
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let kind = match name {
                "nth-child" => NthKind::Child,
                "nth-last-child" => NthKind::LastChild,
                "nth-of-type" => NthKind::OfType,
                _ => NthKind::LastOfType,
            };
            p.skip_whitespace();
            let (a, b) = parse_nth(p)?;
            p.skip_whitespace();
            let of = if matches!(kind, NthKind::Child | NthKind::LastChild) && !p.is_exhausted() {
                p.expect_ident_matching("of")?;
                Some(selector_list(ctx, p, flags.nested(false, false))?)
            } else {
                None
            };
            Simple::Nth(Box::new(Nth { kind, a, b, of }))
        }
        "lang" => {
            let ranges = p.parse_comma_separated(|p| {
                let range: Box<str> = p.expect_ident_or_string()?.as_ref().into();
                Ok::<_, Error>(range)
            })?;
            Simple::Lang(ranges)
        }
        "host" => {
            let (inner, _) = compound(ctx, p, flags.nested(false, false))?;
            p.skip_whitespace();
            Simple::Never(format!(":host({})", compound_to_string(&inner)).into())
        }
        _ => return Err(invalid(p)),
    };
    p.expect_exhausted()?;
    Ok(simple)
}

fn pseudo_element<'i>(ctx: &mut ParseContext<'_>, p: &mut Parser<'i>, flags: Flags) -> Result<Simple, Error> {
    match p.next_including_whitespace()?.clone() {
        Token::Ident(name) => {
            let lower = name.to_ascii_lowercase();
            if PSEUDO_ELEMENTS.contains(&lower.as_str()) || lower.starts_with("-webkit-") {
                let mut text = String::from("::");
                let _ = serialize_identifier(&lower, &mut text);
                Ok(Simple::PseudoElement(text.into()))
            } else {
                Err(invalid(p))
            }
        }
        Token::Function(name) => {
            let lower = name.to_ascii_lowercase();
            if flags.depth >= limits::SELECTOR_NESTING {
                return Err(invalid(p));
            }
            let args = p.parse_nested_block(|p| {
                p.skip_whitespace();
                let mut out = String::new();
                match lower.as_str() {
                    "part" => {
                        while !p.is_exhausted() {
                            if !out.is_empty() {
                                out.push(' ');
                            }
                            let ident = p.expect_ident()?.clone();
                            let _ = serialize_identifier(&ident, &mut out);
                        }
                    }
                    "highlight" => {
                        let ident = p.expect_ident()?.clone();
                        let _ = serialize_identifier(&ident, &mut out);
                    }
                    "slotted" => {
                        let (compound, _) = compound(ctx, p, flags.nested(false, false))?;
                        out = compound_to_string(&compound);
                        p.skip_whitespace();
                    }
                    _ => return Err(invalid(p)),
                }
                p.expect_exhausted()?;
                Ok::<_, Error>(out)
            })?;
            if args.is_empty() {
                return Err(invalid(p));
            }
            Ok(Simple::PseudoElement(format!("::{lower}({args})").into()))
        }
        _ => Err(invalid(p)),
    }
}

fn specificity(simple: &Simple) -> Specificity {
    const ID: Specificity = Specificity { ids: 1, classes: 0, types: 0 };
    const CLASS: Specificity = Specificity { ids: 0, classes: 1, types: 0 };
    const TYPE: Specificity = Specificity { ids: 0, classes: 0, types: 1 };
    let max = |list: &SelectorList| list.0.iter().map(|c| c.specificity).max().unwrap_or_default();
    match simple {
        Simple::Universal(_) | Simple::Where(_) => Specificity::default(),
        Simple::Type(..) | Simple::PseudoElement(_) => TYPE,
        Simple::Id(..) => ID,
        Simple::Class(..) | Simple::Attr(_) | Simple::State(..) | Simple::Structural(_) | Simple::Lang(_) => CLASS,
        Simple::Unmatchable => Specificity::default(),
        Simple::Never(_) => CLASS,
        Simple::Nth(nth) => CLASS.add(nth.of.as_ref().map(max).unwrap_or_default()),
        Simple::Is(list) | Simple::Not(list) | Simple::Has(list) => max(list),
    }
}
