use cssparser::{Parser, Token};

use super::image::{ComputedImage, Image, ImageOf};
use super::list::ListStyleType;
use super::number::IntegerOrCalc;
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_ident, write_string};
use crate::limits;
use crate::properties::CssWide;

fn custom_ident(ident: &str) -> bool {
    CssWide::from_ident(ident).is_none() && !ident.eq_ignore_ascii_case("default") && !ident.eq_ignore_ascii_case("none")
}

#[derive(Clone, PartialEq, Debug)]
pub struct CounterStyle(pub Option<ListStyleType>);

fn counter_style(input: &mut Parser) -> PResult<CounterStyle> {
    match ListStyleType::parse_not_none(input)? {
        ListStyleType::Name(name) if &*name == "decimal" => Ok(CounterStyle(None)),
        style @ (ListStyleType::Name(_) | ListStyleType::Symbols(..)) => Ok(CounterStyle(Some(style))),
        _ => invalid(),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ItemOf<I> {
    String(String),
    Image(I),
    Counter(String, CounterStyle),
    Counters(String, String, CounterStyle),
    OpenQuote,
    CloseQuote,
    NoOpenQuote,
    NoCloseQuote,
}

pub type Item = ItemOf<Image>;

fn counter(input: &mut Parser, name: &str) -> PResult<Item> {
    input.parse_nested_block(|i| {
        let ident = i.expect_ident()?.clone();
        if !custom_ident(&ident) {
            return invalid();
        }
        let counters = name == "counters";
        let separator = if counters {
            i.expect_comma()?;
            Some(i.expect_string()?.as_ref().to_owned())
        } else {
            None
        };
        let style = if i.try_parse(|i| i.expect_comma()).is_ok() { counter_style(i)? } else { CounterStyle(None) };
        i.expect_exhausted()?;
        Ok(match separator {
            Some(separator) => ItemOf::Counters(ident.as_ref().to_owned(), separator, style),
            None => ItemOf::Counter(ident.as_ref().to_owned(), style),
        })
    })
}

fn item(input: &mut Parser, alt: bool) -> PResult<Item> {
    if !alt
        && let Ok(image) = input.try_parse(|i| match Image::parse(i)? {
            ImageOf::None => invalid(),
            image => Ok(image),
        })
    {
        return Ok(ItemOf::Image(image));
    }
    let token = input.next()?.clone();
    match token {
        Token::QuotedString(text) => Ok(ItemOf::String(text.as_ref().to_owned())),
        Token::Function(ref name) if name.eq_ignore_ascii_case("counter") || name.eq_ignore_ascii_case("counters") => {
            let name = name.to_ascii_lowercase();
            counter(input, &name)
        }
        Token::Ident(ref ident) if !alt => match ident.to_ascii_lowercase().as_str() {
            "open-quote" => Ok(ItemOf::OpenQuote),
            "close-quote" => Ok(ItemOf::CloseQuote),
            "no-open-quote" => Ok(ItemOf::NoOpenQuote),
            "no-close-quote" => Ok(ItemOf::NoCloseQuote),
            _ => invalid(),
        },
        _ => invalid(),
    }
}

fn write_counter_style(dest: &mut String, style: &CounterStyle) {
    if let Some(style) = &style.0 {
        dest.push_str(", ");
        style.to_css(dest);
    }
}

impl<I: ToCss> ToCss for ItemOf<I> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ItemOf::String(text) => write_string(dest, text),
            ItemOf::Image(image) => image.to_css(dest),
            ItemOf::Counter(name, style) => {
                dest.push_str("counter(");
                write_ident(dest, name);
                write_counter_style(dest, style);
                dest.push(')');
            }
            ItemOf::Counters(name, separator, style) => {
                dest.push_str("counters(");
                write_ident(dest, name);
                dest.push_str(", ");
                write_string(dest, separator);
                write_counter_style(dest, style);
                dest.push(')');
            }
            ItemOf::OpenQuote => dest.push_str("open-quote"),
            ItemOf::CloseQuote => dest.push_str("close-quote"),
            ItemOf::NoOpenQuote => dest.push_str("no-open-quote"),
            ItemOf::NoCloseQuote => dest.push_str("no-close-quote"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ContentOf<I> {
    Normal,
    None,
    Items(Vec<ItemOf<I>>, Vec<ItemOf<I>>),
}

pub type Content = ContentOf<Image>;
pub type ComputedContent = ContentOf<ComputedImage>;

impl Parse for Content {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(keyword) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
                "normal" => ContentOf::Normal,
                "none" => ContentOf::None,
                _ => return invalid(),
            })
        }) {
            return Ok(keyword);
        }
        let mut items = Vec::new();
        while let Ok(one) = input.try_parse(|i| item(i, false)) {
            if items.len() == limits::CONTENT_ITEMS {
                return invalid();
            }
            items.push(one);
        }
        if items.is_empty() {
            return invalid();
        }
        let mut alt = Vec::new();
        if input.try_parse(|i| i.expect_delim('/')).is_ok() {
            while let Ok(one) = input.try_parse(|i| item(i, true)) {
                if alt.len() == limits::CONTENT_ITEMS {
                    return invalid();
                }
                alt.push(one);
            }
            if alt.is_empty() {
                return invalid();
            }
        }
        Ok(ContentOf::Items(items, alt))
    }
}

