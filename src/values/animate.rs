use super::ToComputed;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Procedure {
    Interpolate { progress: f64 },
    Add,
    Accumulate { count: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotAnimatable;

pub trait Animated: ToComputed {
    fn animate(a: &Self::Computed, b: &Self::Computed, procedure: Procedure) -> Result<Self::Computed, NotAnimatable>;
}

macro_rules! discrete_for_now {
    ($($ty:ident),* $(,)?) => {
        $(impl Animated for super::$ty {
            fn animate(_: &Self::Computed, _: &Self::Computed, _: Procedure) -> Result<Self::Computed, NotAnimatable> {
                Err(NotAnimatable)
            }
        })*
    };
}

discrete_for_now!(
    AspectRatio,
    AutoColor,
    BaselineShift,
    BorderClip,
    BorderImageOutset,
    BorderImageSlice,
    BorderImageWidth,
    BorderShape,
    BorderSpacing,
    BoxShadow,
    CaretColor,
    ClipPath,
    ClipRect,
    Color,
    ColumnCount,
    ColumnWidth,
    ContainIntrinsic,
    Coordinate,
    Corner,
    CornerShape,
    DashArray,
    Filter,
    FitTolerance,
    FlexBasis,
    FontSize,
    FontSizeAdjust,
    FontStyle,
    FontVariationSettings,
    FontWeight,
    FontWidth,
    ForegroundColor,
    Gap,
    HyphenateLimitChars,
    InitialLetter,
    InitialLetterWrap,
    InsetValue,
    Integer,
    LetterSpacing,
    LineColorList,
    LineHeight,
    LineWidth,
    LineWidthList,
    Margin,
    MathDepth,
    MaxSize,
    NonNegativeNumber,
    ObjectViewBox,
    OffsetAnchor,
    OffsetDistance,
    OffsetPath,
    OffsetPosition,
    OffsetRotate,
    Opacity,
    OutlineOffset,
    OverflowClipMargin,
    Padding,
    Paint,
    PathData,
    Perspective,
    PositionPair,
    PositionsX,
    PositionsY,
    PositiveInteger,
    Radius,
    Rotate,
    Scale,
    ScrollMargin,
    ScrollPadding,
    ScrollbarColor,
    ShapeOutside,
    Size,
    Sizes,
    StrokeDashoffset,
    StrokeWidth,
    TabSize,
    TextDecorationInset,
    TextIndent,
    TextShadow,
    TextSizeAdjust,
    Thickness,
    Transform,
    TransformOrigin,
    Translate,
    WordSpacing,
    ZIndex,
    Zoom,
);
