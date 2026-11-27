use cssparser::{Parser, Token, TokenSerializationType};

use super::{Out, Readiness, Substitution, custom_name, skip_leading_blanks, strip_braces};

use crate::limits;
use crate::properties::custom::{Name, trim_css};

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pieces: Box<[Piece]>,
}

#[derive(Debug, PartialEq)]
enum Piece {
    Text { text: Box<str>, first: Option<TokenSerializationType>, last: TokenSerializationType },
    Var { name: Name, at: usize, fallback: Option<Box<str>> },
}

#[derive(Default)]
struct Planner {
    pieces: Vec<Piece>,
    text: String,
    first: Option<Option<TokenSerializationType>>,
    last: TokenSerializationType,
}

impl Planner {
    fn token(&mut self, text: &str, first: TokenSerializationType, last: TokenSerializationType) {
        match self.first {
            None => self.first = Some(Some(first)),
            Some(_) if self.last.needs_separator_when_before(first) => self.text.push_str("/**/"),
            Some(_) => {}
        }
        self.text.push_str(text);
        self.last = last;
    }

    fn close(&mut self, text: &str) {
        if self.first.is_none() {
            self.first = Some(None);
        }
        self.text.push_str(text);
        self.last = TokenSerializationType::Nothing;
    }

    fn flush(&mut self) {
        if let Some(first) = self.first.take() {
            self.pieces.push(Piece::Text { text: std::mem::take(&mut self.text).into(), first, last: self.last });
        }
    }
}

fn nested<'i, T>(input: &mut Parser<'i>, inner: impl FnOnce(&mut Parser<'i>) -> Option<T>) -> Option<T> {
    input.parse_nested_block(|i| inner(i).ok_or_else(|| cssparser::ParseError::<()>::custom(()))).ok()
}

pub(crate) fn plan(text: &str) -> Option<Plan> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let mut planner = Planner::default();
    plan_walk(&mut parser, &mut planner, 0)?;
    planner.flush();
    Some(Plan { pieces: planner.pieces.into() })
}

fn plan_walk(input: &mut Parser, planner: &mut Planner, depth: u8) -> Option<()> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    loop {
        let start = input.position();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else { return Some(()) };
        let ty = token.serialization_type();
        match token {
            Token::Function(ref name) if crate::properties::custom::is_reference_function(name) => {
                if !name.eq_ignore_ascii_case("var") {
                    return None;
                }
                let var = nested(input, |i| plan_var(i, depth + 1))?;
                planner.flush();
                planner.pieces.push(var);
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => "]",
                    Token::CurlyBracketBlock => "}",
                    _ => ")",
                };
                planner.token(input.slice_from(start), ty, TokenSerializationType::Nothing);
                nested(input, |i| plan_walk(i, planner, depth + 1))?;
                planner.close(close);
            }
            _ => planner.token(input.slice_from(start), ty, ty),
        }
    }
}

fn plan_var(input: &mut Parser, depth: u8) -> Option<Piece> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    let ident = input
        .parse_until_before(cssparser::Delimiter::Comma, |i| {
            let mut ident = None;
            loop {
                let start = i.position();
                match i.next_including_whitespace_and_comments().cloned() {
                    Err(_) => break,
                    Ok(Token::WhiteSpace(_)) => {}
                    Ok(Token::Ident(id)) if ident.is_none() && i.slice_from(start) == &*id => ident = Some(id.as_ref().to_owned()),
                    Ok(_) => return Err(cssparser::ParseError::<()>::custom(())),
                }
            }
            ident.ok_or_else(|| cssparser::ParseError::<()>::custom(()))
        })
        .ok()?;
    let name = custom_name(&ident).ok()??;
    let has_fallback = input.try_parse(|i| i.expect_comma()).is_ok();
    let at = input.position().byte_index();
    let fallback = if has_fallback {
        skip_leading_blanks(input);
        let mut out = Out::new();
        plan_literal(input, &mut out, depth)?;
        Some(strip_braces(trim_css(&out.text)).into())
    } else {
        None
    };
    Some(Piece::Var { name, at, fallback })
}

fn plan_literal(input: &mut Parser, out: &mut Out, depth: u8) -> Option<()> {
    if depth > limits::PARSE_NESTING {
        return None;
    }
    loop {
        let start = input.position();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else { return Some(()) };
        let ty = token.serialization_type();
        match token {
            Token::Function(ref name) if crate::properties::custom::is_reference_function(name) => return None,
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => "]",
                    Token::CurlyBracketBlock => "}",
                    _ => ")",
                };
                out.push_token_text(input.slice_from(start), ty, TokenSerializationType::Nothing);
                nested(input, |i| plan_literal(i, out, depth + 1))?;
                out.text.push_str(close);
                out.last = TokenSerializationType::Nothing;
            }
            _ => out.push_token_text(input.slice_from(start), ty, ty),
        }
        if out.text.len() > limits::VAR_VALUE {
            return None;
        }
    }
}
impl Substitution<'_> {
    pub(crate) fn run_plan(&mut self, plan: &Plan) -> Option<String> {
        let mut out = Out::new();
        let walked = self.execute(plan, &mut out);
        self.ranges = out.ranges;
        walked.ok()?;
        if self.invalid {
            return None;
        }
        Some(out.text)
    }

    fn execute(&mut self, plan: &Plan, out: &mut Out) -> Result<(), ()> {
        for piece in &plan.pieces {
            match piece {
                Piece::Text { text, first: Some(first), last } => out.push_token_text(text, *first, *last),
                Piece::Text { text, first: None, last } => {
                    out.text.push_str(text);
                    out.last = *last;
                }
                Piece::Var { name, at, fallback } => {
                    self.invalid_result = false;
                    let Ok((value, tainted)) = self.var_reference(name, *at, fallback.as_deref()) else {
                        if std::mem::take(&mut self.invalid_result) && self.readiness.is_some() && self.needs.is_none() {
                            self.invalid = true;
                            continue;
                        }
                        return Err(());
                    };
                    let start = out.text.len();
                    self.insert(out, &value)?;
                    if tainted {
                        out.ranges.push((start, out.text.len()));
                        self.taint_events += 1;
                        self.tainted = true;
                    }
                }
            }
            if out.text.len() > limits::VAR_VALUE {
                return Err(());
            }
        }
        Ok(())
    }

    fn var_reference(&mut self, custom: &Name, at: usize, fallback: Option<&str>) -> Result<(String, bool), ()> {
        let readiness = self.readiness.map_or(Readiness::Ready, |readiness| readiness(custom));
        if readiness == Readiness::Unresolved {
            self.needs = Some((custom.clone(), at));
            return Err(());
        }
        let (found, tainted) = if readiness == Readiness::InProgress {
            self.cycles.push(custom.clone());
            self.cyclic = true;
            (None, false)
        } else {
            let (found, tainted) = self.lookup(custom);
            self.note(custom, found, tainted);
            (found, tainted)
        };
        let found_tainted = found.is_some() && tainted;
        match (found, fallback) {
            (Some(v), _) => Ok((v.to_string(), found_tainted)),
            (None, Some(fallback)) if !(self.cyclic && self.readiness.is_some()) => Ok((fallback.to_owned(), false)),
            (None, _) => {
                self.invalid_result = true;
                Err(())
            }
        }
    }
}
