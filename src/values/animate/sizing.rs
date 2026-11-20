use super::{AnimateContext, Animation, Lerp, NotAnimatable, Procedure};
use crate::values::calc::{ComputedLp, Leaf, Node, Unit, simplify};
use crate::values::calc_size::{Basis, CalcSize, SizeKeyword, within_limits};
use crate::values::flex::FlexBasisOf;
use crate::values::length::{ComputedSize, SizeOf};

fn lp_node(lp: &ComputedLp) -> Node {
    match lp {
        ComputedLp::Px(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Px }),
        ComputedLp::Percent(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Percent }),
        ComputedLp::Mixed { px, percent, .. } => {
            Node::Sum(vec![Node::Leaf(Leaf { value: *percent, unit: Unit::Percent }), Node::Leaf(Leaf { value: *px, unit: Unit::Px })])
        }
        ComputedLp::Tree(node, _) => (**node).clone(),
    }
}

fn keyword(size: &ComputedSize) -> Option<CalcSize> {
    let keyword = match size {
        SizeOf::Auto => SizeKeyword::Auto,
        SizeOf::MinContent => SizeKeyword::MinContent,
        SizeOf::MaxContent => SizeKeyword::MaxContent,
        SizeOf::FitContent => SizeKeyword::FitContent,
        SizeOf::Stretch => SizeKeyword::Stretch,
        SizeOf::FitContentFn(limit) => return Some(CalcSize { basis: Basis::FitContentFn(lp_node(limit)), calculation: Node::Size }),
        SizeOf::None | SizeOf::Lp(_) | SizeOf::CalcSize(_) => return None,
    };
    Some(CalcSize::keyword(keyword))
}

fn upgraded(size: &ComputedSize) -> Option<CalcSize> {
    match size {
        SizeOf::CalcSize(calc) => Some((**calc).clone()),
        SizeOf::Lp(lp) => Some(CalcSize::any(lp_node(lp))),
        other => keyword(other),
    }
}

fn upgrades(a: &ComputedSize, b: &ComputedSize, cx: &AnimateContext) -> bool {
    let calc = |s: &ComputedSize| matches!(s, SizeOf::CalcSize(_));
    let length = |s: &ComputedSize| matches!(s, SizeOf::Lp(_));
    calc(a) || calc(b) || (cx.keywords && ((keyword(a).is_some() && length(b)) || (length(a) && keyword(b).is_some())))
}

pub(crate) fn combine(a: &CalcSize, b: &CalcSize, procedure: Procedure) -> Animation<CalcSize> {
    let (a, b) = (a.prepared().ok_or(NotAnimatable)?, b.prepared().ok_or(NotAnimatable)?);
    let basis = match (a.basis, b.basis) {
        (x, y) if x == y => x,
        (Basis::Any, y) => y,
        (x, Basis::Any) => x,
        _ => return Err(NotAnimatable),
    };
    let calculation = match procedure {
        Procedure::Interpolate { progress } => Node::Sum(vec![
            Node::Product(vec![a.calculation, Node::Leaf(Leaf::number((1.0 - progress) as f32))]),
            Node::Product(vec![b.calculation, Node::Leaf(Leaf::number(progress as f32))]),
        ]),
        Procedure::Add | Procedure::Accumulate { .. } => Node::Sum(vec![a.calculation, b.calculation]),
    };
    if !within_limits(&calculation) {
        return Err(NotAnimatable);
    }
    Ok(CalcSize { basis, calculation: simplify(calculation, &|l| l) })
}

impl Lerp for ComputedSize {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        match (self, other) {
            (SizeOf::Lp(a), SizeOf::Lp(b)) => Ok(SizeOf::Lp(a.lerp(b, procedure, cx)?)),
            (SizeOf::FitContentFn(a), SizeOf::FitContentFn(b)) => Ok(SizeOf::FitContentFn(a.lerp(b, procedure, cx)?)),
            (SizeOf::Auto, SizeOf::Auto)
            | (SizeOf::None, SizeOf::None)
            | (SizeOf::MinContent, SizeOf::MinContent)
            | (SizeOf::MaxContent, SizeOf::MaxContent)
            | (SizeOf::FitContent, SizeOf::FitContent)
            | (SizeOf::Stretch, SizeOf::Stretch) => Ok(self.clone()),
            _ if upgrades(self, other, cx) => {
                let (a, b) = (upgraded(self).ok_or(NotAnimatable)?, upgraded(other).ok_or(NotAnimatable)?);
                Ok(SizeOf::CalcSize(Box::new(combine(&a, &b, procedure)?)))
            }
            _ => Err(NotAnimatable),
        }
    }
}

