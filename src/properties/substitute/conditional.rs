use std::sync::Arc;

use cssparser::{Delimiter, Parser, Token};

use super::{Name, Out, Registration, Substitution, skip_leading_blanks};

use crate::limits;
use crate::properties::ParseMode;
use crate::properties::custom::CustomValue;
use crate::style_question::Element;
use crate::stylesheets::media::{Kleene, media_holds};
use crate::stylesheets::style_query::parse_style_query;
use crate::stylesheets::supports::{function_holds, supports_plain_selector};
use crate::values::random::{may_contain_random, simplify_keys_charged};
use crate::values::{AbsoluteColor, Context, PResult, Uses, invalid};

pub(crate) fn split_condition<'i>(input: &mut Parser<'i>) -> Option<&'i str> {
    let start = input.position();
    loop {
        let end = input.position();
        match input.next_including_whitespace_and_comments() {
            Ok(Token::Colon) => return Some(input.slice(start..end)),
            Ok(Token::Semicolon) | Err(_) => return None,
            Ok(Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                let read = input.parse_nested_block(|i| {
                    rest(i);
                    Ok::<_, cssparser::ParseError<()>>(())
                });
                read.ok()?;
            }
            Ok(_) => {}
        }
    }
}

fn is_else(text: &str) -> bool {
    let mut parser = Parser::new(text);
    parser.expect_ident_matching("else").is_ok() && parser.is_exhausted()
}

fn rest(input: &mut Parser) {
    while input.next().is_ok() {}
}

impl Substitution<'_> {
    pub(super) fn conditional(&mut self, input: &mut Parser, depth: u8) -> Result<(String, bool), ()> {
        self.element_dependent = true;
        let events = self.taint_events;
        while !input.is_exhausted() {
            self.at = input.position().byte_index();
            let condition = split_condition(input).ok_or(())?;
            if self.fulfilled(condition, depth)? {
                let mut out = Out::new();
                let walked = input.parse_until_before(Delimiter::Semicolon, |i| {
                    skip_leading_blanks(i);
                    self.walk(i, &mut out, depth).map_err(|()| cssparser::ParseError::<()>::custom(()))
                });
                walked.map_err(|_| ())?;
                rest(input);
                return Ok((out.text, self.taint_events > events));
            }
            let _ = input.parse_until_after(Delimiter::Semicolon, |i| {
                rest(i);
                Ok::<_, cssparser::ParseError<()>>(())
            });
        }
        self.invalid_result = true;
        Err(())
    }

    fn fulfilled(&mut self, condition: &str, depth: u8) -> Result<bool, ()> {
        self.budget = self.budget.checked_sub(condition.len()).ok_or(())?;
        let Some(text) = self.separately(|sub| {
            let keeps = std::mem::replace(&mut sub.keeps_style_queries, true);
            let text = sub.walk_text(condition, depth);
            sub.keeps_style_queries = keeps;
            text
        })?
        else {
            return Ok(false);
        };
        if is_else(&text) {
            return Ok(true);
        }
        let text = self.with_random_keys(text)?;
        let mut parser = Parser::new(&text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let answer = parser.parse_entirely(|i| self.condition(i, depth));
        if self.aborts() {
            return Err(());
        }
        Ok(answer.is_ok_and(|answer| answer == Kleene::True))
    }

    pub(super) fn with_random_keys(&mut self, text: String) -> Result<String, ()> {
        let Some(property) = self.property.filter(|_| may_contain_random(&text)) else { return Ok(text) };
        let (text, count) = simplify_keys_charged(&text, property, self.condition_randoms, &mut self.budget).ok_or(())?;
        self.condition_randoms = self.condition_randoms.saturating_add(count);
        Ok(text)
    }

    pub(super) fn walk_text(&mut self, text: &str, depth: u8) -> Result<String, ()> {
        let mut parser = Parser::new(text);
        parser.set_nested_block_limit(limits::PARSE_NESTING);
        let mut out = Out::new();
        self.walk(&mut parser, &mut out, depth.saturating_add(1))?;
        Ok(out.text)
    }

    pub(super) fn separately(&mut self, then: impl FnOnce(&mut Self) -> Result<String, ()>) -> Result<Option<String>, ()> {
        let outer = std::mem::take(&mut self.invalid);
        let result = then(self);
        let invalid = std::mem::replace(&mut self.invalid, outer);
        self.invalid_result = false;
        match result {
            Ok(text) if !invalid => Ok(Some(text)),
            _ if self.aborts() => Err(()),
            _ => Ok(None),
        }
    }

    fn condition(&mut self, input: &mut Parser, depth: u8) -> PResult<Kleene> {
        if depth > limits::PARSE_NESTING {
            return invalid();
        }
        if input.try_parse(|i| i.expect_ident_matching("not")).is_ok() {
            return self.test(input, depth).map(Kleene::not);
        }
        let mut answer = self.test(input, depth)?;
        let mut joiner = None;
        while !input.is_exhausted() {
            let word = input.expect_ident()?;
            let and = word.eq_ignore_ascii_case("and");
            if (!and && !word.eq_ignore_ascii_case("or")) || joiner.is_some_and(|joiner| joiner != and) {
                return invalid();
            }
            joiner = Some(and);
            let next = self.test(input, depth)?;
            answer = if and { answer.and(next) } else { answer.or(next) };
        }
        Ok(answer)
    }

    fn test(&mut self, input: &mut Parser, depth: u8) -> PResult<Kleene> {
        let token = input.next()?.clone();
        match token {
            Token::ParenthesisBlock => input.parse_nested_block(|i| {
                let answer = i.try_parse(|i| {
                    let answer = self.condition(i, depth.saturating_add(1))?;
                    i.expect_exhausted()?;
                    Ok::<_, cssparser::ParseError<()>>(answer)
                });
                rest(i);
                Ok(answer.unwrap_or(Kleene::Unknown))
            }),
            Token::Function(ref name) => {
                let name = name.to_ascii_lowercase();
                input.parse_nested_block(|i| {
                    let answer = match name.as_str() {
                        "style" => self.style_test(i, depth),
                        "media" => self.media_test(i),
                        "supports" => self.supports_test(i),
                        _ => Kleene::Unknown,
                    };
                    rest(i);
                    Ok(answer)
                })
            }
            _ => invalid(),
        }
    }

    fn style_test(&mut self, input: &mut Parser, depth: u8) -> Kleene {
        let query = input.try_parse(|i| {
            let query = parse_style_query(i, depth)?;
            i.expect_exhausted()?;
            Ok::<_, cssparser::ParseError<()>>(query)
        });
        let Ok(query) = query else { return Kleene::Unknown };
        let within = depth.saturating_add(query.depth());
        let outer = (std::mem::replace(&mut self.within, within), std::mem::replace(&mut self.depth, within));
        let answer = self.answer(&query);
        (self.within, self.depth) = outer;
        answer
    }

    fn media_test(&mut self, input: &mut Parser) -> Kleene {
        self.measure(|cx, _| {
            cx.uses.set(cx.uses.get().union(Uses::MEDIA));
            Kleene::from_bool(media_holds(input, cx.device))
        })
        .unwrap_or(Kleene::Unknown)
    }

    fn supports_test(&mut self, input: &mut Parser) -> Kleene {
        let quirks = self.measure(|cx, _| cx.font.quirks).unwrap_or(false);
        let mode = if quirks { ParseMode::Quirks } else { ParseMode::Author };
        let start = input.position();
        rest(input);
        Kleene::from_bool(function_holds(input.slice_from(start), mode, &mut supports_plain_selector))
    }
}

