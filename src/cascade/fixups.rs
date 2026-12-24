use std::sync::Arc;

use super::{Inputs, Toggle};

use crate::properties::keywords::{Appearance, Float, Position};
use crate::properties::{Groups, LonghandId, LonghandSet, copy, same};
use crate::values::Display;
use crate::values::calc::ComputedLp;
use crate::values::decoration::ComputedCorner;
use crate::values::display::Inside;

fn fixup_overflow(groups: &mut Groups) {
    use crate::properties::keywords::Overflow;
    let (x, y) = (*groups.overflow_x(), *groups.overflow_y());
    let scrolls = |o: Overflow| matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto);
    let promote = |o: Overflow| if o == Overflow::Visible { Overflow::Auto } else { o };
    if scrolls(x) != scrolls(y) {
        let (nx, ny) = if scrolls(x) { (x, promote(y)) } else { (promote(x), y) };
        if (nx, ny) != (x, y) {
            let flow = Arc::make_mut(&mut groups.flow);
            flow.overflow_x = nx;
            flow.overflow_y = ny;
        }
    }
}

fn fixup_justify_items(groups: &mut Groups, inputs: &Inputs) {
    if groups.justify_items().value != "legacy" {
        return;
    }
    let inherited = inputs.parent.map(|p| *p.groups.justify_items()).filter(|v| v.value.starts_with("legacy "));
    let value = inherited.unwrap_or(crate::values::align::AlignValue { overflow: None, value: "normal" });
    Arc::make_mut(&mut groups.flex).justify_items = value;
}

fn fixup_text_align(groups: &mut Groups, inputs: &Inputs) {
    use crate::properties::keywords::{Direction, TextAlign};
    let own = *groups.text_align();
    if own != TextAlign::MatchParent && own != TextAlign::MozCenterOrInherit {
        return;
    }
    let (parent_align, parent_direction) = match inputs.parent {
        Some(p) => (*p.groups.text_align(), *p.groups.direction()),
        None if own == TextAlign::MatchParent => {
            Arc::make_mut(&mut groups.inherited_text).text_align = TextAlign::Start;
            return;
        }
        None => (TextAlign::Start, Direction::Ltr),
    };
    if own == TextAlign::MozCenterOrInherit {
        let value = if parent_align == TextAlign::Start { TextAlign::Center } else { parent_align };
        Arc::make_mut(&mut groups.inherited_text).text_align = value;
        return;
    }
    let rtl = parent_direction == Direction::Rtl;
    let value = match parent_align {
        TextAlign::Start => {
            if rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            }
        }
        TextAlign::End => {
            if rtl {
                TextAlign::Left
            } else {
                TextAlign::Right
            }
        }
        TextAlign::MatchParent => TextAlign::Left,
        other => other,
    };
    Arc::make_mut(&mut groups.inherited_text).text_align = value;
}

fn fixup_outline(groups: &mut Groups) {
    use crate::properties::keywords::OutlineStyle;
    use crate::values::outline::AutoOr;
    if *groups.outline_style() == OutlineStyle::Auto || !matches!(groups.outline_color(), AutoOr::Auto) {
        return;
    }
    let outline = Arc::make_mut(&mut groups.outline);
    outline.outline_color = AutoOr::Color(crate::values::ComputedColor::CurrentColor);
}

const TOGGLE_RESETS: [LonghandId; 25] = [
    LonghandId::PaddingTop,
    LonghandId::PaddingRight,
    LonghandId::PaddingBottom,
    LonghandId::PaddingLeft,
    LonghandId::BorderTopWidth,
    LonghandId::BorderRightWidth,
    LonghandId::BorderBottomWidth,
    LonghandId::BorderLeftWidth,
    LonghandId::BorderTopStyle,
    LonghandId::BorderRightStyle,
    LonghandId::BorderBottomStyle,
    LonghandId::BorderLeftStyle,
    LonghandId::BorderTopColor,
    LonghandId::BorderRightColor,
    LonghandId::BorderBottomColor,
    LonghandId::BorderLeftColor,
    LonghandId::BorderTopLeftRadius,
    LonghandId::BorderTopRightRadius,
    LonghandId::BorderBottomRightRadius,
    LonghandId::BorderBottomLeftRadius,
    LonghandId::BorderImageSource,
    LonghandId::BorderImageSlice,
    LonghandId::BorderImageWidth,
    LonghandId::BorderImageOutset,
    LonghandId::BorderImageRepeat,
];

