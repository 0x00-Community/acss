use std::sync::Arc;

use super::running::MovingCustom;
use super::{AnimationLayer, Around, Engine, Host};
use crate::animation::{Composite, Driver, Keyframe, Sample};
use crate::cascade::Animated;
use crate::properties::custom::Name;
use crate::properties::{Animation, DeclarationBlock, LonghandId, LonghandSet, PropertyId};
use crate::style::ComputedStyle;
use crate::tree::NodeId;
use crate::values::animate::{AnimateContext, Procedure, custom};
use crate::values::animation::Composition;

impl Engine {
    pub fn sample_animation(&mut self, host: &impl Host, node: NodeId, sample: &Sample, read: &str) -> Option<String> {
        self.sample_animation_style(host, node, sample)?.value(read)
    }

    pub fn sample_animation_style(&mut self, host: &impl Host, node: NodeId, sample: &Sample) -> Option<Arc<ComputedStyle>> {
        self.restyle(host);
        let base = self.tree.get(node)?.style.clone()?;
        let (longhands, custom): (Vec<LonghandId>, _) = match PropertyId::parse(&sample.property)? {
            PropertyId::Longhand(id) => (vec![id], None),
            PropertyId::Shorthand(id) => (id.longhands().to_vec(), None),
            PropertyId::Custom(name) => (Vec::new(), Some(name)),
        };
        let from = self.keyframe_style(host, node, &sample.property, &sample.from, &base)?;
        let to = self.keyframe_style(host, node, &sample.property, &sample.to, &base)?;
        let cx = AnimateContext::new(&self.device).allowing_keywords(allows_keywords(&to)).with_font_size(base.font_size());
        if let Some(name) = custom {
            return Some(Arc::new(sample_custom(&base, &from, &to, &name, sample, &cx)));
        }
        let ids: Vec<LonghandId> = longhands.iter().map(|l| base.axes.to_physical(*l)).collect();
        let from = composite_with(&base, from, sample.from == Keyframe::Neutral, keyword(sample.from_composite), &ids, &cx);
        let to = composite_with(&base, to, sample.to == Keyframe::Neutral, keyword(sample.to_composite), &ids, &cx);
        let transition = matches!(sample.driver, Driver::CssTransition { .. });
        let mut out = (*base).clone();
        let mut set = LonghandSet::default();
        blend(&from, &to, ids.iter().copied(), (sample.progress, sample.driver), &cx, (&mut out, &mut set));
        let over_important = if transition { set } else { LonghandSet::default() };
        let animated = Animated { set, groups: &out.groups, over_important, transitioned: None };
        let around = self.around(node)?;
        self.compute_with(host, node, around.borrow(), None, None, Some(AnimationLayer::Computed(animated)))
    }

    fn keyframe_style(&mut self, host: &impl Host, node: NodeId, property: &str, keyframe: &Keyframe, base: &Arc<ComputedStyle>) -> Option<Arc<ComputedStyle>> {
        let Keyframe::Value(value) = keyframe else { return Some(base.clone()) };
        let mut block = DeclarationBlock::default();
        if !block.set_property(property, value, "") || block.is_empty() {
            return Some(base.clone());
        }
        let block = Arc::new(block);
        let around = self.around(node)?;
        self.compute_with(host, node, around.borrow(), None, None, Some(AnimationLayer::Declarations(&block)))
    }

    pub(super) fn around(&self, node: NodeId) -> Option<OwnedAround> {
        self.tree.get(node)?;
        let parent_id = self.tree.flat_parent(node);
        let parent = parent_id.and_then(|p| self.tree.get(p)).and_then(|p| p.style.clone());
        let root = self.tree.document_element.and_then(|r| self.tree.get(r)).and_then(|r| r.style.clone());
        Some(OwnedAround { parent, root, parent_box: self.parent_box(parent_id) })
    }
}

pub(super) struct OwnedAround {
    pub(super) parent: Option<Arc<ComputedStyle>>,
    pub(super) root: Option<Arc<ComputedStyle>>,
    pub(super) parent_box: Option<crate::cascade::ParentBox>,
}

impl OwnedAround {
    pub(super) fn borrow(&self) -> Around<'_> {
        Around { parent: self.parent.as_ref(), root: self.root.as_ref(), parent_box: self.parent_box, device: None }
    }
}

fn keyword(how: Composite) -> Composition {
    match how {
        Composite::Replace => Composition::Replace,
        Composite::Add => Composition::Add,
        Composite::Accumulate => Composition::Accumulate,
    }
}

pub(super) fn composite_with(
    base: &ComputedStyle,
    keyframe: Arc<ComputedStyle>,
    neutral: bool,
    how: Composition,
    ids: &[LonghandId],
    cx: &AnimateContext,
) -> Arc<ComputedStyle> {
    let procedure = match how {
        _ if neutral => return keyframe,
        Composition::Replace => return keyframe,
        Composition::Add => Procedure::Add,
        Composition::Accumulate => Procedure::Accumulate { count: 1 },
    };
    let mut out = (*keyframe).clone();
    for id in ids {
        crate::properties::animate(&mut out.groups, *id, &base.groups, &keyframe.groups, procedure, cx);
    }
    Arc::new(out)
}

