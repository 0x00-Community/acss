use cssparser::{Parser, Token};

use super::calc::{ComputedLp, Leaf, Node, Unit, simplify};
use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};
use crate::limits;

#[derive(Clone, PartialEq, Debug)]
pub struct List<T>(pub Vec<T>);

impl<T: Parse> Parse for List<T> {
    fn parse(input: &mut Parser) -> PResult<Self> {
        List::parse_with(input, T::parse)
    }
}

impl<T> List<T> {
    pub(super) fn parse_with(input: &mut Parser, item: impl Fn(&mut Parser) -> PResult<T>) -> PResult<Self> {
        let mut items = Vec::new();
        loop {
            if items.len() == limits::BACKGROUND_LAYERS {
                return invalid();
            }
            items.push(item(input)?);
            if input.try_parse(|i| i.expect_comma()).is_err() {
                return Ok(List(items));
            }
        }
    }
}

impl<T: ToCss> ToCss for List<T> {
    fn to_css(&self, dest: &mut String) {
        for (i, item) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            item.to_css(dest);
        }
    }
}

impl<T: ToComputed> ToComputed for List<T> {
    type Computed = List<T::Computed>;
    fn to_computed(&self, cx: &Context) -> List<T::Computed> {
        List(self.0.iter().map(|item| item.to_computed(cx)).collect())
    }
}

impl<T: super::ToResolved> super::ToResolved for List<T> {
    fn to_resolved(&self, cx: &super::ResolveContext, dest: &mut String) {
        for (i, item) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push_str(", ");
            }
            item.to_resolved(cx, dest);
        }
    }
}

macro_rules! keyword_item {
    ($name:ident { $($word:literal => $variant:ident),* $(,)? }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name {
            $($variant,)*
        }

        impl $name {
            pub fn keyword(self) -> &'static str {
                match self {
                    $($name::$variant => $word,)*
                }
            }

            pub fn from_keyword(word: &str) -> Option<$name> {
                $(if word.eq_ignore_ascii_case($word) {
                    return Some($name::$variant);
                })*
                None
            }
        }

        impl Parse for $name {
            fn parse(input: &mut Parser) -> PResult<Self> {
                let ident = input.expect_ident()?;
                $name::from_keyword(ident).ok_or_else(|| cssparser::ParseError::custom(()))
            }
        }

        impl ToCss for $name {
            fn to_css(&self, dest: &mut String) {
                dest.push_str(self.keyword());
            }
        }

        impl ToComputed for $name {
            type Computed = $name;
            fn to_computed(&self, _cx: &Context) -> $name {
                *self
            }
        }
    };
}

pub(crate) use keyword_item;

keyword_item!(Attachment { "scroll" => Scroll, "fixed" => Fixed, "local" => Local });
keyword_item!(VisualBox { "border-box" => BorderBox, "padding-box" => PaddingBox, "content-box" => ContentBox });
keyword_item!(RepeatKeyword { "repeat" => Repeat, "space" => Space, "round" => Round, "no-repeat" => NoRepeat });
keyword_item!(BlendMode {
    "normal" => Normal,
    "multiply" => Multiply,
    "screen" => Screen,
    "overlay" => Overlay,
    "darken" => Darken,
    "lighten" => Lighten,
    "color-dodge" => ColorDodge,
    "color-burn" => ColorBurn,
    "hard-light" => HardLight,
    "soft-light" => SoftLight,
    "difference" => Difference,
    "exclusion" => Exclusion,
    "hue" => Hue,
    "saturation" => Saturation,
    "color" => Color,
    "luminosity" => Luminosity,
});

pub type Attachments = List<Attachment>;
pub type Origins = List<VisualBox>;
pub type BlendModes = List<BlendMode>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Repeat {
    pub x: RepeatKeyword,
    pub y: RepeatKeyword,
}

impl Parse for Repeat {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let ident = input.expect_ident()?.clone();
        if ident.eq_ignore_ascii_case("repeat-x") {
            return Ok(Repeat { x: RepeatKeyword::Repeat, y: RepeatKeyword::NoRepeat });
        }
        if ident.eq_ignore_ascii_case("repeat-y") {
            return Ok(Repeat { x: RepeatKeyword::NoRepeat, y: RepeatKeyword::Repeat });
        }
        let x = RepeatKeyword::from_keyword(&ident).ok_or_else(|| cssparser::ParseError::custom(()))?;
        let y = input.try_parse(RepeatKeyword::parse).unwrap_or(x);
        Ok(Repeat { x, y })
    }
}