fn native_toggle(toggle: Option<Toggle>, groups: &Groups) -> Option<Toggle> {
    toggle.filter(|_| *groups.appearance() != Appearance::None)
}

pub(crate) fn toggle_resets(toggle: Option<Toggle>, groups: &Groups, set: &LonghandSet) -> bool {
    native_toggle(toggle, groups).is_some() && TOGGLE_RESETS.iter().any(|id| set.contains(*id))
}

fn fixup_toggle(groups: &mut Groups, inputs: &Inputs) {
    let Some(toggle) = native_toggle(inputs.toggle, groups) else { return };
    for id in TOGGLE_RESETS {
        if !same(groups, &inputs.initial.groups, id) {
            copy(groups, id, &inputs.initial.groups);
        }
    }
    if toggle == Toggle::Radio {
        let round = ComputedCorner { horizontal: ComputedLp::Percent(50.0), vertical: ComputedLp::Percent(50.0) };
        let border = Arc::make_mut(&mut groups.border);
        border.border_top_left_radius = round.clone();
        border.border_top_right_radius = round.clone();
        border.border_bottom_right_radius = round.clone();
        border.border_bottom_left_radius = round;
    }
}

pub(super) fn fixup(groups: &mut Groups, inputs: &Inputs) -> Display {
    if inputs.pseudo.is_some_and(|p| p.generated()) && *groups.content() == crate::values::content::ContentOf::Normal {
        Arc::make_mut(&mut groups.content).content = crate::values::content::ContentOf::None;
    }
    if inputs.pseudo.is_none() && *groups.content() == crate::values::content::ContentOf::None {
        Arc::make_mut(&mut groups.content).content = crate::values::content::ContentOf::Normal;
    }
    fixup_overflow(groups);
    fixup_outline(groups);
    fixup_text_align(groups, inputs);
    fixup_justify_items(groups, inputs);
    fixup_toggle(groups, inputs);
    let specified = *groups.display();
    fixup_line_clamp(groups, specified);
    if !inputs.mathml
        && let Display::Pair { outside, inside: Inside::Math, list_item } = specified
    {
        Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::Flow, list_item };
    }
    let display = *groups.display();
    let position = *groups.position();
    let float = *groups.r#float();
    let out_of_flow = matches!(position, Position::Absolute | Position::Fixed);
    if out_of_flow && float != Float::None {
        Arc::make_mut(&mut groups.flow).r#float = Float::None;
    }
    let item = matches!(inputs.parent_box.map(|b| b.display), Some(Display::Pair { inside: Inside::Flex | Inside::Grid, .. }));
    let blockify = inputs.is_root || out_of_flow || (float != Float::None && !out_of_flow) || item;
    if blockify {
        let new = display.blockified(inputs.is_root);
        if new != display {
            Arc::make_mut(&mut groups.flow).display = new;
        }
    }
    let own = *groups.writing_mode();
    if *groups.display() == Display::INLINE && inputs.parent_box.is_some_and(|b| b.writing_mode != own) {
        Arc::make_mut(&mut groups.flow).display =
            Display::Pair { outside: crate::values::display::Outside::Inline, inside: Inside::FlowRoot, list_item: false };
    }
    if inputs.html_table {
        fixup_table_text_align(groups);
    }
    display
}

fn fixup_line_clamp(groups: &mut Groups, display: Display) {
    use crate::properties::keywords::{Continue, WebkitBoxOrient};
    let Display::Pair { outside, inside: Inside::WebkitBox, list_item } = display else { return };
    if *groups._webkit_box_orient() != WebkitBoxOrient::Vertical
        || !matches!(groups.r#continue(), Continue::Collapse | Continue::WebkitLegacy | Continue::Discard)
    {
        return;
    }
    Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::FlowRoot, list_item };
}

fn fixup_table_text_align(groups: &mut Groups) {
    use crate::properties::keywords::TextAlign;
    if *groups.display() == Display::None {
        return;
    }
    if matches!(groups.text_align(), TextAlign::WebkitLeft | TextAlign::WebkitRight | TextAlign::WebkitCenter) {
        Arc::make_mut(&mut groups.inherited_text).text_align = TextAlign::Start;
    }
}
