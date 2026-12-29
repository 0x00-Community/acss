use cssparser::{Parser, Token};

use super::calc::{Accept, Base, Calc, ComputedLp, Node, Unit, is_math_function, parse_math_function};
use super::length::{LengthPercentage, Range};
use super::number::IntegerOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, finite, invalid, resolved_as_computed, write_ident, write_number, write_string};
use crate::limits;
use crate::properties::CssWide;

#[derive(Clone, PartialEq, Debug)]
pub enum Flex {
    Value(f32),
    Calc(Box<Calc>),
}

pub(crate) fn parse_flex(input: &mut Parser) -> PResult<Flex> {
    let token = input.next()?.clone();
    match token {
        Token::Dimension { value, ref unit, .. } if Unit::from_name(unit).and_then(Unit::base) == Some(Base::Flex) && value >= 0.0 => Ok(Flex::Value(value)),
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            Ok(Flex::Calc(Box::new(parse_math_function(input, &name, Accept::Flex)?)))
        }
        _ => invalid(),
    }
}

impl Flex {
    pub(crate) fn compute(&self, cx: &Context) -> f32 {
        match self {
            Flex::Value(v) => *v,
            Flex::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) => finite(l.value).max(0.0),
                _ => 0.0,
            },
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum BreadthOf<L, F> {
    Length(L),
    Flex(F),
    MinContent,
    MaxContent,
    Auto,
}

pub type Breadth = BreadthOf<LengthPercentage, Flex>;
pub type ComputedBreadth = BreadthOf<ComputedLp, f32>;

fn breadth(input: &mut Parser, flexible: bool) -> PResult<Breadth> {
    if let Ok(keyword) = input.try_parse(|i| {
        let ident = i.expect_ident()?.clone();
        Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
            "min-content" => BreadthOf::MinContent,
            "max-content" => BreadthOf::MaxContent,
            "auto" => BreadthOf::Auto,
            _ => return invalid(),
        })
    }) {
        return Ok(keyword);
    }
    if flexible && let Ok(flex) = input.try_parse(parse_flex) {
        return Ok(BreadthOf::Flex(flex));
    }
    Ok(BreadthOf::Length(LengthPercentage::parse_with(input, Range::NonNegative, true)?))
}

impl ToCss for Flex {
    fn to_css(&self, dest: &mut String) {
        match self {
            Flex::Value(v) => {
                write_number(dest, *v);
                dest.push_str("fr");
            }
            Flex::Calc(c) => c.to_css(dest),
        }
    }
}

struct Fr(f32);

impl ToCss for Fr {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push_str("fr");
    }
}

fn write_breadth<L: ToCss, F>(dest: &mut String, b: &BreadthOf<L, F>, flex: impl Fn(&F, &mut String)) {
    match b {
        BreadthOf::Length(l) => l.to_css(dest),
        BreadthOf::Flex(f) => flex(f, dest),
        BreadthOf::MinContent => dest.push_str("min-content"),
        BreadthOf::MaxContent => dest.push_str("max-content"),
        BreadthOf::Auto => dest.push_str("auto"),
    }
}

impl ToCss for Breadth {
    fn to_css(&self, dest: &mut String) {
        write_breadth(dest, self, |f, d| f.to_css(d));
    }
}

impl ToCss for ComputedBreadth {
    fn to_css(&self, dest: &mut String) {
        write_breadth(dest, self, |f, d| Fr(*f).to_css(d));
    }
}

