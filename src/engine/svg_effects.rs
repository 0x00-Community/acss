use std::collections::HashMap;
use std::sync::Arc;

use super::animate::blend;
use super::running::{Key, Stack, with_uses};
use super::{Animated, AnimationLayer, Around, Engine, Host};
use crate::animation::{Driver, Keyframe, SvgEffect};
use crate::limits;
use crate::properties::{CssWide, DeclarationBlock, LonghandId, LonghandSet, PropertyId};
use crate::style::ComputedStyle;
use crate::tree::{NodeId, RESTYLE_ANIMATIONS};
use crate::values::animate::{AnimateContext, Procedure};

#[derive(Default)]
pub(super) struct SvgEffects {
    effects: Vec<SvgEffect>,
    styles: HashMap<(String, String), Option<Arc<ComputedStyle>>>,
}

impl Engine {
    pub fn set_svg_effects(&mut self, node: NodeId, mut effects: Vec<SvgEffect>) -> bool {
        if self.tree.get(node).is_none() {
            return false;
        }
        if effects.len() > limits::ANIMATIONS_PER_ELEMENT {
            log::warn!("acss: an element has {} effects of SVG animations; the rest of them are not applied", effects.len());
            effects.truncate(limits::ANIMATIONS_PER_ELEMENT);
        }
        let changed = match self.svg_effects.get_mut(&node) {
            Some(present) if present.effects == effects => false,
            Some(present) if !effects.is_empty() => {
                present.effects = effects;
                true
            }
            Some(_) => self.svg_effects.remove(&node).is_some(),
            None if effects.is_empty() => false,
            None => {
                self.svg_effects.insert(node, SvgEffects { effects, styles: HashMap::new() });
                true
            }
        };
        if changed {
            self.mark(node, RESTYLE_ANIMATIONS);
        }
        changed
    }

    pub(super) fn has_svg_effects(&self, key: Key) -> bool {
        key.pseudo.is_none() && self.svg_effects.contains_key(&key.node)
    }

    pub(super) fn forget_svg_styles(&mut self, key: Key) {
        if key.pseudo.is_none()
            && let Some(held) = self.svg_effects.get_mut(&key.node)
        {
            held.styles.clear();
        }
    }

    pub(super) fn apply_svg_effects(
        &mut self,
        host: &impl Host,
        (key, around): (Key, Around),
        base: &Arc<ComputedStyle>,
        cx: &AnimateContext,
        stack: &mut Stack,
    ) -> bool {
        if key.pseudo.is_some() {
            return true;
        }
        let Some(mut held) = self.svg_effects.remove(&key.node) else { return true };
        let cx = &cx.with_straight_colors();
        let mut left = true;
        let mut old = std::mem::take(&mut held.styles);
        for effect in &held.effects {
            let ids: Vec<LonghandId> = match PropertyId::parse(&effect.property) {
                Some(PropertyId::Longhand(id)) => vec![base.axes.to_physical(id)],
                Some(PropertyId::Shorthand(id)) => id.longhands().iter().map(|id| base.axes.to_physical(*id)).collect(),
                _ => continue,
            };
            let additions = effect.repeats.as_ref().map_or(0, |(_, count)| 2 * (u32::BITS - count.leading_zeros()) as usize);
            let passes = ids.len().saturating_mul(additions.saturating_add(3));
            left = stack.charge(limits::ANIMATION_KEYFRAME_STYLE_COST.saturating_mul(3).saturating_add(passes));
            if !left {
                break;
            }
            let mut style_of = |engine: &mut Engine, value: &str| -> Option<Arc<ComputedStyle>> {
                let name = (effect.property.clone(), value.to_owned());
                if let Some(found) = held.styles.get(&name) {
                    return found.clone();
                }
                let style = old.remove(&name).unwrap_or_else(|| engine.style_with(host, key, around, &effect.property, value));
                held.styles.insert(name, style.clone());
                style
            };
            let under = Arc::new(stack.out.clone());
            let mut side = |engine: &mut Engine, of: &Keyframe| -> Option<Arc<ComputedStyle>> {
                let Keyframe::Value(value) = of else { return Some(under.clone()) };
                let style = style_of(engine, value)?;
                Some(if effect.additive { combined(&under, style, Procedure::Add, &ids, cx) } else { style })
            };
            let (Some(from), Some(to)) = (side(self, &effect.from), side(self, &effect.to)) else { continue };
            let last = effect.repeats.as_ref().and_then(|(last, count)| Some((style_of(self, last)?, *count)));
            let mut value = (*under).clone();
            blend(&from, &to, ids.iter().copied(), (effect.progress, Driver::WebAnimation), cx, (&mut value, &mut *stack.set));
            let value = match last {
                Some((last, count)) => repeated(last, count, Arc::new(value), &ids, cx),
                None => Arc::new(value),
            };
            for id in ids {
                crate::properties::copy(&mut stack.out.groups, id, &value.groups);
            }
        }
        self.svg_effects.insert(key.node, held);
        left
    }

    pub(super) fn with_svg_effects(&mut self, host: &impl Host, node: NodeId, around: Around, style: Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        let Some(held) = self.svg_effects.get_mut(&node) else { return style };
        let own = std::mem::take(&mut held.styles);
        let device = *around.device.unwrap_or(&self.device);
        let cx = AnimateContext::new(&device).allowing_keywords(super::animate::allows_keywords(&style)).with_font_size(style.font_size());
        let mut out = (*style).clone();
        let mut set = LonghandSet::default();
        let mut stack = Stack::new(&mut out, &mut set);
        self.apply_svg_effects(host, (Key { node, pseudo: None }, around), &style, &cx, &mut stack);
        let uses = stack.uses.union(style.uses);
        if let Some(held) = self.svg_effects.get_mut(&node) {
            held.styles = own;
        }
        if set.is_empty() {
            return style;
        }
        let animated = Animated { set, groups: &out.groups, over_important: LonghandSet::default(), transitioned: None };
        match self.compute_animated(host, (node, None), around, animated, None) {
            Some((style, _)) => with_uses(style, uses),
            None => style,
        }
    }

    fn style_with(&mut self, host: &impl Host, key: Key, around: Around, property: &str, value: &str) -> Option<Arc<ComputedStyle>> {
        let block = match CssWide::from_ident(value.trim()).is_some() {
            true => DeclarationBlock::parse(&format!("{property}: {value}")),
            false => DeclarationBlock::presentation_attributes(&[(property, value)]),
        };
        if block.is_empty() {
            return None;
        }
        self.compute_with(host, key.node, around, None, None, Some(AnimationLayer::Declarations(&Arc::new(block))))
    }
}

fn repeated(mut last: Arc<ComputedStyle>, mut count: u32, mut value: Arc<ComputedStyle>, ids: &[LonghandId], cx: &AnimateContext) -> Arc<ComputedStyle> {
    let accumulate = Procedure::Accumulate { count: 1 };
    while count > 0 {
        if count & 1 == 1 {
            value = combined(&last, value, accumulate, ids, cx);
        }
        count >>= 1;
        if count > 0 {
            last = combined(&last, last.clone(), accumulate, ids, cx);
        }
    }
    value
}

fn combined(below: &ComputedStyle, above: Arc<ComputedStyle>, procedure: Procedure, ids: &[LonghandId], cx: &AnimateContext) -> Arc<ComputedStyle> {
    let mut out = (*above).clone();
    for id in ids {
        crate::properties::animate(&mut out.groups, *id, &below.groups, &above.groups, procedure, cx);
    }
    Arc::new(out)
}