fn write_items<I: ToCss>(dest: &mut String, items: &[ItemOf<I>]) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        item.to_css(dest);
    }
}

impl<I: ToCss> ToCss for ContentOf<I> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ContentOf::Normal => dest.push_str("normal"),
            ContentOf::None => dest.push_str("none"),
            ContentOf::Items(items, alt) => {
                write_items(dest, items);
                if !alt.is_empty() {
                    dest.push_str(" / ");
                    write_items(dest, alt);
                }
            }
        }
    }
}

fn compute_item(item: &Item, cx: &Context) -> ItemOf<ComputedImage> {
    match item {
        ItemOf::String(text) => ItemOf::String(text.clone()),
        ItemOf::Image(image) => ItemOf::Image(image.to_computed(cx)),
        ItemOf::Counter(name, style) => ItemOf::Counter(name.clone(), style.clone()),
        ItemOf::Counters(name, separator, style) => ItemOf::Counters(name.clone(), separator.clone(), style.clone()),
        ItemOf::OpenQuote => ItemOf::OpenQuote,
        ItemOf::CloseQuote => ItemOf::CloseQuote,
        ItemOf::NoOpenQuote => ItemOf::NoOpenQuote,
        ItemOf::NoCloseQuote => ItemOf::NoCloseQuote,
    }
}

impl ToComputed for Content {
    type Computed = ComputedContent;
    fn to_computed(&self, cx: &Context) -> ComputedContent {
        match self {
            ContentOf::Normal => ContentOf::Normal,
            ContentOf::None => ContentOf::None,
            ContentOf::Items(items, alt) => {
                ContentOf::Items(items.iter().map(|i| compute_item(i, cx)).collect(), alt.iter().map(|i| compute_item(i, cx)).collect())
            }
        }
    }
}

resolved_as_computed!(ComputedContent);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Quotes {
    Auto,
    None,
    MatchParent,
    Pairs(Vec<(String, String)>),
}

impl Parse for Quotes {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(keyword) = input.try_parse(|i| {
            let ident = i.expect_ident()?.clone();
            Ok::<_, cssparser::ParseError<()>>(match ident.to_ascii_lowercase().as_str() {
                "auto" => Quotes::Auto,
                "none" => Quotes::None,
                "match-parent" => Quotes::MatchParent,
                _ => return invalid(),
            })
        }) {
            return Ok(keyword);
        }
        let mut pairs = Vec::new();
        while let Ok(open) = input.try_parse(|i| i.expect_string().cloned()) {
            let close = input.expect_string()?.clone();
            if pairs.len() == limits::CONTENT_ITEMS {
                return invalid();
            }
            pairs.push((open.as_ref().to_owned(), close.as_ref().to_owned()));
        }
        if pairs.is_empty() {
            return invalid();
        }
        Ok(Quotes::Pairs(pairs))
    }
}

impl ToCss for Quotes {
    fn to_css(&self, dest: &mut String) {
        match self {
            Quotes::Auto => dest.push_str("auto"),
            Quotes::None => dest.push_str("none"),
            Quotes::MatchParent => dest.push_str("match-parent"),
            Quotes::Pairs(pairs) => {
                for (i, (open, close)) in pairs.iter().enumerate() {
                    if i > 0 {
                        dest.push(' ');
                    }
                    write_string(dest, open);
                    dest.push(' ');
                    write_string(dest, close);
                }
            }
        }
    }
}