fn compute_breadth(b: &Breadth, cx: &Context) -> ComputedBreadth {
    match b {
        BreadthOf::Length(l) => BreadthOf::Length(l.compute(cx, Range::NonNegative)),
        BreadthOf::Flex(f) => BreadthOf::Flex(f.compute(cx)),
        BreadthOf::MinContent => BreadthOf::MinContent,
        BreadthOf::MaxContent => BreadthOf::MaxContent,
        BreadthOf::Auto => BreadthOf::Auto,
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TrackSizeOf<B, L> {
    Breadth(B),
    MinMax(B, B),
    FitContent(L),
}

pub type TrackSize = TrackSizeOf<Breadth, LengthPercentage>;
pub type ComputedTrackSize = TrackSizeOf<ComputedBreadth, ComputedLp>;

impl TrackSize {
    fn fixed(&self) -> bool {
        let definite = |b: &Breadth| matches!(b, BreadthOf::Length(_));
        match self {
            TrackSizeOf::Breadth(b) => definite(b),
            TrackSizeOf::MinMax(min, max) => definite(min) || definite(max),
            TrackSizeOf::FitContent(_) => false,
        }
    }
}

impl Parse for TrackSize {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(size) = input.try_parse(|i| {
            let name = i.expect_function()?.clone();
            match name.to_ascii_lowercase().as_str() {
                "minmax" => i.parse_nested_block(|i| {
                    let min = breadth(i, false)?;
                    i.expect_comma()?;
                    let max = breadth(i, true)?;
                    i.expect_exhausted()?;
                    Ok(TrackSizeOf::MinMax(min, max))
                }),
                "fit-content" => i.parse_nested_block(|i| {
                    let limit = LengthPercentage::parse_with(i, Range::NonNegative, true)?;
                    i.expect_exhausted()?;
                    Ok(TrackSizeOf::FitContent(limit))
                }),
                _ => invalid(),
            }
        }) {
            return Ok(size);
        }
        Ok(TrackSizeOf::Breadth(breadth(input, true)?))
    }
}

impl<B: ToCss, L: ToCss> ToCss for TrackSizeOf<B, L> {
    fn to_css(&self, dest: &mut String) {
        match self {
            TrackSizeOf::Breadth(b) => b.to_css(dest),
            TrackSizeOf::MinMax(min, max) => {
                dest.push_str("minmax(");
                min.to_css(dest);
                dest.push_str(", ");
                max.to_css(dest);
                dest.push(')');
            }
            TrackSizeOf::FitContent(l) => {
                dest.push_str("fit-content(");
                l.to_css(dest);
                dest.push(')');
            }
        }
    }
}

fn compute_size(size: &TrackSize, cx: &Context) -> ComputedTrackSize {
    match size {
        TrackSizeOf::Breadth(b) => TrackSizeOf::Breadth(compute_breadth(b, cx)),
        TrackSizeOf::MinMax(min, max) => TrackSizeOf::MinMax(compute_breadth(min, cx), compute_breadth(max, cx)),
        TrackSizeOf::FitContent(l) => TrackSizeOf::FitContent(l.compute(cx, Range::NonNegative)),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct TrackSizesOf<S>(pub Vec<S>);

pub type TrackSizes = TrackSizesOf<TrackSize>;
pub type ComputedTrackSizes = TrackSizesOf<ComputedTrackSize>;

impl Parse for TrackSizes {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let mut list = vec![TrackSize::parse(input)?];
        while let Ok(size) = input.try_parse(TrackSize::parse) {
            if list.len() == limits::GRID_TRACKS {
                return invalid();
            }
            list.push(size);
        }
        Ok(TrackSizesOf(list))
    }
}

impl<S: ToCss> ToCss for TrackSizesOf<S> {
    fn to_css(&self, dest: &mut String) {
        for (i, size) in self.0.iter().enumerate() {
            if i > 0 {
                dest.push(' ');
            }
            size.to_css(dest);
        }
    }
}

impl ToComputed for TrackSizes {
    type Computed = ComputedTrackSizes;
    fn to_computed(&self, cx: &Context) -> ComputedTrackSizes {
        TrackSizesOf(self.0.iter().map(|s| compute_size(s, cx)).collect())
    }
}

resolved_as_computed!(ComputedTrackSizes);

fn line_name(ident: &str) -> bool {
    CssWide::from_ident(ident).is_none() && !["span", "auto", "default"].iter().any(|k| ident.eq_ignore_ascii_case(k))
}

pub(crate) fn line_names(input: &mut Parser) -> PResult<Vec<String>> {
    input.expect_square_bracket_block()?;
    input.parse_nested_block(|i| {
        let mut names = Vec::new();
        while let Ok(ident) = i.try_parse(|i| i.expect_ident().cloned()) {
            if !line_name(&ident) || names.len() == limits::GRID_LINE_NAMES {
                return invalid();
            }
            names.push(ident.as_ref().to_owned());
        }
        i.expect_exhausted()?;
        Ok(names)
    })
}

fn write_names(dest: &mut String, names: &[String]) {
    dest.push('[');
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        write_ident(dest, name);
    }
    dest.push(']');
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RepeatCountOf<N> {
    Times(N),
    AutoFill,
    AutoFit,
}

pub type RepeatCount = RepeatCountOf<i32>;
pub type SpecifiedRepeatCount = RepeatCountOf<IntegerOrCalc>;

impl SpecifiedRepeatCount {
    fn compute(&self, cx: &Context) -> RepeatCount {
        match self {
            RepeatCountOf::Times(n) => RepeatCountOf::Times(n.compute(cx).clamp(1, limits::GRID_REPEAT)),
            RepeatCountOf::AutoFill => RepeatCountOf::AutoFill,
            RepeatCountOf::AutoFit => RepeatCountOf::AutoFit,
        }
    }
}

fn repeat_count(input: &mut Parser) -> PResult<SpecifiedRepeatCount> {
    if let Ok(keyword) = input.try_parse(|i| {
        let ident = i.expect_ident()?.clone();
        Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
            "auto-fill" => RepeatCountOf::AutoFill,
            "auto-fit" => RepeatCountOf::AutoFit,
            _ => return invalid(),
        })
    }) {
        return Ok(keyword);
    }
    match IntegerOrCalc::parse(input)? {
        IntegerOrCalc::Value(v) if v >= 1 => Ok(RepeatCountOf::Times(IntegerOrCalc::Value(v.min(limits::GRID_REPEAT)))),
        IntegerOrCalc::Value(_) => invalid(),
        calc => Ok(RepeatCountOf::Times(calc)),
    }
}

