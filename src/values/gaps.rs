use cssparser::Parser;

use super::border::LineWidth;
use super::calc::ComputedLp;
use super::color::Color;
use super::length::{LengthPercentage, Range};
use super::number::IntegerOrCalc;
use super::{Context, PResult, Parse, ResolveContext, ToComputed, ToCss, ToResolved, invalid};
use crate::limits;
use crate::properties::keywords::BorderStyle;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Count(pub i32);

impl ToCss for Count {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(&self.0.to_string());
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum RepeatCount<N> {
    Auto,
    Times(N),
}

#[derive(Clone, PartialEq, Debug)]
pub enum GapItem<T, N> {
    Value(T),
    Repeat(RepeatCount<N>, Vec<T>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct GapList<T, N = IntegerOrCalc>(pub Vec<GapItem<T, N>>);

pub type LineWidthList = GapList<LineWidth>;
pub type LineStyleList = GapList<BorderStyle>;
pub type LineColorList = GapList<Color>;

impl<T, N> GapList<T, N> {
    pub fn single(value: T) -> Self {
        GapList(vec![GapItem::Value(value)])
    }

    pub fn as_single(&self) -> Option<&T> {
        match self.0.as_slice() {
            [GapItem::Value(v)] => Some(v),
            _ => None,
        }
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.iter().flat_map(|item| match item {
            GapItem::Value(value) => std::slice::from_ref(value),
            GapItem::Repeat(_, values) => values.as_slice(),
        })
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().flat_map(|item| match item {
            GapItem::Value(value) => std::slice::from_mut(value),
            GapItem::Repeat(_, values) => values.as_mut_slice(),
        })
    }

    pub fn shape(&self) -> Vec<(Option<&RepeatCount<N>>, usize)> {
        self.0
            .iter()
            .map(|item| match item {
                GapItem::Value(_) => (None, 1),
                GapItem::Repeat(count, values) => (Some(count), values.len()),
            })
            .collect()
    }
}

fn repeat_count(input: &mut Parser) -> PResult<RepeatCount<IntegerOrCalc>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(RepeatCount::Auto);
    }
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v < 1 => invalid(),
        IntegerOrCalc::Value(v) => Ok(RepeatCount::Times(IntegerOrCalc::Value(v.min(limits::GAP_REPEAT)))),
        n => Ok(RepeatCount::Times(n)),
    }
}

pub fn parse_gap_list<T>(input: &mut Parser, mut one: impl FnMut(&mut Parser) -> PResult<T>) -> PResult<GapList<T>> {
    let mut items = Vec::new();
    let mut values = 0usize;
    let mut autos = 0usize;
    loop {
        let repeat = input.try_parse(|i| {
            i.expect_function_matching("repeat")?;
            i.parse_nested_block(|i| {
                let count = repeat_count(i)?;
                i.expect_comma()?;
                let list = i.parse_comma_separated(|i| {
                    values = values.saturating_add(1);
                    if values > limits::GAP_LIST_VALUES {
                        return invalid();
                    }
                    one(i)
                })?;
                Ok(GapItem::Repeat(count, list))
            })
        });
        let item = match repeat {
            Ok(item) => item,
            Err(_) => {
                values = values.saturating_add(1);
                if values > limits::GAP_LIST_VALUES {
                    return invalid();
                }
                GapItem::Value(one(input)?)
            }
        };
        if matches!(item, GapItem::Repeat(RepeatCount::Auto, _)) {
            autos += 1;
            if autos > 1 {
                return invalid();
            }
        }
        items.push(item);
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    Ok(GapList(items))
}

impl<T: Parse> Parse for GapList<T> {
    fn parse(input: &mut Parser) -> PResult<Self> {
        parse_gap_list(input, T::parse)
    }
}

fn write_list<T>(items: &[GapItem<T, impl ToCss>], dest: &mut String, mut one: impl FnMut(&T, &mut String)) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            dest.push_str(", ");
        }
        match item {
            GapItem::Value(v) => one(v, dest),
            GapItem::Repeat(count, values) => {
                dest.push_str("repeat(");
                match count {
                    RepeatCount::Auto => dest.push_str("auto"),
                    RepeatCount::Times(n) => n.to_css(dest),
                }
                for v in values {
                    dest.push_str(", ");
                    one(v, dest);
                }
                dest.push(')');
            }
        }
    }
}

impl<T: ToCss, N: ToCss> ToCss for GapList<T, N> {
    fn to_css(&self, dest: &mut String) {
        write_list(&self.0, dest, |v, dest| v.to_css(dest));
    }
}

impl<T: ToResolved> ToResolved for GapList<T, Count> {
    fn to_resolved(&self, cx: &ResolveContext, dest: &mut String) {
        write_list(&self.0, dest, |v, dest| v.to_resolved(cx, dest));
    }
}

impl<T: ToComputed> ToComputed for GapList<T> {
    type Computed = GapList<T::Computed, Count>;
    fn to_computed(&self, cx: &Context) -> Self::Computed {
        GapList(
            self.0
                .iter()
                .map(|item| match item {
                    GapItem::Value(v) => GapItem::Value(v.to_computed(cx)),
                    GapItem::Repeat(count, values) => GapItem::Repeat(
                        match count {
                            RepeatCount::Auto => RepeatCount::Auto,
                            RepeatCount::Times(n) => RepeatCount::Times(Count(n.compute(cx).clamp(1, limits::GAP_REPEAT))),
                        },
                        values.iter().map(|v| v.to_computed(cx)).collect(),
                    ),
                })
                .collect(),
        )
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum InsetValue {
    Length(LengthPercentage),
    OverlapJoin,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ComputedInsetValue {
    Length(ComputedLp),
    OverlapJoin,
}

impl Parse for InsetValue {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("overlap-join")).is_ok() {
            return Ok(InsetValue::OverlapJoin);
        }
        Ok(InsetValue::Length(LengthPercentage::parse_with(input, Range::All, true)?))
    }
}

impl ToCss for InsetValue {
    fn to_css(&self, dest: &mut String) {
        match self {
            InsetValue::Length(l) => l.to_css(dest),
            InsetValue::OverlapJoin => dest.push_str("overlap-join"),
        }
    }
}

impl ToComputed for InsetValue {
    type Computed = ComputedInsetValue;
    fn to_computed(&self, cx: &Context) -> ComputedInsetValue {
        match self {
            InsetValue::Length(l) => ComputedInsetValue::Length(l.compute(cx, Range::All)),
            InsetValue::OverlapJoin => ComputedInsetValue::OverlapJoin,
        }
    }
}

impl ToCss for ComputedInsetValue {
    fn to_css(&self, dest: &mut String) {
        match self {
            ComputedInsetValue::Length(l) => l.to_css(dest),
            ComputedInsetValue::OverlapJoin => dest.push_str("overlap-join"),
        }
    }
}

super::resolved_as_computed!(ComputedInsetValue);
