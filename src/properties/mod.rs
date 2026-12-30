pub(crate) mod animation;
pub(crate) mod background;
pub mod block;
pub mod custom;
pub(crate) mod decoration;
pub(crate) mod gaps;
pub(crate) mod grid;
pub(crate) mod list;
pub(crate) mod mask;
mod quirks;
pub mod registry;
pub(crate) mod shorthand;
pub mod substitute;

pub mod keywords {
    include!(concat!(env!("OUT_DIR"), "/keywords.rs"));
}

include!(concat!(env!("OUT_DIR"), "/properties.rs"));

pub use block::DeclarationBlock;
use custom::CustomDeclaration;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct LonghandSet([u64; LONGHAND_WORDS]);

impl LonghandSet {
    pub const EMPTY: LonghandSet = LonghandSet([0; LONGHAND_WORDS]);

    fn word(id: LonghandId) -> (usize, u64) {
        (id.index() / 64, 1u64 << (id.index() % 64))
    }

    pub fn insert(&mut self, id: LonghandId) {
        let (w, bit) = Self::word(id);
        if let Some(word) = self.0.get_mut(w) {
            *word |= bit;
        }
    }

    pub fn remove(&mut self, id: LonghandId) {
        let (w, bit) = Self::word(id);
        if let Some(word) = self.0.get_mut(w) {
            *word &= !bit;
        }
    }

    pub fn contains(&self, id: LonghandId) -> bool {
        let (w, bit) = Self::word(id);
        self.0.get(w).is_some_and(|word| word & bit != 0)
    }

    pub fn intersects(&self, other: &LonghandSet) -> bool {
        self.0.iter().zip(other.0.iter()).any(|(a, b)| a & b != 0)
    }

    pub fn contains_all(&self, other: &LonghandSet) -> bool {
        self.0.iter().zip(other.0.iter()).all(|(a, b)| b & !a == 0)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }

    pub fn union(&self, other: &LonghandSet) -> LonghandSet {
        let mut out = *self;
        for (a, b) in out.0.iter_mut().zip(other.0.iter()) {
            *a |= b;
        }
        out
    }

    pub fn without(&self, other: &LonghandSet) -> LonghandSet {
        let mut out = *self;
        for (a, b) in out.0.iter_mut().zip(other.0.iter()) {
            *a &= !b;
        }
        out
    }

    pub fn iter(&self) -> impl Iterator<Item = LonghandId> + '_ {
        self.0
            .iter()
            .enumerate()
            .flat_map(|(w, word)| {
                let mut bits = *word;
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(w * 64 + bit)
                })
            })
            .filter_map(|i| LonghandId::ALL.get(i).copied())
    }
}