impl<N: ToCss> ToCss for RepeatCountOf<N> {
    fn to_css(&self, dest: &mut String) {
        match self {
            RepeatCountOf::Times(n) => n.to_css(dest),
            RepeatCountOf::AutoFill => dest.push_str("auto-fill"),
            RepeatCountOf::AutoFit => dest.push_str("auto-fit"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TrackItem<S, N = i32> {
    Names(Vec<String>),
    Size(S),
    Repeat(RepeatCountOf<N>, Vec<TrackItem<S, N>>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum NameItem<N = i32> {
    Names(Vec<String>),
    Repeat(RepeatCountOf<N>, Vec<Vec<String>>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum GridTemplateOf<S, N = i32> {
    None,
    Tracks(Vec<TrackItem<S, N>>),
    Subgrid(Vec<NameItem<N>>),
}

pub type GridTemplate = GridTemplateOf<TrackSize, IntegerOrCalc>;
pub type ComputedGridTemplate = GridTemplateOf<ComputedTrackSize>;

struct TrackListState {
    items: usize,
    auto_repeat: bool,
    all_fixed: bool,
    tracks: bool,
}

fn track_items(input: &mut Parser, state: &mut TrackListState, nested: bool) -> PResult<Vec<TrackItem<TrackSize, IntegerOrCalc>>> {
    let mut out: Vec<TrackItem<TrackSize, IntegerOrCalc>> = Vec::new();
    let mut after_names = false;
    let mut tracks_here = false;
    loop {
        state.items += 1;
        if state.items > limits::GRID_TRACKS {
            return invalid();
        }
        if let Ok(names) = input.try_parse(line_names) {
            if after_names {
                return invalid();
            }
            after_names = true;
            if !names.is_empty() {
                out.push(TrackItem::Names(names));
            }
            continue;
        }
        if !nested
            && let Ok(repeat) = input.try_parse(|i| {
                i.expect_function_matching("repeat")?;
                i.parse_nested_block(|i| {
                    let count = repeat_count(i)?;
                    i.expect_comma()?;
                    let automatic = !matches!(count, RepeatCountOf::Times(_));
                    let mut inner = TrackListState { items: state.items, auto_repeat: false, all_fixed: true, tracks: false };
                    let items = track_items(i, &mut inner, true)?;
                    i.expect_exhausted()?;
                    if !inner.tracks {
                        return invalid();
                    }
                    Ok((count, items, automatic, inner.all_fixed, inner.items))
                })
            })
        {
            let (count, items, automatic, fixed, seen) = repeat;
            state.items = seen;
            if automatic {
                if state.auto_repeat {
                    return invalid();
                }
                state.auto_repeat = true;
            } else {
                state.all_fixed &= fixed;
            }
            state.tracks = true;
            tracks_here = true;
            after_names = false;
            out.push(TrackItem::Repeat(count, items));
            continue;
        }
        if let Ok(size) = input.try_parse(TrackSize::parse) {
            state.all_fixed &= size.fixed();
            state.tracks = true;
            tracks_here = true;
            after_names = false;
            out.push(TrackItem::Size(size));
            continue;
        }
        break;
    }
    if !tracks_here {
        return invalid();
    }
    Ok(out)
}

fn name_items(input: &mut Parser) -> PResult<Vec<NameItem<IntegerOrCalc>>> {
    let mut out = Vec::new();
    let mut auto_repeat = false;
    loop {
        if out.len() == limits::GRID_TRACKS {
            return invalid();
        }
        if let Ok(names) = input.try_parse(line_names) {
            out.push(NameItem::Names(names));
            continue;
        }
        if let Ok((count, lists)) = input.try_parse(|i| {
            i.expect_function_matching("repeat")?;
            i.parse_nested_block(|i| {
                let count = repeat_count(i)?;
                if count == RepeatCountOf::AutoFit {
                    return invalid();
                }
                i.expect_comma()?;
                let mut lists = vec![line_names(i)?];
                while let Ok(names) = i.try_parse(line_names) {
                    if lists.len() == limits::GRID_TRACKS {
                        return invalid();
                    }
                    lists.push(names);
                }
                i.expect_exhausted()?;
                Ok((count, lists))
            })
        }) {
            if count == RepeatCountOf::AutoFill {
                if auto_repeat {
                    return invalid();
                }
                auto_repeat = true;
            }
            out.push(NameItem::Repeat(count, lists));
            continue;
        }
        return Ok(out);
    }
}

impl Parse for GridTemplate {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(GridTemplateOf::None);
        }
        if input.try_parse(|i| i.expect_ident_matching("subgrid")).is_ok() {
            return Ok(GridTemplateOf::Subgrid(name_items(input)?));
        }
        let mut state = TrackListState { items: 0, auto_repeat: false, all_fixed: true, tracks: false };
        let items = track_items(input, &mut state, false)?;
        if state.auto_repeat && !state.all_fixed {
            return invalid();
        }
        Ok(GridTemplateOf::Tracks(items))
    }
}

fn write_items<S: ToCss, N: ToCss>(dest: &mut String, items: &[TrackItem<S, N>]) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        match item {
            TrackItem::Names(names) => write_names(dest, names),
            TrackItem::Size(size) => size.to_css(dest),
            TrackItem::Repeat(count, inner) => {
                dest.push_str("repeat(");
                count.to_css(dest);
                dest.push_str(", ");
                write_items(dest, inner);
                dest.push(')');
            }
        }
    }
}

impl<S: ToCss, N: ToCss> ToCss for GridTemplateOf<S, N> {
    fn to_css(&self, dest: &mut String) {
        match self {
            GridTemplateOf::None => dest.push_str("none"),
            GridTemplateOf::Tracks(items) => write_items(dest, items),
            GridTemplateOf::Subgrid(items) => {
                dest.push_str("subgrid");
                for item in items {
                    dest.push(' ');
                    match item {
                        NameItem::Names(names) => write_names(dest, names),
                        NameItem::Repeat(count, lists) => {
                            dest.push_str("repeat(");
                            count.to_css(dest);
                            dest.push_str(", ");
                            for (i, names) in lists.iter().enumerate() {
                                if i > 0 {
                                    dest.push(' ');
                                }
                                write_names(dest, names);
                            }
                            dest.push(')');
                        }
                    }
                }
            }
        }
    }
}

fn compute_items(items: &[TrackItem<TrackSize, IntegerOrCalc>], cx: &Context) -> Vec<TrackItem<ComputedTrackSize>> {
    items
        .iter()
        .map(|item| match item {
            TrackItem::Names(names) => TrackItem::Names(names.clone()),
            TrackItem::Size(size) => TrackItem::Size(compute_size(size, cx)),
            TrackItem::Repeat(count, inner) => TrackItem::Repeat(count.compute(cx), compute_items(inner, cx)),
        })
        .collect()
}

fn compute_names(items: &[NameItem<IntegerOrCalc>], cx: &Context) -> Vec<NameItem> {
    items
        .iter()
        .map(|item| match item {
            NameItem::Names(names) => NameItem::Names(names.clone()),
            NameItem::Repeat(count, lists) => NameItem::Repeat(count.compute(cx), lists.clone()),
        })
        .collect()
}

impl ToComputed for GridTemplate {
    type Computed = ComputedGridTemplate;
    fn to_computed(&self, cx: &Context) -> ComputedGridTemplate {
        match self {
            GridTemplateOf::None => GridTemplateOf::None,
            GridTemplateOf::Tracks(items) => GridTemplateOf::Tracks(compute_items(items, cx)),
            GridTemplateOf::Subgrid(items) => GridTemplateOf::Subgrid(compute_names(items, cx)),
        }
    }
}

resolved_as_computed!(ComputedGridTemplate);

#[derive(Clone, PartialEq, Debug)]
pub enum GridLineOf<N> {
    Auto,
    Line { span: bool, number: Option<N>, name: Option<String> },
}

pub type GridLine = GridLineOf<IntegerOrCalc>;
pub type ComputedGridLine = GridLineOf<i32>;

impl GridLine {
    pub fn implied_end(&self) -> GridLine {
        match self {
            GridLineOf::Line { span: false, number: None, name: Some(_) } => self.clone(),
            _ => GridLineOf::Auto,
        }
    }
}

impl Parse for GridLine {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            return Ok(GridLineOf::Auto);
        }
        let (mut span, mut number, mut name) = (false, None, None);
        loop {
            if !span && input.try_parse(|i| i.expect_ident_matching("span")).is_ok() {
                if number.is_some() || name.is_some() {
                    span = true;
                    break;
                }
                span = true;
            } else if number.is_none()
                && let Ok(n) = input.try_parse(IntegerOrCalc::parse)
            {
                number = Some(n);
            } else if name.is_none()
                && let Ok(ident) = input.try_parse(|i| i.expect_ident().cloned())
            {
                if !line_name(&ident) {
                    return invalid();
                }
                name = Some(ident.as_ref().to_owned());
            } else {
                break;
            }
        }
        match &number {
            Some(IntegerOrCalc::Value(0)) => return invalid(),
            Some(IntegerOrCalc::Value(v)) if span && *v < 0 => return invalid(),
            None if name.is_none() => return invalid(),
            _ => {}
        }
        if span && name.is_some() && matches!(number, Some(IntegerOrCalc::Value(1))) {
            number = None;
        }
        Ok(GridLineOf::Line { span, number, name })
    }
}

fn write_line<N>(dest: &mut String, span: bool, number: &Option<N>, name: &Option<String>, write: impl Fn(&N, &mut String)) {
    let mut first = true;
    let mut space = |dest: &mut String| {
        if !first {
            dest.push(' ');
        }
        first = false;
    };
    if span {
        space(dest);
        dest.push_str("span");
    }
    if let Some(n) = number {
        space(dest);
        write(n, dest);
    }
    if let Some(name) = name {
        space(dest);
        write_ident(dest, name);
    }
}

impl ToCss for GridLine {
    fn to_css(&self, dest: &mut String) {
        match self {
            GridLineOf::Auto => dest.push_str("auto"),
            GridLineOf::Line { span, number, name } => write_line(dest, *span, number, name, |n, d| n.to_css(d)),
        }
    }
}

impl ToComputed for GridLine {
    type Computed = ComputedGridLine;
    fn to_computed(&self, cx: &Context) -> ComputedGridLine {
        match self {
            GridLineOf::Auto => GridLineOf::Auto,
            GridLineOf::Line { span, number, name } => {
                let number = number.as_ref().map(|n| {
                    let v = n.compute(cx);
                    if *span { v.max(1) } else { v }
                });
                let number = number.filter(|n| !(*span && name.is_some() && *n == 1));
                GridLineOf::Line { span: *span, number, name: name.clone() }
            }
        }
    }
}

impl ToCss for ComputedGridLine {
    fn to_css(&self, dest: &mut String) {
        match self {
            GridLineOf::Auto => dest.push_str("auto"),
            GridLineOf::Line { span, number, name } => write_line(dest, *span, number, name, |n, d| d.push_str(&n.to_string())),
        }
    }
}

resolved_as_computed!(ComputedGridLine);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GridAutoFlow {
    pub column: bool,
    pub dense: bool,
}

impl Parse for GridAutoFlow {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let (mut axis, mut dense) = (None, false);
        for _ in 0..2 {
            if axis.is_none() && input.try_parse(|i| i.expect_ident_matching("row")).is_ok() {
                axis = Some(false);
            } else if axis.is_none() && input.try_parse(|i| i.expect_ident_matching("column")).is_ok() {
                axis = Some(true);
            } else if !dense && input.try_parse(|i| i.expect_ident_matching("dense")).is_ok() {
                dense = true;
            }
        }
        if axis.is_none() && !dense {
            return invalid();
        }
        Ok(GridAutoFlow { column: axis.unwrap_or(false), dense })
    }
}

impl ToCss for GridAutoFlow {
    fn to_css(&self, dest: &mut String) {
        dest.push_str(match (self.column, self.dense) {
            (false, false) => "row",
            (false, true) => "dense",
            (true, false) => "column",
            (true, true) => "column dense",
        });
    }
}

impl ToComputed for GridAutoFlow {
    type Computed = GridAutoFlow;
    fn to_computed(&self, _cx: &Context) -> GridAutoFlow {
        *self
    }
}

resolved_as_computed!(GridAutoFlow);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridLanesDirection {
    Normal,
    Along { column: bool, track_reverse: bool, fill_reverse: bool, track_first: bool },
}

impl Parse for GridLanesDirection {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.to_ascii_lowercase();
        let column = match first.as_str() {
            "normal" => return Ok(GridLanesDirection::Normal),
            "row" => false,
            "column" => true,
            _ => return invalid(),
        };
        let (mut track_reverse, mut fill_reverse, mut track_first) = (false, false, false);
        for _ in 0..2 {
            if !track_reverse && input.try_parse(|i| i.expect_ident_matching("track-reverse")).is_ok() {
                track_reverse = true;
            } else if !fill_reverse && input.try_parse(|i| i.expect_ident_matching("fill-reverse")).is_ok() {
                fill_reverse = true;
                track_first = track_reverse;
            }
        }
        Ok(GridLanesDirection::Along { column, track_reverse, fill_reverse, track_first })
    }
}