impl ToComputed for Quotes {
    type Computed = Quotes;
    fn to_computed(&self, _cx: &Context) -> Quotes {
        self.clone()
    }
}

resolved_as_computed!(Quotes);

#[derive(Clone, PartialEq, Debug)]
pub struct CounterOf<N> {
    pub name: String,
    pub reversed: bool,
    pub value: Option<N>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct CountersOf<N, const DEFAULT: i32, const REVERSIBLE: bool>(pub Vec<CounterOf<N>>);

pub type CounterIncrement = CountersOf<IntegerOrCalc, 1, false>;
pub type CounterSet = CountersOf<IntegerOrCalc, 0, false>;
pub type CounterReset = CountersOf<IntegerOrCalc, 0, true>;

impl<const DEFAULT: i32, const REVERSIBLE: bool> Parse for CountersOf<IntegerOrCalc, DEFAULT, REVERSIBLE> {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(CountersOf(Vec::new()));
        }
        let mut list = Vec::new();
        loop {
            let name = input.try_parse(|i| {
                let token = i.next()?.clone();
                match token {
                    Token::Ident(ref ident) if custom_ident(ident) => Ok((ident.as_ref().to_owned(), false)),
                    Token::Function(ref f) if REVERSIBLE && f.eq_ignore_ascii_case("reversed") => i.parse_nested_block(|i| {
                        let ident = i.expect_ident()?.clone();
                        i.expect_exhausted()?;
                        if custom_ident(&ident) { Ok((ident.as_ref().to_owned(), true)) } else { invalid() }
                    }),
                    _ => invalid(),
                }
            });
            let Ok((name, reversed)) = name else { break };
            if list.len() == limits::CONTENT_ITEMS {
                return invalid();
            }
            let value = input.try_parse(IntegerOrCalc::parse).ok();
            list.push(CounterOf { name, reversed, value });
        }
        if list.is_empty() {
            return invalid();
        }
        Ok(CountersOf(list))
    }
}

fn write_counters<N>(dest: &mut String, list: &[CounterOf<N>], default: i32, value: impl Fn(&N, &mut String)) {
    if list.is_empty() {
        dest.push_str("none");
    }
    for (i, counter) in list.iter().enumerate() {
        if i > 0 {
            dest.push(' ');
        }
        if counter.reversed {
            dest.push_str("reversed(");
            write_ident(dest, &counter.name);
            dest.push(')');
        } else {
            write_ident(dest, &counter.name);
        }
        match &counter.value {
            Some(v) => {
                dest.push(' ');
                value(v, dest);
            }
            None if !counter.reversed => {
                dest.push(' ');
                dest.push_str(&default.to_string());
            }
            None => {}
        }
    }
}

impl<const DEFAULT: i32, const REVERSIBLE: bool> ToCss for CountersOf<IntegerOrCalc, DEFAULT, REVERSIBLE> {
    fn to_css(&self, dest: &mut String) {
        write_counters(dest, &self.0, DEFAULT, |v, d| v.to_css(d));
    }
}

impl<const DEFAULT: i32, const REVERSIBLE: bool> ToComputed for CountersOf<IntegerOrCalc, DEFAULT, REVERSIBLE> {
    type Computed = CountersOf<i32, DEFAULT, REVERSIBLE>;
    fn to_computed(&self, cx: &Context) -> CountersOf<i32, DEFAULT, REVERSIBLE> {
        CountersOf(self.0.iter().map(|c| CounterOf { name: c.name.clone(), reversed: c.reversed, value: c.value.as_ref().map(|v| v.compute(cx)) }).collect())
    }
}

impl<const DEFAULT: i32, const REVERSIBLE: bool> ToCss for CountersOf<i32, DEFAULT, REVERSIBLE> {
    fn to_css(&self, dest: &mut String) {
        write_counters(dest, &self.0, DEFAULT, |v, d| d.push_str(&v.to_string()));
    }
}

impl<const DEFAULT: i32, const REVERSIBLE: bool> super::ToResolved for CountersOf<i32, DEFAULT, REVERSIBLE> {
    fn to_resolved(&self, _cx: &super::ResolveContext, dest: &mut String) {
        self.to_css(dest);
    }
}
