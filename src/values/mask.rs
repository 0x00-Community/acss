use cssparser::Parser;

use super::background::{List, keyword_item};
use super::{Context, PResult, Parse, ToComputed, ToCss, resolved_as_computed};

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
pub type MaskPositions = List<super::transform::PositionPair>;

resolved_as_computed!(Composite, CoordBox, MaskClip, MaskMode);
