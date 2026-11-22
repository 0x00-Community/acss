use cssparser::Parser;

use super::background::{ComputedPosition, List, Position, PositionComponent, PositionX, PositionY, Side, keyword_item};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};

keyword_item!(MaskMode { "match-source" => MatchSource, "alpha" => Alpha, "luminance" => Luminance });
keyword_item!(CoordBox {
    "content-box" => ContentBox,
    "padding-box" => PaddingBox,
    "border-box" => BorderBox,
    "fill-box" => FillBox,
    "stroke-box" => StrokeBox,
    "view-box" => ViewBox,
});
keyword_item!(MaskClip {
    "content-box" => ContentBox,
    "padding-box" => PaddingBox,
    "border-box" => BorderBox,
    "fill-box" => FillBox,
    "stroke-box" => StrokeBox,
    "view-box" => ViewBox,
    "no-clip" => NoClip,
});
keyword_item!(Composite { "add" => Add, "subtract" => Subtract, "intersect" => Intersect, "exclude" => Exclude });

pub type MaskModes = List<MaskMode>;
pub type MaskOrigins = List<CoordBox>;
pub type MaskClips = List<MaskClip>;
pub type Composites = List<Composite>;
pub type MaskPositionsX = List<MaskPositionX>;
pub type MaskPositionsY = List<MaskPositionY>;

pub fn physical(position: &Position) -> bool {
    !matches!(position.component, PositionComponent::Side(Side::LogicalStart | Side::LogicalEnd, _))
}

#[derive(Clone, PartialEq, Debug)]
pub struct MaskPositionX(pub PositionX);

#[derive(Clone, PartialEq, Debug)]
pub struct MaskPositionY(pub PositionY);

impl Parse for MaskPositionX {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let x = PositionX::parse(input)?;
        if physical(&x.0) { Ok(MaskPositionX(x)) } else { invalid() }
    }
}

impl Parse for MaskPositionY {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let y = PositionY::parse(input)?;
        if physical(&y.0) { Ok(MaskPositionY(y)) } else { invalid() }
    }
}

impl ToCss for MaskPositionX {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToCss for MaskPositionY {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToComputed for MaskPositionX {
    type Computed = ComputedPosition;
    fn to_computed(&self, cx: &Context) -> ComputedPosition {
        self.0.to_computed(cx)
    }
}

impl ToComputed for MaskPositionY {
    type Computed = ComputedPosition;
    fn to_computed(&self, cx: &Context) -> ComputedPosition {
        self.0.to_computed(cx)
    }
}

resolved_as_computed!(Composite, CoordBox, MaskClip, MaskMode);