impl ToCss for Repeat {
    fn to_css(&self, dest: &mut String) {
        match (self.x, self.y) {
            (RepeatKeyword::Repeat, RepeatKeyword::NoRepeat) => dest.push_str("repeat-x"),
            (RepeatKeyword::NoRepeat, RepeatKeyword::Repeat) => dest.push_str("repeat-y"),
            (x, y) if x == y => dest.push_str(x.keyword()),
            (x, y) => {
                dest.push_str(x.keyword());
                dest.push(' ');
                dest.push_str(y.keyword());
            }
        }
    }
}

impl ToComputed for Repeat {
    type Computed = Repeat;
    fn to_computed(&self, _cx: &Context) -> Repeat {
        *self
    }
}

pub type Repeats = List<Repeat>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Clip {
    pub visual: Option<VisualBox>,
    pub border_area: bool,
    pub text: bool,
}

impl Parse for Clip {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(visual) = input.try_parse(VisualBox::parse) {
            return Ok(Clip { visual: Some(visual), border_area: false, text: false });
        }
        let mut clip = Clip { visual: None, border_area: false, text: false };
        for _ in 0..2 {
            if !clip.border_area && input.try_parse(|i| i.expect_ident_matching("border-area")).is_ok() {
                clip.border_area = true;
            } else if !clip.text && input.try_parse(|i| i.expect_ident_matching("text")).is_ok() {
                clip.text = true;
            }
        }
        if clip.border_area || clip.text { Ok(clip) } else { invalid() }
    }
}

impl ToCss for Clip {
    fn to_css(&self, dest: &mut String) {
        if let Some(v) = self.visual {
            dest.push_str(v.keyword());
            return;
        }
        let words: Vec<&str> = [(self.border_area, "border-area"), (self.text, "text")].into_iter().filter(|(on, _)| *on).map(|(_, w)| w).collect();
        dest.push_str(&words.join(" "));
    }
}

impl ToComputed for Clip {
    type Computed = Clip;
    fn to_computed(&self, _cx: &Context) -> Clip {
        *self
    }
}

pub type Clips = List<Clip>;

#[derive(Clone, PartialEq, Debug)]
pub enum SizeLength<L> {
    Auto,
    Lp(L),
}

impl<L: ToCss> ToCss for SizeLength<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            SizeLength::Auto => dest.push_str("auto"),
            SizeLength::Lp(l) => l.to_css(dest),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum SizeOf<L> {
    Cover,
    Contain,
    Explicit(SizeLength<L>, SizeLength<L>),
}

pub type Size = SizeOf<LengthPercentage>;
pub type ComputedSize = SizeOf<ComputedLp>;

fn size_length(input: &mut Parser) -> PResult<SizeLength<LengthPercentage>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(SizeLength::Auto);
    }
    Ok(SizeLength::Lp(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
}

impl Parse for Size {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("cover")).is_ok() {
            return Ok(SizeOf::Cover);
        }
        if input.try_parse(|i| i.expect_ident_matching("contain")).is_ok() {
            return Ok(SizeOf::Contain);
        }
        let width = size_length(input)?;
        let height = input.try_parse(size_length).unwrap_or(SizeLength::Auto);
        Ok(SizeOf::Explicit(width, height))
    }
}

impl<L: ToCss> ToCss for SizeOf<L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            SizeOf::Cover => dest.push_str("cover"),
            SizeOf::Contain => dest.push_str("contain"),
            SizeOf::Explicit(SizeLength::Auto, SizeLength::Auto) => dest.push_str("auto"),
            SizeOf::Explicit(w, h) => {
                w.to_css(dest);
                dest.push(' ');
                h.to_css(dest);
            }
        }
    }
}

impl ToComputed for Size {
    type Computed = ComputedSize;
    fn to_computed(&self, cx: &Context) -> ComputedSize {
        let length = |l: &SizeLength<LengthPercentage>| match l {
            SizeLength::Auto => SizeLength::Auto,
            SizeLength::Lp(lp) => SizeLength::Lp(lp.compute(cx, Range::NonNegative)),
        };
        match self {
            SizeOf::Cover => SizeOf::Cover,
            SizeOf::Contain => SizeOf::Contain,
            SizeOf::Explicit(w, h) => SizeOf::Explicit(length(w), length(h)),
        }
    }
}

pub type Sizes = List<Size>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Start,
    End,
    LogicalStart,
    LogicalEnd,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    X,
    Y,
}

impl Axis {
    fn side(self, word: &str) -> Option<Side> {
        let (start, end, logical_start, logical_end) = match self {
            Axis::X => ("left", "right", "x-start", "x-end"),
            Axis::Y => ("top", "bottom", "y-start", "y-end"),
        };
        [(start, Side::Start), (end, Side::End), (logical_start, Side::LogicalStart), (logical_end, Side::LogicalEnd)]
            .into_iter()
            .find(|(w, _)| word.eq_ignore_ascii_case(w))
            .map(|(_, s)| s)
    }

