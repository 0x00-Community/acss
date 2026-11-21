use cssparser::Parser;

use super::calc::{Leaf, Node, Unit, compute_length_sum, parse_length_sum, simplify, write_sum};
use super::{Context, PResult, ToCss, invalid};
use crate::limits;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SizeKeyword {
    Auto,
    MinContent,
    MaxContent,
    FitContent,
    Stretch,
    Content,
}

impl SizeKeyword {
    pub fn name(self) -> &'static str {
        match self {
            SizeKeyword::Auto => "auto",
            SizeKeyword::MinContent => "min-content",
            SizeKeyword::MaxContent => "max-content",
            SizeKeyword::FitContent => "fit-content",
            SizeKeyword::Stretch => "stretch",
            SizeKeyword::Content => "content",
        }
    }

    fn from_name(name: &str, keywords: Keywords) -> Option<SizeKeyword> {
        let keyword =
            [SizeKeyword::Auto, SizeKeyword::MinContent, SizeKeyword::MaxContent, SizeKeyword::FitContent, SizeKeyword::Stretch, SizeKeyword::Content]
                .into_iter()
                .find(|k| name.eq_ignore_ascii_case(k.name()))?;
        match keyword {
            SizeKeyword::Auto if !keywords.auto => None,
            SizeKeyword::Content if !keywords.content => None,
            k => Some(k),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Keywords {
    pub auto: bool,
    pub content: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Basis {
    Keyword(SizeKeyword),
    FitContentFn(Node),
    Sum(Node),
    Nested(Box<CalcSize>),
    Any,
}

#[derive(Clone, PartialEq, Debug)]
pub struct CalcSize {
    pub basis: Basis,
    pub calculation: Node,
}

pub fn parse(input: &mut Parser, keywords: Keywords) -> PResult<CalcSize> {
    input.expect_function_matching("calc-size")?;
    input.parse_nested_block(|i| arguments(i, keywords, 1))
}

fn arguments(input: &mut Parser, keywords: Keywords, depth: u8) -> PResult<CalcSize> {
    let basis = basis(input, keywords, depth)?;
    input.expect_comma()?;
    let calculation = parse_length_sum(input, basis != Basis::Any)?;
    input.expect_exhausted()?;
    Ok(CalcSize { basis, calculation })
}

fn basis(input: &mut Parser, keywords: Keywords, depth: u8) -> PResult<Basis> {
    if input.try_parse(|i| i.expect_ident_matching("any")).is_ok() {
        return Ok(Basis::Any);
    }
    if let Ok(keyword) = input.try_parse(|i| -> PResult<SizeKeyword> {
        let ident = i.expect_ident()?.clone();
        SizeKeyword::from_name(&ident, keywords).ok_or_else(|| cssparser::ParseError::custom(()))
    }) {
        return Ok(Basis::Keyword(keyword));
    }
    if input.try_parse(|i| i.expect_function_matching("calc-size")).is_ok() {
        if depth >= limits::CALC_SIZE_NESTING {
            return invalid();
        }
        return Ok(Basis::Nested(Box::new(input.parse_nested_block(|i| arguments(i, keywords, depth + 1))?)));
    }
    if input.try_parse(|i| i.expect_function_matching("fit-content")).is_ok() {
        return Ok(Basis::FitContentFn(input.parse_nested_block(|i| {
            let limit = parse_length_sum(i, false)?;
            i.expect_exhausted()?;
            Ok(limit)
        })?));
    }
    Ok(Basis::Sum(parse_length_sum(input, false)?))
}

impl ToCss for Basis {
    fn to_css(&self, dest: &mut String) {
        match self {
            Basis::Keyword(k) => dest.push_str(k.name()),
            Basis::FitContentFn(limit) => {
                dest.push_str("fit-content(");
                write_sum(limit, dest);
                dest.push(')');
            }
            Basis::Sum(sum) => write_sum(sum, dest),
            Basis::Nested(inner) => inner.to_css(dest),
            Basis::Any => dest.push_str("any"),
        }
    }
}

impl ToCss for CalcSize {
    fn to_css(&self, dest: &mut String) {
        dest.push_str("calc-size(");
        self.basis.to_css(dest);
        dest.push_str(", ");
        write_sum(&self.calculation, dest);
        dest.push(')');
    }
}

impl CalcSize {
    pub fn keyword(keyword: SizeKeyword) -> CalcSize {
        CalcSize { basis: Basis::Keyword(keyword), calculation: Node::Size }
    }

    pub fn any(sum: Node) -> CalcSize {
        CalcSize { basis: Basis::Any, calculation: sum }
    }

    pub fn compute(&self, cx: &Context) -> CalcSize {
        let basis = match &self.basis {
            Basis::Keyword(k) => Basis::Keyword(*k),
            Basis::FitContentFn(limit) => Basis::FitContentFn(compute_length_sum(limit, cx)),
            Basis::Sum(sum) => Basis::Sum(compute_length_sum(sum, cx)),
            Basis::Nested(inner) => Basis::Nested(Box::new(inner.compute(cx))),
            Basis::Any => Basis::Any,
        };
        CalcSize { basis, calculation: compute_length_sum(&self.calculation, cx) }
    }

    pub fn resolve(&self, keyword_size: &dyn Fn(&Basis) -> Option<f32>, percent_basis: Option<f32>) -> Option<f32> {
        let size = match &self.basis {
            Basis::Any => 0.0,
            Basis::Nested(inner) => inner.resolve(keyword_size, percent_basis)?,
            Basis::Sum(sum) => evaluate(sum, 0.0, percent_basis)?,
            Basis::Keyword(_) | Basis::FitContentFn(_) => keyword_size(&self.basis)?,
        };
        evaluate(&self.calculation, size, Some(percent_basis.unwrap_or(0.0)))
    }

    pub fn size_free(&self) -> Option<Node> {
        let prepared = self.prepared()?;
        let calculation = match &prepared.basis {
            Basis::Sum(basis) => substitute(&prepared.calculation, basis)?,
            Basis::Keyword(_) | Basis::FitContentFn(_) | Basis::Nested(_) | Basis::Any => prepared.calculation,
        };
        let folded = simplify(drop_zero_sizes(&calculation), &|l| l);
        let (_, _, sizes) = measure(&folded);
        (sizes == 0).then_some(folded)
    }

    pub(crate) fn prepared(&self) -> Option<CalcSize> {
        let (basis, calculation) = match &self.basis {
            Basis::Nested(inner) => {
                let inner = inner.prepared()?;
                (inner.basis, substitute(&self.calculation, &inner.calculation)?)
            }
            Basis::Sum(sum) if has_percent(sum) => {
                (Basis::Sum(Node::Leaf(Leaf { value: 100.0, unit: Unit::Percent })), substitute(&self.calculation, &depercentify(sum))?)
            }
            Basis::Sum(sum) => (Basis::Any, substitute(&self.calculation, sum)?),
            other => (other.clone(), self.calculation.clone()),
        };
        Some(CalcSize { basis, calculation: simplify(calculation, &|l| l) })
    }
}

pub(crate) fn measure(node: &Node) -> (usize, usize, usize) {
    let (mut count, mut depth, mut sizes) = (0usize, 0usize, 0usize);
    let mut stack = vec![(node, 1usize)];
    while let Some((n, level)) = stack.pop() {
        count = count.saturating_add(1);
        depth = depth.max(level);
        if count > limits::CALC_NODES || depth > limits::CALC_SIZE_DEPTH {
            return (count, depth, sizes);
        }
        match n {
            Node::Sum(items) | Node::Product(items) | Node::Func(_, items) => stack.extend(items.iter().map(|c| (c, level + 1))),
            Node::Negate(c) | Node::Invert(c) => stack.push((c, level + 1)),
            Node::Size => sizes = sizes.saturating_add(1),
            Node::Random(r) => stack.extend(r.children().map(|c| (c, level + 1))),
            Node::Leaf(_) | Node::NoneArg | Node::Channel(_) => {}
        }
    }
    (count, depth, sizes)
}

pub(crate) fn within_limits(node: &Node) -> bool {
    let (count, depth, _) = measure(node);
    count <= limits::CALC_NODES && depth <= limits::CALC_SIZE_DEPTH
}

fn drop_zero_sizes(node: &Node) -> Node {
    let each = |items: &[Node]| items.iter().map(drop_zero_sizes).collect();
    match node {
        Node::Product(items) if items.iter().any(is_zero_number) && items.iter().all(finite_factor) => Node::Leaf(Leaf { value: 0.0, unit: Unit::Px }),
        Node::Sum(items) => Node::Sum(each(items)),
        Node::Product(items) => Node::Product(each(items)),
        Node::Negate(n) => Node::Negate(Box::new(drop_zero_sizes(n))),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size | Node::Invert(_) | Node::Func(..) | Node::Random(_) => node.clone(),
    }
}

fn is_zero_number(node: &Node) -> bool {
    matches!(node, Node::Leaf(Leaf { value, unit: Unit::Number }) if *value == 0.0)
}

fn finite_factor(node: &Node) -> bool {
    match node {
        Node::Leaf(l) => l.value.is_finite(),
        Node::Size => true,
        Node::Negate(n) => finite_factor(n),
        Node::Product(items) | Node::Sum(items) => items.iter().all(finite_factor),
        Node::Invert(_) | Node::Func(..) | Node::Random(_) | Node::NoneArg | Node::Channel(_) => false,
    }
}

fn substitute(node: &Node, value: &Node) -> Option<Node> {
    let (count, depth, sizes) = measure(node);
    let (value_count, value_depth, _) = measure(value);
    let total = sizes.checked_mul(value_count)?.checked_add(count)?;
    if total > limits::CALC_NODES || depth.saturating_add(value_depth) > limits::CALC_SIZE_DEPTH {
        return None;
    }
    Some(replace_size(node, value))
}

fn replace_size(node: &Node, value: &Node) -> Node {
    let each = |items: &[Node]| items.iter().map(|n| replace_size(n, value)).collect();
    match node {
        Node::Size => value.clone(),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) => node.clone(),
        Node::Sum(items) => Node::Sum(each(items)),
        Node::Product(items) => Node::Product(each(items)),
        Node::Negate(n) => Node::Negate(Box::new(replace_size(n, value))),
        Node::Invert(n) => Node::Invert(Box::new(replace_size(n, value))),
        Node::Func(f, args) => Node::Func(*f, each(args)),
        Node::Random(r) => Node::Random(Box::new(r.map(&|n| replace_size(n, value)))),
    }
}

fn has_percent(node: &Node) -> bool {
    match node {
        Node::Leaf(l) => l.unit == Unit::Percent,
        Node::Sum(items) | Node::Product(items) | Node::Func(_, items) => items.iter().any(has_percent),
        Node::Negate(n) | Node::Invert(n) => has_percent(n),
        Node::Random(r) => r.any(&has_percent),
        Node::NoneArg | Node::Channel(_) | Node::Size => false,
    }
}

fn depercentify(node: &Node) -> Node {
    let each = |items: &[Node]| items.iter().map(depercentify).collect();
    match node {
        Node::Leaf(l) if l.unit == Unit::Percent => Node::Product(vec![Node::Size, Node::Leaf(Leaf::number(l.value / 100.0))]),
        Node::Leaf(_) | Node::NoneArg | Node::Channel(_) | Node::Size => node.clone(),
        Node::Sum(items) => Node::Sum(each(items)),
        Node::Product(items) => Node::Product(each(items)),
        Node::Negate(n) => Node::Negate(Box::new(depercentify(n))),
        Node::Invert(n) => Node::Invert(Box::new(depercentify(n))),
        Node::Func(f, args) => Node::Func(*f, each(args)),
        Node::Random(r) => Node::Random(Box::new(r.map(&depercentify))),
    }
}

fn evaluate(node: &Node, size: f32, percent_basis: Option<f32>) -> Option<f32> {
    if has_percent(node) && percent_basis.is_none() {
        return None;
    }
    let basis = percent_basis.unwrap_or(0.0);
    let resolved = simplify(replace_size(node, &Node::Leaf(Leaf { value: size, unit: Unit::Px })), &|l| {
        if l.unit == Unit::Percent { Leaf { value: basis * l.value / 100.0, unit: Unit::Px } } else { l }
    });
    match resolved {
        Node::Leaf(Leaf { value, unit: Unit::Px }) if value.is_finite() => Some(value),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str, keywords: Keywords) -> Option<String> {
        let mut p = Parser::new(text);
        p.parse_entirely(|i| parse(i, keywords)).ok().map(|c| c.css())
    }

    const WIDTH: Keywords = Keywords { auto: true, content: false };

    #[test]
    fn parses_and_serialises_per_spec() {
        assert_eq!(parsed("calc-size(auto, size)", WIDTH).as_deref(), Some("calc-size(auto, size)"));
        assert_eq!(parsed("calc-size(min-content, size * 2)", WIDTH).as_deref(), Some("calc-size(min-content, 2 * size)"));
        assert_eq!(parsed("calc-size(fit-content, 30px + size / 2)", WIDTH).as_deref(), Some("calc-size(fit-content, 30px + (0.5 * size))"));
        assert_eq!(parsed("calc-size(any, 50px + 30%)", WIDTH).as_deref(), Some("calc-size(any, 30% + 50px)"));
        assert_eq!(parsed("calc-size(calc-size(2in, 30px), 25em)", WIDTH).as_deref(), Some("calc-size(calc-size(192px, 30px), 25em)"));
        assert_eq!(parsed("calc-size(any, size)", WIDTH), None);
        assert_eq!(parsed("calc-size(auto, size)", Keywords { auto: false, content: false }), None);
        assert_eq!(parsed("calc-size(content, size)", WIDTH), None);
        assert_eq!(parsed("calc-size(0, 0px)", WIDTH), None);
        assert_eq!(parsed("calc-size(any, calc-size(any, 10px))", WIDTH), None);
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = |n: usize| (1..n).fold("calc-size(auto, size)".to_owned(), |inner, _| format!("calc-size({inner}, size)"));
        assert!(parsed(&deep(usize::from(limits::CALC_SIZE_NESTING)), WIDTH).is_some());
        assert_eq!(parsed(&deep(usize::from(limits::CALC_SIZE_NESTING) + 1), WIDTH), None);
    }

    #[test]
    fn substitution_is_bounded() {
        let mut calc = CalcSize::keyword(SizeKeyword::Auto);
        let wide = Node::Sum(vec![Node::Size; 64]);
        for _ in 0..4 {
            calc = CalcSize { basis: Basis::Nested(Box::new(calc)), calculation: wide.clone() };
        }
        assert!(calc.prepared().is_none());
    }

    #[test]
    fn resolves_against_the_basis_size() {
        let calc = CalcSize {
            basis: Basis::Keyword(SizeKeyword::Auto),
            calculation: Node::Sum(vec![Node::Leaf(Leaf { value: 10.0, unit: Unit::Percent }), Node::Product(vec![Node::Leaf(Leaf::number(0.5)), Node::Size])]),
        };
        assert_eq!(calc.resolve(&|_| Some(200.0), Some(300.0)), Some(130.0));
        assert_eq!(calc.resolve(&|_| Some(200.0), None), Some(100.0));
    }
    #[test]
    fn size_free_calculations_become_lengths() {
        use crate::values::calc::ComputedLp;
        let free = |text: &str| {
            let mut p = Parser::new(text);
            let calc = p.parse_entirely(|i| parse(i, WIDTH)).ok()?;
            calc.size_free().map(ComputedLp::from_node)
        };
        assert_eq!(free("calc-size(auto, 10px + (0 * size))"), Some(ComputedLp::Px(10.0)));
        assert_eq!(free("calc-size(fit-content, (size * 0) + (0 * size))"), Some(ComputedLp::Px(0.0)));
        assert_eq!(free("calc-size(any, 20px)"), Some(ComputedLp::Px(20.0)));
        assert_eq!(free("calc-size(50%, size * 0.5)"), Some(ComputedLp::Percent(25.0)));
        assert_eq!(free("calc-size(calc-size(any, 40px), size * 0.5)"), Some(ComputedLp::Px(20.0)));
        assert_eq!(free("calc-size(auto, 10px + (0.5 * size))"), None);
        assert_eq!(free("calc-size(auto, size)"), None);
        assert_eq!(free("calc-size(auto, max(size, 10px) * 0)"), None);
    }
}
