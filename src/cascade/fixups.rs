use std::sync::Arc;

use super::{Control, Inputs};

use crate::properties::keywords::{Appearance, Float, Overlay, Position};
use crate::properties::{Groups, LonghandId, LonghandSet, copy, same};
use crate::style::AuthorBox;
use crate::values::Display;
use crate::values::border::{ComputedLineWidth, snap};
use crate::values::calc::ComputedLp;
use crate::values::decoration::ComputedCorner;
use crate::values::display::{Inside, Outside};
use crate::values::font::ComputedLineHeight;
use crate::values::outline::ComputedOutlineOffset;

fn fixup_overflow(groups: &mut Groups) {
    use crate::properties::keywords::Overflow;
    let (x, y) = (*groups.overflow_x(), *groups.overflow_y());
    let scrolls = |o: Overflow| matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto);
    let is_table = matches!(*groups.display(), Display::Pair { inside: Inside::Table, .. });
    if is_table && (scrolls(x) || scrolls(y)) && (x, y) != (Overflow::Hidden, Overflow::Hidden) {
        let flow = Arc::make_mut(&mut groups.flow);
        flow.overflow_x = Overflow::Visible;
        flow.overflow_y = Overflow::Visible;
        return;
    }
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

fn fixup_contain_intrinsic_size(groups: &mut Groups) {
    use crate::properties::keywords::ContentVisibility;
    let remembers = groups.contain_intrinsic_width().auto && groups.contain_intrinsic_height().auto;
    if *groups.content_visibility() == ContentVisibility::Auto && !remembers {
        let sized = Arc::make_mut(&mut groups.r#box);
        sized.contain_intrinsic_width.auto = true;
        sized.contain_intrinsic_height.auto = true;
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

pub(super) fn fixup_line_widths(groups: &mut Groups, zoom: f32, dppx: f32) {
    let snapped = |width: &ComputedLineWidth| ComputedLineWidth(snap(width.0, zoom, dppx));
    let borders = [*groups.border_top_width(), *groups.border_right_width(), *groups.border_bottom_width(), *groups.border_left_width()];
    let [top, right, bottom, left] = borders.each_ref().map(snapped);
    if [top, right, bottom, left] != borders {
        let border = Arc::make_mut(&mut groups.border);
        (border.border_top_width, border.border_right_width, border.border_bottom_width, border.border_left_width) = (top, right, bottom, left);
    }
    let width = snapped(groups.outline_width());
    let offset = match *groups.outline_offset() {
        ComputedOutlineOffset::Px(px) => ComputedOutlineOffset::Px(px.signum() * snap(px.abs(), zoom, dppx)),
        ComputedOutlineOffset::Inset => ComputedOutlineOffset::Inset,
    };
    if (width, offset) != (*groups.outline_width(), *groups.outline_offset()) {
        let outline = Arc::make_mut(&mut groups.outline);
        (outline.outline_width, outline.outline_offset) = (width, offset);
    }
    if groups.column_rule_width().values().chain(groups.row_rule_width().values()).any(|w| snapped(w) != *w) {
        let rules = Arc::make_mut(&mut groups.r#box);
        rules.column_rule_width.values_mut().chain(rules.row_rule_width.values_mut()).for_each(|w| *w = snapped(w));
    }
}

const CONTROL_RESETS: [LonghandId; 25] = [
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

fn native(control: Option<Control>, groups: &Groups) -> Option<Control> {
    control.filter(|_| *groups.appearance() != Appearance::None)
}

fn native_toggle(control: Option<Control>, groups: &Groups) -> Option<Control> {
    native(control, groups).filter(|c| matches!(c, Control::Checkbox | Control::Radio))
}

pub(crate) fn control_resets(control: Option<Control>, groups: &Groups, set: &LonghandSet) -> bool {
    native_toggle(control, groups).is_some() && CONTROL_RESETS.iter().any(|id| set.contains(*id))
}

fn fixup_control_display(groups: &mut Groups, inputs: &Inputs) {
    if native(inputs.control, groups).is_none() {
        return;
    }
    let display = match *groups.display() {
        Display::Pair { outside: Outside::Inline, inside: Inside::Flow | Inside::Table, list_item: false } => Display::INLINE_BLOCK,
        Display::Pair { outside: Outside::Block, inside: Inside::Table, .. }
        | Display::Pair { outside: Outside::Block, inside: Inside::Flow, list_item: true } => Display::BLOCK,
        Display::Internal(internal) if !internal.is_ruby() => Display::INLINE_BLOCK,
        _ => return,
    };
    Arc::make_mut(&mut groups.flow).display = display;
}

fn fixup_toggle(groups: &mut Groups, inputs: &Inputs) {
    let Some(toggle) = native_toggle(inputs.control, groups) else { return };
    for id in CONTROL_RESETS {
        if !same(groups, &inputs.initial.groups, id) {
            copy(groups, id, &inputs.initial.groups);
        }
    }
    if toggle == Control::Radio {
        let round = ComputedCorner { horizontal: ComputedLp::Percent(50.0), vertical: ComputedLp::Percent(50.0) };
        let border = Arc::make_mut(&mut groups.border);
        border.border_top_left_radius = round.clone();
        border.border_top_right_radius = round.clone();
        border.border_bottom_right_radius = round.clone();
        border.border_bottom_left_radius = round;
    }
}

pub(super) fn fixup_control_line(groups: &mut Groups, control: Option<Control>, author: AuthorBox) {
    let native = match (control, groups.appearance()) {
        (Some(Control::DropDown), Appearance::None | Appearance::Base | Appearance::BaseSelect) => false,
        (Some(Control::InputButton), Appearance::None | Appearance::Base | Appearance::Button) => false,
        (Some(Control::DropDown), _) => true,
        (Some(Control::InputButton), _) => !author.background && !author.border,
        _ => false,
    };
    if native && *groups.line_height() != ComputedLineHeight::Normal {
        Arc::make_mut(&mut groups.font).line_height = ComputedLineHeight::Normal;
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
    fixup_contain_intrinsic_size(groups);
    fixup_outline(groups);
    fixup_text_align(groups, inputs);
    fixup_justify_items(groups, inputs);
    fixup_toggle(groups, inputs);
    let specified = *groups.display();
    let clamps_lines = fixup_line_clamp(groups, specified);
    if !inputs.mathml
        && let Display::Pair { outside, inside: Inside::Math, list_item } = specified
    {
        Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::Flow, list_item };
    }
    if inputs.mathml && specified == Display::Contents {
        Arc::make_mut(&mut groups.flow).display = Display::None;
    }
    fixup_control_display(groups, inputs);
    fixup_overlay(groups, inputs);
    if *groups.overlay() == Overlay::Auto || inputs.pseudo == Some(crate::selectors::Pseudo::Backdrop) {
        fixup_top_layer(groups);
    }
    let display = *groups.display();
    let position = *groups.position();
    let float = *groups.r#float();
    let out_of_flow = matches!(position, Position::Absolute | Position::Fixed);
    if out_of_flow && float != Float::None {
        Arc::make_mut(&mut groups.flow).r#float = Float::None;
    }
    let in_formula = matches!(inputs.parent_box.map(|b| b.display), Some(Display::Pair { inside: Inside::Math, .. }));
    if in_formula && float != Float::None {
        Arc::make_mut(&mut groups.flow).r#float = Float::None;
    }
    let item =
        in_formula || matches!(inputs.parent_box.map(|b| b.display), Some(Display::Pair { inside: Inside::Flex | Inside::Grid | Inside::GridLanes, .. }));
    let group = inputs.pseudo == Some(crate::selectors::Pseudo::ScrollMarkerGroup);
    let blockify = inputs.is_root || inputs.legend || group || out_of_flow || (float != Float::None && !out_of_flow) || item;
    if blockify {
        let new = match display {
            Display::Contents if group => Display::BLOCK,
            _ => display.blockified(inputs.is_root),
        };
        if new != display {
            Arc::make_mut(&mut groups.flow).display = new;
        }
    }
    if group && display != Display::None {
        let contain = groups.contain().with_boxes_apart(!out_of_flow);
        Arc::make_mut(&mut groups.effects).contain = contain;
    }
    if !inputs.is_root && !out_of_flow && inputs.parent_box.is_some_and(|b| b.in_ruby) {
        if float != Float::None {
            Arc::make_mut(&mut groups.flow).r#float = Float::None;
        }
        let new = groups.display().inlinized();
        if new != *groups.display() {
            Arc::make_mut(&mut groups.flow).display = new;
        }
    }
    let own = *groups.writing_mode();
    if *groups.display() == Display::INLINE && inputs.parent_box.is_some_and(|b| b.writing_mode != own) {
        Arc::make_mut(&mut groups.flow).display = Display::INLINE_BLOCK;
    }
    if inputs.html_table {
        fixup_table_text_align(groups);
    }
    match display {
        Display::Pair { outside, list_item, .. } if clamps_lines => Display::Pair { outside, inside: Inside::WebkitBox, list_item },
        _ => display,
    }
}

fn fixup_overlay(groups: &mut Groups, inputs: &Inputs) {
    if inputs.animated.is_some_and(|a| a.over_important.contains(LonghandId::Overlay)) {
        return;
    }
    let overlay = if inputs.top_layer { Overlay::Auto } else { Overlay::None };
    if *groups.overlay() != overlay {
        Arc::make_mut(&mut groups.r#box).overlay = overlay;
    }
}

fn fixup_top_layer(groups: &mut Groups) {
    if !matches!(groups.position(), Position::Absolute | Position::Fixed) {
        Arc::make_mut(&mut groups.flow).position = Position::Absolute;
    }
    if *groups.display() == Display::Contents {
        Arc::make_mut(&mut groups.flow).display = Display::BLOCK;
    }
}

fn fixup_line_clamp(groups: &mut Groups, display: Display) -> bool {
    use crate::properties::keywords::{Continue, WebkitBoxOrient};
    let Display::Pair { outside, inside: Inside::WebkitBox, list_item } = display else { return false };
    if *groups._webkit_box_orient() != WebkitBoxOrient::Vertical
        || !matches!(groups.r#continue(), Continue::Collapse | Continue::WebkitLegacy | Continue::Discard)
    {
        return false;
    }
    Arc::make_mut(&mut groups.flow).display = Display::Pair { outside, inside: Inside::FlowRoot, list_item };
    true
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