impl ToCss for GridLanesDirection {
    fn to_css(&self, dest: &mut String) {
        let GridLanesDirection::Along { column, track_reverse, fill_reverse, track_first } = *self else {
            dest.push_str("normal");
            return;
        };
        dest.push_str(if column { "column" } else { "row" });
        if track_first {
            dest.push_str(" track-reverse");
        }
        if fill_reverse {
            dest.push_str(" fill-reverse");
        }
        if track_reverse && !track_first {
            dest.push_str(" track-reverse");
        }
    }
}

impl ToComputed for GridLanesDirection {
    type Computed = GridLanesDirection;
    fn to_computed(&self, _cx: &Context) -> GridLanesDirection {
        match *self {
            GridLanesDirection::Normal => GridLanesDirection::Normal,
            GridLanesDirection::Along { column, track_reverse, fill_reverse, .. } => {
                GridLanesDirection::Along { column, track_reverse, fill_reverse, track_first: false }
            }
        }
    }
}

resolved_as_computed!(GridLanesDirection);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GridTemplateAreas {
    None,
    Rows(Vec<Vec<Option<String>>>),
}

pub fn area_row(text: &str) -> Option<Vec<Option<String>>> {
    let mut cells = Vec::new();
    for token in text.split([' ', '\t', '\n', '\r', '\x0c']).filter(|t| !t.is_empty()) {
        let mut rest = token;
        while !rest.is_empty() {
            let dots = rest.chars().take_while(|c| *c == '.').count();
            if dots > 0 {
                cells.push(None);
                rest = rest.get(dots..)?;
                continue;
            }
            let end = rest.char_indices().find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii())).map_or(rest.len(), |(i, _)| i);
            if end == 0 {
                return None;
            }
            cells.push(Some(rest.get(..end)?.to_owned()));
            rest = rest.get(end..)?;
        }
        if cells.len() > limits::GRID_TRACKS {
            return None;
        }
    }
    if cells.is_empty() { None } else { Some(cells) }
}

