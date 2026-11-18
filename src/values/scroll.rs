use cssparser::Parser;

use super::calc::ComputedLp;
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_number};

#[derive(Clone, PartialEq, Debug)]
pub struct ScrollMargin(pub LengthPercentage);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Px(pub f32);

impl Parse for ScrollMargin {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(ScrollMargin(LengthPercentage::parse_with(input, Range::All, false)?))
    }
}

impl ToCss for ScrollMargin {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for ScrollMargin {
    type Computed = Px;
    fn to_computed(&self, cx: &Context) -> Px {
        Px(self.0.compute(cx, Range::All).resolve(0.0))
    }
}

impl ToCss for Px {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push_str("px");
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum AutoOrOf<L> {
    Auto,
    Value(L),
}

pub type ScrollPadding = AutoOrOf<LengthPercentage>;
pub type ComputedScrollPadding = AutoOrOf<ComputedLp>;

impl Parse for ScrollPadding {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(AutoOrOf::Auto);
        }
        Ok(AutoOrOf::Value(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
    }
}

impl<L: ToCss> ToCss for AutoOrOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            AutoOrOf::Auto => dest.push_str("auto"),
            AutoOrOf::Value(l) => l.to_css(dest),
        }
    }
}

impl ToComputed for ScrollPadding {
    type Computed = ComputedScrollPadding;
    fn to_computed(&self, cx: &Context) -> ComputedScrollPadding {
        match self {
            AutoOrOf::Auto => AutoOrOf::Auto,
            AutoOrOf::Value(l) => AutoOrOf::Value(l.compute(cx, Range::NonNegative)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapAxis {
    X,
    Y,
    Block,
    Inline,
    Both,
    Pair,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollSnapType {
    None,
    Axis(SnapAxis, bool),
}

impl Parse for ScrollSnapType {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let axis = match input.expect_ident()?.to_ascii_lowercase().as_str() {
            "none" => return Ok(ScrollSnapType::None),
            "x" => SnapAxis::X,
            "y" => SnapAxis::Y,
            "block" => SnapAxis::Block,
            "inline" => SnapAxis::Inline,
            "both" => SnapAxis::Both,
            "pair" => SnapAxis::Pair,
            _ => return invalid(),
        };
        let mandatory = input
            .try_parse(|i| match i.expect_ident()?.to_ascii_lowercase().as_str() {
                "mandatory" => Ok(true),
                "proximity" => Ok(false),
                _ => invalid(),
            })
            .unwrap_or(false);
        Ok(ScrollSnapType::Axis(axis, mandatory))
    }
}

impl ToCss for ScrollSnapType {
    fn to_css(&self, dest: &mut String) {
        match self {
            ScrollSnapType::None => dest.push_str("none"),
            ScrollSnapType::Axis(axis, mandatory) => {
                dest.push_str(match axis {
                    SnapAxis::X => "x",
                    SnapAxis::Y => "y",
                    SnapAxis::Block => "block",
                    SnapAxis::Inline => "inline",
                    SnapAxis::Both => "both",
                    SnapAxis::Pair => "pair",
                });
                if *mandatory {
                    dest.push_str(" mandatory");
                }
            }
        }
    }
}

impl ToComputed for ScrollSnapType {
    type Computed = ScrollSnapType;
    fn to_computed(&self, _cx: &Context) -> ScrollSnapType {
        *self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapAlign {
    None,
    Start,
    End,
    Center,
}

impl SnapAlign {
    fn parse(input: &mut Parser) -> PResult<SnapAlign> {
        Ok(match input.expect_ident()?.to_ascii_lowercase().as_str() {
            "none" => SnapAlign::None,
            "start" => SnapAlign::Start,
            "end" => SnapAlign::End,
            "center" => SnapAlign::Center,
            _ => return invalid(),
        })
    }

    fn name(self) -> &'static str {
        match self {
            SnapAlign::None => "none",
            SnapAlign::Start => "start",
            SnapAlign::End => "end",
            SnapAlign::Center => "center",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScrollSnapAlign {
    pub block: SnapAlign,
    pub inline: SnapAlign,
}

impl Parse for ScrollSnapAlign {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let block = SnapAlign::parse(input)?;
        let inline = input.try_parse(SnapAlign::parse).unwrap_or(block);
        Ok(ScrollSnapAlign { block, inline })
    }
}

impl ToCss for ScrollSnapAlign {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(self.block.name());
        if self.inline != self.block {
            dest.push(' ');
            dest.push_str(self.inline.name());
        }
    }
}

impl ToComputed for ScrollSnapAlign {
    type Computed = ScrollSnapAlign;
    fn to_computed(&self, _cx: &Context) -> ScrollSnapAlign {
        *self
    }
}

resolved_as_computed!(Px, ComputedScrollPadding, ScrollSnapType, ScrollSnapAlign);