pub(super) fn repeated<T: Clone>(value: &T, last: &T, times: u64, add: impl Fn(&T, &T) -> Option<T>) -> Option<T> {
    let (mut sum, mut power, mut left) = (value.clone(), last.clone(), times);
    while left > 0 {
        if left & 1 == 1 {
            sum = add(&power, &sum)?;
        }
        left >>= 1;
        if left > 0 {
            power = add(&power, &power)?;
        }
    }
    Some(sum)
}

pub(super) fn after_iterations(keyframe: Arc<ComputedStyle>, last: &ComputedStyle, times: u64, ids: &[LonghandId], cx: &AnimateContext) -> Arc<ComputedStyle> {
    let mut out = (*keyframe).clone();
    for id in ids {
        let add = |a: &crate::properties::Groups, b: &crate::properties::Groups| {
            let mut sum = b.clone();
            crate::properties::animate(&mut sum, *id, a, b, Procedure::Accumulate { count: 1 }, cx).then_some(sum)
        };
        if let Some(groups) = repeated(&keyframe.groups, &last.groups, times, add) {
            crate::properties::copy(&mut out.groups, *id, &groups);
        }
    }
    Arc::new(out)
}

pub(super) fn blend(
    from: &ComputedStyle,
    to: &ComputedStyle,
    ids: impl Iterator<Item = LonghandId>,
    (progress, driver): (f64, Driver),
    cx: &AnimateContext,
    (out, set): (&mut ComputedStyle, &mut LonghandSet),
) {
    let transition = matches!(driver, Driver::CssTransition { .. });
    let allow_discrete = matches!(driver, Driver::CssTransition { allow_discrete: true, .. });
    for id in ids {
        set.insert(id);
        if id.animation() == Animation::None {
            if transition {
                crate::properties::copy(&mut out.groups, id, &to.groups);
            }
            continue;
        }
        if let Some(pick) = special(id, from, to, progress, transition, allow_discrete) {
            crate::properties::copy(&mut out.groups, id, &if pick { to } else { from }.groups);
            continue;
        }
        if crate::properties::animate(&mut out.groups, id, &from.groups, &to.groups, Procedure::Interpolate { progress }, cx) {
            continue;
        }
        let flipped = if transition && !allow_discrete || progress >= 0.5 { to } else { from };
        crate::properties::copy(&mut out.groups, id, &flipped.groups);
    }
}

fn sample_custom(base: &ComputedStyle, from: &ComputedStyle, to: &ComputedStyle, name: &Name, sample: &Sample, cx: &AnimateContext) -> ComputedStyle {
    let registration = base.registry.as_ref().and_then(|r| r.get(name)).map(|r| &**r);
    let side = |keyframe: &ComputedStyle, given: &Keyframe, how: Composite| {
        let own = MovingCustom::of(keyframe, name);
        let procedure = match (given, how) {
            (Keyframe::Neutral, _) | (_, Composite::Replace) => return own,
            (_, Composite::Add) => Procedure::Add,
            (_, Composite::Accumulate) => Procedure::Accumulate { count: 1 },
        };
        let below = MovingCustom::of(base, name);
        match custom::animate(registration, below.value.as_deref(), own.value.as_deref(), base.color(), procedure, cx) {
            Ok(value) => MovingCustom::joined(Some(value), &below, &own),
            Err(_) => own,
        }
    };
    let (a, b) = (side(from, &sample.from, sample.from_composite), side(to, &sample.to, sample.to_composite));
    let transition = matches!(sample.driver, Driver::CssTransition { .. });
    let allow_discrete = matches!(sample.driver, Driver::CssTransition { allow_discrete: true, .. });
    let value =
        match custom::animate(registration, a.value.as_deref(), b.value.as_deref(), base.color(), Procedure::Interpolate { progress: sample.progress }, cx) {
            Ok(v) => MovingCustom::joined(Some(v), &a, &b),
            Err(_) if transition && !allow_discrete || sample.progress >= 0.5 => b,
            Err(_) => a,
        };
    let mut out = base.clone();
    value.put(&mut out, name);
    out
}

fn special(id: LonghandId, from: &ComputedStyle, to: &ComputedStyle, progress: f64, transition: bool, allow_discrete: bool) -> Option<bool> {
    let (shown, absent) = match id {
        LonghandId::Visibility => (Some("visible"), None),
        LonghandId::Display => (None, Some("none")),
        LonghandId::ContentVisibility => (None, Some("hidden")),
        LonghandId::Overlay => (None, Some("none")),
        _ => return None,
    };
    let (a, b) = (from.longhand_css(id), to.longhand_css(id));
    if a == b {
        return None;
    }
    let to_side = match (shown, absent) {
        (Some(shown), _) if a == shown || b == shown => b == shown,
        (_, Some(absent)) if a == absent || b == absent => {
            if transition && !allow_discrete {
                return None;
            }
            if transition && id == LonghandId::Display {
                return Some(a == absent || progress >= 1.0);
            }
            a == absent
        }
        _ => return None,
    };
    if progress <= 0.0 || progress >= 1.0 { Some(progress >= 1.0) } else { Some(to_side) }
}

pub(super) fn allows_keywords(style: &ComputedStyle) -> bool {
    *style.groups.interpolate_size() == crate::properties::keywords::InterpolateSize::AllowKeywords
}