fn rectangles(rows: &[Vec<Option<String>>]) -> bool {
    let width = rows.first().map_or(0, Vec::len);
    if width == 0 || rows.iter().any(|r| r.len() != width) {
        return false;
    }
    let mut boxes: std::collections::HashMap<&str, (usize, usize, usize, usize, usize)> = std::collections::HashMap::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            let Some(name) = cell else { continue };
            let entry = boxes.entry(name.as_str()).or_insert((x, x, y, y, 0));
            entry.0 = entry.0.min(x);
            entry.1 = entry.1.max(x);
            entry.2 = entry.2.min(y);
            entry.3 = entry.3.max(y);
            entry.4 += 1;
        }
    }
    boxes.values().all(|(left, right, top, bottom, cells)| (right - left + 1) * (bottom - top + 1) == *cells)
}

impl Parse for GridTemplateAreas {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(GridTemplateAreas::None);
        }
        let mut rows = Vec::new();
        while let Ok(text) = input.try_parse(|i| i.expect_string().cloned()) {
            if rows.len() == limits::GRID_TRACKS {
                return invalid();
            }
            match area_row(&text) {
                Some(row) => rows.push(row),
                None => return invalid(),
            }
        }
        if rows.is_empty() || !rectangles(&rows) {
            return invalid();
        }
        Ok(GridTemplateAreas::Rows(rows))
    }
}

