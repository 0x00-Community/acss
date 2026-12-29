use std::sync::Arc;

use cssparser::{Parser, Token};

use super::{AnimateContext, Animated, Animation, Bound, Lerp, NotAnimatable, Procedure, number};
use crate::limits;
use crate::properties::custom::Name;
use crate::properties::registry::{Component, Kind, Multiplier, Registration, Syntax, Term};
use crate::style::ComputedStyle;
use crate::values::calc::ComputedLp;
use crate::values::color::AbsoluteColor;
use crate::values::length::{LengthPercentage, Range};
use crate::values::number::{IntegerOrCalc, NumberOrCalc};
use crate::values::transform::ComputedTransform;
use crate::values::{Color, Context, PResult, Parse, ToComputed, ToCss, Transform, invalid, write_number};

#[derive(Clone, PartialEq, Debug)]
enum Item {
    Lp(ComputedLp),
    Number(f32),
    Integer(i32),
    Percentage(f32),
    Dimension(f32, &'static str),
    Color(AbsoluteColor),
    Function(ComputedTransform),
    Transforms(ComputedTransform),
}

fn dimension(input: &mut Parser, unit: &'static str) -> PResult<Item> {
    match input.next()?.clone() {
        Token::Dimension { value, unit: ref u, .. } if u.eq_ignore_ascii_case(unit) => Ok(Item::Dimension(value, unit)),
        _ => invalid(),
    }
}

fn item(input: &mut Parser, kind: Kind, cx: &Context, color: &AbsoluteColor) -> PResult<Item> {
    match kind {
        Kind::Length => Ok(Item::Lp(LengthPercentage::parse_with(input, Range::All, false)?.compute(cx, Range::All))),
        Kind::LengthPercentage => Ok(Item::Lp(LengthPercentage::parse_with(input, Range::All, true)?.compute(cx, Range::All))),
        Kind::Number => Ok(Item::Number(NumberOrCalc::parse_with(input, crate::values::calc::Accept::Number)?.compute(cx))),
        Kind::Integer => Ok(Item::Integer(IntegerOrCalc::parse(input)?.compute(cx))),
        Kind::Percentage => match input.next()?.clone() {
            Token::Percentage { unit_value, .. } => Ok(Item::Percentage(unit_value * 100.0)),
            _ => invalid(),
        },
        Kind::Angle => dimension(input, "deg"),
        Kind::Time => dimension(input, "s"),
        Kind::Resolution => dimension(input, "dppx"),
        Kind::Color => Ok(Item::Color(Color::parse(input)?.to_computed(cx).resolve(color))),
        Kind::TransformFunction => Ok(Item::Function(Transform::parse_one(input)?.to_computed(cx))),
        Kind::TransformList => Ok(Item::Transforms(Transform::parse_list(input)?.to_computed(cx))),
        Kind::Image | Kind::Url | Kind::CustomIdent | Kind::String => invalid(),
    }
}

fn items(input: &mut Parser, component: &Component, kind: Kind, cx: &Context, color: &AbsoluteColor) -> PResult<Vec<Item>> {
    match component.multiplier {
        Multiplier::One => Ok(vec![item(input, kind, cx, color)?]),
        Multiplier::Space => {
            let mut list = vec![item(input, kind, cx, color)?];
            while !input.is_exhausted() {
                list.push(item(input, kind, cx, color)?);
            }
            Ok(list)
        }
        Multiplier::Comma => Ok(input.parse_comma_separated(|i| item(i, kind, cx, color))?),
    }
}

fn matches_component(text: &str, component: &Component) -> bool {
    Syntax::Components(vec![component.clone()]).matches(text)
}

fn parsed<'a>(text: &str, components: &'a [Component], cx: &Context, color: &AbsoluteColor) -> Animation<(&'a Component, Vec<Item>)> {
    let component = components.iter().find(|c| matches_component(text, c)).ok_or(NotAnimatable)?;
    let Term::Type(kind) = component.term else { return Err(NotAnimatable) };
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    let list = parser.parse_entirely(|i| items(i, component, kind, cx, color)).map_err(|_| NotAnimatable)?;
    Ok((component, list))
}

