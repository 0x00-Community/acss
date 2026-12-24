use super::{LonghandId, PropertyId, ShorthandId};
use crate::values::Leniency;

pub(super) fn leniency(id: &PropertyId) -> Leniency {
    match id {
        PropertyId::Longhand(
            LonghandId::BackgroundColor
            | LonghandId::BorderBottomColor
            | LonghandId::BorderLeftColor
            | LonghandId::BorderRightColor
            | LonghandId::BorderTopColor
            | LonghandId::Color,
        )
        | PropertyId::Shorthand(ShorthandId::BorderColor) => Leniency::QuirkyColors,
        PropertyId::Longhand(
            LonghandId::BorderBottomWidth
            | LonghandId::BorderLeftWidth
            | LonghandId::BorderRightWidth
            | LonghandId::BorderSpacing
            | LonghandId::BorderTopWidth
            | LonghandId::Bottom
            | LonghandId::Clip
            | LonghandId::FontSize
            | LonghandId::Height
            | LonghandId::Left
            | LonghandId::LetterSpacing
            | LonghandId::MarginBottom
            | LonghandId::MarginLeft
            | LonghandId::MarginRight
            | LonghandId::MarginTop
            | LonghandId::MaxHeight
            | LonghandId::MaxWidth
            | LonghandId::MinHeight
            | LonghandId::MinWidth
            | LonghandId::PaddingBottom
            | LonghandId::PaddingLeft
            | LonghandId::PaddingRight
            | LonghandId::PaddingTop
            | LonghandId::Right
            | LonghandId::TextIndent
            | LonghandId::Top
            | LonghandId::Width
            | LonghandId::WordSpacing,
        )
        | PropertyId::Shorthand(
            ShorthandId::BackgroundPosition
            | ShorthandId::BorderWidth
            | ShorthandId::Margin
            | ShorthandId::MaskPosition
            | ShorthandId::Padding
            | ShorthandId::VerticalAlign,
        ) => Leniency::QuirkyLengths,
        PropertyId::Longhand(_) | PropertyId::Shorthand(_) | PropertyId::Custom(_) => Leniency::None,
    }
}