impl Element for Substitution<'_> {
    const INVALID_IS_INITIAL: bool = false;
    const RANDOM: bool = true;

    fn spend(&mut self, amount: usize) -> bool {
        match self.budget.checked_sub(amount) {
            Some(left) => {
                self.budget = left;
                true
            }
            None => false,
        }
    }

    fn value(&mut self, name: &Name) -> Option<Arc<str>> {
        if self.needs.is_some() {
            return None;
        }
        let (found, tainted) = self.variable(name, self.at).ok()?;
        let text = found?;
        if tainted {
            self.taint_events += 1;
        }
        let Some(registration) = self.registration(name).filter(|r| !r.syntax.is_universal()) else { return Some(text) };
        if !self.spend(registration.syntax.match_cost(&text)) {
            return None;
        }
        match self.measure(|cx, color| registration.syntax.compute(&text, cx, Some(color))) {
            Some(Ok(Some(computed))) if *computed != *text => Some(computed.into()),
            Some(Ok(_)) => Some(text),
            _ => None,
        }
    }

    fn substituted(&mut self, value: &CustomValue) -> Option<String> {
        if self.needs.is_some() {
            return None;
        }
        let depth = self.within;
        let text = self.separately(|sub| {
            let keeps = std::mem::replace(&mut sub.keeps_style_queries, false);
            let text = sub.walk_text(&value.css, depth);
            sub.keeps_style_queries = keeps;
            text
        });
        self.with_random_keys(text.ok()??).ok()
    }

    fn registration(&self, name: &Name) -> Option<Arc<Registration>> {
        self.registration_seen(name)
    }

    fn initial(&mut self, name: &Name) -> Option<Arc<str>> {
        if !self.running.is_a_call() {
            return self.registration_seen(name).and_then(|r| r.initial.clone());
        }
        let (found, tainted) = self.parameter(name).ok()?;
        if tainted {
            self.taint_events += 1;
        }
        found
    }

    fn parent_value(&mut self, name: &Name) -> Option<Arc<str>> {
        let (found, tainted) = self.inherited_variable(name, self.at).ok()?;
        if tainted {
            self.taint_events += 1;
        }
        found
    }

    fn measure<T>(&mut self, then: impl FnOnce(&Context, &AbsoluteColor) -> T) -> Option<T> {
        let measure = self.measure?;
        let (mut then, mut result) = (Some(then), None);
        measure(&mut |cx, color| result = then.take().map(|then| then(cx, color)));
        result
    }
}