fn combine(a: &Item, b: &Item, procedure: Procedure, cx: &AnimateContext) -> Animation<Item> {
    let free = cx.with(Bound::All);
    Ok(match (a, b) {
        (Item::Lp(x), Item::Lp(y)) => Item::Lp(x.lerp(y, procedure, &free)?),
        (Item::Number(x), Item::Number(y)) => Item::Number(number(*x, *y, procedure, &free)?),
        (Item::Integer(x), Item::Integer(y)) => Item::Integer(x.lerp(y, procedure, &free)?),
        (Item::Percentage(x), Item::Percentage(y)) => Item::Percentage(number(*x, *y, procedure, &free)?),
        (Item::Dimension(x, u), Item::Dimension(y, v)) if u == v => {
            let bound = if *u == "dppx" { Bound::NonNegative } else { Bound::All };
            Item::Dimension(number(*x, *y, procedure, &cx.with(bound))?, u)
        }
        (Item::Color(x), Item::Color(y)) => Item::Color(x.lerp(y, procedure, cx)?),
        (Item::Function(x), Item::Function(y)) => {
            let within = if matches!(procedure, Procedure::Add) { Procedure::Accumulate { count: 1 } } else { procedure };
            Item::Function(Transform::animate(x, y, within, cx)?)
        }
        (Item::Transforms(x), Item::Transforms(y)) => Item::Transforms(Transform::animate(x, y, procedure, cx)?),
        _ => return Err(NotAnimatable),
    })
}

fn write(item: &Item, out: &mut String) {
    match item {
        Item::Lp(l) => l.to_css(out),
        Item::Number(v) => write_number(out, *v),
        Item::Integer(v) => out.push_str(&v.to_string()),
        Item::Percentage(v) => {
            write_number(out, *v);
            out.push('%');
        }
        Item::Dimension(v, unit) => {
            write_number(out, *v);
            out.push_str(unit);
        }
        Item::Color(c) => c.write(out),
        Item::Function(t) | Item::Transforms(t) => t.to_css(out),
    }
}

pub(crate) fn animate(
    registration: Option<&Registration>,
    a: Option<&str>,
    b: Option<&str>,
    color: &AbsoluteColor,
    procedure: Procedure,
    cx: &AnimateContext,
) -> Animation<Arc<str>> {
    let (Some(syntax), Some(a), Some(b)) = (registration.map(|r| &r.syntax), a, b) else { return Err(NotAnimatable) };
    let Syntax::Components(components) = syntax else { return Err(NotAnimatable) };
    if syntax.match_cost(a).saturating_add(syntax.match_cost(b)) > limits::VAR_ELEMENT {
        return Err(NotAnimatable);
    }
    let root = crate::style::root_context(cx.device);
    let (from, x) = parsed(a, components, &root, color)?;
    let (to, y) = parsed(b, components, &root, color)?;
    if from != to || x.len() != y.len() {
        return Err(NotAnimatable);
    }
    let combined: Animation<Vec<Item>> = x.iter().zip(&y).map(|(p, q)| combine(p, q, procedure, cx)).collect();
    let separator = if from.multiplier == Multiplier::Comma { ", " } else { " " };
    let mut out = String::new();
    for (i, item) in combined?.iter().enumerate() {
        if i > 0 {
            out.push_str(separator);
        }
        write(item, &mut out);
        if out.len() > limits::VAR_VALUE {
            return Err(NotAnimatable);
        }
    }
    Ok(Arc::from(out))
}