impl Lerp for FlexBasisOf<ComputedSize> {
    fn lerp(&self, other: &Self, procedure: Procedure, cx: &AnimateContext) -> Animation<Self> {
        let content = || SizeOf::CalcSize(Box::new(CalcSize::keyword(SizeKeyword::Content)));
        let joins = |size: &ComputedSize| matches!(size, SizeOf::CalcSize(_)) || (cx.keywords && matches!(size, SizeOf::Lp(_)));
        match (self, other) {
            (FlexBasisOf::Content, FlexBasisOf::Content) => Ok(FlexBasisOf::Content),
            (FlexBasisOf::Size(a), FlexBasisOf::Size(b)) => Ok(FlexBasisOf::Size(a.lerp(b, procedure, cx)?)),
            (FlexBasisOf::Content, FlexBasisOf::Size(b)) if joins(b) => Ok(FlexBasisOf::Size(content().lerp(b, procedure, cx)?)),
            (FlexBasisOf::Size(a), FlexBasisOf::Content) if joins(a) => Ok(FlexBasisOf::Size(a.lerp(&content(), procedure, cx)?)),
            _ => Err(NotAnimatable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Device;
    use crate::values::ToCss;

    fn px(v: f32) -> ComputedSize {
        SizeOf::Lp(ComputedLp::Px(v))
    }

    fn half(a: &ComputedSize, b: &ComputedSize, keywords: bool) -> Option<String> {
        let device = Device::default();
        let cx = AnimateContext::new(&device).allowing_keywords(keywords);
        a.lerp(b, Procedure::Interpolate { progress: 0.5 }, &cx).ok().map(|v| v.css())
    }

    #[test]
    fn keywords_need_allow_keywords_against_lengths() {
        assert_eq!(half(&SizeOf::Auto, &px(20.0), false), None);
        assert_eq!(half(&SizeOf::Auto, &px(20.0), true).as_deref(), Some("calc-size(auto, 10px + (0.5 * size))"));
        assert_eq!(half(&SizeOf::Auto, &SizeOf::MinContent, true), None);
        assert_eq!(half(&SizeOf::None, &px(20.0), true), None);
    }

    #[test]
    fn calc_size_always_meets_keywords_and_lengths() {
        let any = SizeOf::CalcSize(Box::new(CalcSize::any(Node::Leaf(Leaf { value: 40.0, unit: Unit::Px }))));
        assert_eq!(half(&SizeOf::MaxContent, &any, false).as_deref(), Some("calc-size(max-content, 20px + (0.5 * size))"));
        assert_eq!(half(&px(0.0), &any, false).as_deref(), Some("calc-size(any, 20px)"));
    }

    #[test]
    fn percentage_bases_become_one_hundred_percent() {
        let half_width = CalcSize { basis: Basis::Sum(Node::Leaf(Leaf { value: 50.0, unit: Unit::Percent })), calculation: Node::Size };
        let any = CalcSize::any(Node::Leaf(Leaf { value: 0.0, unit: Unit::Px }));
        let mixed = combine(&half_width, &any, Procedure::Interpolate { progress: 0.5 }).map(|c| c.css());
        assert_eq!(mixed.as_deref(), Ok("calc-size(100%, 0px + (0.25 * size))"));
        let fixed = CalcSize { basis: Basis::Keyword(SizeKeyword::FitContent), calculation: Node::Size };
        assert!(combine(&half_width, &fixed, Procedure::Interpolate { progress: 0.5 }).is_err());
    }

    #[test]
    fn flex_basis_content_joins_calc_size() {
        let device = Device::default();
        let cx = AnimateContext::new(&device).allowing_keywords(true);
        let progress = Procedure::Interpolate { progress: 0.5 };
        let to = FlexBasisOf::Size(px(20.0));
        let out = FlexBasisOf::Content.lerp(&to, progress, &cx).map(|v| v.css());
        assert_eq!(out.as_deref(), Ok("calc-size(content, 10px + (0.5 * size))"));
        assert!(FlexBasisOf::Content.lerp(&to, progress, &AnimateContext::new(&device)).is_err());
    }
}