fn duplicate<T: Clone>(value: &T) -> T {
    value.clone()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CssWide {
    Initial,
    Inherit,
    Unset,
    Revert,
    RevertLayer,
    RevertRule,
}

impl CssWide {
    pub fn from_ident(ident: &str) -> Option<CssWide> {
        Some(match ident.to_ascii_lowercase().as_str() {
            "initial" => CssWide::Initial,
            "inherit" => CssWide::Inherit,
            "unset" => CssWide::Unset,
            "revert" => CssWide::Revert,
            "revert-layer" => CssWide::RevertLayer,
            "revert-rule" => CssWide::RevertRule,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            CssWide::Initial => "initial",
            CssWide::Inherit => "inherit",
            CssWide::Unset => "unset",
            CssWide::Revert => "revert",
            CssWide::RevertLayer => "revert-layer",
            CssWide::RevertRule => "revert-rule",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Unparsed {
    pub css: String,
    pub shorthand: Option<ShorthandId>,
    pub mode: ParseMode,
    pub(crate) namespaces: Option<std::sync::Arc<crate::selectors::Namespaces>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ParseMode {
    #[default]
    Author,
    UserAgent,
    WebkitLegacy,
    SvgAttribute,
    Quirks,
}

const WEBKIT_LEGACY: [&str; 7] = [
    "-webkit-border-radius",
    "-webkit-line-break",
    "-webkit-mask-clip",
    "-webkit-mask-composite",
    "-webkit-mask-origin",
    "-webkit-perspective",
    "-webkit-transform",
];

impl ParseMode {
    pub(crate) fn for_edit(self) -> ParseMode {
        if self == ParseMode::UserAgent { ParseMode::Author } else { self }
    }

    pub(crate) fn for_name(self, name: &str) -> ParseMode {
        let legacy = WEBKIT_LEGACY.iter().any(|n| name.eq_ignore_ascii_case(n));
        if matches!(self, ParseMode::Author | ParseMode::Quirks) && legacy { ParseMode::WebkitLegacy } else { self }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Animation {
    None,
    Discrete,
    Interpolate,
    Special,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Affects {
    Nothing,
    Repaint,
    Stacking,
    Overflow,
    Layout,
    Rebuild,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LogicalSide {
    BlockStart,
    BlockEnd,
    InlineStart,
    InlineEnd,
    Inline,
    Block,
    StartStart,
    StartEnd,
    EndStart,
    EndEnd,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PhysicalSide {
    Top,
    Right,
    Bottom,
    Left,
    Horizontal,
    Vertical,
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    FourSides,
    Pair,
    GridLines,
    Same,
    All,
    Font,
    Line,
    LineRepeat,
    Flex,
    FlexFlow,
    VerticalAlign,
    Transition,
    Animation,
    Place,
    WhiteSpace,
    BgPosition,
    Background,
    Mask,
    MaskPosition,
    ListStyle,
    TextDecoration,
    BorderRadius,
    AnyOrder,
    AnyOrderShort,
    Offset,
    Container,
    BorderImage,
    WebkitBorderImage,
    GridTemplate,
    Grid,
    GridLanes,
    FontSynthesis,
    LegacyBreak,
    AnimationRange,
    Timeline,
    TextSpacing,
    TextBox,
    LineClamp,
    WebkitLineClamp,
    SideRadius,
    Corner,
    FontVariant,
    Columns,
    GapRule,
    Inset,
    PairRepeat,
    PositionTry,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum PropertyId {
    Longhand(LonghandId),
    Shorthand(ShorthandId),
    Custom(custom::Name),
}

impl PropertyId {
    pub fn parse(name: &str) -> Option<PropertyId> {
        if name.starts_with("--") {
            return custom::is_custom_name(name).then(|| PropertyId::Custom(custom::Name::new(name)));
        }
        let lower = name.to_ascii_lowercase();
        if let Some(id) = LonghandId::from_name(&lower) {
            return Some(PropertyId::Longhand(id));
        }
        ShorthandId::from_name(&lower).map(PropertyId::Shorthand)
    }

    pub fn name(&self) -> &str {
        match self {
            PropertyId::Longhand(id) => id.name(),
            PropertyId::Shorthand(id) => id.name(),
            PropertyId::Custom(n) => n.as_str(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct WritingAxes {
    pub vertical: bool,
    pub vertical_lr: bool,
    pub sideways_lr: bool,
    pub rtl: bool,
}

impl WritingAxes {
    pub fn new(mode: keywords::WritingMode, direction: keywords::Direction) -> WritingAxes {
        use keywords::WritingMode as W;
        WritingAxes {
            vertical: !matches!(mode, W::HorizontalTb),
            vertical_lr: matches!(mode, W::VerticalLr | W::SidewaysLr),
            sideways_lr: matches!(mode, W::SidewaysLr),
            rtl: direction == keywords::Direction::Rtl,
        }
    }

    pub fn physical(self, side: LogicalSide) -> PhysicalSide {
        use PhysicalSide::*;
        match side {
            LogicalSide::BlockStart => match (self.vertical, self.vertical_lr) {
                (false, _) => Top,
                (true, false) => Right,
                (true, true) => Left,
            },
            LogicalSide::BlockEnd => match (self.vertical, self.vertical_lr) {
                (false, _) => Bottom,
                (true, false) => Left,
                (true, true) => Right,
            },
            LogicalSide::InlineStart => match (self.vertical, self.rtl != self.sideways_lr) {
                (false, false) => Left,
                (false, true) => Right,
                (true, false) => Top,
                (true, true) => Bottom,
            },
            LogicalSide::InlineEnd => match (self.vertical, self.rtl != self.sideways_lr) {
                (false, false) => Right,
                (false, true) => Left,
                (true, false) => Bottom,
                (true, true) => Top,
            },
            LogicalSide::Inline => {
                if self.vertical {
                    Vertical
                } else {
                    Horizontal
                }
            }
            LogicalSide::Block => {
                if self.vertical {
                    Horizontal
                } else {
                    Vertical
                }
            }
            LogicalSide::StartStart => self.corner(LogicalSide::BlockStart, LogicalSide::InlineStart),
            LogicalSide::StartEnd => self.corner(LogicalSide::BlockStart, LogicalSide::InlineEnd),
            LogicalSide::EndStart => self.corner(LogicalSide::BlockEnd, LogicalSide::InlineStart),
            LogicalSide::EndEnd => self.corner(LogicalSide::BlockEnd, LogicalSide::InlineEnd),
        }
    }

    fn corner(self, block: LogicalSide, inline: LogicalSide) -> PhysicalSide {
        use PhysicalSide::*;
        let (a, b) = (self.physical(block), self.physical(inline));
        let top = a == Top || b == Top;
        let left = a == Left || b == Left;
        match (top, left) {
            (true, true) => TopLeft,
            (true, false) => TopRight,
            (false, false) => BottomRight,
            (false, true) => BottomLeft,
        }
    }

    pub fn to_physical(self, id: LonghandId) -> LonghandId {
        match id.logical() {
            Some((group, side)) => LonghandId::by_logical(group, self.physical(side)).unwrap_or(id),
            None => id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_initial_value_parses() {
        for id in LonghandId::ALL {
            let text = id.initial_css();
            let mut parser = cssparser::Parser::new(text);
            let parsed = parser.parse_entirely(|p| parse_longhand_value(id, p));
            assert!(parsed.is_ok(), "{}: initial value {text:?} does not parse", id.name());
        }
    }

    #[test]
    fn fixed_sets() {
        assert!(LonghandSet::EARLY.contains(LonghandId::FontSize));
        assert!(!LonghandSet::EARLY.contains(LonghandId::Width));
        assert!(LonghandSet::INHERITED.contains(LonghandId::Color));
        assert!(LonghandSet::LOGICAL.contains(LonghandId::MarginInlineStart));
        assert!(!LonghandSet::LOGICAL.contains(LonghandId::MarginLeft));
        let mut set = LonghandSet::EMPTY;
        set.insert(LonghandId::Opacity);
        assert!(set.contains(LonghandId::Opacity) && !set.is_empty());
        set.remove(LonghandId::Opacity);
        assert!(set.is_empty());
        assert_eq!(LonghandSet::ALL.iter().count(), LonghandId::COUNT);
    }

    #[test]
    fn names_round_trip() {
        for id in LonghandId::ALL {
            assert_eq!(LonghandId::from_name(id.name()), Some(id));
        }
        for id in ShorthandId::ALL {
            assert_eq!(ShorthandId::from_name(id.name()), Some(id));
        }
        assert_eq!(PropertyId::parse("MARGIN-TOP"), Some(PropertyId::Longhand(LonghandId::MarginTop)));
    }

    #[test]
    fn logical_sides_map_by_writing_mode() {
        use keywords::{Direction, WritingMode};
        let h = WritingAxes::new(WritingMode::HorizontalTb, Direction::Ltr);
        assert_eq!(h.to_physical(LonghandId::MarginInlineStart), LonghandId::MarginLeft);
        assert_eq!(h.to_physical(LonghandId::MarginBlockEnd), LonghandId::MarginBottom);
        let rtl = WritingAxes::new(WritingMode::HorizontalTb, Direction::Rtl);
        assert_eq!(rtl.to_physical(LonghandId::MarginInlineStart), LonghandId::MarginRight);
        let vrl = WritingAxes::new(WritingMode::VerticalRl, Direction::Ltr);
        assert_eq!(vrl.to_physical(LonghandId::MarginBlockStart), LonghandId::MarginRight);
        assert_eq!(vrl.to_physical(LonghandId::MarginInlineStart), LonghandId::MarginTop);
        let slr = WritingAxes::new(WritingMode::SidewaysLr, Direction::Ltr);
        assert_eq!(slr.to_physical(LonghandId::MarginInlineStart), LonghandId::MarginBottom);
    }
}