pub(crate) fn set(style: &mut ComputedStyle, name: &Name, value: Option<Arc<str>>, tainted: bool) {
    if tainted {
        Arc::make_mut(style.custom_taint.get_or_insert_with(Default::default)).insert(name.clone());
    } else if let Some(taint) = style.custom_taint.as_mut().filter(|t| t.contains(name)) {
        Arc::make_mut(taint).remove(name);
        style.custom_taint = style.custom_taint.take().filter(|t| !t.is_empty());
    }
    let own = style.registry.as_ref().and_then(|r| r.get(name)).is_some_and(|r| !r.inherits);
    let map = if own { Arc::make_mut(style.custom_own.get_or_insert_with(Default::default)) } else { Arc::make_mut(&mut style.custom) };
    map.insert(name.clone(), value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;

    fn run(syntax: &str, initial: &str, a: &str, b: &str, procedure: Procedure) -> Option<String> {
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        let registration = Registration::new(syntax, false, Some(initial)).ok()?;
        animate(Some(&registration), Some(a), Some(b), &AbsoluteColor::BLACK, procedure, &cx).ok().map(|v| v.to_string())
    }

    const HALF: Procedure = Procedure::Interpolate { progress: 0.5 };

    #[test]
    fn registered_types_interpolate() {
        assert_eq!(run("<length>", "0px", "10px", "20px", HALF).as_deref(), Some("15px"));
        assert_eq!(run("<length-percentage>", "0px", "10px", "20%", HALF).as_deref(), Some("calc(10% + 5px)"));
        assert_eq!(run("<number>", "0", "1", "2", Procedure::Interpolate { progress: 2.0 }).as_deref(), Some("3"));
        assert_eq!(run("<integer>", "0", "1", "2", HALF).as_deref(), Some("2"));
        assert_eq!(run("<percentage>", "0%", "10%", "20%", HALF).as_deref(), Some("15%"));
        assert_eq!(run("<angle>", "0deg", "10deg", "20deg", HALF).as_deref(), Some("15deg"));
        assert_eq!(run("<time>", "0s", "1s", "2s", HALF).as_deref(), Some("1.5s"));
        assert_eq!(run("<resolution>", "1dppx", "1dppx", "2dppx", Procedure::Interpolate { progress: -3.0 }).as_deref(), Some("0dppx"));
        assert_eq!(run("<color>", "red", "rgb(0, 0, 0)", "rgb(200, 100, 0)", HALF).as_deref(), Some("rgb(100, 50, 0)"));
        assert_eq!(run("<length>", "0px", "1px", "2px", Procedure::Add).as_deref(), Some("3px"));
    }

    #[test]
    fn transforms_interpolate_as_functions_and_as_lists() {
        let functions = |a, b, how| run("<transform-function>#", "scale(1)", a, b, how);
        assert_eq!(functions("translateX(100px), scale(2)", "translateX(200px), scale(4)", HALF).as_deref(), Some("translateX(150px), scale(3)"));
        assert_eq!(functions("translateX(100px)", "translateX(200px)", Procedure::Add).as_deref(), Some("translateX(300px)"));
        assert_eq!(functions("translateX(1px)", "translateX(1px), scale(2)", HALF), None);
        let list = |a, b, how| run("<transform-list>", "scale(1)", a, b, how);
        assert_eq!(list("translateY(100px) scale(2)", "translateY(200px) scale(4)", HALF).as_deref(), Some("translateY(150px) scale(3)"));
        assert_eq!(list("translateX(100px)", "translateX(200px)", Procedure::Add).as_deref(), Some("translateX(100px) translateX(200px)"));
    }

    #[test]
    fn lists_go_itemwise_only_when_lengths_match() {
        assert_eq!(run("<length>+", "0px", "0px 10px", "10px 20px", HALF).as_deref(), Some("5px 15px"));
        assert_eq!(run("<number>#", "0", "0, 10", "10, 20", HALF).as_deref(), Some("5, 15"));
        assert_eq!(run("<length>+", "0px", "0px 10px", "10px", HALF), None);
    }

    #[test]
    fn discrete_cases() {
        assert_eq!(run("<length> | <number>", "0", "10px", "2", HALF), None);
        assert_eq!(run("foo | <length>", "foo", "foo", "1px", HALF), None);
        assert_eq!(run("<custom-ident>", "a", "a", "b", HALF), None);
        assert_eq!(run("<transform-function> | <number>", "1", "scale(1)", "2", HALF), None);
        let device = Device::default();
        let cx = AnimateContext::new(&device);
        assert_eq!(animate(None, Some("1px"), Some("2px"), &AbsoluteColor::BLACK, HALF, &cx), Err(NotAnimatable));
        let universal = Registration::new("*", true, None).unwrap();
        assert_eq!(animate(Some(&universal), Some("1px"), Some("2px"), &AbsoluteColor::BLACK, HALF, &cx), Err(NotAnimatable));
    }
}