pub fn write_area_row(dest: &mut String, row: &[Option<String>]) {
    let text = row.iter().map(|c| c.as_deref().unwrap_or(".")).collect::<Vec<_>>().join(" ");
    write_string(dest, &text);
}

impl ToCss for GridTemplateAreas {
    fn to_css(&self, dest: &mut String) {
        match self {
            GridTemplateAreas::None => dest.push_str("none"),
            GridTemplateAreas::Rows(rows) => {
                for (i, row) in rows.iter().enumerate() {
                    if i > 0 {
                        dest.push(' ');
                    }
                    write_area_row(dest, row);
                }
            }
        }
    }
}

impl ToComputed for GridTemplateAreas {
    type Computed = GridTemplateAreas;
    fn to_computed(&self, _cx: &Context) -> GridTemplateAreas {
        self.clone()
    }
}

resolved_as_computed!(GridTemplateAreas);

#[cfg(test)]
mod tests {
    use super::*;

    fn template(text: &str) -> Option<String> {
        let mut p = Parser::new(text);
        p.parse_entirely(GridTemplate::parse).ok().map(|t| t.css())
    }

    #[test]
    fn track_lists() {
        assert_eq!(template("[] 150px [] 1fr []").as_deref(), Some("150px 1fr"));
        assert_eq!(template("repeat(1, [] 10px [])").as_deref(), Some("repeat(1, 10px)"));
        assert_eq!(template("[one] 10px [two] [three]"), None);
        assert_eq!(template("[one]"), None);
        assert_eq!(template("[auto] 1px"), None);
        assert_eq!(template("repeat(auto-fill, 10px) repeat(auto-fit, 20%)"), None);
        assert_eq!(template("auto repeat(auto-fill, auto) auto"), None);
        assert_eq!(template("repeat(auto-fill, auto)").as_deref(), Some("repeat(auto-fill, auto)"));
        assert_eq!(template("minmax(5fr, 1px)"), None);
        assert_eq!(template("subgrid [a] repeat(2, [b]) repeat(auto-fill, [c]) [d]").as_deref(), Some("subgrid [a] repeat(2, [b]) repeat(auto-fill, [c]) [d]"));
        assert_eq!(template("subgrid repeat(auto-fit, [a])"), None);
        assert_eq!(template(&format!("repeat({}, 1px)", i32::MAX)).as_deref(), Some("repeat(10000, 1px)"));
    }

    #[test]
    fn areas_must_be_rectangles() {
        let areas = |text: &str| {
            let mut p = Parser::new(text);
            p.parse_entirely(GridTemplateAreas::parse).ok().map(|t| t.css())
        };
        assert_eq!(areas("\"  a  \t  b  \"").as_deref(), Some("\"a b\""));
        assert_eq!(areas("\"first ...\"").as_deref(), Some("\"first .\""));
        assert_eq!(areas("\"a a\" \"a b\""), None);
        assert_eq!(areas("\"a\" \"\""), None);
        assert_eq!(areas("\"a b\" \"c\""), None);
        assert_eq!(areas("\"a !\""), None);
    }
}