    fn word(self, side: Side) -> &'static str {
        match (self, side) {
            (Axis::X, Side::Start) => "left",
            (Axis::X, Side::End) => "right",
            (Axis::X, Side::LogicalStart) => "x-start",
            (Axis::X, Side::LogicalEnd) => "x-end",
            (Axis::Y, Side::Start) => "top",
            (Axis::Y, Side::End) => "bottom",
            (Axis::Y, Side::LogicalStart) => "y-start",
            (Axis::Y, Side::LogicalEnd) => "y-end",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum PositionComponent {
    Center,
    Lp(LengthPercentage),
    Side(Side, Option<LengthPercentage>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Position {
    pub axis: Axis,
    pub component: PositionComponent,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedPosition {
    Lp(ComputedLp),
    Logical(Axis, Side, Option<ComputedLp>),
}

impl Position {
    fn parse_axis(input: &mut Parser, axis: Axis) -> PResult<Position> {
        if input.try_parse(|i| i.expect_ident_matching("center")).is_ok() {
            return Ok(Position { axis, component: PositionComponent::Center });
        }
        if let Ok(side) = input.try_parse(|i| -> PResult<Side> {
            let ident = i.expect_ident()?.clone();
            axis.side(&ident).ok_or_else(|| cssparser::ParseError::custom(()))
        }) {
            let offset = input.try_parse(|i| LengthPercentage::parse_with(i, Range::All, true)).ok();
            return Ok(Position { axis, component: PositionComponent::Side(side, offset) });
        }
        Ok(Position { axis, component: PositionComponent::Lp(LengthPercentage::parse_with(input, Range::All, true)?) })
    }

    pub fn is_center(&self) -> bool {
        match self.component {
            PositionComponent::Center => true,
            PositionComponent::Lp(LengthPercentage::Percentage(part)) => part == 50.0,
            PositionComponent::Lp(_) | PositionComponent::Side(..) => false,
        }
    }

    pub fn x(component: PositionComponent) -> Position {
        Position { axis: Axis::X, component }
    }

    pub fn y(component: PositionComponent) -> Position {
        Position { axis: Axis::Y, component }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct PositionX(pub Position);

#[derive(Clone, PartialEq, Debug)]
pub struct PositionY(pub Position);

impl Parse for PositionX {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(PositionX(Position::parse_axis(input, Axis::X)?))
    }
}

impl Parse for PositionY {
    fn parse(input: &mut Parser) -> PResult<Self> {
        Ok(PositionY(Position::parse_axis(input, Axis::Y)?))
    }
}

impl ToCss for Position {
    fn to_css(&self, dest: &mut String) {
        match &self.component {
            PositionComponent::Center => dest.push_str("center"),
            PositionComponent::Lp(l) => l.to_css(dest),
            PositionComponent::Side(side, offset) => {
                dest.push_str(self.axis.word(*side));
                if let Some(o) = offset {
                    dest.push(' ');
                    o.to_css(dest);
                }
            }
        }
    }
}

impl ToCss for PositionX {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

impl ToCss for PositionY {
    fn to_css(&self, dest: &mut String) {
        self.0.to_css(dest);
    }
}

fn lp_node(lp: &ComputedLp) -> Node {
    match lp {
        ComputedLp::Px(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Px }),
        ComputedLp::Percent(v) => Node::Leaf(Leaf { value: *v, unit: Unit::Percent }),
        ComputedLp::Mixed { px, percent, .. } => {
            Node::Sum(vec![Node::Leaf(Leaf { value: *percent, unit: Unit::Percent }), Node::Leaf(Leaf { value: *px, unit: Unit::Px })])
        }
        ComputedLp::Tree(node, _) => (**node).clone(),
    }
}

fn parts(lp: &ComputedLp) -> Option<(f32, Option<f32>)> {
    match lp {
        ComputedLp::Px(v) => Some((*v, None)),
        ComputedLp::Percent(p) => Some((0.0, Some(*p))),
        ComputedLp::Mixed { px, percent, .. } => Some((*px, Some(*percent))),
        ComputedLp::Tree(..) => None,
    }
}

fn from_parts(px: f32, percent: Option<f32>) -> ComputedLp {
    match percent {
        None => ComputedLp::Px(super::finite(px)),
        Some(percent) if px == 0.0 => ComputedLp::Percent(super::finite(percent)),
        Some(percent) => ComputedLp::Mixed { px: super::finite(px), percent: super::finite(percent), range: super::length::Range::All },
    }
}

pub(crate) fn lp_add(a: &ComputedLp, b: &ComputedLp) -> ComputedLp {
    if let (Some((a_px, a_percent)), Some((b_px, b_percent))) = (parts(a), parts(b)) {
        let percent = match (a_percent, b_percent) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
        return from_parts(a_px + b_px, percent);
    }
    ComputedLp::from_node(simplify(Node::Sum(vec![lp_node(a), lp_node(b)]), &|l| l))
}

pub(crate) fn from_end(offset: &ComputedLp) -> ComputedLp {
    if let Some((px, percent)) = parts(offset) {
        return from_parts(-px, Some(100.0 - percent.unwrap_or(0.0)));
    }
    let node = Node::Sum(vec![Node::Leaf(Leaf { value: 100.0, unit: Unit::Percent }), Node::Negate(Box::new(lp_node(offset)))]);
    ComputedLp::from_node(simplify(node, &|l| l))
}

impl ToComputed for Position {
    type Computed = ComputedPosition;
    fn to_computed(&self, cx: &Context) -> ComputedPosition {
        let lp = |l: &LengthPercentage| l.compute(cx, Range::All);
        match &self.component {
            PositionComponent::Center => ComputedPosition::Lp(ComputedLp::Percent(50.0)),
            PositionComponent::Lp(l) => ComputedPosition::Lp(lp(l)),
            PositionComponent::Side(Side::Start, None) => ComputedPosition::Lp(ComputedLp::Percent(0.0)),
            PositionComponent::Side(Side::Start, Some(o)) => ComputedPosition::Lp(lp(o)),
            PositionComponent::Side(Side::End, None) => ComputedPosition::Lp(ComputedLp::Percent(100.0)),
            PositionComponent::Side(Side::End, Some(o)) => ComputedPosition::Lp(from_end(&lp(o))),
            PositionComponent::Side(side, offset) => ComputedPosition::Logical(self.axis, *side, offset.as_ref().map(lp)),
        }
    }
}

impl Position {
    pub fn to_computed_physical(&self, cx: &Context) -> ComputedPosition {
        let PositionComponent::Side(side @ (Side::LogicalStart | Side::LogicalEnd), offset) = &self.component else { return self.to_computed(cx) };
        let at_start = (*side == Side::LogicalStart) == starts_at_left_or_top(self.axis, cx.axes);
        let side = if at_start { Side::Start } else { Side::End };
        Position { axis: self.axis, component: PositionComponent::Side(side, offset.clone()) }.to_computed(cx)
    }
}

fn starts_at_left_or_top(axis: Axis, axes: crate::properties::WritingAxes) -> bool {
    use crate::properties::{LogicalSide, PhysicalSide};
    for side in [LogicalSide::InlineStart, LogicalSide::BlockStart] {
        match (axis, axes.physical(side)) {
            (Axis::X, PhysicalSide::Left) | (Axis::Y, PhysicalSide::Top) => return true,
            (Axis::X, PhysicalSide::Right) | (Axis::Y, PhysicalSide::Bottom) => return false,
            _ => {}
        }
    }
    true
}

impl ToComputed for PositionX {
    type Computed = ComputedPosition;
    fn to_computed(&self, cx: &Context) -> ComputedPosition {
        self.0.to_computed(cx)
    }
}

impl ToComputed for PositionY {
    type Computed = ComputedPosition;
    fn to_computed(&self, cx: &Context) -> ComputedPosition {
        self.0.to_computed(cx)
    }
}

impl ToCss for ComputedPosition {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedPosition::Lp(l) => l.to_css(dest),
            ComputedPosition::Logical(axis, side, offset) => {
                dest.push_str(axis.word(*side));
                if let Some(o) = offset {
                    dest.push(' ');
                    o.to_css(dest);
                }
            }
        }
    }
}

resolved_as_computed!(ComputedPosition, Repeat, Clip, ComputedSize, Attachment, VisualBox, BlendMode);

pub type PositionsX = List<PositionX>;
pub type PositionsY = List<PositionY>;

enum Item {
    Keyword(String),
    Lp(LengthPercentage),
}

fn item(input: &mut Parser) -> PResult<Item> {
    if let Ok(word) = input.try_parse(|i| {
        let ident = i.expect_ident()?.to_ascii_lowercase();
        if matches!(ident.as_str(), "left" | "right" | "top" | "bottom" | "center" | "x-start" | "x-end" | "y-start" | "y-end") { Ok(ident) } else { invalid() }
    }) {
        return Ok(Item::Keyword(word));
    }
    Ok(Item::Lp(LengthPercentage::parse_with(input, Range::All, true)?))
}

fn horizontal(word: &str) -> Option<Side> {
    Axis::X.side(word)
}

fn vertical(word: &str) -> Option<Side> {
    Axis::Y.side(word)
}

pub fn parse_bg_position(input: &mut Parser) -> PResult<(PositionX, PositionY)> {
    parse_position_with(input, true)
}

pub fn parse_position(input: &mut Parser) -> PResult<(PositionX, PositionY)> {
    parse_position_with(input, false)
}

fn parse_position_with(input: &mut Parser, three: bool) -> PResult<(PositionX, PositionY)> {
    let mut items = Vec::new();
    while items.len() < 4 {
        match input.try_parse(item) {
            Ok(i) => items.push(i),
            Err(_) => break,
        }
    }
    let center = || PositionComponent::Center;
    let keyword_component = |word: &str| -> PositionComponent {
        match horizontal(word).or_else(|| vertical(word)) {
            Some(side) => PositionComponent::Side(side, None),
            None => PositionComponent::Center,
        }
    };
    let pair = |x: PositionComponent, y: PositionComponent| Ok((PositionX(Position::x(x)), PositionY(Position::y(y))));
    match items.as_slice() {
        [Item::Lp(l)] => pair(PositionComponent::Lp(l.clone()), center()),
        [Item::Keyword(w)] if vertical(w).is_some() => pair(center(), keyword_component(w)),
        [Item::Keyword(w)] => pair(keyword_component(w), center()),
        [a, b] => {
            let x_ok = |i: &Item| matches!(i, Item::Lp(_)) || matches!(i, Item::Keyword(w) if horizontal(w).is_some() || w == "center");
            let y_ok = |i: &Item| matches!(i, Item::Lp(_)) || matches!(i, Item::Keyword(w) if vertical(w).is_some() || w == "center");
            let component = |i: &Item| match i {
                Item::Lp(l) => PositionComponent::Lp(l.clone()),
                Item::Keyword(w) => keyword_component(w),
            };
            if x_ok(a) && y_ok(b) {
                return pair(component(a), component(b));
            }
            if let (Item::Keyword(wa), Item::Keyword(wb)) = (a, b)
                && y_ok(a)
                && x_ok(b)
                && (vertical(wa).is_some() || horizontal(wb).is_some())
            {
                return pair(keyword_component(wb), keyword_component(wa));
            }
            invalid()
        }
        [_, _, _] if !three => invalid(),
        [_, _, _] | [_, _, _, _] => {
            let mut groups: Vec<(String, Option<LengthPercentage>)> = Vec::new();
            let mut iter = items.into_iter().peekable();
            while let Some(i) = iter.next() {
                let Item::Keyword(word) = i else { return invalid() };
                let offset = match iter.peek() {
                    Some(Item::Lp(_)) if word != "center" => match iter.next() {
                        Some(Item::Lp(l)) => Some(l),
                        _ => None,
                    },
                    _ => None,
                };
                groups.push((word, offset));
            }
            let [(wa, oa), (wb, ob)] = <[(String, Option<LengthPercentage>); 2]>::try_from(groups).map_err(|_| cssparser::ParseError::custom(()))?;
            let group = |o: Option<LengthPercentage>, side: Option<Side>| match side {
                Some(s) => PositionComponent::Side(s, o),
                None => PositionComponent::Center,
            };
            let a_vertical = vertical(&wa).is_some() || (wa == "center" && horizontal(&wb).is_some());
            let (xw, xo, yw, yo) = if a_vertical { (wb, ob, wa, oa) } else { (wa, oa, wb, ob) };
            if (xw != "center" && horizontal(&xw).is_none()) || (yw != "center" && vertical(&yw).is_none()) {
                return invalid();
            }
            let x = group(xo, horizontal(&xw));
            let y = group(yo, vertical(&yw));
            pair(x, y)
        }
        _ => invalid(),
    }
}

pub fn split_top_level(text: &str) -> Vec<String> {
    let mut parser = Parser::new(text);
    let mut parts = Vec::new();
    loop {
        let start = parser.position();
        let _ = parser.parse_until_before(cssparser::Delimiter::Comma, |i| {
            while i.next_including_whitespace_and_comments().is_ok() {}
            Ok::<(), cssparser::ParseError<()>>(())
        });
        parts.push(crate::properties::custom::trim_css(parser.slice_from(start)).to_owned());
        match parser.next() {
            Ok(Token::Comma) => continue,
            _ => return parts,
        }
    }
}
